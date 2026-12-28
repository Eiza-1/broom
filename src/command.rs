//! Turns a typed request into something Broom can show for approval. Nothing here deletes anything.
//! It runs on this PC with fixed rules, so an unclear request is refused instead of guessed.
use crate::lang;
use crate::names::{self, Known, same_word};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Duplicates,
    Blurry,
    Screenshots,
    OldMedia,
    /// Files and folders found by name.
    Search,
    AllApps,
    UnusedApps,
    Debloat,
    BigFolders,
    Quarantine,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Clean { want: Vec<Topic>, avoid: Vec<Topic>, also: Option<Tool> },
    Open(Tool),
    /// Uninstall these apps, by their place in the list `parse` was given.
    Uninstall { apps: Vec<usize>, sure: bool, all: bool },
    /// Asked to remove an app that isn't installed. It may still have left things behind.
    Gone(String),
    Find { name: String, hidden: bool },
    Update,
    Space,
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
        (&["node", "npm", "pnpm", "yarn", "javascript", "js", "nextjs"], Web),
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

/// `apps` is what's installed, so names can be recognised.
pub fn parse(text: &str, apps: &[Known]) -> Reply {
    if let Some(name) = asked_name(text) {
        return Reply::CallMe(name);
    }
    let english = lang::english(text);
    if let Some(r) = file_search(text, &english).or_else(|| about_broom(&english)) {
        return r;
    }
    match removal(&english, apps) {
        Removal::Reply(r) => r,
        Removal::Maybe(name) => match clean_request(&english) {
            Reply::Unknown => Reply::Gone(name),
            r => r,
        },
        Removal::No => clean_request(&english),
    }
}

/// Words that never belong in a file name someone is asking for.
const NAME_ENDS: [&str; 14] = ["in", "on", "from", "please", "and", "inside", "under", "anywhere", "across", "that", "which", "for", "or", "then"];

/// "find files called budget", "delete report.pdf", "show hidden files".
fn file_search(original: &str, english: &str) -> Option<Reply> {
    let words: Vec<&str> = english.split_whitespace().map(|w| w.trim_matches(|c: char| ",!?;:()".contains(c)).trim_end_matches('.')).filter(|w| !w.is_empty()).collect();
    let any = |list: &[&str]| words.iter().any(|w| list.contains(w));
    let quoted = original.split(['"', '“', '”']).nth(1).map(str::trim).filter(|q| !q.is_empty());
    let hidden = any(&["hidden"]);
    let noun = any(&["file", "files", "folder", "folders", "document", "documents", "directory"]);
    let looking = any(&["find", "search", "locate", "where", "where's", "look", "show", "list"]);
    let removing = any(&["delete", "remove", "erase", "wipe"]);
    if any(&["not", "don't", "dont", "uninstall", "duplicate", "duplicates", "screenshots", "blurry"]) || !(looking || removing || noun) {
        return None;
    }
    let found = |name: String| Some(Reply::Find { name, hidden });
    if let Some(at) = words.iter().position(|w| ["named", "called", "titled", "containing"].contains(w)).filter(|_| noun || hidden).filter(|i| *i == 0 || !["app", "program", "application", "game", "software", "apps", "programs"].contains(&words[i - 1])) {
        let name = quoted.map(str::to_lowercase).unwrap_or_else(|| words[at + 1..].iter().take_while(|w| !NAME_ENDS.contains(w)).copied().collect::<Vec<_>>().join(" "));
        return if name.is_empty() { None } else { found(name) };
    }
    if let Some(q) = quoted.filter(|_| looking || noun) {
        return found(q.to_lowercase());
    }
    // A file type such as "*.iso", or a whole file name such as "report.pdf".
    const NOT_FILES: [&str; 12] = ["js", "net", "next", "old", "venv", "nuxt", "git", "gradle", "cargo", "com", "org", "turbo"];
    for w in &words {
        let Some((stem, ext)) = w.rsplit_once('.') else { continue };
        let real = (2..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) && ext.chars().any(|c| c.is_ascii_alphabetic()) && !NOT_FILES.contains(&ext);
        if real && (noun || !stem.is_empty()) && (looking || removing) {
            return found(w.trim_start_matches('*').to_string());
        }
    }
    if hidden && noun && (looking || removing && !any(&["everything", "all", "related"])) {
        return found(String::new());
    }
    let after = words.iter().position(|w| *w == "search").filter(|i| words.get(i + 1) == Some(&"for"))?;
    let name = words[after + 2..].iter().take_while(|w| !NAME_ENDS.contains(w)).filter(|w| !["file", "files", "folder", "folders", "my", "the", "a", "all"].contains(w)).copied().collect::<Vec<_>>().join(" ");
    if name.is_empty() || topic(&name).is_some() || TOOL_WORDS.iter().any(|t| name.contains(t)) { None } else { found(name) }
}

