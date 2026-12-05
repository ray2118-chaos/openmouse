use mouse_core::{
    ButtonDef, ButtonFunctionSpec, DeviceCapabilities, KeyUsageSpec, LedModeSpec, MediaKeySpec,
};

pub const VENDOR_ID: u16 = 0x30FA;
pub const PRODUCT_IDS: &[u16] = &[0x1440, 0x1040];
pub const CONFIG_USAGE_PAGE: u16 = 0xFF01;
pub const CONFIG_USAGE: u16 = 0x01;
pub const EVENT_USAGE_PAGE: u16 = 0xFF00;
pub const EVENT_REPORT_ID: u8 = 0x06;

pub const REPORT_ID: u8 = 0x07;
pub const REPORT_LEN: usize = 8;

pub const CFG_START: usize = 0x08;
pub const CFG_LEN_COMPACT: usize = 0x38;
pub const CFG_LEN: usize = 0x68;

pub const MACRO_DESC_START: usize = 0x00A0;
pub const MACRO_DESC_BLOCKS: usize = 0x46;
pub const MACRO_DATA_START: usize = 0x0400;
pub const MACRO_DATA_MAX: usize = 0x0F20;

pub const LEFT_CLICK_CODE: u8 = 0x21;

pub const PROFILE_NAMES: &[&str] = &["Office", "Game I", "Game II", "Game III"];
pub const PROFILE_BUTTON_BASES: [usize; 4] = [0x08, 0x44, 0x50, 0x60];

pub const DEFAULT_TAIL_40_6F: [u8; 48] = [
    0x00, 0x00, 0x00, 0x6e, 0x21, 0x22, 0x23, 0x24, 0x25, 0x35, 0x00, 0x26, 0x29, 0x00, 0x00, 0x01,
    0x21, 0x22, 0x23, 0x24, 0x25, 0x35, 0x00, 0x26, 0x29, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00,
    0x21, 0x22, 0x23, 0x24, 0x25, 0x35, 0x00, 0x26, 0x29, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x04,
];

pub const DEFAULT_OFFLINE_HEADER: [u8; 8] = [0x5a, 0x03, 0xa5, 0x40, 0x14, 0xfa, 0x30, 0x10];

pub const DEFAULT_OFFLINE_CONFIG: [u8; 104] = [
    0x21, 0x22, 0x23, 0x24, 0x25, 0x35, 0x00, 0x26, // 0x08..0x0f
    0x29, 0x00, 0x00, 0x30, 0x08, 0x78, 0xde, 0x03, // 0x10..0x17
    0x09, 0x3f, 0x01, 0x00, 0xb3, 0xff, 0x01, 0x00, // 0x18..0x1f
    0x00, 0x10, 0xff, 0xff, 0x8f, 0x00, 0x00, 0xff, // 0x20..0x27
    0x80, 0xff, 0x00, 0xbb, 0x00, 0xff, 0xff, 0xff, // 0x28..0x2f
    0x00, 0x00, 0xff, 0x3f, 0x00, 0x00, 0x00, 0x00, // 0x30..0x37
    0x00, 0x00, 0x0b, 0x00, 0x00, 0x01, 0x8f, 0x00, // 0x38..0x3f
    0x00, 0x00, 0x00, 0x6e, 0x21, 0x22, 0x23, 0x24, // 0x40..0x47
    0x25, 0x35, 0x00, 0x26, 0x29, 0x00, 0x00, 0x01, // 0x48..0x4f
    0x21, 0x22, 0x23, 0x24, 0x25, 0x35, 0x00, 0x26, // 0x50..0x57
    0x29, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, // 0x58..0x5f
    0x21, 0x22, 0x23, 0x24, 0x25, 0x35, 0x00, 0x26, // 0x60..0x67
    0x29, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x04, // 0x68..0x6f
];

pub const DPI_CODE_TABLE: &[(u8, u32)] = &[
    (1, 200),
    (2, 400),
    (3, 600),
    (4, 800),
    (5, 1000),
    (6, 1200),
    (7, 1400),
    (8, 1600),
    (9, 1800),
    (10, 2000),
    (12, 2400),
    (13, 3200),
    (14, 4000),
    (15, 4800),
    (16, 5600),
    (17, 6400),
    (18, 7200),
    (19, 8000),
    (20, 8800),
    (21, 9600),
    (22, 10400),
    (23, 11200),
    (24, 12800),
];

