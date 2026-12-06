//! The cleaner: dry-run report or real deletion.

use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::{atomic::AtomicU64, Arc},
};

use anyhow::{bail, Result};

use crate::{
    browse,
    config::{Config, Entry, Kind, DEFAULT_TIME},
    git,
    scan::{self, Checkout, Junk, JunkKind, State},
    ui::{self, Bar, Spinner, Stone},
};

/// What `run` does with the scan.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Delete stale junk (jobs, `snap`).
    Snap,
    /// Dry run, flat list.
    List,
    /// Dry run, interactive browser (can snap after confirm).
    Browse,
}

pub enum Target {
    All,
    Only(PathBuf),
    Scan(Kind, PathBuf),
}

#[derive(Default)]
struct Tally {
    items: usize,
    bytes: u64,
    target: u64,
    node: u64,
    next: u64,
    next_darwin: u64,
}

impl Tally {
    fn add(&mut self, j: &Junk) {
        self.items += 1;
        self.bytes += j.bytes;
        match j.kind {
            JunkKind::Target => self.target += j.bytes,
            JunkKind::NodeModules => self.node += j.bytes,
            JunkKind::Next => self.next += j.bytes,
            JunkKind::NextDarwin => self.next_darwin += j.bytes,
        }
    }

    fn breakdown(&self) -> String {
        [
            ("target", self.target),
            ("node_modules", self.node),
            (".next", self.next),
            ("next-darwin", self.next_darwin),
        ]
        .iter()
        .filter(|(_, b)| *b > 0)
        .map(|(k, b)| format!("{k} {}", ui::size(*b)))
        .collect::<Vec<_>>()
        .join(", ")
    }

    fn items(&self) -> String {
        ui::count(self.items, "item", "items")
    }
}

fn select(cfg: &Config, target: &Target) -> Result<Vec<Entry>> {
    if let Target::Scan(kind, path) = target {
        return Ok(vec![Entry {
            kind: *kind,
            path: path.clone(),
            time: DEFAULT_TIME,
        }]);
    }
    let mut entries = cfg.entries()?;
    if entries.is_empty() {
        bail!("nothing to watch: thanos add repo|dir [path] [at HH:MM]");
    }
    if let Target::Only(p) = target {
        entries.retain(|e| &e.path == p);
        if entries.is_empty() {
            bail!("not watched: {}", p.display());
        }
    }
    Ok(entries)
}

pub fn run(cfg: &Config, target: Target, mode: Mode) -> Result<()> {
    let dry_run = mode != Mode::Snap;
    let entries = select(cfg, &target)?;
    match (&target, dry_run) {
        (Target::Scan(kind, path), true) => {
            println!("Checking {kind} {}\n", ui::bold(&ui::show(path)))
        }
        (_, false) => {
            let only = match &target {
                Target::Only(p) => format!(" {}", ui::show(p)),
                _ => String::new(),
            };
            println!("=== {}{only} ===", stamp());
        }
        _ => {}
    }
    if !dry_run {
        for e in entries.iter().filter(|e| e.kind == Kind::Repo) {
            git::prune_worktrees(&e.path);
        }
    }
    let checkouts = {
        let s = Spinner::start("finding checkouts…");
        scan::checkouts_of_with(&entries, &|n| {
            s.set(format!("finding checkouts… {n} found"))
        })
    };
    let reports = {
        let weighed = Arc::new(AtomicU64::new(0));
        let bar = Bar::start(checkouts.len(), "weighing checkouts", weighed.clone());
        let mut r = scan::analyze_with(&checkouts, cfg.days, &|| bar.inc(), &weighed);
        r.extend(scan::analyze_next_swc(&cfg.next_swc_dir, &weighed));
        r
    };
    match mode {
        Mode::Snap => snap(&reports),
        Mode::List => report(&reports, cfg.days),
        Mode::Browse => {
            let gone = browse::run(&reports)?;
            let left: Vec<Checkout> = reports
                .into_iter()
                .map(|c| Checkout {
                    state: c.state,
                    junk: c
                        .junk
                        .into_iter()
                        .filter(|j| !gone.iter().any(|g| g.path == j.path))
                        .collect(),
                })
                .collect();
            summary(&left, cfg.days);
            if !gone.is_empty() {
                let mut done = Tally::default();
                for g in &gone {
                    done.add(&Junk {
                        path: g.path.clone(),
                        kind: g.kind,
                        bytes: g.bytes,
                    });
                }
                println!("{}{}", gem_prefix(), deleted_line(done.bytes));
            }
        }
    }
    Ok(())
}

