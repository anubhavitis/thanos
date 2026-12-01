#!/bin/bash
# Installs the script outside ~/Documents (macOS blocks launchd from there) and loads the launchd job.
set -euo pipefail
HOUR="${HOUR:-10}"; MINUTE="${MINUTE:-0}"
LABEL=local.janitor.clean-stale-targets
SRC="$(cd "$(dirname "$0")" && pwd)"
BIN="$HOME/.local/bin/janitor-clean-targets"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
LOG="$HOME/Library/Logs/janitor.log"
CONF="$HOME/.config/janitor/repos"

mkdir -p "$(dirname "$BIN")" "$(dirname "$CONF")" "$(dirname "$PLIST")"
install -m 755 "$SRC/clean-stale-targets.sh" "$BIN"
[ -f "$CONF" ] || printf '# one git repo path per line\n' > "$CONF"
sed -e "s#__LABEL__#$LABEL#" -e "s#__BIN__#$BIN#" -e "s#__LOG__#$LOG#" \
    -e "s#__HOUR__#$HOUR#" -e "s#__MINUTE__#$MINUTE#" "$SRC/janitor.plist.template" > "$PLIST"
plutil -lint "$PLIST" >/dev/null
launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
launchctl bootstrap "gui/$(id -u)" "$PLIST"
echo "installed: daily $HOUR:$(printf %02d "$MINUTE") local, repos in $CONF, log $LOG"
