//! Finds personal files worth a second look. Files only ever go to the Recycle Bin or Trash, and nothing starts ticked.
use crate::command::Tool;
use crate::{config, disk};
use image::imageops::FilterType;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

pub const LIMIT: usize = 300;
const THUMB: u32 = 96;
const SCREENSHOT_DAYS: u64 = 180;
const MEDIA_DAYS: u64 = 730;
const PHOTO: [&str; 9] = ["jpg", "jpeg", "png", "heic", "webp", "gif", "bmp", "tif", "tiff"];
const VIDEO: [&str; 8] = ["mp4", "mov", "mkv", "avi", "wmv", "webm", "m4v", "3gp"];
const OTHER: [&str; 13] = ["mp3", "wav", "flac", "m4a", "pdf", "docx", "xlsx", "pptx", "zip", "rar", "7z", "iso", "epub"];

pub struct Found {
    pub path: PathBuf,
    pub bytes: u64,
    pub note: String,
    pub on: bool,
    /// The copy that stays. It can't be ticked.
    pub keep: bool,
    group: usize,
    modified: Option<SystemTime>,
}

#[derive(Clone)]
struct File {
    path: PathBuf,
    md: Metadata,
}

fn ext(p: &Path) -> String {
    p.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

fn age_days(md: &Metadata) -> u64 {
    md.modified().ok().and_then(|m| SystemTime::now().duration_since(m).ok()).map_or(0, |d| d.as_secs() / 86400)
}

fn age_text(days: u64) -> String {
    match days {
        0..=59 => format!("{days} days old"),
        60..=729 => format!("{} months old", days / 30),
        _ => format!("{} years old", days / 365),
    }
}

fn personal_folders() -> Vec<PathBuf> {
    let home = config::home();
    let mut v = vec![];
    for base in [home.clone(), home.join("OneDrive")] {
        for d in ["Pictures", "Videos", "Movies", "Downloads", "Desktop", "Documents"] {
            v.push(base.join(d));
        }
    }
    v.retain(|p| p.is_dir());
    v
}

/// Skips code projects and app folders, where copies and old files are there for a reason.
fn walk(dir: &Path, depth: u8) -> Vec<File> {
    let kids = disk::children(dir);
    let program = kids.iter().any(|(p, _)| {
        let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        [".git", "package.json", "cargo.toml", "pubspec.yaml", "pyproject.toml", "requirements.txt", "node_modules", "build.gradle"].contains(&n.as_str())
            || n.ends_with(".dll")
            || n.ends_with(".sln")
    });
    if program || dir == crate::projects::saved_folder() {
        return vec![];
    }
    kids.into_par_iter()
        .filter(|(p, m)| !disk::is_link(m) && !p.file_name().unwrap_or_default().to_string_lossy().starts_with('.'))
        .flat_map(|(path, md)| {
            if !md.is_dir() {
                vec![File { path, md }]
            } else if depth > 0 && ext(&path) != "photoslibrary" {
                walk(&path, depth - 1)
            } else {
                vec![]
            }
        })
        .collect()
}

fn found(f: File, note: String) -> Found {
    Found { bytes: f.md.len(), modified: f.md.modified().ok(), path: f.path, note, on: false, keep: false, group: 0 }
}

pub const TOOLS: [Tool; 4] = [Tool::Duplicates, Tool::Blurry, Tool::Screenshots, Tool::OldMedia];

/// Looks through the personal folders once and hands over every list as it's ready, quickest first.
/// Each list has at most LIMIT files, and comes with how many there were in total.
pub fn find_all(ready: &dyn Fn(Tool, Vec<Found>, usize)) {
    let _turn = disk::turn();
    let files = files_in(&personal_folders());
    for tool in [Tool::Screenshots, Tool::OldMedia, Tool::Duplicates, Tool::Blurry] {
        let (f, total) = pick(files.clone(), tool);
        ready(tool, f, total);
    }
}

fn files_in(folders: &[PathBuf]) -> Vec<File> {
    folders.par_iter().flat_map(|d| walk(d, 10)).collect()
}

/// Files and folders whose names contain every word asked for, or end with a type such as ".iso". Includes hidden ones.
pub fn search(name: &str, hidden_only: bool) -> (Vec<Found>, usize) {
    let _turn = disk::turn();
    search_in(&crate::sys::search_roots(), name, hidden_only)
}

fn search_in(roots: &[PathBuf], name: &str, hidden_only: bool) -> (Vec<Found>, usize) {
    let name = name.to_lowercase();
    let suffix = name.starts_with('.') && !name.contains(' ');
    let words: Vec<&str> = if suffix { vec![] } else { name.split_whitespace().collect() };
    let fits = |n: &str| if suffix { n.ends_with(&name) } else { words.iter().all(|w| n.contains(w)) };
    let count = AtomicUsize::new(0);
    let mut out: Vec<Found> = roots.par_iter().flat_map(|r| look(r, 0, &fits, hidden_only, &count)).collect();
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    out.truncate(LIMIT);
    // Weigh folders last, and only the ones that will be shown.
    out.par_iter_mut().filter(|f| f.path.is_dir()).for_each(|f| f.bytes = disk::measure(&f.path, &Default::default()).bytes);
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    (out, count.into_inner())
}

/// Windows, installed programs and other apps' own files are left out: removing one of those by name would break something.
fn look(dir: &Path, depth: u8, fits: &(dyn Fn(&str) -> bool + Sync), hidden_only: bool, count: &AtomicUsize) -> Vec<Found> {
    const SKIP: [&str; 12] = ["windows", "program files", "program files (x86)", "programdata", "windows.old", "windowsapps", "$recycle.bin", "system volume information", "recovery", "node_modules", ".git", "proc"];
    disk::children(dir)
        .into_par_iter()
        .filter(|(_, m)| !disk::is_link(m))
        .flat_map(|(path, md)| {
            let n = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            if SKIP.contains(&n.as_str()) || depth == 0 && n.starts_with('$') || md.is_dir() && depth > 24 {
                return vec![];
            }
            let hidden = is_hidden(&n, &md);
            if fits(&n) && (hidden || !hidden_only) && (disk::is_safe_root(&path) || !md.is_dir() && depth > 0) {
                count.fetch_add(1, Ordering::Relaxed);
                let mut note = if md.is_dir() { "Folder".to_string() } else { age_text(age_days(&md)) };
                if hidden {
                    note = format!("Hidden. {note}");
                }
                let is_dir = md.is_dir();
                let mut f = found(File { path, md }, note);
                f.bytes *= !is_dir as u64;
                return vec![f]; // what's inside a matching folder goes with it
            }
            if md.is_dir() { look(&path, depth + 1, fits, hidden_only, count) } else { vec![] }
        })
        .collect()
}

#[cfg(windows)]
fn is_hidden(_: &str, md: &Metadata) -> bool {
    std::os::windows::fs::MetadataExt::file_attributes(md) & 0x2 != 0
}

#[cfg(not(windows))]
fn is_hidden(name: &str, _: &Metadata) -> bool {
    name.starts_with('.')
}

#[cfg(test)]
fn find_in(folders: &[PathBuf], tool: Tool) -> (Vec<Found>, usize) {
    pick(files_in(folders), tool)
}

fn pick(files: Vec<File>, tool: Tool) -> (Vec<Found>, usize) {
    let mut out = match tool {
        Tool::Duplicates => duplicates(files),
        Tool::Blurry => blurry(files),
        Tool::Screenshots => files.into_iter().filter(|f| is_screenshot(&f.path)).filter_map(|f| old(f, SCREENSHOT_DAYS)).collect(),
        _ => files
            .into_iter()
            .filter(|f| PHOTO.contains(&ext(&f.path).as_str()) || VIDEO.contains(&ext(&f.path).as_str()))
            .filter_map(|f| old(f, MEDIA_DAYS))
            .collect(),
    };
    if matches!(tool, Tool::Screenshots | Tool::OldMedia) {
        out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    }
    let total = out.len();
    let mut end = LIMIT.min(total);
    // Never split a set of copies.
    while tool == Tool::Duplicates && end < total && end > 0 && out[end].group == out[end - 1].group {
        end += 1;
    }
    out.truncate(end);
    (out, total)
}

fn old(f: File, days: u64) -> Option<Found> {
    let age = age_days(&f.md);
    (age >= days).then(|| found(f, age_text(age)))
}

fn is_screenshot(p: &Path) -> bool {
    let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let media = PHOTO.contains(&ext(p).as_str()) || VIDEO.contains(&ext(p).as_str());
    let in_folder = p.parent().and_then(|d| d.file_name()).is_some_and(|d| d.eq_ignore_ascii_case("screenshots"));
    media && (in_folder || ["screenshot", "screen shot", "screen recording", "screen_recording"].iter().any(|s| name.contains(s)) || name.starts_with("recording "))
}

/// The first part of a file. Enough to tell most same-sized files apart without reading gigabytes of video.
fn start_of(p: &Path) -> Option<[u8; 32]> {
    let mut buf = vec![];
    fs::File::open(p).ok()?.take(64 << 10).read_to_end(&mut buf).ok()?;
    Some(Sha256::digest(&buf).into())
}

fn hash(p: &Path) -> Option<[u8; 32]> {
    let mut f = fs::File::open(p).ok()?;
    let (mut h, mut buf) = (Sha256::new(), vec![0; 1 << 18]);
    loop {
        match f.read(&mut buf).ok()? {
            0 => return Some(h.finalize().into()),
            n => h.update(&buf[..n]),
        }
    }
}

/// Exact copies only: same size, then same contents.
fn duplicates(files: Vec<File>) -> Vec<Found> {
    let mut sizes: HashMap<u64, Vec<File>> = HashMap::new();
    for f in files {
        let e = ext(&f.path);
        if f.md.len() >= 100 * 1024 && (PHOTO.contains(&e.as_str()) || VIDEO.contains(&e.as_str()) || OTHER.contains(&e.as_str())) {
            sizes.entry(f.md.len()).or_default().push(f);
        }
    }
    let twins: Vec<File> = sizes.into_values().filter(|v| v.len() > 1).flatten().collect();
    let mut starts: HashMap<(u64, [u8; 32]), Vec<File>> = HashMap::new();
    for (h, f) in twins.into_par_iter().filter_map(|f| start_of(&f.path).map(|h| (h, f))).collect::<Vec<_>>() {
        starts.entry((f.md.len(), h)).or_default().push(f);
    }
    let twins: Vec<File> = starts.into_values().filter(|v| v.len() > 1).flatten().collect();
    let hashed: Vec<_> = twins.into_par_iter().filter_map(|f| hash(&f.path).map(|h| (h, f))).collect();
    let mut same: HashMap<[u8; 32], Vec<File>> = HashMap::new();
    for (h, f) in hashed {
        same.entry(h).or_default().push(f);
    }
    let mut sets: Vec<Vec<File>> = same.into_values().filter(|v| v.len() > 1).collect();
    sets.sort_by_key(|v| std::cmp::Reverse(v[0].md.len() * (v.len() as u64 - 1)));
    let mut out = vec![];
    for (group, mut set) in sets.into_iter().enumerate() {
        // Keep the oldest; between equals, the shorter name is usually the original rather than "photo (1)".
        set.sort_by_key(|f| (f.md.modified().ok(), f.path.as_os_str().len()));
        for (n, f) in set.into_iter().enumerate() {
            let mut x = found(f, if n == 0 { "Original. This one stays".into() } else { "Exact copy".into() });
            (x.keep, x.group) = (n == 0, group);
            out.push(x);
        }
    }
    out
}

fn small(img: &image::DynamicImage) -> (usize, usize, Vec<u8>) {
    let t = img.thumbnail(THUMB, THUMB).to_rgba8();
    (t.width() as usize, t.height() as usize, t.into_raw())
}

/// A small picture of a photo. Read only for files on screen.
pub fn thumbnail(p: &Path) -> Option<(usize, usize, Vec<u8>)> {
    ["jpg", "jpeg", "png"].contains(&ext(p).as_str()).then(|| image::open(p).ok().map(|i| small(&i))).flatten()
}

/// Photos already checked: path, then its size, time and sharpness.
type Checked = HashMap<String, (u64, u64, f32)>;
const CHECKED: &str = "photos.txt";

fn checked() -> Checked {
    let line = |l: &str| {
        let mut p = l.splitn(4, '\t');
        let mut next = || p.next();
        let known = (next()?.parse().ok()?, next()?.parse().ok()?, next()?.parse().ok()?);
        Some((next()?.to_string(), known))
    };
    fs::read_to_string(crate::config::data_file(CHECKED)).unwrap_or_default().lines().filter_map(line).collect()
}

/// Opening every photo is the heaviest thing Broom does, so it uses two workers and remembers each answer.
fn blurry(files: Vec<File>) -> Vec<Found> {
    let photos: Vec<File> = files.into_iter().filter(|f| ["jpg", "jpeg"].contains(&ext(&f.path).as_str()) && f.md.len() < 60 << 20).collect();
    let mut known = checked();
    let here: std::collections::HashSet<String> = photos.iter().map(|f| f.path.to_string_lossy().into_owned()).collect();
    known.retain(|p, _| here.contains(p));
    let two = rayon::ThreadPoolBuilder::new().num_threads(2).start_handler(|_| crate::sys::be_gentle()).build();
    let (mut scored, mut left) = (vec![], photos.into_iter().peekable());
    // Saved every so often, so closing Broom halfway doesn't lose the work.
    while left.peek().is_some() {
        let some: Vec<File> = left.by_ref().take(100).collect();
        let (s, now) = match &two {
            Ok(two) => two.install(|| score(some, &known)),
            Err(_) => score(some, &known),
        };
        scored.extend(s);
        if now.iter().any(|(p, k)| known.get(p) != Some(k)) {
            known.extend(now);
            let text: String = known.iter().map(|(p, (len, time, s))| format!("{len}\t{time}\t{s}\t{p}\n")).collect();
            crate::config::write(CHECKED, &text);
        }
    }
    let mut v: Vec<(f32, Found)> = scored.into_iter().filter(|x| x.0 < BLURRY_BELOW).map(|(s, f)| (s, found(f, "Looks blurry".into()))).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|x| x.1).collect()
}

