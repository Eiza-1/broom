use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::SystemInformation::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

pub fn compressed_size(path: &Path) -> Option<u64> {
    // Verbatim form so paths over 260 characters work.
    let full = format!("\\\\?\\{}", path.display());
    let mut high = 0u32;
    unsafe {
        SetLastError(0);
        let low = GetCompressedFileSizeW(wide(full).as_ptr(), &mut high);
        (low != u32::MAX || GetLastError() == 0).then_some((high as u64) << 32 | low as u64)
    }
}

/// A command that doesn't flash a console window.
pub fn hidden(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new(program);
    c.creation_flags(0x0800_0000);
    c
}

const VOLUME_CACHES: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VolumeCaches";
const FLAG: &str = "StateFlags0077";

/// The Disk Cleanup entries Broom uses. Left out on purpose: DownloadsFolder, Previous Installations (its own choice,
/// because it removes the way back after an upgrade), Windows ESD installation files (needed to reset the PC), driver packages, language packs,
/// crash dumps and the Recycle Bin.
const SAFE_HANDLERS: [&str; 18] = [
    "Active Setup Temp Folders", "BranchCache", "D3D Shader Cache", "Delivery Optimization Files",
    "Diagnostic Data Viewer database files", "Downloaded Program Files", "Feedback Hub Archive log files", "Internet Cache Files",
    "Old ChkDsk Files", "Setup Log Files", "Temporary Files", "Temporary Setup Files", "Thumbnail Cache", "Update Cleanup",
    "Windows Defender", "Windows Error Reporting Files", "Windows Reset Log Files", "Windows Upgrade Log Files",
];

/// The previous version of Windows, kept so an upgrade can be undone.
const OLD_WINDOWS: [&str; 1] = ["Previous Installations"];

/// Ticks only these entries for our own Disk Cleanup profile, and clears the tick everywhere else.
fn select_handlers(tick: &[&str]) -> std::io::Result<usize> {
    use winreg::{RegKey, enums::*};
    let root = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(VOLUME_CACHES)?;
    let mut ticked = 0;
    for name in root.enum_keys() {
        let name = name?;
        let key = root.open_subkey_with_flags(&name, KEY_SET_VALUE)?;
        if tick.contains(&name.as_str()) {
            key.set_value(FLAG, &2u32)?;
            ticked += 1;
        } else if let Err(e) = key.delete_value(FLAG) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(e);
            }
        }
    }
    Ok(ticked)
}

/// Runs Windows' own Disk Cleanup with the safe entries and waits for it.
pub fn disk_cleanup() -> bool {
    run_cleanup(&SAFE_HANDLERS)
}

/// Windows protects these files, so its own tool has to remove them.
pub fn remove_old_windows() -> bool {
    run_cleanup(&OLD_WINDOWS)
}

fn run_cleanup(entries: &[&str]) -> bool {
    // Both kinds share one profile, so they must never overlap.
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let ready = select_handlers(entries).is_ok_and(|n| n > 0);
    let ok = ready && hidden("cleanmgr").arg("/sagerun:77").status().is_ok_and(|s| s.success());
    let _ = select_handlers(&[]);
    ok
}

const TASK: &str = "Broom weekly clean";

pub fn weekly_is_on() -> bool {
    hidden("schtasks").args(["/Query", "/TN", TASK]).output().is_ok_and(|o| o.status.success())
}

pub fn set_weekly(on: bool) -> bool {
    let mut c = hidden("schtasks");
    if on {
        let Ok(exe) = std::env::current_exe() else { return false };
        let run = format!("\"{}\" --auto", exe.display());
        c.args(["/Create", "/F", "/SC", "WEEKLY", "/D", "SUN", "/ST", "12:00", "/TN", TASK, "/TR", &run]);
    } else {
        c.args(["/Delete", "/F", "/TN", TASK]);
    }
    c.output().is_ok_and(|o| o.status.success())
}

/// True when the user has turned off animations in Windows.
pub fn reduce_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut on = 1i32;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) != 0 && on == 0 }
}

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

fn shell(verb: &str, file: impl AsRef<OsStr>, args: &str) -> bool {
    let r = unsafe {
        ShellExecuteW(null_mut(), wide(verb).as_ptr(), wide(file).as_ptr(), wide(args).as_ptr(), null(), SW_SHOWNORMAL)
    };
    r as isize > 32
}

