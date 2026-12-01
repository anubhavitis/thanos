#!/bin/bash
# Internal helper for `thanos`. Usage: doctor.sh status | permissions | fda-ok
set -u
SHARE="$HOME/.local/share/thanos"
FDA_PANE="x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"
. "$(dirname "$0")/lib.sh"
fails=0

ok()   { printf '  \033[32m✓\033[0m %s\n' "$1"; }
bad()  { printf '  \033[31m✗\033[0m %s\n' "$1"; [ -n "${2:-}" ] && printf '      → %s\n' "$2"; fails=$((fails+1)); }

# Paths the job reads: watched repos and dirs, plus every checkout found.
paths() { { watch_entries | cut -f2; watch_entries | checkouts_of; } | sort -u; }

# Runs ls on every path as a one-off launchd job (same TCC context as the real job).
# Prints unreadable paths; empty output = all readable.
probe() {
  local dir; dir=$(mktemp -d)
  paths > "$dir/paths"
  cat > "$dir/probe.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$LABEL_PREFIX.probe</string>
  <key>ProgramArguments</key><array><string>/bin/bash</string><string>-c</string>
  <string>while IFS= read -r p; do ls "\$p" &gt;/dev/null 2&gt;&amp;1 || echo "\$p"; done &lt; "$dir/paths" &gt; "$dir/out"; touch "$dir/done"</string></array>
  <key>RunAtLoad</key><true/>
</dict></plist>
P
  launchctl bootout "$DOMAIN/$LABEL_PREFIX.probe" 2>/dev/null
  launchctl bootstrap "$DOMAIN" "$dir/probe.plist" 2>/dev/null
  for _ in $(seq 1 50); do [ -f "$dir/done" ] && break; sleep 0.2; done
  launchctl bootout "$DOMAIN/$LABEL_PREFIX.probe" 2>/dev/null
  if [ -f "$dir/done" ]; then cat "$dir/out"; else echo "__timeout__"; fi
  rm -rf "$dir"
}

fda_check() {
  watching_anything || { bad "Full Disk Access: nothing watched to test" "thanos add repo|dir [path] [at HH:MM]"; return; }
  local denied; denied=$(probe)
  if [ -z "$denied" ]; then ok "Full Disk Access (/bin/bash): background job can read all $(paths | wc -l | tr -d ' ') watched paths"
  elif [ "$denied" = "__timeout__" ]; then bad "Full Disk Access: probe job timed out"
  else bad "Full Disk Access (/bin/bash): background job blocked on $(echo "$denied" | wc -l | tr -d ' ') path(s), e.g. $(echo "$denied" | head -1)" \
         "System Settings → Privacy & Security → Full Disk Access → + → ⌘⇧G /bin/bash  (thanos setup opens it)"
  fi
}

# One watched entry: path valid, job enabled at the configured time, last run ok.
entry_status() {
  local kind="$1" path="$2" want="$3" info h m e
  case "$kind" in
    repo) git -C "$path" rev-parse --git-dir >/dev/null 2>&1 || { bad "$kind $path: not a git repo" "thanos remove $path"; return; } ;;
    dir)  [ -d "$path" ] || { bad "$kind $path: folder missing" "thanos remove $path"; return; } ;;
  esac
  info=$(launchctl print "$DOMAIN/$(label_for "$path")" 2>/dev/null) || { bad "$kind $path: job disabled" "thanos enable"; return; }
  h=$(awk '/"Hour"/{print $3}' <<< "$info"); m=$(awk '/"Minute"/{print $3}' <<< "$info")
  e=$(awk -F'= ' '/last exit code/{print $2}' <<< "$info")
  [ "$(printf '%02d:%02d' "$h" "$m")" = "$want" ] || { bad "$kind $path: job runs at $(printf '%02d:%02d' "$h" "$m"), config says $want" "thanos enable"; return; }
  case "$e" in
    0|"(never exited)") ok "$kind $path: daily $want $(date +%Z), last exit $e" ;;
    *) bad "$kind $path: daily $want, last exit $e" "thanos log" ;;
  esac
}

status() {
  echo "Install"
  command -v thanos >/dev/null && ok "thanos on PATH: $(command -v thanos) (version $(cat "$SHARE/VERSION" 2>/dev/null || echo unknown))" \
    || bad "thanos not on PATH" "add ~/.local/bin to PATH"

  echo "Watching"
  local kind path time
  while IFS="$TAB" read -r kind path time; do entry_status "$kind" "$path" "$time"; done < <(watch_entries)
  watching_anything || bad "nothing watched (required)" "thanos add repo|dir [path] [at HH:MM]"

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
  printf '  %-36s %s\n' "Write ~/Library/LaunchAgents" "user-owned, no prompt; one job per watched path"
  printf '  %-36s %s\n' "Write ~/.local/bin, ~/.local/share" "user-owned, no prompt; thanos command and scripts"
  printf '  %-36s %s\n' "Write ~/.config/thanos" "user-owned, no prompt; watched repos/dirs and times"
  printf '  %-36s %s\n' "Write ~/Library/Logs/thanos.log" "user-owned, no prompt; job log"
  printf '  %-36s %s\n' "Notifications: Script Editor" "System Settings → Notifications → Script Editor (if you see none)"
  printf '  %-36s %s\n' "Delete node_modules, target/" "your own files in idle checkouts; no prompt"
  echo
  echo "Status:"
  fda_check
}

case "${1:-status}" in
  status) status ;;
  permissions) permissions ;;
  fda-ok) [ -z "$(probe)" ] ;;
  *) echo "usage: $0 status|permissions|fda-ok"; exit 2 ;;
esac
