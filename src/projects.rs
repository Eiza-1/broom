//! Finds build output in coding projects, and copies installers out before it's deleted.
use crate::{disk, sys};
use rayon::prelude::*;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Rust,
    Web,
    Flutter,
    Gradle,
    NodeModules,
    Venv,
    PyCache,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Build {
    pub kind: Kind,
    pub dir: PathBuf,
}

/// Never searched: system folders, tool caches, games and folders full of other people's code.
const SKIP: [&str; 22] = [
    "steamapps", "epic games", "riot games", "windows.old", "windowsapps", "perflogs", "recovery",
    "library",
    "windows", "program files", "program files (x86)", "programdata", "appdata", "node_modules", ".git", ".cargo",
    ".rustup", ".gradle", ".pub-cache", "system volume information", "xboxgames", "flutter",
];
const OUTPUT: [&str; 15] =
    ["dist", ".venv", "venv", "__pycache__", "target", "build", "node_modules", ".next", ".nuxt", ".svelte-kit", ".turbo", ".parcel-cache", ".angular", ".dart_tool", ".git"];

fn lower(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// Decides from the files around it, because names like "build" are also used for real work.
fn identify(dir: &Path) -> Option<Kind> {
    let parent = dir.parent()?;
    let beside = |f: &str| parent.join(f).is_file();
    match lower(dir).as_str() {
        "target" if dir.join(".rustc_info.json").is_file() && (dir.join("CACHEDIR.TAG").is_file() || beside("Cargo.toml")) => Some(Kind::Rust),
        "node_modules" if beside("package.json") => Some(Kind::NodeModules),
        "__pycache__" => Some(Kind::PyCache),
        ".venv" | "venv" | "env" if dir.join("pyvenv.cfg").is_file() => Some(Kind::Venv),
        "dist" if beside("package.json") && untracked(dir) => Some(Kind::Web),
        ".next" | ".nuxt" | ".svelte-kit" | ".turbo" | ".parcel-cache" | ".angular" if beside("package.json") => Some(Kind::Web),
        ".dart_tool" if beside("pubspec.yaml") => Some(Kind::Flutter),
        "build" if beside("pubspec.yaml") && untracked(dir) => Some(Kind::Flutter),
        "build" if (beside("build.gradle") || beside("build.gradle.kts")) && untracked(dir) => Some(Kind::Gradle),
        _ => None,
    }
}

/// True only when Git confirms nothing in the folder is part of the project's history.
fn untracked(dir: &Path) -> bool {
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name()) else { return false };
    let mut git = sys::hidden("git");
    git.arg("-C").arg(parent).args(["ls-files", "--"]).arg(name);
    git.output().is_ok_and(|o| o.status.success() && o.stdout.is_empty())
}

pub fn find(dir: &Path, depth: u8) -> Vec<Build> {
    if let Some(kind) = identify(dir) {
        return vec![Build { kind, dir: dir.to_path_buf() }];
    }
    if depth == 0 {
        return vec![];
    }
    disk::children(dir)
        .into_par_iter()
        .filter(|(p, m)| {
            let n = lower(p);
            // Dot folders belong to tools: .vscode/extensions holds node_modules that extensions need to run.
            let tool = n.starts_with('$') || n.starts_with('.') || SKIP.contains(&n.as_str());
            m.is_dir() && !disk::is_link(m) && (!tool || OUTPUT.contains(&n.as_str()) && n != ".git")
        })
        .flat_map(|(p, _)| if lower(&p) == "node_modules" { find(&p, 0) } else { find(&p, depth - 1) })
        .collect()
}

/// Days since the project's own files, or this build, last changed.
pub fn idle_days(b: &Build) -> u64 {
    let project = b.dir.parent().unwrap_or(&b.dir);
    // Look at the whole repository, so work on one half of an app counts for the other half.
    let repo = project.ancestors().take(4).find(|a| a.join(".git").exists()).unwrap_or(project);
    let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
    let newest = [newest_in(repo), modified(&b.dir), modified(&b.dir.join(".rustc_info.json"))].into_iter().flatten().max();
    newest.map_or(0, |t| SystemTime::now().duration_since(t).unwrap_or(Duration::ZERO).as_secs() / 86400)
}

