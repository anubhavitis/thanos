<img src="assets/logo.svg" width="96" alt="thanos logo">

# thanos

*"Perfectly balanced, as all disks should be."*

Every git worktree of a Rust repo gets its own Cargo `target/`, often 10–100 GB each. thanos is a daily macOS launchd job that deletes `target/` in worktrees that haven't been built recently. Worktrees you are actively using keep their build cache.

## Requirements

- macOS
- `git`
- `~/.local/bin` on your `PATH`
- Optional: `brew install terminal-notifier` to show the logo in notifications

## Quick start

```sh
git clone https://github.com/anubhavitis/thanos && cd thanos
./install.sh                     # installs the `thanos` command
thanos add ~/code/my-rust-repo   # repeat for each repo
thanos setup                     # enable daily job + permissions walkthrough
thanos status                    # should be all ✓
thanos check                     # is cleanup required?
```

To update: `git pull && ./install.sh`.

## What it does

Every day at the configured time (default 10:00 local; if the Mac was asleep, on wake), for each watched repo:

1. `git worktree prune`
2. For each worktree, delete `target/` if nothing in it changed in the last 3 days
3. Log what was deleted and free disk before → after
4. If anything was deleted, show a macOS notification with the logo: "Freed N GB · Snapped X stale target/ dirs"

Only paths ending in `/target` inside a worktree are ever removed. Source files and branches are never touched.

## Commands

| Command | Does |
|---|---|
| `thanos setup` | Enable the daily job, open Full Disk Access and Notifications settings if needed, then `thanos status` |
| `thanos status` | ✓/✗: job enabled, schedule, last exit, repos, notifications and Full Disk Access live |
| `thanos check` | Is cleanup required? Dry run listing stale/active `target/` dirs and GB reclaimable |
| `thanos snap` | Clean up now, in this terminal |
| `thanos enable` / `thanos disable` | Turn the daily job on / off (config kept) |
| `thanos schedule HH:MM` | Set the daily run time (24h, local) |
| `thanos add <path>` / `thanos repos` | Watch a repo / list watched repos |
| `thanos log [n]` | Last n log lines (default 50) |
| `thanos permissions` | List required permissions and their status |
| `thanos uninstall` | Disable and remove thanos (keeps config and log) |

## Configuration

| Setting | Default | How |
|---|---|---|
| Schedule | 10:00 local | `thanos schedule 09:30` |
| Staleness | 3 days | `THANOS_DAYS=7 thanos snap` (scheduled job uses 3) |
| Repos | none | `thanos add <path>` |

## Files

| Path | What |
|---|---|
| `~/.local/bin/thanos` | The command |
| `~/.local/share/thanos/` | Scripts the command and the daily job run |
| `~/Library/LaunchAgents/local.thanos.clean-stale-targets.plist` | launchd job |
| `~/.config/thanos/repos` | Watched repos |
| `~/.config/thanos/config` | Run time (`TIME=HH:MM`) |
| `~/Library/Logs/thanos.log` | Log |

## macOS privacy

launchd jobs can't read `~/Documents`, `~/Desktop`, `~/Downloads` or iCloud folders unless the program running them has Full Disk Access. If any watched repo or worktree lives there, grant it to `/bin/bash`:

System Settings → Privacy & Security → Full Disk Access → **+** → ⌘⇧G → `/bin/bash`

`thanos setup` opens that pane for you. `thanos status` verifies access by running a short launchd job under the same rules as the real one.

Note: this grants Full Disk Access to every bash script launchd runs, not just thanos.

Notifications go through `terminal-notifier` with the logo attached as an image. macOS doesn't let a command-line tool change the notification's app icon, so the logo appears inside the notification. Without `terminal-notifier`, thanos falls back to `osascript`: no logo, and the notification appears under **Script Editor**. Allow whichever one you use in System Settings → Notifications.
