#[cfg(windows)]
use crate::apps::{self, AppInfo, Extra};
use crate::command::{self, Reply, Tool, Topic};
use crate::quarantine::{self, Entry, Quarantine};
use crate::config::{self, Settings, APP_NAME, BUILDER_NAME, BUILDER_URL};
use crate::review::{self, Found};
use crate::scene::{self, Character, Mood};
use crate::targets::{self, GROUPS, Item, Special};
#[cfg(windows)]
use crate::uninstall;
use crate::names::Known;
use crate::update::{self, Release};
use crate::dirt::{Air, Dig, Heap, Top};
use crate::{disk, examples, projects, sys};
use eframe::egui::{self, Align, Button, Color32, Layout, RichText, Ui};
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

#[cfg(windows)]
mod stage;

const GB: u64 = 1 << 30;
/// How long the celebration after a clean lasts.
const CHEER: Duration = Duration::from_millis(3600);
const BIN: &str = if cfg!(windows) { "Recycle Bin" } else { "Trash" };

pub fn size(b: u64) -> String {
    match b {
        b if b >= GB => format!("{:.1} GB", b as f64 / GB as f64),
        b if b >= 1 << 20 => format!("{:.0} MB", b as f64 / (1u64 << 20) as f64),
        b => format!("{} KB", b.div_ceil(1024)),
    }
}

type Picture = (usize, usize, Vec<u8>);

/// Work that goes on behind the scenes. The rest of the app stays usable.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Load {
    Scan,
    Apps,
    Files,
    Search,
    Space,
    Update,
    Other,
}

enum Msg {
    Found(Item),
    /// Everything except old projects has been measured.
    Ready,
    Loaded(Load),
    /// The job the user started has ended, whichever way it went.
    Done,
    /// What's being cleaned now, and which pile it's in.
    Step(String, Option<usize>),
    /// This one is done, so its pile can shrink.
    Swept(String, usize),
    /// The result, space freed, what was cleaned, and what's still there.
    Cleaned(String, u64, Vec<(String, usize)>, Vec<Item>),
    Space(Vec<(u64, PathBuf)>),
    Ram(u64),
    Files(Tool, Vec<Found>, usize),
    Said(String),
    Picture(String, Option<Picture>),
    Weekly(bool),
    /// The newest version, and whether the user asked.
    Update(Result<Option<Release>, String>, bool),
    /// The new version's installer is running, so this one has to close.
    Close,
    #[cfg(windows)]
    Apps(Vec<AppInfo>),
    #[cfg(windows)]
    AppSize(String, u64),
    #[cfg(windows)]
    Extras(Vec<Extra>),
    #[cfg(windows)]
    Traced(uninstall::Plan, String),
    #[cfg(windows)]
    Stage(uninstall::Step),
    #[cfg(windows)]
    Removed(uninstall::Outcome, u64),
}

/// A picture to read for something on screen.
enum Need {
    Photo(PathBuf),
    #[cfg(windows)]
    App(Box<AppInfo>),
}

/// What a typed request would clean, waiting for approval.
struct Plan {
    request: String,
    title: String,
    items: Vec<Item>,
    also: Option<Tool>,
    want: Vec<Topic>,
    avoid: Vec<Topic>,
}

/// Apps a request might mean, waiting for the user to say which.
#[cfg(windows)]
struct Choice {
    apps: Vec<(AppInfo, bool)>,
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
    Commands,
    About,
}

struct App {
    tab: Tab,
    items: Vec<Item>,
    space: Option<Vec<(u64, PathBuf)>>,
    /// What's running now, shown beside the spinner.
    busy: Option<String>,
    /// The pile being swept, while something is being removed.
    sweeping: Option<usize>,
    loading: HashSet<Load>,
    /// What has been loaded at least once.
    loaded: HashSet<Load>,
    result: String,
    confirm: bool,
    admin: bool,
    weekly: bool,
    character: Character,
    /// When the last clean finished, and how much it freed.
    cheer: Option<(Instant, u64)>,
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
    /// Everything except old projects has been measured.
    ready: bool,
    plan: Option<Plan>,
    files: HashMap<Tool, (Vec<Found>, usize)>,
    file_view: Tool,
    search: String,
    hidden_only: bool,
    /// Icons and photo thumbnails. None when there isn't one.
    pictures: HashMap<String, Option<egui::TextureHandle>>,
    asked: HashSet<String>,
    need: Sender<Need>,
    /// Newest version, when it's newer than this one.
    update: Option<Release>,
    known: Vec<Known>,
    /// A fresh heap for each group, and the ones being dug into now.
    heaps: Vec<Heap>,
    digs: HashMap<usize, Dig>,
    air: Air,
    /// The sizes the floor was laid out for, held while sweeping so the heaps don't shuffle about.
    layout: Vec<u64>,
    /// How much was in each group when the clean began, and when each last shrank.
    began: HashMap<usize, (u64, u64, Instant)>,
    /// Wall colours taken from app icons.
    #[cfg(windows)]
    tints: HashMap<String, Color32>,
    /// The uninstall going on, or the one that just ended.
    #[cfg(windows)]
    stage: Option<stage::Stage>,
    /// Apps ticked in the list, by id.
    #[cfg(windows)]
    leaving: HashSet<String>,
    fonts: HashSet<&'static str>,
    #[cfg(windows)]
    apps: Vec<AppInfo>,
    #[cfg(windows)]
    app_filter: String,
    #[cfg(windows)]
    unused_only: bool,
    #[cfg(windows)]
    biggest_first: bool,
    #[cfg(windows)]
    extras: Vec<Extra>,
    #[cfg(windows)]
    choice: Option<Choice>,
    /// Everything an uninstall would remove, waiting for approval, and the request that led to it.
    #[cfg(windows)]
    removal: Option<(uninstall::Plan, String)>,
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
            let need = picture_reader(&cc.egui_ctx, tx.clone());
            let settings = Settings::load();
            let mut held = Quarantine::open();
            let expired = held.expire(settings.quarantine_days);
            let mut app = App {
                tab: Tab::Home,
                items: vec![],
                space: None,
                busy: None,
                sweeping: None,
                loading: HashSet::new(),
                loaded: HashSet::new(),
                result: if update::just_updated() {
                    format!("Broom is now version {}.", env!("CARGO_PKG_VERSION"))
                } else if expired > 0 {
                    format!("{expired} quarantined items reached their time limit and were deleted.")
                } else {
                    String::new()
                },
                confirm: false,
                admin: sys::is_admin(),
                weekly: false,
                character,
                cheer: None,
                walk: 0.0,
                heading: 1.0,
                open_group: None,
                disk: sys::disk_space(),
                ram: sys::memory(),
                polled: Instant::now(),
                name: config::user_name(),
                request: String::new(),
                waiting: said,
                ready: false,
                plan: None,
                files: HashMap::new(),
                file_view: Tool::Duplicates,
                search: String::new(),
                hidden_only: false,
                pictures: HashMap::new(),
                asked: HashSet::new(),
                need,
                update: None,
                known: vec![],
                heaps: (0..GROUPS.len()).map(Heap::new).collect(),
                digs: HashMap::new(),
                air: Air::default(),
                layout: vec![0; GROUPS.len()],
                began: HashMap::new(),
                #[cfg(windows)]
                tints: HashMap::new(),
                #[cfg(windows)]
                stage: None,
                #[cfg(windows)]
                leaving: HashSet::new(),
                fonts: HashSet::new(),
                #[cfg(windows)]
                apps: vec![],
                #[cfg(windows)]
                app_filter: String::new(),
                #[cfg(windows)]
                unused_only: false,
                #[cfg(windows)]
                biggest_first: false,
                #[cfg(windows)]
                extras: vec![],
                #[cfg(windows)]
                choice: None,
                #[cfg(windows)]
                removal: None,
                #[cfg(windows)]
                zip_first: false,
                settings,
                held,
                deleting: None,
                tx,
                rx,
            };
            let ctx = &cc.egui_ctx;
            app.scan(ctx, false);
            app.load_apps(ctx);
            // Asking Task Scheduler can take a second, so the window doesn't wait for it.
            app.load(ctx, Load::Other, |send| send(Msg::Weekly(sys::weekly_is_on())));
            if app.settings.check_updates && update::due() {
                app.check_update(ctx, false);
            }
            Ok(Box::new(app))
        }),
    )
}

