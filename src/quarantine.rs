//! A holding area for things the user isn't sure about. Everything in it can be put back until its time runs out.
//!
//! Layout: `Broom Quarantine/<app or kind>/<date>/<name>`, with an index that remembers where each thing came from.
use crate::config::{self, Settings};
use crate::disk;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const INDEX: &str = "Do not delete - Broom index.tsv";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub added: u64,
    pub bytes: u64,
    /// Relative to the quarantine folder.
    pub stored: PathBuf,
    pub original: PathBuf,
}

impl Entry {
    /// The app or kind it's filed under.
    pub fn label(&self) -> String {
        self.stored.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default()
    }
    pub fn days_left(&self, keep_days: u64) -> u64 {
        keep_days.saturating_sub(now().saturating_sub(self.added) / 86400)
    }
}

pub struct Quarantine {
    root: PathBuf,
    pub entries: Vec<Entry>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// yyyy-mm-dd in UTC.
pub fn date(secs: u64) -> String {
    let z = secs as i64 / 86400 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{}-{m:02}-{d:02}", yoe + era * 400 + (m <= 2) as i64)
}

pub fn today() -> String {
    date(now())
}

/// A folder name that's safe on every system.
pub fn tidy(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { ' ' } else { c }).take(60).collect();
    let n = n.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = n.trim_matches('.').trim();
    if n.is_empty() { "Other".into() } else { n.into() }
}

/// Files the user drops or picks are filed by what they are.
pub fn kind_of(p: &Path) -> &'static str {
    if p.is_dir() {
        return "Folders";
    }
    match p.extension().unwrap_or_default().to_string_lossy().to_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "bmp" | "tif" | "tiff" => "Pictures",
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "wmv" | "m4v" => "Videos",
        "pdf" | "docx" | "doc" | "xlsx" | "pptx" | "txt" | "md" => "Documents",
        "zip" | "rar" | "7z" | "iso" | "tar" | "gz" => "Archives",
        "exe" | "msi" | "dll" | "apk" | "sys" | "bat" | "ps1" => "Programs",
        _ => "Other files",
    }
}

/// Total size, and whether any link is inside.
fn weigh(p: &Path) -> (u64, bool) {
    match fs::symlink_metadata(p) {
        Ok(m) if disk::is_link(&m) => (0, true),
        Ok(m) if m.is_dir() => disk::children(p).iter().map(|(c, _)| weigh(c)).fold((0, false), |a, b| (a.0 + b.0, a.1 | b.1)),
        Ok(m) => (m.len(), false),
        Err(_) => (0, false),
    }
}

/// Why something can't be quarantined, or None when it's fine.
fn refusal(p: &Path, root: &Path) -> Option<&'static str> {
    let low = |p: &Path| p.to_string_lossy().replace('\\', "/").to_lowercase();
    let under = |p: &Path, dir: &Path| {
        let (p, d) = (low(p), low(dir));
        !d.is_empty() && (p == d || p.starts_with(&format!("{}/", d.trim_end_matches('/'))))
    };
    if !disk::is_safe_root(p) {
        return Some("That's a main folder your computer needs, so I left it.");
    }
    let var = |v: &str| std::env::var_os(v).map(PathBuf::from).unwrap_or_default();
    if under(p, &var("SystemRoot")) || cfg!(windows) && under(p, &var("ProgramData").join("Microsoft")) {
        return Some("That belongs to Windows, so I left it.");
    }
    if cfg!(not(windows)) && !under(p, &config::home()) {
        return Some("I only move things from your home folder.");
    }
    let me = std::env::current_exe().unwrap_or_default();
    if under(p, root) || under(root, p) || under(&me, p) {
        return Some("That's part of Broom.");
    }
    None
}

impl Quarantine {
    pub fn open() -> Quarantine {
        Self::at(config::home().join("Broom Quarantine"))
    }

    pub fn at(root: PathBuf) -> Quarantine {
        let text = fs::read_to_string(root.join(INDEX)).unwrap_or_default();
        let entries = text.lines().filter_map(parse).filter(|e| fs::symlink_metadata(root.join(&e.stored)).is_ok()).collect();
        Quarantine { root, entries }
    }

    pub fn folder(&self) -> &Path {
        &self.root
    }

    pub fn used(&self) -> u64 {
        self.entries.iter().map(|e| e.bytes).sum()
    }

