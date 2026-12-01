mod config;
mod doctor;
mod git;
mod launchd;
mod scan;
mod snap;
mod ui;

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};

use config::{Config, Entry, Kind, Time, DEFAULT_TIME};
use snap::Target;

#[derive(Parser)]
#[command(
    name = "thanos",
    version,
    about = "Perfectly balanced, as all disks should be.",
    long_about = "Deletes node_modules and Rust target/ in git checkouts idle for 3+ days (THANOS_DAYS).\nPaths default to the current directory.",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Watch a repo (and its worktrees) or every checkout under a folder: add repo|dir [path] [at HH:MM]
    Add {
        kind: Kind,
        #[arg(num_args = 0..=3, value_name = "[path] [at HH:MM]")]
        rest: Vec<String>,
    },
    /// Stop watching a repo or folder
    Remove { path: PathBuf },
    /// Watched repos/folders with their times
    List,
    /// Enable all jobs, walk through permissions, show status
    Setup,
    /// Are all jobs enabled, and are permissions live?
    Status,
    /// Dry run: is cleanup required here (or everywhere with --all)?
    Check {
        path: Option<PathBuf>,
        #[arg(long, conflicts_with = "path")]
        all: bool,
    },
    /// Clean up now (everything watched, or one watched path)
    Snap { path: Option<PathBuf> },
    /// Turn all daily jobs on (keeps config)
    Enable,
    /// Turn all daily jobs off (keeps config)
    Disable,
    /// Last n log lines
    Log {
        #[arg(default_value_t = 50)]
        n: usize,
    },
    /// Required permissions and their status
    Permissions,
    /// Remove all jobs (keeps config and log)
    Uninstall,
    /// Job entry point
    #[command(hide = true)]
    Run {
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        only: Option<PathBuf>,
    },
    /// Probe job entry point
    #[command(hide = true)]
    Probe { dir: PathBuf },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let cfg = Config::from_env();
    match dispatch(&cfg, cli.cmd) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("thanos: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(cfg: &Config, cmd: Cmd) -> Result<ExitCode> {
    match cmd {
        Cmd::Add { kind, rest } => add(cfg, kind, &rest)?,
        Cmd::Remove { path } => remove(cfg, &path)?,
        Cmd::List => list(cfg)?,
        Cmd::Setup => return setup(cfg),
        Cmd::Status => return status(cfg),
        Cmd::Check { path, all } => check(cfg, path, all)?,
        Cmd::Snap { path } => {
            let target = path.map_or(Target::All, |p| Target::Only(real(&p)));
            snap::run(cfg, target, false)?
        }
        Cmd::Enable => enable(cfg)?,
        Cmd::Disable => disable(cfg)?,
        Cmd::Log { n } => log(cfg, n)?,
        Cmd::Permissions => doctor::permissions(cfg, &launchd::stable_exe()?)?,
        Cmd::Uninstall => uninstall(cfg)?,
        Cmd::Run { dry_run, only } => {
            let target = only.map_or(Target::All, Target::Only);
            snap::run(cfg, target, dry_run)?
        }
        Cmd::Probe { dir } => doctor::probe_child(&dir)?,
    }
    Ok(ExitCode::SUCCESS)
}

fn cwd() -> Result<PathBuf> {
    Ok(std::env::current_dir()?)
}

