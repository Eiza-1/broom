#[cfg(windows)]
use crate::apps::{self, Extra, Leftover, Unused};
use crate::command::{self, Reply, Tool};
use crate::quarantine::{self, Entry, Quarantine};
use crate::config::{self, Settings, APP_NAME, BUILDER_NAME, BUILDER_URL};
use crate::review::{self, Found};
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
        viewport: egui::ViewportBuilder::default().with_inner_size([780.0, 720.0]).with_min_inner_size([620.0, 480.0]).with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(|cc| {
            style(&cc.egui_ctx);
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

fn accent(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(94, 200, 160) } else { Color32::from_rgb(12, 110, 80) }
}

fn style(ctx: &egui::Context) {
    // Use the Windows font when it's there, with egui's own as a fallback.
    let win = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into());
    if let Ok(bytes) = std::fs::read(format!("{win}\\Fonts\\segoeui.ttf")) {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert("segoe".into(), egui::FontData::from_owned(bytes).into());
        fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "segoe".into());
        ctx.set_fonts(fonts);
    }
    ctx.all_styles_mut(|s| {
        use egui::{FontId, TextStyle::*};
        s.text_styles.insert(Body, FontId::proportional(15.0));
        s.text_styles.insert(Button, FontId::proportional(15.0));
        s.text_styles.insert(Small, FontId::proportional(12.5));
        s.text_styles.insert(Heading, FontId::proportional(18.0));
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        let (fill, text) = if s.visuals.dark_mode { ([28, 74, 60], Color32::WHITE) } else { ([205, 234, 223], Color32::BLACK) };
        s.visuals.selection.bg_fill = Color32::from_rgb(fill[0], fill[1], fill[2]);
        s.visuals.selection.stroke.color = text;
        s.visuals.widgets.noninteractive.fg_stroke.color = if s.visuals.dark_mode { Color32::from_gray(225) } else { Color32::from_gray(35) };
        // egui's default secondary text is too faint to read comfortably.
        s.visuals.weak_text_color = Some(if s.visuals.dark_mode { Color32::from_gray(170) } else { Color32::from_gray(85) });
    });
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

    fn home_tab(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let quiet = self.plan.is_none();
        ui.vertical_centered(|ui| {
            ui.add_space(if quiet { (ui.available_height() * 0.24).max(16.0) } else { 4.0 });
            ui.label(RichText::new(format!("Hello, {}", self.name)).size(34.0).color(accent(ui)));
            ui.add_space(12.0);
            let width = ui.available_width().min(520.0);
            let pill = egui::Frame::new()
                .fill(ui.visuals().extreme_bg_color)
                .stroke(egui::Stroke::new(1.0, ui.visuals().weak_text_color()))
                .corner_radius(24)
                .inner_margin(egui::Margin::symmetric(20, 12));
            let hint = ui.visuals().weak_text_color();
            let sent = pill
                .show(ui, |ui| {
                    ui.set_width(width - 40.0);
                    let edit = egui::TextEdit::singleline(&mut self.request)
                        .hint_text(RichText::new("What shall we clean?").color(hint))
                        .frame(egui::Frame::NONE)
                        .desired_width(f32::INFINITY);
                    let r = ui.add(edit);
                    if ctx.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                    r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                })
                .inner;
            if sent && !self.request.trim().is_empty() {
                let text = std::mem::take(&mut self.request);
                self.ask(&ctx, &text);
            }
            if quiet {
                ui.add_space(6.0);
                let ideas = ["Clear temp", "Clean my Rust projects", "Full system clean", "Find duplicates"];
                // Measured first so the row can be centred.
                let font = egui::TextStyle::Button.resolve(ui.style());
                let row: f32 = ideas.iter().map(|t| ui.painter().layout_no_wrap(t.to_string(), font.clone(), hint).size().x + 24.0 + 8.0).sum();
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - row) / 2.0).max(0.0));
                    for t in ideas {
                        if ui.add(Button::new(t).corner_radius(16)).clicked() {
                            self.ask(&ctx, t);
                        }
                    }
                });
            }
        });
        let (used, limit) = (self.held.used(), self.settings.quarantine_bytes());
        if used > limit / 10 * 9 {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.label(format!("Quarantine is nearly full: {} of {}.", size(used), size(limit)));
                if ui.button("See what's in there").clicked() {
                    self.tab = Tab::Quarantine;
                }
            });
        }
        if self.waiting.is_some() {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| ui.label("I'll show you the plan as soon as the scan finishes."));
        }
        self.plan_card(ui);
    }

    fn plan_card(&mut self, ui: &mut Ui) {
        let Some(mut plan) = self.plan.take() else { return };
        let (admin, idle) = (self.admin, self.busy.is_none());
        ui.add_space(14.0);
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
        ui.add(egui::ProgressBar::new((used as f32 / limit as f32).min(1.0)).desired_height(8.0).fill(accent(ui)));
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
                    if ui.button("Delete").clicked() {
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
        let (admin, idle) = (self.admin, self.busy.is_none());
        for (g, title) in GROUPS.iter().enumerate() {
            let mine = || self.items.iter().filter(|i| i.group == g);
            if mine().next().is_none() {
                continue;
            }
            let total: u64 = mine().map(|i| i.stats.bytes).sum();
            let usable = mine().filter(|i| admin || !i.admin).count();
            let ticked = mine().filter(|i| i.on && (admin || !i.admin)).count();
            let id = ui.make_persistent_id(("group", g));
            let header = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
            let mut clicked = false;
            let mut set_all = None;
            let mut toggle = header.show_header(ui, |ui| {
                let mut all = usable > 0 && ticked == usable;
                let some = ticked > 0 && !all;
                if ui.add_enabled(idle && usable > 0, egui::Checkbox::without_text(&mut all).indeterminate(some)).changed() {
                    set_all = Some(all);
                }
                clicked = ui.add(egui::Label::new(RichText::new(*title).heading()).selectable(false).sense(egui::Sense::click())).clicked();
                ui.weak(format!("{ticked} of {usable}"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(size(total)));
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
        ui.label("For old Windows versions and update leftovers, use Windows' own cleanup.");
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
        let r = egui::Modal::new(egui::Id::unique("confirm")).show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.heading(format!("Delete up to {}?", size(total)));
            ui.label("This can't be undone. Apps that are open are skipped.");
            if !personal.is_empty() {
                ui.label(RichText::new(format!("Includes: {}", personal.join(", "))).strong());
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Delete").clicked() {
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

fn primary(ui: &mut Ui, enabled: bool, text: &str) -> bool {
    let (fill, ink) = (accent(ui), if ui.visuals().dark_mode { Color32::BLACK } else { Color32::WHITE });
    ui.add_enabled(enabled, Button::new(RichText::new(text).color(ink)).fill(fill)).clicked()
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
        let margin = egui::Margin::symmetric(20, 14);
        let frame = egui::Frame::new().fill(ui.visuals().panel_fill).inner_margin(margin);
        egui::Panel::top("top").frame(frame).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let tabs = [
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
                for (t, name) in tabs {
                    ui.selectable_value(&mut self.tab, t, name);
                }
            });
            if self.tab == Tab::Clean {
                ui.add_space(8.0);
                ui.label(RichText::new(format!("{} free", size(self.disk.0))).size(32.0).color(accent(ui)));
                ui.weak(format!("of {} on this {}", size(self.disk.1), if cfg!(windows) { "PC" } else { "computer" }));
            }
        });
        egui::Panel::bottom("bottom").frame(frame).show(ui, |ui| {
            if let Some(b) = &self.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.add(egui::Label::new(b).truncate());
                });
            } else if !self.result.is_empty() {
                ui.label(&self.result);
            }
            ui.horizontal(|ui| {
                let idle = self.busy.is_none();
                if cfg!(windows) && ui.add_enabled(idle, Button::new("Free RAM")).clicked() {
                    self.free_ram(&ctx);
                }
                ui.weak(format!("RAM {} of {} in use", size(self.ram.1.saturating_sub(self.ram.0)), size(self.ram.1)));
                if self.tab == Tab::Home {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.weak(format!("{} free", size(self.disk.0))));
                }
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
                    });
                }
            });
        });
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(self.tab as u8).auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 12.0);
                match self.tab {
                    Tab::Home => self.home_tab(ui),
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
            });
        });
        if self.confirm {
            self.confirm_dialog(&ctx);
        }
    }
}
