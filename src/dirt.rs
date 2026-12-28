//! Cartoon dirt. A heap is a row of columns, so the broom really digs into it: each stroke takes a bite, pushes some ahead, and the sides slide down.
//! Drawn like an old cartoon: thick ink lines, flat colour with one light and one shadow, and drawings that change 12 times a second.
use crate::scene::{INK, rand};
use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, Vec2, pos2, vec2};
use std::f32::consts::{PI, TAU};

/// Line colour for everything in the cartoon. Browner than the text ink, so dirt looks warm.
pub const LINE: Color32 = Color32::from_rgb(34, 22, 18);
const CREAM: Color32 = Color32::from_rgb(255, 244, 214);

const N: usize = 72;
/// How far the ground reaches each way, where 1 is half of a fresh heap's width.
const REACH: f32 = 1.22;
/// The steepest a side can be before it slides.
const STEEPEST: f32 = 2.7;
/// Seconds from one stroke of the broom to the next.
const BEAT: f32 = 0.6;

/// Which stroke this is, and how far through it.
pub fn beat(t: f32) -> (i64, f32) {
    let b = t / BEAT;
    (b.floor() as i64, b.fract())
}

/// The lean of a stroke, from -1 wound up to 1 swung through. A slow wind-up, a very fast swing, then a wobble as it settles.
pub fn swing(phase: f32) -> f32 {
    let ease = |x: f32| x * x * (3.0 - 2.0 * x);
    match phase {
        p if p < 0.42 => -ease(p / 0.42),
        p if p < 0.54 => -1.0 + 2.3 * ((p - 0.42) / 0.12),
        p if p < 0.74 => 1.3 - 0.45 * ease((p - 0.54) / 0.2),
        p => 0.85 * (1.0 - ease((p - 0.74) / 0.26)),
    }
}

/// Holds each drawing for two frames of film, which is what gives cartoons their snap.
pub fn on_twos(t: f32) -> f32 {
    (t * 12.0).floor() / 12.0
}

#[derive(Clone)]
pub struct Heap {
    h: [f32; N],
    full: f32,
    seed: usize,
}

fn x_of(i: usize) -> f32 {
    (i as f32 / (N - 1) as f32 * 2.0 - 1.0) * REACH
}

impl Heap {
    pub fn new(seed: usize) -> Heap {
        let s = seed as f32;
        let mut h = [0.0; N];
        for (i, h) in h.iter_mut().enumerate() {
            let x = x_of(i);
            if x.abs() < 1.0 {
                // Three round mounds run together: a big one, a shoulder, and a small one at the foot.
                let way = if seed % 2 == 0 { 1.0 } else { -1.0 };
                let mound = |at: f32, wide: f32, high: f32| high * (1.0 - ((x * way - at) / wide).powi(2)).max(0.0).sqrt();
                *h = mound(-0.12, 0.6, 1.02 + 0.05 * (s * 1.7).sin()).max(mound(0.46, 0.44, 0.62)).max(mound(-0.68, 0.32, 0.4 + 0.05 * (s * 2.3).cos()));
            }
        }
        let mut heap = Heap { h, full: 0.0, seed };
        (0..200).for_each(|_| heap.slide());
        heap.full = heap.volume();
        heap
    }

    fn volume(&self) -> f32 {
        self.h.iter().sum()
    }

    /// How much is left, from 0 to 1.
    pub fn left(&self) -> f32 {
        self.volume() / self.full
    }

    /// Lets dirt run down wherever a side is too steep. Nothing is lost.
    fn slide(&mut self) {
        let step = 2.0 * REACH / (N - 1) as f32 * STEEPEST;
        let mut flow = [0.0; N];
        for i in 0..N - 1 {
            let d = self.h[i] - self.h[i + 1];
            let over = (d.abs() - step).max(0.0) * 0.25 * d.signum();
            flow[i] -= over;
            flow[i + 1] += over;
        }
        self.h.iter_mut().zip(flow).for_each(|(h, f)| *h = (*h + f).max(0.0));
        // The outer ends slope down to the floor too, so nothing stands up like a wall. What doesn't fit moves inwards.
        for i in 0..N / 2 {
            for (at, inner) in [(i, i + 1), (N - 1 - i, N - 2 - i)] {
                let extra = (self.h[at] - i as f32 * step).max(0.0);
                self.h[at] -= extra;
                self.h[inner] += extra;
            }
        }
    }

