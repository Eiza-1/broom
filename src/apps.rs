//! Windows apps: everything installed, with icons and when each was last opened, plus preinstalled extras.
use crate::names::Known;
use crate::{disk, sys};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use winreg::{RegKey, enums::*};

const UNUSED_DAYS: u64 = 180;

pub type Picture = (usize, usize, Vec<u8>);

/// The parts of the registry Broom reads and cleans.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hive {
    Machine,
    /// Where 32-bit programs write.
    Machine32,
    User,
}

impl Hive {
    pub const ALL: [Hive; 3] = [Hive::Machine, Hive::Machine32, Hive::User];
    fn view(self) -> u32 {
        match self {
            Hive::Machine => KEY_WOW64_64KEY,
            Hive::Machine32 => KEY_WOW64_32KEY,
            Hive::User => 0,
        }
    }
    pub fn root(self) -> RegKey {
        RegKey::predef(if self == Hive::User { HKEY_CURRENT_USER } else { HKEY_LOCAL_MACHINE })
    }
    pub fn read(self, path: &str) -> Option<RegKey> {
        self.root().open_subkey_with_flags(path, KEY_READ | self.view()).ok()
    }
    pub fn write(self, path: &str) -> Option<RegKey> {
        self.root().open_subkey_with_flags(path, KEY_ALL_ACCESS | self.view()).ok()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// Listed in the registry, with its own uninstaller.
    Desktop(Hive, String),
    /// A Microsoft Store style package: full name, then family name.
    Store(String, String),
}

#[derive(Clone, Debug)]
pub struct AppInfo {
    pub name: String,
    pub publisher: String,
    /// 0 when unknown.
    pub bytes: u64,
    pub dir: Option<PathBuf>,
    pub uninstall: String,
    pub quiet: Option<String>,
    pub place: Place,
    pub last: Option<SystemTime>,
    /// Runtimes, drivers and similar, which other programs rely on.
    pub part: bool,
    /// Windows or its maker doesn't allow removing it.
    pub locked: bool,
    icon: Option<(PathBuf, i32)>,
    /// Colour behind a Store icon, for the ones drawn in plain white.
    tile: Option<[u8; 3]>,
}

impl AppInfo {
    #[cfg(test)]
    pub fn test(name: &str, publisher: &str, uninstall: &str, dir: Option<PathBuf>, place: Place) -> AppInfo {
        AppInfo { name: name.into(), publisher: publisher.into(), bytes: 0, dir, uninstall: uninstall.into(), quiet: None, place, last: None, part: false, locked: false, icon: None, tile: None }
    }
    pub fn id(&self) -> String {
        match &self.place {
            Place::Desktop(h, k) => format!("{h:?} {k}"),
            Place::Store(full, _) => full.clone(),
        }
    }
    pub fn known(&self) -> Known {
        Known { name: self.name.clone(), publisher: self.publisher.clone(), part: self.part || self.locked }
    }
    fn idle_days(&self) -> Option<u64> {
        self.last.map(|t| SystemTime::now().duration_since(t).unwrap_or_default().as_secs() / 86400)
    }
    /// Only when Windows has a record of it being opened long ago. No record proves nothing.
    pub fn unused(&self) -> bool {
        !self.part && !self.locked && self.idle_days().is_some_and(|d| d >= UNUSED_DAYS)
    }
    pub fn note(&self) -> String {
        let when = match self.idle_days() {
            _ if self.locked => "Part of Windows. Can't be removed".into(),
            _ if self.part => "Other programs may need this".into(),
            None => String::new(),
            Some(0) => "Opened today".into(),
            Some(1) => "Opened yesterday".into(),
            Some(d @ 2..=59) => format!("Opened {d} days ago"),
            Some(d) => format!("Last opened about {} months ago", d / 30),
        };
        [self.publisher.trim_end_matches('.'), &when].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(". ")
    }
}

pub struct Extra {
    pub name: &'static str,
    pub note: &'static str,
    pub on: bool,
    /// For its icon.
    pub app: AppInfo,
}

/// Preinstalled extras that Windows works fine without. All can be reinstalled from the Microsoft Store.
/// Sticky Notes is left out because removing it deletes the notes.
const EXTRAS: [(&str, &str, &str); 27] = [
    ("Microsoft.549981C3F5F10", "Cortana", "Retired assistant"),
    ("Clipchamp.Clipchamp", "Clipchamp", "Video editor"),
    ("Microsoft.Copilot", "Copilot", "AI assistant app"),
    ("Microsoft.Windows.DevHome", "Dev Home", "Retired developer dashboard"),
    ("Microsoft.WindowsFeedbackHub", "Feedback Hub", "Sends feedback to Microsoft"),
    ("MicrosoftCorporationII.MicrosoftFamily", "Family", "Parental controls app"),
    ("Microsoft.GetHelp", "Get Help", "Microsoft support app"),
    ("Microsoft.WindowsMaps", "Maps", "Retired maps app"),
    ("microsoft.windowscommunicationsapps", "Mail and Calendar", "Retired. Replaced by Outlook"),
    ("Microsoft.MicrosoftOfficeHub", "Microsoft 365", "Office launcher. Doesn't remove Word or Excel"),
    ("Microsoft.Todos", "Microsoft To Do", "Lists stay in your Microsoft account"),
    ("Microsoft.MixedReality.Portal", "Mixed Reality Portal", "For retired VR headsets"),
    ("Microsoft.BingNews", "News", "News feed"),
    ("Microsoft.Office.OneNote", "OneNote for Windows 10", "Retired version"),
    ("Microsoft.OutlookForWindows", "Outlook (new)", "Free email app. Keep it if you read email there"),
    ("Microsoft.MSPaint", "Paint 3D", "Retired. Doesn't remove Paint"),
    ("Microsoft.People", "People", "Retired contacts app"),
    ("Microsoft.YourPhone", "Phone Link", "Connects your phone to the PC"),
    ("Microsoft.PowerAutomateDesktop", "Power Automate", "Automation tool"),
    ("MicrosoftCorporationII.QuickAssist", "Quick Assist", "Remote help tool"),
    ("Microsoft.SkypeApp", "Skype", "Retired"),
    ("Microsoft.MicrosoftSolitaireCollection", "Solitaire", "Card games with ads"),
    ("Microsoft.StartExperiencesApp", "Start Experiences", "News feed for Widgets"),
    ("MSTeams", "Teams", "Keep it if you use it for work or school"),
    ("Microsoft.Getstarted", "Tips", "Windows tips"),
    ("Microsoft.BingWeather", "Weather", "Weather app"),
    ("king.com.CandyCrushSaga", "Candy Crush", "Game"),
];

/// One installed Store package.
struct Package {
    name: String,
    full: String,
    family: String,
    dir: PathBuf,
    fixed: bool,
    system: bool,
    /// The name on the Start menu. Empty for background parts.
    shown: String,
}

fn packages() -> Vec<Package> {
    // Tabs can't appear in any of these fields.
    const SCRIPT: &str = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $n=@{}; Get-StartApps | Where-Object {$_.AppID -match '!'} | ForEach-Object { $f=$_.AppID.Split('!')[0]; if(-not $n[$f]){$n[$f]=$_.Name} }; \
        Get-AppxPackage | Where-Object {-not $_.IsFramework} | ForEach-Object { @($_.Name,$_.PackageFullName,$_.PackageFamilyName,$_.InstallLocation,$_.NonRemovable,$_.SignatureKind,$n[$_.PackageFamilyName]) -join \"`t\" }";
    let Ok(out) = sys::hidden("powershell").args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT]).output() else { return vec![] };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.trim_start_matches('\u{feff}').split('\t').collect();
            let [name, full, family, dir, fixed, kind, shown] = f[..] else { return None };
            Some(Package { name: name.into(), full: full.into(), family: family.into(), dir: dir.into(), fixed: fixed == "True", system: kind == "System", shown: shown.trim().into() })
        })
        .collect()
}