/// Reads icons and thumbnails one at a time, for things on screen only.
fn picture_reader(ctx: &egui::Context, tx: Sender<Msg>) -> Sender<Need> {
    let (need, wanted) = channel::<Need>();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        for n in wanted {
            let (key, read): (String, Box<dyn Fn() -> Option<Picture>>) = match n {
                Need::Photo(p) => (p.to_string_lossy().into_owned(), Box::new(move || review::thumbnail(&p))),
                #[cfg(windows)]
                Need::App(a) => (a.id(), Box::new(move || apps::icon(&a))),
            };
            // A damaged picture must not stop the ones after it.
            let picture = catch_unwind(AssertUnwindSafe(read)).unwrap_or(None);
            if tx.send(Msg::Picture(key, picture)).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    });
    need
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

/// Cleans each item and describes the result, using the real change in free space. Also returns that change.
pub fn clean_all(picked: Vec<Item>, progress: impl Fn(&Item, usize)) -> (String, u64) {
    let before = sys::disk_space().0;
    let (mut skipped, mut open) = (0, vec![]);
    for (n, i) in picked.into_iter().enumerate() {
        // Checked again for each item, because an app may have been opened since the scan.
        if let Some(exe) = i.blocker(&sys::running()) {
            open.push(format!("{} ({exe} is open)", i.name));
            continue;
        }
        progress(&i, n + 1);
        skipped += i.clean().skipped;
    }
    let freed = sys::disk_space().0.saturating_sub(before);
    let mut text = format!("Freed {}.", size(freed));
    if skipped > 0 {
        text += &format!(" Left {skipped} files alone because they were in use, protected or couldn't be saved first.");
    }
    if !open.is_empty() {
        text += &format!(" Skipped: {}.", open.join(", "));
    }
    (text, freed)
}

pub fn write_last_run(text: &str) {
    config::write("last-weekly-clean.txt", text);
}

/// Which of these names a request spells out. Longer names count first, so "Visual Studio Code" doesn't also name Visual Studio.
#[cfg(any(windows, test))]
fn named_in_full(text: &str, names: &[&str]) -> Vec<bool> {
    let bare = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let (mut left, mut named) = (bare(text), vec![false; names.len()]);
    let mut order: Vec<usize> = (0..names.len()).collect();
    order.sort_by_key(|n| std::cmp::Reverse(names[*n].len()));
    for n in order {
        let name = bare(names[n]);
        if name.len() >= 3 && left.contains(&name) {
            left = left.replacen(&name, "|", 1);
            named[n] = true;
        }
    }
    named
}

fn tool_label(t: Tool) -> &'static str {
    match t {
        Tool::Duplicates => "Duplicates",
        Tool::Blurry => "Blurry photos",
        Tool::Screenshots => "Old screenshots",
        Tool::OldMedia => "Old photos and videos",
        Tool::Search => "Search",
        Tool::AllApps => "Apps",
        Tool::UnusedApps => "Unused apps",
        Tool::Debloat => "Debloat",
        Tool::BigFolders => "Big folders",
        Tool::Quarantine => "Quarantine",
    }
}

