use crate::theme::{self as t, RAINBOW_LEDS, blend_colors, scale_color};
use eframe::egui::{
    self, Align2, Color32, FontFamily, FontId, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke,
    epaint::{PathStroke, Vertex},
};
use mouse_core::geometry::MouseShape;
use mouse_core::{ButtonDef, MouseStateSnapshot, SoundReactiveMode};
use mouse_devices::gm320::constants::{MODE_LED_OFF, MODE_SOUND_REACTIVE};
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::OnceLock;

const LEFT_COL: [&str; 4] = ["1", "6", "7", "8"];
const RIGHT_COL: [&str; 4] = ["3", "2", "4", "5"];
const LABEL_H: f32 = 44.0;
const GAP_Y: f32 = 10.0;

fn adaptive_callout_dims(canvas_w: f32) -> (f32, f32) {
    let label_w = (canvas_w * 0.25).clamp(108.0, 170.0);
    let label_gap = (canvas_w * 0.042).clamp(14.0, 38.0);
    (label_w, label_gap)
}

struct CachedGeometry {
    body_pts: Vec<[f32; 2]>,
    body_idx: Vec<u32>,
    thumb_pts: Vec<[f32; 2]>,
    thumb_idx: Vec<u32>,
    strips: Vec<(Vec<[f32; 2]>, Vec<u32>)>,
    buttons: HashMap<String, (Vec<[f32; 2]>, Vec<u32>)>,
}

static CACHED_GEOM: OnceLock<CachedGeometry> = OnceLock::new();

fn cached_geom(shape: &MouseShape) -> &'static CachedGeometry {
    CACHED_GEOM.get_or_init(|| {
        let mut buttons = HashMap::new();
        for id in LEFT_COL.iter().chain(RIGHT_COL.iter()) {
            if let Some(pts) = shape.button_polygon(id) {
                let idx = ear_clip_triangulate(&pts);
                buttons.insert((*id).to_string(), (pts, idx));
            }
        }
        let strips = shape
            .strips
            .iter()
            .map(|pts| (pts.clone(), ear_clip_triangulate(pts)))
            .collect();
        CachedGeometry {
            body_idx: ear_clip_triangulate(&shape.body),
            body_pts: shape.body.clone(),
            thumb_idx: ear_clip_triangulate(&shape.thumb),
            thumb_pts: shape.thumb.clone(),
            strips,
            buttons,
        }
    })
}

pub struct MouseViewState {
    pub selected_btn: String,
    pub hovered_btn: String,
    pub phase: f32,
    pub click_burst: f32,
    pub active_react_type: u8,
    pub sound_mode: SoundReactiveMode,
    pub audio_level: f32,
    pub flash_timers: HashMap<String, f32>,
}

impl Default for MouseViewState {
    fn default() -> Self {
        Self {
            selected_btn: "6".to_string(),
            hovered_btn: String::new(),
            phase: 0.0,
            click_burst: 0.0,
            active_react_type: 0,
            sound_mode: SoundReactiveMode::Wave,
            audio_level: 0.0,
            flash_timers: HashMap::new(),
        }
    }
}

impl MouseViewState {
    pub fn tick(&mut self, dt: f32, speed: u8) {
        let rate = 0.35 + (speed.min(5) as f32) * 0.42;
        self.phase = (self.phase + dt * rate) % 1000.0;
        if self.click_burst > 0.0 {
            self.click_burst = (self.click_burst - dt * 1.8).max(0.0);
        }
        self.flash_timers.retain(|_, v| {
            *v -= dt;
            *v > 0.0
        });
    }

