//! Read-only look at what APPS lists on this machine: `cargo run -p devjanitor-core --example appscheck`.
//! `-- leftovers`: what each app would leave if its uninstaller deleted nothing (its own entry taken away).

use devjanitor_core::apps::residue::{self, Around};
use devjanitor_core::apps::{self, Raw};
use devjanitor_core::env::Sys;
use devjanitor_core::{Mode, Paths};

fn main() {
    let Ok(paths) = Paths::resolve(Mode::Real) else { return };
    let sys = Sys::for_mode(Mode::Real, &paths);
    let t = std::time::Instant::now();
    let raw = Raw::read(&paths, &sys);
    println!(
        "{} entries, {} packages, {} opened, {} steam in {:?}",
        raw.entries.len(),
        raw.packages.len(),
        raw.opened.len(),
        raw.steam.len(),
        t.elapsed()
    );
    if std::env::args().any(|a| a == "leftovers") {
        for a in apps::report(&raw, &sys, &[]).apps {
            let mut rest = raw.clone();
            rest.entries.retain(|e| apps::entry_id(e.root, &e.key) != a.id);
            rest.packages.retain(|p| format!("s:{}", p.full_name) != a.id);
            let around = Around { paths: &paths, sys: &sys, others: &rest.installed(), privacy: &[] };
            for r in residue::find(&a, &around) {
                println!("{}\t{}\t{} MB\t{}", if r.sure { "SURE" } else { "like" }, a.name, r.bytes >> 20, r.path);
            }
        }
        return;
    }
    for a in apps::report(&raw, &sys, &[]).apps {
        println!(
            "{:?}{}\t{}\t{}\t{} MB\tsure={} {}\topened={}\t{:?}",
            a.kind,
            if a.broken { " BROKEN" } else { "" },
            a.id,
            a.name,
            a.bytes.unwrap_or(0) >> 20,
            a.sure,
            a.path.as_deref().unwrap_or("-"),
            a.opened.map_or("-".into(), |o| ((raw_now() - o) / 86_400_000).to_string()),
            a.how
        );
    }
}

fn raw_now() -> i64 {
    devjanitor_core::scan::engine::now_ms()
}