const TOOL_WORDS: [&str; 10] = ["duplicate", "blur", "screenshot", "bloat", "unused", "old ", "big", "large", "update", "junk"];

fn about_broom(t: &str) -> Option<Reply> {
    let words = names::split(t);
    let any = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    if any(&["update", "updates", "upgrade"]) && !any(&["clean", "clear", "delete", "remove", "windows", "old"]) && (any(&["broom", "yourself", "check", "version", "latest"]) || words.len() <= 2) {
        return Some(Reply::Update);
    }
    if (t.contains("how much") || t.contains("how full")) && any(&["space", "storage", "disk", "free", "drive"]) {
        return Some(Reply::Space);
    }
    let asks = ["what can you do", "what can i say", "what can i ask", "what do you do", "how do you work", "list of commands", "show commands", "all commands"];
    (asks.iter().any(|a| t.contains(a)) || words == ["commands"]).then_some(Reply::Help)
}

enum Removal {
    Reply(Reply),
    /// Sounds like a removal of something that isn't installed, unless it's a cleaning request.
    Maybe(String),
    No,
}

/// Works out whether a sentence, however long, asks to uninstall something.
fn removal(english: &str, apps: &[Known]) -> Removal {
    let mut t = format!(" {} ", english.replace('\n', " . "));
    for (from, to) in [
        ("don't want to", " not "), ("dont want to", " not "), ("do not want to", " not "), ("don't want", " unwanted "), ("dont want", " unwanted "), ("do not want", " unwanted "), ("don't need", " unwanted "),
        ("dont need", " unwanted "), ("do not need", " unwanted "), ("no longer", " unwanted "), ("don't use", " unwanted "), ("dont use", " unwanted "), ("never use", " unwanted "), ("done with", " unwanted "),
        ("tired of", " unwanted "), ("sick of", " unwanted "), ("get rid of", " delete "), ("getting rid of", " delete "), ("be gone", " delete "), ("take off", " delete "), ("don't", " not "), ("dont ", " not "), ("do not", " not "),
        (", ", " , "), (". ", " . "), ("; ", " . "), ("! ", " . "), ("? ", " . "), (" instead of ", " . not "), (" so i can ", " . not "), (" so that ", " . not "), (" to make room for ", " . not "), (" because of ", " . not "),
    ] {
        t = t.replace(from, to);
    }
    if t.contains(" take ") && t.contains(" off ") {
        t = t.replace(" off ", " delete ");
    }
    const UNINSTALL: [&str; 12] = ["uninstall", "uninstalling", "uninstalled", "uninstallation", "leftover", "leftovers", "remnant", "remnants", "remenants", "residue", "ghost", "traces"];
    const REMOVE: [&str; 15] = ["delete", "remove", "erase", "wipe", "kill", "destroy", "trash", "unwanted", "hate", "gone", "purge", "deleted", "removed", "removing", "deleting"];
    const NOT: [&str; 11] = ["not", "except", "without", "keep", "leave", "skip", "excluding", "besides", "avoid", "but", "never"];
    let words: Vec<String> = t.split(|c: char| c.is_whitespace() || "-_/".contains(c)).flat_map(|w| if w == "." || w == "," { vec![w.to_string()] } else { names::split(w) }).collect();
    // Bloatware, unused apps, and duplicate files each have their own page.
    if words.iter().any(|w| ["unused", "untouched", "bloatware", "bloat", "debloat", "preinstalled", "duplicate", "duplicates"].contains(&w.as_str())) {
        return Removal::No;
    }
    let is = |w: &String, list: &[&str]| list.iter().any(|k| same_word(w, k));
    let (mut wanted, mut kept) = (vec![], vec![]);
    let (mut strong, mut weak, mut not, mut named) = (false, false, false, false);
    for (n, w) in words.iter().enumerate() {
        let next = words.get(n + 1);
        if w == "." {
            (not, named) = (false, false);
        } else if w == "," {
            // "don't touch chrome, uninstall steam" starts again. "except chrome, edge" carries on.
        } else if w == "but" && next.is_some_and(|x| is(x, &UNINSTALL) || is(x, &REMOVE)) {
            (not, named) = (false, false);
        } else if NOT.contains(&w.as_str()) || w == "unwanted" && next.is_some_and(|x| is(x, &UNINSTALL) || is(x, &REMOVE)) {
            (not, named) = (true, false);
        } else if is(w, &UNINSTALL) || is(w, &REMOVE) {
            if !not || named {
                not = false;
                strong |= is(w, &UNINSTALL);
                weak = true;
            }
        } else if not {
            named |= !names::common(w);
            kept.push(w.clone());
        } else {
            wanted.push(w.clone());
        }
    }
    // Clearing an app's cache isn't uninstalling it.
    let cleaning = words.iter().any(|w| ["cache", "caches", "cached", "temp", "tmp", "temporary", "junk", "history", "cookies", "downloads", "dumps", "crash", "thumbnails", "logs", "recordings", "backups", "backup", "messages", "saves", "photos", "videos", "pictures", "games", "bookmarks", "passwords"].contains(&w.as_str()));
    if !weak || cleaning && !strong {
        return Removal::No;
    }
    use Topic::*;
    let tools = |w: &String| topic(w).is_some_and(|t| matches!(t, Docker | Rust | Web | NodeModules | Python | Flutter | Gradle | Dotnet | Go | Electron | Playwright | AiModels | RecycleBin | OldWindows));
    if !strong && (wanted.iter().any(tools) || wanted.windows(2).any(|w| w[0] == "recycle" && w[1] == "bin" || w[0] == "node" && w[1] == "modules" || w[0] == "windows" && w[1] == "old")) {
        return Removal::No;
    }
    let mut hits = names::find(&wanted, apps);
    let keep = names::find(&kept, apps);
    hits.apps.retain(|a| !keep.apps.contains(a));
    if !hits.apps.is_empty() {
        let all = words.iter().any(|w| ["everything", "all", "anything", "every"].contains(&w.as_str()));
        return Removal::Reply(Reply::Uninstall { apps: hits.apps, sure: hits.sure, all });
    }
    let name: Vec<String> = wanted.into_iter().filter(|w| !names::common(w)).collect();
    match (strong, name.len()) {
        (true, 0) if words.iter().any(|w| is(w, &UNINSTALL[..4])) => Removal::Reply(Reply::Open(Tool::AllApps)),
        (true, 1..) => Removal::Reply(Reply::Gone(name[..name.len().min(3)].join(" "))),
        (false, 1..=3) if english.split_whitespace().count() <= 8 => Removal::Maybe(name.join(" ")),
        _ => Removal::No,
    }
}

