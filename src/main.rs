mod browse;
mod config;
mod doctor;
mod git;
mod launchd;
mod perms;
mod scan;
mod snap;
mod ui;

use std::{
    fs,
    io::IsTerminal,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use anyhow::{bail, Result};
use clap::{
    builder::styling::{AnsiColor, Styles},
    CommandFactory, FromArgMatches, Parser, Subcommand,
};

use config::{Config, Entry, Kind, Time, DEFAULT_TIME};
use snap::{Mode, Target};
use ui::Stone;

#[derive(Parser)]
#[command(
    name = "thanos",
    version,
    about = "Perfectly balanced, as all disks should be.",
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

const ABOUT: &str = "Perfectly balanced, as all disks should be.";
const DOCS: &str = "https://thanos.anubhav.wtf/docs";
const SUMMARY: &str = "Deletes node_modules, Rust target/, and .next in git checkouts idle for 3+ days, plus outdated next-darwin packages.";

/// (usage, description) rows of one help group.
type Rows = &'static [(&'static str, &'static str)];

/// Top-level help, grouped by what you're doing.
const GROUPS: &[(&str, Stone, Rows)] = &[
    (
        "Watch",
        Stone::Space,
        &[
            ("add repo|dir [path] [at HH:MM]", "Watch a repo and its worktrees, or every checkout under a folder. Runs daily at HH:MM (default 10:00)"),
            ("remove <path>", "Stop watching a repo or folder"),
            ("list", "Watched repos and folders, with times"),
        ],
    ),
    (
        "Clean",
        Stone::Reality,
        &[
            ("check [path | --all]", "Is cleanup needed here, or anywhere watched? Browse with arrow keys, d to snap (--list for plain)"),
            ("snap [path]", "Clean up now: everything watched, or one watched path"),
        ],
    ),
    (
        "Jobs",
        Stone::Time,
        &[
            ("setup", "Turn on all jobs, walk through permissions, show status"),
            ("status", "Are jobs on, and can they read your repos?"),
            ("enable | disable", "Turn all daily jobs on or off (keeps config)"),
        ],
    ),
    (
        "Info",
        Stone::Mind,
        &[
            ("log [n]", "Last n log lines (default 50)"),
            ("permissions", "What thanos needs, and whether it has it"),
            ("uninstall", "Remove all jobs, config, log, the brew package and tap"),
        ],
    ),
];

fn help_text() -> String {
    let col = GROUPS
        .iter()
        .flat_map(|(_, _, rows)| rows.iter().map(|(u, _)| u.len()))
        .max()
        .unwrap_or(0);
    let mut s = format!(
        "{}\n{}\n\n{} thanos <command> [args]\n",
        ui::bold(ABOUT),
        ui::wrap(SUMMARY, 0, 0),
        ui::bold("Usage:")
    );
    for (group, stone, rows) in GROUPS {
        s += &format!("\n{}\n", ui::heading(group, *stone));
        for (usage, about) in *rows {
            s += &format!(
                "  {}  {}\n",
                ui::bold(&format!("{usage:<col$}")),
                ui::wrap(about, col + 4, col + 4)
            );
        }
    }
    s += &format!(
        "\n{}\n",
        ui::dim(&ui::wrap(
            "Paths default to the current directory. thanos <command> --help for details, -V for version.",
            0,
            0
        ))
    );
    s += &format!("{} {DOCS}\n", ui::bold("Docs:"));
    s
}

fn styles() -> Styles {
    if !ui::fancy() {
        return Styles::plain();
    }
    Styles::styled()
        .header(AnsiColor::Magenta.on_default().bold())
        .usage(AnsiColor::Magenta.on_default().bold())
        .literal(AnsiColor::Cyan.on_default())
        .placeholder(AnsiColor::BrightBlack.on_default())
}

#[derive(Subcommand)]
enum Cmd {
    /// Watch a repo and its worktrees, or every checkout under a folder (daily, default 10:00)
    Add {
        /// repo or dir
        kind: Kind,
        /// Path (default: current directory), then optionally: at HH:MM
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
        /// Print a flat list instead of the interactive browser
        #[arg(long)]
        list: bool,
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
    /// Remove all jobs, config, log, the brew package and tap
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
    let matches = Cli::command()
        .styles(styles())
        .override_help(help_text())
        .mut_subcommands(|c| c.after_help(format!("Docs: {DOCS}")))
        .get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    let Some(cmd) = cli.cmd else {
        print!("{}", help_text());
        return ExitCode::SUCCESS;
    };
    let cfg = Config::from_env();
    match dispatch(&cfg, cmd) {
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
        Cmd::Check { path, all, list } => check(cfg, path, all, list)?,
        Cmd::Snap { path } => {
            let target = path.map_or(Target::All, |p| Target::Only(real(&p)));
            snap::run(cfg, target, Mode::Snap)?
        }
        Cmd::Enable => enable(cfg)?,
        Cmd::Disable => disable(cfg)?,
        Cmd::Log { n } => log(cfg, n)?,
        Cmd::Permissions => doctor::permissions(cfg, &launchd::stable_exe()?)?,
        Cmd::Uninstall => uninstall(cfg)?,
        Cmd::Run { dry_run, only } => {
            let target = only.map_or(Target::All, Target::Only);
            let mode = if dry_run { Mode::List } else { Mode::Snap };
            snap::run(cfg, target, mode)?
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
            ui::show(&entry.path)
        );
    } else {
        launchd::schedule(cfg, &entry, &exe)?;
        println!(
            "{} watching {kind} {} {when}",
            ui::paint("◆", Stone::Space),
            ui::show(&entry.path)
        );
    }
    Ok(())
}

fn remove(cfg: &Config, arg: &Path) -> Result<()> {
    let path = real(arg);
    let mut entries = cfg.entries()?;
    if config::find(&entries, &path).is_none() {
        bail!("not watched: {}", ui::show(&path));
    }
    entries.retain(|e| e.path != path);
    cfg.save(&entries)?;
    launchd::remove(&path);
    println!("stopped watching {}", ui::show(&path));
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
            ui::paint(&format!("{:<9}", "enabled"), Stone::Time)
        } else {
            ui::dim(&format!("{:<9}", "disabled"))
        };
        println!(
            "{:<5} {:<6} {state} {}",
            e.kind.as_str(),
            e.time.to_string(),
            ui::show(&e.path)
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
    println!("enabled {}", ui::count(entries.len(), "job", "jobs"));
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

fn check(cfg: &Config, path: Option<PathBuf>, all: bool, list: bool) -> Result<()> {
    let interactive = !list && ui::tty() && std::io::stdin().is_terminal();
    let mode = if interactive {
        Mode::Browse
    } else {
        Mode::List
    };
    if all {
        return snap::run(cfg, Target::All, mode);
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
    snap::run(cfg, target, mode)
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
        println!(
            "\n{}",
            ui::heading("Opening Full Disk Access settings:", Stone::Power)
        );
        for step in doctor::FDA_STEPS.lines() {
            println!("  {}", ui::wrap(step, 2, 5));
        }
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
    println!("removed {}", ui::count(entries.len(), "job", "jobs"));
    for p in [cfg.dir.clone(), cfg.log_file()] {
        if remove_path(&p)? {
            println!("removed {}", ui::show(&p));
        }
    }
    let exe = fs::canonicalize(std::env::current_exe()?)?;
    let s = exe.to_string_lossy();
    let Some((prefix, _)) = s.split_once("/Cellar/thanos/") else {
        println!("not a Homebrew install; delete {} yourself", ui::show(&exe));
        return Ok(());
    };
    let brew = Path::new(prefix).join("bin/brew");
    let ok = Command::new(&brew)
        .args(["uninstall", BREW_FORMULA])
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        bail!("brew uninstall failed; run: brew uninstall {BREW_FORMULA}");
    }
    let ok = Command::new(&brew)
        .args(["untap", BREW_TAP])
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        bail!("brew untap failed; run: brew untap {BREW_TAP}");
    }
    Ok(())
}

const BREW_TAP: &str = "anubhavitis/thanos";
const BREW_FORMULA: &str = "anubhavitis/thanos/thanos";

/// Deletes a file or folder; false if it wasn't there.
fn remove_path(p: &Path) -> Result<bool> {
    let res = if p.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    };
    match res {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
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
