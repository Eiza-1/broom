#![cfg_attr(not(test), windows_subsystem = "windows")]
mod app;
#[cfg(windows)]
mod backup;
#[cfg(windows)]
mod apps;
mod command;
mod config;
mod disk;
mod projects;
mod quarantine;
mod review;
mod scene;
mod sys;
mod targets;

fn main() -> eframe::Result {
    // Half the cores, so the PC stays usable during a scan.
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let _ = rayon::ThreadPoolBuilder::new().num_threads((cores / 2).max(2)).build_global();

    // `broom --scan > report.txt` lists what would be cleaned and deletes nothing.
    if std::env::args().any(|a| a == "--scan") {
        for i in targets::scan() {
            let tick = if i.on { "x" } else { " " };
            println!("[{tick}] {:>9}  {} / {}", app::size(i.stats.bytes), targets::GROUPS[i.group], i.name);
        }
        return Ok(());
    }
    // Used by the weekly task. Only cleans items that start ticked and need no attention.
    if std::env::args().any(|a| a == "--auto") {
        let admin = sys::is_admin();
        let picked = targets::scan().into_iter().filter(|i| i.on && !i.needs_attention() && (admin || !i.admin)).collect();
        quarantine::Quarantine::open().expire(config::Settings::load().quarantine_days);
        app::write_last_run(&app::clean_all(picked, |_| {}));
        return Ok(());
    }
    let said = std::env::args().skip_while(|a| a != "--say").nth(1);
    app::run(said)
}
