//! Broom's look: the colours, the room, the character, and the piles of junk on the floor.
use eframe::egui::{self, Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, Vec2, epaint::Vertex, pos2, vec2};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const WALL: Color32 = rgb(11, 98, 72);
pub const WALL_DEEP: Color32 = rgb(7, 72, 54);
pub const WALL_LIT: Color32 = rgb(22, 116, 88);
pub const GLOVE: Color32 = rgb(255, 199, 54);
pub const INK: Color32 = rgb(16, 41, 31);
pub const DELETE: Color32 = rgb(196, 50, 32);

/// One colour per group: the bottles and cloths in a cleaning cupboard.
pub const PILES: [Color32; 5] = [rgb(92, 140, 255), rgb(245, 150, 184), rgb(255, 199, 54), rgb(245, 134, 64), rgb(190, 200, 190)];
pub const PILE_NAMES: [&str; 5] = ["System", "Apps", "Dev caches", "Projects", "To check"];

#[derive(Clone, Copy, PartialEq)]
pub enum Mood {
    Resting,
    Looking,
    Sweeping,
    Pleased,
}

pub struct Character {
    pub tex: TextureHandle,
    pub still: bool,
}

/// Width over height of the drawing.
const SHAPE: f32 = 1378.0 / 868.0;

impl Character {
    /// Draws the character standing on `feet`, and asks for another frame only when it needs one.
    pub fn draw(&self, p: &Painter, mut feet: Pos2, h: f32, mood: Mood, wall: Color32) {
        let ctx = p.ctx();
        let t = ctx.input(|i| i.time) as f32;
        let w = h * SHAPE;
        let (mut top, mut hem) = (0.0, 0.0);
        match mood {
            Mood::Sweeping if self.still => top = w * 0.06,
            Mood::Sweeping => {
                let s = (t * 5.0).sin();
                (top, hem) = (s * w * 0.05, -s * w * 0.13);
            }
            Mood::Pleased if !self.still => feet.y -= (t * 7.0).sin().abs() * h * 0.12,
            _ => {}
        }
        // Three rows of points, so the bristles can swing while the head leans.
        let lean = |v: f32| if v < 0.53 { top * (1.0 - v / 0.53) } else { hem * (v - 0.53) / 0.47 };
        let at = |u: f32, v: f32| pos2(feet.x + (u - 0.5) * w + lean(v), feet.y - (1.0 - v) * h);
        let mut m = Mesh::with_texture(self.tex.id());
        for v in [0.0, 0.53, 1.0] {
            for u in [0.0, 1.0] {
                m.vertices.push(Vertex { pos: at(u, v), uv: pos2(u, v), color: Color32::WHITE });
            }
        }
        for r in [0, 2] {
            m.add_triangle(r, r + 1, r + 2);
            m.add_triangle(r + 1, r + 3, r + 2);
        }
        p.add(Shape::mesh(m));

        let look = match mood {
            Mood::Looking if !self.still => vec2((t * 2.2).sin() * 0.045, 0.0),
            Mood::Sweeping => vec2(0.0, 0.05),
            _ => ctx.pointer_latest_pos().map_or(Vec2::ZERO, |c| {
                let d = c - at(0.5, 0.25);
                d / d.length().max(1.0) * (d.length() / 300.0).min(1.0) * vec2(0.035, 0.05)
            }),
        };
        let blink = mood == Mood::Resting && !self.still && t % 4.6 < 0.13;
        for x in [0.394, 0.604] {
            let (a, b) = (at(x + 0.006 + look.x, 0.196 + look.y), at(x - 0.006 + look.x, 0.305 + look.y));
            let mid = a.lerp(b, 0.5);
            if mood == Mood::Pleased {
                let arc = [mid + vec2(-0.05 * w, 0.05 * h), mid + vec2(0.0, -0.05 * h), mid + vec2(0.05 * w, 0.05 * h)];
                p.add(Shape::line(arc.to_vec(), Stroke::new(w * 0.035, wall)));
            } else if blink {
                p.line_segment([mid - vec2(0.05 * w, 0.0), mid + vec2(0.05 * w, 0.0)], Stroke::new(w * 0.025, wall));
            } else {
                p.line_segment([a, b], Stroke::new(w * 0.107, wall));
                p.circle_filled(a, w * 0.0535, wall);
                p.circle_filled(b, w * 0.0535, wall);
            }
        }
        if self.still {
            return;
        }
        let next = match mood {
            Mood::Resting if blink => 0.13,
            Mood::Resting => 4.6 - t % 4.6,
            _ => 0.016,
        };
        ctx.request_repaint_after(std::time::Duration::from_secs_f32(next.max(0.016)));
    }
}

