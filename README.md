# thanos

*"Perfectly balanced, as all disks should be."*

Dependency and build folders pile up fast: every git worktree gets its own `node_modules` and Cargo `target/`, often gigabytes each. thanos is a macOS launchd tool that deletes them in git checkouts you haven't touched for a few days. Checkouts you're actively working in keep everything.

## Requirements

- macOS
- `git`
- `~/.local/bin` on your `PATH`

## Quick start

```sh
git clone https://github.com/anubhavitis/thanos && cd thanos
./install.sh                                  # installs the `thanos` command
cd ~/code/my-app && thanos add repo at 10:00  # this repo and all its worktrees
thanos add dir ~/code at 22:30                # every git checkout under a folder
thanos setup                                  # enable jobs + permissions walkthrough
thanos status                                 # should be all ✓
thanos check                                  # is cleanup required here?
```

You must watch at least one repo or folder; nothing runs otherwise. To update thanos: `git pull && ./install.sh`.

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

| Command | Does |
|---|---|
| `thanos add repo [path] [at HH:MM]` | Watch a repo and its worktrees, daily at HH:MM (default 10:00). Re-run with `at` to change the time. |
| `thanos add dir [path] [at HH:MM]` | Watch every git checkout under a folder |
| `thanos remove <path>` | Stop watching |
| `thanos list` | Watched repos/folders with time and state |
| `thanos setup` | Enable all jobs, open Full Disk Access settings if needed, then `thanos status` |
| `thanos status` | ✓/✗ per watched path (job enabled, time, last exit) and Full Disk Access |
| `thanos check [path]` | Is cleanup required? Dry run listing stale/active dirs and space reclaimable. Inside a git repo: the repo and its worktrees; otherwise: checkouts under the folder |
| `thanos check --all` | Same, over everything watched |
| `thanos snap [path]` | Clean up now in this terminal: everything, or one watched path |
| `thanos enable` / `thanos disable` | Turn all jobs on / off (config kept) |
| `thanos log [n]` | Last n log lines (default 50) |
| `thanos permissions` | Required permissions and their status |
| `thanos uninstall` | Remove thanos and its jobs (keeps config and log) |

`[path]` defaults to the current directory. Idle threshold: 3 days. Override for a manual run with `THANOS_DAYS=7 thanos snap`.

## Files

| Path | What |
|---|---|
| `~/.local/bin/thanos` | The command |
| `~/.local/share/thanos/` | Scripts the command and the jobs run |
| `~/Library/LaunchAgents/local.thanos.<id>.plist` | One launchd job per watched path |
| `~/.config/thanos/watch` | Watched paths: `kind<TAB>path<TAB>HH:MM` |
| `~/Library/Logs/thanos.log` | Log |

## macOS privacy

launchd jobs can't read `~/Documents`, `~/Desktop`, `~/Downloads` or iCloud folders unless the program running them has Full Disk Access. If anything you watch lives there, grant it to `/bin/bash`:

System Settings → Privacy & Security → Full Disk Access → **+** → ⌘⇧G → `/bin/bash`

`thanos setup` opens that pane for you. `thanos status` verifies access by running a short launchd job under the same rules as the real ones.

Note: this grants Full Disk Access to every bash script launchd runs, not just thanos.

Notifications are sent with `osascript` and appear under **Script Editor**. If you don't see them, enable Script Editor in System Settings → Notifications.
