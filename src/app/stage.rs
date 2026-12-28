//! The screen shown while apps are being uninstalled. It takes over Home, and everything on it is about those apps.
use super::*;
use crate::dirt::{Air, Dig, Top};
use crate::uninstall::{Now, Outcome, Plan, Step};

struct Who {
    name: String,
    app: Option<AppInfo>,
    now: Now,
    since: Instant,
    dig: Dig,
}

struct Ended {
    at: Instant,
    text: String,
    freed: u64,
    removed: bool,
    more: Option<Plan>,
    direct: Option<Plan>,
}

pub struct Stage {
    who: Vec<Who>,
    /// Leftovers done, and how many there are.
    swept: (usize, usize),
    line: String,
    stop: Arc<Vec<AtomicBool>>,
    begun: Instant,
    ended: Option<Ended>,
    air: Air,
    /// Where the character is, from the left edge.
    x: Option<f32>,
}

/// More heaps than this wouldn't fit, so the rest are only counted.
const SHOWN: usize = 6;

fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [some @ .., last] if names.len() <= 3 => format!("{} and {last}", some.join(", ")),
        _ => format!("{} apps", names.len()),
    }
}

impl Stage {
    pub fn new(plan: &Plan) -> Stage {
        let who = |name: String, app: Option<AppInfo>, n: usize| {
            let now = if app.is_none() || plan.direct { Now::Gone } else { Now::Waiting };
            Who { name, app, now, since: Instant::now(), dig: Dig::new(n, 1.0) }
        };
        let mut all: Vec<Who> = plan.apps.iter().enumerate().map(|(n, a)| who(a.name.clone(), Some(a.clone()), n)).collect();
        if all.is_empty() {
            all.push(who(plan.gone.clone().unwrap_or_default(), None, 0));
        }
        let stop = Arc::new(all.iter().map(|_| AtomicBool::new(false)).collect());
        Stage { who: all, swept: (0, 0), line: "Getting ready".into(), stop, begun: Instant::now(), ended: None, air: Air::default(), x: None }
    }

    pub fn stop(&self) -> Arc<Vec<AtomicBool>> {
        self.stop.clone()
    }

    pub fn over(&self) -> bool {
        self.ended.is_some()
    }

    pub fn step(&mut self, s: Step) {
        match s {
            Step::App(n, now) => {
                if let Some(w) = self.who.get_mut(n) {
                    (w.now, w.since) = (now, Instant::now());
                }
            }
            Step::Say(s) => self.line = s,
            Step::Swept(n, all) => self.swept = (n, all),
        }
    }

    pub fn end(&mut self, done: Outcome, freed: u64) {
        self.ended = Some(Ended { at: Instant::now(), text: done.text, freed, removed: done.removed, more: done.more, direct: done.direct });
    }

    /// For when the job stopped before it had a result.
    pub fn cut_short(&mut self, why: &str) {
        self.ended.get_or_insert(Ended { at: Instant::now(), text: why.into(), freed: 0, removed: false, more: None, direct: None });
    }

    fn asking(&self) -> Option<(usize, isize)> {
        self.who.iter().enumerate().find_map(|(n, w)| if let Now::Asking(h) = w.now { Some((n, h)) } else { None })
    }

    /// How much of a heap should be left, going by the real work. An uninstaller doesn't say how far it is, so that part only eases down.
    fn goal(&self, w: &Who) -> f32 {
        match w.now {
            Now::Waiting => 1.0,
            Now::Working => 0.4 + 0.6 * (-w.since.elapsed().as_secs_f32() / 9.0).exp(),
            Now::Asking(_) | Now::Stayed => w.dig.heap.left(),
            Now::Gone if self.swept.1 == 0 => 0.35,
            Now::Gone => 0.35 * (1.0 - self.swept.0 as f32 / self.swept.1 as f32),
        }
    }

