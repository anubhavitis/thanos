//! Terminal styling. Colour needs a TTY and no NO_COLOR; `~/` paths and wrapping need a TTY,
//! so logs keep full, unwrapped lines.

use std::{
    io::{IsTerminal, Write},
    path::Path,
    sync::OnceLock,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

use indicatif::{ProgressBar, ProgressStyle};
use owo_colors::OwoColorize;

/// Decoration palette.
#[derive(Clone, Copy)]
pub enum Stone {
    Space,
    Mind,
    Reality,
    Power,
    Time,
    Soul,
}

impl Stone {
    pub const ALL: [Stone; 6] = [
        Stone::Space,
        Stone::Mind,
        Stone::Reality,
        Stone::Power,
        Stone::Time,
        Stone::Soul,
    ];

    fn rgb(self) -> (u8, u8, u8) {
        match self {
            Stone::Space => (59, 130, 246),
            Stone::Mind => (250, 204, 21),
            Stone::Reality => (239, 68, 68),
            Stone::Power => (168, 85, 247),
            Stone::Time => (34, 197, 94),
            Stone::Soul => (249, 115, 22),
        }
    }
}

pub fn tty() -> bool {
    static TTY: OnceLock<bool> = OnceLock::new();
    *TTY.get_or_init(|| std::io::stdout().is_terminal())
}

pub fn fancy() -> bool {
    static FANCY: OnceLock<bool> = OnceLock::new();
    *FANCY.get_or_init(|| tty() && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()))
}

/// Path for display: `~/…` on a TTY, full path otherwise.
pub fn show(p: &Path) -> String {
    let s = p.display().to_string();
    if !tty() {
        return s;
    }
    tilde(&s, &crate::config::home().to_string_lossy())
}

fn tilde(s: &str, home: &str) -> String {
    match s.strip_prefix(home.trim_end_matches('/')) {
        Some(rest)
            if !home.is_empty() && home != "/" && (rest.is_empty() || rest.starts_with('/')) =>
        {
            format!("~{rest}")
        }
        _ => s.to_string(),
    }
}

/// Word-wraps plain `text` to the terminal; the first line starts at column `first`,
/// later lines are indented to `indent`. No-op off a TTY.
pub fn wrap(text: &str, first: usize, indent: usize) -> String {
    if !tty() {
        return text.to_string();
    }
    wrap_to(text, term_width(), first, indent)
}

pub fn wrap_to(text: &str, width: usize, first: usize, indent: usize) -> String {
    let mut out = String::new();
    let mut col = first;
    let mut line_start = true;
    for word in text.split(' ').filter(|w| !w.is_empty()) {
        let len = word.chars().count();
        if !line_start && col + 1 + len > width {
            out.push('\n');
            out.push_str(&" ".repeat(indent));
            col = indent;
            line_start = true;
        }
        if !line_start {
            out.push(' ');
            col += 1;
        }
        out.push_str(word);
        col += len;
        line_start = false;
    }
    out
}

/// "1 dir", "2 dirs".
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Bold, coloured section heading.
pub fn heading(text: &str, stone: Stone) -> String {
    if !fancy() {
        return text.to_string();
    }
    let (r, g, b) = stone.rgb();
    text.truecolor(r, g, b).bold().to_string()
}

pub fn paint(text: &str, stone: Stone) -> String {
    if !fancy() {
        return text.to_string();
    }
    let (r, g, b) = stone.rgb();
    text.truecolor(r, g, b).to_string()
}

pub fn dim(text: &str) -> String {
    if fancy() {
        text.dimmed().to_string()
    } else {
        text.to_string()
    }
}

pub fn bold(text: &str) -> String {
    if fancy() {
        text.bold().to_string()
    } else {
        text.to_string()
    }
}

/// Six coloured gems; empty when plain.
pub fn gems() -> String {
    if !fancy() {
        return String::new();
    }
    Stone::ALL.iter().map(|s| paint("◆", *s)).collect()
}

pub fn ok(msg: &str) {
    println!("  {} {}", paint("✓", Stone::Time), wrap(msg, 4, 4));
}

/// A failed check. `fix` is one line, or several lines printed as steps.
pub fn bad(msg: &str, fix: Option<&str>) {
    println!("  {} {}", paint("✗", Stone::Reality), wrap(msg, 4, 4));
    let Some(f) = fix else { return };
    let lines: Vec<&str> = f.lines().collect();
    if let [one] = lines.as_slice() {
        println!("    {} {}", paint("→", Stone::Mind), wrap(one, 6, 6));
    } else {
        for l in lines {
            println!("    {}", wrap(l, 4, 7));
        }
    }
}

/// Gem spinner on stderr; no-op when plain. Cleared on drop.
pub struct Spinner(Option<ProgressBar>);

impl Spinner {
    pub fn start(msg: impl Into<String>) -> Self {
        if !fancy() {
            return Spinner(None);
        }
        let frames: Vec<String> = (0..Stone::ALL.len())
            .map(|lit| {
                Stone::ALL
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        if i == lit {
                            paint("◆", *s)
                        } else {
                            dim("◇")
                        }
                    })
                    .collect()
            })
            .chain(std::iter::once(gems()))
            .collect();
        let ticks: Vec<&str> = frames.iter().map(String::as_str).collect();
        let style = ProgressStyle::with_template("  {spinner} {msg}")
            .expect("static template")
            .tick_strings(&ticks);
        let pb = ProgressBar::new_spinner()
            .with_style(style)
            .with_message(msg.into());
        pb.enable_steady_tick(Duration::from_millis(90));
        Spinner(Some(pb))
    }
}

