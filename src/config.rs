use std::path::PathBuf;

pub const APP_NAME: &str = "Broom";
pub const BUILDER_NAME: &str = "Eiza™";
pub const BUILDER_URL: &str = "https://github.com/Eiza-1";
const DEFAULT_NAME: &str = "Master";

pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

/// Where Broom keeps its own small files.
pub fn data_file(name: &str) -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData/Local")).join("Broom")
    } else {
        home().join(".config/broom")
    };
    base.join(name)
}

pub fn write(name: &str, text: &str) -> bool {
    let f = data_file(name);
    f.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && std::fs::write(f, text).is_ok()
}

/// What Broom calls the user.
pub fn user_name() -> String {
    std::fs::read_to_string(data_file("name.txt"))
        .ok()
        .and_then(|s| crate::command::clean_name(&s))
        .unwrap_or_else(|| DEFAULT_NAME.into())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Projects untouched for this many days count as stale.
    pub stale_days: u64,
    /// Quarantine size limit, in tenths of a GB.
    pub quarantine_tenths: u64,
    /// Days before something in quarantine is deleted for good.
    pub quarantine_days: u64,
    /// Ask GitHub once a day whether there's a newer Broom.
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { stale_days: 14, quarantine_tenths: 20, quarantine_days: 30, check_updates: true }
    }
}

impl Settings {
    pub fn load() -> Settings {
        let text = std::fs::read_to_string(data_file("settings.txt")).unwrap_or_default();
        let d = Settings::default();
        let get = |key: &str, default: u64, min: u64, max: u64| {
            let line = text.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == key);
            line.and_then(|(_, v)| v.trim().parse().ok()).unwrap_or(default).clamp(min, max)
        };
        Settings {
            stale_days: get("stale_days", d.stale_days, 3, 365),
            quarantine_tenths: get("quarantine_tenths", d.quarantine_tenths, 5, 200),
            quarantine_days: get("quarantine_days", d.quarantine_days, 3, 365),
            check_updates: get("check_updates", d.check_updates as u64, 0, 1) == 1,
        }
    }
    pub fn save(&self) -> bool {
        let Settings { stale_days, quarantine_tenths, quarantine_days, check_updates } = self;
        write("settings.txt", &format!("stale_days={stale_days}\nquarantine_tenths={quarantine_tenths}\nquarantine_days={quarantine_days}\ncheck_updates={}\n", *check_updates as u8))
    }
    pub fn quarantine_bytes(&self) -> u64 {
        self.quarantine_tenths * (1 << 30) / 10
    }
}