    /// One stroke at `x`. Takes a bite and pushes it ahead, and throws away as much of it as `goal` allows. Returns whether it hit anything.
    pub fn strike(&mut self, x: f32, heading: f32, goal: f32) -> bool {
        const WIDE: f32 = 0.42;
        let mut dug = 0.0;
        for i in 0..N {
            let near = 1.0 - ((x_of(i) - x) / WIDE).powi(2);
            if near > 0.0 {
                // Thin dirt goes completely, so the floor comes out clean.
                let bite = if self.h[i] < 0.09 { self.h[i] } else { self.h[i] * 0.42 * near.sqrt() };
                self.h[i] -= bite;
                dug += bite;
            }
        }
        let thrown = ((self.volume() + dug) - goal * self.full).clamp(0.0, dug * if self.left() < 0.3 { 1.0 } else { 0.8 });
        let ahead: Vec<usize> = (0..N).filter(|i| (0.15..0.6).contains(&((x_of(*i) - x) * heading))).collect();
        let ahead = if ahead.is_empty() { (0..N).filter(|i| (x_of(*i) - x).abs() < WIDE).collect() } else { ahead };
        ahead.iter().for_each(|i| self.h[*i] += (dug - thrown) / ahead.len().max(1) as f32);
        dug > 0.01 * self.full
    }

    /// Moves everything on by a frame.
    fn settle(&mut self) {
        (0..6).for_each(|_| self.slide());
    }

    /// Shrinks what's left, for when the real work ends before the broom does.
    fn vanish(&mut self, dt: f32) {
        self.h.iter_mut().for_each(|h| *h = (*h - dt * (1.2 + *h * 5.0)).max(0.0));
    }

    fn at(&self, x: f32) -> f32 {
        let f = ((x / REACH + 1.0) / 2.0 * (N - 1) as f32).clamp(0.0, (N - 1) as f32);
        let i = (f as usize).min(N - 2);
        self.h[i] + (self.h[i + 1] - self.h[i]) * (f - i as f32)
    }

    /// Where the surface is at a spot on the screen.
    fn top(&self, base: Pos2, half: f32, x: f32) -> f32 {
        base.y - self.at((x - base.x) / half) * half
    }

