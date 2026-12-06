//! `status`, `permissions`, and the Full Disk Access probe.

use std::{
    collections::BTreeSet,
    fs,
    io::IsTerminal,
    path::{Path, PathBuf},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;

use crate::{
    config::{home, Config, Kind},
    git, launchd, scan,
    ui::{self, Spinner, Stone},
};

pub const FDA_PANE: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles";
/// Steps to grant Full Disk Access to /bin/bash.
pub const FDA_STEPS: &str =
    "1. Open System Settings → Privacy & Security → Full Disk Access (thanos setup opens it)
2. Click +, press ⌘⇧G, type /bin/bash, press Enter, then Open
3. Turn /bin/bash on, then run: thanos status";

/// Old bash install (pre-Rust).
pub fn legacy_paths() -> [PathBuf; 2] {
    [
        home().join(".local/share/thanos"),
        home().join(".local/bin/thanos"),
    ]
}

pub fn legacy_present() -> bool {
    home().join(".local/share/thanos/thanos-snap").exists()
}

pub enum Access {
    Ok(usize),
    Denied(Vec<PathBuf>),
    TimedOut,
    Nothing,
}

/// Every path a job reads: watched paths, every checkout they cover, and the next-swc cache if present.
fn probe_paths(cfg: &Config) -> Result<Vec<PathBuf>> {
    let entries = cfg.entries()?;
    let mut set: BTreeSet<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
    set.extend(scan::checkouts_of(&entries));
    if cfg.next_swc_dir.is_dir() {
        set.insert(cfg.next_swc_dir.clone());
    }
    Ok(set.into_iter().collect())
}

pub fn check_access(cfg: &Config, exe: &Path) -> Result<Access> {
    let _s = Spinner::start("probing background access…");
    probe(cfg, exe)
}

/// `check_access` without the spinner (for raw-mode screens).
pub fn probe(cfg: &Config, exe: &Path) -> Result<Access> {
    let paths = probe_paths(cfg)?;
    if paths.is_empty() {
        return Ok(Access::Nothing);
    }
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let dir = std::env::temp_dir().join(format!("thanos-probe-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir)?;
    let list: String = paths.iter().map(|p| format!("{}\n", p.display())).collect();
    fs::write(dir.join("paths"), list)?;

    let result = launchd::run_probe(exe, &dir)
        .map(|()| wait_for(&dir.join("done"), Duration::from_secs(10)));
    launchd::stop_probe();
    let access = match result {
        Ok(true) => {
            let denied: Vec<PathBuf> = fs::read_to_string(dir.join("out"))
                .unwrap_or_default()
                .lines()
                .map(PathBuf::from)
                .collect();
            if denied.is_empty() {
                Access::Ok(paths.len())
            } else {
                Access::Denied(denied)
            }
        }
        Ok(false) => Access::TimedOut,
        Err(e) => {
            let _ = fs::remove_dir_all(&dir);
            return Err(e);
        }
    };
    let _ = fs::remove_dir_all(&dir);
    Ok(access)
}

fn wait_for(p: &Path, limit: Duration) -> bool {
    let step = Duration::from_millis(200);
    let mut waited = Duration::ZERO;
    while waited < limit {
        if p.exists() {
            return true;
        }
        thread::sleep(step);
        waited += step;
    }
    p.exists()
}

/// Body of the probe job: lists unreadable paths into `<dir>/out`, then marks `<dir>/done`.
pub fn probe_child(dir: &Path) -> Result<()> {
    let denied: String = fs::read_to_string(dir.join("paths"))?
        .lines()
        .filter(|p| fs::read_dir(p).is_err())
        .map(|p| format!("{p}\n"))
        .collect();
    fs::write(dir.join("out"), denied)?;
    fs::write(dir.join("done"), "")?;
    Ok(())
}

pub fn fda_ok(cfg: &Config, exe: &Path) -> Result<bool> {
    Ok(matches!(check_access(cfg, exe)?, Access::Ok(_)))
}

/// Prints the access line; returns false on a problem.
fn access_line(cfg: &Config, exe: &Path) -> Result<bool> {
    Ok(match check_access(cfg, exe)? {
        Access::Ok(n) => {
            ui::ok(&format!(
                "Full Disk Access (/bin/bash): background job can read {}",
                ui::count(n, "watched path", "watched paths")
            ));
            true
        }
        Access::Denied(d) => {
            ui::bad(
                &format!(
                    "Full Disk Access (/bin/bash): background job blocked on {} path(s), e.g. {}",
                    d.len(),
                    ui::show(&d[0])
                ),
                Some(FDA_STEPS),
            );
            false
        }
        Access::TimedOut => {
            ui::bad("Full Disk Access: probe job timed out", None);
            false
        }
        Access::Nothing => {
            ui::bad(
                "Full Disk Access: nothing watched to test",
                Some("thanos add repo|dir [path] [at HH:MM]"),
            );
            false
        }
    })
}

/// Returns the number of problems found.
pub fn status(cfg: &Config, exe: &Path) -> Result<usize> {
    let mut fails = 0;
    let mut check = |good: bool| {
        if !good {
            fails += 1;
        }
    };

    println!("{}", ui::heading("Install", Stone::Space));
    ui::ok(&format!(
        "thanos {}: {}",
        env!("CARGO_PKG_VERSION"),
        ui::show(exe)
    ));
    if legacy_present() {
        ui::bad(
            "old bash install still in ~/.local",
            Some("thanos setup removes it"),
        );
        check(false);
    }

    println!("\n{}", ui::heading("Watching", Stone::Time));
    let entries = cfg.entries()?;
    if entries.is_empty() {
        ui::bad(
            "nothing watched (required)",
            Some("thanos add repo|dir [path] [at HH:MM]"),
        );
        check(false);
    }
    for e in &entries {
        check(entry_status(e, exe));
    }

    println!("\n{}", ui::heading("Permissions", Stone::Power));
    check(access_line(cfg, exe)?);

    println!();
    if fails == 0 {
        println!("{}{}", gem_prefix(), ui::paint("All good.", Stone::Time));
    } else {
        println!(
            "{} {}",
            ui::paint("✗", Stone::Reality),
            ui::heading(&ui::count(fails, "problem", "problems"), Stone::Reality)
        );
    }
    Ok(fails)
}

fn gem_prefix() -> String {
    if ui::fancy() {
        format!("{} ", ui::gems())
    } else {
        String::new()
    }
}

fn entry_status(e: &crate::config::Entry, exe: &Path) -> bool {
    let what = format!("{} {}", e.kind, ui::show(&e.path));
    let fix_remove = format!("thanos remove {}", ui::show(&e.path));
    let valid = match e.kind {
        Kind::Repo => git::is_checkout(&e.path),
        Kind::Dir => e.path.is_dir(),
    };
    if !valid {
        let why = if e.kind == Kind::Repo {
            "not a git repo"
        } else {
            "folder missing"
        };
        ui::bad(&format!("{what}: {why}"), Some(&fix_remove));
        return false;
    }
    let Some(info) = launchd::info(&e.path) else {
        ui::bad(&format!("{what}: job disabled"), Some("thanos enable"));
        return false;
    };
    if !launchd::points_at(&e.path, exe) {
        ui::bad(
            &format!("{what}: job runs an old install"),
            Some("thanos enable"),
        );
        return false;
    }
    if info.time != Some(e.time) {
        let runs = info.time.map_or("unknown".into(), |t| t.to_string());
        ui::bad(
            &format!("{what}: job runs at {runs}, config says {}", e.time),
            Some("thanos enable"),
        );
        return false;
    }
    match info.last_exit.as_str() {
        "0" | "(never exited)" => {
            ui::ok(&format!(
                "{what}: daily {} {}, last exit {}",
                e.time,
                tz(),
                info.last_exit
            ));
            true
        }
        other => {
            ui::bad(
                &format!("{what}: daily {}, last exit {other}", e.time),
                Some("thanos log"),
            );
            false
        }
    }
}

pub fn tz() -> String {
    std::process::Command::new("/bin/date")
        .arg("+%Z")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

pub fn permissions(cfg: &Config, exe: &Path) -> Result<()> {
    if ui::tty() && std::io::stdin().is_terminal() {
        return crate::perms::run(cfg, exe);
    }
    let rows = [
        ("Full Disk Access: /bin/bash", "only if a repo/worktree is under ~/Documents, ~/Desktop, ~/Downloads or iCloud; jobs run thanos via /bin/bash, and can't read those folders without it. Grant: thanos setup"),
        ("Write ~/Library/LaunchAgents", "user-owned, no prompt; one job per watched path"),
        ("Write ~/.config/thanos", "user-owned, no prompt; watched repos/dirs and times"),
        ("Write ~/Library/Logs/thanos.log", "user-owned, no prompt; job log"),
        ("Notifications: Script Editor", "System Settings → Notifications → Script Editor (if you see none)"),
        ("Delete build & next-swc caches", "node_modules, target/, .next in idle checkouts and outdated next-darwin packages in ~/Library/Caches/next-swc; no prompt"),
    ];
    println!(
        "{}\n",
        ui::heading("Permissions thanos needs", Stone::Power)
    );
    for (what, why) in rows {
        println!(
            "  {} {}",
            ui::bold(&format!("{what:<32}")),
            ui::wrap(why, 35, 35)
        );
    }
    println!("\n{}", ui::heading("Status", Stone::Time));
    access_line(cfg, exe)?;
    Ok(())
}