impl App {
    fn thread(&self, ctx: &egui::Context, end: Msg, job: impl FnOnce(&(dyn Fn(Msg) + Sync)) + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let send = |m| {
                let _ = tx.send(m);
                ctx.request_repaint();
            };
            // One bad file or odd registry entry shouldn't take the whole app down.
            if catch_unwind(AssertUnwindSafe(|| job(&send))).is_err() {
                send(Msg::Said("Something went wrong, so I stopped that job. The rest of Broom still works. Try it again.".into()));
            }
            send(end);
        });
    }

    /// Something the user started. Other jobs wait until it ends.
    fn spawn(&mut self, ctx: &egui::Context, label: &str, job: impl FnOnce(&(dyn Fn(Msg) + Sync)) + Send + 'static) {
        self.busy = Some(label.into());
        // Its own workers, so it never queues behind the scans going on in the background.
        self.thread(ctx, Msg::Done, |send| match rayon::ThreadPoolBuilder::new().num_threads(if sys::spins() { 2 } else { 4 }).build() {
            Ok(own) => own.install(|| job(send)),
            Err(_) => job(send),
        });
    }

    /// Something that fills a page by itself while the user does other things.
    fn load(&mut self, ctx: &egui::Context, what: Load, job: impl FnOnce(&(dyn Fn(Msg) + Sync)) + Send + 'static) {
        self.loading.insert(what);
        self.thread(ctx, Msg::Loaded(what), job);
    }

    /// Whether to start loading something now: not while it's running, and not twice.
    fn fresh(&self, what: Load) -> bool {
        !self.loading.contains(&what) && !self.loaded.contains(&what)
    }

    fn scan(&mut self, ctx: &egui::Context, again: bool) {
        self.items.clear();
        self.ready = false;
        self.load(ctx, Load::Scan, move |send| targets::scan(again, &|i| send(Msg::Found(i)), &|| send(Msg::Ready)));
    }

    #[cfg(windows)]
    fn load_apps(&mut self, ctx: &egui::Context) {
        self.load(ctx, Load::Apps, |send| {
            send(Msg::Apps(apps::desktop()));
            let (all, extras) = apps::all();
            let unknown: Vec<AppInfo> = all.iter().filter(|a| a.bytes == 0 && a.dir.is_some()).cloned().collect();
            send(Msg::Apps(all));
            send(Msg::Extras(extras));
            send(Msg::Loaded(Load::Apps));
            // Weighing folders is slow on a hard drive, and only fills in sizes the apps didn't give.
            if !sys::spins() {
                for a in unknown {
                    let bytes = a.dir.as_ref().map_or(0, |d| disk::measure(d, &Default::default()).bytes);
                    send(Msg::AppSize(a.id(), bytes));
                }
            }
        });
    }

    #[cfg(not(windows))]
    fn load_apps(&mut self, _: &egui::Context) {
        self.loaded.insert(Load::Apps);
    }

    fn load_files(&mut self, ctx: &egui::Context) {
        self.load(ctx, Load::Files, |send| review::find_all(&|t, f, n| send(Msg::Files(t, f, n))));
    }

    fn find_named(&mut self, ctx: &egui::Context) {
        let (name, hidden) = (self.search.trim().to_string(), self.hidden_only);
        if self.loading.contains(&Load::Search) || name.is_empty() && !hidden {
            return;
        }
        self.file_view = Tool::Search;
        self.files.remove(&Tool::Search);
        self.load(ctx, Load::Search, move |send| {
            let (f, n) = review::search(&name, hidden);
            send(Msg::Files(Tool::Search, f, n));
        });
    }

    fn check_update(&mut self, ctx: &egui::Context, asked: bool) {
        if !self.loading.contains(&Load::Update) {
            self.load(ctx, Load::Update, move |send| send(Msg::Update(update::check(), asked)));
        }
    }

    fn install_update(&mut self, ctx: &egui::Context) {
        let Some(r) = self.update.clone() else { return };
        self.spawn(ctx, &format!("Downloading Broom {}. Broom will close and open again by itself", r.version), move |send| match update::install(&r) {
            Ok(()) => send(Msg::Close),
            Err(why) => send(Msg::Said(why)),
        });
    }

    /// An icon or thumbnail, once it has been read. Asks for it the first time.
    fn picture(&mut self, key: &str, need: impl FnOnce() -> Need) -> Option<egui::TextureHandle> {
        if let Some(p) = self.pictures.get(key) {
            return p.clone();
        }
        if self.asked.insert(key.into()) {
            let _ = self.need.send(need());
        }
        None
    }

    fn selected(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|i| i.on && (self.admin || !i.admin))
    }

    fn clean(&mut self, ctx: &egui::Context, picked: Vec<Item>) {
        self.tab = Tab::Home; // where the sweeping happens
        self.sweeping = picked.first().map(|i| i.group);
        self.cheer = None;
        #[cfg(windows)]
        self.close_stage();
        self.digs.clear();
        self.began.clear();
        self.spawn(ctx, "Cleaning", move |send| {
            let total = picked.len();
            let names = picked.iter().map(|i| (i.name.clone(), i.group)).collect();
            let last = std::cell::RefCell::new(None);
            let (text, freed) = clean_all(picked.clone(), |i, n| {
                if let Some((name, group)) = last.replace(Some((i.name.clone(), i.group))) {
                    send(Msg::Swept(name, group));
                }
                send(Msg::Step(format!("Cleaning {}. {n} of {total}", i.name), Some(i.group)));
            });
            send(Msg::Cleaned(text, freed, names, targets::remeasure(picked)));
        });
    }

    fn sheet_open(&self) -> bool {
        #[cfg(windows)]
        if self.choice.is_some() || self.removal.is_some() {
            return true;
        }
        self.plan.is_some()
    }

    /// Works out what a request means. Cleaning and uninstalling always stop at a plan the user has to approve.
    fn ask(&mut self, ctx: &egui::Context, text: &str) {
        self.plan = None;
        #[cfg(windows)]
        {
            (self.choice, self.removal) = (None, None);
            self.close_stage();
        }
        self.result.clear();
        self.waiting = None;
        let name = self.name.clone();
        match command::parse(text, &self.known) {
            // An app may only show up once the whole list is in.
            Reply::Gone(_) | Reply::Unknown if !self.loaded.contains(&Load::Apps) => self.waiting = Some(text.into()),
            Reply::Clean { want, avoid, also } => {
                if !self.ready {
                    self.waiting = Some(text.into());
                    return;
                }
                let items = targets::choose(&self.items, &want, &avoid);
                if items.is_empty() {
                    self.result = if self.loading.contains(&Load::Scan) { "Nothing yet, but I'm still looking for old projects. Try again in a moment.".into() } else { format!("That's already clean, {name}.") };
                    if let Some(t) = also {
                        self.open_tool(ctx, t);
                    }
                    return;
                }
                self.plan = Some(Plan { request: text.into(), title: format!("Here's what I'd clean, {name}."), items, also, want, avoid });
            }
            #[cfg(windows)]
            Reply::Uninstall { apps, sure, all } => {
                let found: Vec<AppInfo> = apps.iter().filter_map(|i| self.apps.get(*i).cloned()).collect();
                let named = named_in_full(text, &found.iter().map(|a| a.name.as_str()).collect::<Vec<_>>());
                if sure || named.iter().all(|n| *n) {
                    self.trace(ctx, found, text);
                } else {
                    self.tab = Tab::Home;
                    self.choice = Some(Choice { apps: found.into_iter().zip(named).map(|(a, n)| (a, all || n)).collect() });
                }
            }
            #[cfg(windows)]
            Reply::Gone(app) => {
                let (all, request) = (self.apps.clone(), text.to_string());
                self.spawn(ctx, &format!("Looking for anything {app} left behind"), move |send| send(Msg::Traced(uninstall::trace_gone(&app, &all), request)));
            }
            #[cfg(not(windows))]
            Reply::Uninstall { .. } | Reply::Gone(_) => self.result = "Uninstalling only works on Windows.".into(),
            Reply::Find { name, hidden } => {
                (self.search, self.hidden_only, self.tab) = (name, hidden, Tab::Files);
                self.find_named(ctx);
            }
            Reply::Update => {
                self.result = "Checking for a new version.".into();
                self.check_update(ctx, true);
            }
            Reply::Space => {
                let junk: u64 = self.items.iter().filter(|i| i.on).map(|i| i.stats.bytes).sum();
                self.result = format!("{} free of {}. I could clear about {}.", size(self.disk.0), size(self.disk.1), size(junk));
            }
            Reply::Open(t) => self.open_tool(ctx, t),
            Reply::FreeRam if cfg!(windows) => self.free_ram(ctx),
            Reply::FreeRam => self.result = "Freeing RAM only works on Windows.".into(),
            Reply::CallMe(n) => self.rename(&n),
            Reply::Help => {
                self.tab = Tab::Commands;
                self.result = format!("Hello, {name}. Here are some things you can ask for.");
            }
            Reply::Protected => {
                self.result = "I don't delete personal files or folders in bulk. Say \"find files called budget\", or ask for duplicates, blurry photos or old screenshots, and you choose what goes.".into();
            }
            Reply::Unknown => {
                self.result = "I'm not sure what you'd like, so I haven't touched anything. Try \"clear temp\", \"uninstall Netflix\" or \"what can you do\".".into();
            }
        }
    }

    /// Finds everything that belongs to these apps, for the user to approve.
    #[cfg(windows)]
    fn trace(&mut self, ctx: &egui::Context, targets: Vec<AppInfo>, request: &str) {
        let names = targets.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
        let (all, request) = (self.apps.clone(), request.to_string());
        self.tab = Tab::Home;
        self.close_stage();
        self.spawn(ctx, &format!("Finding everything that belongs to {names}. Nothing is removed yet"), move |send| send(Msg::Traced(uninstall::trace(&targets, &all), request)));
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
        match t {
            Tool::Quarantine => self.tab = Tab::Quarantine,
            Tool::BigFolders => self.tab = Tab::Space,
            #[cfg(windows)]
            Tool::AllApps | Tool::UnusedApps => {
                (self.tab, self.unused_only) = (Tab::Apps, t == Tool::UnusedApps);
                self.app_filter.clear();
            }
            #[cfg(windows)]
            Tool::Debloat => self.tab = Tab::Debloat,
            #[cfg(not(windows))]
            Tool::AllApps | Tool::UnusedApps | Tool::Debloat => self.result = "That only works on Windows.".into(),
            _ => (self.tab, self.file_view) = (Tab::Files, t),
        }
        self.fill_tab(ctx);
    }

    /// Starts loading whatever the open page shows, the first time it's opened.
    fn fill_tab(&mut self, ctx: &egui::Context) {
        if self.tab == Tab::Files && self.fresh(Load::Files) {
            self.load_files(ctx);
        }
        if self.tab == Tab::Space && self.fresh(Load::Space) {
            self.find_big(ctx);
        }
    }

    fn find_big(&mut self, ctx: &egui::Context) {
        self.load(ctx, Load::Space, |send| {
            let _turn = disk::turn();
            let mut all: Vec<_> = sys::search_roots().iter().flat_map(|d| disk::big_things(d, GB)).collect();
            all.sort_by_key(|x| std::cmp::Reverse(x.0));
            all.truncate(100);
            send(Msg::Space(all));
        });
    }

    fn mood(&self) -> Mood {
        #[cfg(windows)]
        if let Some(s) = self.stage.as_ref().filter(|s| !s.over()) {
            return s.mood();
        }
        if self.sweeping.is_some() {
            Mood::Sweeping(self.heading)
        } else if self.cheer.is_some_and(|c| c.0.elapsed() < CHEER) {
            Mood::Pleased
        } else if self.busy.is_some() || !self.ready {
            Mood::Looking
        } else {
            Mood::Resting
        }
    }

    /// The room: a wall to talk to, and a floor with the junk on it.
    fn home_tab(&mut self, ui: &mut Ui) {
        #[cfg(windows)]
        if self.stage.is_some() {
            return self.stage_tab(ui);
        }
        let ctx = ui.ctx().clone();
        let room = ui.max_rect();
        let planning = self.sheet_open();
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
                    for t in ["Full system clean", "Clear temp", "Find duplicates", "Show unused apps", "What can you do?"] {
                        if ui.button(t).clicked() {
                            self.ask(&ctx, t);
                        }
                    }
                });
                if self.waiting.is_some() {
                    ui.label("I'll answer as soon as I've finished looking around.");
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
                    #[cfg(windows)]
                    {
                        self.choice_card(ui);
                        self.removal_card(ui);
                    }
                    self.plan_card(ui);
                });
            });
            return;
        }
        let tall = ((floor - room.top() - 250.0) * 0.55).clamp(70.0, 130.0).min(room.width() * 0.155);
        let near = room.left() + 40.0 + tall * 0.8;
        let far = room.right() - 40.0 - tall * 0.8;
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        let t = ctx.input(|i| i.time) as f32;
        let feet = |walk: f32| egui::pos2(egui::lerp(near..=far, walk), floor - 2.0);
        let spots = self.piles(ui, &p, room, floor, 58.0 + tall * 1.6, (feet(self.walk), tall));
        // Goes to the pile being cleaned and works across it, then walks back to its corner.
        let goal = match self.sweeping {
            Some(g) if !self.character.still => {
                let g = g.min(spots.len() - 1);
                let wide = self.digs.get(&g).map_or(tall * 0.6, |d| d.half * 0.95);
                ((spots[g] + (t * 1.25).sin() * wide - near) / (far - near)).clamp(0.0, 1.0)
            }
            _ => 0.0,
        };
        let step = (goal - self.walk).clamp(-dt * 0.75, dt * 0.75);
        self.walk += step;
        if step.abs() > 0.0005 {
            self.heading = step.signum();
            ctx.request_repaint_after(Duration::from_millis(41));
        }
        let feet = feet(self.walk);
        self.character.draw(&p, feet, tall, mood, scene::WALL);
        if !self.character.still {
            self.air.draw(&p, floor, None, t, dt);
            if !self.air.quiet() || !self.digs.is_empty() {
                ctx.request_repaint_after(Duration::from_millis(41));
            }
        }
        if let Some((at, freed)) = self.cheer.filter(|c| c.0.elapsed() < CHEER) {
            let age = at.elapsed().as_secs_f32();
            let top = room.top() + 250.0;
            let c = egui::pos2(room.center().x, top + ((floor - top) * 0.24).max(30.0));
            let fade = ((CHEER.as_secs_f32() - age) / 0.4).clamp(0.0, 1.0);
            let still = self.character.still;
            scene::finish(&p, c, 44.0, if still { scene::FINISH } else { age }, freed, scene::WALL, if still { 1.0 } else { fade });
            if !still && (age < scene::FINISH || fade < 1.0) {
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
    }

    fn pill(&mut self, ui: &mut Ui) {
        let beside = if self.sheet_open() { 150.0 } else { 0.0 };
        let width = (ui.available_width() - beside).min(600.0);
        scene::fonts_for(&ui.ctx().clone(), &mut self.fonts, &self.request);
        if request_box(ui, &mut self.request, width) && !self.request.trim().is_empty() {
            let text = std::mem::take(&mut self.request);
            self.ask(&ui.ctx().clone(), &text);
        }
    }

    /// One heap per group, sized by the space it takes up. Returns where each one stands.
    fn piles(&mut self, ui: &mut Ui, p: &egui::Painter, room: egui::Rect, floor: f32, from: f32, broom: (egui::Pos2, f32)) -> Vec<f32> {
        let ctx = ui.ctx().clone();
        let left = room.left() + from;
        let across = room.right() - 24.0 - left;
        let sums: Vec<u64> = (0..GROUPS.len()).map(|g| self.items.iter().filter(|i| i.group == g).map(|i| i.stats.bytes).sum()).collect();
        // Bigger heaps get more floor, but every heap keeps enough room for its label.
        if self.sweeping.is_none() && self.digs.is_empty() || self.layout.iter().sum::<u64>() == 0 {
            self.layout.clone_from(&sums);
        }
        let (t, dt) = ctx.input(|i| (i.time as f32, i.stable_dt.min(0.05)));
        let still = self.character.still;
        let gb: Vec<f32> = self.layout.iter().map(|b| *b as f32 / GB as f32).collect();
        let label = 74.0;
        let spare = (across - label * GROUPS.len() as f32).max(0.0);
        let total = gb.iter().sum::<f32>().max(0.01);
        let mut slots: Vec<f32> = gb.iter().map(|b| label + spare * b / total).collect();
        // The heap being swept takes centre stage: it swells up to at least the broom's size, and the others squeeze aside.
        let act = self.sweeping.filter(|g| !still && *g < slots.len());
        if let Some(g) = act {
            slots[g] = slots[g].max((broom.1 * 2.6).min(label + spare));
            let (others, room) = (total - gb[g], across - slots[g] - label * (slots.len() - 1) as f32);
            for n in (0..slots.len()).filter(|n| *n != g) {
                slots[n] = label + room.max(0.0) * gb[n] / others.max(0.01);
            }
        }
        let tallest = (floor - room.top() - 230.0).max(40.0) / 0.78;
        // One scale for all of them, as big as fits, so their areas can be compared.
        let scale = gb.iter().zip(&slots).filter(|(b, _)| **b > 0.0).map(|(b, s)| (s * 0.86).min(tallest) / b.sqrt()).fold(across * 0.3, f32::min);
        let mut edge = left;
        let mut spots = vec![];
        for (g, bytes) in sums.iter().enumerate() {
            let step = slots[g];
            let base = egui::pos2(ctx.animate_value_with_time(egui::Id::unique(("pile-x", g)), edge + step / 2.0, if still || !self.ready { 0.0 } else { 0.35 }), floor);
            edge += step;
            spots.push(base.x);
            // A heap being dug keeps its size, and loses dirt instead.
            let digging = self.digs.contains_key(&g);
            let want = if act == Some(g) || digging && *bytes == 0 {
                (scale * gb[g].sqrt()).max((broom.1 * 2.3).min(step * 1.2))
            } else if *bytes == 0 {
                0.0
            } else {
                (scale * gb[g].sqrt()).max(16.0)
            };
            let width = ctx.animate_value_with_time(egui::Id::unique(("pile", g)), want, if still { 0.0 } else if digging { 0.35 } else { 0.7 });
            let area = egui::Rect::from_min_max(egui::pos2(base.x - step / 2.0, floor - width.max(30.0) * 0.78), egui::pos2(base.x + step / 2.0, floor + 58.0));
            let r = ui.interact(area, egui::Id::unique(("pile-click", g)), egui::Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}, {}", GROUPS[g], size(*bytes))));
            let lit = *bytes > 0 && (r.hovered() || r.has_focus());
            let color = scene::PILES[g];
            if self.sweeping == Some(g) && !still && width > 2.0 {
                self.digs.entry(g).or_insert_with(|| Dig::new(g, width / 2.0));
            }
            if let Some(d) = self.digs.get_mut(&g) {
                d.half = width / 2.0;
                let over = if self.sweeping == Some(g) {
                    let now = Instant::now();
                    let b = self.began.entry(g).or_insert((*bytes, *bytes, now));
                    if b.1 != *bytes {
                        (b.1, b.2) = (*bytes, now);
                    }
                    // Down to what's really been cleaned, plus an easing part of what's being cleaned now.
                    let real = *bytes as f32 / b.0.max(1) as f32;
                    let goal = real * (0.3 + 0.7 * (-b.2.elapsed().as_secs_f32() / 5.0).exp());
                    let (feet, tall) = broom;
                    let near = (feet.x - base.x).abs() < d.half + tall * 0.6;
                    d.step(&mut self.air, base, near.then_some((feet, tall, self.heading)), goal, color, None, t);
                    false
                } else {
                    // What couldn't be cleaned goes back to being a normal heap.
                    *bytes > 0 || d.finish(dt)
                };
                d.heap.draw(p, base, d.half, color, lit, &Top::Junk);
                if over {
                    self.digs.remove(&g);
                }
            } else {
                self.heaps[g].draw(p, base, width / 2.0, color, lit, &Top::Junk);
            }
            if !self.ready {
                continue;
            }
            let (ink, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
            p.text(base + egui::vec2(0.0, 14.0), egui::Align2::CENTER_TOP, scene::PILE_NAMES[g], egui::FontId::proportional(14.0), weak);
            let looking = g == 3 && self.loading.contains(&Load::Scan);
            let amount = if *bytes > 0 { size(*bytes) } else if looking { "Looking".into() } else { "Clean".into() };
            p.text(base + egui::vec2(0.0, 32.0), egui::Align2::CENTER_TOP, amount, egui::FontId::new(19.0, scene::display()), ink);
            if *bytes > 0 && r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.open_group = Some(g);
                self.tab = Tab::Clean;
            }
        }
        spots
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
        // Projects can turn up while the plan is open. They're offered, never slipped in.
        let more: Vec<Item> = targets::choose(&self.items, &plan.want, &plan.avoid).into_iter().filter(|i| !plan.items.iter().any(|p| p.name == i.name && p.group == i.group)).collect();
        if !more.is_empty() || self.loading.contains(&Load::Scan) {
            ui.horizontal(|ui| {
                if self.loading.contains(&Load::Scan) {
                    spinner(ui);
                    ui.weak("Still looking for old projects.");
                }
                if !more.is_empty() && ui.button(format!("Add {} more I just found", more.len())).clicked() {
                    plan.items.extend(more);
                }
            });
        }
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
        ui.label(format!("Files you tick go to the {BIN}, so you can get them back."));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let box_ = egui::TextEdit::singleline(&mut self.search).hint_text("Find a file or folder by name, or a type such as .iso").desired_width(ui.available_width() - 210.0).margin(egui::Margin::symmetric(10, 7));
            let r = ui.add(box_);
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.checkbox(&mut self.hidden_only, "Hidden only");
            let can = !self.loading.contains(&Load::Search) && (!self.search.trim().is_empty() || self.hidden_only);
            if ui.add_enabled(can, Button::new("Search")).clicked() || enter && can {
                self.find_named(&ctx);
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for t in review::TOOLS.into_iter().chain([Tool::Search]) {
                let count = self.files.get(&t).map(|f| f.1);
                if t == Tool::Search && count.is_none() && !self.loading.contains(&Load::Search) {
                    continue;
                }
                let label = count.map_or(tool_label(t).to_string(), |n| format!("{}  {n}", tool_label(t)));
                if ui.add(Button::new(label).selected(self.file_view == t)).clicked() {
                    self.file_view = t;
                }
            }
            if ui.add_enabled(!self.loading.contains(&Load::Files), Button::new("Look again")).clicked() {
                review::TOOLS.iter().for_each(|t| drop(self.files.remove(t)));
                self.load_files(&ctx);
            }
        });
        ui.add_space(8.0);
        let tool = self.file_view;
        let Some((mut files, total)) = self.files.remove(&tool) else {
            let what = if tool == Tool::Search { Load::Search } else { Load::Files };
            if self.loading.contains(&what) {
                ui.horizontal(|ui| {
                    spinner(ui);
                    ui.label(match tool {
                        Tool::Search => "Searching your drives. You can carry on using Broom.".to_string(),
                        _ => format!("Looking for {} in Pictures, Videos, Downloads, Desktop and Documents.", tool_label(tool).to_lowercase()),
                    });
                });
            }
            return;
        };
        if files.is_empty() {
            ui.label("Nothing found.");
            self.files.insert(tool, (files, total));
            return;
        }
        let (n, bytes) = files.iter().filter(|f| f.on).fold((0, 0), |a, f| (a.0 + 1, a.1 + f.bytes));
        let mut moving = false;
        ui.horizontal(|ui| {
            if tool == Tool::Duplicates && ui.add_enabled(idle, Button::new("Tick all copies")).clicked() {
                files.iter_mut().for_each(|f| f.on = !f.keep);
            }
            if ui.add_enabled(idle && n > 0, Button::new("Untick all")).clicked() {
                files.iter_mut().for_each(|f| f.on = false);
            }
            moving = primary(ui, idle && n > 0, &format!("Move {n} to the {BIN} ({})", size(bytes)));
        });
        if moving {
            self.sweeping = Some(GROUPS.len() - 1);
            self.spawn(&ctx, &format!("Moving files to the {BIN}"), move |send| {
                let (moved, bytes, left) = review::bin_ticked(&files);
                let mut text = format!("Moved {moved} to the {BIN}. Empty it to free {}.", size(bytes));
                if left > 0 {
                    text += &format!(" {left} were left alone because they changed or couldn't be moved.");
                }
                files.iter_mut().for_each(|f| f.on = false);
                review::prune(&mut files);
                send(Msg::Files(tool, files, total.saturating_sub(moved)));
                send(Msg::Said(text));
            });
            return;
        }
        if tool == Tool::Blurry {
            ui.weak("This is a guess. Dark, foggy or plain photos can look blurry, so check each one.");
        }
        if tool == Tool::Search {
            ui.weak("Installed programs and Windows' own files are left out. To remove an app, say \"uninstall\" and its name.");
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
        self.files.insert(tool, (files, total));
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
        row(ui, 52.0, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Show").on_hover_text("Open its folder").clicked() {
                    sys::show_in_explorer(&f.path);
                }
                unsure = ui.add_enabled(idle, Button::new("Quarantine")).on_hover_text("Not sure what this is? You can put it back later").clicked();
                ui.label(size(f.bytes));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add_enabled(idle && !f.keep, egui::Checkbox::without_text(&mut f.on));
                    let key = f.path.to_string_lossy().into_owned();
                    let photo = f.path.extension().is_some_and(|e| ["jpg", "jpeg", "png"].iter().any(|x| e.eq_ignore_ascii_case(x)));
                    let tex = if photo { self.picture(&key, || Need::Photo(f.path.clone())) } else { None };
                    if photo {
                        show_picture(ui, tex.as_ref(), 46.0, "");
                    }
                    two_lines(ui, &f.path.file_name().unwrap_or_default().to_string_lossy(), &format!("{}. {}", f.note, f.path.parent().map(|p| p.display().to_string()).unwrap_or_default()));
                });
            });
        });
        unsure
    }

    #[cfg(windows)]
    fn app_icon(&mut self, ui: &mut Ui, a: &AppInfo) {
        let tex = self.picture(&a.id(), || Need::App(Box::new(a.clone())));
        show_picture(ui, tex.as_ref(), 36.0, &a.name);
    }

    #[cfg(windows)]
    fn apps_tab(&mut self, ui: &mut Ui) {
        let (ctx, idle) = (ui.ctx().clone(), self.busy.is_none());
        let unused = self.apps.iter().filter(|a| a.unused()).count();
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.app_filter).hint_text("Find an app").desired_width(220.0).margin(egui::Margin::symmetric(10, 7)));
            for (only, label) in [(false, format!("All  {}", self.apps.len())), (true, format!("Unused  {unused}"))] {
                if ui.add(Button::new(label).selected(self.unused_only == only)).clicked() {
                    self.unused_only = only;
                }
            }
            ui.checkbox(&mut self.biggest_first, "Biggest first");
            if self.loading.contains(&Load::Apps) {
                spinner(ui).on_hover_text("Adding Microsoft Store apps");
            } else if ui.button("Refresh").clicked() {
                self.load_apps(&ctx);
            }
        });
        let mut together = false;
        let ticked = self.apps.iter().filter(|a| self.leaving.contains(&a.id())).count();
        if ticked > 0 {
            ui.horizontal(|ui| {
                together = primary(ui, idle, &format!("Uninstall {ticked} together"));
                if ui.button("Untick all").clicked() {
                    self.leaving.clear();
                }
            });
        }
        ui.weak(if self.unused_only { "Not opened for 6 months, going by Windows' own record. Apps started by another app, such as a game launcher, may be listed by mistake." } else { "Tick several to uninstall them together. You see everything that would go, including leftovers, before anything is removed." });
        ui.separator();
        let filter = self.app_filter.trim().to_lowercase();
        let mut shown: Vec<AppInfo> = self.apps.iter().filter(|a| (!self.unused_only || a.unused()) && (a.name.to_lowercase().contains(&filter) || a.publisher.to_lowercase().contains(&filter))).cloned().collect();
        if self.biggest_first {
            shown.sort_by_key(|a| std::cmp::Reverse(a.bytes));
        }
        if shown.is_empty() {
            ui.label(if self.apps.is_empty() { "Reading the list of apps." } else if self.unused_only { "No unused apps found." } else { "No app matches that." });
        }
        let mut leaving: Vec<AppInfo> = vec![];
        for a in &shown {
            row(ui, 50.0, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_enabled(idle && !a.locked, Button::new("Uninstall")).clicked() {
                        leaving = vec![a.clone()];
                    }
                    ui.label(if a.bytes > 0 { size(a.bytes) } else { "Size unknown".into() });
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let mut on = self.leaving.contains(&a.id());
                        if ui.add_enabled(idle && !a.locked, egui::Checkbox::without_text(&mut on)).changed() {
                            if on { self.leaving.insert(a.id()) } else { self.leaving.remove(&a.id()) };
                        }
                        self.app_icon(ui, a);
                        two_lines(ui, &a.name, &a.note());
                    });
                });
            });
        }
        if together {
            leaving = self.apps.iter().filter(|a| self.leaving.contains(&a.id())).cloned().collect();
        }
        if !leaving.is_empty() {
            let request = format!("uninstall {}", leaving.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(" and "));
            self.plan = None;
            self.choice = None;
            self.leaving.clear();
            self.trace(&ctx, leaving, &request);
        }
    }

    /// Asks which of several apps a request meant.
    #[cfg(windows)]
    fn choice_card(&mut self, ui: &mut Ui) {
        let Some(mut c) = self.choice.take() else { return };
        let idle = self.busy.is_none();
        ui.add_space(10.0);
        ui.heading("Which of these should go?");
        ui.weak("Next I'll show you everything that belongs to them. Nothing is removed yet.");
        ui.add_space(4.0);
        let (mut go, mut close) = (false, false);
        let n = c.apps.iter().filter(|a| a.1).count();
        ui.horizontal(|ui| {
            go = primary(ui, idle && n > 0, &format!("Continue with {n}"));
            close = ui.button("Cancel").clicked();
        });
        ui.separator();
        for (a, on) in &mut c.apps {
            row(ui, 50.0, |ui| {
                ui.add_enabled(idle && !a.locked, egui::Checkbox::without_text(on));
                self.app_icon(ui, a);
                two_lines(ui, &a.name, &a.note());
            });
        }
        if go {
            let picked: Vec<AppInfo> = c.apps.into_iter().filter(|a| a.1).map(|a| a.0).collect();
            let request = format!("uninstall {}", picked.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(" and "));
            self.trace(&ui.ctx().clone(), picked, &request);
        } else if !close {
            self.choice = Some(c);
        }
    }

    /// Everything an uninstall would remove, for approval.
    #[cfg(windows)]
    fn removal_card(&mut self, ui: &mut Ui) {
        let Some((mut plan, request)) = self.removal.take() else { return };
        let (ctx, idle, admin) = (ui.ctx().clone(), self.busy.is_none(), self.admin);
        let names = plan.apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
        ui.add_space(10.0);
        match (&plan.gone, plan.apps.is_empty()) {
            (Some(n), _) => ui.heading(format!("Here's what {n} left behind.")),
            (_, true) => ui.heading("That one has to stay."),
            _ if plan.direct => ui.heading(format!("Here's what I'd remove for {names}.")),
            _ => ui.heading(format!("Here's everything that goes with {names}.")),
        };
        ui.weak(if plan.parts.iter().any(|p| !p.on) { "Nothing is removed until you say so. I'm not sure about the unticked ones, so I left them out." } else { "Nothing is removed until you say so. Untick anything you want to keep." });
        for n in &plan.notes {
            ui.label(n);
        }
        ui.add_space(4.0);
        let (mut go, mut close) = (false, false);
        let any = !plan.apps.is_empty() || plan.parts.iter().any(|p| p.on && (admin || !p.admin));
        ui.horizontal(|ui| {
            let label = if plan.gone.is_some() { "Remove leftovers".to_string() } else { format!("Uninstall {}", if plan.apps.len() == 1 { names.clone() } else { format!("{} apps", plan.apps.len()) }) };
            go = primary(ui, idle && any, &label);
            close = ui.button("Cancel").clicked();
        });
        if !admin && plan.needs_admin() {
            ui.horizontal(|ui| {
                ui.label(if plan.apps.len() > 1 { "As administrator, Windows asks you once instead of for every app, and system parts can go too." } else { "Services and system folders need administrator access. Without it, those parts stay." });
                if ui.add_enabled(idle, Button::new("Restart as administrator")).clicked() && sys::relaunch_as_admin(&request) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        }
        let settings: Vec<PathBuf> = plan.settings(admin);
        if !settings.is_empty() {
            ui.checkbox(&mut self.zip_first, "Keep a zip of its settings in Documents").on_hover_text("Leaves out caches. Use it if you might install the app again");
        }
        ui.separator();
        for a in plan.apps.iter().filter(|_| !plan.direct) {
            row(ui, 50.0, |ui| {
                self.app_icon(ui, a);
                two_lines(ui, &a.name, "The app itself, using its own uninstaller");
            });
        }
        let mut last = "";
        for p in &mut plan.parts {
            if p.what.group() != last {
                last = p.what.group();
                ui.add_space(8.0);
                ui.heading(last);
            }
            row(ui, 28.0, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if p.admin && !admin {
                        ui.weak("Needs admin");
                    } else if p.bytes > 0 {
                        ui.label(size(p.bytes));
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let allowed = admin || !p.admin;
                        let mut on = p.on && allowed;
                        if ui.add_enabled(idle && allowed, egui::Checkbox::without_text(&mut on)).changed() {
                            p.on = on;
                        }
                        ui.add(egui::Label::new(p.what.label()).truncate()).on_hover_text(p.what.label());
                    });
                });
            });
        }
        if go {
            let name = quarantine::tidy(plan.gone.as_deref().unwrap_or(&names));
            let zip = config::home().join("Documents").join("Broom saved configs").join(format!("{name} {}.zip", quarantine::today()));
            let zip = (self.zip_first && !settings.is_empty()).then_some((settings, zip));
            self.start_stage(plan, zip, &ctx);
        } else if !close {
            self.removal = Some((plan, request));
        }
    }

    #[cfg(windows)]
    fn debloat_tab(&mut self, ui: &mut Ui) {
        let (ctx, idle) = (ui.ctx().clone(), self.busy.is_none());
        ui.label("Preinstalled extras you can remove for your account. The Store, Edge and anything Windows needs are never listed. You can reinstall most of these from the Microsoft Store, but their data on this PC is deleted.");
        ui.add_space(4.0);
        let picked: Vec<(&'static str, String)> = self.extras.iter().filter(|e| e.on).map(|e| (e.name, e.app.id())).collect();
        let mut extras = std::mem::take(&mut self.extras);
        ui.horizontal(|ui| {
            if extras.is_empty() {
                if self.loading.contains(&Load::Apps) {
                    spinner(ui);
                    ui.label("Checking this PC.");
                } else {
                    ui.label("None of the usual extras are installed.");
                }
                return;
            }
            let all = extras.iter().all(|e| e.on);
            if ui.add_enabled(idle, Button::new(if all { "Untick all" } else { "Tick all" })).clicked() {
                extras.iter_mut().for_each(|e| e.on = !all);
            }
            if primary(ui, idle && !picked.is_empty(), &format!("Remove {}", picked.len())) {
                self.sweeping = Some(1);
                self.spawn(&ctx, "Removing apps", move |send| {
                    let mut failed = vec![];
                    for (name, full) in &picked {
                        send(Msg::Step(format!("Removing {name}"), Some(1)));
                        if !apps::remove_package(full) {
                            failed.push(*name);
                        }
                    }
                    let (all, extras) = apps::all();
                    send(Msg::Apps(all));
                    send(Msg::Extras(extras));
                    send(Msg::Said(match failed.len() {
                        0 => format!("Removed {}.", picked.iter().map(|p| p.0).collect::<Vec<_>>().join(", ")),
                        _ => format!("Windows wouldn't remove {}.", failed.join(", ")),
                    }));
                });
            }
        });
        ui.separator();
        for e in &mut extras {
            row(ui, 50.0, |ui| {
                ui.add_enabled(idle, egui::Checkbox::without_text(&mut e.on));
                self.app_icon(ui, &e.app);
                two_lines(ui, e.name, e.note);
            });
        }
        self.extras = extras;
    }

    fn commands_tab(&mut self, ui: &mut Ui) {
        ui.label("Use your own words, in short commands or full sentences, and in many languages. Pick one to try it. You can change it before you send it.");
        for (title, list) in examples::EXAMPLES {
            if cfg!(not(windows)) && ["Uninstall an app", "Leftovers and ghost folders", "Apps on this PC"].contains(&title) {
                continue;
            }
            ui.add_space(10.0);
            ui.heading(title);
            ui.add_space(2.0);
            list.iter().for_each(|e| scene::fonts_for(ui.ctx(), &mut self.fonts, e));
            ui.horizontal_wrapped(|ui| {
                for e in list {
                    if ui.button(*e).clicked() {
                        #[cfg(windows)]
                        self.close_stage();
                        self.request = e.to_string();
                        self.result.clear();
                        self.tab = Tab::Home;
                    }
                }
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
        if self.loading.contains(&Load::Scan) {
            ui.horizontal(|ui| {
                spinner(ui);
                ui.weak(if self.ready { "Still looking for old projects. You can clean what's here now." } else { "Measuring. Nothing is deleted yet." });
            });
        } else if self.items.is_empty() {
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
        if self.loading.contains(&Load::Space) {
            ui.horizontal(|ui| {
                spinner(ui);
                ui.label("Checking every folder. This can take a few minutes, and you can carry on using Broom.");
            });
        } else if ui.button("Look again").clicked() {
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
        ui.horizontal(|ui| {
            if let Some(r) = self.update.clone() {
                ui.label(format!("Version {} is ready.", r.version));
                if primary(ui, self.busy.is_none(), &format!("Update now ({})", size(r.bytes))) {
                    self.install_update(&ui.ctx().clone());
                }
            } else if ui.add_enabled(!self.loading.contains(&Load::Update), Button::new("Check for updates")).clicked() {
                self.check_update(&ui.ctx().clone(), true);
            }
            if ui.checkbox(&mut self.settings.check_updates, "Check once a day").on_hover_text("Asks GitHub for the newest version number. Nothing about you or this PC is sent").changed() {
                self.settings.save();
            }
        });
        ui.add_space(8.0);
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
        #[cfg(windows)]
        {
            ui.add_space(8.0);
            ui.label("When Broom removes registry entries, it saves them first. Open a saved file to put them back.");
            if ui.add_enabled(uninstall::backups().is_dir(), Button::new("Open saved registry entries")).clicked() {
                sys::open(&uninstall::backups().display().to_string());
            }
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
    (Tab::Commands, "Commands"),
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
            if let Some(v) = self.update.as_ref().map(|r| r.version.clone()) {
                ui.add_space(10.0);
                ui.scope(|ui| {
                    ui.visuals_mut().override_text_color = None;
                    if primary(ui, self.busy.is_none(), &format!("Update to {v}")) {
                        self.install_update(&ui.ctx().clone());
                    }
                });
            }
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
                    if ui.add_enabled(idle && !self.loading.contains(&Load::Scan), Button::new("Rescan")).clicked() {
                        self.result.clear();
                        self.scan(&ctx, true);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| self.status(ui));
                });
            } else if self.staging() && self.tab != Tab::Home {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(if self.busy.is_some() { "Show progress" } else { "Show result" }).clicked() {
                        self.tab = Tab::Home;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| self.status(ui));
                });
            } else {
                self.status(ui);
            }
        });
    }

    /// Whether an uninstall is on screen, running or just ended.
    fn staging(&self) -> bool {
        #[cfg(windows)]
        return self.stage.is_some();
        #[cfg(not(windows))]
        false
    }

    fn status(&self, ui: &mut Ui) {
        match &self.busy {
            Some(b) => ui.add(egui::Label::new(b).truncate()),
            None => ui.add(egui::Label::new(&self.result).wrap()),
        };
    }
}