/// The text between two marks, for the few values needed from an app's manifest.
fn between<'a>(s: &'a str, from: &str, to: &str) -> Option<&'a str> {
    let s = &s[s.find(from)? + from.len()..];
    Some(&s[..s.find(to)?])
}

fn store_app(p: &Package, opened: &HashMap<String, SystemTime>) -> AppInfo {
    let xml = std::fs::read_to_string(p.dir.join("AppxManifest.xml")).unwrap_or_default();
    let publisher = between(&xml, "<PublisherDisplayName>", "</").filter(|s| !s.starts_with("ms-resource")).unwrap_or_default().replace("&amp;", "&");
    let logo = between(&xml, "Square44x44Logo=\"", "\"").or_else(|| between(&xml, "<Logo>", "</"));
    let hex = between(&xml, "BackgroundColor=\"#", "\"").and_then(|h| u32::from_str_radix(h, 16).ok()).map(|v| [(v >> 16) as u8, (v >> 8) as u8, v as u8]);
    let family = format!("{}!", p.family.to_lowercase());
    const NEEDED: [&str; 5] = ["microsoft.windowsstore", "microsoft.desktopappinstaller", "microsoft.sechealthui", "microsoft.storepurchaseapp", "microsoft.microsoftedge"];
    let low = p.name.to_lowercase();
    AppInfo {
        name: if p.shown.is_empty() { p.name.clone() } else { p.shown.clone() },
        publisher,
        bytes: 0,
        dir: Some(p.dir.clone()),
        uninstall: String::new(),
        quiet: None,
        place: Place::Store(p.full.clone(), p.family.clone()),
        last: opened.iter().filter(|(k, _)| k.starts_with(&family)).map(|x| *x.1).max().filter(|t| *t > SystemTime::UNIX_EPOCH),
        part: false,
        locked: p.fixed || NEEDED.iter().any(|n| low.starts_with(n)),
        icon: logo.map(|l| (p.dir.join(l), 0)),
        tile: hex,
    }
}

