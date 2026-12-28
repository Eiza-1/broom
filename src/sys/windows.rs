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
    let safe: String = request.chars().filter(|c| c.is_alphanumeric() || " %_.,;'-+()&".contains(*c)).collect();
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
    family().into_iter().map(|p| (p.0, p.2)).collect()
}

/// Every running program: its number, the number of the one that started it, and its file name.
fn family() -> Vec<(u32, u32, String)> {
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
            out.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase()));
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

/// Lets other programs go first while this thread works in the background.
pub fn be_gentle() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

/// True when the system drive is a spinning hard drive, where reading many places at once is slower than one at a time.
pub fn spins() -> bool {
    static SPINS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SPINS.get_or_init(|| {
        use windows_sys::Win32::System::{IO::DeviceIoControl, Ioctl::*};
        // Lets people with a wrongly detected drive, and the tests, choose.
        if let Ok(v) = std::env::var("BROOM_HDD") {
            return v == "1";
        }
        let drive = format!("\\\\.\\{}", std::env::var("SystemDrive").unwrap_or("C:".into()));
        unsafe {
            let h = CreateFileW(wide(drive).as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut());
            if h == INVALID_HANDLE_VALUE {
                return false;
            }
            let q = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
            // Raw bytes, because the answer's last field is a C boolean.
            let (mut out, mut got) = ([0u32; 3], 0u32);
            let ok = DeviceIoControl(h, IOCTL_STORAGE_QUERY_PROPERTY, (&raw const q).cast(), size_of_val(&q) as u32, (&raw mut out).cast(), 12, &mut got, null_mut());
            CloseHandle(h);
            ok != 0 && got >= 9 && out[2] & 0xff != 0
        }
    })
}

/// The full path of a running program.
fn program_of(pid: u32) -> Option<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let (mut buf, mut n) = (vec![0u16; 1024], 1024u32);
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n);
        CloseHandle(h);
        (ok != 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])))
    }
}

/// Closes every program running from inside these folders. Never Broom itself.
pub fn close_programs_in(dirs: &[PathBuf]) {
    let mut closed = false;
    for (pid, _) in processes() {
        if pid <= 4 || pid == std::process::id() {
            continue;
        }
        if program_of(pid).is_some_and(|p| dirs.iter().any(|d| crate::disk::inside(&p, d))) {
            unsafe {
                let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
                if !h.is_null() {
                    closed |= TerminateProcess(h, 1) != 0;
                    CloseHandle(h);
                }
            }
        }
    }
    if closed {
        std::thread::sleep(std::time::Duration::from_millis(600)); // let Windows release the files
    }
}

#[derive(Debug, PartialEq)]
pub enum NoStart {
    /// The user said no when Windows asked for permission.
    Refused,
    Failed(u32),
}

/// A program Broom started, together with everything it starts in turn. Uninstallers often hand over to a copy of themselves.
pub struct Run {
    handle: HANDLE,
    path: String,
    /// Running before it started, so never part of it.
    before: HashSet<u32>,
    mine: HashSet<u32>,
}

// The handle is only used by whoever owns the Run, and works from any thread.
unsafe impl Send for Run {}

/// Starts a program the way Explorer does, so Windows can ask for permission when the program needs it.
pub fn start(program: &str, args: &str) -> Result<Run, NoStart> {
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
    let before = processes().into_iter().map(|p| p.0).collect();
    // Not the app's own folder, which couldn't be removed while a program is working in it.
    let from = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()) + "\\System32";
    let (file, args, from) = (wide(program), wide(args), wide(from));
    unsafe {
        let com = CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        let mut i: SHELLEXECUTEINFOW = std::mem::zeroed();
        i.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        i.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        (i.lpFile, i.lpParameters, i.lpDirectory, i.nShow) = (file.as_ptr(), args.as_ptr(), from.as_ptr(), SW_SHOWNORMAL);
        let ok = ShellExecuteExW(&mut i) != 0;
        let why = GetLastError();
        if com >= 0 {
            CoUninitialize();
        }
        if !ok {
            return Err(if why == ERROR_CANCELLED { NoStart::Refused } else { NoStart::Failed(why) });
        }
        let pid = if i.hProcess.is_null() { 0 } else { GetProcessId(i.hProcess) };
        Ok(Run { handle: i.hProcess, path: program.to_lowercase(), before, mine: [pid].into_iter().filter(|p| *p != 0).collect() })
    }
}

impl Run {
    /// Its exit code, once it has ended.
    pub fn code(&self) -> Option<u32> {
        let mut code = 0;
        unsafe { (!self.handle.is_null() && WaitForSingleObject(self.handle, 0) == WAIT_OBJECT_0 && GetExitCodeProcess(self.handle, &mut code) != 0).then_some(code) }
    }

