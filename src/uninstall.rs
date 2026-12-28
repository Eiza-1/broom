//! Removes an app and everything that belongs to it: its own uninstaller first, then services, tasks, registry entries and folders.
//!
//! Nothing here runs until the user approves the plan `trace` makes. Matches are exact, by the app's own folder or full name.
//! Registry entries are saved to a file before they go.
use crate::apps::{self, AppInfo, Hive, Place, is_leftover, plain, program_in};
use crate::{config, disk, names, sys};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use winreg::RegKey;

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Service(String),
    Task(String),
    Key(Hive, String),
    Value(Hive, String, String),
    Folder(PathBuf),
}

/// Where a 32-bit program's registry entries really are.
fn real_path(hive: Hive, path: &str) -> String {
    if hive == Hive::Machine32 { path.replacen("SOFTWARE", "SOFTWARE\\WOW6432Node", 1) } else { path.into() }
}

impl What {
    pub fn group(&self) -> &'static str {
        match self {
            What::Service(_) => "Services",
            What::Task(_) => "Scheduled tasks",
            What::Key(..) | What::Value(..) => "Registry",
            What::Folder(_) => "Files and folders",
        }
    }
    pub fn label(&self) -> String {
        let hive = |h: &Hive| match h {
            Hive::User => "HKEY_CURRENT_USER",
            _ => "HKEY_LOCAL_MACHINE",
        };
        match self {
            What::Service(n) => n.clone(),
            What::Task(n) => n.trim_start_matches('\\').into(),
            What::Key(h, k) => format!("{}\\{}", hive(h), real_path(*h, k)),
            What::Value(h, k, v) => format!("{}\\{}: {v}", hive(h), real_path(*h, k)),
            What::Folder(p) => p.display().to_string(),
        }
    }
    fn exists(&self) -> bool {
        match self {
            What::Service(n) => Hive::Machine.read(&format!("{SERVICES}\\{n}")).is_some(),
            What::Task(n) => sys::hidden("schtasks").args(["/Query", "/TN", n]).output().is_ok_and(|o| o.status.success()),
            What::Key(h, k) => h.read(k).is_some(),
            What::Value(h, k, v) => h.read(k).is_some_and(|k| k.get_raw_value(v).is_ok()),
            What::Folder(p) => p.symlink_metadata().is_ok(),
        }
    }
    fn needs_admin(&self) -> bool {
        match self {
            What::Service(_) | What::Task(_) => true,
            What::Key(h, _) | What::Value(h, ..) => *h != Hive::User,
            What::Folder(p) => !p.starts_with(config::home()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Part {
    pub what: What,
    pub bytes: u64,
    pub on: bool,
    pub admin: bool,
    /// Which app it belongs to. It stays if that app stays.
    app: usize,
}

/// Everything that would go, waiting for approval.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub apps: Vec<AppInfo>,
    pub parts: Vec<Part>,
    /// Plain warnings and facts, such as what stays and why.
    pub notes: Vec<String>,
    /// The name asked for, when the app itself is already gone.
    pub gone: Option<String>,
    /// Skips the apps' own uninstallers, because they were tried and didn't work.
    pub direct: bool,
}

const SERVICES: &str = "SYSTEM\\CurrentControlSet\\Services";
const FIREWALL: &str = "SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy\\FirewallRules";

/// What Broom knows about particular apps. Names are in `plain` form.
struct Family {
    app: &'static str,
    /// Another app that only exists for this one, and the apps that also need it.
    with: &'static [(&'static str, &'static [&'static str])],
    folders: &'static [&'static str],
    services: &'static [&'static str],
    note: &'static str,
}

const fn family(app: &'static str) -> Family {
    Family { app, with: &[], folders: &[], services: &[], note: "" }
}

const VANGUARD_USERS: &[&str] = &["valorant", "leagueoflegends", "teamfighttactics", "2xko"];

const FAMILIES: [Family; 14] = [
    Family { with: &[("riotvanguard", VANGUARD_USERS)], folders: &["%LOCALAPPDATA%\\VALORANT"], ..family("valorant") },
    Family { with: &[("riotvanguard", VANGUARD_USERS)], ..family("leagueoflegends") },
    Family { folders: &["%ProgramFiles%\\Riot Vanguard"], services: &["vgc", "vgk"], note: "Vanguard keeps a driver running, so restart the PC to finish removing it.", ..family("riotvanguard") },
    Family { folders: &["%ProgramFiles(x86)%\\Common Files\\Steam"], services: &["Steam Client Service"], note: "Removing Steam also removes every game installed through it.", ..family("steam") },
    Family { folders: &["%APPDATA%\\Code", "%USERPROFILE%\\.vscode"], ..family("microsoftvisualstudiocode") },
    Family { folders: &["%LOCALAPPDATA%\\EpicGamesLauncher", "%ProgramData%\\Epic\\EpicGamesLauncher"], note: "Games installed through Epic stay, but they need the launcher to run.", ..family("epicgameslauncher") },
    Family { folders: &["%ProgramData%\\Battle.net", "%APPDATA%\\Battle.net", "%LOCALAPPDATA%\\Battle.net"], ..family("battlenet") },
    Family { folders: &["%LOCALAPPDATA%\\Roblox"], ..family("robloxplayer") },
    Family { folders: &["%APPDATA%\\.minecraft"], note: "Your Minecraft worlds on this PC go too.", ..family("minecraftlauncher") },
    Family { folders: &["%APPDATA%\\Spotify", "%LOCALAPPDATA%\\Spotify"], ..family("spotify") },
    Family { folders: &["%APPDATA%\\discord", "%LOCALAPPDATA%\\Discord"], ..family("discord") },
    Family { folders: &["%APPDATA%\\Zoom"], ..family("zoomworkplace") },
    Family { with: &[("faceitac", &["faceit"])], ..family("faceit") },
    Family { with: &[("mozillamaintenanceservice", &["mozillafirefox", "mozillathunderbird", "firefox", "thunderbird"])], ..family("mozillafirefox") },
];

/// Things a publisher's apps share. They only go with the last of them.
struct Shared {
    brand: &'static str,
    label: &'static str,
    folders: &'static [&'static str],
    keys: &'static [&'static str],
}

const SHARED: [Shared; 3] = [
    Shared {
        brand: "google",
        label: "Google's updater",
        folders: &["%ProgramFiles(x86)%\\Google\\GoogleUpdater", "%ProgramFiles%\\Google\\GoogleUpdater", "%LOCALAPPDATA%\\Google\\GoogleUpdater", "%ProgramFiles(x86)%\\Google\\Update", "%LOCALAPPDATA%\\Google\\Update"],
        keys: &["SOFTWARE\\Google\\Update"],
    },
    Shared { brand: "riot", label: "The Riot Client", folders: &["%SystemDrive%\\Riot Games\\Riot Client", "%ProgramData%\\Riot Games", "%LOCALAPPDATA%\\Riot Games"], keys: &["SOFTWARE\\Riot Games"] },
    Shared { brand: "brave", label: "Brave's updater", folders: &["%ProgramFiles(x86)%\\BraveSoftware\\Update", "%LOCALAPPDATA%\\BraveSoftware\\Update"], keys: &["SOFTWARE\\BraveSoftware\\Update"] },
];

fn brand_of(a: &AppInfo) -> String {
    names::brand(&a.publisher).unwrap_or_default()
}

/// Fills in %NAMES%. None when one isn't set.
fn expand(s: &str) -> Option<PathBuf> {
    let mut out = String::new();
    for (n, part) in s.split('%').enumerate() {
        if n % 2 == 0 { out += part } else { out += &std::env::var(part).ok()? }
    }
    let p = PathBuf::from(out);
    p.is_absolute().then_some(p)
}

