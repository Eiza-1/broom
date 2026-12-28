#![cfg_attr(not(test), windows_subsystem = "windows")]
mod app;
#[cfg(windows)]
mod backup;
#[cfg(windows)]
mod apps;
#[cfg(windows)]
mod uninstall;
mod command;
mod config;
mod dirt;
mod disk;
mod lang;
mod names;
mod projects;
mod quarantine;
mod review;
mod scene;
mod sys;
mod targets;
mod examples;
mod update;

fn main() -> eframe::Result {
    // Keeps the reason for a crash, so it can be reported and fixed.
    std::panic::set_hook(Box::new(|why| {
        config::write("last-error.txt", &format!("Broom {}\n{why}\n", env!("CARGO_PKG_VERSION")));
    }));
    // Half the cores, so the PC stays usable during a scan.
    // A hard drive slows down when many threads make it jump around, so it gets two.
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let threads = if sys::spins() { 2 } else { (cores / 2).max(2) };
    let _ = rayon::ThreadPoolBuilder::new().num_threads(threads).start_handler(|_| sys::be_gentle()).build_global();

    // `broom --scan > report.txt` lists what would be cleaned and deletes nothing.
    if std::env::args().any(|a| a == "--scan") {
        for i in targets::scan_all() {
            let tick = if i.on { "x" } else { " " };
            println!("[{tick}] {:>9}  {} / {}", app::size(i.stats.bytes), targets::GROUPS[i.group], i.name);
        }
        return Ok(());
    }
    // Used by the weekly task. Only cleans items that start ticked and need no attention.
    if std::env::args().any(|a| a == "--auto") {
        let admin = sys::is_admin();
        let picked = targets::scan_all().into_iter().filter(|i| i.on && !i.needs_attention() && (admin || !i.admin)).collect();
        quarantine::Quarantine::open().expire(config::Settings::load().quarantine_days);
        app::write_last_run(&app::clean_all(picked, |_, _| {}).0);
        return Ok(());
    }
    // Writes docs/COMMANDS.md.
    if std::env::args().any(|a| a == "--commands") {
        print!("{}", examples::markdown());
        return Ok(());
    }
    let said = std::env::args().skip_while(|a| a != "--say").nth(1);
    app::run(said)
}
