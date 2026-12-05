use super::constants::{
    BUTTON_DEFS, CFG_LEN, CFG_LEN_COMPACT, CFG_START, DEFAULT_TAIL_40_6F, LEFT_CLICK_CODE,
    PROFILE_BUTTON_BASES, PROFILE_NAMES, byte_to_polling_rate, code_to_dpi, dpi_to_code,
    lookup_button_by_id, lookup_func_name, polling_rate_to_byte,
};
use mouse_core::{CoreError, Result, RgbColor};

/// Field-level model of Instant A825 / GM320 flash 0x08..0x6F (104 bytes; hydrates 56B compact).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gm320Config {
    pub r: [u8; CFG_LEN],
}

impl Gm320Config {
    pub fn from_slice(region: &[u8]) -> Result<Self> {
        let mut r = [0u8; CFG_LEN];
        if region.len() == CFG_LEN_COMPACT {
            r[..CFG_LEN_COMPACT].copy_from_slice(region);
            r[CFG_LEN_COMPACT..].copy_from_slice(&DEFAULT_TAIL_40_6F);
        } else if region.len() == CFG_LEN {
            r.copy_from_slice(region);
        } else {
            return Err(CoreError::Protocol(format!(
                "Expected {CFG_LEN} or {CFG_LEN_COMPACT} config bytes, got {}",
                region.len()
            )));
        }
        Ok(Self { r })
    }

    #[inline]
    pub fn b(&self, addr: usize) -> u8 {
        self.r[addr - CFG_START]
    }

    #[inline]
    pub fn s(&mut self, addr: usize, val: u8) {
        self.r[addr - CFG_START] = val;
    }

    pub fn get_button_slot(&self, slot: u8, profile: usize) -> Result<u8> {
        if slot > 8 {
            return Err(CoreError::Protocol(format!("Invalid button slot {slot}")));
        }
        if profile >= 4 {
            return Err(CoreError::Protocol(format!("Invalid profile {profile}")));
        }
        Ok(self.b(PROFILE_BUTTON_BASES[profile] + slot as usize))
    }

    pub fn set_button_slot(&mut self, slot: u8, code: u8, profile: usize) -> Result<()> {
        if slot > 8 {
            return Err(CoreError::Protocol(format!("Invalid button slot {slot}")));
        }
        if profile >= 4 {
            return Err(CoreError::Protocol(format!("Invalid profile {profile}")));
        }
        self.s(PROFILE_BUTTON_BASES[profile] + slot as usize, code);
        Ok(())
    }

    pub fn get_button(&self, ui_id: &str, profile: usize) -> Result<u8> {
        let def = lookup_button_by_id(ui_id)
            .ok_or_else(|| CoreError::Protocol(format!("Unknown button ID {ui_id:?}")))?;
        self.get_button_slot(def.slot, profile)
    }

    pub fn set_button(&mut self, ui_id: &str, code: u8, profile: usize) -> Result<()> {
        let def = lookup_button_by_id(ui_id)
            .ok_or_else(|| CoreError::Protocol(format!("Unknown button ID {ui_id:?}")))?;
        self.set_button_slot(def.slot, code, profile)
    }

    pub fn normalize_button_code(code: u8) -> u8 {
        let base = code & 0x1F;
        if base == 0 { 0x00 } else { 0x20 | base }
    }

    pub fn get_button_func(&self, ui_id: &str, profile: usize) -> Result<u8> {
        Ok(Self::normalize_button_code(self.get_button(ui_id, profile)?))
    }

    pub fn set_button_func(&mut self, ui_id: &str, func_code: u8, profile: usize) -> Result<()> {
        let base = func_code & 0x1F;
        if base == 0 {
            return self.set_button(ui_id, 0x00, profile);
        }
        let cur = self.get_button(ui_id, profile)?;
        let react_bits = if (cur & 0x1F) != 0 { cur & 0xE0 } else { 0x20 };
        self.set_button(ui_id, react_bits | base, profile)
    }

    pub fn get_button_react(&self, ui_id: &str, profile: usize) -> Result<(bool, u8)> {
        let raw = self.get_button(ui_id, profile)?;
        if (raw & 0x1F) == 0 {
            return Ok((false, 0));
        }
        Ok((((raw >> 5) & 1) != 0, (raw >> 6) & 0x03))
    }