    /// Draws the heap standing on `base`. `half` is half the width of a fresh one.
    pub fn draw(&self, p: &Painter, base: Pos2, half: f32, color: Color32, lit: bool, top: &Top) {
        if half < 2.0 || self.left() < 0.004 {
            return;
        }
        let small = (half / 60.0).clamp(0.35, 1.0);
        // Things stuck in the dirt go behind it, so they look half buried and sink as it's dug away.
        let peak = (0..N).max_by(|a, b| self.h[*a].total_cmp(&self.h[*b])).map_or(0.0, x_of);
        match top {
            Top::Junk if half > 34.0 => {
                let x = if self.seed % 2 == 0 { -0.3 } else { 0.32 };
                let h = self.at(x) * half;
                let r = (half * 0.2).min(24.0);
                // Swept away with the last of the dirt, before it would poke through the floor.
                if h > r * 0.8 {
                    junk(p, self.seed, pos2(base.x + x * half, base.y - h - r * 0.45), r, if x < 0.0 { -0.45 } else { 0.4 });
                }
            }
            Top::Icon(tex, letter) => {
                let r = (half * 0.3).clamp(17.0, 34.0);
                let c = pos2(base.x + peak * half, base.y - self.at(peak) * half - r * 0.62);
                card(p, tex.as_ref(), letter, c, r, -0.12);
            }
            _ => {}
        }
        let lump = |i: usize| {
            let x = x_of(i);
            // Little clods along the edge.
            self.h[i] + 0.07 * (x * 9.0 + self.seed as f32).sin().abs() * (self.h[i] * 3.0).min(1.0)
        };
        let (light, dark) = (color.lerp_to_gamma(CREAM, 0.34), color.lerp_to_gamma(LINE, 0.26));
        let mut i = 0;
        while i < N {
            if self.h[i] <= 0.012 {
                i += 1;
                continue;
            }
            let from = i;
            while i < N && self.h[i] > 0.012 {
                i += 1;
            }
            if i - from < 2 {
                continue;
            }
            let edge: Vec<Pos2> = (from..i).map(|k| pos2(base.x + x_of(k) * half, base.y - lump(k) * half)).collect();
            let mut m = Mesh::default();
            let strip = |m: &mut Mesh, up: &dyn Fn(usize) -> f32, low: &dyn Fn(usize) -> f32, c: Color32| {
                let s = m.vertices.len() as u32;
                for (k, e) in edge.iter().enumerate() {
                    m.colored_vertex(pos2(e.x, up(k)), c);
                    m.colored_vertex(pos2(e.x, low(k)), c);
                }
                for k in 0..edge.len() as u32 - 1 {
                    let j = s + k * 2;
                    m.add_triangle(j, j + 1, j + 2);
                    m.add_triangle(j + 1, j + 3, j + 2);
                }
            };
            strip(&mut m, &|k| edge[k].y, &|_| base.y, color);
            // The light comes from the upper left. `face` is how much each part of the side turns towards it.
            let face = |k: usize| {
                let (a, b) = (edge[k.saturating_sub(5)], edge[(k + 5).min(edge.len() - 1)]);
                ((a.y - b.y) / (b.x - a.x).max(1.0)).clamp(-1.5, 1.5) / 1.5
            };
            let deep = |k: usize| base.y - edge[k].y;
            strip(&mut m, &|k| edge[k].y, &|k| edge[k].y + deep(k) * (0.10 + 0.24 * face(k)).max(0.0), light);
            strip(&mut m, &|k| base.y - deep(k) * (0.12 - 0.62 * face(k)).clamp(0.0, 0.8), &|_| base.y, dark);
            p.add(Shape::mesh(m));
            let mut line = vec![pos2(edge[0].x, base.y)];
            line.extend(&edge);
            line.push(pos2(edge[edge.len() - 1].x, base.y));
            if lit {
                p.add(Shape::closed_line(line.clone(), Stroke::new(9.0 * small, Color32::WHITE)));
            }
            p.add(Shape::closed_line(line, Stroke::new(4.2 * small, LINE)));
        }
        // Stones and short ink marks that follow the slope.
        let ink = Stroke::new(2.4 * small, LINE);
        for k in 0..((half / 9.0) as usize).min(16) {
            let x = rand(k, self.seed as f32 + 1.0) * 1.7 - 0.85;
            let h = self.at(x) * half;
            if h < 20.0 * small {
                continue;
            }
            let y = base.y - h * (0.16 + 0.62 * rand(k, self.seed as f32 + 2.0));
            let c = pos2(base.x + x * half, y);
            if k % 3 == 0 {
                let r = vec2(6.0 + 3.0 * rand(k, 3.0), 4.5) * small;
                p.add(egui_ellipse(c, r + Vec2::splat(2.4 * small), LINE));
                p.add(egui_ellipse(c, r, light));
                p.add(egui_ellipse(c + vec2(r.x * 0.25, r.y * 0.3), r * 0.62, color));
            } else {
                let lean = (self.at(x + 0.08) - self.at(x - 0.08)) / 0.16;
                let d = vec2(1.0, -lean * 0.8).normalized() * (6.0 + 5.0 * rand(k, 4.0)) * small;
                p.add(Shape::line(vec![c - d, c + d.rot90() * -0.22, c + d], ink));
            }
        }
    }
}

/// What sticks out of a heap.
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Top {
    Nothing,
    Junk,
    Icon(Option<TextureHandle>, String),
}

fn egui_ellipse(c: Pos2, r: Vec2, fill: Color32) -> Shape {
    eframe::egui::epaint::EllipseShape::filled(c, r, fill).into()
}

/// Draws several shapes as one outlined object: all the ink first, then all the colour.
fn outlined(p: &Painter, parts: &[(Vec<Pos2>, Color32)], ink: f32) {
    for (pts, _) in parts {
        p.add(Shape::convex_polygon(pts.clone(), LINE, Stroke::new(ink * 2.0, LINE)));
    }
    for (pts, c) in parts {
        p.add(Shape::convex_polygon(pts.clone(), *c, Stroke::NONE));
    }
}