/// True when Windows accepted and a new elevated copy is starting. `request` is shown again for approval in the new window.
pub fn relaunch_as_admin(request: &str) -> bool {
    let safe: String = request.chars().filter(|c| c.is_alphanumeric() || " %_.,;'".contains(*c)).collect();
    let args = if safe.trim().is_empty() { String::new() } else { format!("--say \"{safe}\"") };
    std::env::current_exe().is_ok_and(|exe| shell("runas", exe, &args))
}

pub fn open(target: &str) {
    shell("open", target, "");
}

pub fn show_in_explorer(path: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

pub fn search_roots() -> Vec<PathBuf> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask >> i & 1 == 1)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|d| unsafe { GetDriveTypeW(wide(d).as_ptr()) } == 3) // fixed disk
        .map(PathBuf::from)
        .collect()
}

/// (free, total) bytes on the system drive.
pub fn disk_space() -> (u64, u64) {
    let (mut free, mut total) = (0, 0);
    let drive = std::env::var("SystemDrive").unwrap_or("C:".into()) + "\\";
    unsafe { GetDiskFreeSpaceExW(wide(drive).as_ptr(), &mut free, &mut total, null_mut()) };
    (free, total)
}

/// (available, total) bytes of RAM.
pub fn memory() -> (u64, u64) {
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    unsafe { GlobalMemoryStatusEx(&mut m) };
    (m.ullAvailPhys, m.ullTotalPhys)
}

fn processes() -> Vec<(u32, String)> {
    let mut out = vec![];
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut e);
        while more != 0 {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            out.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase()));
            more = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    out
}

pub fn running() -> HashSet<String> {
    processes().into_iter().map(|p| p.1).collect()
}

/// Asks Windows to take back memory that programs hold but aren't using. Closes nothing.
/// Returns how many bytes became available.
pub fn free_ram() -> u64 {
    let before = memory().0;
    for (pid, _) in processes() {
        if pid == 0 || pid == std::process::id() {
            continue;
        }
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, 0, pid);
            if !h.is_null() {
                K32EmptyWorkingSet(h);
                CloseHandle(h);
            }
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(700));
    memory().0.saturating_sub(before)
}

pub fn recycle_bin() -> crate::disk::Stats {
    let mut i: SHQUERYRBINFO = unsafe { std::mem::zeroed() };
    i.cbSize = size_of::<SHQUERYRBINFO>() as u32;
    unsafe { SHQueryRecycleBinW(null(), &mut i) };
    crate::disk::Stats { bytes: i.i64Size as u64, files: i.i64NumItems as u64, skipped: 0 }
}

pub fn empty_recycle_bin() -> bool {
    // No confirmation, progress window or sound: the app has already asked.
    unsafe { SHEmptyRecycleBinW(null_mut(), null(), 1 | 2 | 4) >= 0 }
}

#[cfg(test)]
mod tests {
    #[test]
    fn risky_disk_cleanup_entries_are_left_out() {
        for risky in ["DownloadsFolder", "Previous Installations", "Recycle Bin", "Windows ESD installation files", "Device Driver Packages"] {
            assert!(!super::SAFE_HANDLERS.contains(&risky));
        }
    }

    /// Needs administrator rights. Sets and clears the ticks without running Disk Cleanup.
    #[test]
    #[ignore]
    fn disk_cleanup_ticks_are_set_and_removed() {
        assert!(super::select_handlers(&super::SAFE_HANDLERS).unwrap() > 10);
        assert_eq!(super::select_handlers(&super::OLD_WINDOWS).unwrap(), 1);
        assert_eq!(super::select_handlers(&[]).unwrap(), 0);
    }

    /// Changes Task Scheduler, so it only runs when asked for: cargo test -- --ignored
    #[test]
    #[ignore]
    fn weekly_switch_works_both_ways() {
        assert!(!super::weekly_is_on(), "turn the weekly clean off before running this test");
        assert!(super::set_weekly(true) && super::weekly_is_on());
        assert!(super::set_weekly(false) && !super::weekly_is_on());
    }
}
