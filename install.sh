#!/bin/bash
# Installs the script outside ~/Documents (macOS blocks launchd from there) and renders the launchd job.
# Time comes from $TIME, else ~/.config/janitor/config, else 10:00.
# Usage: install.sh               install and enable the job
#        install.sh --keep-state  install; reload the job only if it is already enabled
set -euo pipefail
LABEL=local.janitor.clean-stale-targets
SRC="$(cd "$(dirname "$0")" && pwd)"
BIN="$HOME/.local/bin/janitor-clean-targets"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
LOG="$HOME/Library/Logs/janitor.log"
REPOS="$HOME/.config/janitor/repos"
CFG="$HOME/.config/janitor/config"
DOMAIN="gui/$(id -u)"

saved_time() { [ -f "$CFG" ] && sed -n 's/^TIME=//p' "$CFG" | tail -1 || true; }
TIME="${TIME:-$(saved_time)}"
TIME="${TIME:-10:00}"
if ! [[ "$TIME" =~ ^([01]?[0-9]|2[0-3]):([0-5][0-9])$ ]]; then
  echo "invalid time '$TIME': use HH:MM (24h), e.g. 09:30"; exit 1
fi
HOUR=$((10#${BASH_REMATCH[1]})); MINUTE=$((10#${BASH_REMATCH[2]}))
TIME=$(printf '%02d:%02d' "$HOUR" "$MINUTE")

mkdir -p "$(dirname "$BIN")" "$(dirname "$REPOS")" "$(dirname "$PLIST")"
install -m 755 "$SRC/clean-stale-targets.sh" "$BIN"
[ -f "$REPOS" ] || printf '# one git repo path per line\n' > "$REPOS"
echo "TIME=$TIME" > "$CFG"
sed -e "s#__LABEL__#$LABEL#" -e "s#__BIN__#$BIN#" -e "s#__LOG__#$LOG#" \
    -e "s#__HOUR__#$HOUR#" -e "s#__MINUTE__#$MINUTE#" "$SRC/janitor.plist.template" > "$PLIST"
plutil -lint "$PLIST" >/dev/null

loaded() { launchctl print "$DOMAIN/$LABEL" >/dev/null 2>&1; }
if [ "${1:-}" = "--keep-state" ] && ! loaded; then
  echo "schedule set to daily $TIME $(date +%Z); job is disabled (just enable)"
  exit 0
fi
launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
launchctl bootstrap "$DOMAIN" "$PLIST"
echo "enabled: daily $TIME $(date +%Z), repos in $REPOS, log $LOG"
