#!/bin/bash
# Installs the `thanos` command. Scripts go outside ~/Documents because macOS blocks launchd from there.
set -euo pipefail
SRC="$(cd "$(dirname "$0")" && pwd)"
SHARE="$HOME/.local/share/thanos"
BIN="$HOME/.local/bin/thanos"
LABEL=local.thanos.clean-stale-targets

mkdir -p "$SHARE" "$(dirname "$BIN")"
install -m 755 "$SRC/libexec/snap.sh" "$SRC/libexec/doctor.sh" "$SHARE/"
install -m 644 "$SRC/libexec/thanos.plist.template" "$SRC/assets/logo.png" "$SHARE/"
install -m 755 "$SRC/bin/thanos" "$BIN"
git -C "$SRC" rev-parse --short HEAD > "$SHARE/VERSION" 2>/dev/null || echo unknown > "$SHARE/VERSION"

# Re-point an already enabled job at the freshly installed scripts.
if launchctl print "gui/$(id -u)/$LABEL" >/dev/null 2>&1; then "$BIN" enable >/dev/null; fi

echo "installed thanos $(cat "$SHARE/VERSION") → $BIN"
case ":$PATH:" in *":$HOME/.local/bin:"*) ;; *) echo "add ~/.local/bin to your PATH" ;; esac
command -v terminal-notifier >/dev/null || echo "optional: brew install terminal-notifier  (logo in notifications)"
echo "next: thanos add <repo> && thanos setup"
