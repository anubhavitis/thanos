#!/bin/bash
# Internal helper for `thanos`. Usage: doctor.sh status | permissions | fda-ok
set -u
LABEL=local.thanos.clean-stale-targets
SHARE="$HOME/.local/share/thanos"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
CONF="$HOME/.config/thanos/repos"
CFG="$HOME/.config/thanos/config"
FDA_PANE="x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"
fails=0

ok()   { printf '  \033[32m✓\033[0m %s\n' "$1"; }
bad()  { printf '  \033[31m✗\033[0m %s\n' "$1"; [ -n "${2:-}" ] && printf '      → %s\n' "$2"; fails=$((fails+1)); }

repos() { [ -f "$CONF" ] && grep -v '^\s*#' "$CONF" | sed "s#^~#$HOME#" | grep -v '^\s*$'; }

# Paths the job touches: each repo plus all its worktrees.
paths() {
  repos | while IFS= read -r r; do
    echo "$r"
    git -C "$r" worktree list --porcelain 2>/dev/null | awk '/^worktree /{print substr($0,10)}'
  done | sort -u
}

# Runs ls on every path as a one-off launchd job (same TCC context as the real job).
# Prints unreadable paths; empty output = all readable.
probe() {
  local dir; dir=$(mktemp -d)
  paths > "$dir/paths"
  cat > "$dir/probe.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$LABEL.probe</string>
  <key>ProgramArguments</key><array><string>/bin/bash</string><string>-c</string>
  <string>while IFS= read -r p; do ls "\$p" &gt;/dev/null 2&gt;&amp;1 || echo "\$p"; done &lt; "$dir/paths" &gt; "$dir/out"; touch "$dir/done"</string></array>
  <key>RunAtLoad</key><true/>
</dict></plist>
P
  launchctl bootout "gui/$(id -u)/$LABEL.probe" 2>/dev/null
  launchctl bootstrap "gui/$(id -u)" "$dir/probe.plist" 2>/dev/null
  for _ in $(seq 1 50); do [ -f "$dir/done" ] && break; sleep 0.2; done
  launchctl bootout "gui/$(id -u)/$LABEL.probe" 2>/dev/null
  if [ -f "$dir/done" ]; then cat "$dir/out"; else echo "__timeout__"; fi
  rm -rf "$dir"
}

fda_check() {
  if [ -z "$(repos)" ]; then bad "Full Disk Access: no repos to test" "thanos add <path>"; return; fi
  local denied; denied=$(probe)
  if [ -z "$denied" ]; then ok "Full Disk Access (/bin/bash): background job can read all $(paths | wc -l | tr -d ' ') repo/worktree paths"
  elif [ "$denied" = "__timeout__" ]; then bad "Full Disk Access: probe job timed out"
  else bad "Full Disk Access (/bin/bash): background job blocked on $(echo "$denied" | wc -l | tr -d ' ') path(s), e.g. $(echo "$denied" | head -1)" \
         "System Settings → Privacy & Security → Full Disk Access → + → ⌘⇧G /bin/bash  (thanos setup opens it)"
  fi
}

notifier() { for p in /opt/homebrew/bin/terminal-notifier /usr/local/bin/terminal-notifier; do [ -x "$p" ] && { echo "$p"; return; }; done; }

# Posts a probe notification and removes it at once; the exit code shows whether notifications are allowed.
notify_ok() {
  local tn; tn=$(notifier); [ -n "$tn" ] || return 2
  (cd "$HOME" && "$tn" -title thanos -message "notification check" -group thanos-probe >/dev/null 2>&1) || return 1
  (cd "$HOME" && "$tn" -remove thanos-probe >/dev/null 2>&1) || true
}

notify_check() {
  notify_ok; case $? in
    0) ok "notifications allowed: terminal-notifier (with logo)" ;;
    1) bad "notifications blocked for terminal-notifier" "System Settings → Notifications → terminal-notifier → Allow Notifications  (thanos setup opens it)" ;;
    2) bad "terminal-notifier missing: plain osascript notifications, no logo" "brew install terminal-notifier" ;;
  esac
}

status() {
  echo "Install"
  command -v thanos >/dev/null && ok "thanos on PATH: $(command -v thanos) (version $(cat "$SHARE/VERSION" 2>/dev/null || echo unknown))" \
    || bad "thanos not on PATH" "add ~/.local/bin to PATH"
  [ -f "$PLIST" ] && ok "launchd plist: $PLIST" || bad "launchd plist missing" "thanos enable"

  echo "Schedule"
  local info; info=$(launchctl print "gui/$(id -u)/$LABEL" 2>/dev/null)
  if [ -n "$info" ]; then
    local h m e
    h=$(echo "$info" | awk '/"Hour"/{print $3}'); m=$(echo "$info" | awk '/"Minute"/{print $3}')
    e=$(echo "$info" | awk -F'= ' '/last exit code/{print $2}')
    local loaded_t want_t
    loaded_t=$(printf '%02d:%02d' "$h" "$m")
    want_t=$(sed -n 's/^TIME=//p' "$CFG" 2>/dev/null | tail -1)
    ok "job enabled: daily $loaded_t $(date +%Z)"
    [ -z "$want_t" ] || [ "$want_t" = "$loaded_t" ] || bad "config says $want_t but job runs at $loaded_t" "thanos schedule $want_t"
    case "$e" in 0|"(never exited)") ok "last exit: $e" ;; *) bad "last exit: $e" "thanos log" ;; esac
  else bad "job disabled" "thanos enable"; fi

  echo "Repos"
  if [ -n "$(repos)" ]; then
    repos | while IFS= read -r r; do
      git -C "$r" rev-parse --git-dir >/dev/null 2>&1 && ok "$r" || bad "not a git repo: $r" "edit $CONF"
    done
  else bad "no repos in $CONF" "thanos add <path>"; fi

  echo "Notifications"
  notify_check

  echo "Permissions"
  fda_check

  echo
  [ "$fails" -eq 0 ] && echo "All good." || { echo "$fails problem(s)."; exit 1; }
}

permissions() {
  echo "Permissions thanos needs:"
  echo
  printf '  %-36s %s\n' "Full Disk Access: /bin/bash" "only if a repo/worktree is under ~/Documents, ~/Desktop, ~/Downloads or iCloud;"
  printf '  %-36s %s\n' "" "launchd jobs can't read those folders without it. Grant: thanos setup"
  printf '  %-36s %s\n' "Write ~/Library/LaunchAgents" "user-owned, no prompt; holds the job plist"
  printf '  %-36s %s\n' "Write ~/.local/bin, ~/.local/share" "user-owned, no prompt; thanos command and scripts"
  printf '  %-36s %s\n' "Write ~/.config/thanos" "user-owned, no prompt; repo list and run time"
  printf '  %-36s %s\n' "Write ~/Library/Logs/thanos.log" "user-owned, no prompt; job log"
  printf '  %-36s %s\n' "Notifications: terminal-notifier" "System Settings → Notifications → terminal-notifier. Grant: thanos setup"
  printf '  %-36s %s\n' "Delete <worktree>/target" "your own files; no prompt"
  echo
  echo "Status:"
  notify_check
  fda_check
}

case "${1:-status}" in
  status) status ;;
  permissions) permissions ;;
  fda-ok) [ -z "$(probe)" ] ;;
  notify-ok) notify_ok ;;
  *) echo "usage: $0 status|permissions|fda-ok|notify-ok"; exit 2 ;;
esac