    fn save(&self) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        let text: String =
            self.entries.iter().map(|e| format!("{}\t{}\t{}\t{}\n", e.added, e.bytes, e.stored.display(), e.original.display())).collect();
        let tmp = self.root.join("index.tmp");
        fs::write(&tmp, text)?;
        fs::rename(tmp, self.root.join(INDEX))
    }

    /// Moves something in. It never goes over the limit: the user has to make room first.
    pub fn put(&mut self, path: &Path, label: &str, s: &Settings) -> Result<(), String> {
        if let Some(why) = refusal(path, &self.root) {
            return Err(why.into());
        }
        if path.to_str().is_none_or(|t| t.contains(['\t', '\n'])) || fs::symlink_metadata(path).map_or(true, |m| disk::is_link(&m)) {
            return Err("I can't move that one safely.".into());
        }
        let (bytes, links) = weigh(path);
        if self.used() + bytes > s.quarantine_bytes() {
            return Err("Quarantine doesn't have room for that. Open it and clear something, or raise its limit.".into());
        }
        let added = now();
        let dir = PathBuf::from(tidy(label)).join(date(added));
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut stored = dir.join(&name);
        let mut n = 2;
        while self.root.join(&stored).exists() {
            stored = dir.join(format!("{n} - {name}"));
            n += 1;
        }
        let fail = |e: io::Error| format!("I couldn't move that ({e}). It may be open in another app.");
        fs::create_dir_all(self.root.join(&dir)).map_err(fail)?;
        // Remember it first, so a file is never in here without a way back.
        self.entries.push(Entry { added, bytes, stored: stored.clone(), original: path.into() });
        if let Err(e) = self.save().and_then(|_| relocate(path, &self.root.join(&stored), links)) {
            self.entries.pop();
            let _ = self.save();
            self.tidy_empty(&stored);
            return Err(fail(e));
        }
        Ok(())
    }

    /// Puts something back where it was. Never replaces a file that's there now.
    pub fn restore(&mut self, e: &Entry) -> Result<(), String> {
        if fs::symlink_metadata(&e.original).is_ok() {
            return Err("Something else is in its old place now, so I didn't replace it.".into());
        }
        let from = self.inside(e).ok_or("I can't find that in quarantine.")?;
        let fail = |e: io::Error| format!("I couldn't put it back ({e}).");
        if let Some(d) = e.original.parent() {
            fs::create_dir_all(d).map_err(fail)?;
        }
        relocate(&from, &e.original, weigh(&from).1).map_err(fail)?;
        self.forget(e);
        Ok(())
    }

    /// Deletes for good.
    pub fn delete(&mut self, e: &Entry) -> bool {
        let Some(p) = self.inside(e) else { return false };
        let gone = if p.is_dir() { fs::remove_dir_all(&p) } else { fs::remove_file(&p) }.is_ok();
        if gone {
            self.forget(e);
        }
        gone
    }

    /// Deletes whatever has been here longer than the user's limit.
    pub fn expire(&mut self, keep_days: u64) -> usize {
        let old: Vec<Entry> = self.entries.iter().filter(|e| now().saturating_sub(e.added) >= keep_days.max(1) * 86400).cloned().collect();
        old.iter().filter(|e| self.delete(e)).count()
    }

    /// The real path, only if the index entry points at something inside this folder.
    fn inside(&self, e: &Entry) -> Option<PathBuf> {
        let plain = e.stored.components().count() == 3 && e.stored.components().all(|c| matches!(c, Component::Normal(_)));
        let p = self.root.join(&e.stored);
        (plain && self.entries.contains(e) && fs::symlink_metadata(&p).is_ok_and(|m| !disk::is_link(&m))).then_some(p)
    }

    fn forget(&mut self, e: &Entry) {
        self.entries.retain(|x| x != e);
        let _ = self.save();
        self.tidy_empty(&e.stored);
    }

    fn tidy_empty(&self, stored: &Path) {
        for d in stored.ancestors().skip(1).take(2) {
            let _ = fs::remove_dir(self.root.join(d)); // only succeeds when empty
        }
    }
}

fn parse(line: &str) -> Option<Entry> {
    let mut p = line.split('\t');
    let e = Entry { added: p.next()?.parse().ok()?, bytes: p.next()?.parse().ok()?, stored: p.next()?.into(), original: p.next()?.into() };
    e.original.is_absolute().then_some(e)
}

