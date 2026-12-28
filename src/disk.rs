//! Measuring and deleting. Both use the same walk, so a scan reports exactly what a clean would remove.
use rayon::prelude::*;
use std::fs::{self, Metadata};
use std::ops::Add;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

#[cfg(windows)]
mod attr {
    pub const READONLY: u32 = 0x1;
    pub const SPARSE: u32 = 0x200;
    pub const REPARSE: u32 = 0x400;
    pub const COMPRESSED: u32 = 0x800;
    pub const OFFLINE: u32 = 0x1000;
    /// Cloud files that would download if read.
    pub const RECALL: u32 = 0x40_0000;
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub bytes: u64,
    pub files: u64,
    pub skipped: u64,
}

impl Add for Stats {
    type Output = Stats;
    fn add(self, o: Stats) -> Stats {
        Stats { bytes: self.bytes + o.bytes, files: self.files + o.files, skipped: self.skipped + o.skipped }
    }
}

#[derive(Clone, Default, Debug)]
pub struct Rule {
    /// Only touch files created and modified longer ago than this.
    pub min_age: Duration,
    /// When not empty, only touch files whose names start with one of these.
    pub prefixes: Vec<&'static str>,
}

impl Rule {
    pub fn older_than_hours(h: u64) -> Rule {
        Rule { min_age: Duration::from_secs(h * 3600), prefixes: vec![] }
    }
    /// Extracted files keep old modified dates, so the newer of the two dates decides.
    fn old_enough(&self, md: &Metadata) -> bool {
        if self.min_age.is_zero() {
            return true;
        }
        let Some(newest) = md.modified().ok().max(md.created().ok()) else { return false };
        SystemTime::now().duration_since(newest).is_ok_and(|age| age >= self.min_age)
    }
    fn name_ok(&self, path: &Path) -> bool {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        self.prefixes.is_empty() || self.prefixes.iter().any(|p| name.starts_with(p))
    }
}

/// Links, junctions and cloud placeholders are never followed or deleted.
#[cfg(windows)]
pub fn is_link(md: &Metadata) -> bool {
    md.file_attributes() & (attr::REPARSE | attr::OFFLINE | attr::RECALL) != 0
}

#[cfg(not(windows))]
pub fn is_link(md: &Metadata) -> bool {
    !md.is_file() && !md.is_dir()
}

/// Real space used, which is less than the listed size for part-downloaded or compressed files.
#[cfg(not(windows))]
pub fn on_disk(_: &Path, md: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::blocks(md) * 512
}

#[cfg(windows)]
pub fn on_disk(path: &Path, md: &Metadata) -> u64 {
    if md.file_attributes() & (attr::SPARSE | attr::COMPRESSED) == 0 {
        return md.len();
    }
    crate::sys::compressed_size(path).unwrap_or(md.len())
}

/// Last line of defence: refuse drive roots, top-level folders and personal folders.
pub fn is_safe_root(path: &Path) -> bool {
    if cfg!(not(windows)) && [Path::new("/tmp"), Path::new("/var/tmp")].contains(&path) {
        return true;
    }
    if !path.is_absolute()
        || path.components().any(|c| matches!(c, Component::ParentDir))
        || path.components().count() < 4
    {
        return false;
    }
    let mut blocked: Vec<PathBuf> = vec!["C:/Windows/System32".into(), "C:/Windows/WinSxS".into()];
    for var in ["USERPROFILE", "LOCALAPPDATA", "APPDATA", "SystemRoot", "ProgramData"] {
        if let Some(v) = std::env::var_os(var) {
            blocked.push(v.into());
        }
    }
    let home = crate::config::home();
    if !home.as_os_str().is_empty() {
        blocked.push(home.clone());
        for d in ["AppData", "Library", "Library/Caches", "Library/Application Support", "Movies", ".config", ".cache", ".ssh", "Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos", "OneDrive"] {
            blocked.push(home.join(d));
        }
    }
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_lowercase();
    let p = norm(path);
    // Block these folders themselves and anything that contains them.
    !blocked.iter().any(|b| {
        let b = norm(b);
        b == p || b.starts_with(&format!("{p}/"))
    })
}