/// Whether a whole folder may go. Guards against an app that claims a shared or personal folder as its own.
fn may_remove(p: &Path, others: &[&AppInfo]) -> bool {
    const SHARED_NAMES: [&str; 22] = [
        "common files", "windowsapps", "programs", "microsoft", "packages", "temp", "steamapps", "common", "windows", "system32", "installer", "package cache", "start menu", "desktop", "documents", "downloads", "games", "apps", "tools",
        "bin", "public", "users",
    ];
    let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let var = |v: &str| std::env::var_os(v).map(PathBuf::from);
    // Shortcuts to the app on the desktop are fine to remove.
    let shortcut = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk") || e.eq_ignore_ascii_case("url"));
    let personal = !shortcut && ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos", "OneDrive"].iter().any(|d| disk::inside(p, &config::home().join(d)));
    disk::is_safe_root(p)
        && !SHARED_NAMES.contains(&name.as_str())
        && !personal
        && !var("SystemRoot").is_some_and(|w| disk::inside(p, &w))
        && !std::env::current_exe().is_ok_and(|exe| disk::inside(&exe, p))
        && !others.iter().filter_map(|o| o.dir.as_ref()).any(|d| disk::inside(d, p) || disk::inside(p, d))
}

fn name_of(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Folders and shortcuts that carry the app's exact name, wherever apps usually put them.
fn named_folders(name: &str, publisher: &str) -> Vec<PathBuf> {
    let mut found = vec![];
    let var = |v: &str| std::env::var_os(v).map(PathBuf::from);
    let local = var("LOCALAPPDATA");
    let low = local.as_ref().and_then(|l| l.parent().map(|p| p.join("LocalLow")));
    let programs = local.as_ref().map(|l| l.join("Programs"));
    let drive = var("SystemDrive").map(|d| PathBuf::from(format!("{}\\", d.display())));
    for base in [var("APPDATA"), local, low, programs, var("ProgramData"), var("ProgramFiles"), var("ProgramFiles(x86)"), var("PUBLIC").map(|p| p.join("Documents")), drive.clone()].into_iter().flatten() {
        for (p, m) in disk::children(&base) {
            if !m.is_dir() || disk::is_link(&m) {
                continue;
            }
            let here = name_of(&p);
            // Straight on C:\ only the publisher's folder is looked into, because anything there could be the user's own.
            if Some(&base) != drive.as_ref() && is_leftover(&here, "", name, publisher) {
                found.push(p);
            } else if !publisher.is_empty() && (plain(&here) == plain(publisher) || names::brand(publisher).is_some_and(|b| b.len() >= 4 && plain(&here) == b)) {
                // Inside, "Google\Chrome" is enough. The publisher's own folder name stands in for the publisher.
                found.extend(disk::children(&p).into_iter().filter(|(c, m)| m.is_dir() && !disk::is_link(m) && is_leftover(&name_of(c), &here, name, &here)).map(|x| x.0));
            }
        }
    }
    // Tools often use a hidden folder such as ".cursor" in the home folder.
    found.extend(disk::children(&config::home()).into_iter().filter(|(p, m)| m.is_dir() && name_of(p).starts_with('.') && is_leftover(&name_of(p), "", name, publisher)).map(|x| x.0));
    for menu in [var("APPDATA"), var("ProgramData")].into_iter().flatten().map(|d| d.join("Microsoft\\Windows\\Start Menu\\Programs")).chain([config::home().join("Desktop"), var("PUBLIC").unwrap_or_default().join("Desktop")]) {
        let mine = |p: &Path| {
            let link = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk") || e.eq_ignore_ascii_case("url"));
            plain(&p.file_stem().unwrap_or_default().to_string_lossy()) == plain(name) && (link || p.is_dir() && !menu.ends_with("Desktop"))
        };
        found.extend(disk::children(&menu).into_iter().map(|x| x.0).filter(|p| mine(p)));
    }
    found
}

/// The program path in a registry value, whether quoted, bare, or written the way drivers are.
fn points_into(value: &str, dirs: &[PathBuf]) -> bool {
    let v = value.trim().trim_start_matches("\\??\\").trim_start_matches('@');
    let Some(p) = program_in(v).or_else(|| Some(PathBuf::from(v.trim_matches('"')))) else { return false };
    let p = expand(&p.to_string_lossy()).unwrap_or(p);
    p.is_absolute() && dirs.iter().any(|d| disk::inside(&p, d))
}

fn registry_of(name: &str, publisher: &str, dirs: &[PathBuf]) -> Vec<What> {
    let mut out = vec![];
    for hive in Hive::ALL {
        // Windows shares the second one, and App Paths below, between 32-bit and 64-bit programs.
        for base in ["SOFTWARE", "SOFTWARE\\Clients\\StartMenuInternet"] {
            if hive == Hive::Machine32 && base != "SOFTWARE" {
                continue;
            }
            for child in hive.read(base).iter().flat_map(|k| k.enum_keys().flatten().collect::<Vec<_>>()) {
                let path = format!("{base}\\{child}");
                if ["Microsoft", "Classes", "Clients", "Policies", "Wow6432Node", "WOW6432Node"].contains(&child.as_str()) {
                    continue;
                }
                if is_leftover(&child, "", name, publisher) {
                    out.push(What::Key(hive, path));
                } else if !publisher.is_empty() && (plain(&child) == plain(publisher) || names::brand(publisher).is_some_and(|b| b.len() >= 4 && plain(&child) == b)) {
                    let inside = hive.read(&path).iter().flat_map(|k| k.enum_keys().flatten().collect::<Vec<_>>()).collect::<Vec<_>>();
                    out.extend(inside.into_iter().filter(|c| is_leftover(c, &child, name, &child)).map(|c| What::Key(hive, format!("{path}\\{c}"))));
                }
            }
        }
        if dirs.is_empty() {
            continue;
        }
        const CURRENT: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion";
        for run in ["Run", "RunOnce"] {
            let path = format!("{CURRENT}\\{run}");
            let Some(k) = hive.read(&path) else { continue };
            for v in k.enum_values().flatten().map(|x| x.0) {
                if k.get_value::<String, _>(&v).is_ok_and(|s| points_into(&s, dirs)) {
                    out.push(What::Value(hive, path.clone(), v));
                }
            }
        }
        let paths = format!("{CURRENT}\\App Paths");
        if let Some(k) = hive.read(&paths).filter(|_| hive != Hive::Machine32) {
            for c in k.enum_keys().flatten() {
                if k.open_subkey(&c).and_then(|k| k.get_value::<String, _>("")).is_ok_and(|s| points_into(&s, dirs)) {
                    out.push(What::Key(hive, format!("{paths}\\{c}")));
                }
            }
        }
        if hive == Hive::Machine32 {
            continue; // file types are the same in both views
        }
        if let Some(k) = hive.read("SOFTWARE\\Classes") {
            for c in k.enum_keys().flatten().filter(|c| !c.starts_with('.') && !["CLSID", "Interface", "TypeLib", "Wow6432Node", "AppID"].contains(&c.as_str())) {
                if k.open_subkey(format!("{c}\\shell\\open\\command")).and_then(|k| k.get_value::<String, _>("")).is_ok_and(|s| points_into(&s, dirs)) {
                    out.push(What::Key(hive, format!("SOFTWARE\\Classes\\{c}")));
                }
            }
        }
    }
    if let Some(k) = Hive::Machine.read(FIREWALL).filter(|_| !dirs.is_empty()) {
        for v in k.enum_values().flatten().map(|x| x.0) {
            let rule: String = k.get_value(&v).unwrap_or_default();
            if rule.split('|').filter_map(|f| f.strip_prefix("App=")).any(|p| points_into(p, dirs)) {
                out.push(What::Value(Hive::Machine, FIREWALL.into(), v));
            }
        }
    }
    out
}

fn services_in(dirs: &[PathBuf]) -> Vec<What> {
    let Some(all) = Hive::Machine.read(SERVICES) else { return vec![] };
    let mine = |n: &String| all.open_subkey(n).and_then(|k| k.get_value::<String, _>("ImagePath")).is_ok_and(|p| points_into(&p, dirs));
    all.enum_keys().flatten().filter(mine).map(What::Service).collect()
}

/// Every scheduled task with the program it runs.
fn tasks() -> Vec<(String, String)> {
    let quick = sys::hidden("schtasks").args(["/Query", "/XML", "ONE"]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    // The quick way can lose accents and other scripts in names. PowerShell keeps them, but takes several times longer to start.
    if quick.contains("<Task") && quick.is_ascii() && !quick.lines().any(|l| l.contains("<!--") && l.contains('?')) {
        return tasks_in(&quick);
    }
    const SCRIPT: &str = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-ScheduledTask | ForEach-Object { $t=$_; $t.Actions | Where-Object Execute | ForEach-Object { $t.TaskPath + $t.TaskName + \"`t\" + $_.Execute } }";
    let out = sys::hidden("powershell").args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT]).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split_once('\t')).map(|(a, b)| (a.trim_start_matches('\u{feff}').to_string(), b.trim().to_string())).collect()).unwrap_or_default()
}