/// A heap standing on `base`. Its area, not its height, follows the size, so heaps compare fairly.
pub fn pile(p: &Painter, base: Pos2, width: f32, color: Color32, seed: usize, lit: bool) {
    if width < 2.0 {
        return;
    }
    let height = width * 0.74;
    let bump = |x: f32| ((x * 9.0 + seed as f32 * 2.1).sin() * 0.055 + (x * 21.0 + seed as f32).sin() * 0.03) * (1.0 - x * x);
    let edge: Vec<Pos2> = (0..=40)
        .map(|i| {
            let x = i as f32 / 20.0 - 1.0;
            pos2(base.x + x * width / 2.0, base.y - ((1.0 - x * x).powf(0.85) + bump(x)).max(0.0) * height)
        })
        .collect();
    let mut m = Mesh::default();
    for e in &edge {
        m.colored_vertex(*e, color);
        m.colored_vertex(pos2(e.x, base.y), color);
    }
    for i in 0..40 {
        m.add_triangle(i * 2, i * 2 + 1, i * 2 + 2);
        m.add_triangle(i * 2 + 1, i * 2 + 3, i * 2 + 2);
    }
    p.add(Shape::mesh(m));
    // Smooths the edge, and outlines the heap under the pointer.
    p.add(Shape::line(edge, if lit { Stroke::new(3.0, Color32::WHITE) } else { Stroke::new(1.5, color) }));
    let speck = color.lerp_to_gamma(INK, 0.28);
    for k in 0..(width / 11.0) as usize {
        let (a, b) = ((k as f32 * 0.618 + seed as f32 * 0.37).fract() * 1.5 - 0.75, (k as f32 * 0.414 + 0.2).fract());
        let c = pos2(base.x + a * width / 2.0, base.y - (1.0 - a * a) * height * (0.12 + 0.68 * b));
        let r = 1.6 + (k % 3) as f32 * 0.8;
        if seed % 2 == 0 { p.circle_filled(c, r, speck) } else { p.rect_filled(Rect::from_center_size(c, Vec2::splat(r * 2.0)), 0.5, speck) };
    }
    for (dx, r) in [(-0.6, 2.6), (0.58, 3.4), (0.68, 1.8)] {
        p.circle_filled(pos2(base.x + dx * width, base.y - r), r, color);
    }
}

/// Everything in one bar, so the biggest group is obvious.
pub fn stacked_bar(ui: &mut egui::Ui, sizes: &[u64]) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), egui::Sense::hover());
    let shown = sizes.iter().filter(|s| **s > 0).count();
    let total: u64 = sizes.iter().sum();
    if total == 0 {
        return;
    }
    let room = r.width() - 3.0 * (shown.saturating_sub(1)) as f32 - 6.0 * shown as f32;
    let mut x = r.left();
    for (i, s) in sizes.iter().enumerate().filter(|s| *s.1 > 0) {
        let w = 6.0 + room * (*s as f32 / total as f32);
        ui.painter().rect_filled(Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height())), 5.0, PILES[i % PILES.len()]);
        x += w + 3.0;
    }
}

pub fn setup(ctx: &egui::Context, still: bool) {
    use egui::{FontData, FontDefinitions, FontFamily, FontId, TextStyle::*};
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("text".into(), FontData::from_static(include_bytes!("../assets/fonts/Figtree-Text.ttf")).into());
    fonts.font_data.insert("display".into(), FontData::from_static(include_bytes!("../assets/fonts/Gabarito-Bold.ttf")).into());
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    // File and folder names can be in any script, so borrow the system's own fonts as well.
    let mut rest = vec![];
    if let Some(win) = std::env::var_os("SystemRoot").map(std::path::PathBuf::from) {
        if let Ok(b) = std::fs::read(win.join("Fonts/segoeui.ttf")) {
            fonts.font_data.insert("system".into(), FontData::from_owned(b).into());
            rest.push("system".to_string());
        }
    }
    rest.extend(fallback);
    let with = |first: &str| std::iter::once(first.to_string()).chain(rest.iter().cloned()).collect::<Vec<_>>();
    fonts.families.insert(FontFamily::Proportional, with("text"));
    fonts.families.insert(display(), with("display"));
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|s| {
        for (style, size) in [(Body, 15.5), (Button, 15.5), (Small, 13.0)] {
            s.text_styles.insert(style, FontId::proportional(size));
        }
        s.text_styles.insert(Heading, FontId::new(20.0, display()));
        s.spacing.button_padding = vec2(14.0, 7.0);
        s.spacing.item_spacing = vec2(8.0, 7.0);
        s.spacing.icon_width = 18.0;
        s.spacing.icon_width_inner = 11.0;
        s.animation_time = if still { 0.0 } else { 0.16 };
        let v = &mut s.visuals;
        let dark = v.dark_mode;
        let pick = |light: Color32, d: Color32| if dark { d } else { light };
        let (floor, text) = (pick(rgb(236, 243, 232), rgb(20, 36, 29)), pick(INK, rgb(230, 240, 232)));
        let (raised, line) = (pick(rgb(250, 253, 248), rgb(34, 56, 46)), pick(rgb(126, 150, 137), rgb(92, 122, 107)));
        v.panel_fill = floor;
        v.window_fill = pick(rgb(250, 253, 248), rgb(28, 48, 39));
        v.window_stroke = Stroke::NONE;
        v.window_corner_radius = 18.into();
        v.extreme_bg_color = pick(Color32::WHITE, rgb(12, 24, 19));
        v.weak_text_color = Some(pick(rgb(70, 95, 82), rgb(163, 187, 174)));
        v.selection.bg_fill = pick(rgb(255, 226, 150), rgb(110, 86, 20));
        v.selection.stroke.color = text;
        v.widgets.noninteractive.fg_stroke.color = text;
        v.widgets.noninteractive.bg_stroke.color = pick(rgb(203, 217, 204), rgb(48, 73, 61));
        for (w, fill, edge) in [
            (&mut v.widgets.inactive, raised, line),
            (&mut v.widgets.hovered, pick(rgb(255, 240, 197), rgb(48, 77, 63)), text),
            (&mut v.widgets.active, GLOVE, text),
            (&mut v.widgets.open, raised, line),
        ] {
            (w.bg_fill, w.weak_bg_fill, w.bg_stroke) = (fill, fill, Stroke::new(1.2, edge));
            w.fg_stroke = Stroke::new(1.8, if fill == GLOVE { INK } else { text });
            w.corner_radius = 9.into();
            w.expansion = 0.0;
        }
    });
}

pub fn display() -> egui::FontFamily {
    egui::FontFamily::Name("display".into())
}
