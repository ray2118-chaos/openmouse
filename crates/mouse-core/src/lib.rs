pub mod geometry;
pub mod os_mouse;
pub mod storage;

use geometry::MouseShape;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Error, Debug)]
pub enum CoreError {
    #[error("HID error: {0}")]
    Hid(String),
    #[error("HID permission denied ({path}): {detail}")]
    PermissionDenied { path: String, detail: String },
    #[error("Protocol / validation error: {0}")]
    Protocol(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl CoreError {
    pub fn is_permission_denied(&self) -> bool {
        matches!(self, Self::PermissionDenied { .. })
    }

    pub fn permission_path(&self) -> Option<&str> {
        match self {
            Self::PermissionDenied { path, .. } => Some(path.as_str()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn from_hex(s: &str) -> Result<Self> {
        let hex = s.trim().trim_start_matches('#');
        if hex.len() != 6 {
            return Err(CoreError::Protocol(format!("Expected #RRGGBB, got {s:?}")));
        }
        let r = u8::from_str_radix(&hex[0..2], 16)
            .map_err(|_| CoreError::Protocol(format!("Invalid red hex in {s:?}")))?;
        let g = u8::from_str_radix(&hex[2..4], 16)
            .map_err(|_| CoreError::Protocol(format!("Invalid green hex in {s:?}")))?;
        let b = u8::from_str_radix(&hex[4..6], 16)
            .map_err(|_| CoreError::Protocol(format!("Invalid blue hex in {s:?}")))?;
        Ok(Self { r, g, b })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AudioSource {
    #[default]
    SystemOutput,
    Microphone,
}

impl AudioSource {
    pub fn label(self) -> &'static str {
        match self {
            AudioSource::SystemOutput => "System Output",
            AudioSource::Microphone => "Microphone",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SoundReactiveMode {
    #[default]
    Wave,
    Flicker,
    Starlight,
}

impl SoundReactiveMode {
    pub fn label(self) -> &'static str {
        match self {
            SoundReactiveMode::Wave => "Wave",
            SoundReactiveMode::Flicker => "Flicker",
            SoundReactiveMode::Starlight => "Starlight",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LedModeSpec {
    pub mode_id: u8,
    pub slug: &'static str,
    pub name: &'static str,
    pub uses_single_color: bool,
    pub uses_direction: bool,
    pub uses_speed: bool,
    pub uses_brightness: bool,
    pub uses_symmetry: bool,
    pub uses_overwrite: bool,
    pub uses_single_toggle: bool,
    pub uses_static_color: bool,
    pub uses_cycle_palette: bool,
    pub uses_two_way: bool,
    pub uses_button_react: bool,
    pub audio_reactive: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ButtonDef {
    pub ui_id: &'static str,
    pub slot: u8,
    pub name: &'static str,
    pub short_name: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct ButtonFunctionSpec {
    pub code: u8,
    pub name: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct MediaKeySpec {
    pub usage: u16,
    pub name: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct KeyUsageSpec {
    pub name: &'static str,
    pub usage: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MacroKind {
    Key,
    Mouse,
    Xy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MacroAction {
    Down,
    Up,
    Move,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroStep {
    pub kind: MacroKind,
    #[serde(default)]
    pub code: u8,
    pub action: MacroAction,
    #[serde(default = "default_delay")]
    pub delay_ms: u16,
    #[serde(default)]
    pub dx: i16,
    #[serde(default)]
    pub dy: i16,
}

fn default_delay() -> u16 {
    10
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    #[default]
    Once,
    Hold,
    Toggle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtendedButtonBinding {
    pub profile: usize,
    pub slot: u8,
    pub button_code: u8,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub media_usage: u16,
    #[serde(default)]
    pub repeat_mode: RepeatMode,
    #[serde(default = "default_repeat_count")]
    pub repeat_count: u16,
    #[serde(default)]
    pub steps: Vec<MacroStep>,
}

fn default_repeat_count() -> u16 {
    1
}

#[derive(Debug, Clone)]
pub struct DeviceIdentity {
    pub vid: u16,
    pub pid: u16,
    pub name: String,
    pub chip: String,
    pub chip_slug: String,
    pub path: String,
}

#[derive(Debug, Clone)]
pub struct DeviceCapabilities {
    pub profile_names: &'static [&'static str],
    pub dpi_values: &'static [u32],
    pub polling_rates: &'static [u16],
    pub led_modes: &'static [LedModeSpec],
    pub led_directions: &'static [(u8, &'static str)],
    pub led_react_types: &'static [(u8, &'static str)],
    pub button_defs: &'static [ButtonDef],
    pub button_functions: &'static [ButtonFunctionSpec],
    pub media_keys: &'static [MediaKeySpec],
    pub key_usages: &'static [KeyUsageSpec],
    pub shortcut_presets: &'static [(&'static str, &'static [&'static str])],
    pub supports_sound_reactive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveLightingParams {
    pub mode_id: u8,
    pub speed: u8,
    pub brightness: u8,
    pub rgb: Option<RgbColor>,
    pub direction: u8,
    pub symmetry: bool,
    pub overwrite: bool,
    pub single_color: bool,
    pub cycle_mask: u8,
    pub led_count: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonSnapshot {
    pub ui_id: String,
    pub slot: u8,
    pub raw_code: u8,
    pub func_code: u8,
    pub react_enabled: bool,
    pub react_type: u8,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DpiStageSnapshot {
    pub dpi: u32,
    pub enabled: bool,
    pub color: RgbColor,
}

/// Hardware-independent snapshot consumed by the UI for any supported mouse.
#[derive(Debug, Clone)]
pub struct MouseStateSnapshot {
    pub header_bytes: Vec<u8>,
    pub raw_config: Vec<u8>,
    pub active_profile: usize,
    pub buttons: Vec<ButtonSnapshot>,
    pub dpi_stages: Vec<DpiStageSnapshot>,
    pub active_dpi_stage: usize,
    pub polling_rate_hz: u16,
    pub fire_ms: u16,
    pub led_mode_id: u8,
    pub led_speed: u8,
    pub led_brightness: u8,
    pub led_direction: u8,
    pub led_symmetry: bool,
    pub led_overwrite: bool,
    pub led_single_color: bool,
    pub cycle_colors: Vec<RgbColor>,
    pub cycle_mask: u8,
    pub ext_bindings: Vec<ExtendedButtonBinding>,
}

/// Asynchronous device button / hardware sync notifications sent from vendor listener threads.
#[derive(Debug, Clone, Copy)]
pub enum HardwareEvent {
    ButtonEdge { ui_id: &'static str, pressed: bool },
    SyncRequested,
}

/// Trait implemented by each mouse chipset driver in `mouse-devices`.
pub trait MouseDriver: Send {
    fn identity(&self) -> &DeviceIdentity;
    fn capabilities(&self) -> &DeviceCapabilities;
    fn shape(&self) -> &'static MouseShape;
    fn is_connected(&self) -> bool;

    fn read_state(&mut self) -> Result<MouseStateSnapshot>;
    fn read_runtime_sync(&mut self, current: &MouseStateSnapshot) -> Result<Option<MouseStateSnapshot>>;
    fn set_live_lighting(&mut self, params: &LiveLightingParams) -> Result<()>;

    fn save_state(
        &mut self,
        draft: &MouseStateSnapshot,
        original: &MouseStateSnapshot,
        ext_dirty: bool,
    ) -> Result<String>;

    fn reset_profile_buttons(&self, state: &mut MouseStateSnapshot);
    fn apply_button_func(&self, state: &mut MouseStateSnapshot, ui_id: &str, func_code: u8);
    fn apply_button_react(
        &self,
        state: &mut MouseStateSnapshot,
        ui_id: &str,
        enabled: bool,
        react_type: u8,
    ) -> Result<()>;
    fn apply_dpi(&self, state: &mut MouseStateSnapshot, stage: usize, dpi: u32) -> Result<()>;
    fn apply_dpi_enabled(&self, state: &mut MouseStateSnapshot, stage: usize, enabled: bool) -> Result<()>;
    fn apply_active_dpi_stage(&self, state: &mut MouseStateSnapshot, stage: usize) -> Result<()>;
    fn apply_stage_color(&self, state: &mut MouseStateSnapshot, stage: usize, color: RgbColor) -> Result<()>;
    fn apply_polling_rate(&self, state: &mut MouseStateSnapshot, hz: u16) -> Result<()>;
    fn apply_fire_ms(&self, state: &mut MouseStateSnapshot, ms: u16);
    fn apply_led_params(&self, state: &mut MouseStateSnapshot, params: &LiveLightingParams) -> Result<()>;
    fn apply_cycle_color(&self, state: &mut MouseStateSnapshot, idx: usize, color: RgbColor) -> Result<()>;
    fn apply_cycle_mask(&self, state: &mut MouseStateSnapshot, mask: u8) -> Result<()>;
    fn switch_profile_view(&self, state: &mut MouseStateSnapshot, profile: usize) -> Result<()>;
    fn validate(&self, state: &MouseStateSnapshot) -> Result<()>;
}
