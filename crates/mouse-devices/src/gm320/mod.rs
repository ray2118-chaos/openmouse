pub mod config;
pub mod constants;
pub mod macros;

use config::Gm320Config;
use constants::{
    BUTTON_DEFS, CFG_START, CONFIG_USAGE, CONFIG_USAGE_PAGE, DEFAULT_OFFLINE_CONFIG,
    DEFAULT_OFFLINE_HEADER, EVENT_REPORT_ID, EVENT_USAGE_PAGE, MACRO_DATA_MAX, MACRO_DATA_START,
    MACRO_DESC_START, PRODUCT_IDS, PROFILE_NAMES, REPORT_ID, REPORT_LEN, VENDOR_ID,
    gm320_capabilities, lookup_button_by_slot, lookup_led_mode,
};
use hidapi::{HidApi, HidDevice};
use macros::encode_extended_tables;
use mouse_core::geometry::MouseShape;
use mouse_core::{
    ButtonSnapshot, CoreError, DeviceCapabilities, DeviceIdentity, DpiStageSnapshot,
    ExtendedButtonBinding, HardwareEvent, LiveLightingParams, MouseDriver, MouseStateSnapshot,
    Result, RgbColor,
};
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::thread;
use std::time::Duration;

static GM320_SHAPE: LazyLock<MouseShape> = LazyLock::new(|| {
    MouseShape::from_json_str(include_str!("../../assets/gm320_shape.json"))
        .expect("embedded gm320_shape.json must parse")
});

pub struct Gm320Driver {
    identity: DeviceIdentity,
    caps: DeviceCapabilities,
    dev: Option<HidDevice>,
}

impl Gm320Driver {
    pub fn find_first_identity() -> Option<DeviceIdentity> {
        let api = HidApi::new().ok()?;
        for &pid in PRODUCT_IDS {
            for info in api.device_list() {
                if info.vendor_id() == VENDOR_ID
                    && info.product_id() == pid
                    && info.usage_page() == CONFIG_USAGE_PAGE
                    && info.usage() == CONFIG_USAGE
                {
                    let name = info
                        .product_string()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("Ant Esports GM320")
                        .to_string();
                    return Some(DeviceIdentity {
                        vid: VENDOR_ID,
                        pid,
                        name,
                        chip: "Instant A825".to_string(),
                        chip_slug: "gm320".to_string(),
                        path: info.path().to_string_lossy().into_owned(),
                    });
                }
            }
        }
        None
    }

    pub fn new(identity: Option<DeviceIdentity>) -> Self {
        let id = identity.unwrap_or(DeviceIdentity {
            vid: VENDOR_ID,
            pid: PRODUCT_IDS[0],
            name: "Ant Esports GM320".to_string(),
            chip: "Instant A825".to_string(),
            chip_slug: "gm320".to_string(),
            path: String::new(),
        });
        Self {
            identity: id,
            caps: gm320_capabilities(),
            dev: None,
        }
    }

    pub fn offline_default_state() -> MouseStateSnapshot {
        let cfg = Gm320Config::from_slice(&DEFAULT_OFFLINE_CONFIG)
            .expect("DEFAULT_OFFLINE_CONFIG is valid 104B");
        Self::snapshot_from(&DEFAULT_OFFLINE_HEADER, &cfg, &[])
    }