/// Reads the list Windows gives: each task's name in a comment, then its settings.
fn tasks_in(xml: &str) -> Vec<(String, String)> {
    let text = |s: &str| s.trim().replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    xml.split("<!-- ")
        .skip(1)
        .filter_map(|t| t.split_once(" -->"))
        .flat_map(|(name, body)| body.split("<Command>").skip(1).filter_map(|c| c.split_once("</Command>")).map(|c| (text(name), text(c.0))).collect::<Vec<_>>())
        .collect()
}

/// Works out everything that belongs to `targets`. Changes nothing.
pub fn trace(targets: &[AppInfo], all: &[AppInfo]) -> Plan {
    let mut plan = Plan { apps: targets.iter().filter(|a| !a.locked).cloned().collect(), ..Default::default() };
    for a in targets.iter().filter(|a| a.locked) {
        plan.notes.push(format!("{} is part of Windows, so it stays.", a.name));
    }
    let family = |a: &AppInfo| {
        let n = plain(a.name.split(" (").next().unwrap_or(&a.name));
        FAMILIES.iter().find(move |f| n == f.app || f.app == "robloxplayer" && n.starts_with(f.app))
    };
    let same = |a: &AppInfo, b: &AppInfo| a.id() == b.id();
    // Bring along apps that only exist for these ones, such as Vanguard for Valorant.
    let mut n = 0;
    while n < plan.apps.len() {
        for (with, also_needed_by) in family(&plan.apps[n]).map_or(&[][..], |f| f.with) {
            let Some(c) = all.iter().find(|a| plain(&a.name) == *with && !plan.apps.iter().any(|t| same(t, a))) else { continue };
            let user = all.iter().find(|a| also_needed_by.iter().any(|k| plain(&a.name) == *k || a.name.to_lowercase().replace(' ', "").starts_with(k)) && !plan.apps.iter().any(|t| same(t, a)));
            match user {
                Some(u) => plan.notes.push(format!("{} stays, because {} needs it.", c.name, u.name)),
                None => plan.apps.push(c.clone()),
            }
        }
        n += 1;
    }
    let others: Vec<&AppInfo> = all.iter().filter(|a| !plan.apps.iter().any(|t| same(t, a))).collect();
    let tasks = if plan.apps.is_empty() { vec![] } else { tasks() };
    let apps = plan.apps.clone();
    for (n, a) in apps.iter().enumerate() {
        let known = family(a);
        plan.notes.extend(known.filter(|f| !f.note.is_empty()).map(|f| f.note.to_string()));
        // Another edition of the same app would share these names.
        let twin = others.iter().any(|o| plain(&o.name) == plain(&a.name));
        let store = matches!(a.place, Place::Store(..));
        let mut folders: Vec<PathBuf> = if twin { vec![] } else { named_folders(&a.name, &a.publisher) };
        if !twin {
            folders.extend(known.into_iter().flat_map(|f| f.folders).filter_map(|f| expand(f)));
        }
        let own = a.dir.clone().filter(|_| !store);
        // The uninstaller normally removes the app's own folder. What's in it still shows which services and tasks are the app's.
        let mut dirs: Vec<PathBuf> = folders.iter().filter(|f| f.is_dir()).cloned().collect();
        if let Some(d) = own.clone().filter(|d| may_remove(d, &others)) {
            let related = d.components().rev().take(2).any(|c| plain(&a.name).contains(&plain(&c.as_os_str().to_string_lossy())) && plain(&c.as_os_str().to_string_lossy()).len() >= 3);
            plan.add(n, What::Folder(d.clone()), related);
            dirs.push(d);
        }
        dirs.retain(|d| may_remove(d, &others));
        let shared = SHARED.iter().find(|s| s.brand == brand_of(a));
        if let Some(s) = shared.filter(|_| !apps[..n].iter().any(|b| brand_of(b) == brand_of(a))) {
            let here: Vec<PathBuf> = s.folders.iter().filter_map(|f| expand(f)).filter(|f| f.is_dir()).collect();
            if let Some(o) = others.iter().find(|o| brand_of(o) == s.brand) {
                if !here.is_empty() {
                    plan.notes.push(format!("{} stays, because {} needs it.", s.label, o.name));
                }
            } else {
                // Belongs to all of them, so it's tied to the last one removed.
                let last = apps.iter().rposition(|b| brand_of(b) == s.brand).unwrap_or(n);
                services_in(&here).into_iter().for_each(|w| plan.add(last, w, true));
                tasks.iter().filter(|t| points_into(&t.1, &here)).for_each(|t| plan.add(last, What::Task(t.0.clone()), true));
                here.into_iter().for_each(|f| plan.add(last, What::Folder(f), true));
                for (h, k) in Hive::ALL.iter().flat_map(|h| s.keys.iter().map(move |k| (*h, *k))) {
                    plan.add(last, What::Key(h, k.into()), true);
                }
            }
        }
        services_in(&dirs).into_iter().for_each(|w| plan.add(n, w, true));
        known.into_iter().flat_map(|f| f.services).for_each(|s| plan.add(n, What::Service(s.to_string()), true));
        tasks.iter().filter(|t| points_into(&t.1, &dirs)).for_each(|t| plan.add(n, What::Task(t.0.clone()), true));
        registry_of(if twin { "" } else { &a.name }, &a.publisher, &dirs).into_iter().for_each(|w| plan.add(n, w, true));
        folders.into_iter().filter(|f| may_remove(f, &others)).for_each(|f| plan.add(n, What::Folder(f), true));
        // An uninstaller that has gone missing can't take its own entry out of the list.
        if let (Place::Desktop(h, key), true) = (&a.place, broken(a)) {
            plan.notes.push(format!("{}'s own uninstaller is missing, so I'll remove its parts directly.", a.name));
            plan.add(n, What::Key(*h, format!("{}\\{key}", apps::UNINSTALL)), true);
        }
    }
    plan.finish()
}

/// Looks for what an app that's no longer installed left behind.
pub fn trace_gone(name: &str, all: &[AppInfo]) -> Plan {
    let mut plan = Plan { gone: Some(name.into()), ..Default::default() };
    let others: Vec<&AppInfo> = all.iter().collect();
    // Without the app, its publisher is only known for the families above and names such as "google chrome".
    let mut asked = vec![(name.to_string(), String::new())];
    if let Some((first, _)) = name.split_once(' ') {
        asked.push((name.to_string(), first.to_string()));
    }
    let known = FAMILIES.iter().find(|f| f.app == plain(name) || f.app.ends_with(&plain(name)) && plain(name).len() >= 5);
    for (name, publisher) in asked {
        let mut folders = named_folders(&name, &publisher);
        folders.extend(known.into_iter().flat_map(|f| f.folders).filter_map(|f| expand(f)));
        folders.retain(|f| may_remove(f, &others));
        let dirs: Vec<PathBuf> = folders.iter().filter(|f| f.is_dir()).cloned().collect();
        services_in(&dirs).into_iter().for_each(|w| plan.add(0, w, true));
        registry_of(&name, &publisher, &dirs).into_iter().for_each(|w| plan.add(0, w, true));
        folders.into_iter().for_each(|f| plan.add(0, What::Folder(f), true));
    }
    plan.finish()
}