/// Canonical path, or the input unchanged if it doesn't resolve.
fn real(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

const ADD_USAGE: &str =
    "usage: thanos add repo|dir [path] [at HH:MM]   (path defaults to the current directory)";

fn parse_add_args(rest: &[String]) -> Result<(Option<PathBuf>, Option<Time>)> {
    let mut it = rest.iter().peekable();
    let path = it.next_if(|a| a.as_str() != "at").map(PathBuf::from);
    let time = match (it.next(), it.next(), it.next()) {
        (None, ..) => None,
        (Some(at), Some(t), None) if at == "at" => Some(t.parse()?),
        _ => bail!(ADD_USAGE),
    };
    Ok((path, time))
}

fn add(cfg: &Config, kind: Kind, rest: &[String]) -> Result<()> {
    let (arg, time) = parse_add_args(rest)?;
    let arg = match arg {
        Some(a) => a,
        None => cwd()?,
    };
    let path = match kind {
        Kind::Repo => match git::toplevel(&arg) {
            Some(top) => real(&top),
            None => bail!("not a git repo: {}", arg.display()),
        },
        Kind::Dir => match fs::canonicalize(&arg) {
            Ok(p) if p.is_dir() => p,
            _ => bail!("not a folder: {}", arg.display()),
        },
    };
    let mut entries = cfg.entries()?;
    let time = time
        .or_else(|| config::find(&entries, &path).map(|e| e.time))
        .unwrap_or(DEFAULT_TIME);
    let entry = Entry { kind, path, time };
    config::upsert(&mut entries, entry.clone());
    cfg.save(&entries)?;

    let exe = launchd::stable_exe()?;
    let when = format!("daily at {time} {}", doctor::tz());
    if cfg.is_disabled() {
        launchd::write_job(cfg, &entry, &exe)?;
        println!(
            "watching {kind} {} {when} (jobs are disabled: thanos enable)",
            entry.path.display()
        );
    } else {
        launchd::schedule(cfg, &entry, &exe)?;
        println!(
            "{} watching {kind} {} {when}",
            ui::paint("◆", ui::Stone::Space),
            entry.path.display()
        );
    }
    Ok(())
}

fn remove(cfg: &Config, arg: &Path) -> Result<()> {
    let path = real(arg);
    let mut entries = cfg.entries()?;
    if config::find(&entries, &path).is_none() {
        bail!("not watched: {}", path.display());
    }
    entries.retain(|e| e.path != path);
    cfg.save(&entries)?;
    launchd::remove(&path);
    println!("stopped watching {}", path.display());
    Ok(())
}

fn list(cfg: &Config) -> Result<()> {
    let entries = cfg.entries()?;
    if entries.is_empty() {
        println!("nothing watched: thanos add repo|dir [path] [at HH:MM]");
        return Ok(());
    }
    println!(
        "{}",
        ui::bold(&format!(
            "{:<5} {:<6} {:<9} {}",
            "KIND", "TIME", "STATE", "PATH"
        ))
    );
    for e in &entries {
        let state = if launchd::info(&e.path).is_some() {
            ui::paint(&format!("{:<9}", "enabled"), ui::Stone::Time)
        } else {
            ui::dim(&format!("{:<9}", "disabled"))
        };
        println!(
            "{:<5} {:<6} {state} {}",
            e.kind.as_str(),
            e.time.to_string(),
            e.path.display()
        );
    }
    Ok(())
}

fn enable(cfg: &Config) -> Result<()> {
    let entries = cfg.entries()?;
    if entries.is_empty() {
        bail!("nothing watched: thanos add repo|dir [path] [at HH:MM]");
    }
    cfg.set_disabled(false)?;
    let exe = launchd::stable_exe()?;
    for e in &entries {
        launchd::schedule(cfg, e, &exe)?;
    }
    println!("enabled {} job(s)", entries.len());
    Ok(())
}

fn disable(cfg: &Config) -> Result<()> {
    cfg.set_disabled(true)?;
    for e in cfg.entries()? {
        launchd::unload(&e.path);
    }
    println!("disabled all jobs");
    Ok(())
}

fn check(cfg: &Config, path: Option<PathBuf>, all: bool) -> Result<()> {
    if all {
        return snap::run(cfg, Target::All, true);
    }
    let arg = match path {
        Some(p) => p,
        None => cwd()?,
    };
    let target = match git::toplevel(&arg) {
        Some(top) => Target::Scan(Kind::Repo, real(&top)),
        None => match fs::canonicalize(&arg) {
            Ok(p) if p.is_dir() => Target::Scan(Kind::Dir, p),
            _ => bail!("not a folder: {}", arg.display()),
        },
    };
    snap::run(cfg, target, true)
}

/// Removes the pre-Rust install (~/.local/share/thanos and its ~/.local/bin/thanos script).
fn remove_legacy() -> Result<()> {
    if !doctor::legacy_present() {
        return Ok(());
    }
    let [share, bin] = doctor::legacy_paths();
    if fs::read_to_string(&bin).is_ok_and(|s| s.contains(".local/share/thanos")) {
        fs::remove_file(&bin)?;
    }
    fs::remove_dir_all(&share)?;
    println!("removed old bash install from ~/.local");
    Ok(())
}

fn setup(cfg: &Config) -> Result<ExitCode> {
    if cfg.entries()?.is_empty() {
        bail!("nothing watched yet (required): thanos add repo|dir <path> [at HH:MM]");
    }
    remove_legacy()?;
    enable(cfg)?;
    let exe = launchd::stable_exe()?;
    if !doctor::fda_ok(cfg, &exe)? {
        println!("Opening Full Disk Access: click +, press ⌘⇧G, enter /bin/bash, enable it, then run 'thanos status'");
        let _ = Command::new("/usr/bin/open").arg(doctor::FDA_PANE).status();
    }
    println!();
    doctor::status(cfg, &exe)?;
    Ok(ExitCode::SUCCESS)
}

fn status(cfg: &Config) -> Result<ExitCode> {
    let fails = doctor::status(cfg, &launchd::stable_exe()?)?;
    Ok(if fails == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn log(cfg: &Config, n: usize) -> Result<()> {
    match fs::read_to_string(cfg.log_file()) {
        Ok(text) => {
            let lines: Vec<&str> = text.lines().collect();
            for l in &lines[lines.len().saturating_sub(n)..] {
                println!("{l}");
            }
        }
        Err(_) => println!("no log yet"),
    }
    Ok(())
}

fn uninstall(cfg: &Config) -> Result<()> {
    let entries = cfg.entries()?;
    for e in &entries {
        launchd::remove(&e.path);
    }
    println!(
        "removed {} job(s); kept {} and {}. Finish with: brew uninstall thanos",
        entries.len(),
        cfg.dir.display(),
        cfg.log_file().display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn add_args() {
        assert_eq!(parse_add_args(&args(&[])).unwrap(), (None, None));
        let (p, t) = parse_add_args(&args(&["/x", "at", "9:30"])).unwrap();
        assert_eq!(p, Some(PathBuf::from("/x")));
        assert_eq!(t.unwrap().to_string(), "09:30");
        assert_eq!(parse_add_args(&args(&["at", "22:00"])).unwrap().0, None);
        assert!(parse_add_args(&args(&["/x", "22:00"])).is_err());
        assert!(parse_add_args(&args(&["/x", "at"])).is_err());
    }
}
