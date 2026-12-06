#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod mouse_view;
mod theme;
mod tray;
mod widgets;
mod worker;

use app::OpenMouseApp;
use eframe::egui;
use mouse_core::storage::{load_app_state, save_app_state};
use mouse_core::{LiveLightingParams, RgbColor};
use mouse_devices::gm320::constants::{MODE_LED_OFF, MODE_SOUND_REACTIVE, lookup_led_mode};
use mouse_devices::{gm320_state_from_config_bytes, offline_default_state, open_first_or_offline};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use tray::{TrayAction, TrayController, load_app_icon_rgba};
use worker::{BgCommand, BgEvent, spawn_hardware_worker};

#[cfg(windows)]
pub mod app_ipc {
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, OpenEventW, OpenMutexW, ReleaseMutex, SetEvent,
        WaitForSingleObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, FindWindowW, IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow,
        ShowWindow,
    };

    const WAIT_ABANDONED_CODE: u32 = 0x0000_0080;
    const SYNCHRONIZE_RIGHT: u32 = 0x0010_0000;
    const EVENT_MODIFY_RIGHT: u32 = 0x0002;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub struct MutexGuard {
        handle: HANDLE,
        owned: bool,
    }

    impl MutexGuard {
        pub fn set_wake(&self, _wake: Box<dyn Fn() + Send + Sync>) {}

        pub fn take_focus_request(&self) -> bool {
            false
        }
    }

    impl Drop for MutexGuard {
        fn drop(&mut self) {
            unsafe {
                if self.owned {
                    ReleaseMutex(self.handle);
                }
                CloseHandle(self.handle);
            }
        }
    }

    pub struct EventGuard(HANDLE);

    impl EventGuard {
        pub fn is_signaled(&self) -> bool {
            unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
        }
    }

    impl Drop for EventGuard {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    pub fn focus_existing_gui() {
        let title = wide("OpenMouse");
        for _ in 0..8 {
            unsafe {
                let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
                if !hwnd.is_null() {
                    if IsIconic(hwnd) != 0 {
                        ShowWindow(hwnd, SW_RESTORE);
                    } else {
                        ShowWindow(hwnd, SW_SHOW);
                    }
                    BringWindowToTop(hwnd);
                    SetForegroundWindow(hwnd);
                    return;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
    }

    /// Acquires the single GUI instance lock, focusing an already-open window if present
    /// or signaling any headless `--tray` daemon to exit cleanly so this GUI can take over.
    pub fn acquire_gui_or_wake_existing() -> Option<MutexGuard> {
        let gui_name = wide("Local\\OpenMouseGuiMutex");
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 1, gui_name.as_ptr()) };
        if mutex.is_null() {
            return None;
        }
        let already = unsafe { GetLastError() == ERROR_ALREADY_EXISTS };
        let mut owned = !already;
        if already {
            let wait = unsafe { WaitForSingleObject(mutex, 0) };
            if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED_CODE {
                owned = true;
            } else {
                focus_existing_gui();
                unsafe { CloseHandle(mutex) };
                return None;
            }
        }

        // If headless --tray daemon is active, wake & ask it to step down cleanly.
        let quit_ev_name = wide("Local\\OpenMouseTrayQuitEvent");
        let ev = unsafe { OpenEventW(EVENT_MODIFY_RIGHT, 0, quit_ev_name.as_ptr()) };
        if !ev.is_null() {
            unsafe {
                SetEvent(ev);
                CloseHandle(ev);
            }
            let tray_name = wide("Local\\OpenMouseTrayMutex");
            let tm = unsafe { OpenMutexW(SYNCHRONIZE_RIGHT, 0, tray_name.as_ptr()) };
            if !tm.is_null() {
                let w = unsafe { WaitForSingleObject(tm, 3000) };
                if w == WAIT_OBJECT_0 || w == WAIT_ABANDONED_CODE {
                    unsafe { ReleaseMutex(tm) };
                }
                unsafe { CloseHandle(tm) };
            }
        }

        Some(MutexGuard {
            handle: mutex,
            owned,
        })
    }

    pub fn acquire_tray_daemon() -> Option<(MutexGuard, EventGuard)> {
        let gui_name = wide("Local\\OpenMouseGuiMutex");
        let gm = unsafe { OpenMutexW(SYNCHRONIZE_RIGHT, 0, gui_name.as_ptr()) };
        if !gm.is_null() {
            let w = unsafe { WaitForSingleObject(gm, 2500) };
            if w == WAIT_OBJECT_0 || w == WAIT_ABANDONED_CODE {
                unsafe { ReleaseMutex(gm) };
            }
            unsafe { CloseHandle(gm) };
        }

        let tray_name = wide("Local\\OpenMouseTrayMutex");
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 1, tray_name.as_ptr()) };
        if mutex.is_null() {
            return None;
        }
        let already = unsafe { GetLastError() == ERROR_ALREADY_EXISTS };
        let mut owned = !already;
        if already {
            let wait = unsafe { WaitForSingleObject(mutex, 0) };
            if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED_CODE {
                owned = true;
            } else {
                unsafe { CloseHandle(mutex) };
                return None;
            }
        }

        let quit_ev_name = wide("Local\\OpenMouseTrayQuitEvent");
        let ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, quit_ev_name.as_ptr()) };
        if ev.is_null() {
            let guard = MutexGuard {
                handle: mutex,
                owned,
            };
            drop(guard);
            return None;
        }

        Some((
            MutexGuard {
                handle: mutex,
                owned,
            },
            EventGuard(ev),
        ))
    }
}

