use crate::{AudioSource, CoreError, ExtendedButtonBinding, Result, SoundReactiveMode};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub fn config_dir() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));

    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));

    let dir = base.join("openmouse-rs");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn app_state_path() -> PathBuf {
    config_dir().join("app_state.json")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppState {
    #[serde(default)]
    pub tab_index: usize,
    #[serde(default = "default_selected_btn")]
    pub selected_btn: String,
    #[serde(default = "default_true")]
    pub auto_preview: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray_on_close: bool,
    #[serde(default)]
    pub audio_source: AudioSource,
    #[serde(default)]
    pub sound_mode: SoundReactiveMode,
    #[serde(default)]
    pub sound_reactive_active: bool,
    #[serde(default = "default_audio_sensitivity")]
    pub audio_sensitivity: f32,
    #[serde(default)]
    pub active_profile: usize,
    #[serde(default = "default_os_sensitivity")]
    pub os_sensitivity: u8,
    #[serde(default = "default_os_scroll_speed")]
    pub os_scroll_speed: u8,
    #[serde(default = "default_saved_swatches")]
    pub saved_swatches: Vec<String>,
    #[serde(default = "default_win_width")]
    pub window_width: f32,
    #[serde(default = "default_win_height")]
    pub window_height: f32,
    #[serde(default)]
    pub window_maximized: bool,
    #[serde(default)]
    pub window_x: Option<f32>,
    #[serde(default)]
    pub window_y: Option<f32>,
    #[serde(default)]
    pub last_header_hex: Option<String>,
    #[serde(default)]
    pub last_config_hex: Option<String>,
    #[serde(default)]
    pub draft_config_hex: Option<String>,
    #[serde(default)]
    pub ext_bindings: Vec<ExtendedButtonBinding>,
}

fn default_selected_btn() -> String {
    "6".to_string()
}
fn default_true() -> bool {
    true
}
fn default_audio_sensitivity() -> f32 {
    1.25
}
fn default_os_sensitivity() -> u8 {
    6
}
fn default_os_scroll_speed() -> u8 {
    3
}
fn default_win_width() -> f32 {
    1180.0
}
fn default_win_height() -> f32 {
    780.0
}
fn default_saved_swatches() -> Vec<String> {
    vec![
        "#ff4552".into(),
        "#ff8a1f".into(),
        "#ffd60a".into(),
        "#41d98a".into(),
        "#22d3ee".into(),
        "#3b82f6".into(),
        "#a855f7".into(),
        "#ececf0".into(),
    ]
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            tab_index: 0,
            selected_btn: default_selected_btn(),
            auto_preview: true,
            minimize_to_tray_on_close: true,
            audio_source: AudioSource::default(),
            sound_mode: SoundReactiveMode::default(),
            sound_reactive_active: false,
            audio_sensitivity: default_audio_sensitivity(),
            active_profile: 0,
            os_sensitivity: default_os_sensitivity(),
            os_scroll_speed: default_os_scroll_speed(),
            saved_swatches: default_saved_swatches(),
            window_width: default_win_width(),
            window_height: default_win_height(),
            window_maximized: false,
            window_x: None,
            window_y: None,
            last_header_hex: None,
            last_config_hex: None,
            draft_config_hex: None,
            ext_bindings: Vec::new(),
        }
    }
}

pub fn load_app_state() -> AppState {
    let p = app_state_path();
    match std::fs::read_to_string(p) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => AppState::default(),
    }
}

pub fn save_app_state(state: &AppState) -> Result<()> {
    let p = app_state_path();
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(state)
        .map_err(|e| CoreError::Protocol(format!("Serialize app_state failed: {e}")))?;
    std::fs::write(p, json)?;
    Ok(())
}