/// The real file behind a manifest logo, which comes in several sizes with longer names.
fn logo_file(named: &Path) -> Option<PathBuf> {
    let stem = named.file_stem()?.to_string_lossy().to_lowercase();
    let mut files: Vec<(usize, PathBuf)> = disk::children(named.parent()?)
        .into_iter()
        .filter_map(|(p, _)| {
            let n = p.file_name()?.to_string_lossy().to_lowercase();
            if !n.starts_with(&stem) || !n.ends_with(".png") || n.contains("contrast") || n.contains("lightunplated") {
                return None;
            }
            let order = ["targetsize-48", "targetsize-64", "scale-200", "scale-150", "scale-100", "targetsize-32", "scale-400"];
            Some((order.iter().position(|o| n.contains(o)).unwrap_or(9), p))
        })
        .collect();
    files.sort();
    files.into_iter().next().map(|f| f.1)
}

/// Reads one app's icon. Slow on a hard drive, so it's only asked for when the app is on screen.
pub fn icon(app: &AppInfo) -> Option<Picture> {
    if let Place::Store(..) = app.place {
        let file = logo_file(&app.icon.as_ref()?.0)?;
        let img = image::open(file).ok()?.thumbnail(48, 48).to_rgba8();
        let (w, h) = (img.width() as usize, img.height() as usize);
        let mut px = img.into_raw();
        let solid = |p: &&[u8; 4]| p[3] > 100;
        let white = px.as_chunks::<4>().0.iter().filter(solid).all(|p| p[..3].iter().all(|c| *c > 225));
        if white {
            // A white drawing would vanish on a light page.
            let back = app.tile.unwrap_or([0, 103, 192]);
            for p in px.as_chunks_mut::<4>().0 {
                let a = p[3] as u32;
                for c in 0..3 {
                    p[c] = ((p[c] as u32 * a + back[c] as u32 * (255 - a)) / 255) as u8;
                }
                p[3] = 255;
            }
        }
        return Some((w, h, px));
    }
    if let Some(p) = app.icon.as_ref().and_then(|(f, i)| sys::icon(f, *i)) {
        return Some(p);
    }
    // No icon listed: use the program itself, or the copy Windows Installer keeps.
    let name = plain(&app.name);
    let mut found: Vec<PathBuf> = app.dir.iter().flat_map(|d| [d.clone(), d.join("bin")]).flat_map(|d| disk::children(&d)).map(|x| x.0).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))).collect();
    found.retain(|p| !p.to_string_lossy().to_lowercase().contains("unins"));
    found.sort_by_key(|p| !plain(&p.file_stem().unwrap_or_default().to_string_lossy()).starts_with(&name.chars().take(4).collect::<String>()));
    if let Place::Desktop(_, key) = &app.place {
        if key.starts_with('{') {
            let kept = PathBuf::from(std::env::var_os("SystemRoot")?).join("Installer").join(key);
            found.extend(disk::children(&kept).into_iter().map(|x| x.0));
        }
    }
    found.iter().take(4).find_map(|p| sys::icon(p, 0))
}

