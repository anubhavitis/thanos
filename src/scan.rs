//! Finds git checkouts, decides idle vs active, and lists their junk dirs.

use std::{
    collections::{BTreeSet, HashSet},
    ffi::OsStr,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime},
};

use rayon::prelude::*;
use walkdir::WalkDir;

use crate::{
    config::{Entry, Kind},
    git,
};

const DIR_SCAN_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JunkKind {
    NodeModules,
    Target,
}

impl JunkKind {
    pub fn name(self) -> &'static str {
        match self {
            JunkKind::NodeModules => "node_modules",
            JunkKind::Target => "target",
        }
    }
}

#[derive(Debug)]
pub struct Junk {
    pub path: PathBuf,
    pub kind: JunkKind,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Active,
    Stale,
}

#[derive(Debug)]
pub struct Checkout {
    pub state: State,
    pub junk: Vec<Junk>,
}

/// Every git checkout the entries cover, canonical and deduped.
pub fn checkouts_of(entries: &[Entry]) -> Vec<PathBuf> {
    checkouts_of_with(entries, &|_| {})
}

/// `checkouts_of`, calling `on_found(total so far)` as checkouts turn up.
pub fn checkouts_of_with(entries: &[Entry], on_found: &dyn Fn(usize)) -> Vec<PathBuf> {
    let mut set = BTreeSet::new();
    for e in entries {
        let base = set.len();
        let found = match e.kind {
            Kind::Repo => git::worktrees(&e.path),
            Kind::Dir => checkouts_under(&e.path, &|n| on_found(base + n)),
        };
        set.extend(
            found
                .into_iter()
                .filter_map(|c| fs::canonicalize(c).ok())
                .filter(|c| c.is_dir()),
        );
        on_found(set.len());
    }
    set.into_iter().collect()
}

fn checkouts_under(root: &Path, on_found: &dyn Fn(usize)) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut it = WalkDir::new(root).max_depth(DIR_SCAN_DEPTH).into_iter();
    while let Some(e) = next(&mut it) {
        if e.depth() == 0 {
            continue;
        }
        let is_dir = e.file_type().is_dir();
        if e.file_name() == ".git" {
            if let Some(p) = e.path().parent() {
                found.push(p.to_path_buf());
                on_found(found.len());
            }
            if is_dir {
                it.skip_current_dir();
            }
        } else if is_dir && (e.file_name() == "node_modules" || e.file_name() == "target") {
            it.skip_current_dir();
        }
    }
    found
}

/// Skips unreadable entries instead of stopping the walk.
fn next(it: &mut walkdir::IntoIter) -> Option<walkdir::DirEntry> {
    loop {
        if let Ok(e) = it.next()? {
            return Some(e);
        }
    }
}

/// Classifies each checkout that has junk; others are dropped. Order is preserved.
#[cfg(test)]
pub fn analyze(checkouts: &[PathBuf], days: u64) -> Vec<Checkout> {
    analyze_with(checkouts, days, &|| {}, &AtomicU64::new(0))
}

/// `analyze`, calling `on_done` once per checkout as it finishes (from worker threads)
/// and adding every byte measured to `weighed` as it goes.
pub fn analyze_with(
    checkouts: &[PathBuf],
    days: u64,
    on_done: &(dyn Fn() + Sync),
    weighed: &AtomicU64,
) -> Vec<Checkout> {
    let cutoff = SystemTime::now() - Duration::from_secs(days * 86_400);
    checkouts
        .par_iter()
        .filter_map(|c| {
            let res = classify(c, checkouts, cutoff, weighed);
            on_done();
            res
        })
        .collect()
}

fn classify(
    c: &Path,
    all: &[PathBuf],
    cutoff: SystemTime,
    weighed: &AtomicU64,
) -> Option<Checkout> {
    if !git::is_checkout(c) {
        return None;
    }
    let nested = nested_in(c, all);
    let dirs = junk_dirs(c, &nested);
    if dirs.is_empty() {
        return None;
    }
    let state = if git_active(c, cutoff) || files_active(c, &nested, cutoff) {
        State::Active
    } else {
        State::Stale
    };
    let junk = dirs
        .into_par_iter()
        .map(|(path, kind)| Junk {
            bytes: dir_size(&path, weighed),
            path,
            kind,
        })
        .collect();
    Some(Checkout { state, junk })
}

/// Checkouts inside `c`: judged on their own, so excluded from `c`'s walks.
fn nested_in(c: &Path, all: &[PathBuf]) -> Vec<PathBuf> {
    all.iter()
        .filter(|o| o.as_path() != c && o.starts_with(c))
        .cloned()
        .collect()
}

fn mtime(p: &Path) -> Option<SystemTime> {
    fs::symlink_metadata(p).ok()?.modified().ok()
}

/// Git activity: index, HEAD or reflog touched after `cutoff`.
fn git_active(c: &Path, cutoff: SystemTime) -> bool {
    let Some(gd) = git::git_dir(c) else {
        return false;
    };
    ["index", "HEAD", "logs/HEAD"]
        .iter()
        .any(|f| mtime(&gd.join(f)).is_some_and(|t| t > cutoff))
}

fn is_skipped_name(name: &OsStr) -> bool {
    name == ".git" || name == "node_modules" || name == "target"
}

/// Any regular file modified after `cutoff`, ignoring .git, junk dirs and nested checkouts.
fn files_active(c: &Path, nested: &[PathBuf], cutoff: SystemTime) -> bool {
    let mut it = WalkDir::new(c).into_iter();
    while let Some(e) = next(&mut it) {
        let is_dir = e.file_type().is_dir();
        if e.depth() > 0 && (is_skipped_name(e.file_name()) || nested.iter().any(|n| n == e.path()))
        {
            if is_dir {
                it.skip_current_dir();
            }
            continue;
        }
        if e.file_type().is_file()
            && e.metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .is_some_and(|t| t > cutoff)
        {
            return true;
        }
    }
    false
}