#[cfg(not(windows))]
pub mod app_ipc {
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    fn sock_path(kind: &str) -> PathBuf {
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let uid = process_uid();
        dir.join(format!("openmouse-{uid}-{kind}.sock"))
    }

    #[cfg(unix)]
    fn process_uid() -> String {
        use std::os::unix::fs::MetadataExt;
        if let Ok(meta) = std::fs::metadata("/proc/self") {
            return meta.uid().to_string();
        }
        std::env::var("UID")
            .or_else(|_| std::env::var("USER"))
            .or_else(|_| std::env::var("LOGNAME"))
            .unwrap_or_else(|_| "user".into())
    }

    type WakeCb = Arc<Mutex<Option<Box<dyn Fn() + Send + Sync>>>>;

    pub struct MutexGuard {
        path: PathBuf,
        stop: Arc<AtomicBool>,
        focus_req: Arc<AtomicBool>,
        wake_cb: WakeCb,
    }

    impl MutexGuard {
        pub fn set_wake(&self, wake: Box<dyn Fn() + Send + Sync>) {
            if let Ok(mut g) = self.wake_cb.lock() {
                *g = Some(wake);
            }
        }

        pub fn take_focus_request(&self) -> bool {
            self.focus_req.swap(false, Ordering::SeqCst)
        }
    }