    pub fn snapshot_from(
        hdr: &[u8],
        cfg: &Gm320Config,
        ext_bindings: &[ExtendedButtonBinding],
    ) -> MouseStateSnapshot {
        let prof = Self::header_active_profile(hdr);
        let buttons = BUTTON_DEFS
            .iter()
            .map(|b| {
                let raw_code = cfg.get_button_slot(b.slot, prof).unwrap_or(0);
                let func_code = Gm320Config::normalize_button_code(raw_code);
                let (react_enabled, react_type) = cfg.get_button_react(b.ui_id, prof).unwrap_or((true, 0));
                let ovr = ext_bindings
                    .iter()
                    .find(|e| e.profile == prof && e.slot == b.slot && (e.button_code & 0x1F) == (raw_code & 0x1F))
                    .map(|e| e.label.as_str())
                    .unwrap_or("");
                ButtonSnapshot {
                    ui_id: b.ui_id.to_string(),
                    slot: b.slot,
                    raw_code,
                    func_code,
                    react_enabled,
                    react_type,
                    summary: cfg.button_summary(b.ui_id, prof, ovr),
                }
            })
            .collect();

        let dpi_mask = cfg.get_dpi_enabled_mask();
        let dpi_stages = (0..6)
            .map(|s| DpiStageSnapshot {
                dpi: cfg.get_dpi(s).unwrap_or(1600),
                enabled: ((dpi_mask >> s) & 1) != 0,
                color: cfg.get_stage_color(s).unwrap_or(RgbColor::new(255, 0, 0)),
            })
            .collect();

        let (hw_mode_id, led_speed) = cfg.get_led_mode();
        let led_mode_id = if hw_mode_id == constants::HW_MODE_LED_OFF {
            constants::MODE_LED_OFF
        } else {
            hw_mode_id
        };
        let cycle_colors = (0..7)
            .map(|i| cfg.get_cycle_color(i).unwrap_or(RgbColor::new(255, 255, 255)))
            .collect();

        MouseStateSnapshot {
            header_bytes: hdr.to_vec(),
            raw_config: cfg.r.to_vec(),
            active_profile: prof,
            buttons,
            dpi_stages,
            active_dpi_stage: cfg.get_active_dpi_stage(),
            polling_rate_hz: cfg.get_polling_rate(),
            fire_ms: cfg.get_fire_ms(),
            led_mode_id,
            led_speed,
            led_brightness: cfg.get_brightness(),
            led_direction: cfg.get_led_direction(),
            led_symmetry: cfg.get_led_symmetry(),
            led_overwrite: cfg.get_led_overwrite(),
            led_single_color: cfg.get_led_single_color(),
            cycle_colors,
            cycle_mask: cfg.get_cycle_color_mask(),
            ext_bindings: ext_bindings.to_vec(),
        }
    }

    pub fn header_active_profile(hdr: &[u8]) -> usize {
        if hdr.len() < 2 {
            return 0;
        }
        ((hdr[1] >> 5) & 0x03) as usize
    }

    fn open_hid(&mut self) -> Result<&HidDevice> {
        if self.dev.is_none() {
            let fresh = Self::find_first_identity().ok_or_else(|| {
                CoreError::Hid(
                    "Ant Esports GM320 (30FA:1440 / 30FA:1040, usage_page=0xFF01) not found."
                        .to_string(),
                )
            })?;
            let api = HidApi::new().map_err(|e| CoreError::Hid(e.to_string()))?;
            let cpath = CString::new(fresh.path.as_str())
                .map_err(|e| CoreError::Hid(format!("Invalid HID path: {e}")))?;
            let hd = api.open_path(&cpath).map_err(|e| {
                let msg = e.to_string();
                if is_permission_denied_error(&fresh.path, &msg) {
                    CoreError::PermissionDenied {
                        path: fresh.path.clone(),
                        detail: msg,
                    }
                } else {
                    CoreError::Hid(msg)
                }
            })?;
            self.identity = fresh;
            self.dev = Some(hd);
        }
        Ok(self.dev.as_ref().expect("opened above"))
    }

    fn close_hid(&mut self) {
        self.dev = None;
    }

    fn set_feature(&mut self, pkt: &[u8; REPORT_LEN]) -> Result<()> {
        if pkt[0] != REPORT_ID {
            return Err(CoreError::Protocol("Invalid HID report ID".to_string()));
        }
        let dev = self.open_hid()?;
        if let Err(e) = dev.send_feature_report(pkt) {
            self.close_hid();
            return Err(CoreError::Hid(format!("SET_FEATURE failed: {e}")));
        }
        Ok(())
    }

    fn get_feature(&mut self) -> Result<[u8; REPORT_LEN]> {
        let dev = self.open_hid()?;
        let mut buf = [0u8; REPORT_LEN];
        buf[0] = REPORT_ID;
        match dev.get_feature_report(&mut buf) {
            Ok(n) if n >= 2 => Ok(buf),
            Ok(n) => {
                self.close_hid();
                Err(CoreError::Hid(format!("GET_FEATURE short read ({n} bytes)")))
            }
            Err(e) => {
                self.close_hid();
                Err(CoreError::Hid(format!("GET_FEATURE failed: {e}")))
            }
        }
    }

