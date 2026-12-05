use crate::theme::{self as t, blend_colors};
use eframe::egui::{self, Color32, Pos2, Response, RichText, Sense, Stroke, emath};
use std::f32::consts::TAU;
use std::ops::RangeInclusive;

/// Compute vertices for a crisp pointy-top regular hexagon centered at `c`.
pub fn hex_points_pointy(c: Pos2, radius: f32) -> Vec<Pos2> {
    (0..6)
        .map(|i| {
            let a = (TAU / 6.0) * i as f32 + (TAU / 12.0);
            Pos2::new(c.x + radius * a.cos(), c.y + radius * a.sin())
        })
        .collect()
}

/// Compact hexagon tick box switch matching OpenMouse's hexagon identity.
pub fn toggle_switch(ui: &mut egui::Ui, on: &mut bool) -> Response {
    let desired_size = egui::vec2(24.0, 22.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, Sense::click());
    if response.clicked() && ui.is_enabled() {
        *on = !*on;
        response.mark_changed();
    }
    if response.hovered() && ui.is_enabled() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
        let hovered = ui.ctx().animate_bool_responsive(
            response.id.with("hover"),
            response.hovered() && enabled,
        );

        let fill = if !enabled {
            t::SURFACE_2
        } else {
            let off_c = blend_colors(t::SURFACE_2, t::SURFACE_3, hovered);
            let on_c = blend_colors(t::ACCENT, t::ACCENT_HOVER, hovered * 0.65);
            blend_colors(off_c, on_c, how_on)
        };
        let border_col = if !enabled {
            t::LINE
        } else {
            let base_b = blend_colors(t::LINE_STRONG, t::ACCENT, how_on);
            blend_colors(base_b, Color32::WHITE, hovered * 0.9)
        };

        let c = rect.center();
        let pts = hex_points_pointy(c, 9.8);
        let p = ui.painter();
        p.add(egui::Shape::convex_polygon(pts, fill, Stroke::new(1.2, border_col)));

        if how_on > 0.05 {
            let tick_col = if enabled {
                t::BG.linear_multiply(how_on)
            } else {
                t::TEXT_3.linear_multiply(how_on)
            };
            let s = Stroke::new(2.0, tick_col);
            let p1 = Pos2::new(c.x - 4.0, c.y + 0.3);
            let p2 = Pos2::new(c.x - 1.0, c.y + 3.4);
            let p3 = Pos2::new(c.x + 4.4, c.y - 2.8);
            p.line_segment([p1, p2], s);
            p.line_segment([p2, p3], s);
        }
    }

    response
}

/// Signal-red line slider matching `gm320-control`'s original QSlider look with smooth thumb glow.
pub fn red_slider<T: emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut T,
    range: RangeInclusive<T>,
    step: Option<f64>,
) -> Response {
    let min = range.start().to_f64();
    let max = range.end().to_f64();
    let width = ui.available_width().max(64.0);
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(width, 22.0), Sense::click_and_drag());

    if response.hovered() && ui.is_enabled() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let pad = 8.0;
    let track_l = rect.left() + pad;
    let track_r = (rect.right() - pad).max(track_l + 1.0);

    if (response.dragged() || response.clicked())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let frac = ((pointer.x - track_l) / (track_r - track_l)).clamp(0.0, 1.0) as f64;
        let mut raw = min + frac * (max - min);
        if let Some(st) = step
            && st > 0.0
        {
            raw = ((raw - min) / st).round() * st + min;
        } else if T::INTEGRAL {
            raw = raw.round();
        }
        let clamped = raw.clamp(min, max);
        let next = T::from_f64(clamped);
        if (next.to_f64() - value.to_f64()).abs() > 1e-6 {
            *value = next;
            response.mark_changed();
        }
    }

    if ui.is_rect_visible(rect) {
        let cur = value.to_f64().clamp(min, max);
        let frac = if (max - min).abs() > 1e-9 {
            ((cur - min) / (max - min)) as f32
        } else {
            0.0
        };
        let handle_x = emath::lerp(track_l..=track_r, frac);
        let cy = rect.center().y;

        let active_anim = ui.ctx().animate_bool_responsive(
            response.id.with("hot"),
            response.hovered() || response.dragged(),
        );
        let p = ui.painter();
        p.line_segment(
            [Pos2::new(track_l, cy), Pos2::new(track_r, cy)],
            Stroke::new(2.0, t::LINE_STRONG),
        );
        if handle_x > track_l {
            p.line_segment(
                [Pos2::new(track_l, cy), Pos2::new(handle_x, cy)],
                Stroke::new(2.0, t::ACCENT),
            );
        }
        let thumb_col = blend_colors(t::TEXT, t::ACCENT_HOVER, active_anim);
        let thumb_border = blend_colors(t::ACCENT, Color32::WHITE, active_anim);
        let pts = hex_points_pointy(Pos2::new(handle_x, cy), 6.2 + 1.1 * active_anim);
        p.add(egui::Shape::convex_polygon(
            pts,
            thumb_col,
            Stroke::new(1.4, thumb_border),
        ));
    }

    response
}

