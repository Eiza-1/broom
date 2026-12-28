//! Broom's look: the colours, the room, the character, and the piles of junk on the floor.
use crate::dirt;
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

/// One kind of dirt per group: slate, clay, sand, red earth and dust.
pub const PILES: [Color32; 5] = [rgb(124, 142, 172), rgb(204, 124, 124), rgb(226, 172, 78), rgb(200, 104, 56), rgb(202, 192, 164)];
pub const PILE_NAMES: [&str; 5] = ["System", "Apps", "Dev caches", "Projects", "To check"];

#[derive(Clone, Copy, PartialEq)]
pub enum Mood {
    Resting,
    Looking,
    /// Which way it's sweeping: 1 for right, -1 for left.
    Sweeping(f32),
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
    pub fn draw(&self, p: &Painter, feet: Pos2, mut h: f32, mood: Mood, wall: Color32) {
        let ctx = p.ctx();
        let t = ctx.input(|i| i.time) as f32;
        let mut w = h * SHAPE;
        let ground = feet;
        let (mut top, mut hem) = (0.0, 0.0);
        match mood {
            Mood::Sweeping(way) if self.still => top = way * w * 0.06,
            Mood::Sweeping(way) => {
                // Winds up, swings through, and wobbles as it settles.
                let s = dirt::swing(dirt::beat(dirt::on_twos(t)).1);
                (top, hem) = (-way * s * w * 0.09, way * s * w * 0.24);
                let low = (-s).max(0.0);
                (w, h) = (w * (1.0 + low * 0.10), h * (1.0 - low * 0.12 + (s - 0.9).max(0.0) * 0.2));
                if s > 0.9 {
                    // Speed lines behind the bristles.
                    for k in 0..3 {
                        let (y, far) = (feet.y - h * (0.06 + 0.11 * k as f32), 0.95 - 0.16 * k as f32);
                        let line = |x: f32, dy: f32| pos2(feet.x - way * w * x, y + dy * h);
                        p.add(Shape::line(vec![line(far, 0.05), line(far * 0.75, 0.01), line(0.45, 0.0)], Stroke::new(3.0, Color32::from_white_alpha(190))));
                    }
                }
            }
            _ => {}
        }
        // The shadow stays on the floor and shrinks as the character leaves it.
        let lift = ((ground.y - feet.y) / h * 3.0).min(0.6);
        p.add(egui::epaint::EllipseShape::filled(ground, vec2(w * 0.36 * (1.0 - lift), h * 0.05 * (1.0 - lift)), Color32::from_black_alpha(46)));
        // Three rows of points, so the bristles can swing while the head leans.
        let lean = |v: f32| if v < 0.53 { top * (1.0 - v / 0.53) } else { hem * (v - 0.53) / 0.47 };
        let at = |u: f32, v: f32| pos2(feet.x + (u - 0.5) * w + lean(v), feet.y - (1.0 - v) * h);
        // The same drawing in ink, nudged each way, makes the outline.
        let ink = if h > 70.0 { 3.4 } else { 0.0 };
        let around = (0..12).filter(|_| ink > 0.0).map(|k| (Vec2::angled(k as f32 / 12.0 * std::f32::consts::TAU) * ink, dirt::LINE));
        let mut m = Mesh::with_texture(self.tex.id());
        for (off, color) in around.chain([(Vec2::ZERO, Color32::WHITE)]) {
            let s = m.vertices.len() as u32;
            for v in [0.0, 0.53, 1.0] {
                for u in [0.0, 1.0] {
                    m.vertices.push(Vertex { pos: at(u, v) + off, uv: pos2(u, v), color });
                }
            }
            for r in [s, s + 2] {
                m.add_triangle(r, r + 1, r + 2);
                m.add_triangle(r + 1, r + 3, r + 2);
            }
        }
        p.add(Shape::mesh(m));

        let look = match mood {
            Mood::Looking if !self.still => vec2((t * 2.2).sin() * 0.045, 0.0),
            Mood::Sweeping(way) => vec2(way * 0.03, 0.05),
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
                if let (Mood::Sweeping(_), true) = (mood, ink > 0.0) {
                    // Brows drawn down in the middle: it means business.
                    let inward = if x < 0.5 { 1.0 } else { -1.0 };
                    p.line_segment([a + vec2(-inward * w * 0.075, -w * 0.075), a + vec2(inward * w * 0.06, -w * 0.02)], Stroke::new(w * 0.04, dirt::LINE));
                }
            }
        }
        if self.still {
            return;
        }
        let next = match mood {
            Mood::Resting if blink => 0.13,
            Mood::Resting => 4.6 - t % 4.6,
            // Only the eyes move, and a scan can take minutes, so this one is kept light.
            Mood::Looking => 0.05,
            // egui takes a 60th of a second off this, which makes it about 40 frames a second. Anything shorter never rests.
            _ => 0.041,
        };
        ctx.request_repaint_after(std::time::Duration::from_secs_f32(next.max(0.016)));
    }
}

