//! Finds which installed apps a request is about, from ordinary words, brand names, nicknames and typos.

/// What's needed to recognise an app.
#[derive(Clone, Debug)]
pub struct Known {
    pub name: String,
    pub publisher: String,
    /// Runtimes, drivers and similar. Only matched when named in full.
    pub part: bool,
}

/// Words that say nothing about which app is meant.
const COMMON: &str = "a about abeg again all already also am an and another any anymore anything app application applications apps are as associated at away be because been belonging both brother broom but by can cause clean clear \
    client come completely computer connected could dad data day days delete desktop did do does doing done edition else entire entirely erase ever every everything file files folder folders for forever free from full fully game games \
    get getting ghost go goes going gone good got gotten had has hate have he hello help her hey hi him his home honestly how i if ill im in including install installed is it items its ive just kindly kids know laptop last later launcher left \
    leftover leftovers let like little ll longer look made machine make me media mom month more my need needs never new no not nothing now of off old on once one or other our out over parts pc permanently person player please plus pls plz \
    program programs properly put re really registry related remnant remnants remove residue rid said same see service services setup she should sister since sleek slow so software some son someone something still studio stuff such system take taking \
    than that thanks the their them then there these they thing things this those thoroughly time to today together too tool tools totally trace traces traced trash trying uninstall uninstalled unwanted up update us use used useless using \
    ve version video very visual wan want wanted wants was way we web week well were what when where which while who why will windows wipe with without work would year years yes yesterday you your";

/// Nicknames, only used when no installed app has the nickname in its real name.
const NICKNAMES: [(&str, &str); 26] = [
    ("vscode", "visual studio code"), ("vs", "visual studio"), ("valo", "valorant"), ("val", "valorant"), ("lol", "league of legends"), ("league", "league of legends"), ("tft", "league of legends"), ("cod", "call of duty"),
    ("codm", "call of duty mobile"), ("gta", "grand theft auto"), ("csgo", "counter strike"), ("cs2", "counter strike"), ("ps", "photoshop"), ("ae", "after effects"), ("fb", "facebook"), ("ig", "instagram"), ("wa", "whatsapp"),
    ("tg", "telegram"), ("ff", "firefox"), ("mc", "minecraft"), ("vanguard", "riot vanguard"), ("epic", "epic games launcher"), ("npp", "notepad"), ("bnet", "battle net"), ("dc", "discord"), ("ytmusic", "youtube music"),
];

pub fn common(w: &str) -> bool {
    COMMON.split_whitespace().any(|c| c == w)
}

/// Exact match, or one typo in a word long enough for that to be safe.
pub fn same_word(typed: &str, known: &str) -> bool {
    typed == known || known.chars().count() >= 6 && typed.chars().count() >= 5 && one_typo(typed, known)
}

fn one_typo(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    let (la, lb) = (a.len(), b.len());
    let swapped = la == lb && start + 2 <= la && a[start] == b[start + 1] && a[start + 1] == b[start] && a[start + 2..] == b[start + 2..];
    swapped || la.abs_diff(lb) <= 1 && start + end >= la.max(lb) - 1
}

pub fn split(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// The words of a name that identify it, without versions, sizes and brackets.
fn core(name: &str) -> Vec<String> {
    let name = name.split(" (").next().unwrap_or(name);
    let all = split(name);
    let kept: Vec<String> = all
        .iter()
        .enumerate()
        .filter(|(n, w)| {
            let version = w.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit()) && *n > 0 && w.chars().any(|c| c.is_ascii_digit());
            !version && !["x64", "x86", "bit", "64bit", "32bit", "edition", "version", "app", "desktop", "for", "windows", "user"].contains(&w.as_str())
        })
        .map(|x| x.1.clone())
        .collect();
    if kept.is_empty() { all } else { kept }
}

pub fn brand(publisher: &str) -> Option<String> {
    split(publisher).into_iter().find(|w| w.len() >= 3 && !["the", "inc", "llc", "ltd", "corp", "corporation", "software", "company"].contains(&w.as_str()))
}

#[derive(Debug, Default, PartialEq)]
pub struct Hits {
    pub apps: Vec<usize>,
    /// True when the words name exactly these apps, so there's nothing to ask.
    pub sure: bool,
}

/// How many words from the start of `words` spell this app's name, and whether that's the whole name.
fn full(words: &[String], core: &[String], brand: Option<&String>) -> (usize, bool) {
    let short: Vec<String> = core.iter().filter(|w| Some(*w) != brand).cloned().collect();
    let mut best = (0, false);
    for (c, whole_name) in [(core, true), (&short[..], false)] {
        if c.is_empty() || c.len() == 1 && common(&c[0]) {
            continue;
        }
        if words.len() >= c.len() && words.iter().zip(c).all(|(w, k)| same_word(w, k)) {
            best = best.max((c.len(), whole_name));
        }
        // "packettracer" for "Packet Tracer", and "note pad" for "Notepad".
        let whole: String = c.concat();
        for n in 1..=words.len().min(4) {
            if whole.len() >= 4 && words[..n].concat() == whole {
                best = best.max((n, whole_name));
            }
        }
    }
    best
}

