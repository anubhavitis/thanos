//! Interactive `permissions`: one row per permission, `g` grants the selected pending one.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::Result;
use crossterm::event::{KeyCode, KeyModifiers};

use crate::{
    browse::{clip, next_key, term_size, Screen},
    config::{home, Config},
    doctor::{self, Access},
    snap,
    ui::{self, Stone},
};

const NOTIFY_PANE: &str = "x-apple.systempreferences:com.apple.Notifications-Settings.extension";
const DETAIL: usize = 5;

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Granted,
    Pending,
    Unknown,
}

enum Grant {
    Fda,
    Folder(PathBuf),
    Notify,
    Nothing,
}

struct Perm {
    what: String,
    why: String,
    grant: Grant,
    status: Status,
    /// Replaces `why` after a grant was started.
    note: Option<String>,
}

fn perms(cfg: &Config) -> Vec<Perm> {
    let row = |what: String, why: &str, grant: Grant, status: Status| Perm {
        what,
        why: why.to_string(),
        grant,
        status,
        note: None,
    };
    let agents = home().join("Library/LaunchAgents");
    let logs = home().join("Library/Logs");
    vec![
        row(
            "Full Disk Access: /bin/bash".into(),
            "Needed only if a repo/worktree is under ~/Documents, ~/Desktop, ~/Downloads or iCloud. Jobs run thanos via /bin/bash, which can't read those folders without it.",
            Grant::Fda,
            Status::Unknown,
        ),
        row(
            format!("Write {}", ui::show(&agents)),
            "User-owned, no prompt. One launchd job per watched path.",
            Grant::Folder(agents),
            Status::Unknown,
        ),
        row(
            format!("Write {}", ui::show(&cfg.dir)),
            "User-owned, no prompt. Watched repos/dirs and times.",
            Grant::Folder(cfg.dir.clone()),
            Status::Unknown,
        ),
        row(
            format!("Write {}", ui::show(&cfg.log_file())),
            "User-owned, no prompt. Job log.",
            Grant::Folder(logs),
            Status::Unknown,
        ),
        row(
            "Notifications: Script Editor".into(),
            "macOS doesn't let a CLI read this. Press g to send a test notification.",
            Grant::Notify,
            Status::Unknown,
        ),
        row(
            "Delete build & next-swc caches".into(),
            "node_modules, target/, .next in idle checkouts and outdated next-darwin packages in ~/Library/Caches/next-swc. No prompt.",
            Grant::Nothing,
            Status::Granted,
        ),
    ]
}

fn writable(dir: &Path) -> Status {
    let probe = dir.join(format!(".thanos-write-test-{}", std::process::id()));
    match fs::write(&probe, "") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            Status::Granted
        }
        Err(_) => Status::Pending,
    }
}

fn fda_status(access: Access) -> (Status, Option<String>) {
    match access {
        Access::Ok(_) => (Status::Granted, None),
        Access::Denied(d) => (
            Status::Pending,
            Some(format!(
                "Background job is blocked on {} path(s), e.g. {}. Press g to grant.",
                d.len(),
                ui::show(&d[0])
            )),
        ),
        Access::TimedOut => (
            Status::Unknown,
            Some("Probe job timed out. Press r to retry.".into()),
        ),
        Access::Nothing => (
            Status::Unknown,
            Some("Nothing watched to test. Run: thanos add repo|dir [path]".into()),
        ),
    }
}

/// Re-reads every checkable status. `fda` is the probe result, when one was run.
fn refresh(list: &mut [Perm], fda: Option<Access>) {
    let mut fda = fda;
    for p in list.iter_mut() {
        match &p.grant {
            Grant::Folder(dir) => p.status = writable(dir),
            Grant::Fda => {
                if let Some(a) = fda.take() {
                    let (s, note) = fda_status(a);
                    p.status = s;
                    p.note = note;
                }
            }
            Grant::Notify | Grant::Nothing => {}
        }
    }
}

pub fn run(cfg: &Config, exe: &Path) -> Result<()> {
    let mut list = perms(cfg);
    let fda = doctor::check_access(cfg, exe)?;
    refresh(&mut list, Some(fda));
    let mut v = View {
        cursor: 0,
        status: String::new(),
        asking: false,
        screen: Screen::new(1 + list.len() + 1 + DETAIL + 1)?,
    };
    v.lp(cfg, exe, &mut list)?;
    v.screen.clear()?;
    drop(v);
    println!("{}", ui::heading("Permissions", Stone::Power));
    for p in &list {
        println!("  {} {}", mark(p.status), p.what);
    }
    Ok(())
}

struct View {
    cursor: usize,
    status: String,
    /// Waiting for y/n after a test notification.
    asking: bool,
    screen: Screen,
}

