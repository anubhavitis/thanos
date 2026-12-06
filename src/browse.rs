//! Inline, keyboard-driven browser for `check`: stale/active → folders (biggest first) → junk dirs.

use std::{
    fs,
    io::{self, Stdout, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::Result;
use crossterm::{
    cursor::{Hide, MoveToColumn, MoveUp, Show},
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    queue,
    terminal::{self, Clear, ClearType},
};

use crate::{
    scan::{Checkout, JunkKind, State},
    ui::{self, Stone},
};

const ROOT: usize = 0;
const MAX_ROWS: usize = 12;

struct Node {
    path: PathBuf,
    /// Set on junk dirs (leaves).
    kind: Option<JunkKind>,
    stale: bool,
    gone: bool,
    own: u64,
    bytes: u64,
    dirs: usize,
    children: Vec<usize>,
}

/// stale/active → common-prefix-merged folders → junk dirs, sorted by size.
pub struct Tree {
    nodes: Vec<Node>,
}

impl Tree {
    pub fn build(reports: &[Checkout]) -> Tree {
        let mut t = Tree { nodes: Vec::new() };
        let root = t.push(PathBuf::new(), false);
        let stale = t.push(PathBuf::from("stale"), true);
        let active = t.push(PathBuf::from("active"), false);
        t.nodes[root].children = vec![stale, active];
        for c in reports {
            let top = if c.state == State::Stale {
                stale
            } else {
                active
            };
            for j in &c.junk {
                t.insert(top, &j.path, j.kind, j.bytes);
            }
        }
        for state in [stale, active] {
            t.compress(state);
            t.hoist(state);
        }
        t.refresh();
        t
    }

    /// If everything under a state sits in one folder, show that folder's contents directly.
    fn hoist(&mut self, state: usize) {
        if let [only] = self.nodes[state].children[..] {
            if self.nodes[only].kind.is_none() {
                self.nodes[state].children = self.nodes[only].children.clone();
            }
        }
    }

    fn push(&mut self, path: PathBuf, stale: bool) -> usize {
        self.nodes.push(Node {
            path,
            kind: None,
            stale,
            gone: false,
            own: 0,
            bytes: 0,
            dirs: 0,
            children: Vec::new(),
        });
        self.nodes.len() - 1
    }

    fn insert(&mut self, top: usize, path: &Path, kind: JunkKind, bytes: u64) {
        let stale = self.nodes[top].stale;
        let mut cur = top;
        let mut acc = PathBuf::new();
        for comp in path.components() {
            acc.push(comp);
            let found = self.nodes[cur]
                .children
                .iter()
                .copied()
                .find(|&c| self.nodes[c].path == acc);
            cur = match found {
                Some(c) => c,
                None => {
                    let c = self.push(acc.clone(), stale);
                    self.nodes[cur].children.push(c);
                    c
                }
            };
        }
        self.nodes[cur].kind = Some(kind);
        self.nodes[cur].own = bytes;
    }

    /// Skips folders that have a single child, so each row is a real branch point.
    fn compress(&mut self, n: usize) {
        for i in 0..self.nodes[n].children.len() {
            let mut c = self.nodes[n].children[i];
            while self.nodes[c].kind.is_none() && self.nodes[c].children.len() == 1 {
                c = self.nodes[c].children[0];
            }
            self.nodes[n].children[i] = c;
            self.compress(c);
        }
    }

    /// Recomputes sizes, drops emptied branches and sorts biggest first.
    fn refresh(&mut self) {
        self.total(ROOT);
    }

    fn total(&mut self, n: usize) -> (u64, usize) {
        let (bytes, dirs) = if self.nodes[n].kind.is_some() {
            if self.nodes[n].gone {
                (0, 0)
            } else {
                (self.nodes[n].own, 1)
            }
        } else {
            let kids = self.nodes[n].children.clone();
            let (mut b, mut d) = (0, 0);
            for &c in &kids {
                let (cb, cd) = self.total(c);
                b += cb;
                d += cd;
            }
            (b, d)
        };
        self.nodes[n].bytes = bytes;
        self.nodes[n].dirs = dirs;
        if n != ROOT {
            let mut kids = std::mem::take(&mut self.nodes[n].children);
            kids.retain(|&c| self.nodes[c].dirs > 0);
            kids.sort_by(|&a, &b| {
                self.nodes[b]
                    .bytes
                    .cmp(&self.nodes[a].bytes)
                    .then_with(|| self.nodes[a].path.cmp(&self.nodes[b].path))
            });
            self.nodes[n].children = kids;
        }
        (bytes, dirs)
    }

    fn leaves(&self, n: usize, out: &mut Vec<usize>) {
        let node = &self.nodes[n];
        if node.kind.is_some() {
            if !node.gone {
                out.push(n);
            }
        } else {
            for &c in &node.children {
                self.leaves(c, out);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.nodes[ROOT].dirs == 0
    }

    fn rows(&self, n: usize) -> Vec<usize> {
        if n == ROOT {
            self.nodes[ROOT]
                .children
                .iter()
                .copied()
                .filter(|&c| self.nodes[c].dirs > 0)
                .collect()
        } else {
            self.nodes[n].children.clone()
        }
    }

    fn is_state(n: usize) -> bool {
        n == 1 || n == 2
    }
}

/// A deleted junk dir.
pub struct Snapped {
    pub path: PathBuf,
    pub kind: JunkKind,
    pub bytes: u64,
}

/// Runs the browser; returns what was snapped.
pub fn run(reports: &[Checkout]) -> Result<Vec<Snapped>> {
    let mut tree = Tree::build(reports);
    if tree.is_empty() {
        return Ok(Vec::new());
    }
    let mut max_kids = 1;
    for n in &tree.nodes {
        if n.children.len() > max_kids {
            max_kids = n.children.len();
        }
    }
    let (_, h) = term_size();
    let view = max_kids.min(MAX_ROWS).min(h.saturating_sub(4).max(3));
    let mut b = Browser {
        stack: vec![(ROOT, 0)],
        status: String::new(),
        snapped: Vec::new(),
        screen: Screen::new(view + 2)?,
        view,
    };
    b.lp(&mut tree)?;
    b.screen.clear()?;
    Ok(b.snapped)
}

struct Browser {
    stack: Vec<(usize, usize)>,
    status: String,
    snapped: Vec<Snapped>,
    screen: Screen,
    view: usize,
}

impl Browser {
    fn lp(&mut self, tree: &mut Tree) -> Result<()> {
        loop {
            self.render(tree, None)?;
            let Some(key) = next_key()? else { continue };
            let (node, cursor) = *self.stack.last().expect("non-empty stack");
            let rows = tree.rows(node);
            let sel = rows.get(cursor).copied();
            self.status.clear();
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    return Ok(())
                }
                KeyCode::Up | KeyCode::Char('k') => self.set_cursor(cursor.saturating_sub(1)),
                KeyCode::Down | KeyCode::Char('j') => {
                    self.set_cursor((cursor + 1).min(rows.len().saturating_sub(1)))
                }
                KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                    if let Some(s) = sel {
                        if tree.nodes[s].kind.is_none() {
                            self.stack.push((s, 0));
                        }
                    }
                }
                KeyCode::Left | KeyCode::Backspace | KeyCode::Char('h') => {
                    if self.stack.len() > 1 {
                        self.stack.pop();
                    }
                }
                KeyCode::Char('d') => {
                    if let Some(s) = sel {
                        self.snap(tree, s)?;
                    }
                }
                _ => {}
            }
        }
    }

    fn set_cursor(&mut self, c: usize) {
        if let Some(top) = self.stack.last_mut() {
            top.1 = c;
        }
    }

    fn snap(&mut self, tree: &mut Tree, n: usize) -> Result<()> {
        if !tree.nodes[n].stale {
            self.status = ui::paint("only stale items can be snapped", Stone::Soul);
            return Ok(());
        }
        let mut leaves = Vec::new();
        tree.leaves(n, &mut leaves);
        let bytes: u64 = leaves.iter().map(|&l| tree.nodes[l].own).sum();
        let ask = format!(
            "snap {}, {}? y/N",
            ui::count(leaves.len(), "item", "items"),
            ui::size(bytes)
        );
        self.render(tree, Some(&ui::paint(&ask, Stone::Reality)))?;
        let yes = loop {
            if let Some(k) = next_key()? {
                break matches!(k.code, KeyCode::Char('y') | KeyCode::Char('Y'));
            }
        };
        if !yes {
            return Ok(());
        }
        let (results, stopped) = self.delete_with_progress(tree, &leaves, bytes)?;
        let (mut done, mut failed) = (0usize, 0usize);
        let mut freed = 0;
        for (l, ok) in results {
            let node = &mut tree.nodes[l];
            if ok {
                node.gone = true;
                done += 1;
                freed += node.own;
                self.snapped.push(Snapped {
                    path: node.path.clone(),
                    kind: node.kind.expect("leaf"),
                    bytes: node.own,
                });
            } else if !stopped {
                failed += 1;
            }
        }
        tree.refresh();
        let mut note = String::new();
        if stopped {
            note += ", stopped";
        } else if failed > 0 {
            note += &format!(", {failed} failed");
        }
        self.status = ui::paint(
            &format!(
                "◆ snapped {} ({}){note}",
                ui::count(done, "item", "items"),
                ui::size(freed)
            ),
            Stone::Power,
        );
        // Climb out of branches that are now empty.
        while self.stack.len() > 1 {
            let (top, cur) = *self.stack.last().expect("non-empty");
            let len = tree.rows(top).len();
            if len > 0 {
                self.set_cursor(cur.min(len - 1));
                break;
            }
            self.stack.pop();
        }
        let (top, cur) = *self.stack.last().expect("non-empty");
        let len = tree.rows(top).len();
        self.set_cursor(cur.min(len.saturating_sub(1)));
        Ok(())
    }

    /// Deletes `leaves` on a worker thread while drawing a progress bar; q/Esc/Ctrl-C stops
    /// after the current file. Returns (leaf, deleted) for each leaf attempted, and whether it stopped early.
    fn delete_with_progress(
        &mut self,
        tree: &Tree,
        leaves: &[usize],
        total: u64,
    ) -> Result<(Vec<(usize, bool)>, bool)> {
        let jobs: Vec<(usize, PathBuf)> = leaves
            .iter()
            .map(|&l| (l, tree.nodes[l].path.clone()))
            .collect();
        let freed = Arc::new(AtomicU64::new(0));
        let current = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (freed, current, stop) = (freed.clone(), current.clone(), stop.clone());
            thread::spawn(move || {
                let mut results = Vec::new();
                for (i, (l, path)) in jobs.into_iter().enumerate() {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    current.store(i, Ordering::Relaxed);
                    let ok = remove_counting(&path, &freed, &stop).is_ok();
                    results.push((l, ok));
                }
                results
            })
        };
        let started = Instant::now();
        while !worker.is_finished() {
            let line = progress_line(
                current.load(Ordering::Relaxed) + 1,
                leaves.len(),
                freed.load(Ordering::Relaxed),
                total,
                started.elapsed().as_secs(),
                stop.load(Ordering::Relaxed),
            );
            self.render(tree, Some(&line))?;
            if event::poll(Duration::from_millis(100))? {
                if let Some(k) = next_key()? {
                    let ctrl_c =
                        k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL);
                    if ctrl_c || k.code == KeyCode::Char('q') || k.code == KeyCode::Esc {
                        stop.store(true, Ordering::Relaxed);
                    }
                }
            }
        }
        let stopped = stop.load(Ordering::Relaxed);
        match worker.join() {
            Ok(results) => Ok((results, stopped)),
            Err(_) => Ok((Vec::new(), stopped)),
        }
    }

    fn render(&mut self, tree: &Tree, prompt: Option<&str>) -> Result<()> {
        let (width, _) = term_size();
        let width = width.max(20);
        let (node, cursor) = *self.stack.last().expect("non-empty stack");
        let rows = tree.rows(node);
        let offset = (cursor + 1).saturating_sub(self.view);
        let mut lines = vec![self.crumb(tree, node, width)];
        for i in offset..offset + self.view {
            lines.push(match rows.get(i) {
                Some(&r) => row(tree, node, r, i == cursor, width),
                None => String::new(),
            });
        }
        let more = if rows.len() > self.view {
            format!("{}/{}  ", cursor + 1, rows.len())
        } else {
            String::new()
        };
        lines.push(match prompt {
            Some(p) => p.to_string(),
            None if !self.status.is_empty() => self.status.clone(),
            None => ui::dim(&clip(
                &format!("{more}↑↓ move  ⏎/→ open  ← back  d snap  q quit"),
                width,
            )),
        });
        self.screen.draw(&lines)
    }

    fn crumb(&self, tree: &Tree, node: usize, width: usize) -> String {
        if node == ROOT {
            return ui::bold("thanos check");
        }
        let state = if tree.nodes[node].stale {
            "stale"
        } else {
            "active"
        };
        if Tree::is_state(node) {
            return ui::bold(state);
        }
        let path = ui::show(&tree.nodes[node].path);
        ui::bold(&format!(
            "{state} › {}",
            tail(&path, width.saturating_sub(state.len() + 3))
        ))
    }
}