    pub fn mood(&self) -> Mood {
        match &self.ended {
            Some(e) if e.removed && e.at.elapsed() < CHEER => Mood::Pleased,
            Some(_) => Mood::Resting,
            None if self.asking().is_some() && !self.who.iter().any(|w| w.now == Now::Working) => Mood::Looking,
            None => Mood::Sweeping(1.0),
        }
    }

    /// What's happening, in a few words, for the bar under the other pages.
    pub fn status(&self) -> String {
        if let Some((n, _)) = self.asking() {
            return format!("{} has opened its own window. Answer it to carry on", self.who[n].name);
        }
        let now: Vec<&str> = self.who.iter().filter(|w| w.now == Now::Working).map(|w| w.name.as_str()).collect();
        if now.is_empty() { self.line.clone() } else { format!("Uninstalling {}", list(&now)) }
    }
}

enum Press {
    Done,
    Apps,
    Look(Box<Plan>),
}

impl App {
    /// Puts away the last result, so Home is Home again.
    pub fn close_stage(&mut self) {
        if self.stage.as_ref().is_some_and(Stage::over) {
            self.stage = None;
        }
    }

    pub fn start_stage(&mut self, plan: Plan, zip: Option<(Vec<PathBuf>, PathBuf)>, ctx: &egui::Context) {
        let stage = Stage::new(&plan);
        let (all, stop) = (self.apps.clone(), stop_of(&stage));
        self.stage = Some(stage);
        (self.tab, self.cheer) = (Tab::Home, None);
        self.spawn(ctx, "Uninstalling", move |send| {
            if let Some((settings, zip)) = zip {
                send(Msg::Stage(Step::Say("Saving its settings".into())));
                if crate::backup::zip(&settings, &zip).is_err() {
                    send(Msg::Said("I couldn't save the zip, so I haven't removed anything.".into()));
                    return;
                }
            }
            let before = sys::disk_space().0;
            let done = uninstall::run(&plan, &all, &stop, &|s| send(Msg::Stage(s)));
            send(Msg::Removed(done, sys::disk_space().0.saturating_sub(before)));
        });
    }

