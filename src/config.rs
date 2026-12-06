use std::{
    fmt, fs,
    path::{Path, PathBuf},
    str::FromStr,
};

use anyhow::{bail, Context, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Repo,
    Dir,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Repo => "repo",
            Kind::Dir => "dir",
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Kind {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "repo" => Ok(Kind::Repo),
            "dir" => Ok(Kind::Dir),
            _ => bail!("unknown kind '{s}': use repo or dir"),
        }
    }
}

/// Daily run time, 24h local.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    pub hour: u8,
    pub minute: u8,
}

pub const DEFAULT_TIME: Time = Time {
    hour: 10,
    minute: 0,
};

impl FromStr for Time {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        let bad = || anyhow::anyhow!("invalid time '{s}': use HH:MM (24h), e.g. 09:30");
        let (h, m) = s.split_once(':').ok_or_else(bad)?;
        let digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
        if !digits(h) || h.len() > 2 || !digits(m) || m.len() != 2 {
            return Err(bad());
        }
        let (hour, minute): (u8, u8) = (h.parse()?, m.parse()?);
        if hour > 23 || minute > 59 {
            return Err(bad());
        }
        Ok(Time { hour, minute })
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub path: PathBuf,
    pub time: Time,
}

/// Watch file format: one `kind<TAB>path<TAB>HH:MM` per line; blank and `#` lines ignored.
pub fn parse_entries(text: &str) -> Result<Vec<Entry>> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut f = line.split('\t');
        let (Some(kind), Some(path), Some(time)) = (f.next(), f.next(), f.next()) else {
            bail!(
                "watch file line {}: expected kind<TAB>path<TAB>HH:MM",
                n + 1
            );
        };
        out.push(Entry {
            kind: kind.parse()?,
            path: PathBuf::from(path),
            time: time.trim().parse()?,
        });
    }
    Ok(out)
}

pub fn render_entries(entries: &[Entry]) -> String {
    entries
        .iter()
        .map(|e| format!("{}\t{}\t{}\n", e.kind, e.path.display(), e.time))
        .collect()
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub struct Config {
    pub dir: PathBuf,
    pub days: u64,
    pub next_swc_dir: PathBuf,
}

impl Config {
    pub fn from_env() -> Self {
        let dir = std::env::var_os("THANOS_CFG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".config/thanos"));
        let days = std::env::var("THANOS_DAYS")
            .ok()
            .and_then(|d| d.parse().ok())
            .unwrap_or(3);
        let next_swc_dir = std::env::var_os("THANOS_NEXT_SWC_DIR")
            .filter(|v| !v.is_empty())
            .or_else(|| std::env::var_os("NEXT_SWC_PATH").filter(|v| !v.is_empty()))
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join("Library/Caches/next-swc"));
        Config {
            dir,
            days,
            next_swc_dir,
        }
    }

    pub fn watch_file(&self) -> PathBuf {
        self.dir.join("watch")
    }

    fn disabled_flag(&self) -> PathBuf {
        self.dir.join("disabled")
    }

    pub fn log_file(&self) -> PathBuf {
        home().join("Library/Logs/thanos.log")
    }

    pub fn entries(&self) -> Result<Vec<Entry>> {
        match fs::read_to_string(self.watch_file()) {
            Ok(text) => parse_entries(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e).with_context(|| format!("reading {}", self.watch_file().display())),
        }
    }

    pub fn save(&self, entries: &[Entry]) -> Result<()> {
        fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join("watch.tmp");
        fs::write(&tmp, render_entries(entries))?;
        fs::rename(&tmp, self.watch_file())?;
        Ok(())
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled_flag().exists()
    }

    pub fn set_disabled(&self, disabled: bool) -> Result<()> {
        if disabled {
            fs::create_dir_all(&self.dir)?;
            fs::write(self.disabled_flag(), "")?;
        } else if let Err(e) = fs::remove_file(self.disabled_flag()) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(e.into());
            }
        }
        Ok(())
    }
}

/// Inserts or replaces the entry for `entry.path`.
pub fn upsert(entries: &mut Vec<Entry>, entry: Entry) {
    entries.retain(|e| e.path != entry.path);
    entries.push(entry);
}

pub fn find<'a>(entries: &'a [Entry], path: &Path) -> Option<&'a Entry> {
    entries.iter().find(|e| e.path == path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_times() {
        assert_eq!("9:05".parse::<Time>().unwrap().to_string(), "09:05");
        assert_eq!("23:59".parse::<Time>().unwrap().to_string(), "23:59");
        for bad in ["24:00", "10:60", "10:5", "1000", "a:00", "100:00", ""] {
            assert!(bad.parse::<Time>().is_err(), "{bad}");
        }
    }

    #[test]
    fn round_trips_watch_file() {
        let text = "# c\n\nrepo\t/a b\t10:00\ndir\t/x\t22:30\n";
        let entries = parse_entries(text).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].path, PathBuf::from("/a b"));
        assert_eq!(
            render_entries(&entries),
            "repo\t/a b\t10:00\ndir\t/x\t22:30\n"
        );
    }

    #[test]
    fn rejects_malformed_lines() {
        assert!(parse_entries("repo /a 10:00\n").is_err());
        assert!(parse_entries("foo\t/a\t10:00\n").is_err());
    }

    #[test]
    fn upsert_replaces_same_path() {
        let mut v = parse_entries("repo\t/a\t10:00\n").unwrap();
        upsert(
            &mut v,
            Entry {
                kind: Kind::Repo,
                path: "/a".into(),
                time: "11:00".parse().unwrap(),
            },
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].time.to_string(), "11:00");
    }
}
