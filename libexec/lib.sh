# Shared by thanos, thanos-snap and doctor.sh.
CFG_DIR="${THANOS_CFG_DIR:-$HOME/.config/thanos}"
WATCH_FILE="$CFG_DIR/watch"        # kind<TAB>path<TAB>HH:MM, kind = repo | dir
DISABLED_FLAG="$CFG_DIR/disabled"
DAYS="${THANOS_DAYS:-3}"
LABEL_PREFIX=local.thanos
AGENTS_DIR="$HOME/Library/LaunchAgents"
DOMAIN="gui/$(id -u)"
TAB=$'\t'

watch_entries() { [ -f "$WATCH_FILE" ] && grep -v '^[[:space:]]*\(#\|$\)' "$WATCH_FILE" || true; }
watching_anything() { [ -n "$(watch_entries)" ]; }
label_for() { echo "$LABEL_PREFIX.$(printf %s "$1" | shasum | cut -c1-10)"; }
plist_for() { echo "$AGENTS_DIR/$(label_for "$1").plist"; }
job_loaded() { launchctl print "$DOMAIN/$(label_for "$1")" >/dev/null 2>&1; }

# Sets HOUR, MINUTE, HHMM from "H:MM"/"HH:MM" (24h); returns 1 if invalid.
parse_time() {
  [[ "$1" =~ ^([01]?[0-9]|2[0-3]):([0-5][0-9])$ ]] || return 1
  HOUR=$((10#${BASH_REMATCH[1]})); MINUTE=$((10#${BASH_REMATCH[2]}))
  HHMM=$(printf '%02d:%02d' "$HOUR" "$MINUTE")
}

# Reads watch entries on stdin; prints every git checkout they cover.
checkouts_of() {
  local kind p
  while IFS="$TAB" read -r kind p _; do
    case "$kind" in
      repo) /usr/bin/git -C "$p" worktree list --porcelain 2>/dev/null | awk '/^worktree /{print substr($0,10)}' ;;
      dir) find "$p" -maxdepth 8 \( -name node_modules -o -name target \) -prune -o -name .git -print -prune 2>/dev/null | sed 's#/\.git$##' ;;
    esac
  done | while IFS= read -r c; do [ -d "$c" ] && (cd "$c" 2>/dev/null && pwd -P); done | sort -u
}