pub const DPI_VALUES: &[u32] = &[
    200, 400, 600, 800, 1000, 1200, 1400, 1600, 1800, 2000, 2400, 3200, 4000, 4800, 5600, 6400,
    7200, 8000, 8800, 9600, 10400, 11200, 12800,
];

pub const POLLING_RATES: &[u16] = &[125, 250, 500, 1000];

pub const LED_DIRECTIONS: &[(u8, &str)] = &[
    (0, "Clockwise"),
    (1, "Anti-Clockwise"),
    (2, "Two-way"),
];

pub const LED_REACT_TYPES: &[(u8, &str)] = &[
    (0, "Cycle Breathing"),
    (1, "Flowing Water"),
    (2, "Comet Streak"),
    (3, "Mono Water"),
];

pub const MODE_SOUND_REACTIVE: u8 = 13;
pub const MODE_LED_OFF: u8 = 14;
pub const HW_MODE_LED_OFF: u8 = 13;

pub const LED_MODES: &[LedModeSpec] = &[
    LedModeSpec {
        mode_id: 0,
        slug: "dpi-breathing",
        name: "DPI Breathing",
        uses_single_color: true,
        uses_direction: false,
        uses_speed: true,
        uses_brightness: false,
        uses_symmetry: false,
        uses_overwrite: false,
        uses_single_toggle: false,
        uses_static_color: true,
        uses_cycle_palette: false,
        uses_two_way: true,
        uses_button_react: false,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: 1,
        slug: "cycle-breathing",
        name: "Cycle Breathing",
        uses_single_color: false,
        uses_direction: false,
        uses_speed: true,
        uses_brightness: false,
        uses_symmetry: false,
        uses_overwrite: false,
        uses_single_toggle: false,
        uses_static_color: false,
        uses_cycle_palette: true,
        uses_two_way: true,
        uses_button_react: false,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: 2,
        slug: "light-on",
        name: "Static (Light On)",
        uses_single_color: true,
        uses_direction: false,
        uses_speed: false,
        uses_brightness: true,
        uses_symmetry: false,
        uses_overwrite: false,
        uses_single_toggle: false,
        uses_static_color: true,
        uses_cycle_palette: false,
        uses_two_way: true,
        uses_button_react: false,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: 3,
        slug: "flowing-water",
        name: "Flowing Water",
        uses_single_color: false,
        uses_direction: true,
        uses_speed: true,
        uses_brightness: true,
        uses_symmetry: true,
        uses_overwrite: true,
        uses_single_toggle: false,
        uses_static_color: false,
        uses_cycle_palette: true,
        uses_two_way: true,
        uses_button_react: false,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: 4,
        slug: "mono-water",
        name: "Mono Water",
        uses_single_color: false,
        uses_direction: true,
        uses_speed: true,
        uses_brightness: true,
        uses_symmetry: true,
        uses_overwrite: false,
        uses_single_toggle: false,
        uses_static_color: false,
        uses_cycle_palette: true,
        uses_two_way: true,
        uses_button_react: false,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: 5,
        slug: "comet-streak",
        name: "Comet Streak",
        uses_single_color: false,
        uses_direction: true,
        uses_speed: true,
        uses_brightness: true,
        uses_symmetry: true,
        uses_overwrite: false,
        uses_single_toggle: true,
        uses_static_color: false,
        uses_cycle_palette: true,
        uses_two_way: true,
        uses_button_react: false,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: 6,
        slug: "neon",
        name: "Neon (Spectrum)",
        uses_single_color: false,
        uses_direction: false,
        uses_speed: true,
        uses_brightness: false,
        uses_symmetry: false,
        uses_overwrite: false,
        uses_single_toggle: false,
        uses_static_color: false,
        uses_cycle_palette: false,
        uses_two_way: true,
        uses_button_react: false,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: 7,
        slug: "ambilight",
        name: "Ambilight",
        uses_single_color: false,
        uses_direction: true,
        uses_speed: true,
        uses_brightness: false,
        uses_symmetry: true,
        uses_overwrite: false,
        uses_single_toggle: false,
        uses_static_color: false,
        uses_cycle_palette: false,
        uses_two_way: false,
        uses_button_react: false,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: 8,
        slug: "flicker",
        name: "Flicker",
        uses_single_color: false,
        uses_direction: false,
        uses_speed: true,
        uses_brightness: false,
        uses_symmetry: false,
        uses_overwrite: false,
        uses_single_toggle: false,
        uses_static_color: false,
        uses_cycle_palette: false,
        uses_two_way: true,
        uses_button_react: false,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: 9,
        slug: "star-trek",
        name: "Star Trek",
        uses_single_color: false,
        uses_direction: false,
        uses_speed: true,
        uses_brightness: false,
        uses_symmetry: false,
        uses_overwrite: false,
        uses_single_toggle: false,
        uses_static_color: false,
        uses_cycle_palette: false,
        uses_two_way: true,
        uses_button_react: false,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: 10,
        slug: "ripple",
        name: "Water Ripple",
        uses_single_color: false,
        uses_direction: true,
        uses_speed: true,
        uses_brightness: false,
        uses_symmetry: false,
        uses_overwrite: false,
        uses_single_toggle: false,
        uses_static_color: false,
        uses_cycle_palette: true,
        uses_two_way: false,
        uses_button_react: false,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: 11,
        slug: "enraptured",
        name: "Enraptured",
        uses_single_color: false,
        uses_direction: false,
        uses_speed: true,
        uses_brightness: false,
        uses_symmetry: false,
        uses_overwrite: false,
        uses_single_toggle: false,
        uses_static_color: false,
        uses_cycle_palette: false,
        uses_two_way: false,
        uses_button_react: false,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: 12,
        slug: "click-response",
        name: "Button Response",
        uses_single_color: true,
        uses_direction: false,
        uses_speed: true,
        uses_brightness: false,
        uses_symmetry: false,
        uses_overwrite: false,
        uses_single_toggle: true,
        uses_static_color: false,
        uses_cycle_palette: false,
        uses_two_way: false,
        uses_button_react: true,
        audio_reactive: false,
    },
    LedModeSpec {
        mode_id: MODE_SOUND_REACTIVE,
        slug: "sound-reactive",
        name: "Sound Reactive (App)",
        uses_single_color: false,
        uses_direction: false,
        uses_speed: true,
        uses_brightness: false,
        uses_symmetry: false,
        uses_overwrite: false,
        uses_single_toggle: false,
        uses_static_color: false,
        uses_cycle_palette: true,
        uses_two_way: false,
        uses_button_react: false,
        audio_reactive: true,
    },
    LedModeSpec {
        mode_id: MODE_LED_OFF,
        slug: "off",
        name: "LED Off",
        uses_single_color: false,
        uses_direction: false,
        uses_speed: false,
        uses_brightness: false,
        uses_symmetry: false,
        uses_overwrite: false,
        uses_single_toggle: false,
        uses_static_color: false,
        uses_cycle_palette: false,
        uses_two_way: false,
        uses_button_react: false,
        audio_reactive: false,
    },
];

