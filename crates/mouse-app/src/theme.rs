use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    Visuals,
};

pub const BG: Color32 = Color32::from_rgb(0x00, 0x00, 0x00);
pub const SURFACE_1: Color32 = Color32::from_rgb(0x0A, 0x0A, 0x0C);
pub const SURFACE_2: Color32 = Color32::from_rgb(0x12, 0x12, 0x15);
pub const SURFACE_3: Color32 = Color32::from_rgb(0x1A, 0x1A, 0x1E);
pub const LINE: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x23);
pub const LINE_STRONG: Color32 = Color32::from_rgb(0x2E, 0x2E, 0x35);
pub const TEXT: Color32 = Color32::from_rgb(0xEC, 0xEC, 0xF0);
pub const TEXT_2: Color32 = Color32::from_rgb(0xB4, 0xB4, 0xBE);
pub const TEXT_3: Color32 = Color32::from_rgb(0x7C, 0x7C, 0x87);
#[allow(dead_code)]
pub const TEXT_OFF: Color32 = Color32::from_rgb(0x55, 0x55, 0x5E);
pub const ACCENT: Color32 = Color32::from_rgb(0xFF, 0x45, 0x52);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0xFF, 0x66, 0x70);
pub const ACCENT_TINT: Color32 = Color32::from_rgb(0x2A, 0x0B, 0x0E);
pub const ACCENT_LINE: Color32 = Color32::from_rgb(0x6B, 0x1C, 0x23);
pub const OK: Color32 = Color32::from_rgb(0x41, 0xD9, 0x8A);
pub const WARN: Color32 = Color32::from_rgb(0xFF, 0xB5, 0x47);
pub const MOUSE_BODY: Color32 = Color32::from_rgb(0x0D, 0x0D, 0x10);
pub const MOUSE_SHELL: Color32 = Color32::from_rgb(0x13, 0x13, 0x17);
pub const MOUSE_EDGE: Color32 = Color32::from_rgb(0x34, 0x34, 0x3C);

pub const SWATCHES: [&str; 8] = [
    "#ff4552", "#ff8a1f", "#ffd60a", "#41d98a", "#22d3ee", "#3b82f6", "#a855f7", "#ececf0",
];

pub const RAINBOW_LEDS: [Color32; 8] = [
    Color32::from_rgb(0xFF, 0x3B, 0x30),
    Color32::from_rgb(0xFF, 0x95, 0x00),
    Color32::from_rgb(0xFF, 0xD6, 0x0A),
    Color32::from_rgb(0x34, 0xC7, 0x59),
    Color32::from_rgb(0x32, 0xD2, 0xFF),
    Color32::from_rgb(0x58, 0x56, 0xFF),
    Color32::from_rgb(0xD6, 0x3B, 0xFF),
    Color32::from_rgb(0xFF, 0x2D, 0x78),
];

pub const FONT_DISPLAY: &str = "ChakraPetch";

pub fn install_fonts_and_style(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "plex".into(),
        FontData::from_static(include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf")).into(),
    );
    fonts.font_data.insert(
        "chakra".into(),
        FontData::from_static(include_bytes!("../assets/fonts/ChakraPetch-SemiBold.ttf")).into(),
    );
    fonts.font_data.insert(
        "jbmono".into(),
        FontData::from_static(include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf")).into(),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "plex".into());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "jbmono".into());
    fonts.families.insert(
        FontFamily::Name(FONT_DISPLAY.into()),
        vec!["chakra".into(), "plex".into()],
    );
    ctx.set_fonts(fonts);

    let mut style = (*ctx.global_style()).clone();
    style.text_styles = [
        (TextStyle::Small, FontId::new(12.5, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
        (TextStyle::Heading, FontId::new(18.5, FontFamily::Name(FONT_DISPLAY.into()))),
        (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.interaction.selectable_labels = false;

    let mut vis = Visuals::dark();
    vis.panel_fill = SURFACE_1;
    vis.window_fill = BG;
    vis.extreme_bg_color = SURFACE_2;
    vis.faint_bg_color = SURFACE_2;
    vis.selection.bg_fill = ACCENT_TINT;
    vis.selection.stroke = Stroke::new(1.0, ACCENT);
    vis.widgets.noninteractive.bg_fill = SURFACE_1;
    vis.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    vis.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_2);
    vis.widgets.inactive.bg_fill = SURFACE_2;
    vis.widgets.inactive.weak_bg_fill = SURFACE_2;
    vis.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE_STRONG);
    vis.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    vis.widgets.inactive.corner_radius = CornerRadius::same(4);
    vis.widgets.hovered.bg_fill = SURFACE_3;
    vis.widgets.hovered.weak_bg_fill = SURFACE_3;
    vis.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::WHITE);
    vis.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    vis.widgets.hovered.corner_radius = CornerRadius::same(4);
    vis.widgets.active.bg_fill = ACCENT_TINT;
    vis.widgets.active.weak_bg_fill = ACCENT_TINT;
    vis.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    vis.widgets.active.fg_stroke = Stroke::new(1.0, ACCENT);
    vis.widgets.active.corner_radius = CornerRadius::same(4);
    style.visuals = vis;
    ctx.set_global_style(style);
}

pub fn scale_color(c: Color32, factor: f32) -> Color32 {
    let f = factor.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (c.r() as f32 * f).round() as u8,
        (c.g() as f32 * f).round() as u8,
        (c.b() as f32 * f).round() as u8,
        c.a(),
    )
}

pub fn blend_colors(c0: Color32, c1: Color32, t: f32) -> Color32 {
    let k = t.clamp(0.0, 1.0);
    Color32::from_rgb(
        (c0.r() as f32 * (1.0 - k) + c1.r() as f32 * k).round() as u8,
        (c0.g() as f32 * (1.0 - k) + c1.g() as f32 * k).round() as u8,
        (c0.b() as f32 * (1.0 - k) + c1.b() as f32 * k).round() as u8,
    )
}