impl View {
    fn lp(&mut self, cfg: &Config, exe: &Path, list: &mut [Perm]) -> Result<()> {
        loop {
            self.render(list)?;
            let Some(key) = next_key()? else { continue };
            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                return Ok(());
            }
            if self.asking {
                let answer = match key.code {
                    KeyCode::Char('y') => Some(Status::Granted),
                    KeyCode::Char('n') => Some(Status::Pending),
                    KeyCode::Esc => Some(Status::Unknown),
                    _ => None,
                };
                if let Some(s) = answer {
                    let p = &mut list[self.cursor];
                    p.status = s;
                    p.note = match s {
                        Status::Pending => Some(
                            "Turn on System Settings → Notifications → Script Editor, then press g to test again.".into(),
                        ),
                        _ => None,
                    };
                    self.asking = false;
                }
                continue;
            }
            self.status.clear();
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Up | KeyCode::Char('k') => self.cursor = self.cursor.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => {
                    self.cursor = (self.cursor + 1).min(list.len() - 1)
                }
                KeyCode::Char('g') => self.grant(&mut list[self.cursor]),
                KeyCode::Char('r') => {
                    self.status = ui::paint("rechecking…", Stone::Mind);
                    self.render(list)?;
                    let fda = doctor::probe(cfg, exe)?;
                    refresh(list, Some(fda));
                    self.status = ui::paint("rechecked", Stone::Time);
                }
                _ => {}
            }
        }
    }

    fn grant(&mut self, p: &mut Perm) {
        if matches!(p.grant, Grant::Nothing) {
            self.status = ui::paint("nothing to grant", Stone::Time);
            return;
        }
        if p.status == Status::Granted && !matches!(p.grant, Grant::Notify) {
            self.status = ui::paint("already granted", Stone::Time);
            return;
        }
        match &p.grant {
            Grant::Fda => {
                let _ = Command::new("/usr/bin/open").arg(doctor::FDA_PANE).status();
                p.note = Some(format!("{}\nPress r when done.", doctor::FDA_STEPS));
                self.status = ui::paint("opened System Settings", Stone::Mind);
            }
            Grant::Folder(dir) => {
                p.status = match fs::create_dir_all(dir) {
                    Ok(()) => writable(dir),
                    Err(_) => Status::Pending,
                };
                if p.status == Status::Pending {
                    p.note = Some(format!(
                        "Can't write {}. Check its owner and permissions.",
                        ui::show(dir)
                    ));
                }
            }
            Grant::Notify => {
                if snap::notify("Test notification. If you see this, notifications work.") {
                    let _ = Command::new("/usr/bin/open").arg(NOTIFY_PANE).status();
                    self.asking = true;
                } else {
                    self.status =
                        ui::paint("osascript failed to send the notification", Stone::Reality);
                }
            }
            Grant::Nothing => {}
        }
    }

    fn render(&mut self, list: &[Perm]) -> Result<()> {
        let (width, _) = term_size();
        let width = width.max(30);
        let name_w = list
            .iter()
            .map(|p| p.what.chars().count())
            .max()
            .unwrap_or(0);
        let mut lines = vec![ui::bold("thanos permissions")];
        for (i, p) in list.iter().enumerate() {
            let selected = i == self.cursor;
            let marker = if selected {
                ui::paint("▸ ", Stone::Power)
            } else {
                "  ".to_string()
            };
            let name = clip(&format!("{:<name_w$}", p.what), width.saturating_sub(14));
            let name = if selected { ui::bold(&name) } else { name };
            lines.push(format!(
                "{marker}{} {name}  {}",
                mark(p.status),
                label(p.status)
            ));
        }
        lines.push(String::new());
        let p = &list[self.cursor];
        let text = p.note.as_deref().unwrap_or(&p.why);
        let mut detail: Vec<String> = Vec::new();
        for para in text.lines() {
            for l in ui::wrap_to(para, width, 2, 2).lines() {
                detail.push(ui::dim(&format!("  {}", l.trim_start())));
            }
        }
        detail.resize(DETAIL, String::new());
        lines.extend(detail.into_iter().take(DETAIL));
        lines.push(if self.asking {
            ui::paint(
                "Did the test notification appear? y/n  (esc skip)",
                Stone::Mind,
            )
        } else if !self.status.is_empty() {
            self.status.clone()
        } else {
            ui::dim(&clip("↑↓ move  g grant  r recheck  q quit", width))
        });
        self.screen.draw(&lines)
    }
}

fn mark(s: Status) -> String {
    match s {
        Status::Granted => ui::paint("✓", Stone::Time),
        Status::Pending => ui::paint("✗", Stone::Reality),
        Status::Unknown => ui::paint("?", Stone::Mind),
    }
}

fn label(s: Status) -> String {
    match s {
        Status::Granted => ui::paint("granted", Stone::Time),
        Status::Pending => ui::paint("pending", Stone::Reality),
        Status::Unknown => ui::paint("unknown", Stone::Mind),
    }
}