/// Projects in one repository share an answer, so its files are only read once a minute.
fn newest_in(repo: &Path) -> Option<SystemTime> {
    type Seen = std::collections::HashMap<PathBuf, (std::time::Instant, Option<SystemTime>)>;
    static SEEN: std::sync::Mutex<Option<Seen>> = std::sync::Mutex::new(None);
    let lock = || SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, t)) = lock().get_or_insert_default().get(repo) {
        if at.elapsed() < Duration::from_secs(60) {
            return *t;
        }
    }
    let t = newest_source(repo, 7);
    lock().get_or_insert_default().insert(repo.into(), (std::time::Instant::now(), t));
    t
}

fn newest_source(dir: &Path, depth: u8) -> Option<SystemTime> {
    disk::children(dir)
        .into_par_iter()
        .filter_map(|(p, m)| {
            if disk::is_link(&m) {
                None
            } else if m.is_dir() {
                (depth > 0 && !OUTPUT.contains(&lower(&p).as_str())).then(|| newest_source(&p, depth - 1)).flatten()
            } else {
                m.modified().ok()
            }
        })
        .max()
}

/// Whether installing again would bring back the same packages.
pub fn can_reinstall(b: &Build) -> bool {
    let files: &[&str] = match b.kind {
        Kind::NodeModules => &["package-lock.json", "yarn.lock", "pnpm-lock.yaml", "bun.lock", "bun.lockb"],
        Kind::Venv => &["requirements.txt", "pyproject.toml", "Pipfile", "environment.yml"],
        _ => return true,
    };
    // In a monorepo the lock file sits a few folders up.
    b.dir.ancestors().skip(1).take(if b.kind == Kind::Venv { 1 } else { 4 }).any(|d| files.iter().any(|f| d.join(f).is_file()))
}

pub fn saved_folder() -> PathBuf {
    crate::config::home().join("Documents").join("Broom saved installers")
}