/// Finds which of the usual extras are installed.
fn extras_in(packages: &[Package], opened: &HashMap<String, SystemTime>) -> Vec<Extra> {
    EXTRAS
        .iter()
        .filter_map(|&(id, name, note)| {
            let p = packages.iter().find(|p| p.name.eq_ignore_ascii_case(id))?;
            Some(Extra { name, note, on: false, app: store_app(p, opened) })
        })
        .collect()
}

pub fn remove_package(full: &str) -> bool {
    if full.is_empty() || !full.chars().all(|c| c.is_ascii_alphanumeric() || "._-~".contains(c)) {
        return false;
    }
    // Removes and checks in one go, because starting PowerShell twice takes longer than the removal.
    let script = format!("Remove-AppxPackage -Package '{full}'; @(Get-AppxPackage | Where-Object PackageFullName -eq '{full}').Count");
    sys::hidden("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
}

pub fn package_installed(full: &str) -> bool {
    let script = format!("@(Get-AppxPackage | Where-Object PackageFullName -eq '{}').Count", full.replace('\'', ""));
    // Anything but a clear "0" counts as still here.
    sys::hidden("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output().map_or(true, |o| String::from_utf8_lossy(&o.stdout).trim() != "0")
}

fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a' + 13) % 26) + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A' + 13) % 26) + b'A') as char,
            _ => c,
        })
        .collect()
}

