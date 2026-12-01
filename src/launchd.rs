//! launchd jobs: one per watched path, plus a short-lived probe job.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{bail, Context, Result};

use crate::config::{home, Config, Entry, Time};

pub const LABEL_PREFIX: &str = "local.thanos";

/// Same as the bash version: `local.thanos.<first 10 hex of sha1(path)>`, so jobs are replaced in place.
pub fn label_for(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let hex = sha1_smol::Sha1::from(path.as_os_str().as_bytes())
        .digest()
        .to_string();
    format!("{LABEL_PREFIX}.{}", &hex[..10])
}

fn agents_dir() -> PathBuf {
    home().join("Library/LaunchAgents")
}

pub fn plist_for(path: &Path) -> PathBuf {
    agents_dir().join(format!("{}.plist", label_for(path)))
}

fn domain() -> String {
    // SAFETY: getuid has no preconditions.
    format!("gui/{}", unsafe { libc::getuid() })
}

/// Path that survives `brew upgrade`: the Homebrew symlink instead of the versioned Cellar path.
pub fn stable_exe() -> Result<PathBuf> {
    let exe = fs::canonicalize(std::env::current_exe()?)?;
    let s = exe.to_string_lossy();
    if let Some((prefix, _)) = s.split_once("/Cellar/thanos/") {
        let link = Path::new(prefix).join("bin/thanos");
        if link.exists() {
            return Ok(link);
        }
    }
    Ok(exe)
}

/// Runs `exe args…` as a child of /bin/bash, so the job keeps /bin/bash's Full Disk Access.
/// `; exit $?` stops bash from exec-ing into the binary.
fn via_bash(exe: &Path, args: &[&str]) -> Vec<String> {
    let mut v = vec![
        "/bin/bash".to_string(),
        "-c".to_string(),
        "\"$0\" \"$@\"; exit $?".to_string(),
        exe.display().to_string(),
    ];
    v.extend(args.iter().map(|a| a.to_string()));
    v
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

struct Plist<'a> {
    label: &'a str,
    args: Vec<String>,
    daily_at: Option<Time>,
    log: Option<&'a Path>,
}

impl Plist<'_> {
    fn render(&self) -> String {
        let args: String = self
            .args
            .iter()
            .map(|a| format!("<string>{}</string>", xml(a)))
            .collect();
        let schedule = match self.daily_at {
            Some(t) => format!(
                "  <key>StartCalendarInterval</key><dict><key>Hour</key><integer>{}</integer><key>Minute</key><integer>{}</integer></dict>\n",
                t.hour, t.minute
            ),
            None => "  <key>RunAtLoad</key><true/>\n".to_string(),
        };
        let log = self.log.map_or(String::new(), |l| {
            let l = xml(&l.display().to_string());
            format!("  <key>StandardOutPath</key><string>{l}</string>\n  <key>StandardErrorPath</key><string>{l}</string>\n")
        });
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{}</string>
  <key>ProgramArguments</key><array>{args}</array>
{schedule}{log}</dict>
</plist>
"#,
            xml(self.label)
        )
    }

    fn write(&self, dest: &Path) -> Result<()> {
        fs::create_dir_all(dest.parent().context("plist has no parent")?)?;
        fs::write(dest, self.render())?;
        let ok = Command::new("/usr/bin/plutil")
            .arg("-lint")
            .arg(dest)
            .stdout(Stdio::null())
            .status()?
            .success();
        if !ok {
            bail!("invalid plist: {}", dest.display());
        }
        Ok(())
    }
}

fn launchctl(args: &[&str]) -> Result<std::process::Output> {
    Ok(Command::new("/bin/launchctl").args(args).output()?)
}

fn bootout(label: &str) {
    let _ = launchctl(&["bootout", &format!("{}/{label}", domain())]);
}

