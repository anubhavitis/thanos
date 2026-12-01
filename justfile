label := "local.janitor.clean-stale-targets"
plist := env_var("HOME") / "Library/LaunchAgents" / label + ".plist"
conf := env_var("HOME") / ".config/janitor/repos"
log := env_var("HOME") / "Library/Logs/janitor.log"

default:
    @just --list

# Install, open Full Disk Access settings if needed, then verify
setup:
    ./install.sh
    @[ -s "{{conf}}" ] && grep -qv '^\s*#' "{{conf}}" || echo "No repos yet: run 'just add <path>' then 'just status'"
    @./doctor.sh fda-ok || { echo "Opening Full Disk Access: click +, press ⌘⇧G, enter /bin/bash, enable it, then run 'just status'"; open "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"; }
    @./doctor.sh status || true

# Install script + launchd job and enable it (no permission walkthrough)
install:
    ./install.sh

# Enable the daily job
enable:
    @./install.sh

# Disable the daily job (keeps files and config)
disable:
    @launchctl bootout gui/$(id -u)/{{label}} 2>/dev/null && echo "disabled" || echo "already disabled"

# Set daily run time, e.g. just schedule 09:30 (24h, local time)
schedule time:
    @TIME={{time}} ./install.sh --keep-state

# Is cleanup required? Lists stale/active target/ dirs (dry run)
check:
    @./clean-stale-targets.sh --dry-run

# Is the job installed and active, and are all permissions live?
status:
    @./doctor.sh status

# List permissions janitor needs and their status
permissions:
    @./doctor.sh permissions

# Disable the job and remove installed files
uninstall:
    -launchctl bootout gui/$(id -u)/{{label}}
    rm -f "{{plist}}" "$HOME/.local/bin/janitor-clean-targets"

# Trigger the launchd job now
run:
    launchctl kickstart gui/$(id -u)/{{label}}

# Run the script directly in this shell
run-local:
    ./clean-stale-targets.sh

# Tail the log
log:
    tail -n 50 "{{log}}"

# List watched repos
repos:
    @grep -v '^\s*#' "{{conf}}"

# Add a repo to the watch list
add path:
    @mkdir -p "$(dirname "{{conf}}")"
    @echo "$(cd "{{path}}" && pwd)" >> "{{conf}}"
    @just repos

# Show target/ sizes across worktrees of watched repos
sizes:
    #!/bin/bash
    grep -v '^\s*#' "{{conf}}" | while IFS= read -r r; do
      [ -n "$r" ] && git -C "$r" worktree list --porcelain | awk '/^worktree /{print substr($0,10)}'
    done | while IFS= read -r w; do
      [ -d "$w/target" ] && du -sh "$w/target"
    done | sort -rh