/// Held by anything that reads a lot of the drive. On a hard drive two such jobs at once make both slower, so they take turns.
pub fn turn() -> Option<std::sync::MutexGuard<'static, ()>> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    crate::sys::spins().then(|| TURN.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Whether `path` is `dir` or anything under it, ignoring case and slash direction.
#[cfg(windows)]
pub fn inside(path: &Path, dir: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let (p, d) = (norm(path), norm(dir));
    !d.is_empty() && (p == d || p.starts_with(&format!("{d}\\")))
}

/// Deletes a file, or a folder with everything in it. Links inside are left alone.
#[cfg(windows)]
pub fn remove(path: &Path) -> Stats {
    let s = clean(path, &Rule::default());
    let _ = fs::remove_dir(path); // only succeeds when empty
    s
}

pub fn measure(path: &Path, rule: &Rule) -> Stats {
    start(path, rule, false)
}

pub fn clean(path: &Path, rule: &Rule) -> Stats {
    start(path, rule, true)
}

fn start(path: &Path, rule: &Rule, delete: bool) -> Stats {
    if !is_safe_root(path) {
        return Stats::default();
    }
    match fs::symlink_metadata(path) {
        Ok(md) => visit(path, &md, rule, delete, true),
        Err(_) => Stats::default(),
    }
}

pub fn children(path: &Path) -> Vec<(PathBuf, Metadata)> {
    let Ok(rd) = fs::read_dir(path) else { return vec![] };
    rd.flatten().filter_map(|e| e.metadata().ok().map(|m| (e.path(), m))).collect()
}

fn visit(path: &Path, md: &Metadata, rule: &Rule, delete: bool, root: bool) -> Stats {
    if is_link(md) {
        return Stats::default();
    }
    if md.is_dir() {
        let old = rule.old_enough(md);
        let s = children(path)
            .par_iter()
            .map(|(p, m)| visit(p, m, rule, delete, false))
            .reduce(Stats::default, Stats::add);
        if delete && !root && old && rule.prefixes.is_empty() {
            let _ = fs::remove_dir(path); // only succeeds when empty
        }
        return s;
    }
    if !rule.name_ok(path) || !rule.old_enough(md) {
        return Stats::default();
    }
    let bytes = on_disk(path, md);
    if delete && !remove_file(path, md) {
        return Stats { skipped: 1, ..Default::default() };
    }
    Stats { bytes, files: 1, skipped: 0 }
}

#[cfg(not(windows))]
fn remove_file(path: &Path, _: &Metadata) -> bool {
    fs::remove_file(path).is_ok()
}

#[cfg(windows)]
fn remove_file(path: &Path, md: &Metadata) -> bool {
    if fs::remove_file(path).is_ok() {
        return true;
    }
    if md.file_attributes() & attr::READONLY == 0 {
        return false;
    }
    let mut perms = md.permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    fs::set_permissions(path, perms).is_ok() && fs::remove_file(path).is_ok()
}

/// Read-only: finds the folders and files where space is really going.
pub fn big_things(path: &Path, min: u64) -> Vec<(u64, PathBuf)> {
    let mut found = size_of(path, min, true).1;
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found
}

