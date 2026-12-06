//! Low-overhead audio peak capture for sound-reactive mouse RGB effects.
//!
//! Uses Windows Core Audio (`IMMDeviceEnumerator` + `IAudioMeterInformation`)
//! to read hardware/OS-mixed peak levels without heavy FFT overhead, keeping
//! background tray CPU usage minimal.

pub use mouse_core::AudioSource;

#[derive(Debug, Clone, Copy)]
pub struct AudioSample {
    pub raw_peak: f32,
    pub smoothed: f32,
    pub available: bool,
}

impl Default for AudioSample {
    fn default() -> Self {
        Self {
            raw_peak: 0.0,
            smoothed: 0.0,
            available: false,
        }
    }
}

#[cfg(windows)]
mod win_wasapi {
    use super::AudioSample;
    use mouse_core::AudioSource;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::{
        IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eConsole, eMultimedia, eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    };

    pub struct PeakReader {
        source: AudioSource,
        meter: Option<IAudioMeterInformation>,
        com_initialized: bool,
        smoothed: f32,
        reacquire_ticks: u32,
    }

    impl PeakReader {
        pub fn new(source: AudioSource) -> Self {
            let ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
            let mut r = Self {
                source,
                meter: None,
                com_initialized: ok,
                smoothed: 0.0,
                reacquire_ticks: 0,
            };
            r.acquire();
            r
        }

        pub fn set_source(&mut self, source: AudioSource) {
            if self.source != source {
                self.source = source;
                self.meter = None;
                self.smoothed = 0.0;
                self.acquire();
            }
        }

        fn acquire(&mut self) {
            let flow = match self.source {
                AudioSource::SystemOutput => eRender,
                AudioSource::Microphone => eCapture,
            };
            let meter = unsafe {
                CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .and_then(|en| {
                        en.GetDefaultAudioEndpoint(flow, eMultimedia)
                            .or_else(|_| en.GetDefaultAudioEndpoint(flow, eConsole))
                    })
                    .and_then(|dev| dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None))
            };
            self.meter = meter.ok();
            self.reacquire_ticks = 0;
        }

