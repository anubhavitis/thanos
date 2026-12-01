//! Terminal styling. Everything degrades to plain text when stdout isn't a TTY or NO_COLOR is set.

use std::{
    io::{IsTerminal, Write},
    sync::OnceLock,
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

pub fn fancy() -> bool {
    static FANCY: OnceLock<bool> = OnceLock::new();
    *FANCY.get_or_init(|| {
        std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
    })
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
    println!("  {} {msg}", paint("✓", Stone::Time));
}

pub fn bad(msg: &str, fix: Option<&str>) {
    println!("  {} {msg}", paint("✗", Stone::Reality));
    if let Some(f) = fix {
        println!("      → {f}");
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

#[cfg(test)]
mod tests {
    use super::size;

    #[test]
    fn sizes() {
        assert_eq!(size(5 * 1024 * 1024), "5M");
        assert_eq!(size(3 * 1024 * 1024 * 1024 + 1), "3G");
    }
}
