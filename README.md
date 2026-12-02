# thanos

*"Perfectly balanced, as all disks should be."*

Dependency and build folders pile up fast: every git worktree gets its own `node_modules` and Cargo `target/`, often gigabytes each. thanos is a macOS launchd tool that deletes them in git checkouts you haven't touched for a few days. Checkouts you're actively working in keep everything.

## Requirements

- macOS on Apple Silicon
- `git` (`/usr/bin/git`, from the Xcode Command Line Tools)
- Homebrew

## Install

1. **Prerequisites** (skip what you already have):
   ```sh
   xcode-select --install   # provides /usr/bin/git
   ```
   Homebrew: see [brew.sh](https://brew.sh).

2. **Install thanos** from its tap:
   ```sh
   brew install anubhavitis/thanos/thanos
   ```
   This adds the `anubhavitis/thanos` tap and installs a prebuilt Apple Silicon binary.

3. **Check it works:**
   ```sh
   thanos --version
   ```

4. **Watch something and turn on the daily jobs:**
   ```sh
   thanos add repo ~/code/my-app     # or: thanos add dir ~/code
   thanos setup
   ```
   If a watched path is under `~/Documents`, `~/Desktop`, `~/Downloads` or iCloud, `thanos setup` opens Full Disk Access settings; add `/bin/bash` there (see [macOS privacy](#macos-privacy)), then run `thanos status`.

### Upgrade

```sh
brew update && brew upgrade thanos
```

Jobs keep working across upgrades: they run Homebrew's stable `bin/thanos` link.

### Uninstall

```sh
thanos uninstall          # removes the daily jobs (keeps config and log)
brew uninstall thanos
brew untap anubhavitis/thanos
```

## Quick start

```sh
cd ~/code/my-app && thanos add repo at 10:00  # this repo and all its worktrees
thanos add dir ~/code at 22:30                # every git checkout under a folder
thanos setup                                  # enable jobs + permissions walkthrough
thanos status                                 # should be all ✓
thanos check                                  # browse what's stale here; d to snap
```

You must watch at least one repo or folder; nothing runs otherwise.

Coming from the old bash version (`./install.sh`)? `brew install`, then `thanos setup`: it keeps `~/.config/thanos/watch`, repoints every job at the new binary and removes `~/.local/share/thanos` and `~/.local/bin/thanos`.

## What it does

Each watched repo or folder gets its own daily job at its own time (local; if the Mac was asleep, the job runs on wake). For every git checkout it covers:

1. **Is it idle?** No git activity (commits, checkouts, staging) and no file changed for 3 days. If not idle, nothing is touched.
2. **If idle, delete:**
   - every `node_modules` (including nested ones in monorepos)
   - every `target/` that sits next to a `Cargo.toml`
3. Log what was deleted and free disk before → after.
4. If anything was deleted, show a macOS notification: "Freed N GB · Snapped X dirs".

What's covered:

| Watch | Covers |
|---|---|
| `repo <path>` | The repo and all its git worktrees, wherever they live |
| `dir <path>` | Every git checkout found under the folder (up to 8 levels deep) |

Never touched: non-git folders, source files, branches, `target/` folders that aren't Rust builds. A worktree nested inside another checkout is judged on its own activity.

## Commands

`thanos` with no arguments shows the same groups. `thanos <command> --help` gives details.

| Group | Command | Does |
|---|---|---|
| Watch | `thanos add repo [path] [at HH:MM]` | Watch a repo and its worktrees, daily at HH:MM (default 10:00). Re-run with `at` to change the time. |
| | `thanos add dir [path] [at HH:MM]` | Watch every git checkout under a folder |
| | `thanos remove <path>` | Stop watching |
| | `thanos list` | Watched repos/folders with time and state |
| Clean | `thanos check [path]` | Is cleanup needed? In a terminal, opens the browser below; piped or with `--list`, prints a flat stale/active list. Inside a git repo: the repo and its worktrees; otherwise: checkouts under the folder |
| | `thanos check --all` | Same, over everything watched |
| | `thanos snap [path]` | Clean up now in this terminal: everything, or one watched path |
| Jobs | `thanos setup` | Enable all jobs, open Full Disk Access settings if needed, then `thanos status` |
| | `thanos status` | Install, Watching and Permissions sections: ✓/✗ per watched path (job enabled, time, last exit) and Full Disk Access, with a fix under each ✗ |
| | `thanos enable` / `thanos disable` | Turn all jobs on / off (config kept) |
| Info | `thanos log [n]` | Last n log lines (default 50) |
| | `thanos permissions` | Required permissions and their status |
| | `thanos uninstall` | Remove all jobs (keeps config and log), then `brew uninstall thanos` |

`[path]` defaults to the current directory. Idle threshold: 3 days. Override for a manual run with `THANOS_DAYS=7 thanos snap`.

### Browsing with `check`

In a terminal, `thanos check` opens an inline browser under your prompt:

```
thanos check
▸ stale     42G  38 dirs reclaimable
  active   101G  16 dirs kept
↑↓ move  ⏎/→ open  ← back  d snap  q quit
```

- Enter on `stale` or `active` lists folders by size, biggest first; keep going down to each `target/` and `node_modules`. Inside a folder, paths are relative to it.
- `d` snaps the selected stale row (one dir, or everything stale under a folder) after a `y/N` confirm. Active rows can't be snapped.
- Snapping shows a progress bar (`████░░░░ 41%  47G/115G  12s`); `q` stops it after the current file.
- On quit, the usual stale/active summary is printed, plus what was snapped.

### Terminal output

In a terminal:

- scanning shows a found-checkouts count, then a progress bar with the size weighed so far
- `snap` crumbles deleted paths to dust
- paths under your home folder show as `~/…`
- long lines wrap to the terminal width, indented under their text

With `NO_COLOR` set, output is uncoloured but still uses `~/` paths and wrapping. When output isn't a terminal (jobs, pipes, the log), it's plain text with full paths and no wrapping.

## Files

| Path | What |
|---|---|
| `$(brew --prefix)/bin/thanos` | The command (a single binary) |
| `~/Library/LaunchAgents/local.thanos.<id>.plist` | One launchd job per watched path |
| `~/.config/thanos/watch` | Watched paths: `kind<TAB>path<TAB>HH:MM` |
| `~/Library/Logs/thanos.log` | Log |

## macOS privacy

launchd jobs can't read `~/Documents`, `~/Desktop`, `~/Downloads` or iCloud folders unless the program running them has Full Disk Access. Each job runs `thanos` through `/bin/bash`, so a grant to `/bin/bash` survives `brew upgrade`. If anything you watch lives there, grant it:

1. Open System Settings → Privacy & Security → Full Disk Access
2. Click **+**, press ⌘⇧G, type `/bin/bash`, press Enter, then Open
3. Turn `/bin/bash` on, then run `thanos status`

`thanos setup` opens that pane for you. `thanos status` verifies access by running a short launchd job under the same rules as the real ones.

Note: this grants Full Disk Access to every bash script launchd runs, not just thanos.

Notifications are sent with `osascript` and appear under **Script Editor**. If you don't see them, enable Script Editor in System Settings → Notifications.

## Development

```sh
cargo test
cargo clippy --all-targets -- -D warnings
THANOS_CFG_DIR=/tmp/thanos-cfg cargo run -- check   # never test against your real config
```

Releasing: bump `version` in `Cargo.toml`, push a `vX.Y.Z` tag. CI builds the Apple Silicon binary, attaches it to a GitHub release and, if the `HOMEBREW_TAP_TOKEN` secret is set, updates `Formula/thanos.rb` in `anubhavitis/homebrew-thanos` from `packaging/thanos.rb`.