/// Interactive button with smooth border box glow and bright text glow on hover.
pub fn glow_button(ui: &mut egui::Ui, label: &str, primary: bool, enabled: bool) -> Response {
    let id = ui.make_persistent_id(("gbtn", label));
    let txt = RichText::new(label).size(13.5);
    let galley = ui.painter().layout_no_wrap(
        txt.text().to_string(),
        egui::FontId::proportional(13.5),
        Color32::WHITE,
    );
    let desired = egui::vec2(galley.size().x + 24.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(
        desired,
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if resp.hovered() && enabled {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let hover_t = ui
        .ctx()
        .animate_bool_responsive(id, resp.hovered() && enabled);

    let (fill, border, text_col) = if !enabled {
        (t::SURFACE_1, t::LINE, t::TEXT_3)
    } else if primary {
        (
            blend_colors(t::ACCENT, t::ACCENT_HOVER, hover_t),
            blend_colors(t::ACCENT, Color32::WHITE, hover_t * 0.85),
            t::BG,
        )
    } else {
        (
            blend_colors(t::SURFACE_2, t::SURFACE_3, hover_t),
            blend_colors(t::LINE_STRONG, Color32::WHITE, hover_t * 0.9),
            blend_colors(t::TEXT_2, Color32::WHITE, hover_t),
        )
    };

    let p = ui.painter();
    p.rect_filled(rect, 4.0, fill);
    p.rect_stroke(rect, 4.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        if primary {
            egui::FontId::new(13.5, egui::FontFamily::Name(t::FONT_DISPLAY.into()))
        } else {
            egui::FontId::proportional(13.5)
        },
        text_col,
    );
    resp
}

/// Crisp vector status circle indicator (vertically centered with status text).
pub fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 28.0), Sense::hover());
    let c = rect.center() + egui::vec2(0.0, 1.5);
    let p = ui.painter();
    p.circle_filled(c, 6.8, color.linear_multiply(0.22));
    p.circle_filled(c, 4.0, color);
}

/// Numbered red hexagon badge matching `HexBadge` from `gm320-control`.
pub fn hex_badge(ui: &mut egui::Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), Sense::hover());
    let c = rect.center();
    let pts = hex_points_pointy(c, 14.0);
    let p = ui.painter();
    p.add(egui::Shape::convex_polygon(pts, t::ACCENT, Stroke::NONE));
    p.text(
        c,
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::new(
            if text.len() < 2 { 13.5 } else { 11.5 },
            egui::FontFamily::Name(t::FONT_DISPLAY.into()),
        ),
        t::BG,
    );
}

/// Clean horizontal separator line.
pub fn hline(ui: &mut egui::Ui) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 1.0), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.center().y),
            Pos2::new(rect.right(), rect.center().y),
        ],
        Stroke::new(1.0, t::LINE),
    );
}

pub fn rounded_color_chip(ui: &mut egui::Ui, color: Color32, size: egui::Vec2) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let hov = ui
        .ctx()
        .animate_bool_responsive(resp.id.with("chip_hov"), resp.hovered());
    let border = blend_colors(t::LINE_STRONG, Color32::WHITE, hov * 0.9);
    let radius = (size.x.min(size.y) * 0.48).max(8.0);
    let pts = hex_points_pointy(rect.center(), radius);
    ui.painter()
        .add(egui::Shape::convex_polygon(pts, color, Stroke::new(1.2, border)));
    resp
}

/// Hexagon color picker swatch button opening egui's color picker popup.
pub fn hex_color_edit_button(ui: &mut egui::Ui, srgb: &mut [u8; 3], size: egui::Vec2) -> Response {
    let popup_id = ui.auto_id_with("hex_color_popup");
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let hot = resp.hovered() || open;
    let hov = ui
        .ctx()
        .animate_bool_responsive(resp.id.with("hex_pick_hov"), hot);
    let cur = Color32::from_rgb(srgb[0], srgb[1], srgb[2]);
    let border = blend_colors(t::LINE_STRONG, Color32::WHITE, hov * 0.95);
    let radius = (size.x.min(size.y) * 0.48).max(8.0);
    let pts = hex_points_pointy(rect.center(), radius);
    ui.painter()
        .add(egui::Shape::convex_polygon(pts, cur, Stroke::new(1.3, border)));

    let mut changed = false;
    let mut col32 = cur;
    egui::Popup::menu(&resp)
        .id(popup_id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.spacing_mut().slider_width = 275.0;
            if egui::color_picker::color_picker_color32(
                ui,
                &mut col32,
                egui::color_picker::Alpha::Opaque,
            ) {
                srgb[0] = col32.r();
                srgb[1] = col32.g();
                srgb[2] = col32.b();
                changed = true;
            }
        });
    if changed {
        resp.mark_changed();
    }
    resp
}