    #[inline]
    fn flash_pkt(cmd: u8, addr: usize, index: u8, last_idx: u8, val: u8) -> [u8; REPORT_LEN] {
        [
            REPORT_ID,
            0x18,
            cmd,
            index,
            (addr & 0xFF) as u8,
            ((addr >> 8) & 0xFF) as u8,
            val,
            last_idx,
        ]
    }

    fn read_block(&mut self, addr: usize, n: usize) -> Result<Vec<u8>> {
        if !(1..=8).contains(&n) || (n == 8 && !addr.is_multiple_of(8)) || addr >= 0x1000 {
            return Err(CoreError::Protocol(format!(
                "Invalid flash read request: addr=0x{addr:04x}, n={n}"
            )));
        }
        self.set_feature(&Self::flash_pkt(0x00, addr, 0, 0, 0))?;
        thread::sleep(Duration::from_millis(5));
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            self.set_feature(&Self::flash_pkt(0x05, addr, i as u8, (n - 1) as u8, 0))?;
            thread::sleep(Duration::from_millis(2));
            let raw = self.get_feature()?;
            out.push(raw[1]);
        }
        self.set_feature(&Self::flash_pkt(0x00, 0, 0, 0, 0))?;
        Ok(out)
    }

    fn read_range(&mut self, start: usize, len: usize) -> Result<Vec<u8>> {
        let mut buf = Vec::with_capacity(len);
        let mut addr = start;
        while addr < start + len {
            let chunk = (start + len - addr).min(8);
            buf.extend_from_slice(&self.read_block(addr, chunk)?);
            addr += 8;
        }
        Ok(buf)
    }

    fn write_and_verify_bytes(&mut self, addr: usize, data: &[u8]) -> Result<()> {
        if addr < 0x08 || addr + data.len() > MACRO_DATA_MAX {
            return Err(CoreError::Protocol(format!(
                "SAFETY BLOCKED: refusing write at 0x{addr:04x} (header 0x00..0x07 protected)"
            )));
        }
        if data.is_empty() || data.len() > 8 {
            return Err(CoreError::Protocol(format!(
                "Write chunk must be 1..8 bytes, got {}",
                data.len()
            )));
        }
        let last_idx = (data.len() - 1) as u8;
        for (i, &b) in data.iter().enumerate() {
            self.set_feature(&Self::flash_pkt(0x03, addr, i as u8, last_idx, b))?;
        }
        thread::sleep(Duration::from_millis(4));
        self.set_feature(&Self::flash_pkt(0x09, addr, 0, last_idx, 0))?;
        thread::sleep(Duration::from_millis(5));
        self.set_feature(&Self::flash_pkt(0x00, addr, 0, 0, 0))?;

        let readback = if addr.is_multiple_of(8) {
            self.read_block(addr, data.len())?
        } else {
            let base = addr - (addr % 8);
            let full = self.read_block(base, 8)?;
            full[(addr % 8)..(addr % 8) + data.len()].to_vec()
        };
        if readback != data {
            return Err(CoreError::Protocol(format!(
                "Flash verify mismatch at 0x{addr:04x}"
            )));
        }
        Ok(())
    }

    fn apply_flash(&mut self) -> Result<()> {
        self.set_feature(&Self::flash_pkt(0x10, 0, 0, 0, 0))?;
        thread::sleep(Duration::from_millis(60));
        self.set_feature(&Self::flash_pkt(0x00, 0, 0, 0, 0))?;
        thread::sleep(Duration::from_millis(40));
        Ok(())
    }

    fn read_header_and_config(&mut self) -> Result<(Vec<u8>, Gm320Config)> {
        let mut raw = self.read_range(0x00, 0x70)?;
        if raw[0] != 0x5A || raw[2] != 0xA5 {
            thread::sleep(Duration::from_millis(60));
            raw = self.read_range(0x00, 0x70)?;
        }
        if raw[0] != 0x5A || raw[2] != 0xA5 {
            return Err(CoreError::Protocol(format!(
                "Unexpected mouse flash header: {:02x?} (expected 5a ?? a5 ...)",
                &raw[..8]
            )));
        }
        let hdr = raw[..8].to_vec();
        let cfg = Gm320Config::from_slice(&raw[8..0x70])?;
        Ok((hdr, cfg))
    }

    fn set_active_profile_hw(&mut self, profile: usize) -> Result<()> {
        if profile >= 4 {
            return Err(CoreError::Protocol(format!("Invalid profile {profile}")));
        }
        let hdr = self.read_block(0x00, 8)?;
        if hdr[0] != 0x5A || hdr[2] != 0xA5 {
            return Err(CoreError::Protocol("Refusing profile switch: invalid header".into()));
        }
        let new_b1 = (hdr[1] & 0x9F) | (((profile as u8) & 0x03) << 5);
        if new_b1 != hdr[1] {
            self.set_feature(&Self::flash_pkt(0x03, 0x01, 0, 0, new_b1))?;
            thread::sleep(Duration::from_millis(4));
            self.set_feature(&Self::flash_pkt(0x09, 0x01, 0, 0, 0))?;
            thread::sleep(Duration::from_millis(5));
            self.set_feature(&Self::flash_pkt(0x00, 0x01, 0, 0, 0))?;
            let verify = self.read_block(0x00, 8)?;
            if verify[1] != new_b1 || verify[0] != hdr[0] || verify[2..] != hdr[2..] {
                return Err(CoreError::Protocol(
                    "Header verification failed during profile switch".into(),
                ));
            }
        }
        self.apply_flash()
    }

    fn write_extended_bindings(
        &mut self,
        bindings: &[ExtendedButtonBinding],
        poll_hz: u16,
    ) -> Result<()> {
        let (desc, blob, ptr_hdr) = encode_extended_tables(bindings, poll_hz)?;
        let mut b68 = self.read_block(0x68, 8)?;
        b68[6] = ptr_hdr[0];
        b68[7] = ptr_hdr[1];
        self.write_and_verify_bytes(0x68, &b68)?;
        self.write_and_verify_bytes(0x70, &ptr_hdr[2..10])?;
        for (i, chunk) in desc.chunks(8).enumerate() {
            self.write_and_verify_bytes(MACRO_DESC_START + i * 8, chunk)?;
        }
        for (i, chunk) in blob.chunks(8).enumerate() {
            self.write_and_verify_bytes(MACRO_DATA_START + i * 8, chunk)?;
        }
        self.apply_flash()
    }

    fn rebuild_snapshot_with_hdr(
        &self,
        hdr: &[u8],
        cfg: &Gm320Config,
        ext: &[ExtendedButtonBinding],
    ) -> MouseStateSnapshot {
        Self::snapshot_from(hdr, cfg, ext)
    }

    fn patched_header_profile(hdr: &[u8], profile: usize) -> Vec<u8> {
        let mut out = if hdr.len() >= 8 {
            hdr[..8].to_vec()
        } else {
            DEFAULT_OFFLINE_HEADER.to_vec()
        };
        out[1] = (out[1] & 0x9F) | (((profile as u8) & 0x03) << 5);
        out
    }
}