        pub fn sample(&mut self, gain: f32) -> AudioSample {
            self.reacquire_ticks += 1;
            if self.meter.is_none() || self.reacquire_ticks >= 250 {
                self.acquire();
            }
            let Some(m) = &self.meter else {
                self.smoothed *= 0.85;
                return AudioSample {
                    raw_peak: 0.0,
                    smoothed: self.smoothed,
                    available: false,
                };
            };

            match unsafe { m.GetPeakValue() } {
                Ok(raw) => {
                    let scaled = (raw * gain.clamp(0.3, 4.0)).clamp(0.0, 1.0);
                    if scaled > self.smoothed {
                        self.smoothed = self.smoothed * 0.35 + scaled * 0.65;
                    } else {
                        self.smoothed = self.smoothed * 0.80 + scaled * 0.20;
                    }
                    AudioSample {
                        raw_peak: raw,
                        smoothed: self.smoothed,
                        available: true,
                    }
                }
                Err(_) => {
                    self.meter = None;
                    self.smoothed *= 0.85;
                    AudioSample {
                        raw_peak: 0.0,
                        smoothed: self.smoothed,
                        available: false,
                    }
                }
            }
        }
    }

    impl Drop for PeakReader {
        fn drop(&mut self) {
            self.meter = None;
            if self.com_initialized {
                unsafe { CoUninitialize() };
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_pulse {
    use super::AudioSample;
    use libloading::{Library, Symbol};
    use mouse_core::AudioSource;
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::process::Command;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    #[cfg(target_endian = "little")]
    const PA_SAMPLE_FLOAT32NE: c_int = 5;
    #[cfg(target_endian = "big")]
    const PA_SAMPLE_FLOAT32NE: c_int = 6;

    const PA_CONTEXT_NOFLAGS: c_int = 0;
    const PA_CONTEXT_READY: c_int = 4;
    const PA_CONTEXT_FAILED: c_int = 5;
    const PA_CONTEXT_TERMINATED: c_int = 6;

    const PA_STREAM_READY: c_int = 2;
    const PA_STREAM_FAILED: c_int = 3;
    const PA_STREAM_TERMINATED: c_int = 4;
    const PA_STREAM_ADJUST_LATENCY: c_int = 0x2000;

    #[repr(C)]
    struct PaSampleSpec {
        format: c_int,
        rate: u32,
        channels: u8,
    }

    #[repr(C)]
    struct PaBufferAttr {
        maxlength: u32,
        tlength: u32,
        prebuf: u32,
        minreq: u32,
        fragsize: u32,
    }

    type PaMainloopNewFn = unsafe extern "C" fn() -> *mut c_void;
    type PaMainloopFreeFn = unsafe extern "C" fn(m: *mut c_void);
    type PaMainloopGetApiFn = unsafe extern "C" fn(m: *mut c_void) -> *const c_void;
    type PaMainloopPrepareFn = unsafe extern "C" fn(m: *mut c_void, timeout: c_int) -> c_int;
    type PaMainloopPollFn = unsafe extern "C" fn(m: *mut c_void) -> c_int;
    type PaMainloopDispatchFn = unsafe extern "C" fn(m: *mut c_void) -> c_int;

    type PaContextNewFn =
        unsafe extern "C" fn(mainloop: *const c_void, name: *const c_char) -> *mut c_void;
    type PaContextUnrefFn = unsafe extern "C" fn(c: *mut c_void);
    type PaContextConnectFn = unsafe extern "C" fn(
        c: *mut c_void,
        server: *const c_char,
        flags: c_int,
        api: *const c_void,
    ) -> c_int;
    type PaContextDisconnectFn = unsafe extern "C" fn(c: *mut c_void);
    type PaContextGetStateFn = unsafe extern "C" fn(c: *const c_void) -> c_int;

    type PaStreamNewFn = unsafe extern "C" fn(
        c: *mut c_void,
        name: *const c_char,
        ss: *const PaSampleSpec,
        map: *const c_void,
    ) -> *mut c_void;
    type PaStreamUnrefFn = unsafe extern "C" fn(p: *mut c_void);
    type PaStreamConnectRecordFn = unsafe extern "C" fn(
        s: *mut c_void,
        dev: *const c_char,
        attr: *const PaBufferAttr,
        flags: c_int,
    ) -> c_int;
    type PaStreamDisconnectFn = unsafe extern "C" fn(s: *mut c_void) -> c_int;
    type PaStreamGetStateFn = unsafe extern "C" fn(s: *const c_void) -> c_int;
    type PaStreamReadableSizeFn = unsafe extern "C" fn(p: *const c_void) -> usize;
    type PaStreamPeekFn = unsafe extern "C" fn(
        p: *mut c_void,
        data: *mut *const c_void,
        nbytes: *mut usize,
    ) -> c_int;
    type PaStreamDropFn = unsafe extern "C" fn(p: *mut c_void) -> c_int;

    struct PulseApi {
        _lib: Library,
        ml_new: PaMainloopNewFn,
        ml_free: PaMainloopFreeFn,
        ml_get_api: PaMainloopGetApiFn,
        ml_prepare: PaMainloopPrepareFn,
        ml_poll: PaMainloopPollFn,
        ml_dispatch: PaMainloopDispatchFn,
        ctx_new: PaContextNewFn,
        ctx_unref: PaContextUnrefFn,
        ctx_connect: PaContextConnectFn,
        ctx_disconnect: PaContextDisconnectFn,
        ctx_get_state: PaContextGetStateFn,
        stream_new: PaStreamNewFn,
        stream_unref: PaStreamUnrefFn,
        stream_connect_record: PaStreamConnectRecordFn,
        stream_disconnect: PaStreamDisconnectFn,
        stream_get_state: PaStreamGetStateFn,
        stream_readable_size: PaStreamReadableSizeFn,
        stream_peek: PaStreamPeekFn,
        stream_drop: PaStreamDropFn,
    }

    impl PulseApi {
        fn load() -> Option<Self> {
            let lib = unsafe { Library::new("libpulse.so.0") }.ok()?;
            unsafe {
                macro_rules! sym {
                    ($name:literal, $ty:ty) => {{
                        let s: Symbol<$ty> = lib.get($name).ok()?;
                        *s
                    }};
                }
                let ml_new = sym!(b"pa_mainloop_new\0", PaMainloopNewFn);
                let ml_free = sym!(b"pa_mainloop_free\0", PaMainloopFreeFn);
                let ml_get_api = sym!(b"pa_mainloop_get_api\0", PaMainloopGetApiFn);
                let ml_prepare = sym!(b"pa_mainloop_prepare\0", PaMainloopPrepareFn);
                let ml_poll = sym!(b"pa_mainloop_poll\0", PaMainloopPollFn);
                let ml_dispatch = sym!(b"pa_mainloop_dispatch\0", PaMainloopDispatchFn);
                let ctx_new = sym!(b"pa_context_new\0", PaContextNewFn);
                let ctx_unref = sym!(b"pa_context_unref\0", PaContextUnrefFn);
                let ctx_connect = sym!(b"pa_context_connect\0", PaContextConnectFn);
                let ctx_disconnect = sym!(b"pa_context_disconnect\0", PaContextDisconnectFn);
                let ctx_get_state = sym!(b"pa_context_get_state\0", PaContextGetStateFn);
                let stream_new = sym!(b"pa_stream_new\0", PaStreamNewFn);
                let stream_unref = sym!(b"pa_stream_unref\0", PaStreamUnrefFn);
                let stream_connect_record =
                    sym!(b"pa_stream_connect_record\0", PaStreamConnectRecordFn);
                let stream_disconnect = sym!(b"pa_stream_disconnect\0", PaStreamDisconnectFn);
                let stream_get_state = sym!(b"pa_stream_get_state\0", PaStreamGetStateFn);
                let stream_readable_size =
                    sym!(b"pa_stream_readable_size\0", PaStreamReadableSizeFn);
                let stream_peek = sym!(b"pa_stream_peek\0", PaStreamPeekFn);
                let stream_drop = sym!(b"pa_stream_drop\0", PaStreamDropFn);
                Some(Self {
                    _lib: lib,
                    ml_new,
                    ml_free,
                    ml_get_api,
                    ml_prepare,
                    ml_poll,
                    ml_dispatch,
                    ctx_new,
                    ctx_unref,
                    ctx_connect,
                    ctx_disconnect,
                    ctx_get_state,
                    stream_new,
                    stream_unref,
                    stream_connect_record,
                    stream_disconnect,
                    stream_get_state,
                    stream_readable_size,
                    stream_peek,
                    stream_drop,
                })
            }
        }

        fn step(&self, ml: *mut c_void, timeout_us: c_int) -> bool {
            unsafe {
                if (self.ml_prepare)(ml, timeout_us) < 0 {
                    return false;
                }
                if (self.ml_poll)(ml) < 0 {
                    return false;
                }
                (self.ml_dispatch)(ml) >= 0
            }
        }
    }

    struct SharedState {
        peak_bits: AtomicU32,
        available: AtomicBool,
        stop: AtomicBool,
        source_mode: AtomicU8,
        reopen: AtomicBool,
    }

    pub struct PeakReader {
        shared: Arc<SharedState>,
        smoothed: f32,
        worker: Option<JoinHandle<()>>,
    }

    fn source_to_u8(s: AudioSource) -> u8 {
        match s {
            AudioSource::SystemOutput => 0,
            AudioSource::Microphone => 1,
        }
    }

    fn resolve_monitor_device() -> Option<String> {
        let out = Command::new("pactl").args(["get-default-sink"]).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let sink = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if sink.is_empty() {
            None
        } else {
            Some(format!("{sink}.monitor"))
        }
    }

    impl PeakReader {
        pub fn new(source: AudioSource) -> Self {
            let shared = Arc::new(SharedState {
                peak_bits: AtomicU32::new(0.0f32.to_bits()),
                available: AtomicBool::new(false),
                stop: AtomicBool::new(false),
                source_mode: AtomicU8::new(source_to_u8(source)),
                reopen: AtomicBool::new(false),
            });

            let st = Arc::clone(&shared);
            let worker = thread::Builder::new()
                .name("openmouse-audio".into())
                .spawn(move || run_capture_loop(st))
                .ok();

            Self {
                shared,
                smoothed: 0.0,
                worker,
            }
        }

        pub fn set_source(&mut self, source: AudioSource) {
            let next = source_to_u8(source);
            if self.shared.source_mode.swap(next, Ordering::Relaxed) != next {
                self.shared.reopen.store(true, Ordering::Relaxed);
                self.smoothed = 0.0;
            }
        }

        pub fn sample(&mut self, gain: f32) -> AudioSample {
            let available = self.shared.available.load(Ordering::Relaxed);
            if !available {
                self.smoothed *= 0.85;
                return AudioSample {
                    raw_peak: 0.0,
                    smoothed: self.smoothed,
                    available: false,
                };
            }
            let raw = f32::from_bits(self.shared.peak_bits.load(Ordering::Relaxed));
            let scaled = (raw * gain.clamp(0.25, 4.0)).clamp(0.0, 1.0);
            let alpha = if scaled > self.smoothed { 0.55 } else { 0.16 };
            self.smoothed += (scaled - self.smoothed) * alpha;
            AudioSample {
                raw_peak: raw,
                smoothed: self.smoothed.clamp(0.0, 1.0),
                available: true,
            }
        }
    }

    impl Drop for PeakReader {
        fn drop(&mut self) {
            self.shared.stop.store(true, Ordering::Relaxed);
            if let Some(h) = self.worker.take() {
                let _ = h.join();
            }
        }
    }

    fn sleep_interruptible(shared: &SharedState, ms: u64) {
        let deadline = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < deadline {
            if shared.stop.load(Ordering::Relaxed) || shared.reopen.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn run_capture_loop(shared: Arc<SharedState>) {
        let Some(pa) = PulseApi::load() else {
            return;
        };

        let app_name = CString::new("OpenMouse").unwrap();
        let stream_name = CString::new("Audio Peak").unwrap();
        let ss = PaSampleSpec {
            format: PA_SAMPLE_FLOAT32NE,
            rate: 48_000,
            channels: 2,
        };
        let attr = PaBufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: 1024,
        };

        while !shared.stop.load(Ordering::Relaxed) {
            shared.reopen.store(false, Ordering::Relaxed);
            shared.available.store(false, Ordering::Relaxed);

            let ml = unsafe { (pa.ml_new)() };
            if ml.is_null() {
                sleep_interruptible(&shared, 500);
                continue;
            }
            let api = unsafe { (pa.ml_get_api)(ml) };
            let ctx = unsafe { (pa.ctx_new)(api, app_name.as_ptr()) };
            if ctx.is_null() {
                unsafe { (pa.ml_free)(ml) };
                sleep_interruptible(&shared, 500);
                continue;
            }

            if unsafe { (pa.ctx_connect)(ctx, std::ptr::null(), PA_CONTEXT_NOFLAGS, std::ptr::null()) }
                < 0
            {
                unsafe {
                    (pa.ctx_unref)(ctx);
                    (pa.ml_free)(ml);
                }
                sleep_interruptible(&shared, 600);
                continue;
            }

            let conn_deadline = Instant::now() + Duration::from_secs(3);
            let mut ctx_ready = false;
            while !shared.stop.load(Ordering::Relaxed)
                && !shared.reopen.load(Ordering::Relaxed)
                && Instant::now() < conn_deadline
            {
                if !pa.step(ml, 25_000) {
                    break;
                }
                let st = unsafe { (pa.ctx_get_state)(ctx) };
                if st == PA_CONTEXT_READY {
                    ctx_ready = true;
                    break;
                }
                if st == PA_CONTEXT_FAILED || st == PA_CONTEXT_TERMINATED {
                    break;
                }
            }

            if !ctx_ready {
                unsafe {
                    (pa.ctx_disconnect)(ctx);
                    (pa.ctx_unref)(ctx);
                    (pa.ml_free)(ml);
                }
                sleep_interruptible(&shared, 600);
                continue;
            }

            let mode = shared.source_mode.load(Ordering::Relaxed);
            let candidates: Vec<Option<CString>> = if mode == 0 {
                let mut v = vec![CString::new("@DEFAULT_MONITOR@").ok()];
                if let Some(mon) = resolve_monitor_device() {
                    v.push(CString::new(mon).ok());
                }
                v
            } else {
                vec![None]
            };

            let mut active_stream: *mut c_void = std::ptr::null_mut();
            for cand in candidates {
                if shared.stop.load(Ordering::Relaxed) || shared.reopen.load(Ordering::Relaxed) {
                    break;
                }
                let stream = unsafe { (pa.stream_new)(ctx, stream_name.as_ptr(), &ss, std::ptr::null()) };
                if stream.is_null() {
                    continue;
                }
                let dev_ptr = cand.as_ref().map(|c| c.as_ptr()).unwrap_or(std::ptr::null());
                if unsafe { (pa.stream_connect_record)(stream, dev_ptr, &attr, PA_STREAM_ADJUST_LATENCY) }
                    < 0
                {
                    unsafe { (pa.stream_unref)(stream) };
                    continue;
                }

                let stream_deadline = Instant::now() + Duration::from_secs(2);
                let mut ready = false;
                while !shared.stop.load(Ordering::Relaxed)
                    && !shared.reopen.load(Ordering::Relaxed)
                    && Instant::now() < stream_deadline
                {
                    if !pa.step(ml, 25_000) {
                        break;
                    }
                    let sst = unsafe { (pa.stream_get_state)(stream) };
                    if sst == PA_STREAM_READY {
                        ready = true;
                        break;
                    }
                    if sst == PA_STREAM_FAILED || sst == PA_STREAM_TERMINATED {
                        break;
                    }
                    let cst = unsafe { (pa.ctx_get_state)(ctx) };
                    if cst == PA_CONTEXT_FAILED || cst == PA_CONTEXT_TERMINATED {
                        break;
                    }
                }
                if ready {
                    active_stream = stream;
                    break;
                }
                unsafe {
                    (pa.stream_disconnect)(stream);
                    (pa.stream_unref)(stream);
                }
            }

            if active_stream.is_null() {
                unsafe {
                    (pa.ctx_disconnect)(ctx);
                    (pa.ctx_unref)(ctx);
                    (pa.ml_free)(ml);
                }
                sleep_interruptible(&shared, 800);
                continue;
            }

            shared.available.store(true, Ordering::Relaxed);
            let mut last_audio_at = Instant::now();
            while !shared.stop.load(Ordering::Relaxed) && !shared.reopen.load(Ordering::Relaxed) {
                if !pa.step(ml, 25_000) {
                    break;
                }
                let cst = unsafe { (pa.ctx_get_state)(ctx) };
                let sst = unsafe { (pa.stream_get_state)(active_stream) };
                if cst != PA_CONTEXT_READY || sst != PA_STREAM_READY {
                    break;
                }

                let mut got_data = false;
                let mut chunk_peak = 0.0f32;
                loop {
                    let avail = unsafe { (pa.stream_readable_size)(active_stream) };
                    if avail == 0 || avail == usize::MAX {
                        break;
                    }
                    let mut data_ptr: *const c_void = std::ptr::null();
                    let mut nbytes: usize = 0;
                    if unsafe { (pa.stream_peek)(active_stream, &mut data_ptr, &mut nbytes) } < 0 {
                        break;
                    }
                    if nbytes == 0 {
                        break;
                    }
                    if !data_ptr.is_null() {
                        got_data = true;
                        let bytes =
                            unsafe { std::slice::from_raw_parts(data_ptr as *const u8, nbytes) };
                        for frame in bytes.chunks_exact(4) {
                            let s = f32::from_ne_bytes([frame[0], frame[1], frame[2], frame[3]]);
                            let a = s.abs();
                            if a.is_finite() && a > chunk_peak {
                                chunk_peak = a;
                            }
                        }
                    }
                    unsafe { (pa.stream_drop)(active_stream) };
                }

                if got_data {
                    last_audio_at = Instant::now();
                    shared.peak_bits.store(chunk_peak.to_bits(), Ordering::Relaxed);
                } else if last_audio_at.elapsed() >= Duration::from_millis(120) {
                    shared.peak_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
                }
            }

            shared.available.store(false, Ordering::Relaxed);
            unsafe {
                (pa.stream_disconnect)(active_stream);
                (pa.stream_unref)(active_stream);
                (pa.ctx_disconnect)(ctx);
                (pa.ctx_unref)(ctx);
                (pa.ml_free)(ml);
            }
        }
    }
}

#[cfg(all(not(windows), not(target_os = "linux")))]
mod fallback {
    use super::AudioSample;
    pub use mouse_core::AudioSource;

    pub struct PeakReader {
        _source: AudioSource,
    }

    impl PeakReader {
        pub fn new(source: AudioSource) -> Self {
            Self { _source: source }
        }
        pub fn set_source(&mut self, source: AudioSource) {
            self._source = source;
        }
        pub fn sample(&mut self, _gain: f32) -> AudioSample {
            AudioSample::default()
        }
    }
}

#[cfg(windows)]
pub use win_wasapi::PeakReader;
#[cfg(target_os = "linux")]
pub use linux_pulse::PeakReader;
#[cfg(all(not(windows), not(target_os = "linux")))]
pub use fallback::PeakReader;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_reader_smoke_test() {
        let mut reader = PeakReader::new(AudioSource::SystemOutput);
        let s1 = reader.sample(1.25);
        assert!((0.0..=1.0).contains(&s1.smoothed));
        reader.set_source(AudioSource::Microphone);
        let s2 = reader.sample(1.0);
        assert!((0.0..=1.0).contains(&s2.smoothed));
    }
}
