//! Turns a typed request into something Broom can show for approval. Nothing here deletes anything.
//! It runs on this PC with fixed rules, so an unclear request is refused instead of guessed.

#[derive(Clone, Debug, PartialEq)]
pub enum Topic {
    Full,
    Dev,
    System,
    Temp,
    Rust,
    Web,
    NodeModules,
    Python,
    Flutter,
    Gradle,
    Dotnet,
    Go,
    Electron,
    Browsers,
    Apps,
    RecycleBin,
    OldWindows,
    AiModels,
    Playwright,
    Crashes,
    Docker,
    /// One item by name, such as "chrome".
    Named(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Duplicates,
    Blurry,
    Screenshots,
    OldMedia,
    UnusedApps,
    Debloat,
    BigFolders,
    Quarantine,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Clean { want: Vec<Topic>, avoid: Vec<Topic>, also: Option<Tool> },
    Open(Tool),
    FreeRam,
    CallMe(String),
    Help,
    Protected,
    Unknown,
}

const NAMED: [&str; 14] = [
    "chrome", "edge", "brave", "firefox", "discord", "vscode", "cursor", "antigravity", "slack", "figma", "github", "notion",
    "postman", "nuvio",
];

fn topic(w: &str) -> Option<Topic> {
    use Topic::*;
    let table: [(&[&str], Topic); 20] = [
        (&["temp", "tmp", "temps", "temporary"], Temp),
        (&["rust", "cargo", "rustup", "target", "targets"], Rust),
        (&["dev", "devs", "developer", "development", "coding", "programming", "code", "builds"], Dev),
        (&["windows", "system", "diskcleanup", "update", "updates", "thumbnail", "thumbnails", "macos", "linux"], System),
        (&["node", "npm", "pnpm", "yarn", "javascript", "js", "nextjs", "next", "web"], Web),
        (&["nodemodules"], NodeModules),
        (&["python", "pip", "uv", "venv"], Python),
        (&["flutter", "dart"], Flutter),
        (&["gradle", "java", "android", "kotlin"], Gradle),
        (&["nuget", "dotnet", "csharp"], Dotnet),
        (&["go", "golang"], Go),
        (&["electron"], Electron),
        (&["browser", "browsers"], Browsers),
        (&["app", "apps", "programs", "software"], Apps),
        (&["recyclebin", "trash", "bin"], RecycleBin),
        (&["oldwindows"], OldWindows),
        (&["huggingface", "models", "ai"], AiModels),
        (&["playwright"], Playwright),
        (&["docker"], Docker),
        (&["crash", "crashes", "dumps"], Crashes),
    ];
    if let Some(n) = NAMED.iter().find(|n| same_word(w, n)) {
        return Some(Named(n));
    }
    table.into_iter().find(|(words, _)| words.iter().any(|k| same_word(w, k))).map(|(_, t)| t)
}

/// Exact match, or one typo in a word long enough for that to be safe.
fn same_word(typed: &str, known: &str) -> bool {
    typed == known || known.len() >= 6 && typed.len() >= 5 && one_typo(typed, known)
}

fn one_typo(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    let (la, lb) = (a.len(), b.len());
    let swapped = la == lb && start + 2 <= la && a[start] == b[start + 1] && a[start + 1] == b[start] && a[start + 2..] == b[start + 2..];
    swapped || la.abs_diff(lb) <= 1 && start + end >= la.max(lb) - 1
}

pub fn parse(text: &str) -> Reply {
    if let Some(name) = asked_name(text) {
        return Reply::CallMe(name);
    }
    let mut t = text.to_lowercase().replace('’', "'");
    for (from, to) in [
        ("%temp%", " temp "), ("don't", " not "), ("dont ", " not "), ("do not", " not "), ("haven't", " not "), ("havent ", " not "),
        ("windows.old", " oldwindows "), ("old windows version", " oldwindows "), ("old windows install", " oldwindows "),
        ("previous windows version", " oldwindows "), ("previous windows install", " oldwindows "), ("old version of windows", " oldwindows "),
        ("old versions of windows", " oldwindows "), ("previous version of windows", " oldwindows "), ("previous versions of windows", " oldwindows "),
        ("node_modules", " nodemodules "), ("node modules", " nodemodules "), ("vs code", " vscode "), ("visual studio code", " vscode "),
        ("github desktop", " github "), ("recycle bin", " recyclebin "), ("disk cleanup", " diskcleanup "), ("disk clean up", " diskcleanup "),
        ("hugging face", " huggingface "), ("screen shot", " screenshot "), ("screen recording", " screenshot "), ("next.js", " nextjs "),
        (".next", " nextjs "), (".net", " dotnet "), ("node.js", " node "), ("free up", " clear "), ("get rid of", " clear "), ("long time", " "),
        (".", " . "), (";", " . "), ("\n", " . "), (" then ", " . "),
    ] {
        t = t.replace(from, to);
    }
    let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric() && c != '.').filter(|w| !w.is_empty()).collect();
    let has = |list: &[&str]| words.iter().any(|w| list.iter().any(|k| same_word(w, k)));

