label := "local.janitor.clean-stale-targets"
plist := env_var("HOME") / "Library/LaunchAgents" / label + ".plist"
conf := env_var("HOME") / ".config/janitor/repos"
log := env_var("HOME") / "Library/Logs/janitor.log"

default:
    @just --list

# Install, open Full Disk Access settings if needed, then verify
setup:
    ./install.sh
    @[ -s "{{conf}}" ] && grep -qv '^\s*#' "{{conf}}" || echo "No repos yet: run 'just add <path>' then 'just check'"
    @./doctor.sh fda-ok || { echo "Opening Full Disk Access: click +, press ⌘⇧G, enter /bin/bash, enable it, then run 'just check'"; open "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"; }
    @./doctor.sh check || true

# Install script + launchd job only (HOUR=10 MINUTE=0 by default)
install:
    ./install.sh

# Verify install, schedule, repos and permissions
check:
    @./doctor.sh check

# List permissions janitor needs and their status
permissions:
    @./doctor.sh permissions

# Unload launchd job and remove installed files
uninstall:
    -launchctl bootout gui/$(id -u)/{{label}}
    rm -f "{{plist}}" "$HOME/.local/bin/janitor-clean-targets"

# Trigger the launchd job now
run:
    launchctl kickstart gui/$(id -u)/{{label}}

# Run the script directly in this shell
run-local:
    ./clean-stale-targets.sh

# Show launchd job state and schedule
status:
    launchctl print gui/$(id -u)/{{label}} | grep -E 'state|Hour|Minute|last exit'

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