    impl Drop for MutexGuard {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            let _ = UnixStream::connect(&self.path);
            let _ = std::fs::remove_file(&self.path);
        }
    }

    pub struct EventGuard(Arc<AtomicBool>);

    impl EventGuard {
        pub fn is_signaled(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }

    fn bind_or_signal(path: &PathBuf, msg: &[u8]) -> Result<UnixListener, ()> {
        if path.exists() {
            if let Ok(mut s) = UnixStream::connect(path) {
                let _ = s.write_all(msg);
                let _ = s.flush();
                return Err(());
            }
            let _ = std::fs::remove_file(path);
        }
        UnixListener::bind(path).map_err(|_| ())
    }

    pub fn acquire_gui_or_wake_existing() -> Option<MutexGuard> {
        let gui_sock = sock_path("gui");
        let Ok(listener) = bind_or_signal(&gui_sock, b"FOCUS\n") else {
            return None;
        };

        let tray_sock = sock_path("tray");
        if tray_sock.exists() {
            match UnixStream::connect(&tray_sock) {
                Ok(mut s) => {
                    let _ = s.write_all(b"QUIT\n");
                    let _ = s.flush();
                    for _ in 0..60 {
                        if !tray_sock.exists() {
                            break;
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                }
                Err(_) => {
                    let _ = std::fs::remove_file(&tray_sock);
                }
            }
        }

        let stop = Arc::new(AtomicBool::new(false));
        let focus_req = Arc::new(AtomicBool::new(false));
        let wake_cb: WakeCb = Arc::new(Mutex::new(None));

        let stop_c = Arc::clone(&stop);
        let focus_c = Arc::clone(&focus_req);
        let wake_c = Arc::clone(&wake_cb);
        let _ = thread::Builder::new()
            .name("openmouse-ipc".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stop_c.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(mut st) = stream {
                        let mut buf = [0u8; 32];
                        let n = st.read(&mut buf).unwrap_or(0);
                        if std::str::from_utf8(&buf[..n])
                            .unwrap_or("")
                            .contains("FOCUS")
                        {
                            focus_c.store(true, Ordering::SeqCst);
                            if let Ok(g) = wake_c.lock()
                                && let Some(cb) = g.as_ref()
                            {
                                cb();
                            }
                        }
                    }
                }
            });

        Some(MutexGuard {
            path: gui_sock,
            stop,
            focus_req,
            wake_cb,
        })
    }

    pub fn acquire_tray_daemon() -> Option<(MutexGuard, EventGuard)> {
        let gui_sock = sock_path("gui");
        if gui_sock.exists() {
            if UnixStream::connect(&gui_sock).is_ok() {
                for _ in 0..50 {
                    if !gui_sock.exists() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            } else {
                let _ = std::fs::remove_file(&gui_sock);
            }
        }

        let tray_sock = sock_path("tray");
        let Ok(listener) = bind_or_signal(&tray_sock, b"PING\n") else {
            return None;
        };

        let stop = Arc::new(AtomicBool::new(false));
        let signaled = Arc::new(AtomicBool::new(false));
        let focus_req = Arc::new(AtomicBool::new(false));
        let wake_cb: WakeCb = Arc::new(Mutex::new(None));

        let stop_c = Arc::clone(&stop);
        let sig_c = Arc::clone(&signaled);
        let _ = thread::Builder::new()
            .name("openmouse-tray-ipc".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stop_c.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(mut st) = stream {
                        let mut buf = [0u8; 32];
                        let n = st.read(&mut buf).unwrap_or(0);
                        if std::str::from_utf8(&buf[..n])
                            .unwrap_or("")
                            .contains("QUIT")
                        {
                            sig_c.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                }
            });

        Some((
            MutexGuard {
                path: tray_sock,
                stop,
                focus_req,
                wake_cb,
            },
            EventGuard(signaled),
        ))
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--selftest") {
        let drv = open_first_or_offline();
        let connected = drv.is_connected();
        let mut reader = mouse_audio::PeakReader::new(mouse_core::AudioSource::SystemOutput);
        let sample = reader.sample(1.25);
        println!(
            "selftest ok (driver={}, chip={}, connected={}, buttons={}, audio_avail={})",
            drv.identity().name,
            drv.identity().chip,
            connected,
            drv.capabilities().button_defs.len(),
            sample.available
        );
        return Ok(());
    }

    if args.iter().any(|a| a == "--tray") {
        run_headless_tray();
        return Ok(());
    }

    let Some(gui_guard) = app_ipc::acquire_gui_or_wake_existing() else {
        return Ok(());
    };

    let tray = match TrayController::new() {
        Ok(t) => Some(t),
        Err(e) => {
            eprintln!("Warning: could not initialize system tray: {e}");
            None
        }
    };

    let saved_win = load_app_state();
    let init_w = saved_win.window_width.clamp(960.0, 3840.0);
    let init_h = saved_win.window_height.clamp(660.0, 2160.0);
    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("io.openmouse.OpenMouse")
        .with_inner_size([init_w, init_h])
        .with_min_inner_size([960.0, 660.0])
        .with_maximized(saved_win.window_maximized);
    if let (Some(wx), Some(wy)) = (saved_win.window_x, saved_win.window_y)
        && wx.is_finite()
        && wy.is_finite()
        && wx > -4000.0
        && wy > -4000.0
        && wx < 8000.0
        && wy < 4000.0
    {
        viewport = viewport.with_position(egui::Pos2::new(wx, wy));
    }
    if let Ok((rgba, width, height)) = load_app_icon_rgba() {
        viewport = viewport.with_icon(egui::IconData {
            rgba,
            width,
            height,
        });
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let mut gui_guard = Some(gui_guard);
    eframe::run_native(
        "OpenMouse",
        options,
        Box::new(move |cc| Ok(Box::new(OpenMouseApp::new(cc, tray, gui_guard.take())))),
    )
}

/// Zero-OpenGL headless tray daemon (~few MB RAM) for sound-reactive lighting & quick tray control.
fn run_headless_tray() {
    let Some((tray_guard, quit_ev)) = app_ipc::acquire_tray_daemon() else {
        return;
    };

    let mut tray = match TrayController::new() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("Tray daemon error: {e}");
            return;
        }
    };

    let mut saved = load_app_state();
    let helper = open_first_or_offline();
    let mut state_snap = offline_default_state();
    if let (Some(h), Some(c)) = (&saved.last_header_hex, &saved.last_config_hex)
        && let (Ok(hb), Ok(cb)) = (app::hex_decode_pub(h), app::hex_decode_pub(c))
        && let Some(snap) = gm320_state_from_config_bytes(&hb, &cb, &saved.ext_bindings)
    {
        state_snap = snap;
    }
    if let Some(d) = &saved.draft_config_hex
        && let Ok(db) = app::hex_decode_pub(d)
        && let Some(snap) =
            gm320_state_from_config_bytes(&state_snap.header_bytes, &db, &saved.ext_bindings)
    {
        state_snap = snap;
    }
    if saved.sound_reactive_active {
        state_snap.led_mode_id = MODE_SOUND_REACTIVE;
    }

    let (cmd_tx, cmd_rx) = mpsc::channel::<BgCommand>();
    let (evt_tx, evt_rx) = mpsc::channel::<BgEvent>();
    let stop_flag = Arc::new(AtomicBool::new(false));
    let hw_handle = spawn_hardware_worker(|| {}, cmd_rx, evt_tx, Arc::clone(&stop_flag));

    let mut connected = helper.is_connected();
    if connected {
        let _ = cmd_tx.send(BgCommand::Reload);
    }
    let sync_audio = |tx: &mpsc::Sender<BgCommand>, snap: &mouse_core::MouseStateSnapshot, s: &mouse_core::storage::AppState, conn: bool| {
        let mode = lookup_led_mode(snap.led_mode_id);
        let _ = tx.send(BgCommand::UpdateAudioReactive {
            active: (mode.audio_reactive || s.sound_reactive_active) && conn,
            source: s.audio_source,
            sound_mode: s.sound_mode,
            gain: s.audio_sensitivity,
            cycle_colors: snap.cycle_colors.clone(),
            cycle_mask: snap.cycle_mask,
            speed: snap.led_speed,
        });
    };
    sync_audio(&cmd_tx, &state_snap, &saved, connected);

    let mut reopen_gui = false;
    let mut active_before_sound =
        if state_snap.led_mode_id != MODE_LED_OFF && state_snap.led_mode_id != MODE_SOUND_REACTIVE
        {
            state_snap.led_mode_id
        } else {
            3
        };
    tray.set_state(
        state_snap.active_profile,
        state_snap.led_mode_id == MODE_SOUND_REACTIVE,
    );

    loop {
        pump_os_events();
        if quit_ev.is_signaled() {
            reopen_gui = false;
            break;
        }
        while let Ok(ev) = evt_rx.try_recv() {
            match ev {
                BgEvent::ConnectionChanged(now) => {
                    connected = now;
                    if now {
                        let _ = cmd_tx.send(BgCommand::Reload);
                    }
                    sync_audio(&cmd_tx, &state_snap, &saved, connected);
                }
                BgEvent::Loaded {
                    connected: c,
                    snapshot: Some(snap),
                    ..
                } => {
                    connected = c;
                    state_snap = snap;
                    if saved.sound_reactive_active {
                        state_snap.led_mode_id = MODE_SOUND_REACTIVE;
                    }
                    if state_snap.led_mode_id != MODE_LED_OFF
                        && state_snap.led_mode_id != MODE_SOUND_REACTIVE
                    {
                        active_before_sound = state_snap.led_mode_id;
                    }
                    tray.set_state(
                        state_snap.active_profile,
                        state_snap.led_mode_id == MODE_SOUND_REACTIVE,
                    );
                    sync_audio(&cmd_tx, &state_snap, &saved, connected);
                }
                _ => {}
            }
        }

        if let Some(act) = tray.poll_action() {
            match act {
                TrayAction::ToggleShowHide | TrayAction::ShowWindow => {
                    reopen_gui = true;
                    break;
                }
                TrayAction::SwitchProfile(p) => {
                    let orig = state_snap.clone();
                    let _ = helper.switch_profile_view(&mut state_snap, p);
                    saved.active_profile = p;
                    let _ = save_app_state(&saved);
                    tray.set_state(
                        state_snap.active_profile,
                        state_snap.led_mode_id == MODE_SOUND_REACTIVE,
                    );
                    if connected {
                        let _ = cmd_tx.send(BgCommand::Save {
                            draft: state_snap.clone(),
                            original: orig,
                            ext_dirty: false,
                        });
                    }
                }
                TrayAction::ToggleSoundReactive => {
                    let next = if state_snap.led_mode_id == MODE_SOUND_REACTIVE {
                        active_before_sound
                    } else {
                        if state_snap.led_mode_id != MODE_LED_OFF {
                            active_before_sound = state_snap.led_mode_id;
                        }
                        MODE_SOUND_REACTIVE
                    };
                    saved.sound_reactive_active = next == MODE_SOUND_REACTIVE;
                    let _ = save_app_state(&saved);
                    let p = LiveLightingParams {
                        mode_id: next,
                        speed: state_snap.led_speed,
                        brightness: state_snap.led_brightness,
                        rgb: Some(
                            state_snap
                                .dpi_stages
                                .get(state_snap.active_dpi_stage)
                                .map(|s| s.color)
                                .unwrap_or(RgbColor::new(255, 69, 82)),
                        ),
                        direction: state_snap.led_direction,
                        symmetry: state_snap.led_symmetry,
                        overwrite: state_snap.led_overwrite,
                        single_color: state_snap.led_single_color,
                        cycle_mask: state_snap.cycle_mask,
                        led_count: 11,
                    };
                    let _ = helper.apply_led_params(&mut state_snap, &p);
                    tray.set_state(
                        state_snap.active_profile,
                        state_snap.led_mode_id == MODE_SOUND_REACTIVE,
                    );
                    if connected && next != MODE_SOUND_REACTIVE {
                        let _ = cmd_tx.send(BgCommand::SendLiveLighting(p));
                    }
                    sync_audio(&cmd_tx, &state_snap, &saved, connected);
                }
                TrayAction::Quit => break,
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }

    let _ = cmd_tx.send(BgCommand::Shutdown);
    stop_flag.store(true, Ordering::Relaxed);
    drop(tray);
    let _ = hw_handle.join();
    drop(quit_ev);
    drop(tray_guard);

    if reopen_gui && let Some(exe) = current_app_executable() {
        let _ = std::process::Command::new(exe).spawn();
    }
}

pub fn current_app_executable() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(appimage) = std::env::var_os("APPIMAGE") {
        let p = std::path::PathBuf::from(appimage);
        if p.is_file() {
            return Some(p);
        }
    }
    std::env::current_exe().ok()
}

#[cfg(windows)]
fn pump_os_events() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    };
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(not(windows))]
fn pump_os_events() {}
