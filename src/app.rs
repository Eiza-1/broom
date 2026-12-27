#[cfg(windows)]
use crate::apps::{self, Extra, Leftover, Unused};
use crate::command::{self, Reply, Tool};
use crate::quarantine::{self, Entry, Quarantine};
use crate::config::{self, Settings, APP_NAME, BUILDER_NAME, BUILDER_URL};
use crate::review::{self, Found};
use crate::scene::{self, Character, Mood};
use crate::targets::{self, GROUPS, Item, Special};
use crate::{disk, projects, sys};
use eframe::egui::{self, Align, Button, Color32, Layout, RichText, Ui};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const GB: u64 = 1 << 30;
const BIN: &str = if cfg!(windows) { "Recycle Bin" } else { "Trash" };

pub fn size(b: u64) -> String {
    match b {
        b if b >= GB => format!("{:.1} GB", b as f64 / GB as f64),
        b if b >= 1 << 20 => format!("{:.0} MB", b as f64 / (1u64 << 20) as f64),
        b => format!("{} KB", b.div_ceil(1024)),
    }
}

enum Msg {
    Scanned(Vec<Item>),
    Cleaning(String),
    Cleaned(String),
    Space(Vec<(u64, PathBuf)>),
    Ram(u64),
    Files(Tool, Vec<Found>, usize),
    Said(String),
    #[cfg(windows)]
    Unused(Vec<Unused>),
    #[cfg(windows)]
    Extras(Vec<Extra>),
}

/// What a typed request would clean, waiting for approval.
struct Plan {
    request: String,
    title: String,
    items: Vec<Item>,
    also: Option<Tool>,
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Home,
    Clean,
    Files,
    #[cfg(windows)]
    Apps,
    #[cfg(windows)]
    Debloat,
    Space,
    Quarantine,
    About,
}

struct App {
    tab: Tab,
    items: Vec<Item>,
    space: Option<Vec<(u64, PathBuf)>>,
    /// What's running now, shown beside the spinner.
    busy: Option<String>,
    result: String,
    confirm: bool,
    admin: bool,
    weekly: bool,
    character: Character,
    pleased_until: Option<Instant>,
    /// How far across the floor the character is, and which way it is going.
    walk: f32,
    heading: f32,
    /// A pile the user clicked, to open on the Clean page.
    open_group: Option<usize>,
    disk: (u64, u64),
    ram: (u64, u64),
    polled: Instant,
    settings: Settings,
    held: Quarantine,
    /// A quarantined thing waiting for a yes before it's deleted for good.
    deleting: Option<Entry>,
    name: String,
    request: String,
    /// A request typed before the first scan finished.
    waiting: Option<String>,
    scanned: bool,
    plan: Option<Plan>,
    files: Option<(Tool, Vec<Found>, usize)>,
    pictures: HashMap<PathBuf, egui::TextureHandle>,
    #[cfg(windows)]
    unused: Option<Vec<Unused>>,
    #[cfg(windows)]
    extras: Option<Vec<Extra>>,
    /// An app waiting for a yes before its uninstaller starts.
    #[cfg(windows)]
    leaving: Option<Unused>,
    /// The app just uninstalled, and what it left behind once checked.
    #[cfg(windows)]
    swept: Option<(Unused, Vec<Leftover>)>,
    #[cfg(windows)]
    zip_first: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

/// `said` is a request carried over from a window that restarted as administrator.
pub fn run(said: Option<String>) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([980.0, 720.0]).with_min_inner_size([800.0, 560.0]).with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(|cc| {
            let still = sys::reduce_motion();
            scene::setup(&cc.egui_ctx, still);
            let art = eframe::icon_data::from_png_bytes(include_bytes!("../assets/character.png")).unwrap_or_default();
            let art = egui::ColorImage::from_rgba_unmultiplied([art.width as usize, art.height as usize], &art.rgba);
            let character = Character { tex: cc.egui_ctx.load_texture("character", art, egui::TextureOptions::LINEAR), still };
            let (tx, rx) = channel();
            let settings = Settings::load();
            let mut held = Quarantine::open();
            let expired = held.expire(settings.quarantine_days);
            let mut app = App {
                tab: Tab::Home,
                items: vec![],
                space: None,
                busy: None,
                result: if expired > 0 { format!("{expired} quarantined items reached their time limit and were deleted.") } else { String::new() },
                confirm: false,
                admin: sys::is_admin(),
                weekly: sys::weekly_is_on(),
                character,
                pleased_until: None,
                walk: 0.0,
                heading: 1.0,
                open_group: None,
                disk: sys::disk_space(),
                ram: sys::memory(),
                polled: Instant::now(),
                name: config::user_name(),
                request: String::new(),
                waiting: said,
                scanned: false,
                plan: None,
                files: None,
                pictures: HashMap::new(),
                #[cfg(windows)]
                unused: None,
                #[cfg(windows)]
                extras: None,
                #[cfg(windows)]
                leaving: None,
                #[cfg(windows)]
                swept: None,
                #[cfg(windows)]
                zip_first: true,
                settings,
                held,
                deleting: None,
                tx,
                rx,
            };
            app.scan(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
}

/// Text for the green wall, whatever the theme.
fn on_wall(ui: &mut Ui) {
    let v = ui.visuals_mut();
    v.override_text_color = Some(Color32::WHITE);
    v.widgets.inactive.weak_bg_fill = scene::WALL_DEEP;
    v.widgets.inactive.bg_stroke = egui::Stroke::NONE;
    v.widgets.hovered.weak_bg_fill = scene::WALL_LIT;
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.2, Color32::WHITE);
    v.widgets.active.weak_bg_fill = scene::WALL_LIT;
}

fn title(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(egui::FontId::new(size, scene::display()))
}

fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default()
}

/// Cleans each item and describes the result, using the real change in free space.
pub fn clean_all(picked: Vec<Item>, progress: impl Fn(&str)) -> String {
    let before = sys::disk_space().0;
    let (mut skipped, mut open) = (0, vec![]);
    for i in picked {
        // Checked again for each item, because an app may have been opened since the scan.
        if let Some(exe) = i.blocker(&sys::running()) {
            open.push(format!("{} ({exe} is open)", i.name));
            continue;
        }
        progress(&i.name);
        skipped += i.clean().skipped;
    }
    let mut text = format!("Freed {}.", size(sys::disk_space().0.saturating_sub(before)));
    if skipped > 0 {
        text += &format!(" Left {skipped} files alone because they were in use, protected or couldn't be saved first.");
    }
    if !open.is_empty() {
        text += &format!(" Skipped: {}.", open.join(", "));
    }
    text
}

pub fn write_last_run(text: &str) {
    config::write("last-weekly-clean.txt", text);
}

fn tool_label(t: Tool) -> &'static str {
    match t {
        Tool::Duplicates => "Duplicates",
        Tool::Blurry => "Blurry photos",
        Tool::Screenshots => "Old screenshots",
        Tool::OldMedia => "Old photos and videos",
        Tool::UnusedApps => "Unused apps",
        Tool::Debloat => "Debloat",
        Tool::BigFolders => "Big folders",
        Tool::Quarantine => "Quarantine",
    }
}