    pub fn stage_tab(&mut self, ui: &mut Ui) {
        let Some(mut s) = self.stage.take() else { return };
        let ctx = ui.ctx().clone();
        let room = ui.max_rect();
        let still = self.character.still;
        let (t, dt) = ctx.input(|i| (i.time as f32, i.stable_dt.min(0.05)));
        let floor = room.bottom() - 92.0;

        // The wall takes its colour from the app being worked on.
        let main = s.who.iter().position(|w| matches!(w.now, Now::Working | Now::Asking(_))).unwrap_or(0);
        let icons: Vec<Option<egui::TextureHandle>> = s.who.iter().map(|w| w.app.as_ref().and_then(|a| self.picture(&a.id(), || Need::App(Box::new(a.clone()))))).collect();
        let tint = s.who[main].app.as_ref().and_then(|a| self.tints.get(&a.id()).copied()).unwrap_or(Color32::from_rgb(52, 74, 94));
        let fade = if still { 0.0 } else { 0.5 };
        let part = |n: usize| ctx.animate_value_with_time(egui::Id::unique(("stage-wall", n)), tint[n] as f32, fade) as u8;
        let wall = Color32::from_rgb(part(0), part(1), part(2));
        let p = ui.painter().clone();
        p.rect_filled(egui::Rect::from_min_max(room.min, egui::pos2(room.right(), floor)), 0.0, wall);
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(room.left(), floor - 7.0), egui::pos2(room.right(), floor)), 0.0, wall.lerp_to_gamma(Color32::BLACK, 0.3));

        let mut press = None;
        let talk = egui::Rect::from_min_max(room.min + egui::vec2(40.0, 40.0), egui::pos2(room.right() - 40.0, floor - 12.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(talk), |ui| {
            on_wall(ui);
            let deep = wall.lerp_to_gamma(Color32::BLACK, 0.34);
            ui.visuals_mut().widgets.inactive.weak_bg_fill = deep;
            ui.visuals_mut().widgets.hovered.weak_bg_fill = wall.lerp_to_gamma(Color32::WHITE, 0.16);
            ui.visuals_mut().widgets.active.weak_bg_fill = deep;
            ui.horizontal(|ui| {
                for (w, tex) in s.who.iter().zip(&icons).take(if s.who.len() == 1 { 1 } else { SHOWN }) {
                    if w.app.is_some() {
                        // On white, because some icons are black and would vanish.
                        let side = if s.who.len() == 1 { 52.0 } else { 34.0 };
                        egui::Frame::new().fill(Color32::WHITE).corner_radius(12).inner_margin(6).show(ui, |ui| show_picture(ui, tex.as_ref(), side, &w.name));
                    }
                }
            });
            ui.add_space(4.0);
            stage_words(ui, &s, &mut press);
        });

        // The floor: one heap per app, each with that app's icon in it, and a bin at the end.
        let shown = s.who.len().min(SHOWN);
        let tall = ((floor - room.top() - 250.0) * 0.5).clamp(84.0, 150.0).min(room.width() * 0.16).min((room.width() / shown as f32 * 0.8).max(74.0));
        let bin = egui::Rect::from_min_max(egui::pos2(room.right() - 44.0 - tall * 0.95, floor - tall * 0.82), egui::pos2(room.right() - 44.0 - tall * 0.25, floor - 1.0));
        let (left, right) = (room.left() + 40.0 + tall * 0.9, bin.left() - tall * 0.35);
        let slot = (right - left) / shown as f32;
        let half = (slot * 0.45).min((floor - room.top() - 262.0).max(60.0) / 1.5).clamp(24.0, 190.0);
        let spots: Vec<egui::Pos2> = (0..shown).map(|n| egui::pos2(left + slot * (n as f32 + 0.5), floor)).collect();
        let goals: Vec<f32> = s.who.iter().map(|w| s.goal(w)).collect();
        let over = s.over();
        // Works on whatever is being uninstalled, then on what's still lying around.
        let target = (0..shown).find(|n| s.who[*n].now == Now::Working).or_else(|| (0..shown).find(|n| s.who[*n].now == Now::Gone && s.who[*n].dig.heap.left() > goals[*n] + 0.03)).filter(|_| !over);
        let rest = room.left() + 40.0 + tall * 0.8;
        let x = s.x.unwrap_or(rest - room.left()) + room.left();
        let goal = target.map_or(rest, |n| spots[n].x + if still { -half } else { (t * 1.25).sin() * half * 0.95 });
        let far = (dt * room.width() * 0.6).min((goal - x).abs());
        let x = if still { goal } else { x + far * (goal - x).signum() };
        s.x = Some(x - room.left());
        if (goal - x).abs() > 1.0 || far > 0.5 {
            self.heading = (goal - x).signum();
            if !still {
                ctx.request_repaint_after(Duration::from_millis(41));
            }
        }
        // Always face the heap, except while crossing it.
        if let Some(n) = target.filter(|n| (x - spots[*n].x).abs() > half) {
            self.heading = (spots[n].x - x).signum();
        }
        let feet = egui::pos2(x, floor - 2.0);
        let color = |n: usize| scene::PILES[[3, 2, 0, 1, 4][n % 5]];
        s.air.bin(&p, bin, t);
        let mut moving = false;
        for (n, w) in s.who.iter_mut().enumerate().take(shown) {
            w.dig.half = half;
            let letter: String = w.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
            // The tile is gone once the app is.
            let top = if w.now == Now::Gone || w.app.is_none() { Top::Nothing } else { Top::Icon(icons[n].clone(), letter) };
            if still {
                let size = if over && w.now == Now::Gone { 0.0 } else { half * goals[n].sqrt() };
                w.dig.heap.draw(&p, spots[n], size, color(n), false, &top);
                continue;
            }
            if over && w.now == Now::Gone {
                moving |= !w.dig.finish(dt);
            } else {
                let broom = (target == Some(n) && (x - spots[n].x).abs() < half * 1.6).then_some((feet, tall, self.heading));
                w.dig.step(&mut s.air, spots[n], broom, goals[n], color(n), Some(bin), t);
            }
            w.dig.heap.draw(&p, spots[n], half, color(n), false, &top);
        }
        let mood = match (s.mood(), target) {
            (Mood::Sweeping(_), Some(_)) => Mood::Sweeping(self.heading),
            (Mood::Sweeping(_), None) => Mood::Looking,
            (m, _) => m,
        };
        self.character.draw(&p, feet, tall, mood, wall);
        if !still {
            s.air.draw(&p, floor, Some(bin), t, dt);
            // The last of the dirt needs a moment to slide down after the final stroke.
            let sliding = s.ended.as_ref().is_some_and(|e| e.at.elapsed() < Duration::from_secs(2)) || s.who.iter().any(|w| w.since.elapsed() < Duration::from_secs(2));
            if moving || sliding || !s.air.quiet() {
                ctx.request_repaint_after(Duration::from_millis(41));
            }
        }
        let (ink, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
        for (n, w) in s.who.iter().enumerate().take(shown) {
            let word = match w.now {
                Now::Waiting => "Next",
                Now::Working => "Uninstalling",
                Now::Asking(_) => "Needs you",
                Now::Gone if over => "Gone",
                Now::Gone => "Sweeping",
                Now::Stayed => "Still installed",
            };
            fitted(&p, spots[n] + egui::vec2(0.0, 12.0), &w.name, if shown > 3 { 15.1 } else { 17.0 }, slot - 10.0, ink);
            fitted(&p, spots[n] + egui::vec2(0.0, 36.0), word, 14.0, slot - 6.0, weak);
        }
        if s.who.len() > shown {
            p.text(egui::pos2(bin.center().x, floor + 12.0), egui::Align2::CENTER_TOP, format!("and {} more", s.who.len() - shown), egui::FontId::proportional(14.0), weak);
        }
        // Everything went: a tick where the heap was, which stays until the screen is closed.
        if let Some(e) = s.ended.as_ref().filter(|e| e.removed && s.who.iter().all(|w| w.now == Now::Gone)) {
            let age = e.at.elapsed().as_secs_f32();
            let top = room.top() + 290.0;
            let c = egui::pos2((left + right) / 2.0, top + ((floor - top) * 0.36).max(20.0));
            scene::finish(&p, c, 48.0, if still { scene::FINISH } else { age }, e.freed, wall, 1.0);
            if !still && age < scene::FINISH {
                ctx.request_repaint();
            }
        }

        match press {
            None => self.stage = Some(s),
            Some(Press::Done) => {}
            Some(Press::Apps) => self.tab = Tab::Apps,
            Some(Press::Look(plan)) => {
                let request = format!("uninstall {}", plan.apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(" and "));
                self.removal = Some((*plan, request));
            }
        }
    }
}