pub const BUTTON_DEFS: &[ButtonDef] = &[
    ButtonDef { ui_id: "1", slot: 0, name: "Left click", short_name: "Left" },
    ButtonDef { ui_id: "2", slot: 2, name: "Right click", short_name: "Right" },
    ButtonDef { ui_id: "3", slot: 1, name: "Middle click", short_name: "Middle" },
    ButtonDef { ui_id: "4", slot: 7, name: "Top front", short_name: "Top 1" },
    ButtonDef { ui_id: "5", slot: 5, name: "Top rear", short_name: "Top 2" },
    ButtonDef { ui_id: "6", slot: 8, name: "Side front (Fire)", short_name: "Fire" },
    ButtonDef { ui_id: "7", slot: 4, name: "Side forward", short_name: "Forward" },
    ButtonDef { ui_id: "8", slot: 3, name: "Side back", short_name: "Back" },
];

pub const BUTTON_FUNCTIONS: &[ButtonFunctionSpec] = &[
    ButtonFunctionSpec { code: 0x21, name: "Left Click" },
    ButtonFunctionSpec { code: 0x23, name: "Right Click" },
    ButtonFunctionSpec { code: 0x22, name: "Middle Click" },
    ButtonFunctionSpec { code: 0x24, name: "Back" },
    ButtonFunctionSpec { code: 0x25, name: "Forward" },
    ButtonFunctionSpec { code: 0x26, name: "DPI Loop" },
    ButtonFunctionSpec { code: 0x2B, name: "DPI +" },
    ButtonFunctionSpec { code: 0x2C, name: "DPI -" },
    ButtonFunctionSpec { code: 0x35, name: "LED Mode Loop" },
    ButtonFunctionSpec { code: 0x28, name: "Double Click" },
    ButtonFunctionSpec { code: 0x29, name: "Rapid Fire" },
    ButtonFunctionSpec { code: 0x27, name: "Show Desktop" },
    ButtonFunctionSpec { code: 0x34, name: "Mode Loop (Profiles)" },
    ButtonFunctionSpec { code: 0x37, name: "Profile: Office" },
    ButtonFunctionSpec { code: 0x38, name: "Profile: Game I" },
    ButtonFunctionSpec { code: 0x39, name: "Profile: Game II" },
    ButtonFunctionSpec { code: 0x3A, name: "Profile: Game III" },
    ButtonFunctionSpec { code: 0x2F, name: "Media / Consumer Key" },
    ButtonFunctionSpec { code: 0x2D, name: "Key / Macro (Run Once)" },
    ButtonFunctionSpec { code: 0x3F, name: "Key / Macro (Hold Repeat)" },
    ButtonFunctionSpec { code: 0x3E, name: "Key / Macro (Toggle)" },
    ButtonFunctionSpec { code: 0x00, name: "Disabled" },
];