/// The sharpness of each photo, opening only the ones that are new or changed.
fn score(photos: Vec<File>, known: &Checked) -> (Vec<(f32, File)>, Checked) {
    let all: Vec<(String, (u64, u64, f32), File)> = photos
        .into_par_iter()
        .map(|f| {
            let path = f.path.to_string_lossy().into_owned();
            let time = f.md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            let old = known.get(&path).filter(|k| (k.0, k.1) == (f.md.len(), time)).map(|k| k.2);
            // Broken and tiny pictures count as sharp, so they're never listed.
            let s = old.unwrap_or_else(|| image::open(&f.path).ok().filter(|i| i.width().min(i.height()) >= 480).map_or(f32::MAX, |i| sharpness(&i)));
            (path, (f.md.len(), time, s), f)
        })
        .collect();
    let now = all.iter().map(|(p, k, _)| (p.clone(), *k)).collect();
    (all.into_iter().map(|(_, k, f)| (k.2, f)).collect(), now)
}

const BLURRY_BELOW: f32 = 60.0;

/// Edge strength in the sharpest part of the picture, so a sharp subject on a soft background isn't called blurry.
fn sharpness(img: &image::DynamicImage) -> f32 {
    const TILES: u32 = 8;
    let g = img.resize(640, 640, FilterType::Triangle).to_luma32f();
    let (w, h) = g.dimensions();
    let at = |x: u32, y: u32| g.get_pixel(x, y).0[0] * 255.0;
    let mut scores = vec![];
    for ty in 0..TILES {
        for tx in 0..TILES {
            let (mut n, mut sum, mut sq) = (0f32, 0f32, 0f32);
            for y in (ty * h / TILES).max(1)..((ty + 1) * h / TILES).min(h - 1) {
                for x in (tx * w / TILES).max(1)..((tx + 1) * w / TILES).min(w - 1) {
                    let l = at(x - 1, y) + at(x + 1, y) + at(x, y - 1) + at(x, y + 1) - 4.0 * at(x, y);
                    (n, sum, sq) = (n + 1.0, sum + l, sq + l * l);
                }
            }
            if n > 0.0 {
                scores.push(sq / n - (sum / n).powi(2));
            }
        }
    }
    scores.sort_by(f32::total_cmp);
    scores.get(scores.len() * 9 / 10).copied().unwrap_or(f32::MAX)
}