impl App {
    fn spawn(&mut self, ctx: &egui::Context, label: &str, job: impl FnOnce(&dyn Fn(Msg)) + Send + 'static) {
        self.busy = Some(label.into());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            job(&|m| {
                let _ = tx.send(m);
                ctx.request_repaint();
            })
        });
    }

    fn scan(&mut self, ctx: &egui::Context) {
        self.spawn(ctx, "Scanning. Nothing is deleted yet.", |send| send(Msg::Scanned(targets::scan())));
    }

    fn selected(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|i| i.on && (self.admin || !i.admin))
    }

    fn clean(&mut self, ctx: &egui::Context, picked: Vec<Item>) {
        self.spawn(ctx, "Cleaning", move |send| {
            let text = clean_all(picked, |name| send(Msg::Cleaning(format!("Cleaning {name}"))));
            send(Msg::Cleaned(text));
        });
    }

    /// Works out what a request means. Cleaning always stops at a plan the user has to approve.
    fn ask(&mut self, ctx: &egui::Context, text: &str) {
        self.plan = None;
        self.result.clear();
        let name = self.name.clone();
        match command::parse(text) {
            Reply::Clean { want, avoid, also } => {
                if !self.scanned {
                    self.waiting = Some(text.into());
                    return;
                }
                let items = targets::choose(&self.items, &want, &avoid);
                if items.is_empty() {
                    self.result = format!("That's already clean, {name}.");
                    if let Some(t) = also {
                        self.open_tool(ctx, t);
                    }
                    return;
                }
                self.plan = Some(Plan { request: text.into(), title: format!("Here's what I'd clean, {name}."), items, also });
            }
            Reply::Open(t) => self.open_tool(ctx, t),
            Reply::FreeRam if cfg!(windows) => self.free_ram(ctx),
            Reply::FreeRam => self.result = "Freeing RAM only works on Windows.".into(),
            Reply::CallMe(n) => self.rename(&n),
            Reply::Help => {
                self.result = format!("Hello, {name}. Try \"clear temp\", \"clean everything except Chrome\", \"find blurry photos\" or \"call me Boss\".");
            }
            Reply::Protected => {
                self.result = "I don't delete personal files or folders. I can look for duplicates, blurry photos or old screenshots, and you choose what goes.".into();
            }
            Reply::Unknown => {
                self.result = "I'm not sure what to clean, so I haven't touched anything. Try \"clear temp\" or \"clean my Rust projects\".".into();
            }
        }
    }

    fn rename(&mut self, name: &str) {
        if let Some(n) = command::clean_name(name) {
            self.result = if config::write("name.txt", &n) { format!("Got it, {n}.") } else { "I couldn't save that name.".into() };
            self.name = n;
        }
    }

    fn free_ram(&mut self, ctx: &egui::Context) {
        self.spawn(ctx, "Freeing RAM", |send| send(Msg::Ram(sys::free_ram())));
    }

    fn open_tool(&mut self, ctx: &egui::Context, t: Tool) {
        if self.busy.is_some() && self.scanned {
            self.result = "One thing at a time. Try again when this finishes.".into();
            return;
        }
        match t {
            Tool::Quarantine => self.tab = Tab::Quarantine,
            Tool::BigFolders => {
                self.tab = Tab::Space;
                self.find_big(ctx);
            }
            #[cfg(windows)]
            Tool::UnusedApps => {
                self.tab = Tab::Apps;
                self.spawn(ctx, "Checking when apps were last opened", |send| send(Msg::Unused(apps::unused())));
            }
            #[cfg(windows)]
            Tool::Debloat => {
                self.tab = Tab::Debloat;
                self.spawn(ctx, "Checking for preinstalled extras", |send| send(Msg::Extras(apps::extras())));
            }
            #[cfg(not(windows))]
            Tool::UnusedApps | Tool::Debloat => self.result = "That only works on Windows.".into(),
            _ => {
                self.tab = Tab::Files;
                self.files = None;
                self.pictures.clear();
                self.spawn(ctx, &format!("Looking for {}. Nothing is deleted.", tool_label(t).to_lowercase()), move |send| {
                    let (f, total) = review::find(t);
                    send(Msg::Files(t, f, total));
                });
            }
        }
    }

    fn find_big(&mut self, ctx: &egui::Context) {
        self.spawn(ctx, "Checking every folder. This can take a few minutes.", |send| {
            let mut all: Vec<_> = sys::search_roots().iter().flat_map(|d| disk::big_things(d, GB)).collect();
            all.sort_by(|a, b| b.0.cmp(&a.0));
            all.truncate(100);
            send(Msg::Space(all));
        });
    }

    fn mood(&self) -> Mood {
        match &self.busy {
            Some(b) if b.starts_with("Cleaning") || b.starts_with("Moving") || b.starts_with("Removing") => Mood::Sweeping,
            Some(_) => Mood::Looking,
            None if self.pleased_until.is_some_and(|t| t > Instant::now()) => Mood::Pleased,
            None => Mood::Resting,
        }
    }

    /// The room: a wall to talk to, and a floor with the junk on it.
    fn home_tab(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let room = ui.max_rect();
        let planning = self.plan.is_some();
        let target = if planning { 212.0 } else { room.height() - 92.0 };
        let floor = room.top() + ctx.animate_value_with_time(egui::Id::unique("floor"), target, if self.character.still { 0.0 } else { 0.28 });
        let wall = egui::Rect::from_min_max(room.min, egui::pos2(room.right(), floor));
        let p = ui.painter().clone();
        p.rect_filled(wall, 0.0, scene::WALL);
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(room.left(), floor - 7.0), egui::pos2(room.right(), floor)), 0.0, scene::WALL_DEEP);

        let talk = egui::Rect::from_min_max(room.min + egui::vec2(40.0, if planning { 24.0 } else { 48.0 }), egui::pos2(room.right() - 40.0, floor - 12.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(talk), |ui| {
            on_wall(ui);
            ui.label(title(format!("Hello, {}", self.name), if planning { 32.0 } else { 46.0 }));
            ui.add_space(6.0);
            self.pill(ui);
            if !planning {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for t in ["Clear temp", "Clean my Rust projects", "Full system clean", "Find duplicates"] {
                        if ui.button(t).clicked() {
                            self.ask(&ctx, t);
                        }
                    }
                });
                if self.waiting.is_some() {
                    ui.label("I'll show you the plan as soon as I've finished looking around.");
                }
                let (used, limit) = (self.held.used(), self.settings.quarantine_bytes());
                if used > limit / 10 * 9 {
                    ui.horizontal(|ui| {
                        ui.label(format!("Quarantine is nearly full: {} of {}.", size(used), size(limit)));
                        if ui.button("See what's in there").clicked() {
                            self.tab = Tab::Quarantine;
                        }
                    });
                }
            }
        });

        let mood = self.mood();
        if planning {
            self.character.draw(&p, egui::pos2(room.right() - 96.0, floor - 2.0), 88.0, mood, scene::WALL);
            let sheet = egui::Rect::from_min_max(egui::pos2(room.left() + 40.0, floor + 4.0), room.max - egui::vec2(28.0, 0.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(sheet), |ui| {
                egui::ScrollArea::vertical().id_salt("plan").auto_shrink(false).show(ui, |ui| {
                    ui.set_max_width(ui.available_width() - 14.0);
                    self.plan_card(ui);
                });
            });
            return;
        }
        let tall = ((floor - room.top() - 250.0) * 0.55).clamp(70.0, 130.0).min(room.width() * 0.155);
        self.piles(ui, &p, room, floor, 58.0 + tall * 1.6);
        let near = room.left() + 40.0 + tall * 0.8;
        let far = room.right() - 40.0 - tall * 0.8;
        // Walks the floor while it sweeps, then goes back to its corner.
        if self.character.still {
            self.walk = 0.0;
        } else if mood == Mood::Sweeping {
            let dt = ctx.input(|i| i.stable_dt).min(0.1);
            self.walk += self.heading * dt / 5.0;
            if !(0.0..=1.0).contains(&self.walk) {
                self.heading = -self.heading;
                self.walk = self.walk.clamp(0.0, 1.0);
            }
        } else if self.walk > 0.0 {
            self.walk = (self.walk - ctx.input(|i| i.stable_dt).min(0.1) / 0.8).max(0.0);
            self.heading = 1.0;
            ctx.request_repaint();
        }
        let x = egui::lerp(near..=far, self.walk);
        self.character.draw(&p, egui::pos2(x, floor - 2.0), tall, mood, scene::WALL);
    }

    fn pill(&mut self, ui: &mut Ui) {
        let beside = if self.plan.is_some() { 150.0 } else { 0.0 };
        let width = (ui.available_width() - beside).min(600.0);
        if request_box(ui, &mut self.request, width) && !self.request.trim().is_empty() {
            let text = std::mem::take(&mut self.request);
            self.ask(&ui.ctx().clone(), &text);
        }
    }

    /// One heap per group, sized by the space it takes up.
    fn piles(&mut self, ui: &mut Ui, p: &egui::Painter, room: egui::Rect, floor: f32, from: f32) {
        let ctx = ui.ctx().clone();
        let left = room.left() + from;
        let across = room.right() - 24.0 - left;
        let sums: Vec<u64> = (0..GROUPS.len()).map(|g| self.items.iter().filter(|i| i.group == g).map(|i| i.stats.bytes).sum()).collect();
        // Bigger heaps get more floor, but every heap keeps enough room for its label.
        let gb: Vec<f32> = sums.iter().map(|b| *b as f32 / GB as f32).collect();
        let label = 74.0;
        let spare = (across - label * GROUPS.len() as f32).max(0.0);
        let total = gb.iter().sum::<f32>().max(0.01);
        let slots: Vec<f32> = gb.iter().map(|b| label + spare * b / total).collect();
        let tallest = (floor - room.top() - 230.0).max(40.0) / 0.78;
        // One scale for all of them, as big as fits, so their areas can be compared.
        let scale = gb.iter().zip(&slots).filter(|(b, _)| **b > 0.0).map(|(b, s)| (s * 0.86).min(tallest) / b.sqrt()).fold(across * 0.3, f32::min);
        let mut edge = left;
        for (g, bytes) in sums.iter().enumerate() {
            let step = slots[g];
            let base = egui::pos2(edge + step / 2.0, floor);
            edge += step;
            let want = if *bytes == 0 { 0.0 } else { (scale * gb[g].sqrt()).max(16.0) };
            let width = ctx.animate_value_with_time(egui::Id::unique(("pile", g)), want, if self.character.still { 0.0 } else { 0.7 });
            let area = egui::Rect::from_min_max(egui::pos2(base.x - step / 2.0, floor - width.max(30.0) * 0.78), egui::pos2(base.x + step / 2.0, floor + 58.0));
            let r = ui.interact(area, egui::Id::unique(("pile-click", g)), egui::Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}, {}", GROUPS[g], size(*bytes))));
            let lit = *bytes > 0 && (r.hovered() || r.has_focus());
            scene::pile(p, base, width, scene::PILES[g], g, lit);
            if !self.scanned {
                continue;
            }
            let (ink, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
            p.text(base + egui::vec2(0.0, 14.0), egui::Align2::CENTER_TOP, scene::PILE_NAMES[g], egui::FontId::proportional(14.0), weak);
            let amount = if *bytes == 0 { "Clean".into() } else { size(*bytes) };
            p.text(base + egui::vec2(0.0, 32.0), egui::Align2::CENTER_TOP, amount, egui::FontId::new(19.0, scene::display()), ink);
            if *bytes > 0 && r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.open_group = Some(g);
                self.tab = Tab::Clean;
            }
        }
    }

    fn plan_card(&mut self, ui: &mut Ui) {
        let Some(mut plan) = self.plan.take() else { return };
        let (admin, idle) = (self.admin, self.busy.is_none());
        ui.add_space(10.0);
        ui.heading(&plan.title);
        ui.weak("Nothing is deleted until you say so. Untick anything you want to keep.");
        ui.add_space(4.0);
        let picked: Vec<Item> = plan.items.iter().filter(|i| i.on && (admin || !i.admin)).cloned().collect();
        let total: u64 = picked.iter().map(|i| i.stats.bytes).sum();
        let mut open = true;
        ui.horizontal(|ui| {
            let label = if total > 0 { format!("Clean {}", size(total)) } else { "Clean".into() };
            if primary(ui, idle && !picked.is_empty(), &label) {
                self.clean(ui.ctx(), picked.clone());
                open = false;
            }
            if ui.button("Cancel").clicked() {
                open = false;
            }
            if let Some(t) = plan.also {
                if ui.add_enabled(idle, Button::new(format!("Open {}", tool_label(t).to_lowercase()))).clicked() {
                    self.open_tool(ui.ctx(), t);
                }
            }
        });
        if !admin && plan.items.iter().any(|i| i.admin) {
            ui.horizontal(|ui| {
                ui.label("System files need administrator access.");
                if ui.add_enabled(idle, Button::new("Restart as administrator")).clicked() {
                    // The new window works out the same request again and asks again.
                    if sys::relaunch_as_admin(&plan.request) {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            });
        }
        ui.separator();
        for i in &mut plan.items {
            item_row(ui, i, admin || !i.admin, idle);
        }
        if open {
            self.plan = Some(plan);
        }
    }

    fn files_tab(&mut self, ui: &mut Ui) {
        let (ctx, idle) = (ui.ctx().clone(), self.busy.is_none());
        ui.label(format!("Looks through Pictures, Videos, Downloads, Desktop and Documents. Files you tick go to the {BIN}, so you can get them back."));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for t in [Tool::Duplicates, Tool::Blurry, Tool::Screenshots, Tool::OldMedia] {
                let current = self.files.as_ref().is_some_and(|f| f.0 == t);
                if ui.add_enabled(idle, Button::new(tool_label(t)).selected(current)).clicked() {
                    self.open_tool(&ctx, t);
                }
            }
        });
        let Some((tool, mut files, total)) = self.files.take() else { return };
        ui.add_space(8.0);
        if files.is_empty() {
            ui.label("Nothing found.");
        } else {
            let (n, bytes) = files.iter().filter(|f| f.on).fold((0, 0), |a, f| (a.0 + 1, a.1 + f.bytes));
            ui.horizontal(|ui| {
                if tool == Tool::Duplicates && ui.add_enabled(idle, Button::new("Tick all copies")).clicked() {
                    files.iter_mut().for_each(|f| f.on = !f.keep);
                }
                if ui.add_enabled(idle && n > 0, Button::new("Untick all")).clicked() {
                    files.iter_mut().for_each(|f| f.on = false);
                }
                if primary(ui, idle && n > 0, &format!("Move {n} to the {BIN} ({})", size(bytes))) {
                    let going = std::mem::take(&mut files);
                    self.spawn(&ctx, &format!("Moving files to the {BIN}"), move |send| {
                        let (moved, bytes, left) = review::bin_ticked(&going);
                        let mut text = format!("Moved {moved} files to the {BIN}. Empty it to free {}.", size(bytes));
                        if left > 0 {
                            text += &format!(" {left} were left alone because they changed or couldn't be moved.");
                        }
                        let (f, total) = review::find(tool);
                        send(Msg::Files(tool, f, total));
                        send(Msg::Said(text));
                    });
                    return;
                }
            });
            if tool == Tool::Blurry {
                ui.weak("This is a guess. Dark, foggy or plain photos can look blurry, so check each one.");
            }
            if total > files.len() {
                ui.weak(format!("Showing {} of {total}.", files.len()));
            }
            ui.separator();
            let mut unsure = None;
            for (n, f) in files.iter_mut().enumerate() {
                if self.file_row(ui, f, idle) {
                    unsure = Some(n);
                }
            }
            if let Some(n) = unsure {
                let p = files[n].path.clone();
                if self.hold(&p, quarantine::kind_of(&p)) {
                    files.remove(n);
                }
            }
        }
        // A move that just started will bring back a fresh list.
        if self.busy.is_none() || !files.is_empty() {
            self.files = Some((tool, files, total));
        }
    }

    /// Moves something to quarantine and says how it went.
    fn hold(&mut self, path: &std::path::Path, label: &str) -> bool {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let done = self.held.put(path, label, &self.settings);
        self.result = match &done {
            Ok(()) => format!("Moved {name} to quarantine. You can put it back for {} days.", self.settings.quarantine_days),
            Err(why) => why.clone(),
        };
        done.is_ok()
    }

    fn quarantine_tab(&mut self, ui: &mut Ui) {
        let (ctx, idle) = (ui.ctx().clone(), self.busy.is_none());
        ui.label("Not sure what a file does? Drop it on this window, or press Quarantine next to it in Files or Big folders. If something stops working, put it back here.");
        ui.add_space(6.0);
        for p in ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect::<Vec<_>>()) {
            self.hold(&p, quarantine::kind_of(&p));
        }
        let (used, limit) = (self.held.used(), self.settings.quarantine_bytes());
        let track = ui.visuals().widgets.noninteractive.bg_stroke.color;
        meter(ui, used, limit, track, scene::PILES[3]);
        ui.horizontal(|ui| {
            ui.weak(format!("{} of {} used. Items are deleted for good after {} days.", size(used), size(limit), self.settings.quarantine_days));
            if self.held.folder().is_dir() && ui.button("Open folder").clicked() {
                sys::open(&self.held.folder().display().to_string());
            }
        });
        if used > limit / 10 * 9 {
            ui.label("It's nearly full. Put things back or delete them to make room.");
        }
        if self.held.entries.is_empty() {
            ui.add_space(8.0);
            ui.label("Nothing in quarantine.");
        }
        let mut entries = self.held.entries.clone();
        entries.sort_by_key(|e| (e.label().to_lowercase(), std::cmp::Reverse(e.added)));
        let mut last = String::new();
        for e in entries {
            if e.label() != last {
                last = e.label();
                ui.add_space(8.0);
                ui.heading(&last);
                ui.separator();
            }
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_enabled(idle, Button::new("Delete")).clicked() {
                        self.deleting = Some(e.clone());
                    }
                    if ui.add_enabled(idle, Button::new("Put back")).clicked() {
                        self.result = match self.held.restore(&e) {
                            Ok(()) => format!("Put back in {}.", e.original.parent().unwrap_or(&e.original).display()),
                            Err(why) => why,
                        };
                    }
                    ui.label(size(e.bytes));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add(egui::Label::new(e.original.file_name().unwrap_or_default().to_string_lossy()).truncate());
                            let from = e.original.parent().map(|p| p.display().to_string()).unwrap_or_default();
                            let note = format!("{} days left. From {from}", e.days_left(self.settings.quarantine_days));
                            ui.add(egui::Label::new(RichText::new(note).small().weak()).truncate());
                        });
                    });
                });
            });
        }
        if let Some(e) = self.deleting.clone() {
            let r = egui::Modal::new(egui::Id::unique("delete-held")).show(&ctx, |ui| {
                ui.set_max_width(400.0);
                ui.heading(format!("Delete {} for good?", e.original.file_name().unwrap_or_default().to_string_lossy()));
                ui.label("You won't be able to put it back.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if delete(ui) {
                        self.result = if self.held.delete(&e) { format!("Deleted. {} freed.", size(e.bytes)) } else { "I couldn't delete that. It may be in use.".into() };
                        self.deleting = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.deleting = None;
                    }
                });
            });
            if r.should_close() {
                self.deleting = None;
            }
        }
    }

    /// True when the user pressed Quarantine.
    fn file_row(&mut self, ui: &mut Ui, f: &mut Found, idle: bool) -> bool {
        let mut unsure = false;
        ui.horizontal(|ui| {
            ui.set_min_height(48.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Show").on_hover_text("Open its folder").clicked() {
                    sys::show_in_explorer(&f.path);
                }
                unsure = ui.add_enabled(idle, Button::new("Quarantine")).on_hover_text("Not sure what this is? You can put it back later").clicked();
                ui.label(size(f.bytes));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add_enabled(idle && !f.keep, egui::Checkbox::without_text(&mut f.on));
                    let (slot, _) = ui.allocate_exact_size(egui::vec2(48.0, 48.0), egui::Sense::hover());
                    if let Some((w, h, rgba)) = f.thumb.as_ref().filter(|_| ui.is_rect_visible(slot)) {
                        let tex = self.pictures.entry(f.path.clone()).or_insert_with(|| {
                            ui.ctx().load_texture("thumb", egui::ColorImage::from_rgba_unmultiplied([*w, *h], rgba), Default::default())
                        });
                        egui::Image::new((tex.id(), tex.resolution_vec2())).fit_to_exact_size(slot.size()).paint_at(
                            ui,
                            egui::Rect::from_center_size(slot.center(), tex.resolution_vec2() * (48.0 / tex.resolution_vec2().max_elem())),
                        );
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(egui::Label::new(f.path.file_name().unwrap_or_default().to_string_lossy()).truncate());
                        let folder = f.path.parent().map(|p| p.display().to_string()).unwrap_or_default();
                        ui.add(egui::Label::new(RichText::new(format!("{}. {folder}", f.note)).small().weak()).truncate());
                    });
                });
            });
        });
        unsure
    }

    #[cfg(windows)]
    fn apps_tab(&mut self, ui: &mut Ui) {
        let (ctx, idle) = (ui.ctx().clone(), self.busy.is_none());
        ui.label("Finds apps you haven't opened for 6 months. Uninstall starts the app's own uninstaller. Apps started by another app, such as a game launcher, may be listed by mistake.");
        ui.add_space(4.0);
        if ui.add_enabled(idle, Button::new("Find unused apps")).clicked() {
            self.open_tool(&ctx, Tool::UnusedApps);
        }
        self.sweep_card(ui);
        ui.add_space(8.0);
        if self.unused.as_ref().is_some_and(|u| u.is_empty()) {
            ui.label("No unused apps found.");
        }
        let mut ask = None;
        for a in self.unused.iter().flatten() {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_enabled(idle, Button::new("Uninstall")).clicked() {
                        ask = Some(a.clone());
                    }
                    ui.label(if a.bytes > 0 { size(a.bytes) } else { "Size unknown".into() });
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add(egui::Label::new(&a.name).truncate());
                            ui.label(RichText::new(&a.note).small().weak());
                        });
                    });
                });
            });
        }
        if ask.is_some() {
            self.leaving = ask;
        }
        if let Some(a) = self.leaving.clone() {
            let r = egui::Modal::new(egui::Id::unique("uninstall")).show(&ctx, |ui| {
                ui.set_max_width(400.0);
                ui.heading(format!("Uninstall {}?", a.name));
                ui.label("This opens its uninstaller. Some apps also delete their saved data.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Uninstall").clicked() {
                        self.result = if apps::uninstall(&a) { format!("Opened the uninstaller for {}. When it finishes, check for leftovers.", a.name) } else { "The uninstaller didn't start.".into() };
                        self.swept = Some((a.clone(), vec![]));
                        self.leaving = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.leaving = None;
                    }
                });
            });
            if r.should_close() {
                self.leaving = None;
            }
        }
    }

    /// Offers to move what an uninstalled app left behind to quarantine.
    #[cfg(windows)]
    fn sweep_card(&mut self, ui: &mut Ui) {
        let Some((app, mut left)) = self.swept.take() else { return };
        let idle = self.busy.is_none();
        ui.add_space(10.0);
        ui.heading(format!("Leftovers from {}", app.name));
        let mut done = false;
        ui.horizontal(|ui| {
            if ui.add_enabled(idle, Button::new("Check for leftovers")).clicked() {
                match apps::leftovers(&app) {
                    None => self.result = format!("{} is still installed. Finish its uninstaller first.", app.name),
                    Some(l) if l.is_empty() => {
                        self.result = format!("{} left nothing behind.", app.name);
                        done = true;
                    }
                    Some(l) => left = l,
                }
            }
            if ui.button("Close").clicked() {
                done = true;
            }
        });
        if !left.is_empty() {
            for l in &mut left {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(size(l.bytes));
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add_enabled(idle, egui::Checkbox::without_text(&mut l.on));
                            ui.add(egui::Label::new(l.path.display().to_string()).truncate());
                        });
                    });
                });
            }
            ui.checkbox(&mut self.zip_first, "Zip its settings to Documents first");
            if primary(ui, idle && left.iter().any(|l| l.on), "Move to quarantine") {
                let picked: Vec<PathBuf> = left.iter().filter(|l| l.on).map(|l| l.path.clone()).collect();
                let zip = config::home().join("Documents").join("Broom saved configs").join(format!("{} {}.zip", quarantine::tidy(&app.name), quarantine::today()));
                if self.zip_first && crate::backup::zip(&picked, &zip).is_err() {
                    self.result = "I couldn't save the zip, so I haven't moved anything.".into();
                } else {
                    let mut stuck = None;
                    left.retain(|l| {
                        let gone = l.on && self.held.put(&l.path, &app.name, &self.settings).map_err(|e| stuck = Some(e)).is_ok();
                        !gone
                    });
                    self.result = stuck.unwrap_or_else(|| format!("Moved to quarantine under {}.", app.name));
                    done = left.is_empty();
                }
            }
        }
        if !done {
            self.swept = Some((app, left));
        }
    }

    #[cfg(windows)]
    fn debloat_tab(&mut self, ui: &mut Ui) {
        let (ctx, idle) = (ui.ctx().clone(), self.busy.is_none());
        ui.label("Removes preinstalled extras for your account. It never lists the Store, Edge or anything Windows needs. You can reinstall most of these from the Microsoft Store, but their data on this PC is deleted.");
        ui.add_space(4.0);
        let picked: Vec<&'static str> = self.extras.iter().flatten().filter(|e| e.on).map(|e| e.name).collect();
        ui.horizontal(|ui| {
            if ui.add_enabled(idle, Button::new("Check this PC")).clicked() {
                self.open_tool(&ctx, Tool::Debloat);
            }
            if self.extras.as_ref().is_some_and(|e| !e.is_empty()) && primary(ui, idle && !picked.is_empty(), &format!("Remove {} apps", picked.len())) {
                self.spawn(&ctx, "Removing apps", move |send| {
                    let failed: Vec<_> = picked.iter().filter(|n| !apps::remove_extra(n)).copied().collect();
                    send(Msg::Extras(apps::extras()));
                    send(Msg::Said(match failed.len() {
                        0 => format!("Removed {}.", picked.join(", ")),
                        _ => format!("Windows wouldn't remove {}.", failed.join(", ")),
                    }));
                });
            }
        });
        ui.add_space(8.0);
        if self.extras.as_ref().is_some_and(|e| e.is_empty()) {
            ui.label("None of the usual extras are installed.");
        }
        for e in self.extras.iter_mut().flatten() {
            ui.horizontal(|ui| {
                ui.add_enabled(idle, egui::Checkbox::without_text(&mut e.on));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(e.name);
                    ui.label(RichText::new(e.note).small().weak());
                });
            });
        }
    }

    fn clean_tab(&mut self, ui: &mut Ui) {
        if !self.admin {
            ui.horizontal_wrapped(|ui| {
                ui.label("Some Windows files need administrator access.");
                if ui.add_enabled(self.busy.is_none(), Button::new("Restart as administrator")).clicked() && sys::relaunch_as_admin("") {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.add_space(4.0);
        }
        if self.items.is_empty() && self.busy.is_none() {
            ui.label("Nothing to clean.");
        }
        let sums: Vec<u64> = (0..GROUPS.len()).map(|g| self.items.iter().filter(|i| i.group == g).map(|i| i.stats.bytes).sum()).collect();
        scene::stacked_bar(ui, &sums);
        ui.add_space(8.0);
        let (admin, idle) = (self.admin, self.busy.is_none());
        let focus = self.open_group.take();
        for (g, title) in GROUPS.iter().enumerate() {
            let mine = || self.items.iter().filter(|i| i.group == g);
            if mine().next().is_none() {
                continue;
            }
            let total: u64 = mine().map(|i| i.stats.bytes).sum();
            let usable = mine().filter(|i| admin || !i.admin).count();
            let ticked = mine().filter(|i| i.on && (admin || !i.admin)).count();
            let id = ui.make_persistent_id(("group", g));
            let mut header = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
            if focus == Some(g) {
                header.set_open(true);
            }
            let mut clicked = false;
            let mut set_all = None;
            let mut toggle = header.show_header(ui, |ui| {
                let mut all = usable > 0 && ticked == usable;
                let some = ticked > 0 && !all;
                if ui.add_enabled(idle && usable > 0, egui::Checkbox::without_text(&mut all).indeterminate(some)).changed() {
                    set_all = Some(all);
                }
                let (dot, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 7.0, scene::PILES[g]);
                clicked = ui.add(egui::Label::new(RichText::new(*title).heading()).selectable(false).sense(egui::Sense::click())).clicked();
                ui.weak(format!("{ticked} of {usable}"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(title_size(total)));
            });
            if clicked {
                toggle.toggle();
            }
            toggle.body(|ui| {
                for i in self.items.iter_mut().filter(|i| i.group == g) {
                    item_row(ui, i, admin || !i.admin, idle);
                }
            });
            if let Some(v) = set_all {
                self.items.iter_mut().filter(|i| i.group == g).for_each(|i| i.on = v);
            }
            ui.add_space(6.0);
        }
    }

    fn space_tab(&mut self, ui: &mut Ui) {
        ui.label("Finds folders and files over 1 GB. It only looks; you decide what to do with them. Folders can sit inside each other, so sizes overlap.");
        ui.add_space(6.0);
        if ui.add_enabled(self.busy.is_none(), Button::new("Find big folders")).clicked() {
            self.find_big(&ui.ctx().clone());
        }
        ui.add_space(6.0);
        let mut unsure = None;
        for (bytes, path) in self.space.iter().flatten() {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Show").on_hover_text("Open its folder").clicked() {
                        sys::show_in_explorer(path);
                    }
                    let fits = *bytes + self.held.used() <= self.settings.quarantine_bytes();
                    let b = ui.add_enabled(fits && self.busy.is_none(), Button::new("Quarantine"));
                    if b.on_hover_text("Not sure what this is? You can put it back later").on_disabled_hover_text("Too big for quarantine").clicked() {
                        unsure = Some(path.clone());
                    }
                    ui.label(size(*bytes));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(path.display().to_string()).truncate());
                    });
                });
            });
        }
        if let Some(p) = unsure {
            if self.hold(&p, quarantine::kind_of(&p)) {
                self.space.iter_mut().for_each(|v| v.retain(|x| !x.1.starts_with(&p)));
            }
        }
    }

    fn about_tab(&mut self, ui: &mut Ui) {
        ui.heading(format!("{APP_NAME} {}", env!("CARGO_PKG_VERSION")));
        ui.label(format!("Clears caches, temporary files and old build output for good. Photos and other personal files go to the {BIN} or quarantine, where you can get them back."));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            ui.label("Broom calls you");
            let r = ui.add(egui::TextEdit::singleline(&mut self.name).char_limit(24).desired_width(160.0));
            if r.lost_focus() {
                let typed = std::mem::take(&mut self.name);
                self.name = config::user_name();
                if typed.trim() != self.name {
                    self.rename(&typed);
                }
            }
        });
        let before = self.settings.clone();
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            ui.label("A project is stale after");
            ui.add(egui::DragValue::new(&mut self.settings.stale_days).range(3..=365).suffix(" days"));
        });
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            ui.label("Quarantine holds up to");
            let mut gb = self.settings.quarantine_tenths as f64 / 10.0;
            if ui.add(egui::DragValue::new(&mut gb).range(0.5..=20.0).speed(0.05).fixed_decimals(1).suffix(" GB")).changed() {
                self.settings.quarantine_tenths = (gb * 10.0).round() as u64;
            }
            ui.label("and deletes things after");
            ui.add(egui::DragValue::new(&mut self.settings.quarantine_days).range(3..=365).suffix(" days"));
        });
        if self.settings != before {
            self.settings.save();
        }
        ui.add_space(8.0);
        if cfg!(windows) && ui.checkbox(&mut self.weekly, "Clean automatically every Sunday at noon").changed() && !sys::set_weekly(self.weekly) {
            self.weekly = !self.weekly;
            self.result = "Windows didn't accept the change to the weekly clean.".into();
        }
        if cfg!(windows) {
            ui.weak(format!("Clears caches, plus builds in projects you haven't touched for {} days. Never touches anything under \"{}\".", self.settings.stale_days, GROUPS[GROUPS.len() - 1]));
        }
        if let Ok(last) = std::fs::read_to_string(config::data_file("last-weekly-clean.txt")) {
            ui.weak(format!("Last weekly clean: {last}"));
        }
        ui.add_space(8.0);
        ui.label("Before deleting a build, Broom copies its installers and release programs to Documents.");
        if ui.add_enabled(projects::saved_folder().is_dir(), Button::new("Open saved installers")).clicked() {
            sys::open(&projects::saved_folder().display().to_string());
        }
        ui.add_space(8.0);
        if cfg!(windows) {
            ui.label("Freeing RAM asks Windows to take back memory that open programs aren't using. Nothing closes. Programs take back what they need, so the gain is temporary and they may feel slow for a moment.");
        ui.add_space(8.0);
        ui.label("Broom clears update leftovers with Windows' own Disk Cleanup. If an old Windows version is still here, it's on the Clean page under \"Check before deleting\".");
        if ui.button("Open Windows storage settings").clicked() {
            sys::open("ms-settings:storagesense");
        }
        }
        ui.add_space(24.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let weak = ui.visuals().weak_text_color();
            ui.visuals_mut().hyperlink_color = weak;
            ui.label(RichText::new("Built by ").small().weak());
            if ui.link(RichText::new(BUILDER_NAME).small().underline()).on_hover_text(BUILDER_URL).clicked() {
                sys::open(BUILDER_URL);
            }
        });
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let total: u64 = self.selected().map(|i| i.stats.bytes).sum();
        let personal: Vec<String> = self.selected().filter(|i| i.group == GROUPS.len() - 1).map(|i| i.name.clone()).collect();
        let r = egui::Modal::new(egui::Id::unique("confirm")).frame(egui::Frame::window(&ctx.global_style()).inner_margin(24)).show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.heading(format!("Delete up to {}?", size(total)));
            ui.label("This can't be undone. Apps that are open are skipped.");
            if !personal.is_empty() {
                ui.label(RichText::new(format!("Includes: {}", personal.join(", "))).strong());
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if delete(ui) {
                    let picked = self.selected().cloned().collect();
                    self.clean(ctx, picked);
                    self.confirm = false;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm = false;
                }
            });
        });
        if r.should_close() {
            self.confirm = false;
        }
    }
}