    /// Render the vector mouse canvas and return `Some(ui_id)` if a button or callout was clicked.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        shape: &MouseShape,
        btn_defs: &[ButtonDef],
        state: &MouseStateSnapshot,
        spec_audio_reactive: bool,
        spec_uses_bright: bool,
        spec_uses_single_toggle: bool,
    ) -> Option<String> {
        let avail = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(avail, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        let geom = cached_geom(shape);

        let mw = shape.size[0];
        let mh = shape.size[1];
        let (label_w, label_gap) = adaptive_callout_dims(rect.width());
        let avail_h = (rect.height() - 24.0).max(80.0);
        let avail_w = (rect.width() - 2.0 * (label_w + label_gap + 6.0)).max(90.0);
        let s = (avail_h / mh).min(avail_w / mw).max(0.18);
        let ox = rect.left() + (rect.width() - mw * s) * 0.5;
        let oy = rect.top() + (rect.height() - mh * s) * 0.5;
        let map = |p: [f32; 2]| Pos2::new(ox + p[0] * s, oy + p[1] * s);

        let label_rects = compute_label_rects(rect, shape, s, ox, oy, label_w, label_gap);

        // Hit-testing
        let mut clicked_btn: Option<String> = None;
        if let Some(pos) = response.hover_pos().or_else(|| response.interact_pointer_pos()) {
            self.hovered_btn = hit_test(pos, &label_rects, geom, s, ox, oy);
            if !self.hovered_btn.is_empty() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        } else {
            self.hovered_btn.clear();
        }

        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let hit = hit_test(pos, &label_rects, geom, s, ox, oy);
            if !hit.is_empty() {
                if let Some(bs) = state.buttons.iter().find(|b| b.ui_id == hit) {
                    if state.led_mode_id != 12 || bs.react_enabled {
                        self.active_react_type = bs.react_type;
                        self.click_burst = 1.0;
                    }
                }
                clicked_btn = Some(hit);
            } else if state.led_mode_id != 12 {
                self.click_burst = 1.0;
            }
        }

        // 1. Body & thumb silhouette
        paint_solid_poly(
            &painter,
            &geom.body_pts,
            &geom.body_idx,
            map,
            t::MOUSE_BODY,
            Stroke::new(1.2, t::MOUSE_EDGE),
        );
        paint_solid_poly(
            &painter,
            &geom.thumb_pts,
            &geom.thumb_idx,
            map,
            t::MOUSE_SHELL,
            Stroke::new(1.2, t::MOUSE_EDGE),
        );

        // 2. Animated RGB perimeter strips + halos
        let pal = active_palette(state);
        let stage_col = state
            .dpi_stages
            .get(state.active_dpi_stage)
            .map(|st| Color32::from_rgb(st.color.r, st.color.g, st.color.b))
            .unwrap_or(t::ACCENT);
        let eff_bright = if spec_uses_bright {
            state.led_brightness
        } else {
            7
        };
        let mut b_scale = 0.14 + 0.86 * (eff_bright as f32 / 7.0);
        if spec_audio_reactive && self.audio_level > 0.01 {
            b_scale *= 0.25 + 0.75 * self.audio_level;
        }
        let two_way = state.led_direction == 2 || state.led_symmetry;
        let single_col = state.led_single_color && spec_uses_single_toggle;

        let anim = LedSampleContext {
            mode_id: state.led_mode_id,
            phase: self.phase,
            b_scale,
            stage_col,
            direction: state.led_direction,
            two_way,
            overwrite: state.led_overwrite,
            single_color: single_col,
            click_burst: self.click_burst,
            react_type: self.active_react_type,
            sound_mode: self.sound_mode,
            audio_level: self.audio_level,
            cx: mw * 0.52,
            cy: mh * 0.62,
            mh,
            pal: &pal,
        };

        let (wheel_col, glow_str) = anim.wheel_and_glow();
        let lit = state.led_mode_id != MODE_LED_OFF && glow_str > 0.01;

        for (pts, idx) in &geom.strips {
            let mut mesh = Mesh::default();
            for &pt in pts {
                let col = if state.led_mode_id == MODE_LED_OFF {
                    t::LINE_STRONG
                } else {
                    anim.sample_point(pt[0], pt[1])
                };
                mesh.vertices.push(Vertex {
                    pos: map(pt),
                    uv: egui::epaint::WHITE_UV,
                    color: col,
                });
            }
            mesh.indices.extend_from_slice(idx);
            painter.add(Shape::mesh(mesh));
        }
        paint_ant_esports_logo(&painter, &map, s, &anim, state.led_mode_id, lit, glow_str);

        // 3. Mouse button polygons & selection states
        for id in LEFT_COL.iter().chain(RIGHT_COL.iter()) {
            let Some((pts, idx)) = geom.buttons.get(*id) else {
                continue;
            };
            let main_btn = *id == "1" || *id == "2";
            let mut fill = if main_btn {
                t::MOUSE_BODY
            } else {
                Color32::from_rgb(0x09, 0x09, 0x0B)
            };
            let mut stroke = if main_btn {
                Stroke::NONE
            } else {
                Stroke::new(1.2, t::MOUSE_EDGE)
            };
            if *id == self.hovered_btn {
                if main_btn {
                    fill = t::SURFACE_3;
                } else {
                    stroke = Stroke::new(1.2, t::TEXT_3);
                }
            }
            if *id == self.selected_btn {
                fill = t::ACCENT_TINT;
                if !main_btn {
                    stroke = Stroke::new(1.8, t::ACCENT);
                }
            }
            paint_solid_poly(&painter, pts, idx, map, fill, stroke);

            if let Some(ft) = self.flash_timers.get(*id) {
                let alpha = (ft / 0.25).clamp(0.0, 1.0) * 0.55;
                paint_solid_poly(
                    &painter,
                    pts,
                    idx,
                    map,
                    t::ACCENT.linear_multiply(alpha),
                    Stroke::NONE,
                );
            }
        }

        // 4. Crisp wheel LED rim + ribs
        if let Some((wheel_pts, _)) = geom.buttons.get("3") {
            let screen_wheel: Vec<Pos2> = wheel_pts.iter().map(|&p| map(p)).collect();
            if lit {
                painter.add(Shape::closed_line(
                    screen_wheel.clone(),
                    PathStroke::new(8.0, wheel_col.linear_multiply(0.24 * glow_str)),
                ));
            }
            painter.add(Shape::closed_line(
                screen_wheel,
                PathStroke::new(2.8, wheel_col),
            ));
        }
        for rib in &shape.wheel_ribs {
            painter.line_segment([map(rib[0]), map(rib[1])], Stroke::new(1.4, t::MOUSE_EDGE));
        }

        // 5. Callout badges, elbows & summary cards
        let mouse_l = ox;
        let mouse_r = ox + mw * s;
        for bdef in btn_defs {
            let b = bdef.ui_id;
            let Some(rr) = label_rects.get(b) else {
                continue;
            };
            let Some(anchor_raw) = shape.anchor(b) else {
                continue;
            };
            let active = b == self.selected_btn;
            let hot = b == self.hovered_btn || self.flash_timers.contains_key(b);
            let a = map(anchor_raw);
            let left = rr.center().x < a.x;
            let ax = a.x.floor() + 0.5;
            let mut ay = a.y.floor() + 0.5;
            let cy = rr.center().y.floor() + 0.5;
            if (cy - ay).abs() > 0.5
                && let Some((bpts, _)) = geom.buttons.get(b)
                && point_in_poly([(ax - ox) / s, (cy - oy) / s], bpts)
            {
                ay = cy;
            }
            let edge_x = if left { rr.right() } else { rr.left() };
            let elbow_x = if left { mouse_l - 14.0 } else { mouse_r + 14.0 };
            let dy = (cy - ay).abs();
            let mut turn_x = if left { elbow_x + dy } else { elbow_x - dy };
            if (left && turn_x > ax) || (!left && turn_x < ax) {
                turn_x = ax;
            }
            let lcol = if active {
                t::ACCENT
            } else if hot {
                t::TEXT_3
            } else {
                t::LINE_STRONG
            };
            let mut pts = vec![Pos2::new(ax, ay)];
            if dy >= 1.0 {
                pts.push(Pos2::new(turn_x, ay));
                pts.push(Pos2::new(elbow_x, cy));
            }
            pts.push(Pos2::new(edge_x, cy));
            painter.add(Shape::line(pts, PathStroke::new(1.0, lcol)));
            painter.circle_filled(Pos2::new(ax, ay), 2.5, lcol);

            // Card background (chamfered rect with smooth hover/selection fade)
            let anim_sel = ui.ctx().animate_bool_responsive(ui.make_persistent_id(("callout_sel", b)), active);
            let anim_hot = ui.ctx().animate_bool_responsive(ui.make_persistent_id(("callout_hot", b)), hot && !active);
            let card_pts = chamfer_points(*rr, 6.0);
            if anim_sel > 0.01 {
                painter.add(Shape::convex_polygon(
                    card_pts.clone(),
                    t::ACCENT_TINT.linear_multiply(anim_sel),
                    Stroke::new(1.0, t::ACCENT_LINE.linear_multiply(anim_sel)),
                ));
            }
            if anim_hot > 0.01 && anim_sel < 0.99 {
                painter.add(Shape::convex_polygon(
                    card_pts,
                    t::SURFACE_2.linear_multiply(anim_hot * (1.0 - anim_sel)),
                    Stroke::new(1.0, Color32::WHITE.linear_multiply(0.35 * anim_hot)),
                ));
            }

            // Hexagon badge
            let badge_c = if left {
                Pos2::new(rr.right() - 22.0, cy)
            } else {
                Pos2::new(rr.left() + 22.0, cy)
            };
            let hex = hexagon_points(badge_c, 12.5 + 0.8 * anim_sel);
            let badge_fill = blend_colors(t::BG, t::ACCENT, anim_sel);
            let stroke_c = if self.flash_timers.contains_key(b) {
                t::ACCENT
            } else {
                blend_colors(t::TEXT_3, t::ACCENT, anim_sel)
            };
            painter.add(Shape::convex_polygon(
                hex,
                badge_fill,
                if anim_sel > 0.5 { Stroke::NONE } else { Stroke::new(1.3, stroke_c) },
            ));
            painter.text(
                badge_c,
                Align2::CENTER_CENTER,
                b,
                FontId::new(13.0, FontFamily::Name(t::FONT_DISPLAY.into())),
                blend_colors(t::TEXT, t::BG, anim_sel),
            );

            let summary = state
                .buttons
                .iter()
                .find(|bs| bs.ui_id == b)
                .map(|bs| bs.summary.as_str())
                .unwrap_or("Default");
            let text_pos_top = if left {
                Pos2::new(rr.right() - 42.0, cy - 8.0)
            } else {
                Pos2::new(rr.left() + 42.0, cy - 8.0)
            };
            let text_pos_sub = if left {
                Pos2::new(rr.right() - 42.0, cy + 9.0)
            } else {
                Pos2::new(rr.left() + 42.0, cy + 9.0)
            };
            let align = if left {
                Align2::RIGHT_CENTER
            } else {
                Align2::LEFT_CENTER
            };
            painter.text(
                text_pos_top,
                align,
                summary,
                FontId::proportional(14.0),
                t::TEXT,
            );
            painter.text(
                text_pos_sub,
                align,
                bdef.name,
                FontId::proportional(11.5),
                t::TEXT_3,
            );
        }

        clicked_btn
    }
}