impl Plan {
    fn add(&mut self, app: usize, what: What, sure: bool) {
        if what.exists() && !self.parts.iter().any(|p| p.what == what) {
            self.parts.push(Part { bytes: 0, on: sure, admin: what.needs_admin(), what, app });
        }
    }

    fn finish(mut self) -> Plan {
        // A folder inside another listed folder goes with it.
        let folders: Vec<(PathBuf, bool)> = self.parts.iter().filter_map(|p| if let What::Folder(f) = &p.what { Some((f.clone(), p.on)) } else { None }).collect();
        self.parts.retain(|p| if let What::Folder(f) = &p.what { !folders.iter().any(|(o, on)| o != f && disk::inside(f, o) && *on) } else { true });
        for p in &mut self.parts {
            if let What::Folder(f) = &p.what {
                p.bytes = disk::measure(f, &Default::default()).bytes;
                // With the app gone there's less to go on, and a folder this big may hold games or work.
                p.on &= self.gone.is_none() || p.bytes < 1 << 30;
            }
        }
        const ORDER: [&str; 4] = ["Files and folders", "Services", "Scheduled tasks", "Registry"];
        self.parts.sort_by_key(|p| (ORDER.iter().position(|o| *o == p.what.group()), std::cmp::Reverse(p.bytes)));
        let mut personal = false;
        let mut browser = false;
        for p in &self.parts {
            if let What::Folder(f) = &p.what {
                personal |= f.components().any(|c| c.as_os_str().eq_ignore_ascii_case("AppData"));
                browser |= f.join("User Data").is_dir() || f.join("Profiles").is_dir();
            }
        }
        if browser {
            self.notes.insert(0, "Includes bookmarks, history and saved passwords. They can't be brought back.".into());
        } else if personal {
            self.notes.insert(0, "Includes its settings, sign-ins and saved data. They can't be brought back.".into());
        }
        self.notes.dedup();
        self
    }

    pub fn needs_admin(&self) -> bool {
        self.parts.iter().any(|p| p.on && p.admin) || self.apps.iter().any(|a| matches!(a.place, Place::Desktop(Hive::Machine | Hive::Machine32, _)))
    }

    /// The ticked folders that hold an app's settings and data for this user.
    pub fn settings(&self, admin: bool) -> Vec<PathBuf> {
        let mine = |f: &PathBuf| f.is_dir() && f.components().any(|c| c.as_os_str().eq_ignore_ascii_case("AppData")) && !f.components().any(|c| c.as_os_str().eq_ignore_ascii_case("Start Menu"));
        self.parts.iter().filter(|p| p.on && (admin || !p.admin)).filter_map(|p| if let What::Folder(f) = &p.what { Some(f.clone()) } else { None }).filter(mine).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.apps.is_empty() && self.parts.is_empty()
    }
}

/// True when the uninstaller an app points to no longer exists.
fn broken(a: &AppInfo) -> bool {
    let c = a.uninstall.to_lowercase();
    !c.contains("msiexec") && !c.contains('%') && program_in(&a.uninstall).is_some_and(|p| p.is_absolute() && !p.exists())
}

/// Splits a command into its program and the rest. Many apps register a path with spaces and no quotes.
fn split_command(c: &str) -> (String, String) {
    let c = c.trim();
    let paired = c.matches('%').count() % 2 == 0;
    let c: String = if paired { c.split('%').enumerate().map(|(n, p)| if n % 2 == 1 { std::env::var(p).unwrap_or(format!("%{p}%")) } else { p.into() }).collect() } else { c.into() };
    if let Some((p, rest)) = c.strip_prefix('"').and_then(|r| r.split_once('"')) {
        return (p.into(), rest.trim().into());
    }
    // The longest part that's a real file. The shortest could be a stray C:\Program.exe.
    let ends = c.match_indices(' ').map(|x| x.0).chain([c.len()]).collect::<Vec<_>>();
    let real = ends.iter().rev().copied().find(|e| Path::new(&c[..*e]).is_absolute() && Path::new(&c[..*e]).is_file());
    let low = c.to_ascii_lowercase();
    let end = real.or_else(|| low.match_indices(".exe").map(|x| x.0 + 4).find(|e| c[*e..].is_empty() || c[*e..].starts_with(' '))).unwrap_or(ends[0]);
    (c[..end].into(), c[end..].trim().into())
}

/// Who made an uninstaller, which says how to run it without its window.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Maker {
    Nsis,
    Inno,
    Msi,
    /// It registered a command of its own for this.
    Listed,
    Other,
}

fn maker(a: &AppInfo) -> Maker {
    let (program, _) = split_command(&a.uninstall);
    let p = Path::new(&program);
    let name = name_of(p).to_lowercase();
    if name.trim_end_matches(".exe") == "msiexec" {
        return Maker::Msi;
    }
    if name.starts_with("unins") && p.with_extension("dat").is_file() && name.trim_end_matches(".exe").ends_with(|c: char| c.is_ascii_digit()) {
        return Maker::Inno;
    }
    // The mark sits near the start of the file, after the small program every such uninstaller shares.
    let mut head = vec![];
    let read = std::fs::File::open(p).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, 2 << 20), &mut head));
    if read.is_ok() && head.windows(12).any(|w| w == b"NullsoftInst") {
        return Maker::Nsis;
    }
    if a.quiet.is_some() { Maker::Listed } else { Maker::Other }
}

/// The program and options that uninstall an app. The user has already said yes, so `silent` skips the uninstaller's own questions.
fn command(a: &AppInfo, maker: Maker, silent: bool, admin: bool) -> (String, String) {
    if maker == Maker::Msi {
        if let Some(id) = a.uninstall.find('{').and_then(|s| a.uninstall.get(s..s + 38)).filter(|id| id.ends_with('}')) {
            // Some apps register the repair command, /I, instead of the uninstall one. Only an administrator can go without the progress window.
            return ("msiexec.exe".into(), format!("/x {id} {} /norestart", if silent && admin { "/qn" } else { "/qb" }));
        }
    }
    let (program, args) = split_command(&a.uninstall);
    let low = a.uninstall.to_lowercase();
    if low.contains("\\installer\\setup.exe") && low.contains("--uninstall") {
        return (program, format!("{args} --force-uninstall")); // Chrome and browsers built from it
    }
    match maker {
        Maker::Nsis if silent => (program, format!("{args} /S").trim().into()),
        Maker::Inno if silent => (program, format!("{args} /VERYSILENT /SUPPRESSMSGBOXES /NORESTART").trim().into()),
        Maker::Listed if silent => a.quiet.as_deref().map(split_command).unwrap_or((program, args)),
        _ => (program, args),
    }
}

/// How one app's own uninstaller went.
#[derive(Clone, PartialEq, Debug)]
pub enum End {
    Gone,
    /// It closed, and the app is still there.
    Closed,
    /// The user stopped waiting for it.
    Stopped,
    /// The user said no when Windows asked for permission.
    Refused,
    /// It couldn't be opened at all.
    NoStart,
}

/// What an app's uninstaller is doing now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Now {
    Waiting,
    Working,
    /// Its own window is open and needs an answer. Holds the window, so Broom can bring it forward.
    Asking(isize),
    Gone,
    Stayed,
}

