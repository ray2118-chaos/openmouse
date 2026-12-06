use crate::mouse_view::MouseViewState;
use crate::theme::{self as t, SWATCHES, blend_colors};
use crate::tray::{TrayAction, TrayController};
use crate::widgets::{
    glow_button, hex_badge, hex_color_edit_button, hline, red_slider, rounded_color_chip,
    status_dot, toggle_switch,
};
use crate::worker::{BgCommand, BgEvent, spawn_hardware_worker};
use eframe::egui::{self, Color32, RichText, Stroke};
use mouse_core::geometry::MouseShape;
use mouse_core::os_mouse::{
    MAX_LEVEL as OS_MAX, MIN_LEVEL as OS_MIN, clamp_level as clamp_os_level,
    get_mouse_sensitivity, get_scroll_speed, is_scroll_speed_supported, set_mouse_sensitivity,
    set_scroll_speed,
};
use mouse_core::storage::{AppState, load_app_state, save_app_state};
use mouse_core::{
    AudioSource, DeviceCapabilities, ExtendedButtonBinding, HardwareEvent, LiveLightingParams,
    MacroAction, MacroKind, MacroStep, MouseDriver, MouseStateSnapshot, RepeatMode, RgbColor,
    SoundReactiveMode,
};
use mouse_devices::gm320::constants::{MODE_LED_OFF, MODE_SOUND_REACTIVE, lookup_led_mode};
use mouse_devices::gm320::spawn_vendor_event_listener;
use mouse_devices::{gm320_state_from_config_bytes, offline_default_state, open_first_or_offline};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub fn hex_decode_pub(s: &str) -> Result<Vec<u8>, ()> {
    let clean = s.trim();
    if !clean.len().is_multiple_of(2) {
        return Err(());
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for i in (0..clean.len()).step_by(2) {
        let b = u8::from_str_radix(&clean[i..i + 2], 16).map_err(|_| ())?;
        out.push(b);
    }
    Ok(out)
}

fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

pub struct OpenMouseApp {
    caps: DeviceCapabilities,
    shape: &'static MouseShape,
    driver_helper: Box<dyn MouseDriver>,

    orig_state: MouseStateSnapshot,
    draft_state: MouseStateSnapshot,
    connected: bool,
    dirty: bool,
    ext_dirty: bool,

    tab_index: usize,
    auto_preview: bool,
    minimize_to_tray_on_close: bool,
    quitting: bool,
    spawn_tray_on_exit: bool,

    audio_source: AudioSource,
    sound_mode: SoundReactiveMode,
    audio_sensitivity: f32,
    audio_level: f32,
    audio_level_ui: f32,

    os_sensitivity: u8,
    orig_os_sensitivity: u8,
    os_scroll_speed: u8,
    orig_os_scroll_speed: u8,

    macro_key_idx: usize,
    macro_delay_ms: u16,
    led_hex_buf: String,
    saved_swatches: [RgbColor; 8],
    status_line: String,
    info_banner: String,
    permission_denied_path: Option<String>,
    perm_fix_in_flight: bool,
    perm_fix_rx: Option<mpsc::Receiver<Result<(), String>>>,

    mouse_view: MouseViewState,
    tray: Option<TrayController>,
    gui_guard: Option<crate::app_ipc::MutexGuard>,
    bg_tx: mpsc::Sender<BgCommand>,
    bg_rx: mpsc::Receiver<BgEvent>,
    stop_flag: Arc<AtomicBool>,
    hw_handle: Option<JoinHandle<()>>,
    last_frame: Instant,
    next_sync_at: Option<Instant>,
    active_led_before_off: u8,
    window_width: f32,
    window_height: f32,
    window_maximized: bool,
    window_x: Option<f32>,
    window_y: Option<f32>,
}

impl OpenMouseApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        tray: Option<TrayController>,
        gui_guard: Option<crate::app_ipc::MutexGuard>,
    ) -> Self {
        t::install_fonts_and_style(&cc.egui_ctx);

        let helper = open_first_or_offline();
        let caps = helper.capabilities().clone();
        let shape = helper.shape();
        let connected_init = helper.is_connected();

        let saved: AppState = load_app_state();
        let mut orig_state = offline_default_state();
        if let (Some(h_hex), Some(c_hex)) = (&saved.last_header_hex, &saved.last_config_hex)
            && let (Ok(hb), Ok(cb)) = (hex_decode_pub(h_hex), hex_decode_pub(c_hex))
            && let Some(snap) = gm320_state_from_config_bytes(&hb, &cb, &saved.ext_bindings)
        {
            orig_state = snap;
        }
        orig_state.ext_bindings = saved.ext_bindings.clone();

        let mut draft_state = orig_state.clone();
        let mut dirty = false;
        if let Some(d_hex) = &saved.draft_config_hex
            && let Ok(db) = hex_decode_pub(d_hex)
            && let Some(dsnap) =
                gm320_state_from_config_bytes(&orig_state.header_bytes, &db, &saved.ext_bindings)
        {
            dirty = dsnap.raw_config != orig_state.raw_config;
            draft_state = dsnap;
        }
        let _ = helper.switch_profile_view(&mut orig_state, saved.active_profile.min(3));
        let _ = helper.switch_profile_view(&mut draft_state, saved.active_profile.min(3));
        if saved.sound_reactive_active {
            draft_state.led_mode_id = MODE_SOUND_REACTIVE;
        }
        let mut saved_swatches = [RgbColor::new(255, 69, 82); 8];
        for i in 0..8 {
            let hx = saved
                .saved_swatches
                .get(i)
                .map(|s| s.as_str())
                .unwrap_or(SWATCHES[i]);
            saved_swatches[i] = RgbColor::from_hex(hx)
                .unwrap_or_else(|_| RgbColor::from_hex(SWATCHES[i]).unwrap());
        }

        let (cmd_tx, cmd_rx) = mpsc::channel::<BgCommand>();
        let (evt_tx, evt_rx) = mpsc::channel::<BgEvent>();
        let stop_flag = Arc::new(AtomicBool::new(false));

        let ctx_hw = cc.egui_ctx.clone();
        let hw_handle = spawn_hardware_worker(
            move || ctx_hw.request_repaint(),
            cmd_rx,
            evt_tx.clone(),
            Arc::clone(&stop_flag),
        );

        let evt_tx_ff00 = evt_tx.clone();
        let ctx_ff00 = cc.egui_ctx.clone();
        spawn_vendor_event_listener(Arc::clone(&stop_flag), move |ev| {
            let _ = evt_tx_ff00.send(BgEvent::Hardware(ev));
            ctx_ff00.request_repaint();
        });

        if let Some(guard) = &gui_guard {
            let wake_ctx = cc.egui_ctx.clone();
            guard.set_wake(Box::new(move || wake_ctx.request_repaint()));
        }

        let os_sens = get_mouse_sensitivity().unwrap_or(clamp_os_level(saved.os_sensitivity));
        let os_scr = get_scroll_speed().unwrap_or(clamp_os_level(saved.os_scroll_speed));

        let win_w = saved.window_width.clamp(960.0, 3840.0);
        let win_h = saved.window_height.clamp(660.0, 2160.0);
        let win_max = saved.window_maximized;
        let win_x = saved.window_x;
        let win_y = saved.window_y;

        let mut mouse_view = MouseViewState {
            selected_btn: saved.selected_btn,
            sound_mode: saved.sound_mode,
            ..Default::default()
        };
        if mouse_view.selected_btn.is_empty() {
            mouse_view.selected_btn = "6".to_string();
        }

        let stage_hex = draft_state
            .dpi_stages
            .get(draft_state.active_dpi_stage)
            .map(|s| s.color.to_hex())
            .unwrap_or_else(|| "#ff4552".to_string());

        let app = Self {
            caps,
            shape,
            driver_helper: helper,
            orig_state,
            draft_state,
            connected: connected_init,
            dirty,
            ext_dirty: false,
            tab_index: saved.tab_index.min(2),
            auto_preview: saved.auto_preview,
            minimize_to_tray_on_close: saved.minimize_to_tray_on_close,
            quitting: false,
            spawn_tray_on_exit: false,
            audio_source: saved.audio_source,
            sound_mode: saved.sound_mode,
            audio_sensitivity: saved.audio_sensitivity,
            audio_level: 0.0,
            audio_level_ui: 0.0,
            os_sensitivity: os_sens,
            orig_os_sensitivity: os_sens,
            os_scroll_speed: os_scr,
            orig_os_scroll_speed: os_scr,
            macro_key_idx: 0,
            macro_delay_ms: 15,
            led_hex_buf: stage_hex,
            saved_swatches,
            status_line: if connected_init {
                "Reading GM320 flash...".to_string()
            } else {
                "Mouse disconnected · offline preview mode".to_string()
            },
            info_banner: String::new(),
            permission_denied_path: None,
            perm_fix_in_flight: false,
            perm_fix_rx: None,
            mouse_view,
            tray,
            gui_guard,
            bg_tx: cmd_tx,
            bg_rx: evt_rx,
            stop_flag,
            hw_handle: Some(hw_handle),
            last_frame: Instant::now(),
            next_sync_at: None,
            active_led_before_off: 3,
            window_width: win_w,
            window_height: win_h,
            window_maximized: win_max,
            window_x: win_x,
            window_y: win_y,
        };

        if connected_init {
            let _ = app.bg_tx.send(BgCommand::Reload);
        }
        app.push_audio_config();
        app
    }

    fn trigger_minimize_to_tray(&mut self, ctx: &egui::Context) {
        self.save_local_state();
        self.spawn_tray_on_exit = self.tray.is_some();
        self.quitting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn push_audio_config(&self) {
        let mode = lookup_led_mode(self.draft_state.led_mode_id);
        let _ = self.bg_tx.send(BgCommand::UpdateAudioReactive {
            active: mode.audio_reactive && self.connected,
            source: self.audio_source,
            sound_mode: self.sound_mode,
            gain: self.audio_sensitivity,
            cycle_colors: self.draft_state.cycle_colors.clone(),
            cycle_mask: self.draft_state.cycle_mask,
            speed: self.draft_state.led_speed,
        });
    }

    fn save_local_state(&self) {
        let st = AppState {
            tab_index: self.tab_index,
            selected_btn: self.mouse_view.selected_btn.clone(),
            auto_preview: self.auto_preview,
            minimize_to_tray_on_close: self.minimize_to_tray_on_close,
            audio_source: self.audio_source,
            sound_mode: self.sound_mode,
            sound_reactive_active: self.draft_state.led_mode_id == MODE_SOUND_REACTIVE,
            audio_sensitivity: self.audio_sensitivity,
            active_profile: self.draft_state.active_profile,
            os_sensitivity: self.os_sensitivity,
            os_scroll_speed: self.os_scroll_speed,
            saved_swatches: self.saved_swatches.iter().map(|c| c.to_hex()).collect(),
            window_width: self.window_width,
            window_height: self.window_height,
            window_maximized: self.window_maximized,
            window_x: self.window_x,
            window_y: self.window_y,
            last_header_hex: Some(hex_encode(&self.orig_state.header_bytes)),
            last_config_hex: Some(hex_encode(&self.orig_state.raw_config)),
            draft_config_hex: if self.dirty {
                Some(hex_encode(&self.draft_state.raw_config))
            } else {
                None
            },
            ext_bindings: self.draft_state.ext_bindings.clone(),
        };
        let _ = save_app_state(&st);
    }

    fn hw_dirty(&self) -> bool {
        self.draft_state.raw_config != self.orig_state.raw_config
            || self.draft_state.active_profile != self.orig_state.active_profile
            || self.ext_dirty
    }

    fn os_dirty(&self) -> bool {
        self.os_sensitivity != self.orig_os_sensitivity
            || self.os_scroll_speed != self.orig_os_scroll_speed
    }

    fn mark_dirty(&mut self) {
        self.dirty = self.hw_dirty() || self.os_dirty();
        if let Some(st) = self.draft_state.dpi_stages.get(self.draft_state.active_dpi_stage) {
            self.led_hex_buf = st.color.to_hex();
        }
        if self.draft_state.led_mode_id != MODE_LED_OFF {
            self.active_led_before_off = self.draft_state.led_mode_id;
        }
        self.save_local_state();
        self.push_audio_config();
    }

    fn current_live_params(&self) -> LiveLightingParams {
        let spec = lookup_led_mode(self.draft_state.led_mode_id);
        let single_col = self.draft_state.led_single_color && spec.uses_single_toggle;
        let uses_rgb = spec.uses_static_color || single_col;
        let rgb = if uses_rgb {
            self.draft_state
                .dpi_stages
                .get(self.draft_state.active_dpi_stage)
                .map(|s| s.color)
        } else {
            None
        };
        LiveLightingParams {
            mode_id: self.draft_state.led_mode_id,
            speed: self.draft_state.led_speed,
            brightness: if spec.uses_brightness {
                self.draft_state.led_brightness
            } else {
                7
            },
            rgb,
            direction: if spec.uses_direction {
                self.draft_state.led_direction
            } else {
                0
            },
            symmetry: if spec.uses_symmetry {
                self.draft_state.led_symmetry
            } else {
                false
            },
            overwrite: if spec.uses_overwrite {
                self.draft_state.led_overwrite
            } else {
                false
            },
            single_color: single_col,
            cycle_mask: self.draft_state.cycle_mask,
            led_count: 11,
        }
    }

    fn maybe_send_live_preview(&self) {
        if self.auto_preview && self.connected {
            let _ = self
                .bg_tx
                .send(BgCommand::SendLiveLighting(self.current_live_params()));
        }
    }

    fn process_bg_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.bg_rx.try_recv() {
            match ev {
                BgEvent::ConnectionChanged(now_conn) => {
                    if now_conn != self.connected {
                        self.connected = now_conn;
                        if now_conn {
                            let _ = self.bg_tx.send(BgCommand::Reload);
                        } else {
                            self.permission_denied_path = None;
                            self.status_line = "Mouse disconnected · offline preview mode".into();
                        }
                        self.push_audio_config();
                    }
                }
                BgEvent::Loaded {
                    connected,
                    snapshot,
                    status,
                    permission_denied_path,
                } => {
                    self.connected = connected;
                    self.status_line = status;
                    self.permission_denied_path = permission_denied_path;
                    if let Some(mut snap) = snapshot {
                        snap.ext_bindings = self.draft_state.ext_bindings.clone();
                        let ap = snap.active_profile;
                        let _ = self.driver_helper.switch_profile_view(&mut snap, ap);
                        let was_sound = self.draft_state.led_mode_id == MODE_SOUND_REACTIVE;
                        self.orig_state = snap.clone();
                        self.draft_state = snap;
                        if was_sound {
                            self.draft_state.led_mode_id = MODE_SOUND_REACTIVE;
                        }
                        self.dirty = false;
                        self.ext_dirty = false;
                        self.mark_dirty();
                    }
                }
                BgEvent::RuntimeSynced(mut synced) => {
                    synced.ext_bindings = self.orig_state.ext_bindings.clone();
                    let ap = synced.active_profile;
                    let _ = self.driver_helper.switch_profile_view(&mut synced, ap);
                    let prev_hw_led = self.orig_state.led_mode_id;
                    let was_sound = self.draft_state.led_mode_id == MODE_SOUND_REACTIVE;
                    self.orig_state = synced.clone();

                    // Always mirror live hardware changes (DPI, profile, LED) into draft UI immediately
                    if !self.dirty {
                        self.draft_state = synced;
                        if was_sound && synced_led_unchanged(prev_hw_led, self.orig_state.led_mode_id) {
                            self.draft_state.led_mode_id = MODE_SOUND_REACTIVE;
                        }
                    } else {
                        for (base, len) in [(0x10usize, 8usize), (0x28usize, 16usize)] {
                            if self.draft_state.raw_config.len() >= base + len
                                && synced.raw_config.len() >= base + len
                            {
                                self.draft_state.raw_config[base..base + len]
                                    .copy_from_slice(&synced.raw_config[base..base + len]);
                            }
                        }
                        self.draft_state.header_bytes = synced.header_bytes.clone();
                        self.draft_state.active_profile = synced.active_profile;
                        self.draft_state.buttons = synced.buttons;
                        self.draft_state.active_dpi_stage = synced.active_dpi_stage;
                        self.draft_state.polling_rate_hz = synced.polling_rate_hz;
                        if !(was_sound && synced_led_unchanged(prev_hw_led, synced.led_mode_id)) {
                            self.draft_state.led_mode_id = synced.led_mode_id;
                        }
                        self.draft_state.led_speed = synced.led_speed;
                        self.draft_state.led_brightness = synced.led_brightness;
                    }
                    if let Some(st) =
                        self.draft_state.dpi_stages.get(self.draft_state.active_dpi_stage)
                    {
                        self.led_hex_buf = st.color.to_hex();
                    }
                    self.dirty = self.hw_dirty() || self.os_dirty();
                    self.save_local_state();
                    self.push_audio_config();
                }
                BgEvent::Saved { snapshot, message } => {
                    let was_sound = self.draft_state.led_mode_id == MODE_SOUND_REACTIVE;
                    self.orig_state = snapshot.clone();
                    self.draft_state = snapshot;
                    if was_sound {
                        self.draft_state.led_mode_id = MODE_SOUND_REACTIVE;
                    }
                    self.orig_os_sensitivity = self.os_sensitivity;
                    self.orig_os_scroll_speed = self.os_scroll_speed;
                    self.ext_dirty = false;
                    self.dirty = false;
                    self.info_banner = message;
                    self.save_local_state();
                }
                BgEvent::Error(err) => {
                    self.info_banner = format!("Error: {err}");
                }
                BgEvent::Hardware(hev) => match hev {
                    HardwareEvent::ButtonEdge { .. } => {}
                    HardwareEvent::SyncRequested => {
                        self.next_sync_at = Some(Instant::now() + Duration::from_millis(180));
                        ctx.request_repaint_after(Duration::from_millis(190));
                    }
                },
                BgEvent::AudioLevel(lvl) => {
                    self.audio_level = lvl;
                    self.mouse_view.audio_level = lvl;
                }
            }
        }

        if let Some(due) = self.next_sync_at
            && Instant::now() >= due
        {
            self.next_sync_at = None;
            if self.connected {
                let _ = self
                    .bg_tx
                    .send(BgCommand::SyncRuntime(self.orig_state.clone()));
            }
        }

        let mut tray_acts = Vec::new();
        if let Some(tray) = &mut self.tray {
            tray.set_state(
                self.draft_state.active_profile,
                self.draft_state.led_mode_id == MODE_SOUND_REACTIVE,
            );
            while let Some(act) = tray.poll_action() {
                tray_acts.push(act);
            }
        }
        for act in tray_acts {
            match act {
                TrayAction::ToggleShowHide => {
                    let is_min = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
                    if is_min {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    } else {
                        self.trigger_minimize_to_tray(ctx);
                    }
                }
                TrayAction::ShowWindow => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayAction::SwitchProfile(p) => {
                    let _ = self
                        .driver_helper
                        .switch_profile_view(&mut self.draft_state, p);
                    self.mark_dirty();
                    if self.connected {
                        let _ = self.bg_tx.send(BgCommand::Save {
                            draft: self.draft_state.clone(),
                            original: self.orig_state.clone(),
                            ext_dirty: self.ext_dirty,
                        });
                    }
                }
                TrayAction::ToggleSoundReactive => {
                    let next_mode = if self.draft_state.led_mode_id == MODE_SOUND_REACTIVE {
                        self.active_led_before_off
                    } else {
                        if self.draft_state.led_mode_id != MODE_LED_OFF {
                            self.active_led_before_off = self.draft_state.led_mode_id;
                        }
                        MODE_SOUND_REACTIVE
                    };
                    let mut p = self.current_live_params();
                    p.mode_id = next_mode;
                    let _ = self.driver_helper.apply_led_params(&mut self.draft_state, &p);
                    self.mark_dirty();
                    if next_mode != MODE_SOUND_REACTIVE {
                        self.maybe_send_live_preview();
                    }
                }
                TrayAction::Quit => {
                    self.quitting = true;
                    self.spawn_tray_on_exit = false;
                    self.save_local_state();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn ensure_ext_binding(&mut self, func_code: u8) -> usize {
        let slot = self
            .caps
            .button_defs
            .iter()
            .find(|b| b.ui_id == self.mouse_view.selected_btn)
            .map(|b| b.slot)
            .unwrap_or(0);
        let prof = self.draft_state.active_profile;
        let raw_code = self
            .draft_state
            .buttons
            .iter()
            .find(|b| b.ui_id == self.mouse_view.selected_btn)
            .map(|b| b.raw_code)
            .unwrap_or(func_code);
        if let Some(pos) = self
            .draft_state
            .ext_bindings
            .iter()
            .position(|e| e.profile == prof && e.slot == slot)
        {
            self.draft_state.ext_bindings[pos].button_code = raw_code;
            return pos;
        }
        self.draft_state.ext_bindings.push(ExtendedButtonBinding {
            profile: prof,
            slot,
            button_code: raw_code,
            label: String::new(),
            media_usage: 0,
            repeat_mode: RepeatMode::Once,
            repeat_count: 1,
            steps: Vec::new(),
        });
        self.draft_state.ext_bindings.len() - 1
    }

    fn remove_ext_binding_for_selected(&mut self) {
        let slot = self
            .caps
            .button_defs
            .iter()
            .find(|b| b.ui_id == self.mouse_view.selected_btn)
            .map(|b| b.slot)
            .unwrap_or(0);
        let prof = self.draft_state.active_profile;
        let before = self.draft_state.ext_bindings.len();
        self.draft_state
            .ext_bindings
            .retain(|e| !(e.profile == prof && e.slot == slot));
        if self.draft_state.ext_bindings.len() != before {
            self.ext_dirty = true;
        }
    }

    fn show_buttons_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Mouse Profile").size(15.5).color(t::TEXT_2));
        ui.horizontal(|ui| {
            for (idx, pname) in self.caps.profile_names.iter().enumerate() {
                let checked = self.draft_state.active_profile == idx;
                if animated_pill_button(ui, pname, checked).clicked() && !checked {
                    let _ = self
                        .driver_helper
                        .switch_profile_view(&mut self.draft_state, idx);
                    self.mark_dirty();
                }
            }
        });
        hline(ui);

        let sel_id = self.mouse_view.selected_btn.clone();
        let bdef = self
            .caps
            .button_defs
            .iter()
            .find(|b| b.ui_id == sel_id)
            .copied()
            .unwrap_or(self.caps.button_defs[0]);
        let btn_snap = self
            .draft_state
            .buttons
            .iter()
            .find(|b| b.ui_id == bdef.ui_id)
            .cloned();
        let cur_func = btn_snap.as_ref().map(|b| b.func_code).unwrap_or(0x21);

        ui.horizontal(|ui| {
            hex_badge(ui, bdef.ui_id);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(bdef.name).size(16.5).strong().color(t::TEXT));
                ui.label(
                    RichText::new(format!(
                        "{} · Slot {}",
                        self.caps.profile_names[self.draft_state.active_profile], bdef.slot
                    ))
                    .size(12.5)
                    .color(t::TEXT_3),
                );
            });
        });

        ui.add_space(6.0);
        ui.label(RichText::new("Onboard hardware function").color(t::TEXT_2));
        let cur_func_label = self
            .caps
            .button_functions
            .iter()
            .find(|f| f.code == cur_func)
            .map(|f| f.name.to_string())
            .unwrap_or_else(|| "Custom".to_string());
        let mut chosen_func = None;
        egui::ComboBox::from_id_salt("btn_func_combo")
            .width(ui.available_width() - 8.0)
            .selected_text(cur_func_label)
            .show_ui(ui, |ui| {
                for f in self.caps.button_functions {
                    if ui.selectable_label(f.code == cur_func, f.name).clicked() {
                        chosen_func = Some(f.code);
                    }
                }
            });
        if let Some(c) = chosen_func {
            self.driver_helper
                .apply_button_func(&mut self.draft_state, bdef.ui_id, c);
            if c == 0x2F {
                let pos = self.ensure_ext_binding(c);
                if self.draft_state.ext_bindings[pos].media_usage == 0 {
                    self.draft_state.ext_bindings[pos].media_usage = self.caps.media_keys[0].usage;
                }
                let usage = self.draft_state.ext_bindings[pos].media_usage;
                self.draft_state.ext_bindings[pos].label = self
                    .caps
                    .media_keys
                    .iter()
                    .find(|m| m.usage == usage)
                    .map(|m| m.name.to_string())
                    .unwrap_or_else(|| "Media".into());
                self.ext_dirty = true;
            } else if matches!(c, 0x2D | 0x3E | 0x3F) {
                let pos = self.ensure_ext_binding(c);
                self.draft_state.ext_bindings[pos].repeat_mode = match c {
                    0x2D => RepeatMode::Once,
                    0x3F => RepeatMode::Hold,
                    _ => RepeatMode::Toggle,
                };
                self.ext_dirty = true;
            } else {
                self.remove_ext_binding_for_selected();
            }
            self.mark_dirty();
        }

        if cur_func == 0x2F {
            ui.add_space(6.0);
            ui.label(RichText::new("Media / consumer action").color(t::TEXT_2));
            let pos = self.ensure_ext_binding(0x2F);
            let cur_usage = self.draft_state.ext_bindings[pos].media_usage;
            let cur_name = self
                .caps
                .media_keys
                .iter()
                .find(|m| m.usage == cur_usage)
                .map(|m| m.name.to_string())
                .unwrap_or_else(|| "Select media action".into());
            let mut next_media = None;
            egui::ComboBox::from_id_salt("media_combo")
                .width(ui.available_width() - 8.0)
                .selected_text(cur_name)
                .show_ui(ui, |ui| {
                    for mk in self.caps.media_keys {
                        if ui.selectable_label(mk.usage == cur_usage, mk.name).clicked() {
                            next_media = Some((mk.usage, mk.name));
                        }
                    }
                });
            if let Some((u, name)) = next_media {
                self.draft_state.ext_bindings[pos].media_usage = u;
                self.draft_state.ext_bindings[pos].label = name.to_string();
                self.ext_dirty = true;
                self.mark_dirty();
            }
        } else if matches!(cur_func, 0x2D | 0x3E | 0x3F) {
            ui.add_space(6.0);
            ui.label(RichText::new("Shortcut / single key / macro builder").color(t::TEXT_2));
            let pos = self.ensure_ext_binding(cur_func);
            let mut changed_macro = false;

            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("shortcut_combo")
                    .selected_text("Load OS shortcut preset...")
                    .show_ui(ui, |ui| {
                        for (sname, keys) in self.caps.shortcut_presets {
                            if ui.selectable_label(false, *sname).clicked() {
                                let mut steps = Vec::new();
                                for (i, kname) in keys.iter().enumerate() {
                                    if let Some(ku) =
                                        self.caps.key_usages.iter().find(|k| k.name == *kname)
                                    {
                                        steps.push(MacroStep {
                                            kind: MacroKind::Key,
                                            code: ku.usage,
                                            action: MacroAction::Down,
                                            delay_ms: if i + 1 == keys.len() {
                                                self.macro_delay_ms
                                            } else {
                                                6
                                            },
                                            dx: 0,
                                            dy: 0,
                                        });
                                    }
                                }
                                for kname in keys.iter().rev() {
                                    if let Some(ku) =
                                        self.caps.key_usages.iter().find(|k| k.name == *kname)
                                    {
                                        steps.push(MacroStep {
                                            kind: MacroKind::Key,
                                            code: ku.usage,
                                            action: MacroAction::Up,
                                            delay_ms: 6,
                                            dx: 0,
                                            dy: 0,
                                        });
                                    }
                                }
                                self.draft_state.ext_bindings[pos].steps = steps;
                                self.draft_state.ext_bindings[pos].label = sname
                                    .split(" (")
                                    .next()
                                    .unwrap_or("Shortcut")
                                    .to_string();
                                changed_macro = true;
                            }
                        }
                    });
                ui.add_enabled_ui(cur_func == 0x2D, |ui| {
                    let mut rep = self.draft_state.ext_bindings[pos].repeat_count as i32;
                    if ui
                        .add(egui::DragValue::new(&mut rep).range(1..=255).prefix("x"))
                        .changed()
                    {
                        self.draft_state.ext_bindings[pos].repeat_count = rep as u16;
                        changed_macro = true;
                    }
                });
            });

            ui.horizontal(|ui| {
                let sel_kname = self
                    .caps
                    .key_usages
                    .get(self.macro_key_idx)
                    .map(|k| k.name)
                    .unwrap_or("A");
                egui::ComboBox::from_id_salt("macro_key_combo")
                    .selected_text(sel_kname)
                    .show_ui(ui, |ui| {
                        for (i, ku) in self.caps.key_usages.iter().enumerate() {
                            if ui.selectable_label(i == self.macro_key_idx, ku.name).clicked() {
                                self.macro_key_idx = i;
                            }
                        }
                    });
                let mut d = self.macro_delay_ms as i32;
                if ui
                    .add(egui::DragValue::new(&mut d).range(2..=2000).suffix(" ms"))
                    .changed()
                {
                    self.macro_delay_ms = d as u16;
                }
                if glow_button(ui, "+ Key Tap", false, true).clicked()
                    && let Some(ku) = self.caps.key_usages.get(self.macro_key_idx)
                {
                    self.draft_state.ext_bindings[pos].steps.push(MacroStep {
                        kind: MacroKind::Key,
                        code: ku.usage,
                        action: MacroAction::Down,
                        delay_ms: self.macro_delay_ms,
                        dx: 0,
                        dy: 0,
                    });
                    self.draft_state.ext_bindings[pos].steps.push(MacroStep {
                        kind: MacroKind::Key,
                        code: ku.usage,
                        action: MacroAction::Up,
                        delay_ms: self.macro_delay_ms,
                        dx: 0,
                        dy: 0,
                    });
                    self.draft_state.ext_bindings[pos].label = format!("Key: {}", ku.name);
                    changed_macro = true;
                }
            });

            ui.horizontal(|ui| {
                if glow_button(ui, "+ Mouse Click", false, true).clicked() {
                    self.draft_state.ext_bindings[pos].steps.push(MacroStep {
                        kind: MacroKind::Mouse,
                        code: 1,
                        action: MacroAction::Down,
                        delay_ms: self.macro_delay_ms,
                        dx: 0,
                        dy: 0,
                    });
                    self.draft_state.ext_bindings[pos].steps.push(MacroStep {
                        kind: MacroKind::Mouse,
                        code: 1,
                        action: MacroAction::Up,
                        delay_ms: self.macro_delay_ms,
                        dx: 0,
                        dy: 0,
                    });
                    changed_macro = true;
                }
                if glow_button(ui, "Undo", false, !self.draft_state.ext_bindings[pos].steps.is_empty())
                    .clicked()
                    && self.draft_state.ext_bindings[pos].steps.pop().is_some()
                {
                    changed_macro = true;
                }
                if glow_button(ui, "Clear", false, !self.draft_state.ext_bindings[pos].steps.is_empty())
                    .clicked()
                {
                    self.draft_state.ext_bindings[pos].steps.clear();
                    self.draft_state.ext_bindings[pos].label.clear();
                    changed_macro = true;
                }
            });

            let steps_txt = if self.draft_state.ext_bindings[pos].steps.is_empty() {
                "No steps yet — pick an OS shortcut or add keys.".to_string()
            } else {
                self.draft_state.ext_bindings[pos]
                    .steps
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let arrow = match s.action {
                            MacroAction::Down => "dn",
                            MacroAction::Up => "up",
                            MacroAction::Move => "xy",
                        };
                        let name = match s.kind {
                            MacroKind::Key => self
                                .caps
                                .key_usages
                                .iter()
                                .find(|k| k.usage == s.code)
                                .map(|k| k.name.to_string())
                                .unwrap_or_else(|| format!("Key {}", s.code)),
                            MacroKind::Mouse => format!("Mouse{}", s.code),
                            MacroKind::Xy => format!("XY({},{})", s.dx, s.dy),
                        };
                        format!("{}. {} {} ({}ms)", i + 1, name, arrow, s.delay_ms)
                    })
                    .collect::<Vec<_>>()
                    .join(" · ")
            };
            ui.label(RichText::new(steps_txt).monospace().size(12.5).color(t::TEXT_2));

            if changed_macro {
                self.ext_dirty = true;
                self.mark_dirty();
            }
        }

        ui.add_space(6.0);
        egui::Frame::new()
            .fill(t::SURFACE_2)
            .stroke(Stroke::new(1.0, t::LINE_STRONG))
            .corner_radius(4.0)
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(
                        "Left Click protection: each onboard profile must keep at least one Left Click.",
                    )
                    .size(12.5)
                    .color(t::TEXT_2),
                );
            });

        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "{} — all 8 buttons",
                self.caps.profile_names[self.draft_state.active_profile]
            ))
            .size(15.0)
            .color(t::TEXT_2),
        );
        let overview = self
            .caps
            .button_defs
            .iter()
            .map(|b| {
                let sum = self
                    .draft_state
                    .buttons
                    .iter()
                    .find(|bs| bs.ui_id == b.ui_id)
                    .map(|bs| bs.summary.as_str())
                    .unwrap_or("Default");
                format!("#{} {:<7} -> {}", b.ui_id, b.short_name, sum)
            })
            .collect::<Vec<_>>()
            .join("\n");
        ui.label(RichText::new(overview).monospace().size(14.5).color(t::TEXT));

        ui.add_space(6.0);
        if glow_button(
            ui,
            "Reset Active Profile Buttons to Factory Default",
            false,
            true,
        )
        .clicked()
        {
            self.driver_helper.reset_profile_buttons(&mut self.draft_state);
            self.ext_dirty = true;
            self.mark_dirty();
        }
    }

    fn show_lighting_tab(&mut self, ui: &mut egui::Ui) {
        let mut changed_lighting = false;

        ui.label(RichText::new("RGB Lighting").size(17.0).strong().color(t::TEXT));
        hline(ui);

        ui.label(RichText::new("Effect mode").color(t::TEXT_2));
        let cur_mode = lookup_led_mode(self.draft_state.led_mode_id);
        let mut picked_mode = None;
        egui::ComboBox::from_id_salt("led_mode_combo")
            .width(ui.available_width() - 8.0)
            .selected_text(format!("{}: {}", cur_mode.mode_id, cur_mode.name))
            .show_ui(ui, |ui| {
                for m in self.caps.led_modes {
                    let lbl = format!("{}: {}", m.mode_id, m.name);
                    if ui.selectable_label(m.mode_id == cur_mode.mode_id, lbl).clicked() {
                        picked_mode = Some(m.mode_id);
                    }
                }
            });
        if let Some(mid) = picked_mode {
            let mut p = self.current_live_params();
            p.mode_id = mid;
            let _ = self.driver_helper.apply_led_params(&mut self.draft_state, &p);
            changed_lighting = true;
        }

        let spec = lookup_led_mode(self.draft_state.led_mode_id);

        if spec.uses_direction {
            ui.add_space(6.0);
            ui.label(RichText::new("Flow direction").color(t::TEXT_2));
            ui.horizontal(|ui| {
                for &(did, dname) in self.caps.led_directions {
                    if did == 2 && !spec.uses_two_way {
                        continue;
                    }
                    let checked = self.draft_state.led_direction == did;
                    if animated_pill_button(ui, dname, checked).clicked() {
                        let mut p = self.current_live_params();
                        p.direction = did;
                        let _ = self.driver_helper.apply_led_params(&mut self.draft_state, &p);
                        changed_lighting = true;
                    }
                }
            });
        }

        if spec.uses_single_toggle || spec.uses_symmetry || spec.uses_overwrite {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let mut p = self.current_live_params();
                if spec.uses_single_toggle {
                    ui.label(RichText::new("Single color").color(t::TEXT_2));
                    if toggle_switch(ui, &mut p.single_color).changed() {
                        let _ = self.driver_helper.apply_led_params(&mut self.draft_state, &p);
                        changed_lighting = true;
                    }
                    ui.add_space(8.0);
                }
                if spec.uses_symmetry {
                    ui.label(RichText::new("Symmetry").color(t::TEXT_2));
                    if toggle_switch(ui, &mut p.symmetry).changed() {
                        let _ = self.driver_helper.apply_led_params(&mut self.draft_state, &p);
                        changed_lighting = true;
                    }
                    ui.add_space(8.0);
                }
                if spec.uses_overwrite {
                    ui.label(RichText::new("Overwrite").color(t::TEXT_2));
                    if toggle_switch(ui, &mut p.overwrite).changed() {
                        let _ = self.driver_helper.apply_led_params(&mut self.draft_state, &p);
                        changed_lighting = true;
                    }
                }
            });
        }

        if spec.uses_speed {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Animation speed").color(t::TEXT_2));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} / 5", self.draft_state.led_speed))
                            .monospace()
                            .color(t::TEXT),
                    );
                });
            });
            let mut spd = self.draft_state.led_speed;
            if red_slider(ui, &mut spd, 0..=5, Some(1.0)).changed() {
                let mut p = self.current_live_params();
                p.speed = spd;
                let _ = self.driver_helper.apply_led_params(&mut self.draft_state, &p);
                changed_lighting = true;
            }
        }

        if spec.uses_brightness {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Brightness").color(t::TEXT_2));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} / 7", self.draft_state.led_brightness))
                            .monospace()
                            .color(t::TEXT),
                    );
                });
            });
            let mut br = self.draft_state.led_brightness;
            if red_slider(ui, &mut br, 0..=7, Some(1.0)).changed() {
                let mut p = self.current_live_params();
                p.brightness = br;
                let _ = self.driver_helper.apply_led_params(&mut self.draft_state, &p);
                changed_lighting = true;
            }
        }

        let single_active = spec.uses_single_toggle && self.draft_state.led_single_color;
        let show_single_col = spec.uses_static_color || single_active;
        let show_cycle_pal = spec.uses_cycle_palette && !single_active;

        if show_single_col {
            ui.add_space(6.0);
            let st_idx = self.draft_state.active_dpi_stage;
            let title = if self.draft_state.led_mode_id == 0 {
                format!("Active DPI stage (S{}) color", st_idx + 1)
            } else {
                "Single / static color".to_string()
            };
            ui.label(RichText::new(title).color(t::TEXT_2));
            let cur_rgb = self
                .draft_state
                .dpi_stages
                .get(st_idx)
                .map(|s| s.color)
                .unwrap_or(RgbColor::new(255, 69, 82));
            let mut c_arr = [cur_rgb.r, cur_rgb.g, cur_rgb.b];
            ui.horizontal(|ui| {
                if hex_color_edit_button(ui, &mut c_arr, egui::vec2(34.0, 32.0)).changed() {
                    let _ = self.driver_helper.apply_stage_color(
                        &mut self.draft_state,
                        st_idx,
                        RgbColor::new(c_arr[0], c_arr[1], c_arr[2]),
                    );
                    changed_lighting = true;
                }
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.led_hex_buf)
                        .desired_width(96.0)
                        .font(egui::TextStyle::Monospace),
                );
                if resp.lost_focus() && let Ok(rgb) = RgbColor::from_hex(&self.led_hex_buf) {
                    let _ = self
                        .driver_helper
                        .apply_stage_color(&mut self.draft_state, st_idx, rgb);
                    changed_lighting = true;
                }
                ui.menu_button("Save Color", |ui| {
                    for slot_i in 0..8 {
                        if ui
                            .button(format!(
                                "Save to Slot {} ({})",
                                slot_i + 1,
                                self.saved_swatches[slot_i].to_hex()
                            ))
                            .clicked()
                        {
                            self.saved_swatches[slot_i] = cur_rgb;
                            self.save_local_state();
                            self.info_banner =
                                format!("Saved {} to swatch slot {}", cur_rgb.to_hex(), slot_i + 1);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Reset Swatches to Default").clicked() {
                        for i in 0..8 {
                            self.saved_swatches[i] = RgbColor::from_hex(SWATCHES[i]).unwrap();
                        }
                        self.save_local_state();
                        self.info_banner = "Saved color swatches reset to defaults.".into();
                        ui.close();
                    }
                });
            });
            ui.label(
                RichText::new("Saved colors (left-click: apply · right-click: save current)")
                    .size(11.5)
                    .color(t::TEXT_3),
            );
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                ui.horizontal_wrapped(|ui| {
                    for slot_i in 0..8 {
                        let rgb = self.saved_swatches[slot_i];
                        let col = Color32::from_rgb(rgb.r, rgb.g, rgb.b);
                        let resp =
                            rounded_color_chip(ui, col, egui::vec2(38.0, 36.0)).on_hover_text(
                                format!(
                                    "Slot {}: {}\nLeft-click: apply · Right-click: save {}",
                                    slot_i + 1,
                                    rgb.to_hex(),
                                    cur_rgb.to_hex()
                                ),
                            );
                        if resp.clicked() {
                            let _ = self
                                .driver_helper
                                .apply_stage_color(&mut self.draft_state, st_idx, rgb);
                            changed_lighting = true;
                        } else if resp.secondary_clicked() {
                            self.saved_swatches[slot_i] = cur_rgb;
                            self.save_local_state();
                            self.info_banner =
                                format!("Saved {} to swatch slot {}", cur_rgb.to_hex(), slot_i + 1);
                        }
                    }
                });
            });
        }

        if show_cycle_pal {
            ui.add_space(6.0);
            ui.label(RichText::new("7-color cycle palette").color(t::TEXT_2));
            ui.horizontal(|ui| {
                for idx in 0..7 {
                    let Some(c) = self.draft_state.cycle_colors.get(idx).copied() else {
                        continue;
                    };
                    ui.vertical(|ui| {
                        let mut arr = [c.r, c.g, c.b];
                        if hex_color_edit_button(ui, &mut arr, egui::vec2(32.0, 30.0)).changed() {
                            let _ = self.driver_helper.apply_cycle_color(
                                &mut self.draft_state,
                                idx,
                                RgbColor::new(arr[0], arr[1], arr[2]),
                            );
                            changed_lighting = true;
                        }
                        let on = ((self.draft_state.cycle_mask >> idx) & 1) != 0;
                        if animated_pill_button(ui, &(idx + 1).to_string(), on).clicked() {
                            let next = if on {
                                self.draft_state.cycle_mask & !(1 << idx)
                            } else {
                                self.draft_state.cycle_mask | (1 << idx)
                            };
                            if self
                                .driver_helper
                                .apply_cycle_mask(&mut self.draft_state, next)
                                .is_ok()
                            {
                                changed_lighting = true;
                            } else {
                                self.info_banner = "At least one cycle color must stay enabled.".into();
                            }
                        }
                    });
                }
            });
        }

        // Sound-reactive audio source panel (ONLY shown in Mode 13 Sound Reactive)
        if spec.audio_reactive {
            ui.add_space(6.0);
            hline(ui);
            ui.label(RichText::new("Sound reactive style").color(t::TEXT_2));
            ui.horizontal(|ui| {
                for sm in [
                    SoundReactiveMode::Wave,
                    SoundReactiveMode::Flicker,
                    SoundReactiveMode::Starlight,
                ] {
                    if animated_pill_button(ui, sm.label(), self.sound_mode == sm).clicked() {
                        self.sound_mode = sm;
                        self.mouse_view.sound_mode = sm;
                        self.save_local_state();
                        self.push_audio_config();
                    }
                }
            });
            ui.add_space(4.0);
            ui.label(RichText::new("Audio input source").color(t::TEXT_2));
            ui.horizontal(|ui| {
                for src in [AudioSource::SystemOutput, AudioSource::Microphone] {
                    if animated_pill_button(ui, src.label(), self.audio_source == src).clicked() {
                        self.audio_source = src;
                        self.save_local_state();
                        self.push_audio_config();
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Audio sensitivity").color(t::TEXT_2));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.2}x", self.audio_sensitivity))
                            .monospace()
                            .color(t::TEXT),
                    );
                });
            });
            if red_slider(ui, &mut self.audio_sensitivity, 0.4..=3.0, Some(0.05)).changed() {
                self.save_local_state();
                self.push_audio_config();
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Live input level").color(t::TEXT_3));
                ui.add(
                    egui::ProgressBar::new(self.audio_level_ui)
                        .fill(t::ACCENT)
                        .text(format!("{}%", (self.audio_level_ui * 100.0).round() as u8)),
                );
            });
        }

        // Button response per-button matrix (ONLY shown in Mode 12)
        if spec.uses_button_react {
            ui.add_space(6.0);
            hline(ui);
            ui.label(RichText::new("Button response effect (per button)").color(t::TEXT_2));
            let defs: Vec<_> = self.caps.button_defs.to_vec();
            for b in defs {
                let snap = self
                    .draft_state
                    .buttons
                    .iter()
                    .find(|bs| bs.ui_id == b.ui_id)
                    .cloned();
                let mut en = snap.as_ref().map(|s| s.react_enabled).unwrap_or(true);
                let mut rt = snap.as_ref().map(|s| s.react_type).unwrap_or(0);
                let active_btn = snap.as_ref().map(|s| (s.raw_code & 0x1F) != 0).unwrap_or(true);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("#{} {:<7}", b.ui_id, b.short_name))
                            .monospace()
                            .size(12.5)
                            .color(t::TEXT_2),
                    );
                    let mut react_changed = false;
                    ui.add_enabled_ui(active_btn, |ui| {
                        if toggle_switch(ui, &mut en).changed() {
                            react_changed = true;
                        }
                        ui.add_enabled_ui(en, |ui| {
                            let cur_name = self
                                .caps
                                .led_react_types
                                .iter()
                                .find(|(id, _)| *id == rt)
                                .map(|(_, n)| *n)
                                .unwrap_or("Cycle Breathing");
                            egui::ComboBox::from_id_salt(format!("react_cb_{}", b.ui_id))
                                .width(190.0)
                                .selected_text(cur_name)
                                .show_ui(ui, |ui| {
                                    for &(rid, rname) in self.caps.led_react_types {
                                        if ui.selectable_label(rt == rid, rname).clicked() {
                                            rt = rid;
                                            react_changed = true;
                                        }
                                    }
                                });
                        });
                    });
                    if react_changed {
                        let _ = self.driver_helper.apply_button_react(
                            &mut self.draft_state,
                            b.ui_id,
                            en,
                            rt,
                        );
                        self.mark_dirty();
                    }
                });
            }
        }

        ui.add_space(8.0);
        hline(ui);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Live preview").color(t::TEXT_2));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if toggle_switch(ui, &mut self.auto_preview).changed() {
                    self.save_local_state();
                }
            });
        });
        if glow_button(ui, "Send Live Preview Now", false, self.connected).clicked() {
            if self.connected {
                let _ = self
                    .bg_tx
                    .send(BgCommand::SendLiveLighting(self.current_live_params()));
            } else {
                self.info_banner = "Connect the GM320 mouse for live RAM preview.".into();
            }
        }

        if changed_lighting {
            self.mark_dirty();
            self.maybe_send_live_preview();
        }
    }

    fn show_performance_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("DPI & Polling Rate").size(17.0).strong().color(t::TEXT));
        hline(ui);

        ui.label(RichText::new("USB polling rate").color(t::TEXT_2));
        ui.horizontal(|ui| {
            for &hz in self.caps.polling_rates {
                let checked = self.draft_state.polling_rate_hz == hz;
                if animated_pill_button(ui, &format!("{hz} Hz"), checked).clicked() {
                    let _ = self.driver_helper.apply_polling_rate(&mut self.draft_state, hz);
                    self.mark_dirty();
                }
            }
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Rapid-fire repeat interval").color(t::TEXT_2));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} ms", self.draft_state.fire_ms))
                        .monospace()
                        .color(t::TEXT),
                );
            });
        });
        let mut fire = self.draft_state.fire_ms;
        if red_slider(ui, &mut fire, 8..=296, Some(8.0)).changed() {
            self.driver_helper.apply_fire_ms(&mut self.draft_state, fire);
            self.mark_dirty();
        }

        hline(ui);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Mouse sensitivity").color(t::TEXT_2));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} / 11", self.os_sensitivity))
                        .monospace()
                        .color(t::TEXT),
                );
            });
        });
        if red_slider(ui, &mut self.os_sensitivity, OS_MIN..=OS_MAX, Some(1.0)).changed() {
            let ok = set_mouse_sensitivity(self.os_sensitivity);
            self.mark_dirty();
            self.info_banner = if ok {
                format!("Mouse sensitivity -> {}/11", self.os_sensitivity)
            } else {
                "Could not apply OS mouse sensitivity on this desktop session".to_string()
            };
        }

        let scroll_supported = is_scroll_speed_supported();
        ui.add_enabled_ui(scroll_supported, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Scroll wheel speed").color(t::TEXT_2));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let lbl = if scroll_supported {
                        format!("{} / 11", self.os_scroll_speed)
                    } else {
                        "N/A".to_string()
                    };
                    ui.label(RichText::new(lbl).monospace().color(t::TEXT));
                });
            });
            if red_slider(ui, &mut self.os_scroll_speed, OS_MIN..=OS_MAX, Some(1.0)).changed() {
                let ok = set_scroll_speed(self.os_scroll_speed);
                self.mark_dirty();
                self.info_banner = if ok {
                    format!("Scroll wheel speed -> {}/11", self.os_scroll_speed)
                } else {
                    "Could not apply OS scroll speed on this desktop session".to_string()
                };
            }
        });

        // DPI stages placed cleanly at the bottom of the DPI & Polling tab
        hline(ui);
        ui.label(RichText::new("6 DPI Stages (200–12800 hardware steps)").color(t::TEXT_2));

        let stages_len = self.draft_state.dpi_stages.len();
        let dpi_max = self.caps.dpi_values.len().saturating_sub(1);
        for s in 0..stages_len {
            let st = self.draft_state.dpi_stages[s].clone();
            let active = self.draft_state.active_dpi_stage == s;
            let mut dpi_idx = self
                .caps
                .dpi_values
                .iter()
                .position(|&v| v == st.dpi)
                .unwrap_or(0);
            let mut en = st.enabled;
            let mut c_arr = [st.color.r, st.color.g, st.color.b];

            ui.horizontal(|ui| {
                if animated_pill_button(ui, &format!("S{}", s + 1), active).clicked() {
                    let _ = self
                        .driver_helper
                        .apply_active_dpi_stage(&mut self.draft_state, s);
                    self.mark_dirty();
                }
                if toggle_switch(ui, &mut en).changed() {
                    if self
                        .driver_helper
                        .apply_dpi_enabled(&mut self.draft_state, s, en)
                        .is_ok()
                    {
                        self.mark_dirty();
                    } else {
                        self.info_banner = "At least one DPI stage must remain enabled.".into();
                    }
                }
                // Compute safe remaining width inside inspector so nothing touches edges
                let slider_w = (ui.available_width() - 96.0).max(60.0);
                ui.allocate_ui(egui::vec2(slider_w, 26.0), |ui| {
                    if red_slider(ui, &mut dpi_idx, 0..=dpi_max, Some(1.0)).changed() {
                        let next_dpi = self.caps.dpi_values[dpi_idx];
                        let _ = self.driver_helper.apply_dpi(&mut self.draft_state, s, next_dpi);
                        self.mark_dirty();
                    }
                });
                ui.label(
                    RichText::new(format!("{:>5}", st.dpi))
                        .monospace()
                        .size(13.0)
                        .color(t::TEXT),
                );
                if hex_color_edit_button(ui, &mut c_arr, egui::vec2(28.0, 26.0)).changed() {
                    let _ = self.driver_helper.apply_stage_color(
                        &mut self.draft_state,
                        s,
                        RgbColor::new(c_arr[0], c_arr[1], c_arr[2]),
                    );
                    self.mark_dirty();
                    if active {
                        self.maybe_send_live_preview();
                    }
                }
            });
        }
    }
}