/// Classic cartoon rubbish: a tin can, a fish skeleton, an old boot, an apple core and a bone.
fn junk(p: &Painter, kind: usize, c: Pos2, r: f32, tilt: f32) {
    let (s, co) = tilt.sin_cos();
    let at = |x: f32, y: f32| c + vec2(x * co - y * s, x * s + y * co) * r;
    let round = |x: f32, y: f32, rx: f32, ry: f32| (0..16).map(|k| k as f32 / 16.0 * TAU).map(|a| at(x + a.cos() * rx, y + a.sin() * ry)).collect::<Vec<_>>();
    let ink = (r * 0.11).max(1.6);
    // A line with an ink edge on both sides.
    let bar = |pts: &[(f32, f32)], w: f32, col: Color32| {
        let v: Vec<Pos2> = pts.iter().map(|(x, y)| at(*x, *y)).collect();
        [(w * r + ink * 2.0, LINE), (w * r, col)].map(|(w, c)| Shape::line(v.clone(), Stroke::new(w, c)))
    };
    let (tin, lid) = (Color32::from_rgb(190, 202, 208), Color32::from_rgb(226, 234, 236));
    match kind % 5 {
        0 => {
            outlined(p, &[(vec![at(-0.6, -0.8), at(0.6, -0.8), at(0.6, 1.0), at(-0.6, 1.0)], tin), (round(0.55, -1.15, 0.5, 0.42), lid), (round(0.0, -0.8, 0.6, 0.2), Color32::from_rgb(120, 134, 142))], ink);
            p.add(Shape::convex_polygon(vec![at(-0.6, -0.3), at(0.6, -0.3), at(0.6, 0.5), at(-0.6, 0.5)], Color32::from_rgb(214, 66, 48), Stroke::new(ink * 0.7, LINE)));
        }
        1 => {
            let shapes: Vec<[Shape; 2]> = [bar(&[(0.0, -0.7), (0.0, 1.1)], 0.16, CREAM), bar(&[(-0.42, -0.1), (0.42, -0.1)], 0.14, CREAM), bar(&[(-0.36, 0.3), (0.36, 0.3)], 0.14, CREAM), bar(&[(-0.28, 0.68), (0.28, 0.68)], 0.14, CREAM)].into();
            for layer in 0..2 {
                p.extend(shapes.iter().map(|x| x[layer].clone()));
            }
            outlined(p, &[(vec![at(-0.52, -0.55), at(-0.3, -1.05), at(0.0, -1.35), at(0.3, -1.05), at(0.52, -0.55)], CREAM)], ink);
            for (a, b) in [((-0.13, -1.0), (0.13, -0.74)), ((0.13, -1.0), (-0.13, -0.74))] {
                p.line_segment([at(a.0, a.1), at(b.0, b.1)], Stroke::new(ink, LINE));
            }
        }
        2 => {
            let hide = Color32::from_rgb(122, 74, 46);
            outlined(p, &[(vec![at(-0.5, -1.2), at(0.35, -1.2), at(0.4, 0.4), at(-0.5, 0.4)], hide), (vec![at(-0.5, 0.0), at(0.5, 0.0), at(1.05, 0.25), at(1.15, 0.6), at(-0.5, 0.6)], hide), (vec![at(-0.55, 0.6), at(1.2, 0.6), at(1.15, 0.85), at(-0.55, 0.85)], Color32::from_rgb(60, 42, 34))], ink);
            for y in [-0.75, -0.4, -0.05] {
                p.line_segment([at(0.0, y), at(0.38, y - 0.08)], Stroke::new(ink, CREAM));
            }
        }
        3 => {
            let red = Color32::from_rgb(216, 58, 46);
            outlined(p, &[(vec![at(-0.3, -0.6), at(0.3, -0.6), at(0.2, 0.0), at(0.3, 0.6), at(-0.3, 0.6), at(-0.2, 0.0)], CREAM), (round(0.0, -0.75, 0.62, 0.32), red), (round(0.0, 0.75, 0.55, 0.3), red)], ink);
            p.line_segment([at(0.0, -1.0), at(0.18, -1.45)], Stroke::new(ink * 1.5, LINE));
            p.circle_filled(at(0.0, 0.0), ink, LINE);
        }
        _ => outlined(p, &[(vec![at(-0.2, -0.8), at(0.2, -0.8), at(0.2, 0.9), at(-0.2, 0.9)], CREAM), (round(-0.26, -0.95, 0.32, 0.32), CREAM), (round(0.26, -0.95, 0.32, 0.32), CREAM), (round(-0.26, 1.0, 0.3, 0.3), CREAM), (round(0.26, 1.0, 0.3, 0.3), CREAM)], ink),
    }
}