/// Progress, for the screen shown while apps go.
pub enum Step {
    App(usize, Now),
    Say(String),
    /// How many of the leftovers are done, and how many there are.
    Swept(usize, usize),
}

/// Runs the app's own uninstaller and returns as soon as it's clear how it went. `stop` gives up waiting.
fn uninstall(a: &AppInfo, silent: bool, stop: &AtomicBool, now: &dyn Fn(Now)) -> End {
    if let Place::Store(full, _) = &a.place {
        return if apps::remove_package(full) { End::Gone } else { End::Closed };
    }
    let maker = maker(a);
    let end = run_uninstaller(a, maker, silent, stop, now);
    // Some don't work without their window, so open it.
    if silent && end == End::Closed && [Maker::Nsis, Maker::Inno, Maker::Listed].contains(&maker) { run_uninstaller(a, maker, false, stop, now) } else { end }
}

fn run_uninstaller(a: &AppInfo, maker: Maker, silent: bool, stop: &AtomicBool, now: &dyn Fn(Now)) -> End {
    let (program, args) = command(a, maker, silent, sys::is_admin());
    // Many uninstallers begin by copying themselves to the same temporary folder, so two starting together could run each other's copy.
    static STARTING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let turn = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let mut run = match sys::start(&program, &args) {
        Ok(r) => r,
        Err(sys::NoStart::Refused) => return End::Refused,
        Err(sys::NoStart::Failed(_)) => return End::NoStart,
    };
    if maker == Maker::Nsis {
        // The first part ends once its copy is running.
        let since = Instant::now();
        while run.code().is_none() && since.elapsed() < Duration::from_secs(4) {
            run.working();
            std::thread::sleep(Duration::from_millis(40));
        }
    }
    drop(turn);
    let (started, mut quiet_since, mut asking) = (Instant::now(), None::<Instant>, None);
    let mut gone_since = None::<Instant>;
    loop {
        let working = run.working();
        // The list entry often goes before the last files do, and a few leave the entry behind.
        let unlisted = !apps::still_installed(a);
        if !working && (unlisted || broken(a)) || unlisted && (gone_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(20) || stop.load(Ordering::Relaxed)) {
            return End::Gone;
        }
        if stop.load(Ordering::Relaxed) || started.elapsed() > Duration::from_secs(1800) {
            return End::Stopped;
        }
        // Windows Installer's own window only shows progress.
        let window = if maker == Maker::Msi { None } else { run.window() };
        if window != asking {
            asking = window;
            now(window.map_or(Now::Working, Now::Asking));
        }
        if working {
            quiet_since = None;
        } else {
            // Everything it started has ended. A short wait covers the ones that pass the job on, then the answer is clear.
            let quiet = quiet_since.get_or_insert_with(Instant::now).elapsed();
            let failed = run.code().is_some_and(|c| c != 0) && maker == Maker::Msi;
            if (failed || quiet > Duration::from_secs(if sys::spins() { 8 } else { 4 })) && (maker == Maker::Msi || !run.handed_over()) {
                return End::Closed;
            }
        }
        // Quick at first, when copies are starting and handing over.
        std::thread::sleep(Duration::from_millis(if started.elapsed() < Duration::from_secs(3) { 120 } else { 500 }));
    }
}

/// Where the registry entries of one uninstall are saved. Opening a file from it puts them back.
struct Backup {
    dir: PathBuf,
    count: usize,
}

impl Backup {
    fn new(name: &str) -> Backup {
        let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        Backup { dir: config::data_file("registry-backups").join(format!("{} {} {when}", crate::quarantine::tidy(name), crate::quarantine::today())), count: 0 }
    }

    fn file(&mut self) -> Option<PathBuf> {
        std::fs::create_dir_all(&self.dir).ok()?;
        self.count += 1;
        Some(self.dir.join(format!("{:03}.reg", self.count)))
    }

    fn key(&mut self, hive: Hive, path: &str) -> bool {
        let Some(f) = self.file() else { return false };
        let root = if hive == Hive::User { "HKCU" } else { "HKLM" };
        let view = if hive == Hive::Machine32 { "/reg:32" } else { "/reg:64" };
        let saved = sys::hidden("reg").args(["export", &format!("{root}\\{path}")]).arg(&f).args(["/y", view]).output().is_ok_and(|o| o.status.success());
        saved && f.metadata().is_ok_and(|m| m.len() > 0)
    }