fn unchanged(f: &Found) -> bool {
    fs::symlink_metadata(&f.path).is_ok_and(|m| (m.is_dir() || m.len() == f.bytes) && !disk::is_link(&m) && m.modified().ok() == f.modified)
}

/// Drops files that have gone, and originals with no copies left.
pub fn prune(files: &mut Vec<Found>) {
    files.retain(|f| f.path.symlink_metadata().is_ok());
    let lonely: Vec<usize> = files.iter().filter(|f| f.keep && !files.iter().any(|o| !o.keep && o.group == f.group)).map(|f| f.group).collect();
    files.retain(|f| !f.keep || !lonely.contains(&f.group));
}

/// Moves ticked files to the Recycle Bin. Returns how many moved, their size, and how many were left alone.
pub fn bin_ticked(files: &[Found]) -> (usize, u64, usize) {
    bin_with(files, |p| trash::delete(p).is_ok())
}

fn bin_with(files: &[Found], bin: impl Fn(&Path) -> bool) -> (usize, u64, usize) {
    let (mut moved, mut bytes, mut left) = (0, 0, 0);
    for f in files.iter().filter(|f| f.on && !f.keep) {
        // A copy only goes while its original is still there and unedited.
        let copies: Vec<_> = files.iter().filter(|o| o.keep && o.group == f.group).collect();
        let original_ok = f.note != "Exact copy" || copies.iter().any(|o| unchanged(o));
        if original_ok && unchanged(f) && bin(&f.path) {
            (moved, bytes) = (moved + 1, bytes + f.bytes);
        } else {
            left += 1;
        }
    }
    (moved, bytes, left)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sandbox(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("broom-rev-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Prints totals only, never file names. Changes nothing.
    #[test]
    #[ignore]
    fn count_this_pc() {
        let start = std::time::Instant::now();
        for (t, f, total) in { let v = std::cell::RefCell::new(vec![]); find_all(&|t, f, n| { println!("{:?}", start.elapsed()); v.borrow_mut().push((t, f, n)) }); v.into_inner() } {
            println!("{t:?}: {total} found, {} MB listed", f.iter().map(|x| x.bytes).sum::<u64>() >> 20);
        }
        let photos = walk(&config::home().join("Pictures"), 10).into_iter().filter(|f| ext(&f.path).starts_with("jp")).count();
        println!("jpegs in Pictures: {photos}");
    }

    #[test]
    fn photos_are_only_opened_again_when_they_change() {
        let d = sandbox("seen");
        let p = d.join("a.jpg");
        image::RgbImage::from_fn(600, 600, |x, y| image::Rgb([if (x / 4 + y / 4) % 2 == 0 { 255 } else { 0 }; 3])).save(&p).unwrap();
        let (first, mut known) = score(walk(&d, 1), &Checked::new());
        assert!(first[0].0 > BLURRY_BELOW && first[0].0 < f32::MAX);
        // A remembered answer is used as it is.
        known.values_mut().for_each(|k| k.2 = 1.0);
        assert_eq!(score(walk(&d, 1), &known).0[0].0, 1.0);
        known.values_mut().for_each(|k| k.0 += 1);
        assert_eq!(score(walk(&d, 1), &known).0[0].0, first[0].0);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn copies_are_found_and_the_original_always_survives() {
        let d = sandbox("dup");
        let data = vec![7u8; 200 * 1024];
        fs::write(d.join("a.pdf"), &data).unwrap();
        fs::write(d.join("a (1).pdf"), &data).unwrap();
        let mut other = data.clone();
        other[0] = 1; // same size, different contents
        fs::write(d.join("b.pdf"), &other).unwrap();
        fs::create_dir_all(d.join("proj")).unwrap();
        fs::write(d.join("proj/package.json"), "{}").unwrap();
        fs::write(d.join("proj/a.pdf"), &data).unwrap();
        let (mut f, total) = find_in(&[d.clone()], Tool::Duplicates);
        assert_eq!(total, 2);
        assert!(f.iter().all(|x| !x.on));
        f.iter_mut().for_each(|x| x.on = true); // even if everything is ticked
        let rm = |p: &Path| fs::remove_file(p).is_ok();
        assert_eq!(bin_with(&f, rm).0, 1);
        assert_eq!(d.join("a.pdf").exists() as u8 + d.join("a (1).pdf").exists() as u8, 1);

        fs::write(d.join("a.pdf"), &data).unwrap();
        fs::write(d.join("a (1).pdf"), &data).unwrap();
        let (mut f, _) = find_in(&[d.clone()], Tool::Duplicates);
        f.iter_mut().for_each(|x| x.on = true);
        fs::remove_file(&f.iter().find(|x| x.keep).unwrap().path).unwrap();
        assert_eq!(bin_with(&f, rm), (0, 0, 1)); // original gone, so the copy stays
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn search_finds_names_types_and_hidden_things() {
        let d = sandbox("find");
        fs::create_dir_all(d.join("My Holiday/inner")).unwrap();
        fs::create_dir_all(d.join("Windows")).unwrap();
        for f in ["Budget 2026.xlsx", "budget-old.txt", "disc.iso", "My Holiday/budget.txt", "Windows/budget.txt", ".secret"] {
            fs::write(d.join(f), "abc").unwrap();
        }
        let names = |q: &str, hidden: bool| {
            let mut v: Vec<_> = search_in(&[d.clone()], q, hidden).0.iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
            v.sort();
            v
        };
        assert_eq!(names("budget", false), ["Budget 2026.xlsx", "budget-old.txt", "budget.txt"]);
        assert_eq!(names("2026 budget", false), ["Budget 2026.xlsx"]);
        assert_eq!(names(".iso", false), ["disc.iso"]);
        assert_eq!(names("holiday", false), ["My Holiday"]);
        #[cfg(windows)]
        assert!(std::process::Command::new("attrib").arg("+h").arg(d.join(".secret")).status().unwrap().success());
        assert_eq!(names("", true), [".secret"]);
        let (mut f, _) = search_in(&[d.clone()], "holiday", false);
        assert_eq!(f[0].bytes >= 3, true);
        f[0].on = true;
        assert_eq!(bin_with(&f, |p| fs::remove_dir_all(p).is_ok()).0, 1);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn blur_is_told_apart_from_sharp_and_portrait_shots() {
        let sharp = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(800, 800, |x, y| {
            let v = if (x / 23 + y / 17) % 2 == 0 { 210 } else { 50 };
            image::Rgb([v, v, v])
        }));
        let soft = sharp.fast_blur(12.0);
        let mut portrait = soft.to_rgb8();
        image::imageops::replace(&mut portrait, &sharp.crop_imm(250, 250, 320, 320).to_rgb8(), 250, 250);
        let (a, b, c) = (sharpness(&sharp), sharpness(&soft), sharpness(&portrait.into()));
        assert!(b < BLURRY_BELOW && a > BLURRY_BELOW * 3.0 && c > BLURRY_BELOW, "sharp {a}, soft {b}, portrait {c}");
    }

    #[test]
    fn only_old_screenshots_are_listed() {
        let d = sandbox("shots");
        for n in ["Screenshot 1.png", "Screenshot 2.png", "holiday.png", "Screenshot notes.txt"] {
            fs::write(d.join(n), "x").unwrap();
            if n != "Screenshot 2.png" {
                let t = SystemTime::now() - Duration::from_secs(400 * 86400);
                fs::File::options().write(true).open(d.join(n)).unwrap().set_modified(t).unwrap();
            }
        }
        let (f, _) = find_in(&[d.clone()], Tool::Screenshots);
        assert_eq!(f.len(), 1);
        assert!(f[0].path.ends_with("Screenshot 1.png") && !f[0].on);
        fs::remove_dir_all(d).unwrap();
    }
}