fn stop_of(s: &Stage) -> Arc<Vec<AtomicBool>> {
    s.stop()
}

/// One line of text, shortened to fit.
fn fitted(p: &egui::Painter, top: egui::Pos2, text: &str, size: f32, width: f32, color: Color32) {
    let family = if size > 15.0 { scene::display() } else { egui::FontFamily::Proportional };
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), egui::FontId::new(size, family), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(20.0));
    let g = p.layout_job(job);
    p.galley(top - egui::vec2(g.size().x / 2.0, 0.0), g, color);
}

/// The headline, what's happening, and the buttons that fit the moment.
fn stage_words(ui: &mut Ui, s: &Stage, press: &mut Option<Press>) {
    let names = |f: &dyn Fn(&Who) -> bool| list(&s.who.iter().filter(|w| f(w)).map(|w| w.name.as_str()).collect::<Vec<_>>());
    let head = |ui: &mut Ui, text: String| ui.add(egui::Label::new(title(text, 38.0)).truncate());
    if let Some(e) = &s.ended {
        let gone = names(&|w| w.now == Now::Gone);
        let stayed = names(&|w| w.now != Now::Gone);
        let many = |f: &dyn Fn(&Who) -> bool| s.who.iter().filter(|w| f(w)).count() > 1;
        head(ui, match (e.removed && !gone.is_empty(), stayed.is_empty()) {
            (true, true) if s.who[0].app.is_none() => format!("{gone}'s leftovers are gone"),
            (true, true) => format!("{gone} {} gone", if many(&|w| w.now == Now::Gone) { "are" } else { "is" }),
            (true, false) => format!("{gone} {} gone, but not {stayed}", if many(&|w| w.now == Now::Gone) { "are" } else { "is" }),
            (false, false) => format!("{stayed} {} still installed", if many(&|w| w.now != Now::Gone) { "are" } else { "is" }),
            (false, true) => "Nothing was removed".into(),
        });
        if e.freed >= 1 << 20 && !e.text.contains("Freed") {
            ui.label(format!("Freed {}.", size(e.freed)));
        }
        ui.add(egui::Label::new(&e.text).wrap());
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let dark = |ui: &mut Ui| ui.visuals_mut().override_text_color = None;
            if let Some(d) = &e.direct {
                let go = ui.scope(|ui| {
                    dark(ui);
                    primary(ui, true, "Remove it without its uninstaller")
                });
                if go.inner {
                    *press = Some(Press::Look(Box::new(d.clone())));
                }
            }
            if let Some(m) = &e.more {
                if ui.button(format!("See {} more leftovers", m.parts.len())).clicked() {
                    *press = Some(Press::Look(Box::new(m.clone())));
                }
            }
            let done = ui.scope(|ui| if e.direct.is_none() { dark(ui); primary(ui, true, "Done") } else { ui.button("Leave it").clicked() });
            if done.inner {
                *press = Some(Press::Done);
            }
            if ui.button("Uninstall another app").clicked() {
                *press = Some(Press::Apps);
            }
        });
        return;
    }
    head(ui, if s.who[0].app.is_none() { format!("Sweeping up after {}", s.who[0].name) } else { format!("Uninstalling {}", names(&|_| true)) });
    if let Some((n, window)) = s.asking() {
        ui.label(format!("{} has opened its own window. Answer it to carry on.", s.who[n].name));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let show = ui.scope(|ui| {
                ui.visuals_mut().override_text_color = None;
                primary(ui, true, "Show its window")
            });
            if show.inner {
                sys::show_window(window);
            }
            stop_button(ui, s, n);
        });
    } else {
        let working = s.who.iter().position(|w| w.now == Now::Working);
        ui.add(egui::Label::new(if working.is_some() { "Its own uninstaller is running. Leftovers come next." } else { s.line.as_str() }).truncate());
        // Only worth offering once it's clearly taking a while.
        if let Some(n) = working.filter(|n| s.who[*n].since.elapsed() > Duration::from_secs(20)) {
            ui.add_space(4.0);
            stop_button(ui, s, n);
        }
    }
    let done = s.who.iter().filter(|w| matches!(w.now, Now::Gone | Now::Stayed)).count();
    let mut facts = vec![format!("{} s", s.begun.elapsed().as_secs())];
    if s.who.len() > 1 {
        facts.insert(0, format!("{done} of {} done", s.who.len()));
    }
    if s.swept.1 > 0 {
        facts.insert(0, format!("{} of {} leftovers", s.swept.0, s.swept.1));
    }
    ui.add_space(4.0);
    ui.label(RichText::new(facts.join("   ")).small());
}

fn stop_button(ui: &mut Ui, s: &Stage, n: usize) {
    if ui.button("Stop waiting").on_hover_text("Leaves the app as it is and moves on").clicked() {
        s.stop[n].store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_naturally() {
        assert_eq!(list(&["A"]), "A");
        assert_eq!(list(&["A", "B"]), "A and B");
        assert_eq!(list(&["A", "B", "C"]), "A, B and C");
        assert_eq!(list(&["A", "B", "C", "D"]), "4 apps");
    }
}
