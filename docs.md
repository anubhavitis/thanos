# thanos docs

## How it works

Each watched repo or folder gets its own daily launchd job at its own time (local; if the Mac was asleep, the job runs on wake). For every git checkout it covers:

1. **Is it idle?** No git activity (commits, checkouts, staging) and no file changed for 3 days. If not idle, nothing is touched.
2. **If idle, delete** every `node_modules` (including nested ones), every `target/` next to a `Cargo.toml`, and every `.next` next to a `package.json`.
3. **Outdated `next-darwin` packages:** In `~/Library/Caches/next-swc`, keep the newest version of each `next-darwin` / `swc-darwin` package family and delete older versions.
4. Log each deleted item and the total.
5. If anything was deleted, show a notification: "Deleted N GB".

| Watch | Covers |
|---|---|
| `repo <path>` | The repo and all its git worktrees, wherever they live |
| `dir <path>` | Every git checkout under the folder (up to 8 levels deep) |

Never touched: non-git folders, source files, branches, `target/` folders that aren't Rust builds, `.next` folders without a sibling `package.json`, and the newest version of each `next-darwin` package. A worktree nested inside another checkout is judged on its own activity.

## Commands

`[path]` defaults to the current directory. `thanos <command> --help` gives details.

| Command | Does |
|---|---|
| `thanos add repo [path] [at HH:MM]` | Watch a repo and its worktrees, daily at HH:MM (default 10:00). Re-run with `at` to change the time |
| `thanos add dir [path] [at HH:MM]` | Watch every git checkout under a folder |
| `thanos remove <path>` | Stop watching |
| `thanos list` | Watched repos/folders with time and state |
| `thanos check [path]` | Is cleanup needed? Opens the browser below; piped or with `--list`, prints a flat list. Inside a repo: the repo and its worktrees; otherwise: checkouts under the folder |
| `thanos check --all` | Same, over everything watched |
| `thanos snap [path]` | Clean up now: everything watched, or one watched path |
| `thanos setup` | Enable all jobs, open Full Disk Access settings if needed, then `thanos status` |
| `thanos status` | ✓/✗ per watched path (job enabled, time, last exit) and Full Disk Access, with a fix under each ✗ |
| `thanos enable` / `disable` | Turn all jobs on / off (config kept) |
| `thanos log [n]` | Last n log lines (default 50) |
| `thanos permissions` | Each permission with granted/pending status; `g` grants the selected one |
| `thanos uninstall` | Remove all jobs, config, log, the brew package and tap |

Idle threshold: 3 days. Override for a manual run: `THANOS_DAYS=7 thanos snap`.

### `check` browser

```
thanos check
▸ stale     42G  38 items reclaimable
  active   101G  16 items kept
↑↓ move  ⏎/→ open  ← back  d snap  q quit
```

- Enter drills into folders (biggest first), down to each `target/`, `node_modules`, `.next`, and outdated `next-darwin` package.
- `d` snaps the selected stale row after a `y/N` confirm. Active rows can't be snapped.
- `q` during a snap stops after the current file.

### `permissions` screen

```
thanos permissions
▸ ✓ Full Disk Access: /bin/bash    granted
  ✓ Write ~/Library/LaunchAgents   granted
  ? Notifications: Script Editor   unknown
↑↓ move  g grant  r recheck  q quit
```

- `g` on Full Disk Access opens System Settings with the steps; press `r` when done.
- `g` on Notifications sends a test notification and asks if it appeared (macOS doesn't let a CLI read this setting).

## Full Disk Access

launchd jobs can't read `~/Documents`, `~/Desktop`, `~/Downloads` or iCloud unless the program running them has Full Disk Access. Jobs run `thanos` through `/bin/bash`, so a grant to `/bin/bash` survives `brew upgrade`:

1. System Settings → Privacy & Security → Full Disk Access
2. Click **+**, press ⌘⇧G, type `/bin/bash`, Enter, Open
3. Turn `/bin/bash` on, then run `thanos status`

This grants Full Disk Access to every bash script launchd runs, not just thanos.

Notifications appear under **Script Editor**; enable it in System Settings → Notifications if you see none.

## Files

| Path | What |
|---|---|
| `$(brew --prefix)/bin/thanos` | The command |
| `~/Library/LaunchAgents/local.thanos.<id>.plist` | One launchd job per watched path |
| `~/.config/thanos/watch` | Watched paths: `kind<TAB>path<TAB>HH:MM` |
| `~/Library/Logs/thanos.log` | Log |

Output is coloured in a terminal; set `NO_COLOR` to turn colour off. Jobs, pipes and the log get plain text with full paths.

## Upgrade

```sh
brew update && brew upgrade thanos
```

Jobs keep working: they run Homebrew's stable `bin/thanos` link.

Coming from the old bash version? `brew install`, then `thanos setup`: it keeps your watch list, repoints jobs and removes `~/.local/share/thanos` and `~/.local/bin/thanos`.

## Development

```sh
cargo test
cargo clippy --all-targets -- -D warnings
THANOS_CFG_DIR=/tmp/thanos-cfg cargo run -- check   # never test against your real config
```

Release: bump `version` in `Cargo.toml`, push a `vX.Y.Z` tag. CI builds the Apple Silicon binary and attaches it to a GitHub release; if `HOMEBREW_TAP_TOKEN` is set it also updates `Formula/thanos.rb` in `anubhavitis/homebrew-thanos`.