/// Installers, plus programs sitting directly in a Rust `release` folder.
pub fn worth_saving(b: &Build) -> Vec<PathBuf> {
    fn walk(dir: &Path, top: &Path, kind: Kind, out: &mut Vec<PathBuf>) {
        let rust = kind == Kind::Rust;
        for (p, m) in disk::children(dir) {
            if disk::is_link(&m) {
                continue;
            }
            if m.is_dir() {
                if !["deps", "build", "incremental", ".fingerprint", "examples", "intermediates", "nsis-tmp"].contains(&lower(&p).as_str()) {
                    walk(&p, top, kind, out);
                }
                continue;
            }
            let ext = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            let installer = ["msi", "msix", "appx", "apk", "aab", "deb", "rpm", "dmg", "appimage"].contains(&ext.as_str());
            let in_bundle = p.components().any(|c| c.as_os_str() == "bundle") && ["exe", "sig", "zip"].contains(&ext.as_str());
            let program = lower(dir) == "release" && (["exe", "dll", "so", "dylib"].contains(&ext.as_str()) || cfg!(not(windows)) && ext.is_empty() && !lower(&p).starts_with('.'));
            let web_app = kind == Kind::Web && ext == "exe" && dir == top;
            if installer || web_app || rust && (in_bundle || program) {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    if !matches!(b.kind, Kind::NodeModules | Kind::Venv | Kind::PyCache) {
        walk(&b.dir, &b.dir, b.kind, &mut out);
    }
    out
}

/// Copies everything worth keeping into `dest`. Any error means the build must not be deleted.
pub fn save(b: &Build, dest: &Path) -> io::Result<usize> {
    let files = worth_saving(b);
    let project = b.dir.parent().unwrap_or(&b.dir);
    let name: Vec<_> = project.components().skip(if cfg!(windows) { 2 } else { 1 }).map(|c| c.as_os_str().to_string_lossy()).collect();
    for f in &files {
        let to = dest.join(name.join(" - ")).join(f.strip_prefix(&b.dir).map_err(io::Error::other)?);
        fs::create_dir_all(to.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        let to = free_name(&to, f)?;
        let Some(to) = to else { continue };
        fs::copy(f, &to)?;
        if !same(f, &to)? {
            return Err(io::Error::other("copy did not match"));
        }
    }
    Ok(files.len())
}

fn same(a: &Path, b: &Path) -> io::Result<bool> {
    Ok(fs::metadata(a)?.len() == fs::metadata(b)?.len() && fs::read(a)? == fs::read(b)?)
}

/// Never overwrites an earlier saved file. None means an identical copy is already there.
fn free_name(to: &Path, from: &Path) -> io::Result<Option<PathBuf>> {
    let mut p = to.to_path_buf();
    let mut n = 2;
    while p.exists() {
        if same(from, &p)? {
            return Ok(None);
        }
        let (stem, ext) = (to.file_stem().unwrap_or_default().to_string_lossy(), to.extension().unwrap_or_default().to_string_lossy());
        p = to.with_file_name(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    Ok(Some(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(root: &Path, files: &[&str]) {
        for f in files {
            fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
            fs::write(root.join(f), f).unwrap();
        }
    }
    fn sandbox(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("broom-proj-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn finds_real_builds_and_ignores_lookalikes() {
        let r = sandbox("find");
        make(&r, &[
            "rs/Cargo.toml", "rs/target/.rustc_info.json", "web/package.json", "web/.next/x", "web/node_modules/a/package.json",
            "web/node_modules/a/node_modules/b", "mine/target/thesis.txt", "mine/build/photo.jpg", "nogit/build.gradle", "nogit/build/x",
            "py/.venv/pyvenv.cfg", "py/.venv/Lib/__pycache__/x", "py/app/__pycache__/x", "notpy/venv/tickets.txt",
            ".vscode/extensions/e/package.json", ".vscode/extensions/e/node_modules/x",
        ]);
        let mut got: Vec<_> = find(&r, 5).into_iter().map(|b| b.dir.strip_prefix(&r).unwrap().to_string_lossy().replace('\\', "/")).collect();
        got.sort();
        assert_eq!(got, ["py/.venv", "py/app/__pycache__", "rs/target", "web/.next", "web/node_modules"]);
        fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn build_folder_tracked_by_git_is_left_alone() {
        let r = sandbox("git");
        make(&r, &["build.gradle", "build/keep.txt"]);
        let git = |a: &[&str]| assert!(sys::hidden("git").arg("-C").arg(&r).args(a).output().unwrap().status.success());
        git(&["init"]);
        assert_eq!(find(&r, 2).len(), 1);
        git(&["add", "-f", "build/keep.txt"]);
        assert_eq!(find(&r, 2).len(), 0);
        fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn saves_installers_without_overwriting() {
        let r = sandbox("save");
        make(&r, &["p/target/release/app.exe", "p/target/release/bundle/nsis/setup.exe", "p/target/release/deps/junk.exe", "p/target/debug/app.exe"]);
        let b = Build { kind: Kind::Rust, dir: r.join("p/target") };
        let dest = r.join("saved");
        assert_eq!(save(&b, &dest).unwrap(), 2);
        assert_eq!(save(&b, &dest).unwrap(), 2);
        let count = || dest.read_dir().unwrap().next().unwrap().unwrap().path().join("release").read_dir().unwrap().count();
        assert_eq!(count(), 2); // app.exe and bundle; the identical copy wasn't duplicated
        fs::write(r.join("p/target/release/app.exe"), "newer build").unwrap();
        save(&b, &dest).unwrap();
        assert_eq!(count(), 3);
        fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn a_failed_save_is_an_error() {
        let r = sandbox("fail");
        make(&r, &["p/target/release/app.exe", "blocked"]);
        let b = Build { kind: Kind::Rust, dir: r.join("p/target") };
        assert!(save(&b, &r.join("blocked")).is_err()); // destination is a file
        fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn packages_need_a_lock_file_to_be_replaceable() {
        let r = sandbox("lock");
        make(&r, &["a/package-lock.json", "a/apps/web/node_modules/x", "b/node_modules/x", "c/requirements.txt", "c/.venv/pyvenv.cfg", "d/.venv/pyvenv.cfg"]);
        let ok = |kind, p: &str| can_reinstall(&Build { kind, dir: r.join(p) });
        assert!(ok(Kind::NodeModules, "a/apps/web/node_modules") && !ok(Kind::NodeModules, "b/node_modules"));
        assert!(ok(Kind::Venv, "c/.venv") && !ok(Kind::Venv, "d/.venv"));
        fs::remove_dir_all(r).unwrap();
    }

    #[test]
    fn a_project_touched_today_is_not_idle() {
        let r = sandbox("idle");
        make(&r, &["Cargo.toml", "src/main.rs", "target/.rustc_info.json"]);
        assert_eq!(idle_days(&Build { kind: Kind::Rust, dir: r.join("target") }), 0);
        fs::remove_dir_all(r).unwrap();
    }
}