    fn value(&mut self, hive: Hive, path: &str, name: &str, k: &RegKey) -> bool {
        let (Ok(raw), Some(f)) = (k.get_raw_value(name), self.file()) else { return false };
        let kind = raw.vtype.clone() as u32;
        let hex = raw.bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(",");
        let root = if hive == Hive::User { "HKEY_CURRENT_USER" } else { "HKEY_LOCAL_MACHINE" };
        let path = real_path(hive, path);
        let text = format!("Windows Registry Editor Version 5.00\r\n\r\n[{root}\\{path}]\r\n\"{}\"=hex({kind:x}):{hex}\r\n", name.replace('\\', "\\\\").replace('"', "\\\""));
        let bytes: Vec<u8> = [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        std::fs::write(f, bytes).is_ok()
    }
}

#[derive(Default)]
pub struct Outcome {
    pub text: String,
    pub removed: bool,
    /// Found only after the uninstaller ran, so it needs its own yes.
    pub more: Option<Plan>,
    /// How to remove the apps whose own uninstallers didn't work. This needs its own yes too.
    pub direct: Option<Plan>,
}

fn remove_part(p: &Part, backup: &mut Backup, restart: &mut bool) -> bool {
    match &p.what {
        What::Service(n) => {
            if !backup.key(Hive::Machine, &format!("{SERVICES}\\{n}")) {
                return false;
            }
            let sc = |v: &str| sys::hidden("sc").args([v, n]).output().is_ok_and(|o| o.status.success());
            sc("stop");
            let gone = sc("delete");
            // Windows drops a running service from its list at the next restart.
            *restart |= gone && p.what.exists();
            gone || !p.what.exists()
        }
        What::Task(n) => sys::hidden("schtasks").args(["/Delete", "/F", "/TN", n]).output().is_ok_and(|o| o.status.success()),
        What::Key(h, path) => {
            let Some((parent, name)) = path.rsplit_once('\\') else { return false };
            let gone = backup.key(*h, path) && h.write(parent).is_some_and(|k| k.delete_subkey_all(name).is_ok());
            // Drop the publisher's key too once it's empty.
            if let (true, Some((top, brand))) = (gone, parent.rsplit_once('\\').filter(|(t, _)| t.eq_ignore_ascii_case("software"))) {
                let empty = h.read(parent).is_some_and(|k| k.enum_keys().next().is_none() && k.enum_values().next().is_none());
                if empty && !["microsoft", "classes", "clients"].contains(&brand.to_lowercase().as_str()) {
                    let _ = h.write(top).map(|k| k.delete_subkey(brand));
                }
            }
            gone
        }
        What::Value(h, path, name) => h.write(path).is_some_and(|k| backup.value(*h, path, name, &k) && k.delete_value(name).is_ok()),
        What::Folder(f) => {
            disk::remove(f);
            if f.symlink_metadata().is_ok() && sys::is_admin() {
                // Files still in use go when Windows next starts.
                later(f, 0);
                *restart = true;
                return true;
            }
            // Drop the publisher's folder too, if nothing else is in it. This fails harmlessly when something is.
            if let Some(d) = f.parent().filter(|d| disk::is_safe_root(d) || d.parent().is_some_and(|r| r.parent().is_none())) {
                let _ = std::fs::remove_dir(d);
            }
            f.symlink_metadata().is_err()
        }
    }
}

fn later(p: &Path, depth: u8) {
    if p.is_dir() && depth < 40 {
        for (c, m) in disk::children(p) {
            if !disk::is_link(&m) {
                later(&c, depth + 1);
            }
        }
    }
    sys::delete_on_restart(p);
}

/// Whether an app can go without its window. Its uninstaller has to ask when the user is keeping something, or when other apps live inside its folder.
fn may_be_silent(plan: &Plan, n: usize, all: &[AppInfo]) -> bool {
    let a = &plan.apps[n];
    let keeps = plan.parts.iter().any(|p| p.app == n && !p.on && matches!(p.what, What::Folder(_)));
    let shares = a.dir.as_ref().is_some_and(|d| all.iter().any(|o| o.id() != a.id() && o.dir.as_ref().is_some_and(|x| disk::inside(x, d))));
    !keeps && !shares && plain(&a.name) != "steam"
}

/// Whether Broom can safely take an app out without its uninstaller: everything of it sits in a folder of its own.
fn can_go_directly(a: &AppInfo, others: &[&AppInfo]) -> bool {
    let program = split_command(&a.uninstall).0;
    let own = a.dir.as_ref().is_some_and(|d| may_remove(d, others) && disk::inside(Path::new(&program), d));
    own && !a.part && !a.locked && matches!(a.place, Place::Desktop(..)) && maker(a) != Maker::Msi
}

/// Runs the apps' own uninstallers. Ones that need no window go side by side, so five apps don't take five times as long.
fn uninstall_all(plan: &Plan, all: &[AppInfo], admin: bool, stop: &[AtomicBool], say: &(dyn Fn(Step) + Sync)) -> Vec<End> {
    use std::sync::Mutex;
    // A hard drive slows down when several work at once, and without administrator access Windows asks about each one.
    let together = admin && !sys::spins();
    let silent: Vec<bool> = (0..plan.apps.len()).map(|n| may_be_silent(plan, n, all)).collect();
    // Windows Installer, and bundles that use it, only allow one at a time.
    let (mut side, mut main): (Vec<usize>, Vec<usize>) = (0..plan.apps.len()).partition(|n| together && silent[*n] && matches!(maker(&plan.apps[*n]), Maker::Nsis | Maker::Inno));
    side.reverse();
    main.reverse();
    let ends = Mutex::new(vec![End::Gone; plan.apps.len()]);
    let work = |list: &Mutex<Vec<usize>>| {
        loop {
            let next = list.lock().unwrap_or_else(|e| e.into_inner()).pop();
            let Some(n) = next else { return };
            let a = &plan.apps[n];
            if !broken(a) {
                say(Step::App(n, Now::Working));
                let mine: Vec<PathBuf> = plan.parts.iter().filter(|p| p.on && p.app == n && (admin || !p.admin)).filter_map(|p| if let What::Folder(f) = &p.what { Some(f.clone()) } else { None }).collect();
                // Steam games are uninstalled by Steam itself, which lives elsewhere and stays open.
                sys::close_programs_in(&mine);
                let end = uninstall(a, silent[n], &stop[n], &|now| say(Step::App(n, now)));
                ends.lock().unwrap_or_else(|e| e.into_inner())[n] = end;
            }
            let end = ends.lock().unwrap_or_else(|e| e.into_inner())[n].clone();
            say(Step::App(n, if end == End::Gone { Now::Gone } else { Now::Stayed }));
        }
    };
    let (side, main) = (Mutex::new(side), Mutex::new(main));
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| work(&side));
        }
        work(&main);
    });
    ends.into_inner().unwrap_or_else(|e| e.into_inner())
}

/// Carries out an approved plan. Parts of an app stay when that app's uninstaller doesn't finish. `stop` has one switch per app.
pub fn run(plan: &Plan, all: &[AppInfo], stop: &[AtomicBool], say: &(dyn Fn(Step) + Sync)) -> Outcome {
    let admin = sys::is_admin();
    let before = sys::disk_space().0;
    let ticked = |p: &&Part| p.on && (admin || !p.admin);
    let folders: Vec<PathBuf> = plan.parts.iter().filter(ticked).filter_map(|p| if let What::Folder(f) = &p.what { Some(f.clone()) } else { None }).collect();
    let ends = if plan.direct { vec![End::Gone; plan.apps.len()] } else { uninstall_all(plan, all, admin, stop, say) };
    let stayed: Vec<usize> = (0..ends.len()).filter(|n| ends[*n] != End::Gone).collect();
    let name = plan.apps.first().map(|a| a.name.clone()).or(plan.gone.clone()).unwrap_or_default();
    let (mut backup, mut restart, mut stuck, mut done) = (Backup::new(&name), false, vec![], 0);
    let mut parts: Vec<&Part> = plan.parts.iter().filter(ticked).filter(|p| !stayed.contains(&p.app) || plan.apps.is_empty()).collect();
    // An uninstaller can remove the app but leave its line in Windows' list.
    let listed: Vec<Part> = plan.apps.iter().enumerate().filter(|(n, _)| !stayed.contains(n)).filter_map(|(n, a)| list_entry(n, a)).filter(|p| (admin || !p.admin) && !plan.parts.iter().any(|o| o.what == p.what)).collect();
    parts.extend(&listed);
    parts.sort_by_key(|p| match p.what {
        What::Service(_) => 0,
        What::Task(_) => 1,
        What::Folder(_) => 2,
        _ => 3,
    });
    let mut closed = false;
    let total = parts.len();
    for (n, p) in parts.into_iter().enumerate() {
        say(Step::Swept(n, total));
        if !p.what.exists() {
            continue; // its uninstaller already took it
        }
        if matches!(p.what, What::Folder(_)) && !closed {
            closed = true;
            sys::close_programs_in(&folders.iter().filter(|f| plan.parts.iter().any(|p| !stayed.contains(&p.app) && p.what == What::Folder(f.to_path_buf()))).cloned().collect::<Vec<_>>());
        }
        say(Step::Say(format!("Removing {}", p.what.label())));
        if remove_part(p, &mut backup, &mut restart) { done += 1 } else { stuck.push(p.what.label()) }
    }
    say(Step::Swept(total, total));
    let gone: Vec<&AppInfo> = plan.apps.iter().enumerate().filter(|(n, _)| !stayed.contains(n)).map(|x| x.1).collect();
    let list = |v: &[&AppInfo]| v.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
    let mut text = vec![];
    if !gone.is_empty() {
        text.push(format!("Removed {}.", list(&gone)));
    }
    if done > 0 {
        text.push(format!("Swept up {done} leftovers."));
    }
    let removed = !gone.is_empty() || done > 0;
    let freed = sys::disk_space().0.saturating_sub(before);
    if freed >= 1 << 20 {
        text.push(format!("Freed {}.", crate::app::size(freed)));
    }
    for n in &stayed {
        let name = &plan.apps[*n].name;
        text.push(match ends[*n] {
            End::Refused => format!("{name} is still installed because Windows wasn't given permission to remove it."),
            End::NoStart => format!("{name}'s uninstaller wouldn't open, so I left everything of it alone."),
            _ => format!("{name} is still installed because its uninstaller closed without removing it, so I left everything of it alone."),
        });
    }
    if !stuck.is_empty() {
        text.push(format!("I couldn't remove: {}.", stuck.join(", ")));
    }
    if restart {
        text.push("Restart the PC to finish.".into());
    }
    if backup.count > 0 {
        text.push("Removed registry entries are saved, and you can open them from About.".into());
    }
    if text.is_empty() {
        text.push("There was nothing left to remove.".into());
    }
    // The uninstaller may have uncovered or created more. Anything new is shown, not removed.
    let mut more = None;
    if !gone.is_empty() && !restart {
        say(Step::Say("Checking for anything left behind".into()));
        let left: Vec<AppInfo> = gone.into_iter().cloned().collect();
        // What was installed before, minus what just went, still decides which shared parts stay.
        let rest: Vec<AppInfo> = all.iter().filter(|a| !left.iter().any(|l| l.id() == a.id())).cloned().collect();
        let mut p = trace(&left, &rest);
        p.apps.clear();
        p.parts.retain(|x| !plan.parts.iter().any(|o| o.what == x.what));
        p.gone = Some(name.clone());
        p.notes.clear();
        if !p.parts.is_empty() {
            more = Some(p);
        }
    }
    let others: Vec<&AppInfo> = all.iter().filter(|a| !plan.apps.iter().any(|t| t.id() == a.id())).collect();
    let direct: Vec<usize> = stayed.into_iter().filter(|n| ends[*n] != End::Refused && can_go_directly(&plan.apps[*n], &others)).collect();
    let direct = (!direct.is_empty()).then(|| {
        let mut p = Plan { direct: true, notes: vec!["Its own uninstaller didn't remove it. I can take out its files, services and registry entries myself instead.".into()], ..Default::default() };
        for (to, n) in direct.into_iter().enumerate() {
            let a = &plan.apps[n];
            p.apps.push(a.clone());
            p.parts.extend(plan.parts.iter().filter(|x| x.app == n && x.what.exists()).cloned().chain(list_entry(n, a)).map(|x| Part { app: to, ..x }));
        }
        p
    });
    Outcome { text: text.join(" "), removed, more, direct }
}