fn active_palette(state: &MouseStateSnapshot) -> Vec<Color32> {
    let mut out = Vec::new();
    for (i, c) in state.cycle_colors.iter().enumerate() {
        if ((state.cycle_mask >> i) & 1) != 0 {
            out.push(Color32::from_rgb(c.r, c.g, c.b));
        }
    }
    if out.is_empty() {
        if let Some(c) = state.cycle_colors.first() {
            out.push(Color32::from_rgb(c.r, c.g, c.b));
        } else {
            out.extend_from_slice(&RAINBOW_LEDS[..7]);
        }
    }
    out
}

struct LedSampleContext<'a> {
    mode_id: u8,
    phase: f32,
    b_scale: f32,
    stage_col: Color32,
    direction: u8,
    two_way: bool,
    overwrite: bool,
    single_color: bool,
    click_burst: f32,
    react_type: u8,
    sound_mode: SoundReactiveMode,
    audio_level: f32,
    cx: f32,
    cy: f32,
    mh: f32,
    pal: &'a [Color32],
}

impl<'a> LedSampleContext<'a> {
    fn dir_sign(&self) -> f32 {
        if self.direction == 1 { 1.0 } else { -1.0 }
    }

    fn sample_pal(&self, frac: f32) -> Color32 {
        let n = self.pal.len();
        let pos = frac.rem_euclid(1.0) * n as f32;
        let i0 = (pos.floor() as usize) % n;
        let i1 = (i0 + 1) % n;
        let f = pos - pos.floor();
        blend_colors(self.pal[i0], self.pal[i1], f)
    }