/// Every node_modules (outermost only) and every target/ next to a Cargo.toml.
fn junk_dirs(c: &Path, nested: &[PathBuf]) -> Vec<(PathBuf, JunkKind)> {
    let mut out = Vec::new();
    let mut it = WalkDir::new(c).sort_by_file_name().into_iter();
    while let Some(e) = next(&mut it) {
        if e.depth() == 0 {
            continue;
        }
        let is_dir = e.file_type().is_dir();
        if e.file_name() == ".git" || nested.iter().any(|n| n == e.path()) {
            if is_dir {
                it.skip_current_dir();
            }
            continue;
        }
        if !is_dir {
            continue;
        }
        let kind = match e.file_name().to_str() {
            Some("node_modules") => Some(JunkKind::NodeModules),
            Some("target") => e
                .path()
                .parent()
                .filter(|p| p.join("Cargo.toml").is_file())
                .map(|_| JunkKind::Target),
            _ => continue,
        };
        out.extend(kind.map(|k| (e.path().to_path_buf(), k)));
        it.skip_current_dir();
    }
    out
}

/// Disk usage like `du -sk`, hard links counted once.
/// `du`-style size (hard links once); each file's size is also added to `weighed`.
pub fn dir_size(path: &Path, weighed: &AtomicU64) -> u64 {
    let mut seen = HashSet::new();
    let mut total = 0;
    for e in WalkDir::new(path).into_iter().filter_map(Result::ok) {
        let Ok(m) = e.metadata() else { continue };
        if !m.is_dir() && m.nlink() > 1 && !seen.insert((m.dev(), m.ino())) {
            continue;
        }
        let b = m.blocks() * 512;
        weighed.fetch_add(b, Ordering::Relaxed);
        total += b;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git_init(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        let ok = Command::new("/usr/bin/git")
            .arg("-C")
            .arg(dir)
            .args(["init", "-q"])
            .status()
            .unwrap();
        assert!(ok.success());
    }

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "x").unwrap();
    }

    /// Sets every file and dir under `root` to `days_ago`.
    fn age(root: &Path, days_ago: u64) {
        let t = SystemTime::now() - Duration::from_secs(days_ago * 86_400);
        for e in WalkDir::new(root).into_iter().filter_map(Result::ok) {
            if let Ok(f) = fs::File::open(e.path()) {
                let _ = f.set_times(fs::FileTimes::new().set_modified(t));
            }
        }
    }

    fn repo(tmp: &Path) -> PathBuf {
        let r = fs::canonicalize(tmp).unwrap().join("r");
        git_init(&r);
        touch(&r.join("Cargo.toml"));
        touch(&r.join("target/debug/x"));
        touch(&r.join("web/node_modules/a/node_modules/b/i.js"));
        touch(&r.join("docs/target/keep"));
        r
    }

    #[test]
    fn finds_junk_outermost_and_only_cargo_targets() {
        let tmp = tempfile::tempdir().unwrap();
        let r = repo(tmp.path());
        let found: Vec<_> = junk_dirs(&r, &[]).into_iter().map(|(p, _)| p).collect();
        assert_eq!(found, vec![r.join("target"), r.join("web/node_modules")]);
    }

    #[test]
    fn idle_repo_is_stale_and_recent_file_is_active() {
        let tmp = tempfile::tempdir().unwrap();
        let r = repo(tmp.path());
        age(&r, 5);
        let res = analyze(std::slice::from_ref(&r), 3);
        assert_eq!(res[0].state, State::Stale);
        assert_eq!(res[0].junk.len(), 2);

        // Changes inside junk dirs don't count as activity.
        touch(&r.join("target/debug/new"));
        assert_eq!(analyze(std::slice::from_ref(&r), 3)[0].state, State::Stale);

        touch(&r.join("src/main.rs"));
        assert_eq!(analyze(std::slice::from_ref(&r), 3)[0].state, State::Active);
    }

    #[test]
    fn git_activity_counts() {
        let tmp = tempfile::tempdir().unwrap();
        let r = repo(tmp.path());
        age(&r, 5);
        touch(&r.join(".git/index"));
        assert_eq!(analyze(&[r], 3)[0].state, State::Active);
    }

    #[test]
    fn nested_checkout_judged_on_its_own() {
        let tmp = tempfile::tempdir().unwrap();
        let outer = repo(tmp.path());
        let inner = outer.join("wt");
        git_init(&inner);
        touch(&inner.join("node_modules/x"));
        age(&outer, 5);
        touch(&inner.join("src/live.ts"));

        let all = vec![outer.clone(), inner.clone()];
        let res = analyze(&all, 3);
        assert!(res[0].junk.iter().all(|j| j.path.starts_with(&outer)));
        assert_eq!(res[0].state, State::Stale);
        assert!(res[0].junk.iter().all(|j| !j.path.starts_with(&inner)));
        assert_eq!(res[1].state, State::Active);
    }

    #[test]
    fn non_git_dirs_are_skipped_and_dir_scan_finds_checkouts() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        touch(&root.join("plain/node_modules/x"));
        let r = repo(&root);
        let found = checkouts_of(&[Entry {
            kind: Kind::Dir,
            path: root.clone(),
            time: crate::config::DEFAULT_TIME,
        }]);
        assert_eq!(found, vec![r]);
        assert!(analyze(&[root.join("plain")], 3).is_empty());
    }

    #[test]
    fn sizes_count_blocks() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("f"), vec![0u8; 10_000]).unwrap();
        assert!(dir_size(tmp.path(), &AtomicU64::new(0)) >= 10_000);
    }
}
