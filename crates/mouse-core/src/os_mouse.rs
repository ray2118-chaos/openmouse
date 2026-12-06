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

    pub fn is_scroll_speed_supported() -> bool {
        true
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    use std::process::Command;
    use std::sync::OnceLock;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum LinuxDesktop {
        Gnome,
        Cinnamon,
        Kde,
        Other,
    }

    fn detect_desktop() -> LinuxDesktop {
        let env_str = format!(
            "{} {}",
            std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
            std::env::var("DESKTOP_SESSION").unwrap_or_default()
        )
        .to_lowercase();
        if env_str.contains("kde") || env_str.contains("plasma") {
            LinuxDesktop::Kde
        } else if env_str.contains("cinnamon") {
            LinuxDesktop::Cinnamon
        } else if env_str.contains("gnome") || env_str.contains("unity") || env_str.contains("budgie")
        {
            LinuxDesktop::Gnome
        } else {
            LinuxDesktop::Other
        }
    }

    fn level_to_unit_range(level: u8) -> f32 {
        let lvl = clamp_level(level);
        ((lvl - MIN_LEVEL) as f32 / (MAX_LEVEL - MIN_LEVEL) as f32) * 2.0 - 1.0
    }

    fn unit_range_to_level(v: f32) -> u8 {
        let lvl = (((v.clamp(-1.0, 1.0) + 1.0) / 2.0) * (MAX_LEVEL - MIN_LEVEL) as f32
            + MIN_LEVEL as f32)
            .round();
        clamp_level(lvl as u8)
    }

    fn kde_read_tool() -> Option<&'static str> {
        static CACHE: OnceLock<Option<String>> = OnceLock::new();
        CACHE
            .get_or_init(|| {
                for cand in ["kreadconfig6", "kreadconfig5"] {
                    if Command::new(cand).arg("--help").output().is_ok() {
                        return Some(cand.to_string());
                    }
                }
                None
            })
            .as_deref()
    }

    fn kde_write_tool() -> Option<&'static str> {
        static CACHE: OnceLock<Option<String>> = OnceLock::new();
        CACHE
            .get_or_init(|| {
                for cand in ["kwriteconfig6", "kwriteconfig5"] {
                    if Command::new(cand).arg("--help").output().is_ok() {
                        return Some(cand.to_string());
                    }
                }
                None
            })
            .as_deref()
    }

    fn kwin_pointer_devices() -> Vec<String> {
        let Ok(out) = Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.kde.KWin",
                "--object-path",
                "/org/kde/KWin/InputDevice",
                "--method",
                "org.kde.KWin.InputDeviceManager.ListPointers",
            ])
            .output()
        else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut all_devs = Vec::new();
        let mut rest = text.as_ref();
        while let Some(start) = rest.find('\'') {
            let after = &rest[start + 1..];
            if let Some(end) = after.find('\'') {
                let dev = &after[..end];
                if !dev.is_empty() {
                    all_devs.push(dev.to_string());
                }
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
        if all_devs.is_empty() {
            return all_devs;
        }

        // Prefer Instant / GM320 mouse devices (VID 0x30FA = 12538) when connected,
        // otherwise target physical non-touchpad, non-virtual pointer devices.
        let mut gm320_mice = Vec::new();
        let mut physical_mice = Vec::new();
        for dev in &all_devs {
            let obj_path = format!("/org/kde/KWin/InputDevice/{dev}");
            let Ok(props_out) = Command::new("gdbus")
                .args([
                    "call",
                    "--session",
                    "--dest",
                    "org.kde.KWin",
                    "--object-path",
                    &obj_path,
                    "--method",
                    "org.freedesktop.DBus.Properties.GetAll",
                    "org.kde.KWin.InputDevice",
                ])
                .output()
            else {
                continue;
            };
            if !props_out.status.success() {
                continue;
            }
            let props = String::from_utf8_lossy(&props_out.stdout);
            let is_touchpad = props.contains("Touchpad") || props.contains("'touchpad': <true>");
            let is_virtual = props.contains("virtual") || props.contains("XTEST");
            let is_kbd = props.contains("Keyboard");
            let is_instant = props.contains("'vendor': <uint32 12538>")
                || props.contains("'vendor': <12538>");
            if is_instant && !is_kbd {
                gm320_mice.push(dev.clone());
            } else if !is_touchpad && !is_virtual && !is_kbd {
                physical_mice.push(dev.clone());
            }
        }
        if !gm320_mice.is_empty() {
            gm320_mice
        } else if !physical_mice.is_empty() {
            physical_mice
        } else {
            all_devs
        }
    }

    fn kwin_get_double_prop(dev: &str, prop: &str) -> Option<f32> {
        let obj_path = format!("/org/kde/KWin/InputDevice/{dev}");
        let out = Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.kde.KWin",
                "--object-path",
                &obj_path,
                "--method",
                "org.freedesktop.DBus.Properties.Get",
                "org.kde.KWin.InputDevice",
                prop,
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout);
        let start = s.find('<')?;
        let end = s[start + 1..].find('>')?;
        let inner = s[start + 1..start + 1 + end].trim();
        let num = inner.strip_prefix("double ").unwrap_or(inner).trim();
        num.parse::<f32>().ok()
    }

    fn kwin_set_double_prop(dev: &str, prop: &str, val: f32) -> bool {
        let obj_path = format!("/org/kde/KWin/InputDevice/{dev}");
        Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.kde.KWin",
                "--object-path",
                &obj_path,
                "--method",
                "org.freedesktop.DBus.Properties.Set",
                "org.kde.KWin.InputDevice",
                prop,
                &format!("<double {val:.3}>"),
            ])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn kde_reconfigure_kwin() {
        for bus_tool in ["qdbus6", "qdbus", "gdbus"] {
            let status = if bus_tool == "gdbus" {
                Command::new("gdbus")
                    .args([
                        "call",
                        "--session",
                        "--dest",
                        "org.kde.KWin",
                        "--object-path",
                        "/KWin",
                        "--method",
                        "org.kde.KWin.reconfigure",
                    ])
                    .output()
            } else {
                Command::new(bus_tool)
                    .args(["org.kde.KWin", "/KWin", "reconfigure"])
                    .output()
            };
            if let Ok(out) = status
                && out.status.success()
            {
                break;
            }
        }
    }

    fn xinput_pointer_ids() -> Vec<String> {
        let Ok(out) = Command::new("xinput").args(["list", "--short"]).output() else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut ids = Vec::new();
        for line in text.lines() {
            if !line.contains("slave") || !line.contains("pointer") || line.contains("XTEST") {
                continue;
            }
            if let Some(pos) = line.find("id=") {
                let rest = &line[pos + 3..];
                let id: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if !id.is_empty() {
                    ids.push(id);
                }
            }
        }
        ids
    }

    fn gsettings_get_speed(schema: &str) -> Option<u8> {
        let out = Command::new("gsettings")
            .args(["get", schema, "speed"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout);
        let v: f32 = s.trim().parse().ok()?;
        Some(unit_range_to_level(v))
    }

    fn gsettings_set_speed(schema: &str, scaled: f32) -> bool {
        Command::new("gsettings")
            .args(["set", schema, "speed", &format!("{scaled:.3}")])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    pub fn get_mouse_sensitivity() -> Option<u8> {
        match detect_desktop() {
            LinuxDesktop::Gnome => gsettings_get_speed("org.gnome.desktop.peripherals.mouse"),
            LinuxDesktop::Cinnamon => gsettings_get_speed("org.cinnamon.desktop.peripherals.mouse"),
            LinuxDesktop::Kde => {
                for dev in kwin_pointer_devices() {
                    if let Some(v) = kwin_get_double_prop(&dev, "pointerAcceleration") {
                        return Some(unit_range_to_level(v));
                    }
                }
                let reader = kde_read_tool()?;
                let out = Command::new(reader)
                    .args([
                        "--file",
                        "kcminputrc",
                        "--group",
                        "Mouse",
                        "--key",
                        "XLbInptPointerAcceleration",
                    ])
                    .output()
                    .ok()?;
                if !out.status.success() {
                    return None;
                }
                let s = String::from_utf8_lossy(&out.stdout);
                let v: f32 = s.trim().parse().ok()?;
                Some(unit_range_to_level(v))
            }
            LinuxDesktop::Other => {
                for id in xinput_pointer_ids() {
                    if let Ok(out) = Command::new("xinput").args(["list-props", &id]).output()
                        && out.status.success()
                    {
                        let txt = String::from_utf8_lossy(&out.stdout);
                        for line in txt.lines() {
                            if line.contains("libinput Accel Speed (")
                                && let Some(val) = line.rsplit(':').next()
                                && let Ok(v) = val.trim().parse::<f32>()
                            {
                                return Some(unit_range_to_level(v));
                            }
                        }
                    }
                }
                None
            }
        }
    }

    pub fn set_mouse_sensitivity(level: u8) -> bool {
        let scaled = level_to_unit_range(level);
        match detect_desktop() {
            LinuxDesktop::Gnome => {
                gsettings_set_speed("org.gnome.desktop.peripherals.mouse", scaled)
            }
            LinuxDesktop::Cinnamon => {
                gsettings_set_speed("org.cinnamon.desktop.peripherals.mouse", scaled)
            }
            LinuxDesktop::Kde => {
                let mut dbus_ok = false;
                for dev in kwin_pointer_devices() {
                    if kwin_set_double_prop(&dev, "pointerAcceleration", scaled) {
                        dbus_ok = true;
                    }
                }
                let mut cfg_ok = false;
                if let Some(writer) = kde_write_tool() {
                    cfg_ok = Command::new(writer)
                        .args([
                            "--file",
                            "kcminputrc",
                            "--group",
                            "Mouse",
                            "--key",
                            "XLbInptPointerAcceleration",
                            &format!("{scaled:.3}"),
                        ])
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                    if cfg_ok && !dbus_ok {
                        kde_reconfigure_kwin();
                    }
                }
                dbus_ok || cfg_ok
            }
            LinuxDesktop::Other => {
                let mut any = false;
                for id in xinput_pointer_ids() {
                    if Command::new("xinput")
                        .args(["set-prop", &id, "libinput Accel Speed", &format!("{scaled:.3}")])
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false)
                    {
                        any = true;
                    }
                }
                any
            }
        }
    }

    pub fn get_scroll_speed() -> Option<u8> {
        if detect_desktop() != LinuxDesktop::Kde {
            return None;
        }
        for dev in kwin_pointer_devices() {
            if let Some(factor) = kwin_get_double_prop(&dev, "scrollFactor") {
                return Some(clamp_level((factor * 3.0).round() as u8));
            }
        }
        let reader = kde_read_tool()?;
        let out = Command::new(reader)
            .args([
                "--file",
                "kcminputrc",
                "--group",
                "Mouse",
                "--key",
                "ScrollFactor",
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout);
        let factor: f32 = s.trim().parse().ok()?;
        Some(clamp_level((factor * 3.0).round() as u8))
    }

    pub fn set_scroll_speed(level: u8) -> bool {
        if detect_desktop() != LinuxDesktop::Kde {
            return false;
        }
        let factor = (clamp_level(level) as f32 / 3.0).clamp(0.2, 4.0);
        let mut dbus_ok = false;
        for dev in kwin_pointer_devices() {
            if kwin_set_double_prop(&dev, "scrollFactor", factor) {
                dbus_ok = true;
            }
        }
        let mut cfg_ok = false;
        if let Some(writer) = kde_write_tool() {
            cfg_ok = Command::new(writer)
                .args([
                    "--file",
                    "kcminputrc",
                    "--group",
                    "Mouse",
                    "--key",
                    "ScrollFactor",
                    &format!("{factor:.2}"),
                ])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if cfg_ok && !dbus_ok {
                kde_reconfigure_kwin();
            }
        }
        dbus_ok || cfg_ok
    }

    pub fn is_scroll_speed_supported() -> bool {
        detect_desktop() == LinuxDesktop::Kde
    }
}

pub use platform::{
    get_mouse_sensitivity, get_scroll_speed, is_scroll_speed_supported, set_mouse_sensitivity,
    set_scroll_speed,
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
