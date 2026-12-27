//! Windows apps: ones that haven't been opened in a long time, and preinstalled extras.
use crate::{disk, sys};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use winreg::{RegKey, enums::*};

const UNUSED_DAYS: u64 = 180;

#[derive(Clone)]
pub struct Unused {
    pub name: String,
    pub note: String,
    pub bytes: u64,
    uninstall: String,
    publisher: String,
    dir: PathBuf,
}

/// Something an uninstalled app left behind.
pub struct Leftover {
    pub path: PathBuf,
    pub bytes: u64,
    pub on: bool,
}

pub struct Extra {
    pub name: &'static str,
    pub note: &'static str,
    pub on: bool,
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

fn installed_packages() -> Vec<String> {
    let out = sys::hidden("powershell").args(["-NoProfile", "-Command", "Get-AppxPackage | ForEach-Object Name"]).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).lines().map(|l| l.trim().to_lowercase()).collect()).unwrap_or_default()
}

pub fn extras() -> Vec<Extra> {
    let have = installed_packages();
    EXTRAS
        .iter()
        .filter(|e| have.contains(&e.0.to_lowercase()))
        .map(|&(_, name, note)| Extra { name, note, on: false })
        .collect()
}

/// Removes one app for this user. True when Windows no longer lists it.
pub fn remove_extra(name: &str) -> bool {
    let Some(e) = EXTRAS.iter().find(|e| e.1 == name) else { return false };
    let script = format!("Get-AppxPackage -Name '{}' | Remove-AppxPackage", e.0);
    let _ = sys::hidden("powershell").args(["-NoProfile", "-Command", &script]).output();
    let have = installed_packages();
    !have.is_empty() && !have.contains(&e.0.to_lowercase())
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
    let dir = text("InstallLocation").map(PathBuf::from).or_else(from_icon)?;
    // A shared folder such as C:\Program Files or C:\Windows says nothing about one app.
    let shared = dir.components().count() < 4 && dir.parent().is_none_or(|p| p.parent().is_none());
    (dir.is_dir() && !shared && !dir.starts_with(std::env::var_os("SystemRoot").unwrap_or_default())).then_some(dir)
}

const UNINSTALL: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
const PLACES: [(winreg::HKEY, u32); 3] = [
    (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY),
    (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY),
    (HKEY_CURRENT_USER, KEY_READ),
];

fn installed_names() -> Vec<String> {
    let mut out = vec![];
    for (root, flags) in PLACES {
        let Ok(list) = RegKey::predef(root).open_subkey_with_flags(UNINSTALL, flags) else { continue };
        out.extend(list.enum_keys().flatten().filter_map(|id| list.open_subkey(id).ok()?.get_value::<String, _>("DisplayName").ok()));
    }
    out
}

/// "Packet Tracer 9.0.0 64Bit" and "PacketTracer" both become "packettracer".
fn plain(name: &str) -> String {
    name.to_lowercase()
        .split(|c: char| c.is_whitespace() || "()-_,".contains(c))
        .filter(|w| !w.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit()) && !["x64", "x86", "inc", "ltd", "llc", "corporation"].contains(w))
        .flat_map(|w| w.chars().filter(|c| c.is_alphanumeric()))
        .collect()
}

/// Exact names only. A near match could belong to another app, so it isn't listed.
fn is_leftover(folder: &str, parent: &str, app: &str, publisher: &str) -> bool {
    let (f, p, a, v) = (plain(folder), plain(parent), plain(app), plain(publisher));
    // Many apps keep data in Publisher\App, where App drops the publisher's name.
    let short = a.strip_prefix(&v).filter(|s| !v.is_empty() && s.len() >= 3);
    a.len() >= 3 && f != v && (f == a || !v.is_empty() && p == v && (Some(f.as_str()) == short))
}