    fn conical_frac(&self, x: f32, y: f32, angle_deg: f32) -> f32 {
        // Qt QConicalGradient angle is counter-clockwise from +X; screen +Y is down, so negate dy.
        let deg = (-(y - self.cy)).atan2(x - self.cx).to_degrees();
        ((deg - angle_deg).rem_euclid(360.0)) / 360.0
    }

    fn wheel_and_glow(&self) -> (Color32, f32) {
        let ph = self.phase;
        let n = self.pal.len();
        let ds = self.dir_sign();
        let dark = Color32::from_rgb(0x10, 0x11, 0x16);

        match self.mode_id {
            MODE_LED_OFF => (t::LINE_STRONG, 0.0),
            0 => {
                let p = 0.08 + 0.92 * (0.5 - 0.5 * (ph * 2.1).cos());
                (scale_color(self.stage_col, self.b_scale * p), self.b_scale * p)
            }
            1 => {
                let cyc = ph * 2.0;
                let p = 0.06 + 0.94 * (0.5 - 0.5 * cyc.cos());
                let idx = (cyc / TAU).floor() as usize % n;
                (scale_color(self.pal[idx], self.b_scale * p), self.b_scale * p)
            }
            2 => (scale_color(self.stage_col, self.b_scale), self.b_scale),
            3 => {
                if self.direction == 3 || self.overwrite {
                    let step = ph * 0.45;
                    let idx = step.floor() as usize % n;
                    (scale_color(self.pal[idx], self.b_scale), self.b_scale)
                } else if self.two_way {
                    let shift = (ph * 0.35).rem_euclid(1.0);
                    (scale_color(self.sample_pal(shift), self.b_scale), self.b_scale)
                } else {
                    let ang = (ds * ph * 115.0).rem_euclid(360.0);
                    let top_f = ((90.0 - ang).rem_euclid(360.0)) / 360.0;
                    (scale_color(self.sample_pal(top_f), self.b_scale), self.b_scale)
                }
            }
            4 => {
                let (wf, lead) = if self.two_way {
                    let lap = (ph * 2.2 / TAU).floor() as usize;
                    let pos = 0.5 - 0.5 * (ph * 2.2).cos();
                    let wf = (1.0 - pos / 0.35).clamp(0.0, 1.0).powf(1.4);
                    (wf, self.pal[lap % n])
                } else {
                    let lap = (ph * 135.0 / 360.0).floor() as usize;
                    let ang = (ds * ph * 135.0).rem_euclid(360.0);
                    let ang_dist = ((90.0 - ang + 180.0).rem_euclid(360.0) - 180.0).abs();
                    let wf = (1.0 - ang_dist / 65.0).clamp(0.0, 1.0).powf(1.6);
                    (wf, self.pal[lap % n])
                };
                let hi = scale_color(lead, self.b_scale);
                (blend_colors(dark, hi, wf), self.b_scale * (0.30 + 0.70 * wf))
            }
            5 => {
                let col = if self.single_color {
                    self.stage_col
                } else {
                    self.pal[(ph * 0.55).floor() as usize % n]
                };
                (scale_color(col, self.b_scale), self.b_scale)
            }
            6 => {
                let c = hsv_to_color32((ph * 0.18).rem_euclid(1.0), 0.96, 1.0);
                (scale_color(c, self.b_scale), self.b_scale)
            }
            7 => {
                let shift = ds * ph * 0.32;
                let c = hsv_to_color32((shift + 0.5).rem_euclid(1.0), 0.95, 1.0);
                (scale_color(c, self.b_scale), self.b_scale)
            }
            8 => {
                let cyc = ph * 1.45;
                let idx = cyc.floor() as usize % n;
                if cyc.fract() < 0.72 {
                    (scale_color(self.pal[idx], self.b_scale), self.b_scale)
                } else {
                    (dark, 0.05)
                }
            }
            9 => {
                let ang = (ds * ph * 205.0).rem_euclid(360.0);
                let top_f = ((90.0 - ang).rem_euclid(360.0)) / 360.0;
                let c = self.star_trek_color(top_f);
                (c, self.b_scale)
            }
            10 => {
                let rp = (ph * 0.75).fract();
                let base = self.pal[(ph * 0.75).floor() as usize % n];
                let s = (1.0 - rp * 0.7).max(0.25);
                (scale_color(base, self.b_scale * s), self.b_scale)
            }
            11 => {
                let pulse = 0.45 + 0.55 * (ph * 3.1).sin().abs();
                let c = self.pal[(ph * 1.1).floor() as usize % n];
                (scale_color(c, self.b_scale * pulse), self.b_scale * pulse)
            }
            MODE_SOUND_REACTIVE => {
                let lvl = if self.audio_level > 0.01 {
                    self.audio_level
                } else {
                    0.35 + 0.35 * (ph * 2.5).sin().abs()
                };
                match self.sound_mode {
                    SoundReactiveMode::Wave => {
                        let ang = (ds * ph * (115.0 + 180.0 * lvl)).rem_euclid(360.0);
                        let top_f = ((90.0 - ang).rem_euclid(360.0)) / 360.0;
                        (scale_color(self.sample_pal(top_f), lvl), lvl)
                    }
                    SoundReactiveMode::Flicker => {
                        let beat = (ph * 2.5).fract() < (0.35 + 0.45 * lvl);
                        if beat && lvl > 0.05 {
                            let c = self.pal[(ph * 2.2).floor() as usize % n];
                            (scale_color(c, 0.35 + 0.65 * lvl), lvl)
                        } else {
                            (dark, 0.05)
                        }
                    }
                    SoundReactiveMode::Starlight => {
                        let idx = (ph * (1.5 + 3.0 * lvl)).floor() as usize % n;
                        let blink = (ph * (3.0 + 4.0 * lvl)).fract() < 0.65;
                        if blink {
                            (scale_color(self.pal[idx], 0.35 + 0.65 * lvl), lvl)
                        } else {
                            (dark, 0.08)
                        }
                    }
                }
            }
            _ => {
                let demo = (ph * 1.5).sin().max(0.0).powi(10);
                let s = self.click_burst.max(demo * 0.65).max(0.05);
                let col = if self.single_color {
                    self.stage_col
                } else {
                    self.pal[(ph * 0.7).floor() as usize % n]
                };
                (scale_color(col, self.b_scale * s), self.b_scale * s)
            }
        }
    }