/// A repeatable number from 0 to 1, so every speck keeps its own path without being stored anywhere.
pub fn rand(n: usize, salt: f32) -> f32 {
    ((n as f32 * 12.9898 + salt * 78.233).sin() * 43758.547).fract().abs()
}

/// Dust behind the small character at the top of the other pages.
pub fn sweep(p: &Painter, feet: Pos2, h: f32, heading: f32, t: f32) {
    let t = dirt::on_twos(t);
    for n in 0..3 {
        let life = (t * 1.2 + n as f32 / 3.0).fract();
        dirt::puff(p, feet + vec2(heading * h * (0.75 + life * 0.7), -h * (0.12 + life * 0.15)), h * 0.24, life.max(0.05), n);
    }
}

/// The first part of a line, for drawing it as if by hand. Rounded at both ends.
fn traced(p: &Painter, pts: &[Pos2], part: f32, width: f32, color: Color32) {
    if part <= 0.0 {
        return;
    }
    let mut left = pts.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>() * part.min(1.0);
    let mut line = vec![pts[0]];
    for w in pts.windows(2) {
        let d = w[0].distance(w[1]);
        line.push(w[0].lerp(w[1], (left / d.max(0.001)).min(1.0)));
        left -= d;
        if left <= 0.0 {
            break;
        }
    }
    let ends = [line[0], line[line.len() - 1]];
    p.add(Shape::line(line, Stroke::new(width, color)));
    if color.a() == 255 {
        for e in ends {
            p.circle_filled(e, width / 2.0, color);
        }
    }
}

/// How long `finish` moves for. After this it's a still picture.
pub const FINISH: f32 = 1.7;

/// The end of a job: a ring is drawn round, fills in, and a tick is drawn on it. The amount freed counts up underneath.
pub fn finish(p: &Painter, c: Pos2, r: f32, age: f32, freed: u64, wall: Color32, fade: f32) {
    // Quick to start and slow to settle, with nothing bouncing.
    let ease = |from: f32, long: f32| 1.0 - (1.0 - ((age - from) / long).clamp(0.0, 1.0)).powi(4);
    let white = Color32::WHITE.gamma_multiply(fade);
    let ripple = ease(0.55, 1.1);
    if ripple > 0.0 && ripple < 1.0 {
        p.circle_stroke(c, r * (1.0 + 0.7 * ripple), Stroke::new(3.0 * (1.0 - ripple), white.gamma_multiply(0.6 * (1.0 - ripple))));
    }
    let ring: Vec<Pos2> = (0..=64).map(|k| c + Vec2::angled((k as f32 / 64.0 - 0.25) * std::f32::consts::TAU) * (r - 2.0)).collect();
    traced(p, &ring, ease(0.0, 0.75), 4.0, white);
    p.circle_filled(c, r * ease(0.35, 0.5), white);
    let tick = [vec2(-0.40, 0.03), vec2(-0.11, 0.31), vec2(0.42, -0.27)].map(|v| c + v * r);
    traced(p, &tick, ease(0.6, 0.55), r * 0.15, wall.gamma_multiply(fade));
    let shown = ease(0.45, 0.5);
    if shown > 0.0 {
        let text = if freed >= 1 << 20 { format!("{} freed", crate::app::size((freed as f64 * ease(0.45, 1.2) as f64) as u64)) } else { "All done".into() };
        p.text(c + vec2(0.0, r + 18.0 + 10.0 * (1.0 - shown)), egui::Align2::CENTER_TOP, text, egui::FontId::new(34.0, display()), white.gamma_multiply(shown));
    }
}

