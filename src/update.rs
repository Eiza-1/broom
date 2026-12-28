//! Finds, checks and installs new versions of Broom from its GitHub releases.
use crate::{config, sys};
use serde_json::Value;
#[cfg(any(windows, test))]
use sha2::{Digest, Sha256};
#[cfg(any(windows, test))]
use std::io::Read;

const LATEST: &str = "https://api.github.com/repos/Eiza-1/broom/releases/latest";
const FILES: &str = "https://github.com/Eiza-1/broom/releases/download/";
#[cfg(not(windows))]
pub const PAGE: &str = "https://github.com/Eiza-1/broom/releases/latest";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub bytes: u64,
    url: String,
    sha256: String,
}

fn curl(args: &[&str]) -> Result<Vec<u8>, String> {
    // Windows, macOS and most Linux systems include curl. The full path stops another program answering to that name.
    let program = std::env::var("SystemRoot").map_or("curl".into(), |r| format!("{r}\\System32\\curl.exe"));
    let out = sys::hidden(&program).args(["-fsSL", "--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "10", "-A", "Broom"]).args(args).output();
    match out {
        Ok(o) if o.status.success() => Ok(o.stdout),
        Ok(_) => Err("I couldn't reach GitHub. Check your internet connection and try again.".into()),
        Err(_) => Err("This system doesn't have curl, so I can't check for updates.".into()),
    }
}

fn numbers(v: &str) -> Vec<u64> {
    v.trim_start_matches('v').split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

fn suffix() -> &'static str {
    if cfg!(windows) {
        "-setup.exe"
    } else if cfg!(target_os = "macos") {
        "-macos.zip"
    } else {
        "-linux-x64.tar.gz"
    }
}

/// The release for this system, when it's newer than `now`. Only files from Broom's own releases, with a checksum, count.
fn read(json: &[u8], now: &str) -> Option<Release> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let version = v["tag_name"].as_str()?.trim_start_matches('v').to_string();
    if numbers(&version) <= numbers(now) || !version.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let a = v["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(suffix())))?;
    let url = a["browser_download_url"].as_str()?.to_string();
    let sha256 = a["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase();
    (url.starts_with(FILES) && sha256.len() == 64).then(|| Release { version, bytes: a["size"].as_u64().unwrap_or(0), url, sha256 })
}

/// None means this is the latest version.
pub fn check() -> Result<Option<Release>, String> {
    Ok(read(&curl(&["--max-time", "20", LATEST])?, env!("CARGO_PKG_VERSION")))
}

/// Whether to look today. Once a day is enough, and only when the setting is on.
pub fn due() -> bool {
    let f = config::data_file("last-update-check.txt");
    let recent = std::fs::metadata(&f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() < 86400);
    !recent
}

pub fn checked() {
    config::write("last-update-check.txt", "");
}

#[cfg(any(windows, test))]
fn matches(r: &Release, file: &mut std::fs::File) -> bool {
    let (mut h, mut buf) = (Sha256::new(), vec![0; 1 << 18]);
    while let Ok(n) = file.read(&mut buf) {
        if n == 0 {
            return format!("{:x}", h.finalize()) == r.sha256;
        }
        h.update(&buf[..n]);
    }
    false
}

/// Downloads the new version, checks it's exactly what was published, and starts installing it. Broom should then close.
#[cfg(windows)]
pub fn install(r: &Release) -> Result<(), String> {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = config::data_file("update");
    std::fs::create_dir_all(&dir).map_err(|_| "I couldn't make room for the download.")?;
    let to = dir.join(format!("Broom-{}-setup.exe", r.version));
    let _ = std::fs::remove_file(&to);
    curl(&["--max-time", "900", "-o", &to.to_string_lossy(), &r.url])?;
    // Kept open for reading only until the installer starts, so nothing can swap the file after it's checked.
    let mut f = std::fs::File::options().read(true).share_mode(1).open(&to).map_err(|_| "The download didn't finish. Try again.")?;
    if !matches(r, &mut f) {
        drop(f);
        let _ = std::fs::remove_file(&to);
        return Err("The download didn't match what was published, so I deleted it. Try again later.".into());
    }
    sys::hidden(&to.to_string_lossy()).args(["/S", "/RELAUNCH"]).spawn().map(drop).map_err(|_| "Windows didn't let the installer start.".into())
}

/// Linux and macOS open the download page, because where Broom lives there is up to the user.
#[cfg(not(windows))]
pub fn install(_: &Release) -> Result<(), String> {
    sys::open(PAGE);
    Err("I opened the download page. Install the new version over this one.".into())
}

/// Clears an installer that has done its job, and says when this is the first run of a new version.
pub fn just_updated() -> bool {
    let _ = std::fs::remove_dir_all(config::data_file("update"));
    let now = env!("CARGO_PKG_VERSION");
    let before = std::fs::read_to_string(config::data_file("version.txt")).unwrap_or_default();
    if before != now {
        config::write("version.txt", now);
    }
    !before.is_empty() && numbers(&before) < numbers(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(tag: &str, url: &str, digest: &str) -> String {
        format!(r#"{{"tag_name":"{tag}","assets":[{{"name":"Broom-9.9.9{}","size":5,"browser_download_url":"{url}","digest":"{digest}"}}]}}"#, suffix())
    }

    #[test]
    fn only_newer_checked_releases_from_broom_count() {
        let (url, sum) = (format!("{FILES}v9.9.9/x"), format!("sha256:{}", "a".repeat(64)));
        let ok = |t: &str, u: &str, s: &str| read(json(t, u, s).as_bytes(), "0.9.10").is_some();
        assert!(ok("v0.10.0", &url, &sum) && ok("v0.9.11", &url, &sum) && ok("v1.0", &url, &sum));
        assert!(!ok("v0.9.10", &url, &sum) && !ok("v0.9.9", &url, &sum) && !ok("v9.0-beta", &url, &sum));
        assert!(!ok("v9.9.9", "https://example.com/x", &sum) && !ok("v9.9.9", &url, "") && !ok("v9.9.9", &url, "md5:1"));
        assert_eq!(read(b"not json", "0.1.0"), None);
    }

    #[test]
    fn a_changed_download_is_refused() {
        let f = std::env::temp_dir().join(format!("broom-up-{}", std::process::id()));
        std::fs::write(&f, "installer").unwrap();
        let r = |sha256: String| Release { version: "1".into(), bytes: 0, url: String::new(), sha256 };
        let good = format!("{:x}", Sha256::digest("installer"));
        assert!(matches(&r(good), &mut std::fs::File::open(&f).unwrap()));
        assert!(!matches(&r("a".repeat(64)), &mut std::fs::File::open(&f).unwrap()));
        std::fs::remove_file(f).unwrap();
    }

    /// Reads the real release page. Downloads nothing.
    #[test]
    #[ignore]
    fn reads_the_live_release() {
        let r = read(&curl(&[LATEST]).unwrap(), "0.0.1").expect("a release for this system");
        println!("{r:?}");
    }
}