pub const MEDIA_KEYS: &[MediaKeySpec] = &[
    MediaKeySpec { usage: 0x00CD, name: "Play / Pause" },
    MediaKeySpec { usage: 0x00E9, name: "Volume Up" },
    MediaKeySpec { usage: 0x00EA, name: "Volume Down" },
    MediaKeySpec { usage: 0x00E2, name: "Mute Audio" },
    MediaKeySpec { usage: 0x00B5, name: "Next Track" },
    MediaKeySpec { usage: 0x00B6, name: "Previous Track" },
    MediaKeySpec { usage: 0x00B7, name: "Stop Playback" },
    MediaKeySpec { usage: 0x0223, name: "Web Browser" },
    MediaKeySpec { usage: 0x0183, name: "Media Player" },
    MediaKeySpec { usage: 0x018A, name: "Mail Client" },
    MediaKeySpec { usage: 0x0192, name: "Calculator" },
];

pub const KEY_USAGES: &[KeyUsageSpec] = &[
    KeyUsageSpec { name: "A", usage: 0x04 },
    KeyUsageSpec { name: "B", usage: 0x05 },
    KeyUsageSpec { name: "C", usage: 0x06 },
    KeyUsageSpec { name: "D", usage: 0x07 },
    KeyUsageSpec { name: "E", usage: 0x08 },
    KeyUsageSpec { name: "F", usage: 0x09 },
    KeyUsageSpec { name: "G", usage: 0x0A },
    KeyUsageSpec { name: "H", usage: 0x0B },
    KeyUsageSpec { name: "I", usage: 0x0C },
    KeyUsageSpec { name: "J", usage: 0x0D },
    KeyUsageSpec { name: "K", usage: 0x0E },
    KeyUsageSpec { name: "L", usage: 0x0F },
    KeyUsageSpec { name: "M", usage: 0x10 },
    KeyUsageSpec { name: "N", usage: 0x11 },
    KeyUsageSpec { name: "O", usage: 0x12 },
    KeyUsageSpec { name: "P", usage: 0x13 },
    KeyUsageSpec { name: "Q", usage: 0x14 },
    KeyUsageSpec { name: "R", usage: 0x15 },
    KeyUsageSpec { name: "S", usage: 0x16 },
    KeyUsageSpec { name: "T", usage: 0x17 },
    KeyUsageSpec { name: "U", usage: 0x18 },
    KeyUsageSpec { name: "V", usage: 0x19 },
    KeyUsageSpec { name: "W", usage: 0x1A },
    KeyUsageSpec { name: "X", usage: 0x1B },
    KeyUsageSpec { name: "Y", usage: 0x1C },
    KeyUsageSpec { name: "Z", usage: 0x1D },
    KeyUsageSpec { name: "1", usage: 0x1E },
    KeyUsageSpec { name: "2", usage: 0x1F },
    KeyUsageSpec { name: "3", usage: 0x20 },
    KeyUsageSpec { name: "4", usage: 0x21 },
    KeyUsageSpec { name: "5", usage: 0x22 },
    KeyUsageSpec { name: "6", usage: 0x23 },
    KeyUsageSpec { name: "7", usage: 0x24 },
    KeyUsageSpec { name: "8", usage: 0x25 },
    KeyUsageSpec { name: "9", usage: 0x26 },
    KeyUsageSpec { name: "0", usage: 0x27 },
    KeyUsageSpec { name: "Enter", usage: 0x28 },
    KeyUsageSpec { name: "Esc", usage: 0x29 },
    KeyUsageSpec { name: "Backspace", usage: 0x2A },
    KeyUsageSpec { name: "Tab", usage: 0x2B },
    KeyUsageSpec { name: "Space", usage: 0x2C },
    KeyUsageSpec { name: "-", usage: 0x2D },
    KeyUsageSpec { name: "=", usage: 0x2E },
    KeyUsageSpec { name: "[", usage: 0x2F },
    KeyUsageSpec { name: "]", usage: 0x30 },
    KeyUsageSpec { name: "\\", usage: 0x31 },
    KeyUsageSpec { name: ";", usage: 0x33 },
    KeyUsageSpec { name: "'", usage: 0x34 },
    KeyUsageSpec { name: "`", usage: 0x35 },
    KeyUsageSpec { name: ",", usage: 0x36 },
    KeyUsageSpec { name: ".", usage: 0x37 },
    KeyUsageSpec { name: "/", usage: 0x38 },
    KeyUsageSpec { name: "CapsLock", usage: 0x39 },
    KeyUsageSpec { name: "F1", usage: 0x3A },
    KeyUsageSpec { name: "F2", usage: 0x3B },
    KeyUsageSpec { name: "F3", usage: 0x3C },
    KeyUsageSpec { name: "F4", usage: 0x3D },
    KeyUsageSpec { name: "F5", usage: 0x3E },
    KeyUsageSpec { name: "F6", usage: 0x3F },
    KeyUsageSpec { name: "F7", usage: 0x40 },
    KeyUsageSpec { name: "F8", usage: 0x41 },
    KeyUsageSpec { name: "F9", usage: 0x42 },
    KeyUsageSpec { name: "F10", usage: 0x43 },
    KeyUsageSpec { name: "F11", usage: 0x44 },
    KeyUsageSpec { name: "F12", usage: 0x45 },
    KeyUsageSpec { name: "PrintScreen", usage: 0x46 },
    KeyUsageSpec { name: "ScrollLock", usage: 0x47 },
    KeyUsageSpec { name: "Pause", usage: 0x48 },
    KeyUsageSpec { name: "Insert", usage: 0x49 },
    KeyUsageSpec { name: "Home", usage: 0x4A },
    KeyUsageSpec { name: "PageUp", usage: 0x4B },
    KeyUsageSpec { name: "Delete", usage: 0x4C },
    KeyUsageSpec { name: "End", usage: 0x4D },
    KeyUsageSpec { name: "PageDown", usage: 0x4E },
    KeyUsageSpec { name: "Right", usage: 0x4F },
    KeyUsageSpec { name: "Left", usage: 0x50 },
    KeyUsageSpec { name: "Down", usage: 0x51 },
    KeyUsageSpec { name: "Up", usage: 0x52 },
    KeyUsageSpec { name: "NumLock", usage: 0x53 },
    KeyUsageSpec { name: "Ctrl", usage: 0xE0 },
    KeyUsageSpec { name: "Shift", usage: 0xE1 },
    KeyUsageSpec { name: "Alt", usage: 0xE2 },
    KeyUsageSpec { name: "Win", usage: 0xE3 },
    KeyUsageSpec { name: "RCtrl", usage: 0xE4 },
    KeyUsageSpec { name: "RShift", usage: 0xE5 },
    KeyUsageSpec { name: "RAlt", usage: 0xE6 },
    KeyUsageSpec { name: "RWin", usage: 0xE7 },
];

