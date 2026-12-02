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
    dirs: usize,
    bytes: u64,
    target: u64,
    node: u64,
}

impl Tally {
    fn add(&mut self, j: &Junk) {
        self.dirs += 1;
        self.bytes += j.bytes;
        match j.kind {
            JunkKind::Target => self.target += j.bytes,
            JunkKind::NodeModules => self.node += j.bytes,
        }
    }

    fn breakdown(&self) -> String {
        [("target", self.target), ("node_modules", self.node)]
            .iter()
            .filter(|(_, b)| *b > 0)
            .map(|(k, b)| format!("{k} {}", ui::size(*b)))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn dirs(&self) -> String {
        ui::count(self.dirs, "dir", "dirs")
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
    let before = free_gib();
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
        scan::analyze_with(&checkouts, cfg.days, &|| bar.inc(), &weighed)
    };
    match mode {
        Mode::Snap => snap(&reports, before, &target),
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
                println!(
                    "{}snapped {} ({}: {}); free: {before}G -> {}G",
                    gem_prefix(),
                    done.dirs(),
                    ui::size(done.bytes),
                    done.breakdown(),
                    free_gib()
                );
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
    if stale.dirs > 0 {
        println!(
            "Stale  (idle >{days}d): {}, {} reclaimable ({})",
            stale.dirs(),
            ui::size(stale.bytes),
            stale.breakdown()
        );
    }
    if active.dirs > 0 {
        println!(
            "Active (<{days}d):      {}, {} kept",
            active.dirs(),
            ui::size(active.bytes)
        );
    }
    let verdict = if stale.dirs == 0 {
        ui::paint("Nothing to clean.", Stone::Time)
    } else {
        ui::paint("Cleanup required.", Stone::Soul)
    };
    println!("{}{verdict}", gem_prefix());
}

fn snap(reports: &[Checkout], before: u64, target: &Target) {
    let mut done = Tally::default();
    for j in reports
        .iter()
        .filter(|c| c.state == State::Stale)
        .flat_map(|c| &c.junk)
    {
        let res = {
            let _s = Spinner::start(format!("snapping {}", ui::show(&j.path)));
            fs::remove_dir_all(&j.path)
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
    let after = free_gib();
    println!(
        "{}deleted {} ({}{}); free: {before}G -> {after}G",
        gem_prefix(),
        done.dirs(),
        ui::size(done.bytes),
        if done.dirs > 0 {
            format!(": {}", done.breakdown())
        } else {
            String::new()
        }
    );
    if done.dirs > 0 {
        let scope = match target {
            Target::Only(p) => p
                .file_name()
                .map(|n| format!(" in {}", n.to_string_lossy()))
                .unwrap_or_default(),
            _ => String::new(),
        };
        notify(
            &format!("Freed {}B{scope}", ui::size(done.bytes)),
            &format!(
                "Snapped {} ({}). Free: {before} → {after} GB",
                done.dirs(),
                done.breakdown()
            ),
        );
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

/// Free space on / in whole GiB, like `df -g`.
fn free_gib() -> u64 {
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: valid NUL-terminated path and out-pointer.
    if unsafe { libc::statvfs(c"/".as_ptr(), &mut s) } != 0 {
        return 0;
    }
    (s.f_bavail as u64 * s.f_frsize) / (1 << 30)
}

fn notify(subtitle: &str, msg: &str) {
    let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        "display notification \"{}\" with title \"thanos\" subtitle \"{}\"",
        q(msg),
        q(subtitle)
    );
    let ok = Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        println!("notification failed");
    }
}