/// An app's icon on a small outlined tile, tilted.
fn card(p: &Painter, tex: Option<&TextureHandle>, letter: &str, c: Pos2, r: f32, tilt: f32) {
    let (s, co) = tilt.sin_cos();
    let at = |x: f32, y: f32| c + vec2(x * co - y * s, x * s + y * co) * r;
    let q = 0.72;
    let corners: Vec<Pos2> = [(q, q, 0.0), (-q, q, 1.0), (-q, -q, 2.0), (q, -q, 3.0)]
        .into_iter()
        .flat_map(|(x, y, turn)| (0..=4).map(move |k| (x, y, (turn + k as f32 / 4.0) * PI / 2.0)))
        .map(|(x, y, a)| at(x + a.cos() * 0.28, y + a.sin() * 0.28))
        .collect();
    outlined(p, &[(corners, Color32::WHITE)], 3.2);
    if let Some(t) = tex {
        let mut m = Mesh::with_texture(t.id());
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            m.vertices.push(eframe::egui::epaint::Vertex { pos: at(x * 1.5 - 0.75, y * 1.5 - 0.75), uv: pos2(x, y), color: Color32::WHITE });
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(1, 3, 2);
        p.add(Shape::mesh(m));
    } else {
        p.text(c, eframe::egui::Align2::CENTER_CENTER, letter, eframe::egui::FontId::new(r * 1.1, crate::scene::display()), INK);
    }
}

/// A round of dust with a scalloped ink edge. `age` runs from 0 to 1: it bursts out, then shrinks away instead of fading.
pub fn puff(p: &Painter, c: Pos2, r: f32, age: f32, seed: usize) {
    let grow = if age < 0.3 { 1.0 - (1.0 - age / 0.3).powi(2) } else { 1.0 - ((age - 0.3) / 0.7).powi(2) };
    let r = r * grow;
    if r < 1.5 {
        return;
    }
    let balls: Vec<(Pos2, f32)> = (0..6)
        .map(|k| {
            let a = k as f32 / 6.0 * TAU + seed as f32;
            (c + vec2(a.cos() * r * 0.72, a.sin() * r * 0.5), r * (0.44 + 0.2 * rand(k + seed, 5.0)))
        })
        .chain([(c, r * 0.62)])
        .collect();
    let ink = (r * 0.12).clamp(1.4, 3.2);
    p.extend(balls.iter().map(|(c, r)| Shape::circle_filled(*c, r + ink, LINE)));
    p.extend(balls.iter().map(|(c, r)| Shape::circle_filled(*c, *r, Color32::from_rgb(226, 208, 176))));
    p.extend(balls.iter().map(|(c, r)| Shape::circle_filled(*c - vec2(r * 0.12, r * 0.2), r * 0.76, CREAM)));
}

struct Clump {
    at: Pos2,
    v: Vec2,
    r: f32,
    color: Color32,
    n: usize,
    /// On its way to the bin, so it passes over everything else.
    aimed: bool,
}

/// Everything in the air: flying clumps and puffs of dust.
#[derive(Default)]
pub struct Air {
    clumps: Vec<Clump>,
    puffs: Vec<(Pos2, f32, f32, usize)>,
    count: usize,
    /// When something last landed in the bin.
    hit: f32,
}

impl Air {
    fn puff(&mut self, at: Pos2, r: f32, t: f32) {
        self.count += 1;
        if self.puffs.len() < 14 {
            self.puffs.push((at, r, t, self.count));
        }
    }

    pub fn quiet(&self) -> bool {
        self.clumps.is_empty() && self.puffs.is_empty()
    }

