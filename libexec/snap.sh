#!/bin/bash
# Deletes node_modules and Rust target/ dirs in git checkouts idle for $THANOS_DAYS days.
# Idle = no git activity (index, HEAD, reflog) and no file changed in the checkout.
# Usage: snap.sh [--dry-run] [--only <watched path> | --scan repo|dir <path>]
set -u
cd "$HOME" || exit 1
. "$(dirname "$0")/lib.sh"
DRY=0; ONLY=""; SCAN=""
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) DRY=1 ;;
    --only) ONLY="${2:-}"; shift ;;
    --scan) SCAN="${2:-}$TAB${3:-}$TAB-"; shift 2 ;;
    *) echo "unknown option: $1"; exit 2 ;;
  esac
  shift
done

ENTRIES=${SCAN:-$(watch_entries)}
[ -n "$ENTRIES" ] || { echo "nothing to watch: thanos add repo|dir [path] [at HH:MM]"; exit 1; }
if [ -n "$ONLY" ]; then
  ENTRIES=$(awk -F'\t' -v p="$ONLY" '$2==p' <<< "$ENTRIES")
  [ -n "$ENTRIES" ] || { echo "not watched: $ONLY"; exit 1; }
fi

[ -n "$SCAN" ] && [ "$DRY" -eq 1 ] && echo "Checking ${SCAN%$TAB-}" | tr '\t' ' ' && echo
[ "$DRY" -eq 1 ] || echo "=== $(date '+%F %T %Z')${ONLY:+ $ONLY} ==="
before=$(df -g / | awk 'NR==2{print $4}')
stale=0; stale_kb=0; active=0; active_kb=0; rust_kb=0; node_kb=0

notify() { /usr/bin/osascript -e "display notification \"$2\" with title \"thanos\" subtitle \"$1\"" || echo "notification failed"; }
size() { [ "$1" -ge 1048576 ] && echo "$(( $1 / 1048576 ))G" || echo "$(( $1 / 1024 ))M"; }

if [ "$DRY" -eq 0 ]; then
  awk -F'\t' '$1=="repo"{print $2}' <<< "$ENTRIES" | while IFS= read -r r; do /usr/bin/git -C "$r" worktree prune 2>/dev/null; done
fi
ALL=$(checkouts_of <<< "$ENTRIES")

# find(1) terms pruning checkouts nested inside $1, so their files count for themselves only.
nested_prunes() {
  local c; NESTED=()
  while IFS= read -r c; do [[ "$c" == "$1/"* ]] && NESTED+=(-path "$c" -o); done <<< "$ALL"
}

git_active() {
  local gd; gd=$(/usr/bin/git -C "$1" rev-parse --absolute-git-dir 2>/dev/null) || return 1
  [ -n "$(find "$gd/index" "$gd/HEAD" "$gd/logs/HEAD" -maxdepth 0 -mtime -"$DAYS" 2>/dev/null)" ]
}

files_active() {
  [ -n "$(find "$1" \( ${NESTED[@]+"${NESTED[@]}"} -name .git -o -name node_modules -o -name target \) -prune \
          -o -type f -mtime -"$DAYS" -print -quit 2>/dev/null)" ]
}

# node_modules anywhere, and target/ next to a Cargo.toml.
junk() {
  find "$1" \( ${NESTED[@]+"${NESTED[@]}"} -name .git \) -prune -o -type d \( -name node_modules -o -name target \) -print -prune 2>/dev/null |
    while IFS= read -r j; do
      case "$j" in */node_modules) echo "$j" ;; */target) [ -f "$(dirname "$j")/Cargo.toml" ] && echo "$j" ;; esac
    done
}

while IFS= read -r w; do
  [ -n "$w" ] || continue
  /usr/bin/git -C "$w" rev-parse --git-dir >/dev/null 2>&1 || continue
  nested_prunes "$w"
  dirs=$(junk "$w"); [ -n "$dirs" ] || continue
  if git_active "$w" || files_active "$w"; then state=active; else state=stale; fi
  while IFS= read -r j; do
    kb=$(du -sk "$j" 2>/dev/null | cut -f1); kind=$(basename "$j")
    if [ "$state" = active ]; then
      active=$((active+1)); active_kb=$((active_kb+kb))
      [ "$DRY" -eq 1 ] && printf '  active %6s  %-12s  %s\n' "$(size "$kb")" "$kind" "$j"
      continue
    fi
    stale=$((stale+1)); stale_kb=$((stale_kb+kb))
    if [ "$kind" = target ]; then rust_kb=$((rust_kb+kb)); else node_kb=$((node_kb+kb)); fi
    if [ "$DRY" -eq 1 ]; then
      printf '  stale  %6s  %-12s  %s\n' "$(size "$kb")" "$kind" "$j"
    else
      echo "rm $j ($(size "$kb"))"; rm -rf "$j"
    fi
  done <<< "$dirs"
done <<< "$ALL"

breakdown="target $(size $rust_kb), node_modules $(size $node_kb)"
if [ "$DRY" -eq 1 ]; then
  echo
  echo "Stale  (idle >${DAYS}d): $stale dirs, $(size $stale_kb) reclaimable ($breakdown)"
  echo "Active (<${DAYS}d):      $active dirs, $(size $active_kb) kept"
  [ "$stale" -eq 0 ] && echo "No cleanup required." || echo "Cleanup required."
else
  after=$(df -g / | awk 'NR==2{print $4}')
  echo "deleted $stale dirs ($(size $stale_kb): $breakdown); free: ${before}G -> ${after}G"
  [ "$stale" -gt 0 ] && notify "Freed $(size $stale_kb)B${ONLY:+ in $(basename "$ONLY")}" "Snapped $stale dirs ($breakdown). Free: ${before} → ${after} GB"
fi
exit 0
