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
    use std::time::Duration;

    const PA_STREAM_RECORD: c_int = 2;
    #[cfg(target_endian = "little")]
    const PA_SAMPLE_FLOAT32NE: c_int = 5;
    #[cfg(target_endian = "big")]
    const PA_SAMPLE_FLOAT32NE: c_int = 6;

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

    type PaSimpleNewFn = unsafe extern "C" fn(
        server: *const c_char,
        name: *const c_char,
        dir: c_int,
        dev: *const c_char,
        stream_name: *const c_char,
        ss: *const PaSampleSpec,
        map: *const c_void,
        attr: *const PaBufferAttr,
        error: *mut c_int,
    ) -> *mut c_void;

    type PaSimpleReadFn =
        unsafe extern "C" fn(s: *mut c_void, data: *mut c_void, bytes: usize, error: *mut c_int) -> c_int;
    type PaSimpleFreeFn = unsafe extern "C" fn(s: *mut c_void);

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

    fn run_capture_loop(shared: Arc<SharedState>) {
        let Ok(lib) = (unsafe { Library::new("libpulse-simple.so.0") }) else {
            return;
        };
        let Ok((pa_new, pa_read, pa_free)) = (unsafe {
            let f_new: Symbol<PaSimpleNewFn> = match lib.get(b"pa_simple_new\0") {
                Ok(s) => s,
                Err(_) => return,
            };
            let f_read: Symbol<PaSimpleReadFn> = match lib.get(b"pa_simple_read\0") {
                Ok(s) => s,
                Err(_) => return,
            };
            let f_free: Symbol<PaSimpleFreeFn> = match lib.get(b"pa_simple_free\0") {
                Ok(s) => s,
                Err(_) => return,
            };
            Ok::<_, ()>((*f_new, *f_read, *f_free))
        }) else {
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
        let mut buf = [0.0f32; 512];
        let byte_len = std::mem::size_of_val(&buf);

        while !shared.stop.load(Ordering::Relaxed) {
            shared.reopen.store(false, Ordering::Relaxed);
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

            let mut handle: *mut c_void = std::ptr::null_mut();
            for cand in candidates {
                let dev_ptr = cand.as_ref().map(|c| c.as_ptr()).unwrap_or(std::ptr::null());
                let mut err: c_int = 0;
                handle = unsafe {
                    pa_new(
                        std::ptr::null(),
                        app_name.as_ptr(),
                        PA_STREAM_RECORD,
                        dev_ptr,
                        stream_name.as_ptr(),
                        &ss,
                        std::ptr::null(),
                        &attr,
                        &mut err,
                    )
                };
                if !handle.is_null() {
                    break;
                }
            }

            if handle.is_null() {
                shared.available.store(false, Ordering::Relaxed);
                for _ in 0..10 {
                    if shared.stop.load(Ordering::Relaxed) || shared.reopen.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(80));
                }
                continue;
            }

            shared.available.store(true, Ordering::Relaxed);
            while !shared.stop.load(Ordering::Relaxed) && !shared.reopen.load(Ordering::Relaxed) {
                let mut err: c_int = 0;
                let rc = unsafe {
                    pa_read(handle, buf.as_mut_ptr().cast(), byte_len, &mut err)
                };
                if rc < 0 {
                    break;
                }
                let mut peak = 0.0f32;
                for &s in &buf {
                    let a = s.abs();
                    if a > peak {
                        peak = a;
                    }
                }
                shared.peak_bits.store(peak.to_bits(), Ordering::Relaxed);
            }

            unsafe { pa_free(handle) };
            shared.available.store(false, Ordering::Relaxed);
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