    let (mut want, mut avoid) = (vec![], vec![]);
    let (mut full, mut protected, mut unused) = (false, false, false);
    // "keep", "except" and similar cover everything after them until a new instruction starts.
    let (mut negative, mut named_something) = (false, false);
    for w in &words {
        match *w {
            "." => negative = false,
            "not" | "except" | "without" | "keep" | "leave" | "skip" | "excluding" | "besides" | "avoid" | "no" | "but" => {
                (negative, named_something) = (true, *w == "but");
            }
            "used" | "use" | "touched" | "opened" | "open" if negative && !named_something => (unused, negative) = (true, false),
            "clean" | "clear" | "delete" | "remove" | "wipe" | "erase" | "purge" | "also" if negative => negative = !named_something,
            "full" | "everything" | "entire" | "whole" | "complete" | "deep" | "junk" | "cache" | "caches" | "space" | "storage" if !negative => full = true,
            "document" | "documents" | "downloads" | "desktop" | "music" | "files" | "system32" | "registry" | "passwords" | "folder" | "projects"
                if !negative => protected = true,
            _ => {
                if let Some(t) = topic(w) {
                    if negative {
                        named_something = true;
                        avoid.push(t);
                    } else if !want.contains(&t) {
                        want.push(t);
                    }
                }
            }
        }
    }

    let photos = has(&["photo", "photos", "picture", "pictures", "pic", "pics", "image", "images", "video", "videos", "vid", "vids"]);
    let old = has(&["old", "older", "dated", "ancient", "outdated"]);
    unused |= has(&["unused", "untouched", "never"]);
    let tool = if has(&["quarantine", "quarantined"]) {
        Some(Tool::Quarantine)
    } else if has(&["debloat", "bloat", "bloatware"]) {
        Some(Tool::Debloat)
    } else if has(&["duplicate", "duplicates", "redundant", "copies"]) {
        Some(Tool::Duplicates)
    } else if has(&["blurry", "blurred", "blur"]) {
        Some(Tool::Blurry)
    } else if has(&["screenshot", "screenshots", "recordings"]) {
        Some(Tool::Screenshots)
    } else if photos && old {
        Some(Tool::OldMedia)
    } else if want.contains(&Topic::Apps) && (unused || old) {
        Some(Tool::UnusedApps)
    } else if has(&["big", "biggest", "large", "largest", "huge"]) || t.contains("using my space") || t.contains("taking up") {
        Some(Tool::BigFolders)
    } else {
        None
    };
    if tool == Some(Tool::UnusedApps) || tool == Some(Tool::Debloat) {
        want.retain(|t| *t != Topic::Apps && *t != Topic::System);
    }

    // A precise word wins over a broad one: "the dev stuff rust uses" means Rust.
    let broad = |t: &Topic| matches!(t, Topic::Dev | Topic::System);
    if want.iter().any(|t| !broad(t) && *t != Topic::Temp) {
        want.retain(|t| *t != Topic::Dev);
    }
    if full && want.iter().all(|t| *t == Topic::System) && tool.is_none() {
        if photos || protected {
            return Reply::Protected;
        }
        want = vec![Topic::Full];
    }
    // "junk files" and "temp files" are fine; "all my files" is not.
    if !want.is_empty() {
        return Reply::Clean { want, avoid, also: tool };
    }
    if let Some(t) = tool {
        return Reply::Open(t);
    }
    if photos || protected {
        return Reply::Protected;
    }
    if has(&["ram", "memory", "slow", "lagging", "faster"]) {
        return Reply::FreeRam;
    }
    if has(&["help", "hello", "hi", "hey"]) { Reply::Help } else { Reply::Unknown }
}