impl MouseDriver for Gm320Driver {
    fn identity(&self) -> &DeviceIdentity {
        &self.identity
    }

    fn capabilities(&self) -> &DeviceCapabilities {
        &self.caps
    }

    fn shape(&self) -> &'static MouseShape {
        &GM320_SHAPE
    }

    fn is_connected(&self) -> bool {
        Self::find_first_identity().is_some()
    }

    fn read_state(&mut self) -> Result<MouseStateSnapshot> {
        let (hdr, mut cfg) = self.read_header_and_config()?;
        if (cfg.b(0x1D) & 0x80) == 0 {
            cfg.s(0x1D, cfg.b(0x1D) | 0x80);
        }
        if (cfg.b(0x3A) & 0x0F) != 0x0B {
            cfg.s(0x3A, (cfg.b(0x3A) & 0xF0) | 0x0B);
        }
        Ok(Self::snapshot_from(&hdr, &cfg, &[]))
    }

    fn read_runtime_sync(&mut self, current: &MouseStateSnapshot) -> Result<Option<MouseStateSnapshot>> {
        let mut hdr = self.read_block(0x00, 8)?;
        if hdr[0] != 0x5A || hdr[2] != 0xA5 {
            thread::sleep(Duration::from_millis(40));
            hdr = self.read_block(0x00, 8)?;
        }
        if hdr[0] != 0x5A || hdr[2] != 0xA5 {
            return Err(CoreError::Protocol("Unexpected mouse flash header".into()));
        }
        let b18 = self.read_block(0x18, 8)?;
        let b30 = self.read_block(0x30, 8)?;
        let b38 = self.read_block(0x38, 8)?;

        let mut cfg = Gm320Config::from_slice(&current.raw_config)?;
        let mut changed = hdr != current.header_bytes;
        for (base, blk) in [(0x18usize, b18), (0x30usize, b30), (0x38usize, b38)] {
            let off = base - CFG_START;
            if cfg.r[off..off + 8] != blk[..] {
                cfg.r[off..off + 8].copy_from_slice(&blk);
                changed = true;
            }
        }
        if changed {
            Ok(Some(Self::snapshot_from(&hdr, &cfg, &current.ext_bindings)))
        } else {
            Ok(None)
        }
    }

    fn set_live_lighting(&mut self, params: &LiveLightingParams) -> Result<()> {
        if params.mode_id > constants::MODE_LED_OFF {
            return Err(CoreError::Protocol(format!(
                "LED mode out of range: {}",
                params.mode_id
            )));
        }
        let eff_mode = match params.mode_id {
            constants::MODE_SOUND_REACTIVE => 6,
            constants::MODE_LED_OFF => constants::HW_MODE_LED_OFF,
            m => m,
        };
        let spec = lookup_led_mode(if eff_mode == constants::HW_MODE_LED_OFF {
            constants::MODE_LED_OFF
        } else {
            eff_mode
        });
        let spd = params.speed.min(5);
        let bright = params.brightness.min(7);
        let bright_inv = 7 - bright;
        let mask7 = if (params.cycle_mask & 0x7F) == 0 {
            0x7F
        } else {
            params.cycle_mask & 0x7F
        };
        let b2 = 0x80 | mask7;
        let scolor = params.single_color && spec.uses_single_toggle;
        let hw_dir = if params.overwrite {
            3
        } else if eff_mode == 5 && (params.direction == 0 || params.direction == 1) {
            1 - params.direction
        } else {
            params.direction & 0x03
        };
        let count4 = params.led_count.min(0x0B) & 0x0F;
        let b4 = ((scolor as u8) << 7) | ((params.symmetry as u8) << 6) | ((hw_dir & 0x03) << 4) | count4;

        let pkt: [u8; REPORT_LEN] = match eff_mode {
            13 => [REPORT_ID, 0x13, b2, 0xF7, b4, bright_inv, 0x00, 0x00],
            2 => [REPORT_ID, 0x13, 0xFF, 0xA0, b4, bright_inv, 0x00, 0x00],
            12 => [
                REPORT_ID,
                0x13,
                b2,
                0x98 | (spd & 0x07),
                b4,
                bright_inv,
                0x00,
                0x00,
            ],
            _ => [
                REPORT_ID,
                0x13,
                b2,
                0x80 | ((eff_mode & 0x07) << 4) | (spd & 0x07),
                b4,
                bright_inv,
                if eff_mode >= 8 { 0x80 } else { 0x00 },
                0x00,
            ],
        };

        let target_rgb = if eff_mode == 2 {
            Some(params.rgb.unwrap_or(RgbColor::new(255, 255, 255)))
        } else if eff_mode == 13 {
            None
        } else {
            params.rgb
        };

        if let Some(c) = target_rgb {
            let r4 = 0x0F - ((c.r as f32 / 17.0).round().clamp(0.0, 15.0) as u8);
            let g4 = 0x0F - ((c.g as f32 / 17.0).round().clamp(0.0, 15.0) as u8);
            let b4c = 0x0F - ((c.b as f32 / 17.0).round().clamp(0.0, 15.0) as u8);
            for slot in (0u8..0x0B).step_by(2) {
                self.set_feature(&[
                    REPORT_ID,
                    0x14,
                    (slot << 4) | g4,
                    (r4 << 4) | b4c,
                    0,
                    0,
                    0,
                    0,
                ])?;
            }
        }
        self.set_feature(&pkt)
    }

    fn save_state(
        &mut self,
        draft: &MouseStateSnapshot,
        original: &MouseStateSnapshot,
        ext_dirty: bool,
    ) -> Result<String> {
        let draft_cfg = Gm320Config::from_slice(&draft.raw_config)?;
        let orig_cfg = Gm320Config::from_slice(&original.raw_config)?;
        draft_cfg.validate(false)?;

        let diffs = draft_cfg.diff_blocks(&orig_cfg);
        let mut notes = Vec::new();
        if !diffs.is_empty() {
            for (addr, blk) in &diffs {
                self.write_and_verify_bytes(*addr, blk)?;
            }
            notes.push("hardware settings".to_string());
        }
        if ext_dirty {
            self.write_extended_bindings(&draft.ext_bindings, draft.polling_rate_hz)?;
            notes.push(format!("{} extended binding(s)", draft.ext_bindings.len()));
        }
        if draft.active_profile != original.active_profile {
            self.set_active_profile_hw(draft.active_profile)?;
            notes.push(format!("profile {}", PROFILE_NAMES[draft.active_profile]));
        } else if !diffs.is_empty() {
            self.apply_flash()?;
        }
        if notes.is_empty() {
            Ok("No changes to write".to_string())
        } else {
            Ok(format!("Saved: {}", notes.join(", ")))
        }
    }

    fn reset_profile_buttons(&self, state: &mut MouseStateSnapshot) {
        if let Ok(mut cfg) = Gm320Config::from_slice(&state.raw_config) {
            let defaults = [
                ("1", 0x21u8),
                ("2", 0x23u8),
                ("3", 0x22u8),
                ("4", 0x26u8),
                ("5", 0x35u8),
                ("6", 0x29u8),
                ("7", 0x25u8),
                ("8", 0x24u8),
            ];
            for (uid, code) in defaults {
                let _ = cfg.set_button(uid, code, state.active_profile);
            }
            let p = state.active_profile;
            let exts: Vec<_> = state
                .ext_bindings
                .iter()
                .filter(|e| e.profile != p)
                .cloned()
                .collect();
            *state = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &exts);
        }
    }

    fn apply_button_func(&self, state: &mut MouseStateSnapshot, ui_id: &str, func_code: u8) {
        if let Ok(mut cfg) = Gm320Config::from_slice(&state.raw_config) {
            let _ = cfg.set_button_func(ui_id, func_code, state.active_profile);
            let snap = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &state.ext_bindings);
            *state = snap;
        }
    }

    fn apply_button_react(
        &self,
        state: &mut MouseStateSnapshot,
        ui_id: &str,
        enabled: bool,
        react_type: u8,
    ) -> Result<()> {
        let mut cfg = Gm320Config::from_slice(&state.raw_config)?;
        cfg.set_button_react(ui_id, enabled, react_type, state.active_profile)?;
        if let Ok(raw) = cfg.get_button(ui_id, state.active_profile)
            && let Some(def) = constants::lookup_button_by_id(ui_id)
        {
            for e in &mut state.ext_bindings {
                if e.profile == state.active_profile && e.slot == def.slot {
                    e.button_code = raw;
                }
            }
        }
        *state = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &state.ext_bindings);
        Ok(())
    }

    fn apply_dpi(&self, state: &mut MouseStateSnapshot, stage: usize, dpi: u32) -> Result<()> {
        let mut cfg = Gm320Config::from_slice(&state.raw_config)?;
        cfg.set_dpi(stage, dpi)?;
        *state = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &state.ext_bindings);
        Ok(())
    }

    fn apply_dpi_enabled(&self, state: &mut MouseStateSnapshot, stage: usize, enabled: bool) -> Result<()> {
        let mut cfg = Gm320Config::from_slice(&state.raw_config)?;
        let bit = 1u8 << stage;
        let cur = cfg.get_dpi_enabled_mask();
        let next = if enabled { cur | bit } else { cur & !bit };
        cfg.set_dpi_enabled_mask(next)?;
        if !enabled && cfg.get_active_dpi_stage() == stage {
            if let Some(first_on) = (0..6).find(|i| ((next >> i) & 1) != 0) {
                cfg.set_active_dpi_stage(first_on)?;
            }
        }
        *state = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &state.ext_bindings);
        Ok(())
    }

    fn apply_active_dpi_stage(&self, state: &mut MouseStateSnapshot, stage: usize) -> Result<()> {
        let mut cfg = Gm320Config::from_slice(&state.raw_config)?;
        let mask = cfg.get_dpi_enabled_mask();
        if ((mask >> stage) & 1) == 0 {
            cfg.set_dpi_enabled_mask(mask | (1 << stage))?;
        }
        cfg.set_active_dpi_stage(stage)?;
        *state = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &state.ext_bindings);
        Ok(())
    }

    fn apply_stage_color(&self, state: &mut MouseStateSnapshot, stage: usize, color: RgbColor) -> Result<()> {
        let mut cfg = Gm320Config::from_slice(&state.raw_config)?;
        cfg.set_stage_color(stage, color)?;
        *state = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &state.ext_bindings);
        Ok(())
    }

    fn apply_polling_rate(&self, state: &mut MouseStateSnapshot, hz: u16) -> Result<()> {
        let mut cfg = Gm320Config::from_slice(&state.raw_config)?;
        cfg.set_polling_rate(hz)?;
        *state = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &state.ext_bindings);
        Ok(())
    }

    fn apply_fire_ms(&self, state: &mut MouseStateSnapshot, ms: u16) {
        if let Ok(mut cfg) = Gm320Config::from_slice(&state.raw_config) {
            cfg.set_fire_ms(ms);
            *state = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &state.ext_bindings);
        }
    }

    fn apply_led_params(&self, state: &mut MouseStateSnapshot, params: &LiveLightingParams) -> Result<()> {
        let mut cfg = Gm320Config::from_slice(&state.raw_config)?;
        if params.mode_id == constants::MODE_SOUND_REACTIVE {
            let (cur_hw, _) = cfg.get_led_mode();
            let hw_mode = if cur_hw == constants::HW_MODE_LED_OFF {
                3
            } else {
                cur_hw
            };
            cfg.set_led_mode(hw_mode, Some(params.speed))?;
            *state = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &state.ext_bindings);
            state.led_mode_id = constants::MODE_SOUND_REACTIVE;
            state.led_speed = params.speed.min(5);
            return Ok(());
        }
        let cfg_mode = if params.mode_id == constants::MODE_LED_OFF {
            constants::HW_MODE_LED_OFF
        } else {
            params.mode_id
        };
        cfg.set_led_mode(cfg_mode, Some(params.speed))?;
        cfg.set_brightness(params.brightness);
        let spec = lookup_led_mode(params.mode_id);
        if spec.uses_direction {
            cfg.set_led_direction(params.direction);
        }
        if spec.uses_symmetry {
            cfg.set_led_symmetry(params.symmetry);
        }
        if spec.uses_overwrite {
            cfg.set_led_overwrite(params.overwrite);
        }
        if spec.uses_single_toggle {
            cfg.set_led_single_color(params.single_color);
        }
        *state = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &state.ext_bindings);
        Ok(())
    }

    fn apply_cycle_color(&self, state: &mut MouseStateSnapshot, idx: usize, color: RgbColor) -> Result<()> {
        let mut cfg = Gm320Config::from_slice(&state.raw_config)?;
        cfg.set_cycle_color(idx, color)?;
        *state = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &state.ext_bindings);
        Ok(())
    }

    fn apply_cycle_mask(&self, state: &mut MouseStateSnapshot, mask: u8) -> Result<()> {
        let mut cfg = Gm320Config::from_slice(&state.raw_config)?;
        cfg.set_cycle_color_mask(mask)?;
        *state = self.rebuild_snapshot_with_hdr(&state.header_bytes, &cfg, &state.ext_bindings);
        Ok(())
    }

    fn switch_profile_view(&self, state: &mut MouseStateSnapshot, profile: usize) -> Result<()> {
        if profile >= 4 {
            return Err(CoreError::Protocol(format!("Invalid profile {profile}")));
        }
        let cfg = Gm320Config::from_slice(&state.raw_config)?;
        let hdr = Self::patched_header_profile(&state.header_bytes, profile);
        *state = Self::snapshot_from(&hdr, &cfg, &state.ext_bindings);
        Ok(())
    }

    fn validate(&self, state: &MouseStateSnapshot) -> Result<()> {
        let cfg = Gm320Config::from_slice(&state.raw_config)?;
        cfg.validate(false)
    }
}