pub const OS_SHORTCUT_PRESETS: &[(&str, &[&str])] = &[
    ("Copy (Ctrl+C)", &["Ctrl", "C"]),
    ("Paste (Ctrl+V)", &["Ctrl", "V"]),
    ("Cut (Ctrl+X)", &["Ctrl", "X"]),
    ("Undo (Ctrl+Z)", &["Ctrl", "Z"]),
    ("Redo (Ctrl+Y)", &["Ctrl", "Y"]),
    ("Select All (Ctrl+A)", &["Ctrl", "A"]),
    ("Find (Ctrl+F)", &["Ctrl", "F"]),
    ("Save (Ctrl+S)", &["Ctrl", "S"]),
    ("Close Window (Alt+F4)", &["Alt", "F4"]),
    ("Switch App (Alt+Tab)", &["Alt", "Tab"]),
    ("Lock PC (Win+L)", &["Win", "L"]),
    ("Task Manager (Ctrl+Shift+Esc)", &["Ctrl", "Shift", "Esc"]),
];

pub fn gm320_capabilities() -> DeviceCapabilities {
    DeviceCapabilities {
        profile_names: PROFILE_NAMES,
        dpi_values: DPI_VALUES,
        polling_rates: POLLING_RATES,
        led_modes: LED_MODES,
        led_directions: LED_DIRECTIONS,
        led_react_types: LED_REACT_TYPES,
        button_defs: BUTTON_DEFS,
        button_functions: BUTTON_FUNCTIONS,
        media_keys: MEDIA_KEYS,
        key_usages: KEY_USAGES,
        shortcut_presets: OS_SHORTCUT_PRESETS,
        supports_sound_reactive: true,
    }
}