fn asked_name(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let at = ["call me ", "my name is "].iter().find_map(|p| lower.find(p).map(|i| i + p.len()))?;
    clean_name(text.get(at..)?.split([',', '.', '!', '?', '\n']).next()?)
}

pub fn clean_name(s: &str) -> Option<String> {
    let n: String = s.trim().chars().filter(|c| !c.is_control()).take(24).collect();
    (!n.trim().is_empty()).then(|| n.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::{Reply::*, Tool::*, Topic::*, *};

    fn clean(want: &[Topic], avoid: &[Topic]) -> Reply {
        Clean { want: want.to_vec(), avoid: avoid.to_vec(), also: None }
    }

    #[test]
    fn everyday_requests() {
        for (text, reply) in [
            ("im running out of space clean the dev stuff that rust uses", clean(&[Rust], &[])),
            ("clear up my rust env", clean(&[Rust], &[])),
            ("clear temp", clean(&[Temp], &[])),
            ("clear %temp%", clean(&[Temp], &[])),
            ("perform a full system clean", clean(&[Full], &[])),
            ("I'm running out of space", clean(&[Full], &[])),
            ("clean everything", clean(&[Full], &[])),
            ("clean my dev environment", clean(&[Dev], &[])),
            ("clean windows", clean(&[System], &[])),
            ("run disk cleanup", clean(&[System], &[])),
            ("clear chrome cache", clean(&[Named("chrome")], &[])),
            ("empty the recycle bin", clean(&[RecycleBin], &[])),
            ("delete node_modules", clean(&[NodeModules], &[])),
            ("clean python and gradle", clean(&[Python, Gradle], &[])),
            ("clear all temp files", clean(&[Temp], &[])),
            ("clean docker", clean(&[Docker], &[])),
            ("claen fluter", clean(&[Flutter], &[])),
        ] {
            assert_eq!(parse(text), reply, "{text}");
        }
    }

    #[test]
    fn things_to_keep_are_kept() {
        for (text, reply) in [
            ("clean everything except rust", clean(&[Full], &[Rust])),
            ("clean everything but chrome and edge", clean(&[Full], &[Named("chrome"), Named("edge")])),
            ("full clean, keep the recycle bin", clean(&[Full], &[RecycleBin])),
            ("don't clean chrome. clear temp", clean(&[Temp], &[Named("chrome")])),
            ("don't touch chrome, clean temp", clean(&[Temp], &[Named("chrome")])),
            ("clean rust but not temp", clean(&[Rust], &[Temp])),
            ("clean rust but also temp", clean(&[Rust, Temp], &[])),
            ("everything except downloads", clean(&[Full], &[])),
        ] {
            assert_eq!(parse(text), reply, "{text}");
        }
        for text in ["don't clean anything", "do not delete chrome", "dont clear temp", "keep rust"] {
            assert_eq!(parse(text), Unknown, "{text}");
        }
    }

    #[test]
    fn personal_files_are_never_a_clean() {
        for text in [
            "delete all my photos", "delete everything in documents", "wipe my downloads", "delete all my files", "clean up my pictures",
            "delete system32", "delete my projects", "delete everything in my desktop folder",
        ] {
            assert_eq!(parse(text), Protected, "{text}");
        }
        for text in ["", "asdf", "what's the weather", "format c:", "delete"] {
            assert_eq!(parse(text), Unknown, "{text}");
        }
    }

    #[test]
    fn tools_and_settings() {
        for (text, reply) in [
            ("find redundant files", Open(Duplicates)),
            ("show me blurry pics", Open(Blurry)),
            ("find really old screenshots", Open(Screenshots)),
            ("really dated pics and vids", Open(OldMedia)),
            ("apps I haven't used in a long time", Open(UnusedApps)),
            ("apps never touched", Open(UnusedApps)),
            ("debloat my windows pc", Open(Debloat)),
            ("what's using my space", Open(BigFolders)),
            ("free up ram", FreeRam),
            ("my pc is slow", FreeRam),
            ("call me Boss", CallMe("Boss".into())),
            ("open quarantine", Open(Quarantine)),
            ("help", Help),
        ] {
            assert_eq!(parse(text), reply, "{text}");
        }
    }
}