const TABS: &[(Tab, &str)] = &[
    (Tab::Home, "Home"),
    (Tab::Clean, "Clean"),
    (Tab::Files, "Files"),
    #[cfg(windows)]
    (Tab::Apps, "Apps"),
    #[cfg(windows)]
    (Tab::Debloat, "Debloat"),
    (Tab::Space, "Big folders"),
    (Tab::Quarantine, "Quarantine"),
    (Tab::About, "About"),
];

impl App {
    fn rail(&mut self, ui: &mut Ui) {
        on_wall(ui);
        ui.label(title(APP_NAME, 27.0));
        ui.add_space(12.0);
        ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for (t, name) in TABS {
                let here = self.tab == *t;
                let (r, row) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 33.0), egui::Sense::click());
                row.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, here, *name));
                // Painted by hand so the highlight is instant and the text never shifts.
                let fill = if here { scene::GLOVE } else if row.hovered() { scene::WALL } else { Color32::TRANSPARENT };
                ui.painter().rect_filled(r, 9.0, fill);
                if row.has_focus() {
                    ui.painter().rect_stroke(r, 9.0, egui::Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Inside);
                }
                let ink = if here { scene::INK } else { Color32::WHITE };
                ui.painter().text(r.left_center() + egui::vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, *name, egui::TextStyle::Button.resolve(ui.style()), ink);
                if row.clicked() {
                    self.tab = *t;
                }
            }
        });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            if cfg!(windows) && ui.add_enabled(self.busy.is_none(), Button::new("Free RAM").fill(scene::WALL)).clicked() {
                self.free_ram(&ui.ctx().clone());
            }
            meter(ui, self.ram.1.saturating_sub(self.ram.0), self.ram.1, scene::WALL_LIT, Color32::WHITE);
            ui.label(RichText::new(format!("RAM {} of {}", size(self.ram.1.saturating_sub(self.ram.0)), size(self.ram.1))).small());
            ui.add_space(10.0);
            meter(ui, self.disk.1.saturating_sub(self.disk.0), self.disk.1, scene::WALL_LIT, Color32::WHITE);
            ui.label(RichText::new(format!("free of {}", size(self.disk.1))).small());
            ui.label(title(size(self.disk.0), 24.0));
        });
    }

    fn footer(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let idle = self.busy.is_none();
        ui.horizontal(|ui| {
            if self.tab == Tab::Clean {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let total: u64 = self.selected().map(|i| i.stats.bytes).sum();
                    if primary(ui, idle && total > 0, &format!("Clean {}", size(total))) {
                        self.confirm = true;
                    }
                    if ui.add_enabled(idle, Button::new("Rescan")).clicked() {
                        self.result.clear();
                        self.scan(&ctx);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| self.status(ui));
                });
            } else {
                self.status(ui);
            }
        });
    }

    fn status(&self, ui: &mut Ui) {
        match &self.busy {
            Some(b) => ui.add(egui::Label::new(b).truncate()),
            None => ui.add(egui::Label::new(&self.result).wrap()),
        };
    }
}

