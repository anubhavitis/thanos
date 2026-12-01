#!/bin/bash
# Deletes Cargo target/ dirs in git worktrees not built in $JANITOR_DAYS days.
set -u
cd "$HOME" || exit 1
CONF="${JANITOR_REPOS:-$HOME/.config/janitor/repos}"
DAYS="${JANITOR_DAYS:-3}"
echo "=== $(date '+%F %T %Z') ==="
[ -f "$CONF" ] || { echo "no repo list at $CONF"; exit 1; }
before=$(df -g / | awk 'NR==2{print $4}')
grep -v '^\s*#' "$CONF" | while IFS= read -r repo; do
  [ -n "$repo" ] || continue
  repo="${repo/#\~/$HOME}"
  /usr/bin/git -C "$repo" worktree prune || continue
  /usr/bin/git -C "$repo" worktree list --porcelain | awk '/^worktree /{print substr($0,10)}' | while IFS= read -r w; do
    t="$w/target"
    case "$t" in /*/target) ;; *) continue ;; esac
    [ -d "$t" ] || continue
    if [ -z "$(find "$t" -maxdepth 3 -mtime -"$DAYS" -print -quit 2>/dev/null)" ]; then
      echo "rm $t ($(du -sh "$t" 2>/dev/null | cut -f1))"
      rm -rf "$t"
    fi
  done
done
after=$(df -g / | awk 'NR==2{print $4}')
echo "free: ${before}G -> ${after}G"