/// Requests about caches, junk and personal files.
fn clean_request(english: &str) -> Reply {
    let mut t = english.replace('’', "'");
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
    // "go" is only the Go language beside a word about building. "Go through my laptop" isn't.
    let golang = words.iter().zip(words.iter().skip(1)).any(|(a, b)| *a == "go" && ["build", "cache", "caches", "lang", "modules", "env", "builds"].contains(b) || *b == "go" && ["clean", "clear", "my"].contains(a));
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
                if let Some(t) = topic(w).filter(|t| *t != Topic::Go || *w == "golang" || golang) {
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
    } else if has(&["preinstalled"]) {
        Some(Tool::Debloat)
    } else if want.contains(&Topic::Apps) && has(&["show", "list", "all", "every", "installed", "see"]) && !(unused || old) && !has(&["clean", "clear", "cache", "caches"]) {
        want.clear();
        Some(Tool::AllApps)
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
    if has(&["ram", "memory", "slow", "lagging", "laggy", "faster", "sluggish"]) {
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
            assert_eq!(parse(text, &[]), reply, "{text}");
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
            assert_eq!(parse(text, &[]), reply, "{text}");
        }
        for text in ["don't clean anything", "do not delete chrome", "dont clear temp", "keep rust"] {
            assert_eq!(parse(text, &[]), Unknown, "{text}");
        }
    }

    #[test]
    fn personal_files_are_never_a_clean() {
        for text in [
            "delete all my photos", "delete everything in documents", "wipe my downloads", "delete all my files", "clean up my pictures",
            "delete system32", "delete my projects", "delete everything in my desktop folder",
        ] {
            assert_eq!(parse(text, &[]), Protected, "{text}");
        }
        for text in ["", "asdf", "what's the weather", "format c:", "delete", "go away"] {
            assert_eq!(parse(text, &[]), Unknown, "{text}");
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
            assert_eq!(parse(text, &[]), reply, "{text}");
        }
    }

    fn on_pc(text: &str) -> (Vec<String>, bool, bool) {
        let pc = names::tests::pc();
        match parse(text, &pc) {
            Uninstall { apps, sure, all } => (apps.iter().map(|i| pc[*i].name.clone()).collect(), sure, all),
            r => panic!("{text}: {r:?}"),
        }
    }

    #[test]
    fn long_or_casual_sentences_uninstall_the_right_app() {
        for text in [
            "uninstall valorant", "delete valorant", "Please remove Valorant from my PC", "get rid of valorant completely", "i don't want valorant anymore", "I no longer need valorant", "unistall valornt",
            "hey broom so my little brother installed valorant on my laptop last week and honestly i hate it, please take it off with everything that came with it",
            "valorant is making my laptop slow, uninstall it", "delete everything related to valorant, including the hidden files and registry", "remove valorant and all its leftovers", "don't touch chrome, uninstall valorant",
            "uninstall valorant so i can install fortnite", "Desinstala Valorant por favor", "je ne veux plus valorant", "ich will valorant nicht mehr", "удали валорант", "احذف فالورانت", "卸载无畏契约", "発表 valorantをアンインストールして",
            "발로란트 삭제해줘", "abeg comot valorant", "hapus valorant", "valorant'ı kaldır", "xóa valorant", "वैलोरेंट हटाओ", "I'm done with valo, wipe it",
            "I want to keep steam but remove valorant", "find the program called valorant and delete it with all the files and registry it left",
        ] {
            let (apps, sure, _) = on_pc(text);
            assert_eq!((apps, sure), (vec!["VALORANT".to_string()], true), "{text}");
        }
    }

    #[test]
    fn brands_lists_and_exceptions() {
        assert_eq!(on_pc("delete everything google"), (vec!["Google Chrome".into(), "Google Drive".into()], false, true));
        assert_eq!(on_pc("uninstall everything from google except drive").0, ["Google Chrome"]);
        assert_eq!(on_pc("uninstall netflix, steam and packet tracer").0, ["Netflix", "Steam", "Cisco Packet Tracer 9.0.0 64Bit"]);
        assert!(!on_pc("remove google").1, "a brand is a question");
    }

    #[test]
    fn keeping_and_cleaning_never_uninstall() {
        let pc = names::tests::pc();
        for text in [
            "don't uninstall chrome", "do not delete valorant", "I don't want to uninstall chrome", "keep valorant", "delete whatsapp backups", "delete my steam games", "clear windows update leftovers", "lösche chrome nicht", "no quiero borrar chrome", "never delete steam", "ne supprime pas chrome",
            "clear chrome cache", "delete chrome cache", "clean chrome", "remove docker", "delete node_modules", "delete python cache", "clean everything except chrome", "delete my photos", "remove duplicates", "remove bloatware",
            "uninstall apps i never use", "uninstall unused apps", "delete system32", "delete all my files", "uninstall everything",
        ] {
            assert!(!matches!(parse(text, &pc), Uninstall { .. } | Gone(_)), "{text}: {:?}", parse(text, &pc));
        }
    }

    #[test]
    fn apps_that_are_not_installed_are_named() {
        let pc = names::tests::pc();
        for (text, name) in [("uninstall fortnite", "fortnite"), ("delete roblox", "roblox"), ("clean up the ghost folders from epic games", "epic")] {
            assert!(matches!(parse(text, &pc), Gone(n) if n.starts_with(name)), "{text}: {:?}", parse(text, &pc));
        }
    }

    #[test]
    fn files_are_found_by_name() {
        for (text, name, hidden) in [
            ("find files called budget", "budget", false), ("find the file named Tax Return in documents", "tax return", false), ("delete report.pdf", "report.pdf", false), ("find all .iso files", ".iso", false),
            ("search for *.mkv", ".mkv", false), ("find hidden files", "", true), ("find hidden folders called valorant", "valorant", true), ("where is the file \"My CV\"", "my cv", false),
            ("busca archivos llamados factura", "factura", false), ("search for wedding", "wedding", false),
        ] {
            assert_eq!(parse(text, &[]), Find { name: name.into(), hidden }, "{text}");
        }
    }

    #[test]
    fn other_languages_clean_too() {
        for (text, reply) in [
            ("limpia los archivos temporales", clean(&[Temp], &[])), ("nettoie tout sauf chrome", clean(&[Full], &[Named("chrome")])), ("清理临时文件", clean(&[Temp], &[])), ("очисти кэш", clean(&[Full], &[])),
            ("bersihkan semua kecuali chrome", clean(&[Full], &[Named("chrome")])), ("encontrar fotos duplicadas", Open(Duplicates)), ("نظف الملفات المؤقتة", clean(&[Temp], &[])), ("ゴミ箱を空にして", clean(&[RecycleBin], &[])),
            ("Hey Broom, could you go through my laptop and clear out the temporary files please", clean(&[Temp], &[])), ("update broom", Update), ("how much space do I have left", Space), ("show me all my apps", Open(AllApps)),
        ] {
            assert_eq!(parse(text, &[]), reply, "{text}");
        }
    }
}