impl eframe::App for OpenMouseApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.0, 0.1);
        self.last_frame = now;

        // Smooth audio level bar interpolation
        self.audio_level_ui += (self.audio_level - self.audio_level_ui) * (dt * 14.0).min(1.0);

        let (cur_max, cur_min, outer_rect) = ctx.input(|i| {
            let vp = i.viewport();
            (
                vp.maximized.unwrap_or(self.window_maximized),
                vp.minimized.unwrap_or(false),
                vp.outer_rect,
            )
        });
        self.window_maximized = cur_max;
        if !cur_max && !cur_min {
            let sz = ctx.content_rect().size();
            if sz.x >= 960.0 && sz.y >= 660.0 {
                self.window_width = sz.x;
                self.window_height = sz.y;
            }
            if let Some(or) = outer_rect
                && or.left() > -4000.0
                && or.top() > -4000.0
                && or.width() > 200.0
            {
                self.window_x = Some(or.left());
                self.window_y = Some(or.top());
            }
        }

        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && self.minimize_to_tray_on_close
        {
            self.trigger_minimize_to_tray(&ctx);
        }

        if let Some(guard) = &self.gui_guard
            && guard.take_focus_request()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }

        self.process_bg_events(&ctx);
        self.poll_permission_fix();

        let cur_spec = lookup_led_mode(self.draft_state.led_mode_id);
        self.mouse_view.tick(dt, self.draft_state.led_speed);

        if self.draft_state.led_mode_id != MODE_LED_OFF || !self.mouse_view.flash_timers.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if self.next_sync_at.is_some() {
            ctx.request_repaint_after(Duration::from_millis(190));
        }

        // Bottom Status Bar (vector circle dot + truncated status + tray switch + glowing buttons)
        egui::Panel::bottom("statusbar")
            .exact_size(48.0)
            .frame(
                egui::Frame::new()
                    .fill(t::BG)
                    .stroke(Stroke::new(1.0, t::LINE))
                    .inner_margin(egui::Margin::symmetric(16, 8)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let dot_c = if self.connected { t::OK } else { t::WARN };
                    status_dot(ui, dot_c);

                    let right_reserve = 430.0;
                    let left_w = (ui.available_width() - right_reserve).max(120.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(left_w, 28.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&self.status_line).size(13.5).color(t::TEXT_2),
                                )
                                .truncate(),
                            );
                            if !self.info_banner.is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&self.info_banner)
                                            .size(13.0)
                                            .color(t::WARN),
                                    )
                                    .truncate(),
                                );
                            } else if self.dirty {
                                ui.label(
                                    RichText::new("· Unsaved changes")
                                        .size(13.0)
                                        .color(t::WARN),
                                );
                            }
                        },
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let hw_dirty = self.hw_dirty();
                        let os_dirty = self.os_dirty();
                        let save_active = (self.connected && hw_dirty) || os_dirty;
                        if glow_button(ui, "Save to Mouse", true, save_active).clicked() {
                            if os_dirty {
                                let ok_sens = set_mouse_sensitivity(self.os_sensitivity);
                                let ok_scr = set_scroll_speed(self.os_scroll_speed);
                                self.orig_os_sensitivity = self.os_sensitivity;
                                self.orig_os_scroll_speed = self.os_scroll_speed;
                                if !(self.connected && hw_dirty) {
                                    self.dirty = false;
                                    self.save_local_state();
                                    self.info_banner = if ok_sens || ok_scr {
                                        "Saved: mouse sensitivity & scroll speed".to_string()
                                    } else {
                                        "Saved OS pointer settings".to_string()
                                    };
                                }
                            }
                            if self.connected && hw_dirty {
                                if let Err(e) = self.driver_helper.validate(&self.draft_state) {
                                    self.info_banner = e.to_string();
                                } else {
                                    let _ = self.bg_tx.send(BgCommand::Save {
                                        draft: self.draft_state.clone(),
                                        original: self.orig_state.clone(),
                                        ext_dirty: self.ext_dirty,
                                    });
                                }
                            }
                        }

                        if glow_button(ui, "Discard", false, self.dirty).clicked() {
                            self.draft_state = self.orig_state.clone();
                            self.os_sensitivity = self.orig_os_sensitivity;
                            self.os_scroll_speed = self.orig_os_scroll_speed;
                            let _ = set_mouse_sensitivity(self.os_sensitivity);
                            let _ = set_scroll_speed(self.os_scroll_speed);
                            self.dirty = false;
                            self.ext_dirty = false;
                            self.mark_dirty();
                        }

                        if glow_button(ui, "Reload", false, self.connected).clicked() {
                            let _ = self.bg_tx.send(BgCommand::Reload);
                        }

                        ui.add_space(6.0);
                        if toggle_switch(ui, &mut self.minimize_to_tray_on_close).changed() {
                            self.save_local_state();
                        }
                        ui.label(
                            RichText::new("Tray on close")
                                .size(13.0)
                                .color(t::TEXT_3),
                        );
                    });
                });
            });

        // Right Inspector Panel (responsive width + consistent inner margins across all tabs)
        let panel_w = (ctx.content_rect().width() * 0.39).clamp(340.0, 445.0);
        egui::Panel::right("inspector")
            .exact_size(panel_w)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(t::SURFACE_1)
                    .stroke(Stroke::new(1.0, t::LINE)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(18, 16))
                            .show(ui, |ui| {
                                ui.set_width((panel_w - 42.0).max(260.0));
                                match self.tab_index.min(2) {
                                    0 => self.show_buttons_tab(ui),
                                    1 => self.show_lighting_tab(ui),
                                    _ => self.show_performance_tab(ui),
                                }
                            });
                    });
            });

        // Left Canvas Panel (Responsive Header + Animated Tabs + Vector Mouse)
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(t::BG).inner_margin(egui::Margin::symmetric(20, 14)))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("OpenMouse")
                            .font(egui::FontId::new(23.0, egui::FontFamily::Name(t::FONT_DISPLAY.into())))
                            .color(t::TEXT),
                    );
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if animated_pill_button(ui, cur_spec.name, false).clicked() {
                                self.tab_index = 1;
                            }
                            if animated_pill_button(
                                ui,
                                &format!("{} Hz", self.draft_state.polling_rate_hz),
                                false,
                            )
                            .clicked()
                            {
                                self.tab_index = 2;
                            }
                            let st_idx = self.draft_state.active_dpi_stage;
                            let st_dpi = self
                                .draft_state
                                .dpi_stages
                                .get(st_idx)
                                .map(|s| s.dpi)
                                .unwrap_or(1600);
                            if animated_pill_button(
                                ui,
                                &format!("{st_dpi} DPI (S{})", st_idx + 1),
                                false,
                            )
                            .clicked()
                            {
                                self.tab_index = 2;
                            }
                            let pname = self
                                .caps
                                .profile_names
                                .get(self.draft_state.active_profile)
                                .copied()
                                .unwrap_or("Office");
                            if animated_pill_button(ui, &format!("Profile: {pname}"), false)
                                .clicked()
                            {
                                self.tab_index = 0;
                            }
                        });
                    });
                });

                ui.add_space(10.0);
                // Tabs with smooth animated sliding red underline bar
                let tab_labels = ["Buttons & Macros", "Lighting", "DPI & Polling"];
                let mut tab_rects = [egui::Rect::NOTHING; 3];
                self.tab_index = self.tab_index.min(2);
                ui.horizontal(|ui| {
                    for (i, label) in tab_labels.into_iter().enumerate() {
                        let resp = tab_button_label(ui, label, self.tab_index == i);
                        tab_rects[i] = resp.rect;
                        if resp.clicked() {
                            self.tab_index = i;
                            self.save_local_state();
                        }
                        ui.add_space(10.0);
                    }
                });
                let active_r = tab_rects[self.tab_index];
                let anim_l = ui.ctx().animate_value_with_time(
                    ui.make_persistent_id("tab_ul_l"),
                    active_r.left() + 2.0,
                    0.16,
                );
                let anim_r = ui.ctx().animate_value_with_time(
                    ui.make_persistent_id("tab_ul_r"),
                    active_r.right() - 2.0,
                    0.16,
                );
                let ul_y = active_r.bottom() + 1.0;
                ui.painter().line_segment(
                    [egui::Pos2::new(anim_l, ul_y), egui::Pos2::new(anim_r, ul_y)],
                    Stroke::new(2.2, t::ACCENT),
                );
                hline(ui);

                self.show_linux_permission_banner(ui, &ctx);

                if let Some(clicked_id) = self.mouse_view.show(
                    ui,
                    self.shape,
                    self.caps.button_defs,
                    &self.draft_state,
                    cur_spec.audio_reactive,
                    cur_spec.uses_brightness,
                    cur_spec.uses_single_toggle,
                ) {
                    self.mouse_view.selected_btn = clicked_id;
                    if !(self.tab_index == 1 && self.draft_state.led_mode_id == 12) {
                        self.tab_index = 0;
                    }
                    self.save_local_state();
                }
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_local_state();
        self.stop_flag.store(true, Ordering::Relaxed);
        let _ = self.bg_tx.send(BgCommand::Shutdown);
        self.tray.take();
        if let Some(h) = self.hw_handle.take() {
            let _ = h.join();
        }
        drop(self.gui_guard.take());
        if self.spawn_tray_on_exit
            && let Some(exe) = crate::current_app_executable()
        {
            let _ = std::process::Command::new(exe).arg("--tray").spawn();
        }
    }
}

