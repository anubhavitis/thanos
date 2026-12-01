# janitor

Daily macOS launchd job that deletes Cargo `target/` dirs in git worktrees that haven't been built in N days.

## Install

```sh
just setup                          # daily at 10:00 local time
echo ~/code/my-repo >> ~/.config/janitor/repos
```

- `HOUR` / `MINUTE` env vars override the schedule at install time.
- `JANITOR_DAYS` (default 3): staleness threshold.
- Log: `~/Library/Logs/janitor.log`
- `just setup` installs and walks through permissions; `just check` verifies everything; `just permissions` lists what is needed.
- `just` lists all commands.

## macOS privacy

If your repos live under `~/Documents`, `~/Desktop` or `~/Downloads`, give `/bin/bash` Full Disk Access
(System Settings → Privacy & Security → Full Disk Access), or the job can't read them.