impl Spinner {
    pub fn set(&self, msg: impl Into<String>) {
        if let Some(pb) = &self.0 {
            pb.set_message(msg.into());
        }
    }
}

/// Progress bar over `len` items on stderr, with a live byte count read from `bytes`;
/// no-op when plain. Cleared on drop.
pub struct Bar(Option<ProgressBar>);

impl Bar {
    pub fn start(len: usize, msg: impl Into<String>, bytes: Arc<AtomicU64>) -> Self {
        if !fancy() {
            return Bar(None);
        }
        let style = ProgressStyle::with_template(
            "  {msg} {bar:24.magenta/white.dim} {pos}/{len} · {bytes_seen}  {elapsed}",
        )
        .expect("static template")
        .with_key(
            "bytes_seen",
            move |_: &indicatif::ProgressState, w: &mut dyn std::fmt::Write| {
                let _ = write!(w, "{}", size(bytes.load(Ordering::Relaxed)));
            },
        )
        .progress_chars("██░");
        let pb = ProgressBar::new(len as u64)
            .with_style(style)
            .with_message(msg.into());
        pb.enable_steady_tick(Duration::from_millis(100));
        Bar(Some(pb))
    }

    pub fn inc(&self) {
        if let Some(pb) = &self.0 {
            pb.inc(1);
        }
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        if let Some(pb) = &self.0 {
            pb.finish_and_clear();
        }
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        if let Some(pb) = &self.0 {
            pb.finish_and_clear();
        }
    }
}

/// Crumbles `text` into dust on the current line, then clears it. No-op when plain.
pub fn dust(text: &str) {
    if !fancy() {
        return;
    }
    let max = term_width().saturating_sub(3);
    let chars: Vec<char> = text.chars().take(max).collect();
    let n = chars.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| (i as u64).wrapping_mul(2_654_435_761) % 1_013);
    let mut stage = vec![0u8; n];
    const FRAMES: usize = 10;
    let mut out = std::io::stdout();
    for f in 1..=FRAMES {
        let reach = (n * f / (FRAMES - 2)).min(n);
        for &i in &order[..reach] {
            stage[i] = (stage[i] + 1).min(3);
        }
        let line: String = chars
            .iter()
            .zip(&stage)
            .map(|(c, s)| match s {
                0 => *c,
                1 => '░',
                2 => '·',
                _ => ' ',
            })
            .collect();
        let _ = write!(out, "\r\x1b[2K  {}", paint(&line, Stone::Power));
        let _ = out.flush();
        thread::sleep(Duration::from_millis(16));
    }
    let _ = write!(out, "\r\x1b[2K");
    let _ = out.flush();
}

fn term_width() -> usize {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    // SAFETY: TIOCGWINSZ writes a winsize into the provided pointer.
    let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0;
    if ok && ws.ws_col > 0 {
        ws.ws_col as usize
    } else {
        80
    }
}

/// `du`-style size: whole GiB at ≥1 GiB, else whole MiB.
pub fn size(bytes: u64) -> String {
    let kb = bytes / 1024;
    if kb >= 1_048_576 {
        format!("{}G", kb / 1_048_576)
    } else {
        format!("{}M", kb / 1024)
    }
}

/// Bytes rounded to the nearest MB, or GB from 1 GB up.
pub fn rounded(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * MB;
    if bytes >= GB {
        format!("{} GB", (bytes + GB / 2) / GB)
    } else {
        let mb = (bytes + MB / 2) / MB;
        if mb == 0 && bytes > 0 {
            "1 MB".to_string()
        } else {
            format!("{mb} MB")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{rounded, size, tilde, wrap_to};

    #[test]
    fn rounds_to_nearest() {
        const MB: u64 = 1024 * 1024;
        assert_eq!(rounded(4 * MB + MB / 2), "5 MB");
        assert_eq!(rounded(4 * MB + MB / 3), "4 MB");
        assert_eq!(rounded(1000), "1 MB");
        assert_eq!(rounded(1536 * MB), "2 GB");
        assert_eq!(rounded(1100 * MB), "1 GB");
    }

    #[test]
    fn tildes() {
        assert_eq!(tilde("/Users/a/x", "/Users/a"), "~/x");
        assert_eq!(tilde("/Users/a", "/Users/a/"), "~");
        assert_eq!(tilde("/Users/ab/x", "/Users/a"), "/Users/ab/x");
        assert_eq!(tilde("/x", "/"), "/x");
    }

    #[test]
    fn wraps() {
        assert_eq!(wrap_to("aa bb cc", 7, 0, 2), "aa bb\n  cc");
        assert_eq!(wrap_to("aa bb", 80, 4, 4), "aa bb");
        assert_eq!(wrap_to("longword x", 4, 2, 2), "longword\n  x");
    }

    #[test]
    fn sizes() {
        assert_eq!(size(5 * 1024 * 1024), "5M");
        assert_eq!(size(3 * 1024 * 1024 * 1024 + 1), "3G");
    }
}