/// Path shown for `r`: relative to the open folder, or `~/…` at the state level.
fn label_path(tree: &Tree, parent: usize, r: usize) -> String {
    let path = &tree.nodes[r].path;
    if parent == ROOT || Tree::is_state(parent) {
        return ui::show(path);
    }
    match path.strip_prefix(&tree.nodes[parent].path) {
        Ok(rel) => rel.display().to_string(),
        Err(_) => ui::show(path),
    }
}

fn row(tree: &Tree, parent: usize, r: usize, selected: bool, width: usize) -> String {
    let n = &tree.nodes[r];
    let label = if n.stale {
        ui::paint("stale ", Stone::Reality)
    } else {
        ui::paint("active", Stone::Time)
    };
    let marker = if selected {
        ui::paint("▸ ", Stone::Power)
    } else {
        "  ".to_string()
    };
    let size = format!("{:>6}", ui::size(n.bytes));
    let fixed = 2 + 6 + 1 + 6 + 2;
    let text = if Tree::is_state(r) {
        let what = if n.stale { "reclaimable" } else { "kept" };
        format!("{} {what}", ui::count(n.dirs, "item", "items"))
    } else {
        let open = if n.kind.is_none() { " ›" } else { "" };
        let room = width.saturating_sub(fixed + open.len());
        format!("{}{open}", tail(&label_path(tree, parent, r), room))
    };
    let text = if selected { ui::bold(&text) } else { text };
    format!("{marker}{label} {size}  {text}")
}