    pub fn set_button_react(
        &mut self,
        ui_id: &str,
        enabled: bool,
        react_type: u8,
        profile: usize,
    ) -> Result<()> {
        if react_type > 3 {
            return Err(CoreError::Protocol(format!(
                "Button reaction type must be 0..3, got {react_type}"
            )));
        }
        let raw = self.get_button(ui_id, profile)?;
        let base = raw & 0x1F;
        if base == 0 {
            return Ok(());
        }
        let new_code = base | ((enabled as u8) << 5) | ((react_type & 0x03) << 6);
        self.set_button(ui_id, new_code, profile)
    }

    pub fn button_summary(&self, ui_id: &str, profile: usize, label_override: &str) -> String {
        if !label_override.is_empty() {
            return label_override.to_string();
        }
        match self.get_button(ui_id, profile) {
            Ok(raw) => {
                let norm = Self::normalize_button_code(raw);
                lookup_func_name(norm)
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "Custom".to_string())
            }
            Err(_) => "Unknown".to_string(),
        }
    }

    // ---- DPI Stages (0..5) ----
    fn get_dpi_raw_code(&self, stage: usize) -> Result<u8> {
        if stage >= 6 {
            return Err(CoreError::Protocol(format!("DPI stage out of range: {stage}")));
        }
        let hi_mask = self.b(0x13);
        let hi = ((hi_mask >> stage) & 1) << 4;
        let pair_addr = 0x15 + (stage / 2);
        let byte_val = self.b(pair_addr);
        let lo = if stage.is_multiple_of(2) {
            (byte_val >> 4) & 0x0F
        } else {
            byte_val & 0x0F
        };
        Ok(hi | lo)
    }

    fn set_dpi_raw_code(&mut self, stage: usize, code: u8) -> Result<()> {
        if stage >= 6 {
            return Err(CoreError::Protocol(format!("DPI stage out of range: {stage}")));
        }
        let bit = 1u8 << stage;
        let hi_mask = (self.b(0x13) & !bit) | if (code & 0x10) != 0 { bit } else { 0 };
        self.s(0x13, hi_mask);

        let pair_addr = 0x15 + (stage / 2);
        let cur = self.b(pair_addr);
        let lo = code & 0x0F;
        if stage.is_multiple_of(2) {
            self.s(pair_addr, (cur & 0x0F) | (lo << 4));
        } else {
            self.s(pair_addr, (cur & 0xF0) | lo);
        }
        Ok(())
    }

    pub fn get_dpi(&self, stage: usize) -> Result<u32> {
        Ok(code_to_dpi(self.get_dpi_raw_code(stage)?))
    }

    pub fn set_dpi(&mut self, stage: usize, dpi: u32) -> Result<()> {
        self.set_dpi_raw_code(stage, dpi_to_code(dpi))
    }

    pub fn get_active_dpi_stage(&self) -> usize {
        (self.b(0x18) & 0x07).min(5) as usize
    }

    pub fn set_active_dpi_stage(&mut self, stage: usize) -> Result<()> {
        if stage >= 6 {
            return Err(CoreError::Protocol(format!("DPI stage out of range: {stage}")));
        }
        self.s(0x18, (self.b(0x18) & 0xF8) | (stage as u8 & 0x07));
        Ok(())
    }

    pub fn get_dpi_enabled_mask(&self) -> u8 {
        self.b(0x19) & 0x3F
    }

    pub fn set_dpi_enabled_mask(&mut self, mask: u8) -> Result<()> {
        let m = mask & 0x3F;
        if m == 0 {
            return Err(CoreError::Protocol(
                "At least one DPI stage must remain enabled".to_string(),
            ));
        }
        self.s(0x19, (self.b(0x19) & 0xC0) | m);
        Ok(())
    }

    pub fn get_polling_rate(&self) -> u16 {
        byte_to_polling_rate(self.b(0x1E))
    }

    pub fn set_polling_rate(&mut self, hz: u16) -> Result<()> {
        let raw = polling_rate_to_byte(hz)
            .ok_or_else(|| CoreError::Protocol(format!("Unsupported polling rate {hz}")))?;
        self.s(0x1E, raw);
        Ok(())
    }

    pub fn get_fire_ms(&self) -> u16 {
        ((self.b(0x1A) as u16) | ((self.b(0x1B) as u16) << 8)) * 8
    }

    pub fn set_fire_ms(&mut self, ms: u16) {
        let units = ((ms as f32) / 8.0).round().clamp(1.0, 37.0) as u16;
        self.s(0x1A, (units & 0xFF) as u8);
        self.s(0x1B, ((units >> 8) & 0xFF) as u8);
    }

    // ---- Colors (4-bit active-low inverted nibbles) ----
    pub fn get_stage_color(&self, stage: usize) -> Result<RgbColor> {
        if stage >= 6 {
            return Err(CoreError::Protocol(format!("DPI stage out of range: {stage}")));
        }
        let base = 0x20 + stage * 3;
        Ok(RgbColor::new(
            (15 - (self.b(base) & 0x0F)) * 17,
            (15 - (self.b(base + 1) & 0x0F)) * 17,
            (15 - (self.b(base + 2) & 0x0F)) * 17,
        ))
    }

    pub fn set_stage_color(&mut self, stage: usize, rgb: RgbColor) -> Result<()> {
        if stage >= 6 {
            return Err(CoreError::Protocol(format!("DPI stage out of range: {stage}")));
        }
        let base = 0x20 + stage * 3;
        for (i, ch) in [rgb.r, rgb.g, rgb.b].into_iter().enumerate() {
            let nib = 15 - (ch as f32 / 17.0).round().clamp(0.0, 15.0) as u8;
            let cur_hi = self.b(base + i) & 0xF0;
            self.s(base + i, cur_hi | nib);
        }
        Ok(())
    }

    pub fn get_cycle_color(&self, idx: usize) -> Result<RgbColor> {
        if idx > 6 {
            return Err(CoreError::Protocol(format!("Cycle index out of range: {idx}")));
        }
        if idx < 6 {
            let base = 0x20 + idx * 3;
            return Ok(RgbColor::new(
                (15 - ((self.b(base) >> 4) & 0x0F)) * 17,
                (15 - ((self.b(base + 1) >> 4) & 0x0F)) * 17,
                (15 - ((self.b(base + 2) >> 4) & 0x0F)) * 17,
            ));
        }
        let b3e = self.b(0x3E);
        let b3f = self.b(0x3F);
        Ok(RgbColor::new(
            (15 - ((b3e >> 4) & 0x0F)) * 17,
            (15 - (b3e & 0x0F)) * 17,
            (15 - (b3f & 0x0F)) * 17,
        ))
    }

    pub fn set_cycle_color(&mut self, idx: usize, rgb: RgbColor) -> Result<()> {
        if idx > 6 {
            return Err(CoreError::Protocol(format!("Cycle index out of range: {idx}")));
        }
        let nibs = [rgb.r, rgb.g, rgb.b]
            .map(|c| 15 - (c as f32 / 17.0).round().clamp(0.0, 15.0) as u8);
        if idx < 6 {
            let base = 0x20 + idx * 3;
            for (i, nib) in nibs.into_iter().enumerate() {
                let cur_lo = self.b(base + i) & 0x0F;
                self.s(base + i, (nib << 4) | cur_lo);
            }
        } else {
            self.s(0x3E, (nibs[0] << 4) | nibs[1]);
            self.s(0x3F, (self.b(0x3F) & 0xF0) | nibs[2]);
        }
        Ok(())
    }

    // ---- LED mode, speed, brightness, flags ----
    pub fn get_led_mode(&self) -> (u8, u8) {
        let b1c = self.b(0x1C);
        let speed = b1c & 0x07;
        if speed == 7 {
            return (13, 2);
        }
        if (b1c & 0x08) != 0 {
            return (12, speed.min(5));
        }
        let mode = ((b1c >> 4) & 0x07) | if (self.b(0x33) & 0x80) != 0 { 8 } else { 0 };
        (mode, speed.min(5))
    }

    pub fn set_led_mode(&mut self, mode_id: u8, speed: Option<u8>) -> Result<()> {
        if mode_id > 13 {
            return Err(CoreError::Protocol(format!("LED mode out of range: {mode_id}")));
        }
        let (_, cur_speed) = self.get_led_mode();
        let mut ui_dir = self.get_led_direction();
        if ui_dir == 3 && mode_id != 3 {
            ui_dir = 0;
        }
        let spd = speed.unwrap_or(cur_speed).min(5);
        let b1c = self.b(0x1C);
        let b33 = self.b(0x33);

        self.s(0x1D, self.b(0x1D) | 0x80);
        if mode_id == 13 {
            self.s(0x1C, 0x80 | (b1c & 0x70) | 7);
        } else if mode_id == 12 {
            self.s(0x1C, 0x80 | 0x10 | 0x08 | (spd & 0x07));
            self.s(0x33, b33 & 0x7F);
        } else {
            self.s(0x1C, 0x80 | ((mode_id & 0x07) << 4) | (spd & 0x07));
            self.s(0x33, (b33 & 0x7F) | if (mode_id & 0x08) != 0 { 0x80 } else { 0x00 });
        }
        let hw_dir = if mode_id == 5 && (ui_dir == 0 || ui_dir == 1) {
            1 - ui_dir
        } else {
            ui_dir
        };
        self.s(0x3A, (self.b(0x3A) & 0xC0) | ((hw_dir & 0x03) << 4) | 0x0B);
        Ok(())
    }

    pub fn get_brightness(&self) -> u8 {
        let inv = (self.b(0x3F) >> 4) & 0x07;
        7u8.saturating_sub(inv).min(7)
    }

    pub fn set_brightness(&mut self, brightness: u8) {
        let inv = 7 - brightness.min(7);
        self.s(0x3F, (self.b(0x3F) & 0x8F) | ((inv & 0x07) << 4));
    }

    pub fn get_led_direction(&self) -> u8 {
        let raw = (self.b(0x3A) >> 4) & 0x03;
        let (mode_id, _) = self.get_led_mode();
        if mode_id == 5 && (raw == 0 || raw == 1) {
            1 - raw
        } else {
            raw
        }
    }

    pub fn set_led_direction(&mut self, direction: u8) {
        let d = direction.min(3);
        let (mode_id, _) = self.get_led_mode();
        let hw = if mode_id == 5 && (d == 0 || d == 1) { 1 - d } else { d };
        self.s(0x3A, (self.b(0x3A) & 0xCF) | (hw << 4));
    }

    pub fn get_led_symmetry(&self) -> bool {
        (self.b(0x3A) & 0x40) != 0
    }

    pub fn set_led_symmetry(&mut self, enabled: bool) {
        let v = if enabled { self.b(0x3A) | 0x40 } else { self.b(0x3A) & !0x40 };
        self.s(0x3A, v);
    }

    pub fn get_led_overwrite(&self) -> bool {
        ((self.b(0x3A) >> 4) & 0x03) == 3
    }

    pub fn set_led_overwrite(&mut self, enabled: bool) {
        if enabled {
            self.s(0x3A, (self.b(0x3A) & 0xCF) | (3 << 4));
        } else if self.get_led_overwrite() {
            self.s(0x3A, self.b(0x3A) & 0xCF);
        }
    }

    pub fn get_cycle_color_mask(&self) -> u8 {
        (self.b(0x1D) & 0x7F).max(1)
    }

    pub fn set_cycle_color_mask(&mut self, mask: u8) -> Result<()> {
        let m = mask & 0x7F;
        if m == 0 {
            return Err(CoreError::Protocol(
                "At least one cycle color must remain enabled".to_string(),
            ));
        }
        self.s(0x1D, 0x80 | m);
        Ok(())
    }

    pub fn get_led_single_color(&self) -> bool {
        (self.b(0x3A) & 0x80) != 0
    }

    pub fn set_led_single_color(&mut self, enabled: bool) {
        self.s(0x1D, self.b(0x1D) | 0x80);
        let v = if enabled { self.b(0x3A) | 0x80 } else { self.b(0x3A) & !0x80 };
        self.s(0x3A, v);
    }

    pub fn diff_blocks(&self, orig: &Gm320Config) -> Vec<(usize, [u8; 8])> {
        let mut out = Vec::new();
        for off in (0..CFG_LEN).step_by(8) {
            if self.r[off..off + 8] != orig.r[off..off + 8] {
                let mut blk = [0u8; 8];
                blk.copy_from_slice(&self.r[off..off + 8]);
                out.push((CFG_START + off, blk));
            }
        }
        out
    }

    pub fn validate(&self, allow_remove_left: bool) -> Result<()> {
        if !allow_remove_left {
            let left_base = LEFT_CLICK_CODE & 0x1F;
            for (p, pname) in PROFILE_NAMES.iter().enumerate() {
                let has_left = BUTTON_DEFS.iter().any(|b| {
                    self.get_button_slot(b.slot, p)
                        .map(|c| (c & 0x1F) == left_base)
                        .unwrap_or(false)
                });
                if !has_left {
                    return Err(CoreError::Protocol(format!(
                        "Safety guard: Profile {} ({pname}) must keep at least one Left Click.",
                        p + 1
                    )));
                }
            }
        }
        let mask = self.get_dpi_enabled_mask();
        if mask == 0 {
            return Err(CoreError::Protocol(
                "At least one DPI stage must remain enabled.".to_string(),
            ));
        }
        let active = self.get_active_dpi_stage();
        if ((mask >> active) & 1) == 0 {
            return Err(CoreError::Protocol(format!(
                "Active DPI stage {} is disabled.",
                active + 1
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gm320::constants::DEFAULT_OFFLINE_CONFIG;

    #[test]
    fn test_button_react_bits_and_left_click_guard() {
        let mut cfg = Gm320Config::from_slice(&DEFAULT_OFFLINE_CONFIG).unwrap();
        assert_eq!(cfg.get_button_react("1", 0).unwrap(), (true, 0));
        cfg.set_button_react("1", false, 3, 0).unwrap();
        assert_eq!(cfg.get_button("1", 0).unwrap(), 0xC1);
        assert_eq!(cfg.get_button_func("1", 0).unwrap(), 0x21);
        cfg.validate(false).unwrap();

        cfg.set_button_func("2", 0x25, 0).unwrap();
        cfg.set_button_react("2", true, 2, 0).unwrap();
        assert_eq!(cfg.get_button("2", 0).unwrap(), 0xA5);
        cfg.set_button_func("2", 0x26, 0).unwrap();
        assert_eq!(cfg.get_button_react("2", 0).unwrap(), (true, 2));
        assert_eq!(cfg.get_button_func("2", 0).unwrap(), 0x26);
    }

    #[test]
    fn test_led_mode_nibble_and_shape_loaded() {
        let mut cfg = Gm320Config::from_slice(&DEFAULT_OFFLINE_CONFIG).unwrap();
        cfg.set_led_mode(9, Some(4)).unwrap();
        assert_eq!(cfg.get_led_mode(), (9, 4));
        cfg.set_led_mode(11, Some(5)).unwrap();
        assert_eq!(cfg.get_led_mode(), (11, 5));
        cfg.set_brightness(3);
        assert_eq!(cfg.get_brightness(), 3);
        let drv = crate::gm320::Gm320Driver::new(None);
        use mouse_core::MouseDriver;
        assert_eq!(drv.shape().strips.len(), 1);
        assert!(drv.shape().button_polygon("1").is_some());
    }

    #[test]
    fn test_dpi_nibble_and_color_inversion() {
        let mut cfg = Gm320Config::from_slice(&DEFAULT_OFFLINE_CONFIG).unwrap();
        cfg.set_dpi(2, 12800).unwrap();
        assert_eq!(cfg.get_dpi(2).unwrap(), 12800);

        let before = cfg.get_cycle_color(1).unwrap();
        cfg.set_stage_color(1, RgbColor::new(0, 255, 17)).unwrap();
        assert_eq!(cfg.get_stage_color(1).unwrap(), RgbColor::new(0, 255, 17));
        assert_eq!(cfg.get_cycle_color(1).unwrap(), before);
    }
}