/// Moves by renaming, or by a checked copy when the two places are on different drives.
fn relocate(from: &Path, to: &Path, links: bool) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices && !links => {}
        done => return done,
    }
    let copied = copy(from, to).and_then(|_| if weigh(from) == weigh(to) { Ok(()) } else { Err(io::Error::other("copy did not match")) });
    let remove = |p: &Path| if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) };
    if let Err(e) = copied {
        let _ = remove(to);
        return Err(e);
    }
    remove(from)
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if !from.is_dir() {
        return fs::copy(from, to).map(drop);
    }
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        copy(&e.path(), &to.join(e.file_name()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(n: &str) -> (PathBuf, Quarantine, Settings) {
        let d = config::home().join(format!(".broom-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("from/sub")).unwrap();
        let q = Quarantine::at(d.join("q"));
        (d, q, Settings::default())
    }

    #[test]
    fn goes_in_and_comes_back_after_a_restart() {
        let (d, mut q, s) = sandbox("back");
        fs::write(d.join("from/sub/a.txt"), "hello").unwrap();
        q.put(&d.join("from/sub"), "My: App?", &s).unwrap();
        assert!(!d.join("from/sub").exists());
        assert!(d.join("q/My App").join(today()).join("sub/a.txt").exists());
        let mut q = Quarantine::at(d.join("q"));
        assert_eq!((q.used(), q.entries[0].label()), (5, "My App".into()));
        let e = q.entries[0].clone();
        q.restore(&e).unwrap();
        assert_eq!(fs::read_to_string(d.join("from/sub/a.txt")).unwrap(), "hello");
        assert!(q.entries.is_empty() && !d.join("q/My App").exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn restore_never_replaces_a_newer_file() {
        let (d, mut q, s) = sandbox("newer");
        let f = d.join("from/a.txt");
        fs::write(&f, "old").unwrap();
        q.put(&f, "x", &s).unwrap();
        fs::write(&f, "new").unwrap();
        let e = q.entries[0].clone();
        assert!(q.restore(&e).is_err());
        assert_eq!(fs::read_to_string(&f).unwrap(), "new");
        assert_eq!(q.entries.len(), 1);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_limit_holds_and_nothing_is_lost() {
        let (d, mut q, mut s) = sandbox("limit");
        s.quarantine_tenths = 0;
        fs::write(d.join("from/a.txt"), "x").unwrap();
        assert!(q.put(&d.join("from/a.txt"), "x", &s).is_err());
        assert!(d.join("from/a.txt").exists() && q.entries.is_empty());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn only_expired_entries_are_deleted() {
        let (d, mut q, s) = sandbox("expire");
        for n in ["old.txt", "new.txt"] {
            fs::write(d.join("from").join(n), "x").unwrap();
            q.put(&d.join("from").join(n), "x", &s).unwrap();
        }
        q.entries[0].added -= 31 * 86400;
        assert_eq!(q.entries[0].days_left(30), 0);
        assert_eq!(q.expire(30), 1);
        assert!(q.entries.len() == 1 && q.entries[0].original.ends_with("new.txt"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_tampered_index_cannot_reach_outside() {
        let (d, mut q, _) = sandbox("tamper");
        fs::write(d.join("from/precious"), "x").unwrap();
        for stored in ["../from/precious", "a/../../from/precious"] {
            let e = Entry { added: 0, bytes: 1, stored: stored.into(), original: d.join("z") };
            q.entries.push(e.clone());
            assert!(!q.delete(&e) && q.restore(&e).is_err());
        }
        q.expire(1);
        assert!(d.join("from/precious").exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn main_folders_are_refused() {
        let (d, mut q, s) = sandbox("main");
        let home = config::home();
        for p in [home.clone(), home.join("Documents"), d.clone(), d.join("q")] {
            assert!(q.put(&p, "x", &s).is_err(), "{}", p.display());
        }
        if let Some(w) = std::env::var_os("SystemRoot").map(PathBuf::from) {
            assert!(refusal(&w.join("System32/drivers/etc/hosts"), &d.join("q")).is_some());
        }
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn dates_are_right() {
        assert_eq!((date(0).as_str(), date(1_709_164_800).as_str(), date(1_798_329_600).as_str()), ("1970-01-01", "2024-02-29", "2026-12-27"));
    }
}