fn meter(ui: &mut Ui, used: u64, total: u64, track: Color32, fill: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), egui::Sense::hover());
    let part = if total == 0 { 0.0 } else { (used as f32 / total as f32).clamp(0.0, 1.0) };
    ui.painter().rect_filled(r, 4.0, track);
    ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(r.width() * part, r.height())), 4.0, fill);
}

/// The box you type a request into. True when Enter or Go was pressed.
fn request_box(ui: &mut Ui, request: &mut String, width: f32) -> bool {
    let mut send = false;
    egui::Frame::new().fill(Color32::WHITE).corner_radius(28).inner_margin(egui::Margin { left: 22, right: 7, top: 7, bottom: 7 }).show(ui, |ui| {
        ui.set_width(width - 29.0);
        ui.horizontal(|ui| {
            ui.visuals_mut().override_text_color = Some(scene::INK);
            ui.visuals_mut().weak_text_color = Some(Color32::from_rgb(84, 104, 93));
            ui.visuals_mut().text_cursor.stroke.color = scene::INK;
            let edit = egui::TextEdit::singleline(request)
                .hint_text("What shall we clean?")
                .font(egui::FontId::proportional(17.0))
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER)
                .min_size(egui::vec2(0.0, 40.0))
                .desired_width(ui.available_width() - 76.0);
            let r = ui.add(edit);
            // Check this before taking focus back, which would hide that Enter was pressed.
            send = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            let go = Button::new(RichText::new("Go").font(egui::FontId::new(17.0, scene::display())).color(scene::INK));
            send |= ui.add_sized([68.0, 40.0], go.fill(scene::GLOVE).stroke(egui::Stroke::NONE).corner_radius(20)).clicked();
        });
    });
    send
}

