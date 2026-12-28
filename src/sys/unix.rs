use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use sysinfo::{Disks, ProcessesToUpdate, System};

pub fn hidden(program: &str) -> Command {
    Command::new(program)
}

pub fn reduce_motion() -> bool {
    false
}

/// Broom only cleans the user's own folders here, so it never needs root.
pub fn is_admin() -> bool {
    true
}

pub fn relaunch_as_admin(_request: &str) -> bool {
    false
}

fn opener() -> Command {
    Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" })
}

pub fn open(target: &str) {
    let _ = opener().arg(target).spawn();
}

pub fn show_in_explorer(path: &Path) {
    let mut c = opener();
    if cfg!(target_os = "macos") {
        c.arg("-R").arg(path);
    } else {
        c.arg(if path.is_dir() { path } else { path.parent().unwrap_or(path) });
    }
    let _ = c.spawn();
}

/// Projects and personal files live in the home folder.
pub fn search_roots() -> Vec<PathBuf> {
    vec![crate::config::home()]
}

pub fn disk_space() -> (u64, u64) {
    let home = crate::config::home();
    Disks::new_with_refreshed_list()
        .iter()
        .filter(|d| home.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().components().count())
        .map_or((0, 0), |d| (d.available_space(), d.total_space()))
}

pub fn memory() -> (u64, u64) {
    let mut s = System::new();
    s.refresh_memory();
    (s.available_memory(), s.total_memory())
}

pub fn running() -> HashSet<String> {
    let mut s = System::new();
    s.refresh_processes(ProcessesToUpdate::All, true);
    s.processes().values().map(|p| p.name().to_string_lossy().to_lowercase()).collect()
}

pub fn free_ram() -> u64 {
    0
}

pub fn weekly_is_on() -> bool {
    false
}

pub fn set_weekly(_on: bool) -> bool {
    false
}

pub fn recycle_bin() -> crate::disk::Stats {
    Default::default()
}

pub fn empty_recycle_bin() -> bool {
    false
}

pub fn disk_cleanup() -> bool {
    false
}

pub fn remove_old_windows() -> bool {
    false
}

/// Only Windows needs this. The others already share the processor fairly.
pub fn be_gentle() {}

/// True when the home folder is on a spinning hard drive.
pub fn spins() -> bool {
    static SPINS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SPINS.get_or_init(|| {
        let home = crate::config::home();
        let disks = Disks::new_with_refreshed_list();
        disks.iter().filter(|d| home.starts_with(d.mount_point())).max_by_key(|d| d.mount_point().components().count()).is_some_and(|d| d.kind() == sysinfo::DiskKind::HDD)
    })
}
