//! Everything Broom knows how to clean.
use crate::disk::{self, Rule, Stats};
use crate::command::Topic;
use crate::config::Settings;
use crate::projects::{self, Build, Kind};
use crate::sys;
use rayon::prelude::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const GROUPS: [&str; 5] = ["Windows", "Browsers and apps", "Developer caches", "Your projects", "Check before deleting"];
const WIN: usize = 0;
const APPS: usize = 1;
const DEV: usize = 2;
const PROJECTS: usize = 3;
const CHECK: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Special {
    None,
    RecycleBin,
    /// Windows' own Disk Cleanup. Its size isn't known until it runs.
    DiskCleanup,
    /// The previous version of Windows. Measured by us, removed by Disk Cleanup.
    OldWindows,
    /// Tools that clean up after themselves better than deleting their folders would.
    Commands(&'static [&'static [&'static str]]),
}

const DOCKER: Special = Special::Commands(&[&["docker", "image", "prune", "-f"], &["docker", "builder", "prune", "-f"]]);
const PNPM: Special = Special::Commands(if cfg!(windows) { &[&["cmd", "/c", "pnpm", "store", "prune"]] } else { &[&["pnpm", "store", "prune"]] });

fn runs(c: &[&str]) -> bool {
    sys::hidden(c[0]).args(&c[1..]).output().is_ok_and(|o| o.status.success())
}

#[derive(Clone, Debug)]
pub struct Item {
    pub group: usize,
    pub name: String,
    pub note: String,
    pub paths: Vec<PathBuf>,
    pub rule: Rule,
    /// Skipped while any of these is running.
    pub busy: Vec<&'static str>,
    pub admin: bool,
    pub special: Special,
    pub topics: Vec<Topic>,
    /// Set for project build folders, whose installers are saved before deleting.
    pub build: Option<Build>,
    pub on: bool,
    /// `on` before the user changed anything.
    on_by_default: bool,
    /// Shown, but never ticked for the user: recent projects and packages that may not come back the same.
    pub hold: bool,
    pub stats: Stats,
}

fn item(group: usize, name: &str, note: &str, paths: Vec<PathBuf>) -> Item {
    Item {
        group,
        name: name.into(),
        note: note.into(),
        paths,
        rule: Rule::default(),
        busy: vec![],
        admin: false,
        special: Special::None,
        topics: vec![],
        build: None,
        on: group != CHECK,
        on_by_default: false,
        hold: false,
        stats: Stats::default(),
    }
}

impl Item {
    fn rule(mut self, r: Rule) -> Self {
        self.rule = r;
        self
    }
    fn busy(mut self, b: &[&'static str]) -> Self {
        self.busy = b.to_vec();
        self
    }
    fn about(mut self, t: Topic) -> Self {
        self.topics.push(t);
        self
    }
    #[cfg(windows)]
    fn admin(mut self) -> Self {
        self.admin = true;
        self
    }
    fn off(mut self) -> Self {
        self.on = false;
        self
    }
    /// Left out of the weekly clean: things to reinstall, and Disk Cleanup, which opens its own window.
    pub fn needs_attention(&self) -> bool {
        self.special == Special::DiskCleanup || self.needs_reinstall()
    }
    fn needs_reinstall(&self) -> bool {
        self.build.as_ref().is_some_and(|b| matches!(b.kind, Kind::NodeModules | Kind::Venv))
    }
    fn is_rust_build(&self) -> bool {
        self.build.as_ref().is_some_and(|b| b.kind == Kind::Rust)
    }
    /// Broad on purpose: used to protect things the user said to keep.
    fn is_about(&self, t: &Topic) -> bool {
        match t {
            Topic::Full => true,
            Topic::Dev => self.group == DEV || self.group == PROJECTS,
            Topic::System => self.group == WIN,
            Topic::Apps => self.group == APPS,
            Topic::Web => self.topics.contains(t) || self.topics.contains(&Topic::NodeModules),
            Topic::Named(n) => self.topics.contains(t) || self.group == APPS && self.name.to_lowercase().replace(' ', "").contains(n),
            _ => self.topics.contains(t),
        }
    }
    /// Narrow on purpose: broad requests only pick what's safe by default, plus every Rust build.
    fn wanted(&self, t: &Topic) -> bool {
        match t {
            Topic::Full | Topic::Dev => self.is_about(t) && (self.on_by_default || self.is_rust_build()),
            Topic::System | Topic::Apps => self.is_about(t) && self.on_by_default,
            Topic::Web => self.topics.contains(t),
            _ => self.is_about(t),
        }
    }
    pub fn blocker(&self, running: &HashSet<String>) -> Option<&'static str> {
        self.busy.iter().copied().find(|b| {
            let b = b.to_lowercase();
            running.contains(&b) || cfg!(not(windows)) && running.contains(b.trim_end_matches(".exe"))
        })
    }
    fn measure(&mut self) {
        self.stats = if self.special == Special::RecycleBin { sys::recycle_bin() } else { self.each(disk::measure) };
    }
    pub fn clean(&self) -> Stats {
        if let Special::Commands(list) = self.special {
            return Stats { skipped: list.iter().filter(|c| !runs(c)).count() as u64, ..Default::default() };
        }
        if self.special == Special::DiskCleanup {
            return Stats { skipped: !sys::disk_cleanup() as u64, ..Default::default() };
        }
        if self.special == Special::OldWindows {
            let gone = sys::remove_old_windows() && !self.paths.iter().any(|p| p.exists());
            return if gone { self.stats } else { Stats { skipped: self.stats.files.max(1), ..Default::default() } };
        }
        if self.special == Special::RecycleBin {
            let s = sys::recycle_bin();
            return if sys::empty_recycle_bin() { s } else { Stats { skipped: s.files, ..Default::default() } };
        }
        self.clean_into(&projects::saved_folder())
    }
    fn clean_into(&self, saved: &Path) -> Stats {
        if let Some(b) = &self.build {
            if projects::save(b, saved).is_err() {
                return Stats { skipped: self.stats.files.max(1), ..Default::default() };
            }
        }
        let s = self.each(disk::clean);
        if self.build.is_some() {
            // Cargo only marks a target folder as its own when it creates it, so remove the empty one.
            self.paths.iter().for_each(|p| drop(std::fs::remove_dir(p)));
        }
        s
    }
    fn each(&self, f: fn(&Path, &Rule) -> Stats) -> Stats {
        self.paths.par_iter().map(|p| f(p, &self.rule)).reduce(Stats::default, |a, b| a + b)
    }
}

/// Picks and ticks the items a request asked for.
pub fn choose(items: &[Item], want: &[Topic], avoid: &[Topic]) -> Vec<Item> {
    let mut out: Vec<Item> = items
        .iter()
        .filter(|i| want.iter().any(|t| i.wanted(t)) && !avoid.iter().any(|t| i.is_about(t)))
        .cloned()
        .collect();
    out.iter_mut().for_each(|i| i.on = !i.hold);
    out
}

impl Item {
    /// Whether there's anything here to clean.
    fn worth_showing(&self) -> bool {
        (self.build.is_none() || self.stats.bytes >= 1 << 20)
            && (self.stats.bytes > 0 || matches!(self.special, Special::DiskCleanup | Special::Commands(_)) || self.admin && !sys::is_admin() && self.paths.iter().any(|p| p.exists()))
    }
}

/// Measures items again after a clean, and returns the ones that still have something in them.
pub fn remeasure(items: Vec<Item>) -> Vec<Item> {
    items
        .into_par_iter()
        .filter_map(|mut i| {
            i.measure();
            i.worth_showing().then_some(i)
        })
        .collect()
}

pub fn sort(items: &mut [Item]) {
    items.sort_by(|a, b| a.group.cmp(&b.group).then(b.stats.bytes.cmp(&a.stats.bytes)));
}

/// Hands over each item as soon as it's measured. `ready` is called once everything except old projects and
/// developer tools has been.
/// Finding projects means reading most of the drive. A hard drive needs minutes for that, so there the last search is reused
/// for a day unless `fresh` is set.
pub fn scan(fresh: bool, found: &(dyn Fn(Item) + Sync), ready: &dyn Fn()) {
    let deliver = |mut i: Item| {
        i.on_by_default = i.on;
        i.measure();
        if i.worth_showing() {
            found(i);
        }
    };
    known().into_par_iter().for_each(deliver);
    ready();
    std::thread::scope(|s| {
        // Asking Docker and pnpm whether they're here can take seconds, so nothing waits for them.
        s.spawn(|| tools().into_iter().for_each(deliver));
        scan_projects(fresh, &deliver);
    });
}

fn scan_projects(fresh: bool, deliver: &(dyn Fn(Item) + Sync)) {
    let days = Settings::load().stale_days;
    let _turn = disk::turn();
    let (saved, age) = saved_projects();
    let known: Vec<Build> = saved.par_iter().flat_map(|d| projects::find(d, 0)).collect();
    if sys::spins() && !fresh && age < Duration::from_secs(86400) {
        from_builds(known, days, deliver);
        return;
    }
    // The ones found last time come first, then a full look for new ones.
    let caches: HashSet<PathBuf> = known.iter().filter(|b| b.kind == Kind::PyCache).map(|b| b.dir.clone()).collect();
    let mut seen: HashSet<PathBuf> = known.iter().filter(|b| b.kind != Kind::PyCache).map(|b| b.dir.clone()).collect();
    from_builds(known.into_iter().filter(|b| b.kind != Kind::PyCache).collect(), days, deliver);
    let all: Vec<Build> = sys::search_roots().par_iter().flat_map(|d| projects::find(d, 10)).collect();
    from_builds(all.iter().filter(|b| !seen.contains(&b.dir)).cloned().collect(), days, deliver);
    seen.extend(caches);
    seen.extend(all.into_iter().map(|b| b.dir));
    let list: Vec<String> = seen.iter().filter(|d| d.is_dir()).map(|d| d.to_string_lossy().into_owned()).collect();
    crate::config::write("projects.txt", &list.join("\n"));
}

/// Build folders from the last full search, and how long ago that was.
fn saved_projects() -> (Vec<PathBuf>, Duration) {
    let f = crate::config::data_file("projects.txt");
    let age = std::fs::metadata(&f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    let list = std::fs::read_to_string(&f).unwrap_or_default().lines().map(PathBuf::from).filter(|p| p.is_absolute()).collect();
    (list, age.unwrap_or(Duration::MAX))
}

/// The whole scan in one go, for the command line and the weekly clean.
pub fn scan_all() -> Vec<Item> {
    let out = std::sync::Mutex::new(vec![]);
    scan(true, &|i| out.lock().unwrap_or_else(|e| e.into_inner()).push(i), &|| {});
    let mut out = out.into_inner().unwrap_or_else(|e| e.into_inner());
    sort(&mut out);
    out
}

#[cfg(windows)]
fn known() -> Vec<Item> {
    let dir = |v: &str| std::env::var_os(v).map(PathBuf::from).filter(|p| p.is_absolute());
    let (Some(home), Some(local), Some(roaming), Some(win), Some(data)) =
        (dir("USERPROFILE"), dir("LOCALAPPDATA"), dir("APPDATA"), dir("SystemRoot"), dir("ProgramData"))
    else {
        return vec![];
    };
    let l = |p: &str| local.join(p);
    let h = |p: &str| home.join(p);
    let days = |d: u64| Rule::older_than_hours(d * 24);

    let mut v = vec![
        item(WIN, "Your temporary files", "Older than 1 day (%temp%)", vec![l("Temp")]).rule(days(1)).about(Topic::Temp),
        item(WIN, "Windows temporary files", "Older than 1 day", vec![win.join("Temp")]).rule(days(1)).about(Topic::Temp).admin(),
        item(WIN, "Windows Update downloads", "Older than 7 days. Windows downloads again if needed", vec![win.join("SoftwareDistribution/Download")])
            .rule(days(7))
            .busy(&["TiWorker.exe"])
            .admin(),
        item(WIN, "Shared update cache", "Delivery Optimization files", vec![win.join("ServiceProfiles/NetworkService/AppData/Local/Microsoft/Windows/DeliveryOptimization/Cache")]).admin(),
        item(WIN, "Error reports", "Reports Windows saved after crashes", vec![l("Microsoft/Windows/WER/ReportArchive"), l("Microsoft/Windows/WER/ReportQueue")]),
        item(WIN, "System error reports", "Reports for all users", vec![data.join("Microsoft/Windows/WER/ReportArchive"), data.join("Microsoft/Windows/WER/ReportQueue")]).admin(),
        item(WIN, "App crash dumps", "Only useful for debugging a crash", vec![l("CrashDumps")]).about(Topic::Crashes),
        item(WIN, "System crash dumps", "Keep if you're investigating blue screens", vec![win.join("Minidump"), win.join("LiveKernelReports"), win.join("MEMORY.DMP")]).admin().about(Topic::Crashes),
        item(WIN, "Graphics shader cache", "Games may stutter briefly while it rebuilds", vec![l("D3DSCache"), l("NVIDIA/DXCache"), l("NVIDIA/GLCache"), l("AMD/DxCache"), l("AMD/DxcCache")]),
        item(WIN, "Thumbnails and icons", "Rebuilt as you browse folders", vec![l("Microsoft/Windows/Explorer")])
            .rule(Rule { prefixes: vec!["thumbcache_", "iconcache_"], ..Default::default() }),
        item(WIN, "Windows web cache", "Used by older apps", vec![l("Microsoft/Windows/INetCache")]),
        // Developer caches
        item(DEV, "Gradle", "Downloads again on the next build", vec![h(".gradle/caches")]).busy(&["java.exe", "javaw.exe", "studio64.exe"]).about(Topic::Gradle),
        item(DEV, "npm", "", vec![l("npm-cache/_cacache"), l("npm-cache/_logs")]).about(Topic::Web),
        item(DEV, "Yarn", "", vec![l("Yarn/Cache")]).about(Topic::Web),
        item(DEV, "pip", "", vec![l("pip/cache")]).about(Topic::Python),
        item(DEV, "uv", "", vec![l("uv/cache")]).busy(&["uv.exe", "uvx.exe"]).about(Topic::Python),
        item(DEV, "NuGet downloads", "", vec![l("NuGet/v3-cache")]).about(Topic::Dotnet),
        item(DEV, "Electron downloads", "", vec![l("electron/Cache"), l("electron-builder/Cache")]).about(Topic::Electron),
        item(DEV, "Go build cache", "", vec![l("go-build")]).busy(&["go.exe"]).about(Topic::Go),
        item(DEV, "Cargo downloads", "Rust packages. Needs internet for the next build", vec![h(".cargo/registry/cache"), h(".cargo/registry/src"), h(".cargo/git/checkouts")])
            .busy(&["cargo.exe", "rustc.exe"])
            .about(Topic::Rust)
            .off(),
        // Opt-in only
        item(CHECK, "Nuvio saved videos", "Films and episodes. You'd have to stream them again", vec![l("Nuvio/Cache/nuvio-engine/payload")]).busy(&["Nuvio.exe"]).about(Topic::Named("nuvio")),
        item(CHECK, "Puppeteer browsers", "Browser scripts stop working until reinstalled", vec![h(".cache/puppeteer")]).about(Topic::Playwright),
        item(DEV, "Android build cache", "", vec![h(".android/cache"), h(".android/build-cache")]).busy(&["studio64.exe", "java.exe"]).about(Topic::Gradle),
        item(CHECK, "Hugging Face models", "Large AI model downloads", vec![h(".cache/huggingface/hub")]).about(Topic::AiModels),
        item(CHECK, "Playwright browsers", "Browser tests stop working until reinstalled", vec![l("ms-playwright")]).about(Topic::Playwright),
        item(CHECK, "NuGet packages", ".NET projects restore them on the next build", vec![h(".nuget/packages")]).busy(&["dotnet.exe", "devenv.exe", "MSBuild.exe"]).about(Topic::Dotnet),
    ];
    let mut bin = item(CHECK, "Recycle Bin", "Gone for good once emptied", vec![]);
    bin.special = Special::RecycleBin;
    v.push(bin.about(Topic::RecycleBin));
    let mut cleanup = item(WIN, "Windows Disk Cleanup", "Old updates and system leftovers, removed by Windows itself. Can take several minutes", vec![win.join("System32")]).admin();
    cleanup.special = Special::DiskCleanup;
    v.push(cleanup);
    if let Some(entries) = win.parent().and_then(|root| std::fs::read_dir(root.join("Windows.old")).ok()) {
        let mut old = item(CHECK, "Old Windows version", "You won't be able to go back to it. Your previous files in Windows.old go too", entries.flatten().map(|e| e.path()).collect()).admin();
        old.special = Special::OldWindows;
        v.push(old.about(Topic::OldWindows));
    }

    for (name, path, exe) in [
        ("Chrome", "Google/Chrome/User Data", "chrome.exe"),
        ("Edge", "Microsoft/Edge/User Data", "msedge.exe"),
        ("Brave", "BraveSoftware/Brave-Browser/User Data", "brave.exe"),
    ] {
        v.push(item(APPS, name, "Cached pages only. Keeps passwords, history and sign-ins", chromium(&l(path))).busy(&[exe]).about(Topic::Browsers));
    }
    let firefox = disk::children(&l("Mozilla/Firefox/Profiles")).into_iter().map(|(p, _)| p.join("cache2")).collect();
    v.push(item(APPS, "Firefox", "Cached pages only. Keeps passwords, history and sign-ins", firefox).busy(&["firefox.exe"]).about(Topic::Browsers));
    for (name, folder, exe) in [
        ("Discord", "discord", "Discord.exe"),
        ("VS Code", "Code", "Code.exe"),
        ("Cursor", "Cursor", "Cursor.exe"),
        ("Antigravity", "Antigravity", "Antigravity.exe"),
        ("Slack", "Slack", "slack.exe"),
        ("Figma", "Figma", "Figma.exe"),
        ("GitHub Desktop", "GitHub Desktop", "GitHubDesktop.exe"),
        ("Notion", "Notion", "Notion.exe"),
        ("Postman", "Postman", "Postman.exe"),
    ] {
        let paths = ["Cache", "Code Cache", "GPUCache", "DawnGraphiteCache", "DawnWebGPUCache", "CachedData", "CachedExtensionVSIXs"]
            .map(|c| roaming.join(folder).join(c));
        v.push(item(APPS, name, "Cache only. Keeps settings and sign-ins", paths.to_vec()).busy(&[exe]));
    }
    v
}

/// Linux and macOS: only folders inside the user's home, plus old temporary files.
#[cfg(not(windows))]
fn known() -> Vec<Item> {
    let mac = cfg!(target_os = "macos");
    let home = crate::config::home();
    if !home.is_absolute() {
        return vec![];
    }
    let cache = home.join(if mac { "Library/Caches" } else { ".cache" });
    let config = home.join(if mac { "Library/Application Support" } else { ".config" });
    let h = |p: &str| home.join(p);
    let c = |p: &str| cache.join(p);
    let mut v = vec![
        item(WIN, "Temporary files", "Older than 7 days", if mac { vec![std::env::temp_dir()] } else { vec!["/tmp".into(), "/var/tmp".into()] })
            .rule(Rule::older_than_hours(7 * 24))
            .about(Topic::Temp),
        item(WIN, "Thumbnails", "Rebuilt as you browse folders", vec![c("thumbnails")]),
        item(WIN, "Crash reports", "Only useful for debugging a crash", vec![h("Library/Logs/DiagnosticReports")]).about(Topic::Crashes),
        item(DEV, "Gradle", "Downloads again on the next build", vec![h(".gradle/caches")]).busy(&["java"]).about(Topic::Gradle),
        item(DEV, "npm", "", vec![h(".npm/_cacache"), h(".npm/_logs")]).about(Topic::Web),
        item(DEV, "Yarn", "", vec![c("yarn"), c("Yarn")]).about(Topic::Web),
        item(DEV, "pip", "", vec![c("pip")]).about(Topic::Python),
        item(DEV, "uv", "", vec![h(".cache/uv")]).busy(&["uv", "uvx"]).about(Topic::Python),
        item(DEV, "Electron downloads", "", vec![c("electron"), c("electron-builder")]).about(Topic::Electron),
        item(DEV, "Go build cache", "", vec![c("go-build")]).busy(&["go"]).about(Topic::Go),
        item(DEV, "Homebrew downloads", "", vec![c("Homebrew")]).busy(&["brew"]),
        item(DEV, "Xcode build data", "Next build is slower", vec![h("Library/Developer/Xcode/DerivedData")]).busy(&["Xcode", "xcodebuild"]),
        item(DEV, "Cargo downloads", "Rust packages. Needs internet for the next build", vec![h(".cargo/registry/cache"), h(".cargo/registry/src"), h(".cargo/git/checkouts")])
            .busy(&["cargo", "rustc"])
            .about(Topic::Rust)
            .off(),
        item(CHECK, "Puppeteer browsers", "Browser scripts stop working until reinstalled", vec![h(".cache/puppeteer")]).about(Topic::Playwright),
        item(DEV, "Android build cache", "", vec![h(".android/cache"), h(".android/build-cache")]).busy(&["studio64.exe", "java.exe"]).about(Topic::Gradle),
        item(CHECK, "Hugging Face models", "Large AI model downloads", vec![h(".cache/huggingface/hub")]).about(Topic::AiModels),
        item(CHECK, "Playwright browsers", "Browser tests stop working until reinstalled", vec![c("ms-playwright")]).about(Topic::Playwright),
        item(CHECK, "NuGet packages", ".NET projects restore them on the next build", vec![h(".nuget/packages")]).busy(&["dotnet"]).about(Topic::Dotnet),
    ];
    if !mac {
        v.push(item(CHECK, "Trash", "Gone for good once emptied", vec![h(".local/share/Trash/files"), h(".local/share/Trash/info")]).about(Topic::RecycleBin));
    }
    let keep = "Cached pages only. Keeps passwords, history and sign-ins";
    let browsers: [(&str, &str, &[&'static str]); 4] = [
        ("Chrome", if mac { "Google/Chrome" } else { "google-chrome" }, &["chrome", "Google Chrome"]),
        ("Chromium", if mac { "Chromium" } else { "chromium" }, &["chromium", "Chromium"]),
        ("Edge", if mac { "Microsoft Edge" } else { "microsoft-edge" }, &["msedge", "Microsoft Edge"]),
        ("Brave", "BraveSoftware/Brave-Browser", &["brave", "Brave Browser"]),
    ];
    for (name, dir, exe) in browsers {
        v.push(item(APPS, name, keep, chromium(&c(dir)).into_iter().chain(chromium(&config.join(dir))).collect()).busy(exe).about(Topic::Browsers));
    }
    let profiles = disk::children(&c(if mac { "Firefox/Profiles" } else { "mozilla/firefox" })).into_iter().map(|(p, _)| p.join("cache2")).collect();
    v.push(item(APPS, "Firefox", keep, profiles).busy(&["firefox", "firefox-bin"]).about(Topic::Browsers));
    let apps: [(&str, &str, &[&'static str]); 6] = [
        ("Discord", "discord", &["Discord", "discord"]),
        ("VS Code", "Code", &["code", "Code", "Electron"]),
        ("Cursor", "Cursor", &["cursor", "Cursor"]),
        ("Slack", "Slack", &["slack", "Slack"]),
        ("Notion", "Notion", &["Notion"]),
        ("Postman", "Postman", &["Postman", "postman"]),
    ];
    for (name, dir, exe) in apps {
        let paths = ["Cache", "Code Cache", "GPUCache", "CachedData", "CachedExtensionVSIXs"].map(|x| config.join(dir).join(x));
        v.push(item(APPS, name, "Cache only. Keeps settings and sign-ins", paths.to_vec()).busy(exe));
    }
    v
}

fn chromium(user_data: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = ["ShaderCache", "GrShaderCache", "GraphiteDawnCache"].iter().map(|c| user_data.join(c)).collect();
    for (p, _) in disk::children(user_data) {
        if p.join("Preferences").is_file() || p.join("Cache").is_dir() {
            out.extend(["Cache", "Code Cache", "GPUCache", "DawnGraphiteCache", "DawnWebGPUCache"].iter().map(|c| p.join(c)));
        }
    }
    out
}

/// Caches that only their own tool should clean, listed when that tool is working.
fn tools() -> Vec<Item> {
    let mut v = vec![];
    if runs(&["docker", "info", "--format", "{{.ServerVersion}}"]) {
        let mut d = item(DEV, "Docker leftovers", "Untagged images and build cache. Keeps containers, volumes and named images", vec![]).about(Topic::Docker);
        d.special = DOCKER;
        v.push(d);
    }
    if runs(if cfg!(windows) { &["cmd", "/c", "pnpm", "--version"] } else { &["pnpm", "--version"] }) {
        let mut p = item(DEV, "pnpm", "Packages no project uses any more", vec![]).about(Topic::Web);
        p.special = PNPM;
        v.push(p);
    }
    v
}

fn from_builds(found: Vec<Build>, stale_days: u64, deliver: &(dyn Fn(Item) + Sync)) {
    let (python, found): (Vec<_>, Vec<_>) = found.into_iter().partition(|b| b.kind == Kind::PyCache);
    if !python.is_empty() {
        deliver(item(DEV, "Python __pycache__", "Rebuilt when the code runs", python.into_iter().map(|b| b.dir).collect()).about(Topic::Python));
    }
    found.into_par_iter().for_each(|b| {
            let days = projects::idle_days(&b);
            let when = match days {
                0 => "Worked on today".to_string(),
                1 => "Untouched for 1 day".to_string(),
                d => format!("Untouched for {d} days"),
            };
            let what = match b.kind {
                Kind::Rust | Kind::Flutter | Kind::Gradle => "Saves installers first",
                Kind::Web => "Rebuilt when you next run it",
                Kind::NodeModules | Kind::Venv if projects::can_reinstall(&b) => "Needs a reinstall before you work on it again",
                _ => "No lock file, so reinstalling may not bring back the same packages",
            };
            let mut i = item(PROJECTS, &b.dir.display().to_string(), &format!("{when}. {what}"), vec![b.dir.clone()]);
            i.busy = match b.kind {
                Kind::Rust => vec!["cargo.exe", "rustc.exe"],
                Kind::Flutter | Kind::Gradle => vec!["java.exe", "dart.exe"],
                _ => vec![],
            };
            i.hold = days < stale_days || !projects::can_reinstall(&b);
            i.on = !i.hold;
            i.topics = vec![match b.kind {
                Kind::Rust => Topic::Rust,
                Kind::Web => Topic::Web,
                Kind::NodeModules => Topic::NodeModules,
                Kind::Flutter => Topic::Flutter,
                Kind::Gradle => Topic::Gradle,
                Kind::Venv | Kind::PyCache => Topic::Python,
            }];
            i.build = Some(b);
            deliver(i);
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn project_clean_needs_a_successful_save() {
        let root = std::env::temp_dir().join(format!("broom-clean-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let t = root.join("proj/target");
        fs::create_dir_all(t.join("release/deps")).unwrap();
        fs::write(t.join("release/app.exe"), "x").unwrap();
        fs::write(t.join("release/deps/a.rlib"), "x").unwrap();
        fs::write(root.join("blocked"), "x").unwrap();
        let mut i = item(PROJECTS, "t", "", vec![t.clone()]);
        i.build = Some(Build { kind: Kind::Rust, dir: t.clone() });
        assert_eq!(i.clean_into(&root.join("blocked")).files, 0);
        assert!(t.join("release/deps/a.rlib").exists());
        assert_eq!(i.clean_into(&root.join("saved")).files, 2);
        assert!(!t.exists());
        assert!(root.join("saved").read_dir().unwrap().count() == 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn requests_pick_the_right_items() {
        let mut all = vec![
            item(WIN, "temp", "", vec![]).about(Topic::Temp),
            item(APPS, "Chrome", "", vec![]).about(Topic::Browsers),
            item(APPS, "VS Code", "", vec![]),
            item(DEV, "Cargo downloads", "", vec![]).about(Topic::Rust).off(),
            item(PROJECTS, "rs", "", vec![]).about(Topic::Rust).off(),
            item(PROJECTS, "modules", "", vec![]).about(Topic::NodeModules).off(),
            item(CHECK, "Recycle Bin", "", vec![]).about(Topic::RecycleBin),
            item(CHECK, "Nuvio", "", vec![]).about(Topic::Named("nuvio")),
            item(CHECK, "Old Windows", "", vec![]).about(Topic::OldWindows),
        ];
        all[4].hold = true;
        all[4].build = Some(Build { kind: Kind::Rust, dir: "x".into() });
        all.iter_mut().for_each(|i| i.on_by_default = i.on);
        let pick = |text: &str| match crate::command::parse(text, &[]) {
            crate::command::Reply::Clean { want, avoid, .. } => {
                let got = choose(&all, &want, &avoid);
                assert!(got.iter().all(|i| i.on != i.hold)); // recent work is shown but not ticked
                got.into_iter().map(|i| i.name).collect::<Vec<_>>()
            }
            r => panic!("{r:?}"),
        };
        assert_eq!(pick("full system clean"), ["temp", "Chrome", "VS Code", "rs"]);
        assert_eq!(pick("clean everything except rust and chrome"), ["temp", "VS Code"]);
        assert_eq!(pick("clean the dev stuff"), ["rs"]);
        assert_eq!(pick("clear my rust env"), ["Cargo downloads", "rs"]);
        assert_eq!(pick("clear vs code"), ["VS Code"]);
        assert_eq!(pick("clear npm and temp"), ["temp"]);
        assert_eq!(pick("delete node_modules"), ["modules"]);
        assert_eq!(pick("empty recycle bin"), ["Recycle Bin"]);
        for ask in ["delete old windows version", "clean old Windows versions", "remove windows.old", "clear the previous version of windows"] {
            assert_eq!(pick(ask), ["Old Windows"], "{ask}");
        }
        assert_eq!(pick("clean old windows updates"), ["temp"]);
    }

    #[test]
    fn installed_rust_tools_are_never_touched() {
        let home = crate::config::home();
        for i in known() {
            for p in &i.paths {
                for keep in [".cargo/bin", ".rustup", ".cargo/config.toml", ".cargo/credentials.toml"] {
                    let keep = home.join(keep);
                    assert!(!keep.starts_with(p) && !p.starts_with(&keep), "{}: {}", i.name, p.display());
                }
            }
        }
    }

    #[test]
    fn every_known_path_passes_the_guard_and_personal_items_start_off() {
        for i in known() {
            assert!(i.special != Special::None || i.paths.iter().all(|p| disk::is_safe_root(p)), "{}", i.name);
            assert!(i.group != CHECK || !i.on, "{}", i.name);
        }
    }

    /// Prints how long results take on this PC. BROOM_HDD=1 behaves as it would on a hard drive. Reads only.
    #[test]
    #[ignore]
    fn how_long_a_scan_takes() {
        for again in [true, false] {
            let t = std::time::Instant::now();
            let first = std::sync::OnceLock::new();
            let n = std::sync::atomic::AtomicUsize::new(0);
            scan(
                again,
                &|i| {
                    println!("{:>8.2?}  {} ({} files)", t.elapsed(), i.name, i.stats.files);
                    let _ = first.set(t.elapsed());
                    n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                },
                &|| println!("ready to use {:?}", t.elapsed()),
            );
            println!("first result {:?}, everything {:?}, {} items, looked for projects again: {again}", first.get(), t.elapsed(), n.into_inner());
        }
    }
}
