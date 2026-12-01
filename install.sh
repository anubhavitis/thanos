#!/bin/bash
# Installs the `thanos` command. Scripts go outside ~/Documents because macOS blocks launchd from there.
set -euo pipefail
SRC="$(cd "$(dirname "$0")" && pwd)"
SHARE="$HOME/.local/share/thanos"
BIN="$HOME/.local/bin/thanos"

mkdir -p "$SHARE" "$(dirname "$BIN")"
install -m 755 "$SRC/libexec/thanos-snap" "$SRC/libexec/doctor.sh" "$SHARE/"
install -m 644 "$SRC/libexec/lib.sh" "$SHARE/"
rm -f "$SHARE/thanos.plist.template" "$SHARE/snap.sh"
install -m 755 "$SRC/bin/thanos" "$BIN"
git -C "$SRC" rev-parse --short HEAD > "$SHARE/VERSION" 2>/dev/null || echo unknown > "$SHARE/VERSION"
. "$SHARE/lib.sh"

# Migrate from the single global job (repos/dirs files + TIME) to per-path entries.
OLD_LABEL=local.thanos.clean-stale-targets
if [ ! -f "$WATCH_FILE" ] && { [ -f "$CFG_DIR/repos" ] || [ -f "$CFG_DIR/dirs" ]; }; then
  t=$(sed -n 's/^TIME=//p' "$CFG_DIR/config" 2>/dev/null | tail -1); t=${t:-10:00}
  for kind in repo dir; do
    f="$CFG_DIR/${kind}s"; [ -f "$f" ] || continue
    grep -v '^[[:space:]]*\(#\|$\)' "$f" | while IFS= read -r p; do printf '%s\t%s\t%s\n' "$kind" "$p" "$t"; done
  done > "$WATCH_FILE"
  rm -f "$CFG_DIR/repos" "$CFG_DIR/dirs" "$CFG_DIR/config"
  echo "migrated watch list to $WATCH_FILE"
fi
launchctl bootout "$DOMAIN/$OLD_LABEL" 2>/dev/null || true
rm -f "$AGENTS_DIR/$OLD_LABEL.plist"

# Re-point jobs at the freshly installed scripts.
if watching_anything && [ ! -f "$DISABLED_FLAG" ]; then "$BIN" enable >/dev/null; fi

echo "installed thanos $(cat "$SHARE/VERSION") → $BIN"
case ":$PATH:" in *":$HOME/.local/bin:"*) ;; *) echo "add ~/.local/bin to your PATH" ;; esac
watching_anything || echo "next: thanos add repo|dir <path> [at HH:MM] && thanos setup"