impl OpenMouseApp {
    fn poll_permission_fix(&mut self) {
        if let Some(rx) = &self.perm_fix_rx
            && let Ok(res) = rx.try_recv()
        {
            self.perm_fix_in_flight = false;
            self.perm_fix_rx = None;
            match res {
                Ok(()) => {
                    self.info_banner = "USB permissions updated. Reconnecting...".into();
                    let _ = self.bg_tx.send(BgCommand::Reload);
                }
                Err(err) => {
                    self.info_banner = err;
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn show_linux_permission_banner(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(ref path) = self.permission_denied_path.clone() else {
            return;
        };
        const RULES: &str = include_str!("../../../packaging/linux/60-openmouse.rules");

        ui.add_space(6.0);
        egui::Frame::new()
            .fill(t::ACCENT_TINT)
            .stroke(Stroke::new(1.0, t::ACCENT))
            .corner_radius(6.0)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Permission denied opening {path}. Linux requires a udev rule (60-openmouse.rules) for non-root mouse access."
                        ))
                        .size(12.5)
                        .color(t::TEXT),
                    );
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let fix_lbl = if self.perm_fix_in_flight {
                        "Applying udev rule..."
                    } else {
                        "Fix USB Permissions"
                    };
                    if glow_button(ui, fix_lbl, true, !self.perm_fix_in_flight).clicked() {
                        self.perm_fix_in_flight = true;
                        let (tx, rx) = mpsc::channel();
                        self.perm_fix_rx = Some(rx);
                        let wake_ctx = ctx.clone();
                        std::thread::Builder::new()
                            .name("openmouse-udev-fix".into())
                            .spawn(move || {
                                let res = install_linux_udev_rules(RULES);
                                let _ = tx.send(res);
                                wake_ctx.request_repaint();
                            })
                            .ok();
                    }
                    if glow_button(ui, "Copy sudo Command", false, true).clicked() {
                        let cmd = format!(
                            "printf '%s\\n' '{}' | sudo tee /etc/udev/rules.d/60-openmouse.rules >/dev/null && sudo udevadm control --reload-rules && sudo udevadm trigger --subsystem-match=hidraw --subsystem-match=usb",
                            RULES.trim_end().replace('\'', "'\\''")
                        );
                        ctx.copy_text(cmd);
                        self.info_banner =
                            "Copied udev install command to clipboard. Run in terminal, then click Reload."
                                .into();
                    }
                    if glow_button(ui, "Retry", false, true).clicked() {
                        let _ = self.bg_tx.send(BgCommand::Reload);
                    }
                });
            });
    }

    #[cfg(not(target_os = "linux"))]
    fn show_linux_permission_banner(&mut self, _ui: &mut egui::Ui, _ctx: &egui::Context) {}
}