fn size_of(path: &Path, min: u64, root: bool) -> (u64, Vec<(u64, PathBuf)>) {
    let parts: Vec<_> = children(path)
        .into_par_iter()
        .filter(|(_, m)| !is_link(m))
        .map(|(p, m)| {
            if m.is_dir() {
                return size_of(&p, min, false);
            }
            let b = on_disk(&p, &m);
            (b, if b >= min { vec![(b, p)] } else { vec![] })
        })
        .collect();
    let total = parts.iter().map(|x| x.0).sum::<u64>();
    let largest = parts.iter().map(|x| x.0).max().unwrap_or(0);
    let mut found: Vec<_> = parts.into_iter().flat_map(|x| x.1).collect();
    // Skip a folder when one child explains nearly all of it; that child is the useful answer.
    if !root && total >= min && largest < total / 5 * 4 {
        found.push((total, path.to_path_buf()));
    }
    (total, found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join("broom-tests").join(format!("{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        assert!(is_safe_root(&d), "the guard would refuse this folder, so the test would prove nothing");
        d
    }

    #[test]
    fn scan_deletes_nothing_and_matches_clean() {
        let d = sandbox("match");
        fs::create_dir_all(d.join("a/b")).unwrap();
        fs::write(d.join("a/b/x"), [0; 1000]).unwrap();
        fs::write(d.join("y"), [0; 500]).unwrap();
        let m = measure(&d, &Rule::default());
        // Unix reports whole disk blocks, so the size there is what the two files really take up.
        let used: u64 = ["a/b/x", "y"].iter().map(|f| on_disk(&d.join(f), &fs::metadata(d.join(f)).unwrap())).sum();
        assert_eq!((m.bytes, m.files), (used, 2));
        assert!(if cfg!(windows) { used == 1500 } else { used >= 1500 && used % 512 == 0 });
        assert!(d.join("y").exists());
        assert_eq!(clean(&d, &Rule::default()), m);
        assert!(d.exists());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 0);
        fs::remove_dir_all(d).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn recent_files_survive_an_age_rule() {
        use std::os::windows::fs::FileTimesExt;
        let d = sandbox("age");
        let old = SystemTime::now() - Duration::from_secs(100 * 3600);
        for n in ["old", "extracted", "new"] {
            fs::write(d.join(n), "x").unwrap();
        }
        let set = |n: &str, t| fs::File::options().write(true).open(d.join(n)).unwrap().set_times(t).unwrap();
        set("old", fs::FileTimes::new().set_modified(old).set_created(old));
        set("extracted", fs::FileTimes::new().set_modified(old));
        assert_eq!(clean(&d, &Rule::older_than_hours(48)).files, 1);
        assert!(!d.join("old").exists() && d.join("extracted").exists() && d.join("new").exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn symlinks_are_not_followed() {
        let d = sandbox("sym");
        fs::create_dir_all(d.join("inside")).unwrap();
        fs::create_dir_all(d.join("outside")).unwrap();
        fs::write(d.join("outside/precious"), "x").unwrap();
        std::os::unix::fs::symlink(d.join("outside"), d.join("inside/l")).unwrap();
        fs::write(d.join("inside/junk"), "x").unwrap();
        assert_eq!(clean(&d.join("inside"), &Rule::default()).files, 1);
        assert!(d.join("outside/precious").exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn junctions_are_not_followed() {
        let d = sandbox("link");
        let (outside, inside) = (d.join("outside"), d.join("inside"));
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(&inside).unwrap();
        fs::write(outside.join("precious"), "x").unwrap();
        let ok = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(inside.join("j"))
            .arg(&outside)
            .output()
            .unwrap();
        assert!(ok.status.success());
        fs::write(inside.join("junk"), "x").unwrap();
        assert_eq!(clean(&inside, &Rule::default()).files, 1);
        assert!(outside.join("precious").exists());
        fs::remove_dir(inside.join("j")).unwrap();
        fs::remove_dir_all(d).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn in_use_files_are_skipped_and_readonly_removed() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = sandbox("busy");
        fs::write(d.join("busy"), "x").unwrap();
        fs::write(d.join("ro"), "x").unwrap();
        let mut p = fs::metadata(d.join("ro")).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(d.join("ro"), p).unwrap();
        let hold = fs::File::options().read(true).share_mode(0).open(d.join("busy")).unwrap();
        let s = clean(&d, &Rule::default());
        assert_eq!((s.files, s.skipped), (1, 1));
        drop(hold);
        fs::remove_dir_all(d).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn dangerous_unix_roots_are_refused() {
        let home = crate::config::home();
        for p in ["", "Library", ".config", ".ssh", "Documents", ".cache"] {
            assert!(!is_safe_root(&home.join(p)), "{p}");
        }
        for p in ["/", "/usr", "/etc", "/home", "/usr/lib"] {
            assert!(!is_safe_root(Path::new(p)), "{p}");
        }
        assert!(is_safe_root(&home.join(".cache/pip")));
    }

    #[cfg(windows)]
    #[test]
    fn dangerous_roots_are_refused() {
        let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        for p in ["C:\\", "C:\\Windows", "C:\\Users", "C:\\Windows\\System32", "temp"] {
            assert!(!is_safe_root(Path::new(p)), "{p}");
        }
        for p in ["", "AppData", "AppData\\Local", "Documents", "Downloads", "AppData\\Local\\..\\..\\Documents"] {
            assert!(!is_safe_root(&home.join(p)), "{p}");
        }
        assert!(is_safe_root(&home.join("AppData\\Local\\Temp")));
        assert!(is_safe_root(Path::new("C:\\Windows\\Temp")));
    }
}
