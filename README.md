# thanos

*"Perfectly balanced, as all disks should be."*

Every git worktree of a Rust repo gets its own Cargo `target/`, often 10–100 GB each. thanos is a daily macOS launchd job that deletes `target/` in worktrees that haven't been built recently. Worktrees you are actively using keep their build cache.

## Requirements

- macOS
- [`just`](https://github.com/casey/just) (`brew install just`)
- `git`

## Quick start

```sh
git clone https://github.com/anubhavitis/thanos && cd thanos
just add ~/code/my-rust-repo     # repeat for each repo
just setup                       # install + permissions walkthrough
just status                      # should be all ✓
just check                       # is cleanup required?
```

## What it does

Every day at the configured time (default 10:00 local) (or when the Mac wakes, if it was asleep), for each repo in `~/.config/thanos/repos`:

1. `git worktree prune`
2. For each worktree, delete `target/` if nothing in it changed in the last 3 days
3. Log what was deleted and free disk before → after
4. If anything was deleted, show a macOS notification: "Freed N GB — Deleted X stale target/ dirs"

Only paths ending in `/target` inside a worktree are ever removed. Source files and branches are never touched.

## Commands

| Command | Does |
|---|---|
| `just setup` | Install, open Full Disk Access settings if needed, then `just status` |
| `just status` | ✓/✗: job installed and active, schedule, last exit, repos, permissions live |
| `just check` | Is cleanup required? Dry run listing stale/active `target/` dirs and GB reclaimable |
| `just permissions` | List required permissions and current status |
| `just add <path>` / `just repos` | Add a repo / list watched repos |
| `just sizes` | `target/` sizes across all watched worktrees |
| `just enable` / `just disable` | Turn the daily job on / off (files and config kept) |
| `just schedule HH:MM` | Set the daily run time (24h, local) |
| `just run` | Trigger the scheduled job now |
| `just run-local` | Run the cleanup in your terminal |
| `just log` | Last 50 log lines |
| `just install` / `just uninstall` | Install and enable / remove the job |

## Configuration

| Setting | Default | How |
|---|---|---|
| Schedule | 10:00 local | `just schedule 09:30` (saved in `~/.config/thanos/config`) |
| Staleness | 3 days | `THANOS_DAYS=7 just run-local` (scheduled job uses 3) |
| Repos | none | `~/.config/thanos/repos`, one path per line |

## Files

| Path | What |
|---|---|
| `~/.local/bin/thanos` | Installed script |
| `~/Library/LaunchAgents/local.thanos.clean-stale-targets.plist` | launchd job |
| `~/.config/thanos/repos` | Watched repos |
| `~/.config/thanos/config` | Run time (`TIME=HH:MM`) |
| `~/Library/Logs/thanos.log` | Log |

## macOS privacy

launchd jobs can't read `~/Documents`, `~/Desktop`, `~/Downloads` or iCloud folders unless the program running them has Full Disk Access. If any watched repo or worktree lives there, grant it to `/bin/bash`:

System Settings → Privacy & Security → Full Disk Access → **+** → ⌘⇧G → `/bin/bash`

`just setup` opens that pane for you. `just status` verifies access by running a short launchd job under the same rules as the real one.

Note: this grants Full Disk Access to every bash script launchd runs, not just thanos.

Notifications are sent with `osascript` and appear under **Script Editor**. If you don't see them, enable Script Editor in System Settings → Notifications.
