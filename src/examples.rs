//! Things people can say to Broom, shown on the Commands page and in docs/COMMANDS.md.

pub const EXAMPLES: [(&str, &[&str]); 12] = [
    ("Clean up", &[
        "full system clean", "clean everything", "deep clean my laptop", "I'm running out of space", "my disk is full, clear some space", "clear temp", "clear %temp%", "clean up all the temporary files",
        "clear all caches", "remove junk", "run disk cleanup", "clean windows", "clear crash dumps", "clear windows update leftovers", "empty the recycle bin", "delete the old windows version", "clear windows.old",
    ]),
    ("Keep something", &[
        "clean everything except chrome", "clean everything but chrome and edge", "full clean, keep the recycle bin", "clean rust but not temp", "don't touch chrome, clean temp", "clean my apps but leave discord alone",
        "deep clean, skip docker", "clean everything without touching firefox",
    ]),
    ("Browsers and apps", &[
        "clean my browsers", "clear chrome cache", "clear edge cache", "clean brave and firefox", "clear discord cache", "clean slack", "clean vs code", "clear cursor cache", "clean my apps", "clean figma and notion",
    ]),
    ("Coding projects", &[
        "clean my dev environment", "clean my rust projects", "clear cargo", "delete node_modules", "clean npm", "clean yarn and pnpm", "clear python caches", "clean pip", "delete my old venvs and python cache", "clean gradle",
        "clean flutter", "clean android builds", "clear nuget", "clean the go build cache", "clean docker", "remove playwright browsers", "delete hugging face models", "clean electron downloads",
    ]),
    ("Uninstall an app", &[
        "uninstall valorant", "remove netflix from my pc", "get rid of steam completely", "delete chrome and everything that came with it", "I don't want discord anymore", "I no longer need spotify", "take off roblox",
        "I'm done with fortnite, wipe it", "uninstall netflix, spotify and discord", "delete everything google", "uninstall everything from adobe except photoshop", "remove valorant and all its leftovers",
        "my little brother installed valorant and I hate it, please take it off with everything that came with it", "uninstall steam so I can make space",
    ]),
    ("Leftovers and ghost folders", &[
        "clean up leftovers from valorant", "remove ghost folders from chrome", "find the remnants of epic games", "delete traces of discord",
    ]),
    ("Apps on this PC", &[
        "show all my apps", "list installed apps", "show unused apps", "apps I haven't used in a long time", "uninstall apps I never use", "debloat my pc", "remove bloatware", "remove preinstalled apps",
    ]),
    ("Find files", &[
        "find files called budget", "find a folder named holiday", "find \"tax return\"", "find all .iso files", "find .mp4 files", "search for *.zip", "delete report.pdf", "find hidden files", "find hidden folders called valorant", "search for wedding",
    ]),
    ("Photos, videos and copies", &[
        "find duplicates", "find duplicate photos", "find blurry photos", "find old screenshots", "find old photos and videos", "find really dated pics and vids", "show me screen recordings", "find redundant files",
    ]),
    ("Space and speed", &[
        "how much space do I have left", "what's using my space", "find big folders", "show the biggest files", "free up ram", "my pc is slow", "my laptop is lagging",
    ]),
    ("Broom itself", &[
        "update broom", "check for updates", "open quarantine", "call me Boss", "what can you do", "help",
    ]),
    ("Other languages", &[
        "desinstala valorant", "limpia los archivos temporales", "supprime discord", "nettoie tout sauf chrome", "desinstalar o netflix", "lösche steam", "disinstalla spotify", "verwijder discord", "valorant'ı kaldır",
        "usuń steam", "hapus valorant", "xóa discord", "abeg comot valorant", "удали валорант", "احذف فالورانت", "वैलोरेंट हटाओ", "卸载谷歌浏览器", "ゴミ箱を空にして", "발로란트 삭제해줘",
    ]),
];

/// The same list as a page for the website and README.
pub fn markdown() -> String {
    let mut s = String::from("# What you can say to Broom\n\nThese are examples, not a fixed list. Use your own words, in short commands or full sentences, and swap in any app or file name.\n\nBroom shows a plan first. Nothing is deleted or uninstalled until you approve it.\n");
    for (title, list) in EXAMPLES {
        s += &format!("\n## {title}\n\n");
        list.iter().for_each(|e| s += &format!("- `{e}`\n"));
    }
    s + "\nUninstalling, the app list, debloat and freeing RAM only work on Windows.\n\nBroom understands requests with a built-in word list, so it works offline and nothing you type leaves your computer. It knows English, Spanish, French, Portuguese, German, Italian, Dutch, Turkish, Polish, Indonesian, Vietnamese, Nigerian Pidgin, Russian, Ukrainian, Arabic, Hindi, Chinese, Japanese and Korean, with a few words of Yoruba, Hausa and Igbo. If it doesn't understand, it does nothing and says so.\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Reply, parse};
    use crate::names::Known;

    /// To update the file: broom --commands > docs/COMMANDS.md
    #[test]
    fn the_command_list_in_docs_is_up_to_date() {
        assert_eq!(include_str!("../docs/COMMANDS.md").replace("\r\n", "\n"), markdown());
    }

    #[test]
    fn every_example_does_what_its_heading_says() {
        let pc: Vec<Known> = ["VALORANT", "Netflix", "Steam", "Google Chrome", "Discord", "Spotify", "Adobe Photoshop", "Adobe Acrobat"]
            .map(|n| Known { name: n.into(), publisher: if n.starts_with("Adobe") { "Adobe Inc." } else if n.starts_with("Google") { "Google LLC" } else { "" }.into(), part: false })
            .to_vec();
        let mut wrong = vec![];
        for (title, list) in EXAMPLES {
            for e in list {
                let r = parse(e, &pc);
                let right = match title {
                    "Clean up" | "Keep something" | "Browsers and apps" | "Coding projects" => matches!(r, Reply::Clean { .. }),
                    "Uninstall an app" | "Leftovers and ghost folders" => matches!(r, Reply::Uninstall { .. } | Reply::Gone(_)),
                    "Apps on this PC" | "Photos, videos and copies" => matches!(r, Reply::Open(_)),
                    "Find files" => matches!(r, Reply::Find { .. }),
                    _ => !matches!(r, Reply::Unknown | Reply::Protected),
                };
                if !right {
                    wrong.push(format!("{title}: {e}: {r:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