/// A deep wall colour taken from an app's icon, dark enough for white text. None for grey icons.
pub fn wall_from(px: &[u8]) -> Option<Color32> {
    let (mut sum, mut weight) = ([0.0f32; 3], 0.0);
    for p in px.as_chunks::<4>().0.iter().filter(|p| p[3] > 128) {
        let (hi, lo) = (*p[..3].iter().max()? as f32, *p[..3].iter().min()? as f32);
        let w = (hi - lo) * hi; // strong colours count, greys and black don't
        (0..3).for_each(|c| sum[c] += p[c] as f32 * w);
        weight += w;
    }
    if weight <= px.len() as f32 / 4.0 * 1200.0 {
        return None;
    }
    let mut c = sum.map(|s| s / weight / 255.0);
    // Averages come out muddy, so push the colour back up, then darken to a set brightness.
    let mean = c.iter().sum::<f32>() / 3.0;
    c = c.map(|v| (mean + (v - mean) * 1.35).clamp(0.02, 1.0));
    let light = |c: &[f32; 3]| 0.2126 * c[0].powf(2.2) + 0.7152 * c[1].powf(2.2) + 0.0722 * c[2].powf(2.2);
    let k = (0.085 / light(&c)).powf(1.0 / 2.2).min(1.6);
    let c = c.map(|v| ((v * k).min(0.72) * 255.0) as u8);
    Some(rgb(c[0], c[1], c[2]))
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

/// The Windows font that can draw a character Broom's own fonts can't.
fn font_for(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{0900}'..='\u{0DFF}' => "Nirmala.ttc",
        '\u{0E00}'..='\u{0E7F}' => "LeelawUI.ttf",
        '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{AC00}'..='\u{D7AF}' => "malgun.ttf",
        '\u{3040}'..='\u{30FF}' => "YuGothM.ttc",
        '\u{2E80}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}' => "msyh.ttc",
        _ => return None,
    })
}

/// Loads the fonts some text needs, the first time it appears. They're large, so most people never load them.
pub fn fonts_for(ctx: &egui::Context, have: &mut std::collections::HashSet<&'static str>, text: &str) {
    let new: Vec<&'static str> = text.chars().filter_map(font_for).filter(|f| !have.contains(f)).collect();
    if cfg!(windows) && !new.is_empty() {
        have.extend(new);
        load_fonts(ctx, have);
    }
}

fn load_fonts(ctx: &egui::Context, extra: &std::collections::HashSet<&'static str>) {
    use egui::{FontData, FontDefinitions, FontFamily};
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("text".into(), FontData::from_static(include_bytes!("../assets/fonts/Figtree-Text.ttf")).into());
    fonts.font_data.insert("display".into(), FontData::from_static(include_bytes!("../assets/fonts/Gabarito-Bold.ttf")).into());
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    // File and folder names can be in any script, so borrow the system's own fonts as well.
    let mut rest = vec![];
    if let Some(win) = std::env::var_os("SystemRoot").map(std::path::PathBuf::from) {
        for name in std::iter::once(&"segoeui.ttf").chain(extra) {
            // Older versions of Windows have some of these as .ttf files.
            let file = win.join("Fonts").join(name);
            if let Ok(b) = std::fs::read(&file).or_else(|_| std::fs::read(file.with_extension("ttf"))) {
                fonts.font_data.insert(name.to_string(), FontData::from_owned(b).into());
                rest.push(name.to_string());
            }
        }
    }
    rest.extend(fallback);
    let with = |first: &str| std::iter::once(first.to_string()).chain(rest.iter().cloned()).collect::<Vec<_>>();
    fonts.families.insert(FontFamily::Proportional, with("text"));
    fonts.families.insert(display(), with("display"));
    ctx.set_fonts(fonts);
}

pub fn setup(ctx: &egui::Context, still: bool) {
    use egui::{FontId, TextStyle::*};
    load_fonts(ctx, &Default::default());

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


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walls_made_from_icons_keep_white_text_readable() {
        let lum = |c: Color32| {
            let f = |v: u8| { let v = v as f32 / 255.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
            0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
        };
        for c in [[255u8, 255, 0], [0, 200, 80], [255, 40, 40], [30, 90, 255], [255, 140, 0], [240, 200, 210], [90, 0, 120]] {
            let px: Vec<u8> = (0..400).flat_map(|_| [c[0], c[1], c[2], 255]).collect();
            if let Some(w) = wall_from(&px) {
                assert!(1.05 / (lum(w) + 0.05) >= 4.5, "{c:?} gave {w:?}");
            }
        }
        assert!(wall_from(&[128, 128, 128, 255].repeat(400)).is_none());
        assert!(wall_from(&[]).is_none());
    }
}