    /// Moves and draws it all. `floor` is where things land.
    pub fn draw(&mut self, p: &Painter, floor: f32, bin: Option<Rect>, t: f32, dt: f32) {
        const FALL: f32 = 1500.0;
        let mut landed = vec![];
        self.clumps.retain_mut(|c| {
            c.v.y += FALL * dt;
            c.at += c.v * dt;
            let end = if c.aimed { bin.map_or(floor, |b| b.top() + 4.0) } else { floor };
            let down = c.v.y > 0.0 && c.at.y >= end;
            if down {
                landed.push((c.at, c.r, c.aimed));
            }
            !down
        });
        for (at, r, aimed) in landed {
            if aimed {
                self.hit = t;
            }
            self.puff(pos2(at.x, at.y - 3.0), r * if aimed { 1.4 } else { 1.8 }, t);
        }
        self.puffs.retain(|x| t - x.2 < 0.5);
        let held = on_twos(t);
        for (at, r, born, n) in &self.puffs {
            let age = ((held - born) / 0.5).clamp(0.05, 1.0);
            puff(p, *at - vec2(0.0, age * r * 0.6), *r, age, *n);
        }
        for c in &self.clumps {
            let turn = held * (5.0 + c.n as f32 % 5.0) * if c.n % 2 == 0 { 1.0 } else { -1.0 };
            // Stretched along the way it's flying.
            let (dir, fast) = (c.v.normalized(), (c.v.length() / 1500.0).min(0.35));
            let pts: Vec<Pos2> = (0..8)
                .map(|k| Vec2::angled(turn + k as f32 / 8.0 * TAU) * c.r * (0.92 + 0.16 * rand(c.n + k, 6.0)))
                .map(|v| c.at + v * (1.0 - fast * 0.35) + dir * v.dot(dir) * fast)
                .collect();
            p.add(Shape::convex_polygon(pts, c.color, Stroke::new((c.r * 0.34).clamp(1.5, 3.0), LINE)));
        }
    }

    /// A metal dustbin standing on `floor`, with a lid that jumps when something lands in it.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn bin(&self, p: &Painter, r: Rect, t: f32) {
        let jump = (1.0 - (t - self.hit) / 0.3).clamp(0.0, 1.0);
        let (grey, pale, deep) = (Color32::from_rgb(142, 158, 166), Color32::from_rgb(198, 212, 216), Color32::from_rgb(84, 98, 108));
        let squash = jump * 4.0;
        let (l, rt, top, low, w) = (r.left() - squash, r.right() + squash, r.top() + squash, r.bottom(), r.width());
        let body = vec![pos2(l, top), pos2(rt, top), pos2(rt - w * 0.1, low), pos2(l + w * 0.1, low)];
        // The lid leans against the side.
        let lid = pos2(r.right() + w * 0.2, low - w * 0.42 - jump * 5.0);
        p.add(egui_ellipse(lid, vec2(w * 0.2 + 3.0, w * 0.44 + 3.0), LINE));
        p.add(egui_ellipse(lid, vec2(w * 0.2, w * 0.44), pale));
        p.add(egui_ellipse(lid + vec2(w * 0.02, 0.0), vec2(w * 0.11, w * 0.28), grey));
        outlined(p, &[(body, grey)], 3.0);
        p.add(Shape::convex_polygon(vec![pos2(l + w * 0.1, top), pos2(l + w * 0.27, top), pos2(l + w * 0.3, low), pos2(l + w * 0.17, low)], pale, Stroke::NONE));
        for k in 1..4 {
            let x = k as f32 / 4.0;
            p.line_segment([pos2(l + w * x, top + 12.0), pos2(l + w * (0.1 + 0.8 * x), low - 5.0)], Stroke::new(2.2, LINE));
        }
        let c = pos2(r.center().x, top);
        p.add(egui_ellipse(c, vec2((rt - l) / 2.0 + 5.0, 10.0), LINE));
        p.add(egui_ellipse(c, vec2((rt - l) / 2.0 + 2.0, 7.0), pale));
        p.add(egui_ellipse(c + vec2(0.0, 1.0), vec2((rt - l) / 2.0 - 3.0, 4.6), deep));
    }
}

/// A heap being swept.
pub struct Dig {
    pub heap: Heap,
    pub half: f32,
    /// The stroke already counted.
    last: i64,
}