/// Programs opened from Start, the taskbar or Explorer, with the last time. Windows keeps this list itself.
fn last_opened() -> HashMap<String, SystemTime> {
    const KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\UserAssist\\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\\Count";
    let mut out = HashMap::new();
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(KEY) else { return out };
    for (name, value) in key.enum_values().flatten() {
        let Some(raw) = value.bytes.get(60..68).and_then(|b| b.try_into().ok()) else { continue };
        let ticks = u64::from_le_bytes(raw); // 100 ns units since 1601
        let Some(secs) = (ticks / 10_000_000).checked_sub(11_644_473_600) else { continue };
        let mut path = rot13(&name).to_lowercase();
        for (id, var) in [
            ("{6d809377-6af0-444b-8957-a3773f02200e}", "ProgramFiles"),
            ("{7c5a40ef-a0fb-4bfc-874a-c0f2e0b9fa8e}", "ProgramFiles(x86)"),
            ("{f38bf404-1d43-42f2-9305-67de0b28fc23}", "SystemRoot"),
        ] {
            if let (true, Ok(v)) = (path.starts_with(id), std::env::var(var)) {
                path = path.replacen(id, &v.to_lowercase(), 1);
            }
        }
        out.insert(path, SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
    }
    out
}

fn folder_of(k: &RegKey) -> Option<PathBuf> {
    let text = |n: &str| k.get_value::<String, _>(n).ok().map(|s| s.trim().trim_matches('"').to_string()).filter(|s| !s.is_empty());
    let from_icon = || {
        let icon = text("DisplayIcon")?;
        let exe = PathBuf::from(icon.rsplit_once(',').map_or(icon.as_str(), |x| x.0).trim_matches('"'));
        (exe.extension()?.eq_ignore_ascii_case("exe")).then(|| exe.parent().map(Path::to_path_buf))?
    };
    // The uninstaller's folder is the app's own only when the file is named like one. Launchers and Windows Installer also uninstall.
    let from_uninstaller = || {
        let exe = program_in(&text("UninstallString")?)?;
        exe.file_name()?.to_string_lossy().to_lowercase().starts_with("unins").then(|| exe.parent().map(Path::to_path_buf))?
    };
    let dir = text("InstallLocation").map(PathBuf::from).filter(|d| d.is_dir()).or_else(from_icon).or_else(from_uninstaller)?;
    // A shared folder such as C:\Program Files or C:\Windows says nothing about one app.
    let shared = dir.components().count() < 4 && dir.parent().is_none_or(|p| p.parent().is_none());
    (dir.is_dir() && !shared && !dir.starts_with(std::env::var_os("SystemRoot").unwrap_or_default())).then_some(dir)
}

/// The program at the start of a command line.
pub fn program_in(command: &str) -> Option<PathBuf> {
    let c = command.trim();
    if let Some(r) = c.strip_prefix('"') {
        return r.split('"').next().map(PathBuf::from);
    }
    let end = c.to_ascii_lowercase().find(".exe")? + 4;
    c.get(..end).map(PathBuf::from)
}

pub const UNINSTALL: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";

fn desktop_apps(opened: &HashMap<String, SystemTime>) -> Vec<AppInfo> {
    // Nobody opens these, so "never opened" means nothing.
    const PARTS: [&str; 20] = [
        "redistributable", "runtime", "driver", "sdk", "update health", "webview", "framework", "library", "tools for", "launcher prerequisites", "antivirus", "security", "service", "host", "python", "git", "java",
        "maintenance", "anticheat", "physx",
    ];
    let mut out: Vec<AppInfo> = vec![];
    for hive in Hive::ALL {
        let Some(list) = hive.read(UNINSTALL) else { continue };
        for id in list.enum_keys().flatten() {
            let Ok(k) = list.open_subkey(&id) else { continue };
            let text = |n: &str| k.get_value::<String, _>(n).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            let yes = |n: &str| k.get_value::<u32, _>(n).is_ok_and(|v| v == 1);
            let (Some(name), Some(uninstall)) = (text("DisplayName"), text("UninstallString")) else { continue };
            if yes("SystemComponent") || text("ParentKeyName").is_some() || name.eq_ignore_ascii_case("broom") || out.iter().any(|a| a.name == name) {
                continue;
            }
            let dir = folder_of(&k);
            let last = dir.as_ref().and_then(|d| {
                let prefix = format!("{}\\", d.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase());
                opened.iter().filter(|(p, _)| p.starts_with(&prefix)).map(|x| *x.1).max()
            });
            let low = name.to_lowercase();
            let icon = text("DisplayIcon").map(|i| {
                let i = i.replace('"', "");
                match i.rsplit_once(',').and_then(|(f, n)| Some((f.trim().to_string(), n.trim().parse().ok()?))) {
                    Some((f, n)) => (PathBuf::from(f), n),
                    None => (PathBuf::from(i), 0),
                }
            });
            out.push(AppInfo {
                publisher: text("Publisher").unwrap_or_default(),
                bytes: k.get_value::<u32, _>("EstimatedSize").map_or(0, |kb| kb as u64 * 1024),
                quiet: text("QuietUninstallString"),
                place: Place::Desktop(hive, id),
                last: last.filter(|t| *t > SystemTime::UNIX_EPOCH),
                part: PARTS.iter().any(|p| low.contains(p)),
                locked: yes("NoRemove"),
                tile: None,
                name,
                dir,
                uninstall,
                icon,
            });
        }
    }
    out
}

fn sorted(mut v: Vec<AppInfo>) -> Vec<AppInfo> {
    v.sort_by_key(|a| a.name.to_lowercase());
    v
}

/// The quick half of the list, straight from the registry.
pub fn desktop() -> Vec<AppInfo> {
    sorted(desktop_apps(&last_opened()))
}

/// Everything, including Store apps, plus the preinstalled extras. Asking Windows about Store apps takes a few seconds.
pub fn all() -> (Vec<AppInfo>, Vec<Extra>) {
    let opened = last_opened();
    let (packages, mut apps) = (packages(), desktop_apps(&opened));
    apps.extend(packages.iter().filter(|p| !p.system && !p.shown.is_empty()).map(|p| store_app(p, &opened)));
    (sorted(apps), extras_in(&packages, &opened))
}

pub fn still_installed(app: &AppInfo) -> bool {
    match &app.place {
        Place::Desktop(h, key) => h.read(&format!("{UNINSTALL}\\{key}")).is_some_and(|k| k.get_value::<String, _>("DisplayName").is_ok()),
        Place::Store(full, _) => package_installed(full),
    }
}

/// "Packet Tracer 9.0.0 64Bit" and "PacketTracer" both become "packettracer".
pub fn plain(name: &str) -> String {
    name.to_lowercase()
        .split(|c: char| c.is_whitespace() || "()-_,".contains(c))
        .filter(|w| !w.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit()) && !["x64", "x86", "inc", "inc.", "ltd", "llc", "corporation"].contains(w))
        .flat_map(|w| w.chars().filter(|c| c.is_alphanumeric()))
        .collect()
}