/// None while the app is still installed.
pub fn leftovers(app: &Unused) -> Option<Vec<Leftover>> {
    let names = installed_names();
    // Another version of the same app would share these folders.
    if names.iter().any(|n| *n == app.name || plain(n) == plain(&app.name)) {
        return None;
    }
    let mut found: Vec<PathBuf> = vec![];
    let var = |v: &str| std::env::var_os(v).map(PathBuf::from);
    let low = var("LOCALAPPDATA").and_then(|l| l.parent().map(|p| p.join("LocalLow")));
    let programs = var("LOCALAPPDATA").map(|l| l.join("Programs"));
    for base in [var("APPDATA"), var("LOCALAPPDATA"), low, programs, var("ProgramData"), var("ProgramFiles"), var("ProgramFiles(x86)")].into_iter().flatten() {
        let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        for (p, m) in disk::children(&base) {
            if !m.is_dir() || disk::is_link(&m) {
                continue;
            }
            if is_leftover(&name(&p), "", &app.name, &app.publisher) {
                found.push(p);
            } else if plain(&name(&p)) == plain(&app.publisher) {
                found.extend(
                    disk::children(&p).into_iter().filter(|(c, m)| m.is_dir() && is_leftover(&name(c), &name(&p), &app.name, &app.publisher)).map(|x| x.0),
                );
            }
        }
    }
    if app.dir.is_dir() && is_leftover(&app.dir.file_name().unwrap_or_default().to_string_lossy(), "", &app.name, &app.publisher) {
        found.push(app.dir.clone());
    }
    for menu in [var("APPDATA"), var("ProgramData")].into_iter().flatten().map(|d| d.join("Microsoft\\Windows\\Start Menu\\Programs")) {
        found.extend(disk::children(&menu).into_iter().map(|x| x.0).filter(|p| plain(&p.file_stem().unwrap_or_default().to_string_lossy()) == plain(&app.name)));
    }
    found.sort();
    found.dedup();
    found.retain(|p| disk::is_safe_root(p));
    Some(found.into_iter().map(|path| Leftover { bytes: disk::measure(&path, &Default::default()).bytes, path, on: true }).collect())
}

pub fn unused() -> Vec<Unused> {
    // Parts other programs rely on. Nobody opens these, so "never opened" means nothing.
    const PARTS: [&str; 17] = [
        "redistributable", "runtime", "driver", "sdk", "update", "webview", "framework", "library", "tools for", "launcher prerequisites",
        "antivirus", "security", "service", "host", "python", "git", "java",
    ];
    let opened = last_opened();
    if opened.is_empty() {
        return vec![]; // history is off, so nothing can be said
    }
    let mut out: Vec<Unused> = vec![];
    for (root, flags) in PLACES {
        let Ok(list) = RegKey::predef(root).open_subkey_with_flags(UNINSTALL, flags) else { continue };
        for id in list.enum_keys().flatten() {
            let Ok(k) = list.open_subkey(&id) else { continue };
            let (Ok(name), Ok(uninstall)) = (k.get_value::<String, _>("DisplayName"), k.get_value::<String, _>("UninstallString")) else { continue };
            let hidden = k.get_value::<u32, _>("SystemComponent").is_ok_and(|v| v == 1) || k.get_value::<String, _>("ParentKeyName").is_ok();
            let low = name.to_lowercase();
            if hidden || low == "broom" || PARTS.iter().any(|p| low.contains(p)) || out.iter().any(|a| a.name == name) {
                continue;
            }
            let Some(dir) = folder_of(&k) else { continue };
            let prefix = format!("{}\\", dir.to_string_lossy().trim_end_matches('\\').to_lowercase());
            let Some(last) = opened.iter().filter(|(p, _)| p.starts_with(&prefix)).map(|x| *x.1).max() else {
                continue; // no record either way, so don't accuse it
            };
            let days = SystemTime::now().duration_since(last).unwrap_or_default().as_secs() / 86400;
            if last > SystemTime::UNIX_EPOCH && days >= UNUSED_DAYS {
                let bytes = k.get_value::<u32, _>("EstimatedSize").map_or(0, |kb| kb as u64 * 1024);
                out.push(Unused { name, note: format!("Last opened about {} months ago", days / 30), bytes, uninstall, publisher: k.get_value("Publisher").unwrap_or_default(), dir });
            }
        }
    }
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    out
}

/// Starts the app's own uninstaller, the same one Windows Settings uses.
pub fn uninstall(app: &Unused) -> bool {
    // The outer quotes are for cmd, which then reads the command exactly as the app registered it.
    sys::hidden("cmd").raw_arg(format!("/D /S /C \"{}\"", app.uninstall)).spawn().is_ok()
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
        assert!(!remove_extra("Microsoft Store"));
    }

    /// Prints what this PC would show. Changes nothing.
    #[test]
    #[ignore]
    fn show_this_pc() {
        unused().iter().for_each(|a| println!("unused: {} | {} | {} MB", a.name, a.note, a.bytes >> 20));
        extras().iter().for_each(|e| println!("extra: {}", e.name));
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