fn title_size(b: u64) -> RichText {
    title(size(b), 18.0)
}

fn primary(ui: &mut Ui, enabled: bool, text: &str) -> bool {
    let b = Button::new(title(text, 16.5).color(scene::INK)).fill(scene::GLOVE).stroke(egui::Stroke::NONE);
    ui.add_enabled(enabled, b).clicked()
}

/// Red is only for things that can't be undone.
fn delete(ui: &mut Ui) -> bool {
    ui.add(Button::new(RichText::new("Delete").color(Color32::WHITE)).fill(scene::DELETE).stroke(egui::Stroke::NONE)).clicked()
}

fn item_row(ui: &mut Ui, i: &mut Item, allowed: bool, idle: bool) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(match (allowed, i.special) {
                (false, _) => "Needs admin".into(),
                (_, Special::DiskCleanup | Special::Commands(_)) => "Size varies".into(),
                _ => size(i.stats.bytes),
            });
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let mut shown = i.on && allowed;
                if ui.add_enabled(allowed && idle, egui::Checkbox::without_text(&mut shown)).changed() {
                    i.on = shown;
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add(egui::Label::new(&i.name).truncate());
                    if !i.note.is_empty() {
                        ui.add(egui::Label::new(RichText::new(&i.note).small().weak()).truncate());
                    }
                });
            });
        });
    });
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Cleaning(s) => {
                    self.busy = Some(s);
                    continue;
                }
                Msg::Files(t, f, total) => self.files = Some((t, f, total)),
                Msg::Said(s) => self.result = s,
                #[cfg(windows)]
                Msg::Unused(u) => self.unused = Some(u),
                #[cfg(windows)]
                Msg::Extras(e) => self.extras = Some(e),
                Msg::Scanned(new) => {
                    self.scanned = true;
                    // Keep the user's ticks when rescanning.
                    let old = std::mem::replace(&mut self.items, new);
                    for i in &mut self.items {
                        if let Some(o) = old.iter().find(|o| o.name == i.name && o.group == i.group) {
                            i.on = o.on;
                        }
                    }
                    self.busy = None;
                    if let Some(text) = self.waiting.take() {
                        self.ask(ctx, &text);
                    }
                    continue;
                }
                Msg::Cleaned(s) => {
                    self.result = s;
                    self.pleased_until = Some(Instant::now() + Duration::from_millis(2600));
                    self.scan(ctx);
                    continue;
                }
                Msg::Space(s) => self.space = Some(s),
                Msg::Ram(b) => {
                    self.result = if b >= 50 << 20 { format!("Freed {} of RAM.", size(b)) } else { "RAM was already about as free as it gets.".into() };
                }
            }
            self.busy = None;
        }
        if self.polled.elapsed() > Duration::from_secs(1) {
            (self.disk, self.ram, self.polled) = (sys::disk_space(), sys::memory(), Instant::now());
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        egui::Panel::left("rail").exact_size(184.0).resizable(false).show_separator_line(false)
            .frame(egui::Frame::new().fill(scene::WALL_DEEP).inner_margin(egui::Margin::symmetric(14, 18)))
            .show(ui, |ui| self.rail(ui));
        let talking = self.busy.is_some() || !self.result.is_empty();
        if talking || self.tab == Tab::Clean {
            let fill = ui.visuals().window_fill;
            egui::Panel::bottom("bottom").show_separator_line(false)
                .frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(28, 14)))
                .show(ui, |ui| self.footer(ui));
        }
        if self.tab == Tab::Home {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(ui.visuals().panel_fill)).show(ui, |ui| self.home_tab(ui));
        } else {
            egui::Panel::top("wall").exact_size(104.0).show_separator_line(false).frame(egui::Frame::new().fill(scene::WALL)).show(ui, |ui| {
                let r = ui.max_rect();
                let p = ui.painter();
                p.rect_filled(egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 7.0), r.max), 0.0, scene::WALL_DEEP);
                let name = TABS.iter().find(|t| t.0 == self.tab).map_or("", |t| t.1);
                p.text(egui::pos2(r.left() + 28.0, r.bottom() - 24.0), egui::Align2::LEFT_BOTTOM, name, egui::FontId::new(34.0, scene::display()), Color32::WHITE);
                self.character.draw(p, egui::pos2(r.right() - 76.0, r.bottom() - 2.0), 66.0, self.mood(), scene::WALL);
            });
            let frame = egui::Frame::new().fill(ui.visuals().panel_fill).inner_margin(egui::Margin { left: 28, right: 14, top: 18, bottom: 0 });
            egui::CentralPanel::default().frame(frame).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt(self.tab as u8).auto_shrink(false).show(ui, |ui| {
                    ui.set_max_width(ui.available_width() - 14.0);
                    match self.tab {
                        Tab::Home => {}
                        Tab::Files => self.files_tab(ui),
                        #[cfg(windows)]
                        Tab::Apps => self.apps_tab(ui),
                        #[cfg(windows)]
                        Tab::Debloat => self.debloat_tab(ui),
                        Tab::Clean => self.clean_tab(ui),
                        Tab::Space => self.space_tab(ui),
                        Tab::Quarantine => self.quarantine_tab(ui),
                        Tab::About => self.about_tab(ui),
                    }
                    ui.add_space(18.0);
                });
            });
        }
        if self.confirm {
            self.confirm_dialog(&ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_sends_the_request() {
        let ctx = egui::Context::default();
        scene::setup(&ctx, true);
        let mut text = String::new();
        let mut frame = |events: Vec<egui::Event>| {
            let mut sent = false;
            let input = egui::RawInput { events, ..Default::default() };
            ctx.run_ui(input, |ui| sent |= request_box(ui, &mut text, 600.0)).textures_delta.clear();
            sent
        };
        let enter = || egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        frame(vec![]);
        for _ in 0..2 {
            assert!(!frame(vec![egui::Event::Text("clear temp".into())]), "typing alone must not send");
            assert!(frame(vec![enter()]), "Enter must send, every time");
            frame(vec![]);
        }
        assert_eq!(text, "clear tempclear temp");
    }
}