    /// Whether anything it started is still working. Call it often, so nothing in the chain is missed.
    pub fn working(&mut self) -> bool {
        // A goodbye page left open in a browser isn't work.
        const NOT_WORK: [&str; 12] = ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe", "iexplore.exe", "explorer.exe", "msedgewebview2.exe", "conhost.exe", "werfault.exe", "openwith.exe"];
        let all = family();
        // More than once, because a child can come before its parent in the list.
        loop {
            let n = self.mine.len();
            for (pid, parent, _) in &all {
                if self.mine.contains(parent) && !self.before.contains(pid) && *pid != 0 {
                    self.mine.insert(*pid);
                }
            }
            if n == self.mine.len() {
                break;
            }
        }
        all.iter().any(|(pid, _, name)| self.mine.contains(pid) && !NOT_WORK.contains(&name.as_str()))
    }

    /// Whether another copy of the same program is open. Launchers such as Steam pass the job to the one already running.
    pub fn handed_over(&self) -> bool {
        let name = self.path.rsplit('\\').next().unwrap_or_default();
        processes().iter().any(|(pid, n)| n == name && !self.mine.contains(pid) && program_of(*pid).is_some_and(|p| p.to_string_lossy().to_lowercase() == self.path))
    }

    /// The window it's showing, if any.
    pub fn window(&self) -> Option<isize> {
        window_of(&self.mine)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { CloseHandle(self.handle) };
        }
    }
}

fn window_of(pids: &HashSet<u32>) -> Option<isize> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible};
    struct Look<'a>(&'a HashSet<u32>, Option<isize>);
    unsafe extern "system" fn each(w: HWND, look: LPARAM) -> i32 {
        unsafe {
            let look = &mut *(look as *mut Look);
            let (mut pid, mut r) = (0, RECT { left: 0, top: 0, right: 0, bottom: 0 });
            GetWindowThreadProcessId(w, &mut pid);
            let real = look.0.contains(&pid) && IsWindowVisible(w) != 0 && GetWindowRect(w, &mut r) != 0 && r.right - r.left > 120 && r.bottom - r.top > 60;
            if real {
                look.1 = Some(w as isize);
            }
            !real as i32
        }
    }
    let mut look = Look(pids, None);
    unsafe { EnumWindows(Some(each), &raw mut look as LPARAM) };
    look.1
}

/// Puts a window in front of everything else.
pub fn show_window(w: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
    unsafe {
        if IsIconic(w as HWND) != 0 {
            ShowWindow(w as HWND, SW_RESTORE);
        }
        SetForegroundWindow(w as HWND);
    }
}

/// Asks Windows to delete something at the next restart. Needs administrator access.
pub fn delete_on_restart(path: &Path) -> bool {
    unsafe { MoveFileExW(wide(path).as_ptr(), null(), MOVEFILE_DELAY_UNTIL_REBOOT) != 0 }
}

/// An icon from a program, library or .ico file, as (width, height, RGBA).
pub fn icon(file: &Path, index: i32) -> Option<(usize, usize, Vec<u8>)> {
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW};
    const SIDE: i32 = 64;
    unsafe {
        let (mut h, mut id): (HICON, u32) = (null_mut(), 0);
        let n = PrivateExtractIconsW(wide(file).as_ptr(), index, SIDE, SIDE, &mut h, &mut id, 1, 0);
        if n == 0 || n == u32::MAX || h.is_null() {
            return None;
        }
        let mut info: ICONINFO = std::mem::zeroed();
        let ok = GetIconInfo(h, &mut info);
        DestroyIcon(h);
        if ok == 0 {
            return None;
        }
        let dc = GetDC(null_mut());
        let read = |bmp: HBITMAP| {
            let mut b: BITMAPINFO = std::mem::zeroed();
            b.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: SIDE, biHeight: -SIDE, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            let mut px = vec![0u8; (SIDE * SIDE * 4) as usize];
            (GetDIBits(dc, bmp, 0, SIDE as u32, px.as_mut_ptr().cast(), &mut b, DIB_RGB_COLORS) != 0).then_some(px)
        };
        let color = if info.hbmColor.is_null() { None } else { read(info.hbmColor) };
        let mask = read(info.hbmMask);
        ReleaseDC(null_mut(), dc);
        for b in [info.hbmColor, info.hbmMask] {
            if !b.is_null() {
                DeleteObject(b);
            }
        }
        let mut px = color?;
        // Old icons have no transparency of their own, only a black and white mask.
        let no_alpha = px.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
        for (n, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            p.swap(0, 2);
            if no_alpha {
                p[3] = if mask.as_ref().is_some_and(|m| m[n * 4] != 0) { 0 } else { 255 };
            }
        }
        Some((SIDE as usize, SIDE as usize, px))
    }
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

    #[test]
    #[ignore]
    fn how_long_watching_takes() {
        let mut run = super::start("cmd.exe", "/c ping -n 4 127.0.0.1 >nul").unwrap();
        let t = std::time::Instant::now();
        (0..20).for_each(|_| assert!(run.working()));
        let a = t.elapsed() / 20;
        let t = std::time::Instant::now();
        for _ in 0..20 {
            run.window();
        }
        println!("programs {a:?}, windows {:?}", t.elapsed() / 20);
        assert!(run.working());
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