impl Dig {
    pub fn new(seed: usize, half: f32) -> Dig {
        Dig { heap: Heap::new(seed), half, last: i64::MIN }
    }

    /// Moves the heap on by one frame. With a broom at `feet` it's struck in time with the swing, down to `goal`.
    pub fn step(&mut self, air: &mut Air, base: Pos2, broom: Option<(Pos2, f32, f32)>, goal: f32, color: Color32, bin: Option<Rect>, t: f32) {
        let (n, phase) = beat(t);
        if let Some((feet, tall, heading)) = broom.filter(|_| phase > 0.46 && n != self.last) {
            self.last = n;
            let x = feet.x + heading * tall * 0.42;
            let at = (x - base.x) / self.half;
            let surface = self.heap.top(base, self.half, x);
            if self.heap.strike(at, heading, goal) {
                let from = pos2(x, (surface + base.y) / 2.0 - 4.0);
                air.puff(pos2(x, base.y - tall * 0.12), tall * 0.3, t);
                for k in 0..7 {
                    air.count += 1;
                    let c = air.count;
                    let size = tall * (0.04 + 0.05 * rand(c, 1.0));
                    // Every other clump goes in the bin. The rest are thrown ahead.
                    let aimed = bin.filter(|_| k % 2 == 0);
                    let v = if let Some(b) = aimed {
                        let time = 0.62 + 0.25 * rand(c, 2.0);
                        let to = pos2(b.center().x + (rand(c, 3.0) - 0.5) * b.width() * 0.5, b.top());
                        vec2((to.x - from.x) / time, (to.y - from.y) / time - 750.0 * time)
                    } else {
                        vec2(heading * tall * (1.0 + 2.6 * rand(c, 2.0)), -tall * (1.8 + 2.8 * rand(c, 3.0)))
                    };
                    if air.clumps.len() < 40 {
                        air.clumps.push(Clump { at: from + vec2((rand(c, 4.0) - 0.5) * tall * 0.3, 0.0), v, r: size, color: color.lerp_to_gamma(CREAM, rand(c, 5.0) * 0.3), n: c, aimed: aimed.is_some() });
                    }
                }
            }
        }
        self.heap.settle();
    }

    /// Clears what's left once the work is over. True when nothing remains.
    pub fn finish(&mut self, dt: f32) -> bool {
        self.heap.vanish(dt);
        self.heap.settle();
        self.heap.left() < 0.01
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heap_is_levelled_only_as_far_as_the_work_has_got() {
        for seed in 0..5 {
            let mut h = Heap::new(seed);
            assert!((h.left() - 1.0).abs() < 0.001);
            let tallest = |h: &Heap| h.h.iter().copied().fold(0.0, f32::max);
            let was = tallest(&h);
            let sweep = |h: &mut Heap, goal: f32| {
                for n in 0..60 {
                    h.strike((n as f32 * 0.7).sin() * 1.2, if n % 2 == 0 { 1.0 } else { -1.0 }, goal);
                    (0..36).for_each(|_| h.settle());
                    assert!(h.h.iter().all(|v| v.is_finite() && *v >= 0.0));
                }
            };
            sweep(&mut h, 0.5);
            assert!((0.45..0.56).contains(&h.left()), "{}", h.left());
            assert!(tallest(&h) < was * 0.8, "it gets lower, not just narrower");
            sweep(&mut h, 0.0);
            assert!(h.left() < 0.05, "seed {seed}: {}", h.left());
        }
    }

    #[test]
    fn sliding_loses_nothing() {
        let mut h = Heap::new(1);
        h.h = [0.0; N];
        h.h[N / 2] = 9.0;
        let was = h.volume();
        (0..500).for_each(|_| h.settle());
        assert!((h.volume() - was).abs() < 0.01 && h.h[N / 2] < 2.0);

        // Pushed right up to one end, it still slopes down to the floor.
        h.h = [0.0; N];
        h.h[N - 3] = 4.0;
        (0..500).for_each(|_| h.settle());
        assert!((h.volume() - 4.0).abs() < 0.01 && h.h[N - 1] < 0.01, "{:?}", h.h[N - 1]);
    }
}
