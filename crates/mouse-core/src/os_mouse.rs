//! OS-level mouse pointer sensitivity and wheel scroll speed helpers (1..11).
//! Mirrors GM320 RGB Setup.exe @ 0x00417045..0x0041713e.

pub const MIN_LEVEL: u8 = 1;
pub const MAX_LEVEL: u8 = 11;
pub const WIN_SENSITIVITY_TABLE: [u8; 11] = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20];

pub fn clamp_level(level: u8) -> u8 {
    level.clamp(MIN_LEVEL, MAX_LEVEL)
}

pub fn level_to_win_speed(level: u8) -> u8 {
    WIN_SENSITIVITY_TABLE[(clamp_level(level) - 1) as usize]
}

pub fn win_speed_to_level(speed: u32) -> u8 {
    let mut best_idx = 0usize;
    let mut best_diff = u32::MAX;
    for (idx, &val) in WIN_SENSITIVITY_TABLE.iter().enumerate() {
        let diff = (val as i32 - speed as i32).unsigned_abs();
        if diff < best_diff {
            best_diff = diff;
            best_idx = idx;
        }
    }
    (best_idx + 1) as u8
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_GETMOUSESPEED, SPI_GETWHEELSCROLLLINES,
        SPI_SETMOUSESPEED, SPI_SETWHEELSCROLLLINES, SystemParametersInfoW,
    };

    pub fn get_mouse_sensitivity() -> Option<u8> {
        let mut raw: u32 = 0;
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETMOUSESPEED,
                0,
                (&mut raw as *mut u32).cast(),
                0,
            )
        };
        if ok != 0 {
            Some(win_speed_to_level(raw))
        } else {
            None
        }
    }

    pub fn set_mouse_sensitivity(level: u8) -> bool {
        let win_val = level_to_win_speed(level) as usize;
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_SETMOUSESPEED,
                0,
                win_val as *mut std::ffi::c_void,
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        };
        ok != 0
    }

    pub fn get_scroll_speed() -> Option<u8> {
        let mut raw: u32 = 0;
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETWHEELSCROLLLINES,
                0,
                (&mut raw as *mut u32).cast(),
                0,
            )
        };
        if ok != 0 && raw > 0 {
            Some(clamp_level(raw.min(MAX_LEVEL as u32) as u8))
        } else {
            None
        }
    }

    pub fn set_scroll_speed(level: u8) -> bool {
        let lines = clamp_level(level) as u32;
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_SETWHEELSCROLLLINES,
                lines,
                std::ptr::null_mut(),
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        };
        ok != 0
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    use std::process::Command;

    pub fn get_mouse_sensitivity() -> Option<u8> {
        let out = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.peripherals.mouse", "speed"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout);
        let v: f32 = s.trim().parse().ok()?;
        let lvl = (((v + 1.0) / 2.0) * (MAX_LEVEL - MIN_LEVEL) as f32 + MIN_LEVEL as f32).round();
        Some(clamp_level(lvl as u8))
    }

    pub fn set_mouse_sensitivity(level: u8) -> bool {
        let lvl = clamp_level(level);
        let scaled = ((lvl - MIN_LEVEL) as f32 / (MAX_LEVEL - MIN_LEVEL) as f32) * 2.0 - 1.0;
        Command::new("gsettings")
            .args([
                "set",
                "org.gnome.desktop.peripherals.mouse",
                "speed",
                &format!("{scaled:.3}"),
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    pub fn get_scroll_speed() -> Option<u8> {
        None
    }

    pub fn set_scroll_speed(_level: u8) -> bool {
        false
    }
}

pub use platform::{
    get_mouse_sensitivity, get_scroll_speed, set_mouse_sensitivity, set_scroll_speed,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitivity_roundtrip() {
        assert_eq!(clamp_level(0), 1);
        assert_eq!(clamp_level(99), 11);
        for lvl in 1..=11 {
            let win = level_to_win_speed(lvl);
            assert_eq!(win, WIN_SENSITIVITY_TABLE[(lvl - 1) as usize]);
            assert_eq!(win_speed_to_level(win as u32), lvl);
        }
    }
}
