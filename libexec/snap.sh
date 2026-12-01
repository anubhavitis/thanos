#!/bin/bash
# Deletes Cargo target/ dirs in git worktrees not built in $THANOS_DAYS days.
# --dry-run: list what would be deleted, change nothing.
set -u
cd "$HOME" || exit 1
CONF="${THANOS_REPOS:-$HOME/.config/thanos/repos}"
DAYS="${THANOS_DAYS:-3}"
DRY=0; [ "${1:-}" = "--dry-run" ] && DRY=1

[ -f "$CONF" ] || { echo "no repo list at $CONF"; exit 1; }
[ "$DRY" -eq 1 ] || echo "=== $(date '+%F %T %Z') ==="
before=$(df -g / | awk 'NR==2{print $4}')
stale=0; stale_kb=0; active=0; active_kb=0

# launchd's PATH lacks Homebrew, so look in both prefixes.
notifier() { for p in /opt/homebrew/bin/terminal-notifier /usr/local/bin/terminal-notifier; do [ -x "$p" ] && { echo "$p"; return; }; done; }

# Logo notification via terminal-notifier; plain osascript notification otherwise.
notify() {
  local tn; tn=$(notifier)
  if [ -n "$tn" ]; then
    "$tn" -title thanos -subtitle "$1" -message "$2" -group thanos \
      -contentImage "$(dirname "$0")/logo.png" >/dev/null && return
  fi
  /usr/bin/osascript -e "display notification \"$2\" with title \"thanos\" subtitle \"$1\"" || echo "notification failed"
}

worktrees() {
  grep -v '^\s*#' "$CONF" | while IFS= read -r repo; do
    [ -n "$repo" ] || continue
    repo="${repo/#\~/$HOME}"
    [ "$DRY" -eq 1 ] || /usr/bin/git -C "$repo" worktree prune || continue
    /usr/bin/git -C "$repo" worktree list --porcelain | awk '/^worktree /{print substr($0,10)}'
  done
}

while IFS= read -r w; do
  t="$w/target"
  case "$t" in /*/target) ;; *) continue ;; esac
  [ -d "$t" ] || continue
  kb=$(du -sk "$t" 2>/dev/null | cut -f1)
  if [ -z "$(find "$t" -maxdepth 3 -mtime -"$DAYS" -print -quit 2>/dev/null)" ]; then
    stale=$((stale+1)); stale_kb=$((stale_kb+kb))
    if [ "$DRY" -eq 1 ]; then
      printf '  stale  %6s  %s\n' "$((kb/1048576))G" "$t"
    else
      echo "rm $t ($((kb/1048576))G)"
      rm -rf "$t"
    fi
  else
    active=$((active+1)); active_kb=$((active_kb+kb))
    [ "$DRY" -eq 1 ] && printf '  active %6s  %s\n' "$((kb/1048576))G" "$t"
  fi
done < <(worktrees)

if [ "$DRY" -eq 1 ]; then
  echo
  echo "Stale  (>${DAYS}d): $stale target/ dirs, $((stale_kb/1048576)) GB reclaimable"
  echo "Active (<${DAYS}d): $active target/ dirs, $((active_kb/1048576)) GB kept"
  [ "$stale" -eq 0 ] && echo "No cleanup required." || echo "Cleanup required: thanos snap"
else
  after=$(df -g / | awk 'NR==2{print $4}')
  echo "deleted $stale dirs ($((stale_kb/1048576)) GB); free: ${before}G -> ${after}G"
  if [ "$stale" -gt 0 ]; then
    notify "Freed $((stale_kb/1048576)) GB" "Snapped $stale stale target/ dirs. Free disk: ${before} GB → ${after} GB"
  fi
fi