fn bootstrap(plist: &Path) -> Result<()> {
    let out = launchctl(&["bootstrap", &domain(), &plist.display().to_string()])?;
    if !out.status.success() {
        bail!(
            "launchctl bootstrap {} failed: {}",
            plist.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Writes the job plist for a watched entry.
pub fn write_job(cfg: &Config, entry: &Entry, exe: &Path) -> Result<()> {
    let path = entry.path.display().to_string();
    Plist {
        label: &label_for(&entry.path),
        args: via_bash(exe, &["run", "--only", &path]),
        daily_at: Some(entry.time),
        log: Some(&cfg.log_file()),
    }
    .write(&plist_for(&entry.path))
}

/// Writes and (re)loads the job.
pub fn schedule(cfg: &Config, entry: &Entry, exe: &Path) -> Result<()> {
    write_job(cfg, entry, exe)?;
    bootout(&label_for(&entry.path));
    bootstrap(&plist_for(&entry.path))
}

pub fn unload(path: &Path) {
    bootout(&label_for(path));
}

pub fn remove(path: &Path) {
    unload(path);
    let _ = fs::remove_file(plist_for(path));
}

pub struct JobInfo {
    pub time: Option<Time>,
    pub last_exit: String,
}

/// `None` when the job isn't loaded.
pub fn info(path: &Path) -> Option<JobInfo> {
    let out = launchctl(&["print", &format!("{}/{}", domain(), label_for(path))]).ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_print(&String::from_utf8_lossy(&out.stdout)))
}

fn parse_print(text: &str) -> JobInfo {
    let num = |key: &str| {
        text.lines().find_map(|l| {
            l.trim()
                .strip_prefix(key)?
                .trim()
                .strip_prefix("=>")?
                .trim()
                .parse::<u8>()
                .ok()
        })
    };
    let time = match (num("\"Hour\""), num("\"Minute\"")) {
        (Some(hour), Some(minute)) => Some(Time { hour, minute }),
        _ => None,
    };
    let last_exit = text
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("last exit code =")
                .map(|v| v.trim().to_string())
        })
        .unwrap_or_else(|| "unknown".into());
    JobInfo { time, last_exit }
}

/// True if the job's plist launches `exe`.
pub fn points_at(path: &Path, exe: &Path) -> bool {
    fs::read_to_string(plist_for(path)).is_ok_and(|p| {
        p.contains(&format!(
            "<string>{}</string>",
            xml(&exe.display().to_string())
        ))
    })
}

pub const PROBE_LABEL: &str = "local.thanos.probe";

/// Runs `exe probe <dir>` once as a launchd job, i.e. under the same privacy rules as real jobs.
pub fn run_probe(exe: &Path, dir: &Path) -> Result<()> {
    let plist = dir.join("probe.plist");
    Plist {
        label: PROBE_LABEL,
        args: via_bash(exe, &["probe", &dir.display().to_string()]),
        daily_at: None,
        log: None,
    }
    .write(&plist)?;
    bootout(PROBE_LABEL);
    bootstrap(&plist)
}

pub fn stop_probe() {
    bootout(PROBE_LABEL);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_matches_bash_version() {
        // `printf %s /Users/anubhavitis/Documents/drs-admin | shasum | cut -c1-10`
        assert_eq!(
            label_for(Path::new("/Users/anubhavitis/Documents/drs-admin")),
            "local.thanos.a62387844a"
        );
    }

    #[test]
    fn parses_launchctl_print() {
        let text =
            "\tlast exit code = (never exited)\n\t\t\t\t\"Minute\" => 5\n\t\t\t\t\"Hour\" => 9\n";
        let i = parse_print(text);
        assert_eq!(i.time, Some(Time { hour: 9, minute: 5 }));
        assert_eq!(i.last_exit, "(never exited)");
    }

    #[test]
    fn plist_escapes_and_wraps_in_bash() {
        let p = Plist {
            label: "l",
            args: via_bash(
                Path::new("/opt/homebrew/bin/thanos"),
                &["run", "--only", "/a&b"],
            ),
            daily_at: Some(Time {
                hour: 7,
                minute: 30,
            }),
            log: None,
        }
        .render();
        assert!(p.contains("<string>/bin/bash</string><string>-c</string>"));
        assert!(p.contains("<string>/a&amp;b</string>"));
        assert!(p.contains("<integer>7</integer>"));
    }
}