/// The app's line in Windows' own list of apps, if it's still there.
fn list_entry(app: usize, a: &AppInfo) -> Option<Part> {
    let Place::Desktop(h, key) = &a.place else { return None };
    let what = What::Key(*h, format!("{}\\{key}", apps::UNINSTALL));
    what.exists().then(|| Part { bytes: 0, on: true, admin: what.needs_admin(), what, app })
}

pub fn backups() -> PathBuf {
    config::data_file("registry-backups")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, publisher: &str, uninstall: &str, dir: Option<&str>) -> AppInfo {
        AppInfo::test(name, publisher, uninstall, dir.map(PathBuf::from), Place::Desktop(Hive::User, format!("broom-test {name}")))
    }

    fn print(s: Step) {
        match s {
            Step::App(n, now) => println!("  app {n}: {now:?}"),
            Step::Say(s) => println!("  {s}"),
            Step::Swept(..) => {}
        }
    }

    #[test]
    fn shared_and_personal_folders_are_never_removed() {
        let home = config::home();
        let other = app("Other", "", "", Some("C:\\Program Files\\Suite\\Other"));
        for p in [
            "C:\\", "C:\\Windows", "C:\\Windows\\System32\\x", "C:\\Program Files", "C:\\Program Files\\Common Files", "C:\\Program Files\\WindowsApps", "C:\\Program Files (x86)\\Steam\\steamapps", "C:\\ProgramData",
            "C:\\Users", "C:\\Program Files\\Suite", "C:\\Program Files\\Suite\\Other\\bin2", "D:\\Games",
        ] {
            assert!(!may_remove(Path::new(p), &[&other]), "{p}");
        }
        for p in ["", "Documents", "Documents\\MyApp", "Desktop\\MyApp", "Downloads\\x", "AppData", "AppData\\Local", "AppData\\Roaming\\Microsoft", "AppData\\Local\\Programs", "AppData\\Local\\Temp"] {
            assert!(!may_remove(&home.join(p), &[]), "{p}");
        }
        assert!(may_remove(Path::new("C:\\Program Files\\MyApp"), &[&other]));
        assert!(may_remove(&home.join("AppData\\Roaming\\MyApp"), &[]) && may_remove(&home.join("Desktop\\MyApp.lnk"), &[]));
    }

    #[test]
    fn uninstall_commands_ask_as_little_as_possible() {
        let c = |u: &str, silent, admin| command(&app("x", "", u, None), maker(&app("x", "", u, None)), silent, admin);
        let msi = "MsiExec.exe /I{1BADCCA4-1FD4-4204-AF56-2903D262EC2F}";
        assert_eq!(c(msi, true, true), ("msiexec.exe".into(), "/x {1BADCCA4-1FD4-4204-AF56-2903D262EC2F} /qn /norestart".into()));
        assert!(c(msi, true, false).1.contains("/qb") && c(msi, false, true).1.contains("/qb"));
        assert!(c("\"C:\\G\\Chrome\\Application\\1.2\\Installer\\setup.exe\" --uninstall --system-level", true, true).1.ends_with("--system-level --force-uninstall"));
        assert_eq!(c("\"C:\\Riot Games\\Riot Client\\RiotClientServices.exe\" --uninstall-product=valorant", true, true), ("C:\\Riot Games\\Riot Client\\RiotClientServices.exe".into(), "--uninstall-product=valorant".into()));
    }

    #[test]
    fn commands_without_quotes_still_find_their_program() {
        let dir = std::env::temp_dir().join("broom test path");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Uninstall.exe");
        std::fs::write(&exe, "x").unwrap();
        // A decoy where Windows' own rules would look first.
        std::fs::write(std::env::temp_dir().join("broom"), "x").unwrap();
        let (e, split) = (exe.display().to_string(), |c: String| split_command(&c));
        assert_eq!(split(e.clone()), (e.clone(), String::new()));
        assert_eq!(split(format!("{e} -U \"C:\\a b\"")), (e.clone(), "-U \"C:\\a b\"".into()));
        assert_eq!(split(format!("\"{e}\"  /S")), (e.clone(), "/S".into()));
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_file(std::env::temp_dir().join("broom")).unwrap();
        assert_eq!(split("C:\\Gone App\\un.exe /x".into()), ("C:\\Gone App\\un.exe".into(), "/x".into()));
        assert_eq!(split("Prounstl.exe".into()), ("Prounstl.exe".into(), String::new()));
        assert_eq!(split("%SystemRoot%\\explorer.exe 100%".into()).0, "%SystemRoot%\\explorer.exe", "an odd % is left alone");
        assert!(!split("%SystemRoot%\\explorer.exe".into()).0.contains('%'));
    }

    #[test]
    fn the_task_list_is_read_from_windows_xml() {
        let xml = "<Tasks><!-- \\A &amp; B\\Update --><Task><Exec><Command>\"C:\\x y\\u.exe\"</Command></Exec><Exec><Command>c:\\z.exe</Command></Exec></Task><!-- \\None --><Task></Task></Tasks>";
        assert_eq!(tasks_in(xml), [("\\A & B\\Update".to_string(), "\"C:\\x y\\u.exe\"".to_string()), ("\\A & B\\Update".into(), "c:\\z.exe".into())]);
    }

    #[test]
    fn apps_that_hold_other_apps_or_kept_folders_are_asked_openly() {
        let (steam, game) = (app("Launcher", "", "", Some("C:\\L")), app("Game", "", "", Some("C:\\L\\games\\Game")));
        let mut p = Plan { apps: vec![steam.clone()], ..Default::default() };
        assert!(!may_be_silent(&p, 0, &[steam.clone(), game.clone()]) && may_be_silent(&p, 0, &[steam.clone()]));
        assert!(!can_go_directly(&app("Launcher", "", "C:\\L\\un.exe", Some("C:\\L")), &[&game]));
        p.parts.push(Part { what: What::Folder("C:\\L".into()), bytes: 0, on: false, admin: false, app: 0 });
        assert!(!may_be_silent(&p, 0, &[steam]));
    }

    #[test]
    fn vanguard_goes_with_the_last_game_that_needs_it() {
        let (v, l, g) = (app("VALORANT", "Riot Games, Inc", "", None), app("League of Legends", "Riot Games, Inc", "", None), app("Riot Vanguard", "Riot Games, Inc.", "", None));
        let names = |p: Plan| p.apps.iter().map(|a| a.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(trace(&[v.clone()], &[v.clone(), g.clone()])), ["VALORANT", "Riot Vanguard"]);
        let both = trace(&[v.clone()], &[v.clone(), l.clone(), g.clone()]);
        assert!(both.notes.iter().any(|n| n.contains("League of Legends needs it")), "{:?}", both.notes);
        assert_eq!(names(both), ["VALORANT"]);
        assert_eq!(names(trace(&[v.clone(), l.clone()], &[v, l, g])).len(), 3);
    }

    #[test]
    fn registry_paths_are_matched_by_folder() {
        let d = [PathBuf::from("C:\\Program Files\\App")];
        for (v, want) in [
            ("\"C:\\Program Files\\App\\a.exe\" /svc", true), ("C:\\Program Files\\App\\a.exe -k", true), ("\\??\\C:\\Program Files\\App\\d.sys", true), ("%ProgramFiles%\\App\\x.exe", true),
            ("C:\\Program Files\\App2\\a.exe", false), ("C:\\Windows\\system32\\svchost.exe -k App", false), ("", false), ("App", false),
        ] {
            assert_eq!(points_into(v, &d), want, "{v}");
        }
    }

    /// Prints what uninstalling some of this PC's apps would remove. Changes nothing. Names come from BROOM_TRACE.
    #[test]
    #[ignore]
    fn show_plans() {
        let (all, _) = apps::all();
        for n in std::env::var("BROOM_TRACE").unwrap_or("Google Chrome".into()).split(',') {
            let t = Instant::now();
            let targets: Vec<AppInfo> = all.iter().filter(|a| a.name == n).cloned().collect();
            let p = if targets.is_empty() { trace_gone(n, &all) } else { trace(&targets, &all) };
            println!("\n== {n} ({} apps, {:?})\n   {:?}", p.apps.len(), t.elapsed(), p.notes);
            p.parts.iter().for_each(|x| println!("  [{}] {}: {} ({} MB)", if x.on { 'x' } else { ' ' }, x.what.group(), x.what.label(), x.bytes >> 20));
        }
    }

    /// Installs a harmless pretend app for this user, then uninstalls it for real. Needs administrator rights.
    #[test]
    #[ignore]
    fn a_whole_app_goes_and_its_neighbour_stays() {
        let var = |v: &str| PathBuf::from(std::env::var_os(v).unwrap());
        let (dir, data) = (var("LOCALAPPDATA").join("Programs\\Broomtestapp"), var("APPDATA").join("Broomtestco"));
        let menu = var("APPDATA").join("Microsoft\\Windows\\Start Menu\\Programs\\Broomtestapp.lnk");
        let hkcu = Hive::User.root();
        let tidy = || {
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::remove_dir_all(&data);
            let _ = std::fs::remove_file(&menu);
            let _ = hkcu.delete_subkey_all("SOFTWARE\\Broomtestco");
            let _ = hkcu.delete_subkey_all(format!("{}\\Broomtestapp", apps::UNINSTALL));
            let _ = Hive::User.write("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run").unwrap().delete_value("Broomtestapp");
            let _ = sys::hidden("sc").args(["delete", "broomtestsvc"]).output();
            // The restore below brings back the key without a real service, which sc can't see.
            let _ = sys::hidden("reg").args(["delete", &format!("HKLM\\{SERVICES}\\broomtestsvc"), "/f"]).output();
            let _ = sys::hidden("schtasks").args(["/Delete", "/F", "/TN", "Broomtestapp task"]).output();
        };
        tidy();
        for d in [&dir, &data.join("Broomtestapp"), &data.join("Neighbour")] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("file.txt"), "x").unwrap();
        }
        // A running copy, so closing the app is tested too.
        std::fs::copy(var("SystemRoot").join("System32\\ping.exe"), dir.join("app.exe")).unwrap();
        std::fs::write(&menu, "x").unwrap();
        let exe = dir.join("app.exe").display().to_string();
        let key = format!("HKCU\\{}\\Broomtestapp", apps::UNINSTALL);
        let script = dir.join("remove.exe.cmd");
        std::fs::write(&script, format!("@reg delete \"{key}\" /f >nul\r\n")).unwrap();
        let (k, _) = hkcu.create_subkey(format!("{}\\Broomtestapp", apps::UNINSTALL)).unwrap();
        for (n, v) in [("DisplayName", "Broomtestapp 1.0"), ("Publisher", "Broomtestco"), ("InstallLocation", &dir.display().to_string()), ("UninstallString", &format!("\"{}\"", script.display()))] {
            k.set_value(n, &v).unwrap();
        }
        hkcu.create_subkey("SOFTWARE\\Broomtestco\\Broomtestapp").unwrap().0.set_value("a", &"b").unwrap();
        hkcu.create_subkey("SOFTWARE\\Broomtestco\\Neighbour").unwrap();
        Hive::User.write("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run").unwrap().set_value("Broomtestapp", &format!("\"{exe}\" -x")).unwrap();
        assert!(sys::hidden("sc").args(["create", "broomtestsvc", "start=", "demand", "binPath=", &format!("\"{exe}\" svc")]).status().unwrap().success());
        assert!(sys::hidden("schtasks").args(["/Create", "/F", "/SC", "ONCE", "/ST", "23:59", "/TN", "Broomtestapp task", "/TR", &format!("'{exe}' task")]).status().unwrap().success());
        let mut running = sys::hidden(&exe).args(["-n", "100", "127.0.0.1"]).spawn().unwrap();

        let all = apps::desktop();
        let a = all.iter().find(|a| a.name == "Broomtestapp 1.0").expect("the app is listed").clone();
        let plan = trace(&[a], &all);
        plan.parts.iter().for_each(|p| println!("{} {}", p.on, p.what.label()));
        assert!(plan.parts.iter().all(|p| p.what.label().to_lowercase().contains("broomtest") && !p.what.label().contains("Neighbour")));
        assert!(dir.exists() && data.exists(), "tracing changes nothing");
        let out = run(&plan, &all, &[AtomicBool::new(false)], &print);
        println!("{}", out.text);
        let ended = matches!(running.try_wait(), Ok(Some(_)));
        let _ = running.kill();
        let service = Hive::Machine.read(&format!("{SERVICES}\\broomtestsvc")).is_some();
        let task = What::Task("\\Broomtestapp task".into()).exists();
        let value = What::Value(Hive::User, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run".into(), "Broomtestapp".into()).exists();
        let (key, neighbour) = (Hive::User.read("SOFTWARE\\Broomtestco\\Broomtestapp").is_some(), Hive::User.read("SOFTWARE\\Broomtestco\\Neighbour").is_some());
        let left = [dir.exists(), data.join("Broomtestapp").exists(), menu.exists(), service, task, value, key];
        let kept = data.join("Neighbour\\file.txt").exists() && neighbour;
        // Putting a saved value back proves the backup works.
        let saved = std::fs::read_dir(backups()).unwrap().flatten().map(|d| d.path()).filter(|p| name_of(p).starts_with("Broomtestapp")).collect::<Vec<_>>();
        for f in saved.iter().flat_map(|d| disk::children(d)).map(|x| x.0) {
            assert!(sys::hidden("reg").arg("import").arg(&f).output().unwrap().status.success(), "{f:?}");
        }
        let back = Hive::User.read("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run").unwrap().get_value::<String, _>("Broomtestapp").ok();
        let back_key = Hive::User.read("SOFTWARE\\Broomtestco\\Broomtestapp").is_some();
        saved.iter().for_each(|d| drop(std::fs::remove_dir_all(d)));
        tidy();
        assert_eq!(left, [false; 7], "folder, data, shortcut, service, task, startup entry, key");
        assert!(kept && ended && out.more.is_none(), "neighbour kept {kept}, program closed {ended}");
        assert!(back == Some(format!("\"{exe}\" -x")) && back_key, "restored {back:?} {back_key}");
    }
}
