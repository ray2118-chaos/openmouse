pub mod gm320;

use gm320::Gm320Driver;
use mouse_core::{DeviceIdentity, ExtendedButtonBinding, MouseDriver, MouseStateSnapshot};

/// Enumerate all connected mice supported by registered device drivers.
pub fn discover_devices() -> Vec<DeviceIdentity> {
    let mut out = Vec::new();
    if let Some(id) = Gm320Driver::find_first_identity() {
        out.push(id);
    }
    // Future mouse families register here (e.g., PixArt / Nordic / Logitech / Razer HID).
    out
}

/// Open a connected driver if found, or fall back cleanly to offline preview mode.
pub fn open_first_or_offline() -> Box<dyn MouseDriver> {
    let found = discover_devices().into_iter().next();
    Box::new(Gm320Driver::new(found))
}

pub fn offline_default_state() -> MouseStateSnapshot {
    Gm320Driver::offline_default_state()
}

pub fn gm320_state_from_config_bytes(
    hdr: &[u8],
    cfg: &[u8],
    ext: &[ExtendedButtonBinding],
) -> Option<MouseStateSnapshot> {
    let parsed = gm320::config::Gm320Config::from_slice(cfg).ok()?;
    Some(Gm320Driver::snapshot_from(hdr, &parsed, ext))
}