/// Spawns background reader thread listening on GM320 usage page 0xFF00 (report 0x06).
pub fn spawn_vendor_event_listener<F>(stop_flag: Arc<AtomicBool>, mut on_event: F) -> thread::JoinHandle<()>
where
    F: FnMut(HardwareEvent) + Send + 'static,
{
    thread::Builder::new()
        .name("gm320-ff00".into())
        .spawn(move || {
            let mut buf = [0u8; 64];
            while !stop_flag.load(Ordering::Relaxed) {
                let mut found_path: Option<CString> = None;
                let mut backoff_ticks = 8;
                if let Ok(api) = HidApi::new() {
                    'scan: for &pid in PRODUCT_IDS {
                        for info in api.device_list() {
                            if info.vendor_id() == VENDOR_ID
                                && info.product_id() == pid
                                && info.usage_page() == EVENT_USAGE_PAGE
                            {
                                found_path = Some(info.path().to_owned());
                                break 'scan;
                            }
                        }
                    }
                    if let Some(cpath) = found_path {
                        match api.open_path(&cpath) {
                            Ok(dev) => {
                                while !stop_flag.load(Ordering::Relaxed) {
                                    match dev.read_timeout(&mut buf, 250) {
                                        Ok(n) if n >= 3 && buf[0] == EVENT_REPORT_ID => {
                                            let code = buf[1];
                                            let value = buf[2];
                                            let pressed = (value & 0x80) == 0;
                                            if code == 0xF8 && pressed {
                                                on_event(HardwareEvent::ButtonEdge {
                                                    ui_id: "4",
                                                    pressed: true,
                                                });
                                                on_event(HardwareEvent::SyncRequested);
                                            } else if code == 0x03 && pressed {
                                                on_event(HardwareEvent::ButtonEdge {
                                                    ui_id: "5",
                                                    pressed: true,
                                                });
                                                on_event(HardwareEvent::SyncRequested);
                                            } else if (0xF0..=0xF7).contains(&code) && pressed {
                                                if let Some(bdef) =
                                                    lookup_button_by_slot(code - 0xF0)
                                                {
                                                    on_event(HardwareEvent::ButtonEdge {
                                                        ui_id: bdef.ui_id,
                                                        pressed: true,
                                                    });
                                                }
                                                on_event(HardwareEvent::SyncRequested);
                                            } else if (1..=0x0F).contains(&code) {
                                                on_event(HardwareEvent::SyncRequested);
                                            }
                                        }
                                        Ok(_) => {}
                                        Err(_) => break,
                                    }
                                }
                            }
                            Err(_) => {
                                backoff_ticks = 16;
                            }
                        }
                    }
                }
                for _ in 0..backoff_ticks {
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(200));
                }
            }
        })
        .expect("spawn gm320-ff00 thread")
}

#[cfg(target_os = "linux")]
fn is_permission_denied_error(path: &str, msg: &str) -> bool {
    if msg.to_ascii_lowercase().contains("permission denied") {
        return true;
    }
    matches!(
        std::fs::OpenOptions::new().read(true).write(true).open(path),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied
    )
}

#[cfg(not(target_os = "linux"))]
fn is_permission_denied_error(_path: &str, msg: &str) -> bool {
    msg.to_ascii_lowercase().contains("permission denied")
}

#[cfg(target_os = "linux")]
pub fn is_hid_path_accessible(path: &str) -> bool {
    std::fs::OpenOptions::new().read(true).write(true).open(path).is_ok()
}

#[cfg(not(target_os = "linux"))]
pub fn is_hid_path_accessible(_path: &str) -> bool {
    true
}