pub fn lookup_button_by_id(ui_id: &str) -> Option<&'static ButtonDef> {
    BUTTON_DEFS.iter().find(|b| b.ui_id == ui_id)
}

pub fn lookup_button_by_slot(slot: u8) -> Option<&'static ButtonDef> {
    BUTTON_DEFS.iter().find(|b| b.slot == slot)
}

pub fn lookup_led_mode(mode_id: u8) -> &'static LedModeSpec {
    LED_MODES
        .iter()
        .find(|m| m.mode_id == mode_id)
        .unwrap_or(&LED_MODES[3])
}

pub fn lookup_func_name(norm_code: u8) -> Option<&'static str> {
    BUTTON_FUNCTIONS
        .iter()
        .find(|f| f.code == norm_code)
        .map(|f| f.name)
}

pub fn dpi_to_code(dpi: u32) -> u8 {
    DPI_CODE_TABLE
        .iter()
        .min_by_key(|(_, d)| (*d as i64 - dpi as i64).abs())
        .map(|(c, _)| *c)
        .unwrap_or(8)
}

pub fn code_to_dpi(code: u8) -> u32 {
    if let Some((_, d)) = DPI_CODE_TABLE.iter().find(|(c, _)| *c == code) {
        return *d;
    }
    DPI_CODE_TABLE
        .iter()
        .min_by_key(|(c, _)| (*c as i32 - code as i32).abs())
        .map(|(_, d)| *d)
        .unwrap_or(1600)
}

pub fn polling_rate_to_byte(hz: u16) -> Option<u8> {
    match hz {
        1000 => Some(0x00),
        500 => Some(0x01),
        250 => Some(0x03),
        125 => Some(0x07),
        _ => None,
    }
}

pub fn byte_to_polling_rate(raw: u8) -> u16 {
    match raw {
        0x00 => 1000,
        0x01 => 500,
        0x03 => 250,
        0x07 => 125,
        _ => 500,
    }
}

pub fn polling_divisor_for_rate(hz: u16) -> u8 {
    match hz {
        1000 => 1,
        500 => 2,
        250 => 4,
        125 => 8,
        _ => 2,
    }
}