/// Exact names only. A near match could belong to another app, so it isn't listed.
pub fn is_leftover(folder: &str, parent: &str, app: &str, publisher: &str) -> bool {
    let app = app.split(" (").next().unwrap_or(app);
    let (f, p, a, v) = (plain(folder), plain(parent), plain(app), plain(publisher));
    // Many apps keep data in Publisher\App, where App drops the publisher's name.
    let short = a.strip_prefix(&v).filter(|s| !v.is_empty() && s.len() >= 3);
    a.len() >= 3 && f != v && (f == a || !v.is_empty() && p == v && (Some(f.as_str()) == short))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debloat_never_lists_things_windows_needs() {
        for keep in ["store", "edge", "webview", "terminal", "calculator", "photos", "notepad", "camera", "stickynotes", "xboxidentity", "winget"] {
            assert!(EXTRAS.iter().all(|e| !e.0.to_lowercase().contains(keep)), "{keep}");
        }
        assert!(EXTRAS.iter().all(|e| e.0.chars().all(|c| c.is_alphanumeric() || c == '.')));
        assert!(!remove_package("x'; Get-Process") && !remove_package(""));
    }

    /// Prints what this PC would show. Changes nothing.
    #[test]
    #[ignore]
    fn show_this_pc() {
        let t = std::time::Instant::now();
        let quick = desktop();
        println!("{} desktop apps in {:?}", quick.len(), t.elapsed());
        let (apps, extras) = all();
        println!("{} apps in {:?}", apps.len(), t.elapsed());
        let t = std::time::Instant::now();
        for a in &apps {
            println!("{}{}{} | {} | {} MB | {:?}", if icon(a).is_some() { "" } else { "[no icon] " }, if a.unused() { "[unused] " } else { "" }, a.name, a.note(), a.bytes >> 20, a.dir);
        }
        println!("icons in {:?}", t.elapsed());
        extras.iter().for_each(|e| println!("extra: {}", e.name));
    }

    #[test]
    fn finds_the_program_in_a_command() {
        assert_eq!(program_in("\"C:\\A b\\u.exe\" /S"), Some("C:\\A b\\u.exe".into()));
        assert_eq!(program_in("C:\\A b\\Unins.EXE /x \"y.exe\""), Some("C:\\A b\\Unins.EXE".into()));
        assert_eq!(program_in("rundll32 x"), None);
    }

    #[test]
    fn leftovers_need_an_exact_name() {
        let app = "Cisco Packet Tracer 9.0.0 64Bit";
        assert!(is_leftover("Cisco Packet Tracer", "", app, "Cisco Systems, Inc."));
        assert!(is_leftover("Packet Tracer", "Cisco", app, "Cisco"));
        for (folder, parent) in [("Cisco", ""), ("Packet Tracer", ""), ("Packet", "Cisco"), ("Webex", "Cisco"), ("Microsoft", ""), ("", "")] {
            assert!(!is_leftover(folder, parent, app, "Cisco"), "{folder}");
        }
        assert!(!is_leftover("Google", "", "Google Chrome", "Google LLC"));
        assert!(!is_leftover("Google", "", "Google", "Google LLC")); // a shared publisher folder
        assert!(!is_leftover("Go", "", "Go", "x"));
    }

    #[test]
    fn decodes_windows_history_names() {
        assert_eq!(rot13("P:\\Ncc\\n.rkr"), "C:\\App\\a.exe");
    }
}