    fn star_trek_color(&self, frac: f32) -> Color32 {
        let idx = (self.phase * 0.65).floor() as usize;
        let n = self.pal.len();
        let white = scale_color(Color32::WHITE, self.b_scale);
        let acc1 = scale_color(self.pal[idx % n], self.b_scale * 0.92);
        let acc2 = scale_color(self.pal[(idx + 3) % n], self.b_scale * 0.88);
        let dark = Color32::from_rgb(0x10, 0x11, 0x16);
        let f = frac.rem_euclid(1.0);
        if f < 0.10 {
            white
        } else if f < 0.22 {
            blend_colors(white, acc1, (f - 0.10) / 0.12)
        } else if f < 0.34 {
            blend_colors(acc1, dark, (f - 0.22) / 0.12)
        } else if f < 0.46 {
            dark
        } else if f < 0.55 {
            blend_colors(dark, white, (f - 0.46) / 0.09)
        } else if f < 0.66 {
            blend_colors(white, acc2, (f - 0.55) / 0.11)
        } else if f < 0.79 {
            blend_colors(acc2, dark, (f - 0.66) / 0.13)
        } else if f < 0.92 {
            blend_colors(dark, white, (f - 0.79) / 0.13)
        } else {
            white
        }
    }

    fn sample_point(&self, x: f32, y: f32) -> Color32 {
        let ph = self.phase;
        let n = self.pal.len();
        let ds = self.dir_sign();
        let dark = Color32::from_rgb(0x10, 0x11, 0x16);

        match self.mode_id {
            0 | 1 | 2 | 6 | 8 => self.wheel_and_glow().0,
            3 => {
                if self.direction == 3 || self.overwrite {
                    let step = ph * 0.45;
                    let idx = step.floor() as usize % n;
                    let prev = (idx + n - 1) % n;
                    let wipe = step.fract();
                    let t = ((y - self.mh * 0.28) / (self.mh * 0.72)).clamp(0.0, 1.0);
                    let k = ((t - (wipe - 0.08)) / 0.16).clamp(0.0, 1.0);
                    scale_color(blend_colors(self.pal[idx], self.pal[prev], k), self.b_scale)
                } else if self.two_way {
                    let pos = ((y - self.mh * 0.28) / (self.mh * 0.72)).clamp(0.0, 1.0);
                    let u = (pos * 2.0 - 1.0).abs();
                    let shift = (ph * 0.35).rem_euclid(1.0);
                    scale_color(self.sample_pal((u + shift).rem_euclid(1.0)), self.b_scale)
                } else {
                    let ang = (ds * ph * 115.0).rem_euclid(360.0);
                    let f = self.conical_frac(x, y, ang);
                    scale_color(self.sample_pal(f), self.b_scale)
                }
            }
            4 => {
                if self.two_way {
                    let lap = (ph * 2.2 / TAU).floor() as usize;
                    let lead = self.pal[lap % n];
                    let pos = 0.5 - 0.5 * (ph * 2.2).cos();
                    let t = ((y - self.mh * 0.28) / (self.mh * 0.72)).clamp(0.0, 1.0);
                    let dist = (t - pos).abs();
                    let k = (1.0 - dist / 0.11).clamp(0.0, 1.0);
                    blend_colors(dark, scale_color(lead, self.b_scale), k)
                } else {
                    let lap = (ph * 135.0 / 360.0).floor() as usize;
                    let lead = self.pal[lap % n];
                    let ang = (ds * ph * 135.0).rem_euclid(360.0);
                    let f = self.conical_frac(x, y, ang);
                    let dist = f.min(1.0 - f);
                    let hi = scale_color(lead, self.b_scale);
                    if dist <= 0.06 {
                        let mid = scale_color(lead, self.b_scale * 0.45);
                        blend_colors(hi, mid, dist / 0.06)
                    } else if dist <= 0.16 {
                        let mid = scale_color(lead, self.b_scale * 0.45);
                        blend_colors(mid, dark, (dist - 0.06) / 0.10)
                    } else {
                        dark
                    }
                }
            }
            5 => {
                let col = if self.single_color {
                    self.stage_col
                } else {
                    self.pal[(ph * 0.55).floor() as usize % n]
                };
                let ang = (ds * ph * 160.0).rem_euclid(360.0);
                let f = self.conical_frac(x, y, ang);
                let f_tail = if ds < 0.0 { f } else { 1.0 - f };
                let head = scale_color(col, self.b_scale);
                let mid = scale_color(col, self.b_scale * 0.42);
                let tail = scale_color(col, self.b_scale * if self.overwrite { 0.25 } else { 0.06 });
                if f_tail < 0.12 {
                    blend_colors(head, mid, f_tail / 0.12)
                } else if f_tail < 0.38 {
                    blend_colors(mid, tail, (f_tail - 0.12) / 0.26)
                } else if f_tail < 0.95 {
                    tail
                } else {
                    blend_colors(tail, head, (f_tail - 0.95) / 0.05)
                }
            }
            7 => {
                let shift = ds * ph * 0.32;
                let frac = if self.two_way {
                    ((y - self.mh * 0.28) / (self.mh * 0.72)).clamp(0.0, 1.0)
                } else {
                    self.conical_frac(x, y, (ds * ph * 95.0).rem_euclid(360.0))
                };
                scale_color(hsv_to_color32((frac + shift).rem_euclid(1.0), 0.95, 1.0), self.b_scale)
            }
            9 => {
                let ang = (ds * ph * 205.0).rem_euclid(360.0);
                let f = self.conical_frac(x, y, ang);
                self.star_trek_color(f)
            }
            10 => {
                let rp = (ph * 0.75).fract();
                let base = self.pal[(ph * 0.75).floor() as usize % n];
                let d = ((x - self.cx).hypot(y - self.mh * 0.48) / (self.mh * 0.56)).clamp(0.0, 1.0);
                let k = (1.0 - (d - rp).abs() / 0.13).clamp(0.0, 1.0);
                blend_colors(
                    scale_color(base, self.b_scale * 0.14),
                    scale_color(base, self.b_scale),
                    k,
                )
            }
            11 => {
                let pulse = 0.45 + 0.55 * (ph * 3.1).sin().abs();
                let idx = (ph * 1.1).floor() as usize;
                let c1 = self.pal[idx % n];
                let c2 = self.pal[(idx + 3) % n];
                let ang = (ds * ph * 175.0).rem_euclid(360.0);
                let f = (self.conical_frac(x, y, ang) * 2.0).fract();
                let k = (f - 0.5).abs() * 2.0;
                blend_colors(scale_color(c2, self.b_scale * 0.35), scale_color(c1, self.b_scale * pulse), k)
            }
            MODE_SOUND_REACTIVE => {
                let lvl = if self.audio_level > 0.01 {
                    self.audio_level
                } else {
                    0.35 + 0.35 * (ph * 2.5).sin().abs()
                };
                match self.sound_mode {
                    SoundReactiveMode::Wave => {
                        // VU meter strip fill proportional to audio level (bottom->top like 0..11 LEDs)
                        let y_frac = (1.0 - ((y - self.mh * 0.28) / (self.mh * 0.72)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                        if y_frac <= lvl.max(0.08) {
                            let f = self.conical_frac(x, y, (ds * ph * 115.0).rem_euclid(360.0));
                            scale_color(self.sample_pal(f), 0.35 + 0.65 * lvl)
                        } else {
                            dark
                        }
                    }
                    SoundReactiveMode::Flicker => {
                        let beat = (ph * 2.5).fract() < (0.35 + 0.45 * lvl);
                        if beat && lvl > 0.05 {
                            scale_color(self.pal[(ph * 2.2).floor() as usize % n], 0.35 + 0.65 * lvl)
                        } else {
                            dark
                        }
                    }
                    SoundReactiveMode::Starlight => {
                        let idx = (ph * (1.5 + 3.0 * lvl)).floor() as usize % n;
                        let blink = (ph * (3.0 + 4.0 * lvl)).fract() < 0.65;
                        if blink {
                            scale_color(self.pal[idx], 0.35 + 0.65 * lvl)
                        } else {
                            dark
                        }
                    }
                }
            }
            _ => {
                let demo = (ph * 1.5).sin().max(0.0).powi(10);
                let burst = self.click_burst;
                let strength = burst.max(demo * 0.65).max(0.05);
                let col = if self.single_color {
                    self.stage_col
                } else {
                    self.pal[(ph * 0.7).floor() as usize % n]
                };
                if burst > 0.03 {
                    if self.react_type == 1 && !self.single_color {
                        let f = self.conical_frac(x, y, (ph * 260.0).rem_euclid(360.0));
                        return scale_color(self.sample_pal(f), self.b_scale * strength);
                    } else if self.react_type == 2 || self.react_type == 3 {
                        let f = self.conical_frac(x, y, (ph * 300.0).rem_euclid(360.0));
                        let dist = f.min(1.0 - f);
                        let span = if self.react_type == 2 { 0.24 } else { 0.14 };
                        let k = (1.0 - dist / span).clamp(0.0, 1.0);
                        return blend_colors(dark, scale_color(col, self.b_scale * strength), k);
                    }
                }
                scale_color(col, self.b_scale * strength)
            }
        }
    }
}

fn hsv_to_color32(h: f32, s: f32, v: f32) -> Color32 {
    let i = (h * 6.0).floor() as i32;
    let f = h * 6.0 - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t_v = v * (1.0 - (1.0 - f) * s);
    let (r, g, b) = match i.rem_euclid(6) {
        0 => (v, t_v, p),
        1 => (q, v, p),
        2 => (p, v, t_v),
        3 => (p, q, v),
        4 => (t_v, p, v),
        _ => (v, p, q),
    };
    Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}

fn compute_label_rects(
    canvas: Rect,
    shape: &MouseShape,
    s: f32,
    ox: f32,
    oy: f32,
    label_w: f32,
    label_gap: f32,
) -> HashMap<String, Rect> {
    let mouse_l = ox;
    let mouse_r = ox + shape.size[0] * s;
    let mut rects = HashMap::new();
    for (is_left, ids) in [(true, LEFT_COL), (false, RIGHT_COL)] {
        let mut sorted: Vec<(&str, f32)> = ids
            .iter()
            .filter_map(|&id| shape.anchor(id).map(|a| (id, oy + a[1] * s)))
            .collect();
        sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut placed: Vec<(&str, f32)> = Vec::new();
        let mut y_prev = -1e9f32;
        for (id, ay) in sorted {
            let want = ay - LABEL_H * 0.5;
            let y = want.max(y_prev + LABEL_H + GAP_Y).max(canvas.top() + 6.0);
            placed.push((id, y));
            y_prev = y;
        }
        if let Some((_, last_y)) = placed.last() {
            let over = (last_y + LABEL_H) - (canvas.bottom() - 6.0);
            if over > 0.0 {
                for (_, y) in &mut placed {
                    *y = (*y - over).max(canvas.top() + 4.0);
                }
            }
        }
        let x = if is_left {
            (mouse_l - label_gap - label_w).max(canvas.left() + 4.0)
        } else {
            (mouse_r + label_gap).min(canvas.right() - label_w - 4.0)
        };
        for (id, y) in placed {
            rects.insert(
                id.to_string(),
                Rect::from_min_size(Pos2::new(x, y), egui::vec2(label_w, LABEL_H)),
            );
        }
    }
    rects
}

fn hit_test(
    pos: Pos2,
    label_rects: &HashMap<String, Rect>,
    geom: &CachedGeometry,
    s: f32,
    ox: f32,
    oy: f32,
) -> String {
    for (id, r) in label_rects {
        if r.contains(pos) {
            return id.clone();
        }
    }
    let lx = (pos.x - ox) / s;
    let ly = (pos.y - oy) / s;
    for id in ["3", "4", "5", "6", "7", "8", "1", "2"] {
        if let Some((pts, _)) = geom.buttons.get(id)
            && point_in_poly([lx, ly], pts)
        {
            return id.to_string();
        }
    }
    String::new()
}

fn paint_solid_poly(
    painter: &Painter,
    pts: &[[f32; 2]],
    indices: &[u32],
    map: impl Fn([f32; 2]) -> Pos2,
    fill: Color32,
    stroke: Stroke,
) {
    if !indices.is_empty() && fill != Color32::TRANSPARENT {
        let mut mesh = Mesh::default();
        for &pt in pts {
            mesh.vertices.push(Vertex {
                pos: map(pt),
                uv: egui::epaint::WHITE_UV,
                color: fill,
            });
        }
        mesh.indices.extend_from_slice(indices);
        painter.add(Shape::mesh(mesh));
    }
    if stroke != Stroke::NONE && !pts.is_empty() {
        let screen_pts: Vec<Pos2> = pts.iter().map(|&p| map(p)).collect();
        painter.add(Shape::closed_line(screen_pts, PathStroke::new(stroke.width, stroke.color)));
    }
}

/// Draw the backlit ANT ESPORTS palm logo on the mouse shell matching active RGB effects.
fn paint_ant_esports_logo<F>(
    painter: &Painter,
    map: &F,
    s: f32,
    anim: &LedSampleContext<'_>,
    mode_id: u8,
    lit: bool,
    glow_str: f32,
) where
    F: Fn([f32; 2]) -> Pos2,
{
    let draw_stroke_seg = |a: [f32; 2], b: [f32; 2], w_norm: f32| {
        let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        let col = if mode_id == MODE_LED_OFF {
            Color32::from_rgb(0x22, 0x22, 0x28)
        } else {
            anim.sample_point(mid[0], mid[1])
        };
        let pa = map(a);
        let pb = map(b);
        let w = (w_norm * s).max(1.4);
        if lit {
            painter.line_segment(
                [pa, pb],
                Stroke::new(w * 2.1, col.linear_multiply(0.18 * glow_str)),
            );
        }
        painter.line_segment([pa, pb], Stroke::new(w, col));
    };

    // Bold geometric cyber "ANT" mark (centered at x=351, y=664..704)
    let ant_segs: [([f32; 2], [f32; 2]); 9] = [
        ([282.0, 704.0], [313.0, 666.0]),
        ([313.0, 666.0], [313.0, 704.0]),
        ([292.0, 691.0], [312.0, 687.0]),
        ([320.0, 704.0], [330.0, 667.0]),
        ([330.0, 667.0], [352.0, 703.0]),
        ([352.0, 703.0], [362.0, 667.0]),
        ([362.0, 668.0], [420.0, 662.0]),
        ([392.0, 666.0], [382.0, 704.0]),
        ([311.0, 666.0], [321.0, 666.0]),
    ];
    for (a, b) in ant_segs {
        draw_stroke_seg(a, b, 6.8);
    }

    // Condensed "ESPORTS" letters underneath (y=720..752)
    let letters: &[&[([f32; 2], [f32; 2])]] = &[
        &[
            ([268.0, 720.0], [268.0, 750.0]),
            ([268.0, 720.0], [283.0, 720.0]),
            ([268.0, 735.0], [280.0, 735.0]),
            ([268.0, 750.0], [283.0, 750.0]),
        ],
        &[
            ([306.0, 720.0], [292.0, 720.0]),
            ([292.0, 720.0], [292.0, 735.0]),
            ([292.0, 735.0], [306.0, 735.0]),
            ([306.0, 735.0], [306.0, 750.0]),
            ([306.0, 750.0], [292.0, 750.0]),
        ],
        &[
            ([316.0, 750.0], [316.0, 720.0]),
            ([316.0, 720.0], [330.0, 720.0]),
            ([330.0, 720.0], [330.0, 735.0]),
            ([330.0, 735.0], [316.0, 735.0]),
        ],
        &[
            ([340.0, 720.0], [355.0, 720.0]),
            ([355.0, 720.0], [355.0, 750.0]),
            ([355.0, 750.0], [340.0, 750.0]),
            ([340.0, 750.0], [340.0, 720.0]),
        ],
        &[
            ([365.0, 750.0], [365.0, 720.0]),
            ([365.0, 720.0], [379.0, 720.0]),
            ([379.0, 720.0], [379.0, 735.0]),
            ([379.0, 735.0], [365.0, 735.0]),
            ([371.0, 735.0], [380.0, 750.0]),
        ],
        &[
            ([386.0, 720.0], [404.0, 720.0]),
            ([395.0, 720.0], [395.0, 750.0]),
        ],
        &[
            ([426.0, 720.0], [412.0, 720.0]),
            ([412.0, 720.0], [412.0, 735.0]),
            ([412.0, 735.0], [426.0, 735.0]),
            ([426.0, 735.0], [426.0, 750.0]),
            ([426.0, 750.0], [412.0, 750.0]),
        ],
    ];
    for letter in letters {
        for &(a, b) in *letter {
            draw_stroke_seg(a, b, 3.6);
        }
    }
}

fn chamfer_points(r: Rect, c: f32) -> Vec<Pos2> {
    vec![
        Pos2::new(r.left() + c, r.top()),
        Pos2::new(r.right(), r.top()),
        Pos2::new(r.right(), r.bottom() - c),
        Pos2::new(r.right() - c, r.bottom()),
        Pos2::new(r.left(), r.bottom()),
        Pos2::new(r.left(), r.top() + c),
    ]
}

fn hexagon_points(c: Pos2, radius: f32) -> Vec<Pos2> {
    (0..6)
        .map(|i| {
            let rad = (60.0 * i as f32 + 30.0).to_radians();
            Pos2::new(c.x + radius * rad.cos(), c.y + radius * rad.sin())
        })
        .collect()
}

fn point_in_poly(p: [f32; 2], poly: &[[f32; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = (poly[i][0], poly[i][1]);
        let (xj, yj) = (poly[j][0], poly[j][1]);
        let intersect = ((yi > p[1]) != (yj > p[1]))
            && (p[0] < (xj - xi) * (p[1] - yi) / (yj - yi + 1e-6) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Ear-clipping polygon triangulation supporting concave mouse silhouettes and LED strips.
fn ear_clip_triangulate(pts: &[[f32; 2]]) -> Vec<u32> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    let area: f32 = (0..n)
        .map(|i| {
            let j = (i + 1) % n;
            pts[i][0] * pts[j][1] - pts[j][0] * pts[i][1]
        })
        .sum();
    let ccw = area > 0.0;
    let mut rem: Vec<usize> = if ccw { (0..n).collect() } else { (0..n).rev().collect() };
    let mut tris = Vec::with_capacity((n - 2) * 3);
    let mut guard = 0usize;

    while rem.len() > 2 && guard < n * n + 16 {
        guard += 1;
        let len = rem.len();
        let mut clipped = false;
        for i in 0..len {
            let prev = rem[(i + len - 1) % len];
            let curr = rem[i];
            let next = rem[(i + 1) % len];
            let a = pts[prev];
            let b = pts[curr];
            let c = pts[next];
            if cross(a, b, c) <= 1e-4 {
                continue;
            }
            let any_inside = rem.iter().any(|&v| {
                v != prev && v != curr && v != next && point_in_tri(pts[v], a, b, c)
            });
            if !any_inside {
                tris.push(prev as u32);
                tris.push(curr as u32);
                tris.push(next as u32);
                rem.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            // Fallback fan for nearly-collinear vertices
            if rem.len() >= 3 {
                tris.push(rem[0] as u32);
                tris.push(rem[1] as u32);
                tris.push(rem[2] as u32);
                rem.remove(1);
            } else {
                break;
            }
        }
    }
    tris
}

#[inline]
fn cross(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

#[inline]
fn point_in_tri(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> bool {
    let c1 = cross(a, b, p);
    let c2 = cross(b, c, p);
    let c3 = cross(c, a, p);
    c1 >= -1e-4 && c2 >= -1e-4 && c3 >= -1e-4
}
