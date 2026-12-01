//! `status`, `permissions`, and the Full Disk Access probe.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;

use crate::{
    config::{home, Config, Kind},
    git, launchd, scan,
    ui::{self, Spinner},
};

pub const FDA_PANE: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles";
const FDA_FIX: &str =
    "System Settings → Privacy & Security → Full Disk Access → + → ⌘⇧G /bin/bash  (thanos setup opens it)";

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

/// Every path a job reads: watched paths plus every checkout they cover.
fn probe_paths(cfg: &Config) -> Result<Vec<PathBuf>> {
    let entries = cfg.entries()?;
    let mut set: BTreeSet<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
    set.extend(scan::checkouts_of(&entries));
    Ok(set.into_iter().collect())
}

pub fn check_access(cfg: &Config, exe: &Path) -> Result<Access> {
    let paths = probe_paths(cfg)?;
    if paths.is_empty() {
        return Ok(Access::Nothing);
    }
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let dir = std::env::temp_dir().join(format!("thanos-probe-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir)?;
    let list: String = paths.iter().map(|p| format!("{}\n", p.display())).collect();
    fs::write(dir.join("paths"), list)?;

    let result = {
        let _s = Spinner::start("probing background access…");
        launchd::run_probe(exe, &dir).map(|()| wait_for(&dir.join("done"), Duration::from_secs(10)))
    };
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
                "Full Disk Access (/bin/bash): background job can read all {n} watched paths"
            ));
            true
        }
        Access::Denied(d) => {
            ui::bad(
                &format!(
                    "Full Disk Access (/bin/bash): background job blocked on {} path(s), e.g. {}",
                    d.len(),
                    d[0].display()
                ),
                Some(FDA_FIX),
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

    println!("{}", ui::bold("Install"));
    ui::ok(&format!(
        "thanos {}: {}",
        env!("CARGO_PKG_VERSION"),
        exe.display()
    ));
    if legacy_present() {
        ui::bad(
            "old bash install still in ~/.local",
            Some("thanos setup removes it"),
        );
        check(false);
    }

    println!("{}", ui::bold("Watching"));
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

    println!("{}", ui::bold("Permissions"));
    check(access_line(cfg, exe)?);

    println!();
    if fails == 0 {
        println!("{}All good.", gem_prefix());
    } else {
        println!("{fails} problem(s).");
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
    let what = format!("{} {}", e.kind, e.path.display());
    let fix_remove = format!("thanos remove {}", e.path.display());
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
    let rows = [
        ("Full Disk Access: /bin/bash", "only if a repo/worktree is under ~/Documents, ~/Desktop, ~/Downloads or iCloud;"),
        ("", "jobs run thanos via /bin/bash, and can't read those folders without it. Grant: thanos setup"),
        ("Write ~/Library/LaunchAgents", "user-owned, no prompt; one job per watched path"),
        ("Write ~/.config/thanos", "user-owned, no prompt; watched repos/dirs and times"),
        ("Write ~/Library/Logs/thanos.log", "user-owned, no prompt; job log"),
        ("Notifications: Script Editor", "System Settings → Notifications → Script Editor (if you see none)"),
        ("Delete node_modules, target/", "your own files in idle checkouts; no prompt"),
    ];
    println!("Permissions thanos needs:\n");
    for (what, why) in rows {
        println!("  {what:<36} {why}");
    }
    println!("\nStatus:");
    access_line(cfg, exe)?;
    Ok(())
}
