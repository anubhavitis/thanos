use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Absolute path: launchd jobs run with a minimal PATH.
const GIT: &str = "/usr/bin/git";

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new(GIT)
        .arg("-C")
        .arg(dir)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

pub fn is_checkout(dir: &Path) -> bool {
    git(dir, &["rev-parse", "--git-dir"]).is_some()
}

pub fn toplevel(dir: &Path) -> Option<PathBuf> {
    git(dir, &["rev-parse", "--show-toplevel"]).map(PathBuf::from)
}

pub fn git_dir(dir: &Path) -> Option<PathBuf> {
    git(dir, &["rev-parse", "--absolute-git-dir"]).map(PathBuf::from)
}

pub fn worktrees(repo: &Path) -> Vec<PathBuf> {
    git(repo, &["worktree", "list", "--porcelain"])
        .map(|out| parse_worktrees(&out))
        .unwrap_or_default()
}

fn parse_worktrees(porcelain: &str) -> Vec<PathBuf> {
    porcelain
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .map(PathBuf::from)
        .collect()
}

pub fn prune_worktrees(repo: &Path) {
    let _ = git(repo, &["worktree", "prune"]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain() {
        let out = "worktree /a\nHEAD 1\nbranch x\n\nworktree /b c\nHEAD 2\n";
        assert_eq!(
            parse_worktrees(out),
            vec![PathBuf::from("/a"), PathBuf::from("/b c")]
        );
    }
}