#[cfg(target_os = "linux")]
fn install_linux_udev_rules(rules: &str) -> Result<(), String> {
    let script = format!(
        "cat <<'OPENMOUSE_RULES_EOF' > /etc/udev/rules.d/60-openmouse.rules\n{}\nOPENMOUSE_RULES_EOF\nchmod 0644 /etc/udev/rules.d/60-openmouse.rules\nudevadm control --reload-rules\nudevadm trigger --subsystem-match=hidraw --subsystem-match=usb || true",
        rules.trim_end()
    );
    let out = std::process::Command::new("pkexec")
        .args(["sh", "-c", &script])
        .output()
        .map_err(|e| format!("Could not launch pkexec: {e}. Use 'Copy sudo Command' instead."))?;
    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if stderr.is_empty() {
            Err("Permission setup was cancelled or failed.".to_string())
        } else {
            Err(format!("Permission setup failed: {stderr}"))
        }
    }
}

fn synced_led_unchanged(prev_hw: u8, now_hw: u8) -> bool {
    prev_hw == now_hw
}

fn animated_pill_button(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let id = ui.make_persistent_id(("pill", label));
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        egui::FontId::monospace(12.5),
        Color32::WHITE,
    );
    let desired = egui::vec2(galley.size().x + 20.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let anim_sel = ui.ctx().animate_bool_responsive(id, selected);
    let anim_hov = ui
        .ctx()
        .animate_bool_responsive(id.with("hov"), resp.hovered());
    let fill = blend_colors(
        blend_colors(t::BG, t::SURFACE_3, anim_hov * 0.85),
        t::ACCENT_TINT,
        anim_sel,
    );
    let stroke_c = blend_colors(
        blend_colors(t::LINE_STRONG, Color32::WHITE, anim_hov * 0.85),
        t::ACCENT,
        anim_sel,
    );
    let txt_c = blend_colors(
        blend_colors(t::TEXT_2, Color32::WHITE, anim_hov),
        Color32::WHITE,
        anim_sel,
    );
    let p = ui.painter();
    p.rect_filled(rect, 12.0, fill);
    p.rect_stroke(rect, 12.0, Stroke::new(1.0, stroke_c), egui::StrokeKind::Inside);
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::monospace(12.5),
        txt_c,
    );
    resp
}

fn tab_button_label(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let id = ui.make_persistent_id(("tab", label));
    let anim = ui.ctx().animate_bool_responsive(id, selected);
    let font = egui::FontId::new(15.5, egui::FontFamily::Name(t::FONT_DISPLAY.into()));
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE);
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(galley.size().x + 8.0, 28.0),
        egui::Sense::click(),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let hov = ui.ctx().animate_bool_responsive(id.with("hov"), resp.hovered());
    let col = blend_colors(
        blend_colors(t::TEXT_2, Color32::WHITE, hov),
        Color32::WHITE,
        anim,
    );
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, font, col);
    resp
}