fn tallies(reports: &[Checkout]) -> (Tally, Tally) {
    let (mut stale, mut active) = (Tally::default(), Tally::default());
    for c in reports {
        for j in &c.junk {
            match c.state {
                State::Stale => stale.add(j),
                State::Active => active.add(j),
            }
        }
    }
    (stale, active)
}

fn report(reports: &[Checkout], days: u64) {
    for c in reports {
        for j in &c.junk {
            let label = match c.state {
                State::Stale => ui::paint("stale ", Stone::Reality),
                State::Active => ui::paint("active", Stone::Time),
            };
            println!(
                "  {label} {:>6}  {:<12}  {}",
                ui::size(j.bytes),
                j.kind.name(),
                ui::show(&j.path)
            );
        }
    }
    if !reports.iter().all(|c| c.junk.is_empty()) {
        println!();
    }
    summary(reports, days);
}

/// Stale/active totals and the verdict.
fn summary(reports: &[Checkout], days: u64) {
    let (stale, active) = tallies(reports);
    if stale.items > 0 {
        println!(
            "Stale  (idle >{days}d): {}, {} reclaimable ({})",
            stale.items(),
            ui::size(stale.bytes),
            stale.breakdown()
        );
    }
    if active.items > 0 {
        println!(
            "Active (<{days}d):      {}, {} kept",
            active.items(),
            ui::size(active.bytes)
        );
    }
    let verdict = if stale.items == 0 {
        ui::paint("Nothing to clean.", Stone::Time)
    } else {
        ui::paint("Cleanup required.", Stone::Soul)
    };
    println!("{}{verdict}", gem_prefix());
}

fn snap(reports: &[Checkout]) {
    let mut done = Tally::default();
    for j in reports
        .iter()
        .filter(|c| c.state == State::Stale)
        .flat_map(|c| &c.junk)
    {
        let res = {
            let _s = Spinner::start(format!("snapping {}", ui::show(&j.path)));
            remove_entry(&j.path)
        };
        match res {
            Ok(()) => {
                let line = format!("rm {} ({})", ui::show(&j.path), ui::size(j.bytes));
                if ui::fancy() {
                    ui::dust(&line);
                    println!(
                        "  {} {}  {}",
                        ui::paint("◆", Stone::Power),
                        ui::dim(&format!("{:>6}", ui::size(j.bytes))),
                        ui::show(&j.path)
                    );
                } else {
                    println!("{line}");
                }
                done.add(j);
            }
            Err(e) => eprintln!("failed to delete {}: {e}", ui::show(&j.path)),
        }
    }
    println!("{}{}", gem_prefix(), deleted_line(done.bytes));
    if done.items > 0 && !notify(&deleted_line(done.bytes)) {
        println!("notification failed");
    }
}

fn remove_entry(path: &std::path::Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn gem_prefix() -> String {
    if ui::fancy() {
        format!("{} ", ui::gems())
    } else {
        String::new()
    }
}

fn stamp() -> String {
    Command::new("/bin/date")
        .arg("+%F %T %Z")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn deleted_line(bytes: u64) -> String {
    if bytes == 0 {
        "Nothing deleted.".to_string()
    } else {
        format!("Deleted {}", ui::rounded(bytes))
    }
}

/// Sends a macOS notification; false if osascript failed.
pub fn notify(msg: &str) -> bool {
    let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!("display notification \"{}\" with title \"thanos\"", q(msg));
    Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tally_breakdown_includes_next_and_next_darwin() {
        const MB: u64 = 1024 * 1024;
        let mut t = Tally::default();
        t.add(&Junk {
            path: "/a/.next".into(),
            kind: JunkKind::Next,
            bytes: 12 * MB,
        });
        t.add(&Junk {
            path: "/c/swc-darwin-arm64-14.0.0.tgz".into(),
            kind: JunkKind::NextDarwin,
            bytes: 50 * MB,
        });
        assert_eq!(t.items(), "2 items");
        assert_eq!(t.breakdown(), ".next 12M, next-darwin 50M");
    }

    #[test]
    fn remove_entry_handles_both_files_and_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("swc-darwin-arm64-14.2.5.tgz");
        fs::write(&file, b"archive").unwrap();
        remove_entry(&file).unwrap();
        assert!(!file.exists());

        let dir = tmp.path().join(".next");
        fs::create_dir_all(dir.join("cache")).unwrap();
        fs::write(dir.join("cache/a"), b"x").unwrap();
        remove_entry(&dir).unwrap();
        assert!(!dir.exists());
    }
}