pub fn find(words: &[String], apps: &[Known]) -> Hits {
    let info: Vec<(Vec<String>, Option<String>)> = apps.iter().map(|a| (core(&a.name), brand(&a.publisher))).collect();
    // Swap nicknames for real names, unless something installed really is called that.
    let mut typed: Vec<String> = vec![];
    for w in words {
        let real = info.iter().any(|(c, _)| c.first() == Some(w) || c.len() == 1 && c.contains(w));
        match NICKNAMES.iter().find(|n| n.0 == w) {
            Some((_, name)) if !real && !(w == "vs" && words.iter().any(|x| x == "code")) => typed.extend(split(name)),
            Some((_, name)) if !real => typed.extend(split(name)),
            _ => typed.push(w.clone()),
        }
    }
    let mut out = Hits { apps: vec![], sure: true };
    let (mut at, mut gap) = (0, false);
    while at < typed.len() {
        let rest = &typed[at..];
        let lengths: Vec<(usize, bool)> = info.iter().map(|(c, b)| full(rest, c, b.as_ref())).collect();
        let longest = lengths.iter().copied().max().unwrap_or_default();
        let w = &typed[at];
        let mut hits: Vec<usize> = (0..apps.len()).filter(|i| longest.0 > 0 && lengths[*i] == longest).collect();
        let mut sure = hits.len() == 1;
        if hits.is_empty() && w.len() >= 3 && !common(w) {
            // A brand, or part of a name. Either could mean several things, so more than one hit is a question.
            let usable = |i: &usize| !apps[*i].part;
            hits = (0..apps.len()).filter(usable).filter(|i| info[*i].1.as_ref().is_some_and(|b| same_word(w, b)) || info[*i].0.iter().any(|c| same_word(w, c))).collect();
            sure = hits.len() == 1;
        }
        if hits.is_empty() {
            gap |= !["and", "also", "plus", "both", "the", "my", "then", "with", "app", "game"].contains(&w.as_str());
            at += 1;
            continue;
        }
        // Two apps far apart in a sentence may not both be meant: "I got Valorant through Chrome, delete it".
        out.sure &= sure && (out.apps.is_empty() || !gap);
        gap = false;
        hits.retain(|h| !out.apps.contains(h));
        out.apps.extend(hits);
        at += longest.0.max(1);
    }
    out.sure &= !out.apps.is_empty();
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn pc() -> Vec<Known> {
        [
            ("Google Chrome", "Google LLC"), ("Google Drive", "Google LLC"), ("VALORANT", "Riot Games, Inc"), ("Riot Vanguard", "Riot Games, Inc."), ("Cisco Packet Tracer 9.0.0 64Bit", "Cisco Systems, Inc."),
            ("Microsoft Visual Studio Code (User)", "Microsoft Corporation"), ("Visual Studio Community 2022", "Microsoft Corporation"), ("Steam", "Valve Corporation"), ("GeoGuessr Steam Edition", "GeoGuessr"),
            ("Netflix", "Netflix, Inc."), ("OBS Studio", "OBS Project"), ("Mozilla Firefox (x64 en-US)", "Mozilla"), ("7-Zip 24.08 (x64)", "Igor Pavlov"), ("Everything 1.4.1 (x64)", "voidtools"),
            ("Python 3.12.1 (64-bit)", "Python Software Foundation"), ("WhatsApp", "WhatsApp Inc."), ("Docker Desktop", "Docker Inc."),
        ]
        .map(|(n, p)| Known { name: n.into(), publisher: p.into(), part: false })
        .to_vec()
    }

    fn named(text: &str) -> (Vec<String>, bool) {
        let pc = pc();
        let h = find(&split(text), &pc);
        (h.apps.iter().map(|i| pc[*i].name.clone()).collect(), h.sure)
    }

    #[test]
    fn apps_are_found_by_any_reasonable_name() {
        for (text, name) in [
            ("chrome", "Google Chrome"), ("google chrome", "Google Chrome"), ("valorant", "VALORANT"), ("valo", "VALORANT"), ("valornt", "VALORANT"), ("packet tracer", "Cisco Packet Tracer 9.0.0 64Bit"),
            ("packettracer", "Cisco Packet Tracer 9.0.0 64Bit"), ("vscode", "Microsoft Visual Studio Code (User)"), ("vs code", "Microsoft Visual Studio Code (User)"), ("steam", "Steam"), ("geoguessr", "GeoGuessr Steam Edition"),
            ("obs", "OBS Studio"), ("firefox", "Mozilla Firefox (x64 en-US)"), ("7zip", "7-Zip 24.08 (x64)"), ("vanguard", "Riot Vanguard"), ("whats app", "WhatsApp"), ("python", "Python 3.12.1 (64-bit)"),
        ] {
            assert_eq!(named(text), (vec![name.to_string()], true), "{text}");
        }
    }

    #[test]
    fn brands_and_vague_names_ask_first() {
        assert_eq!(named("google"), (vec!["Google Chrome".into(), "Google Drive".into()], false));
        assert_eq!(named("riot").0.len(), 2);
        assert!(!named("visual studio").1 || named("visual studio").0.len() == 1);
        assert!(!named("my brother got valorant through chrome").1);
        assert!(named("valorant and netflix").1);
        assert_eq!(named("the last thing i want").0, Vec::<String>::new());
    }
}