/// Keeps the end of `s` within `max` chars.
fn tail(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let keep: String = s.chars().skip(n + 1 - max.max(1)).collect();
    format!("…{keep}")
}

pub(crate) fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

const BAR: usize = 24;

/// `snapping 1/2 ████████░░░░ 41%  47G/115G  12s  q stop`
fn progress_line(i: usize, n: usize, freed: u64, total: u64, secs: u64, stopping: bool) -> String {
    let pct = match freed.saturating_mul(100).checked_div(total) {
        Some(p) => p.min(100) as usize,
        None => 100,
    };
    let filled = pct * BAR / 100;
    let bar = format!(
        "{}{}",
        ui::paint(&"█".repeat(filled), Stone::Power),
        ui::dim(&"░".repeat(BAR - filled))
    );
    let tail = if stopping { "stopping…" } else { "q stop" };
    format!(
        "snapping {i}/{n} {bar} {pct:>3}%  {}/{}  {secs}s  {}",
        ui::size(freed.min(total)),
        ui::size(total),
        ui::dim(tail)
    )
}

/// Like `remove_dir_all`, but adds each removed file's on-disk size to `freed` as it goes
/// and stops early once `stop` is set. Returns the first error after trying everything.
fn remove_counting(root: &Path, freed: &AtomicU64, stop: &AtomicBool) -> io::Result<()> {
    let mut first_err: Option<io::Error> = None;
    for entry in walkdir::WalkDir::new(root).contents_first(true) {
        if stop.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"));
        }
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e.into());
                }
                continue;
            }
        };
        let res = if entry.file_type().is_dir() {
            fs::remove_dir(entry.path())
        } else {
            let bytes = match entry.metadata() {
                Ok(m) => m.blocks() * 512,
                Err(_) => 0,
            };
            let r = fs::remove_file(entry.path());
            if r.is_ok() {
                freed.fetch_add(bytes, Ordering::Relaxed);
            }
            r
        };
        if let Err(e) = res {
            if first_err.is_none() {
                first_err = Some(e);
            }
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// (columns, rows); 80x24 if unknown.
pub(crate) fn term_size() -> (usize, usize) {
    match terminal::size() {
        Ok((w, h)) => (w as usize, h as usize),
        Err(_) => (80, 24),
    }
}

pub(crate) fn next_key() -> Result<Option<KeyEvent>> {
    Ok(match event::read()? {
        Event::Key(k) if k.kind == KeyEventKind::Press => Some(k),
        _ => None,
    })
}

/// A fixed-height region under the prompt, redrawn in place. Raw mode while alive.
pub(crate) struct Screen {
    out: Stdout,
    height: usize,
    drawn: bool,
}

impl Screen {
    pub(crate) fn new(height: usize) -> Result<Screen> {
        terminal::enable_raw_mode()?;
        let mut out = io::stdout();
        queue!(out, Hide)?;
        Ok(Screen {
            out,
            height,
            drawn: false,
        })
    }

    fn home(&mut self) -> Result<()> {
        if self.drawn && self.height > 1 {
            queue!(self.out, MoveUp((self.height - 1) as u16))?;
        }
        queue!(self.out, MoveToColumn(0))?;
        Ok(())
    }

    pub(crate) fn draw(&mut self, lines: &[String]) -> Result<()> {
        self.home()?;
        for (i, l) in lines.iter().enumerate() {
            queue!(self.out, Clear(ClearType::CurrentLine))?;
            write!(self.out, "{l}")?;
            if i + 1 < lines.len() {
                write!(self.out, "\r\n")?;
            }
        }
        self.drawn = true;
        self.out.flush()?;
        Ok(())
    }

    pub(crate) fn clear(&mut self) -> Result<()> {
        self.home()?;
        queue!(self.out, Clear(ClearType::FromCursorDown))?;
        self.drawn = false;
        self.out.flush()?;
        Ok(())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = queue!(self.out, Show);
        let _ = self.out.flush();
        let _ = terminal::disable_raw_mode();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::Junk;

    fn co(state: State, junk: &[(&str, u64)]) -> Checkout {
        Checkout {
            state,
            junk: junk
                .iter()
                .map(|(p, b)| Junk {
                    path: PathBuf::from(p),
                    kind: if p.ends_with("target") {
                        JunkKind::Target
                    } else {
                        JunkKind::NodeModules
                    },
                    bytes: *b,
                })
                .collect(),
        }
    }

    fn paths(t: &Tree, n: usize) -> Vec<String> {
        t.rows(n)
            .iter()
            .map(|&r| t.nodes[r].path.display().to_string())
            .collect()
    }

    fn sample() -> Tree {
        Tree::build(&[
            co(
                State::Stale,
                &[("/h/a/wt1/target", 10), ("/h/a/wt1/web/node_modules", 5)],
            ),
            co(State::Stale, &[("/h/a/wt2/target", 30)]),
            co(State::Stale, &[("/h/b/target", 1)]),
            co(State::Active, &[("/h/c/target", 7)]),
        ])
    }

    #[test]
    fn builds_merged_sorted_tree() {
        let t = sample();
        assert_eq!(paths(&t, ROOT), ["stale", "active"]);
        assert_eq!((t.nodes[1].bytes, t.nodes[1].dirs), (46, 4));
        // Everything stale is under /h, so stale opens straight onto /h's branches.
        assert_eq!(paths(&t, 1), ["/h/a", "/h/b/target"]);
        let a = t.rows(1)[0];
        assert_eq!(paths(&t, a), ["/h/a/wt2/target", "/h/a/wt1"]);
        // A lone active dir collapses straight to the leaf.
        assert_eq!(paths(&t, 2), ["/h/c/target"]);
    }

    #[test]
    fn deleting_drops_empty_branches() {
        let mut t = sample();
        let a = t.rows(1)[0];
        let wt1 = t.rows(a)[1];
        let mut l = Vec::new();
        t.leaves(wt1, &mut l);
        assert_eq!(l.len(), 2);
        for x in l {
            t.nodes[x].gone = true;
        }
        t.refresh();
        assert_eq!(paths(&t, a), ["/h/a/wt2/target"]);
        assert_eq!((t.nodes[1].bytes, t.nodes[1].dirs), (31, 2));
    }

    #[test]
    fn empty_state_hidden() {
        let t = Tree::build(&[co(State::Active, &[("/x/target", 1)])]);
        assert_eq!(paths(&t, ROOT), ["active"]);
    }

    #[test]
    fn removes_and_counts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("target");
        fs::create_dir_all(root.join("a/b")).unwrap();
        fs::write(root.join("a/b/f"), vec![1u8; 64 * 1024]).unwrap();
        fs::write(root.join("g"), b"x").unwrap();
        let freed = AtomicU64::new(0);
        remove_counting(&root, &freed, &AtomicBool::new(false)).unwrap();
        assert!(!root.exists());
        assert!(freed.load(Ordering::Relaxed) >= 64 * 1024);

        let tgz = dir.path().join("swc-darwin-arm64-14.2.5.tgz");
        fs::write(&tgz, vec![2u8; 64 * 1024]).unwrap();
        let freed_file = AtomicU64::new(0);
        remove_counting(&tgz, &freed_file, &AtomicBool::new(false)).unwrap();
        assert!(!tgz.exists());
        assert!(freed_file.load(Ordering::Relaxed) >= 64 * 1024);
    }

    #[test]
    fn progress_bar_clamps() {
        let line = progress_line(1, 1, 300, 100, 5, false);
        assert!(line.contains("100%"));
        assert!(progress_line(1, 2, 0, 0, 0, true).contains("stopping"));
    }

    #[test]
    fn tails() {
        assert_eq!(tail("abcdef", 4), "…def");
        assert_eq!(tail("abc", 4), "abc");
    }
}