fn spinner(ui: &mut Ui) -> egui::Response {
    let ink = ui.visuals().text_color();
    ui.add(egui::Spinner::new().size(16.0).color(ink))
}

/// One row of a long list. Rows off screen only take up space, so long lists stay smooth on slow computers.
fn row(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui)) {
    let (area, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    if ui.is_rect_visible(area) {
        ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(Layout::left_to_right(Align::Center)), add);
    }
}

fn two_lines(ui: &mut Ui, first: &str, second: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let tall = ui.available_height();
        let lines = if second.is_empty() { 20.0 } else { 37.0 };
        ui.add_space(((tall - lines) / 2.0).max(0.0));
        ui.add(egui::Label::new(first).truncate());
        if !second.is_empty() {
            ui.add(egui::Label::new(RichText::new(second).small().weak()).truncate());
        }
    });
}

/// A picture in a square slot, or the first letter of `name` until there is one.
fn show_picture(ui: &mut Ui, tex: Option<&egui::TextureHandle>, side: f32, name: &str) {
    let (slot, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    if let Some(t) = tex {
        let fit = t.resolution_vec2() * (side / t.resolution_vec2().max_elem());
        ui.painter().image(t.id(), egui::Rect::from_center_size(slot.center(), fit), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
    } else if let Some(c) = name.chars().find(|c| c.is_alphanumeric()) {
        ui.painter().rect_filled(slot, 8.0, scene::WALL_LIT);
        ui.painter().text(slot.center(), egui::Align2::CENTER_CENTER, c.to_uppercase(), egui::FontId::new(side * 0.5, scene::display()), Color32::WHITE);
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
                .hint_text("What shall we clean or uninstall?")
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

impl App {
    /// Goes back to a request that came in before Broom had finished looking around.
    fn answer(&mut self, ctx: &egui::Context) {
        if let Some(text) = self.waiting.take() {
            self.ask(ctx, &text);
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Done => {
                    (self.busy, self.sweeping) = (None, None);
                    #[cfg(windows)]
                    if let Some(s) = &mut self.stage {
                        s.cut_short(&self.result);
                    }
                }
                Msg::Loaded(what) => {
                    self.loading.remove(&what);
                    self.loaded.insert(what);
                    // A hard drive only reads personal files once the Files page is opened.
                    if what == Load::Scan && !sys::spins() && self.fresh(Load::Files) {
                        self.load_files(ctx);
                    }
                    if matches!(what, Load::Apps | Load::Scan) {
                        self.answer(ctx);
                    }
                }
                Msg::Found(i) => {
                    if !self.items.iter().any(|o| o.name == i.name && o.group == i.group) {
                        self.items.push(i);
                        targets::sort(&mut self.items);
                    }
                }
                Msg::Ready => {
                    self.ready = true;
                    self.answer(ctx);
                }
                Msg::Step(s, group) => {
                    self.busy = Some(s);
                    self.sweeping = group.or(self.sweeping);
                }
                Msg::Swept(name, group) => self.items.retain(|i| i.name != name || i.group != group),
                Msg::Files(t, f, total) => drop(self.files.insert(t, (f, total))),
                Msg::Said(s) => self.result = s,
                Msg::Weekly(on) => self.weekly = on,
                Msg::Picture(key, p) => {
                    #[cfg(windows)]
                    if let Some(c) = p.as_ref().and_then(|p| scene::wall_from(&p.2)) {
                        self.tints.insert(key.clone(), c);
                    }
                    let tex = p.map(|(w, h, px)| ctx.load_texture("picture", egui::ColorImage::from_rgba_unmultiplied([w, h], &px), egui::TextureOptions::LINEAR));
                    self.pictures.insert(key, tex);
                }
                Msg::Update(found, asked) => {
                    if found.is_ok() {
                        update::checked();
                    }
                    match found {
                        Ok(Some(r)) => {
                            if asked {
                                self.tab = Tab::About;
                                self.result = format!("Broom {} is ready to install.", r.version);
                            }
                            self.update = Some(r);
                        }
                        Ok(None) if asked => self.result = "You have the latest version of Broom.".into(),
                        Err(why) if asked => self.result = why,
                        _ => {}
                    }
                }
                Msg::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Msg::Cleaned(text, freed, names, left) => {
                    self.result = text;
                    self.cheer = (freed > 0).then(|| (Instant::now(), freed));
                    self.items.retain(|i| !names.iter().any(|(n, g)| *n == i.name && *g == i.group));
                    self.items.extend(left);
                    targets::sort(&mut self.items);
                }
                Msg::Space(s) => self.space = Some(s),
                Msg::Ram(b) => {
                    self.result = if b >= 50 << 20 { format!("Freed {} of RAM.", size(b)) } else { "RAM was already about as free as it gets.".into() };
                }
                #[cfg(windows)]
                Msg::Apps(mut list) => {
                    // Keep sizes already worked out.
                    for a in list.iter_mut().filter(|a| a.bytes == 0) {
                        a.bytes = self.apps.iter().find(|o| o.id() == a.id()).map_or(0, |o| o.bytes);
                    }
                    list.iter().for_each(|a| scene::fonts_for(ctx, &mut self.fonts, &a.name));
                    self.known = list.iter().map(AppInfo::known).collect();
                    self.apps = list;
                }
                #[cfg(windows)]
                Msg::AppSize(id, bytes) => {
                    if let Some(a) = self.apps.iter_mut().find(|a| a.id() == id) {
                        a.bytes = bytes;
                    }
                }
                #[cfg(windows)]
                Msg::Extras(e) => self.extras = e,
                #[cfg(windows)]
                Msg::Traced(plan, request) => {
                    self.tab = Tab::Home;
                    match &plan.gone {
                        Some(n) if plan.is_empty() => self.result = format!("{n} isn't installed, and I found nothing it left behind."),
                        _ => self.removal = Some((plan, request)),
                    }
                }
                #[cfg(windows)]
                Msg::Stage(step) => {
                    if let Some(s) = &mut self.stage {
                        s.step(step);
                        self.busy = Some(s.status());
                    }
                }
                #[cfg(windows)]
                Msg::Removed(done, freed) => {
                    self.result.clone_from(&done.text);
                    if let Some(s) = &mut self.stage {
                        s.end(done, freed);
                    }
                    self.load_apps(ctx);
                }
            }
        }
        self.fill_tab(ctx);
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
        // The uninstall screen says all this itself.
        let talking = (self.busy.is_some() || !self.result.is_empty()) && !(self.staging() && self.tab == Tab::Home);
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
                let feet = egui::pos2(r.right() - 76.0, r.bottom() - 2.0);
                let mood = if let Mood::Sweeping(_) = self.mood() { Mood::Sweeping(-1.0) } else { self.mood() };
                if let (Mood::Sweeping(way), false) = (mood, self.character.still) {
                    scene::sweep(p, feet, 66.0, way, ctx.input(|i| i.time) as f32);
                }
                self.character.draw(p, feet, 66.0, mood, scene::WALL);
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
                        Tab::Commands => self.commands_tab(ui),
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
    fn apps_named_in_full_need_no_choosing() {
        assert_eq!(named_in_full("uninstall VLC media player and Git", &["Git", "VLC media player"]), [true, true]);
        assert_eq!(named_in_full("remove visual studio code", &["Visual Studio", "Visual Studio Code"]), [false, true]);
        assert_eq!(named_in_full("remove everything google", &["Google Chrome", "Google Drive"]), [false, false]);
    }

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
