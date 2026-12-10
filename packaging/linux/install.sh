#!/usr/bin/env bash
# Protocol Bench for Linux.
#   ./install.sh                     per user, into ~/.local (no root; updates install themselves)
#   sudo ./install.sh /opt           system-wide (updates ask for an administrator password)
#   ./install.sh --uninstall [prefix]
# The program goes to <prefix>/lib/protocolbench (bench, service, protocol modules, templates);
# your projects (~/Documents/Protocol Bench) and settings (~/.config/protocolbench) are never touched.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
uninstall=0
if [[ "${1:-}" == "--uninstall" ]]; then uninstall=1; shift; fi
prefix="${1:-$HOME/.local}"
app="$prefix/lib/protocolbench"
bin="$prefix/bin/protocol-bench"
desk="$prefix/share/applications/protocol-bench.desktop"
icon="$prefix/share/icons/hicolor/256x256/apps/protocol-bench.png"

refresh() {
  command -v update-desktop-database >/dev/null && update-desktop-database "$prefix/share/applications" 2>/dev/null || true
  command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q "$prefix/share/icons/hicolor" 2>/dev/null || true
}

# A running service holds its program and modules open: stop it first.
pkill -u "$(id -u)" -x pb-service 2>/dev/null && sleep 1 || true

if [[ $uninstall -eq 1 ]]; then
  rm -rf "$app" "$bin" "$desk" "$icon"
  refresh
  echo "Removed Protocol Bench from $prefix (projects and settings kept)."
  exit 0
fi

rm -rf "$app.new"
mkdir -p "$app.new"
cp -a "$here/protocolbench/." "$app.new/"
rm -rf "$app"
mv "$app.new" "$app"
mkdir -p "$(dirname "$bin")"
ln -sfn "$app/protocol-bench-start" "$bin"
install -Dm644 "$here/protocol-bench.png" "$icon"
mkdir -p "$(dirname "$desk")"
sed "s|@LAUNCHER@|$app/protocol-bench-start|" "$here/protocol-bench.desktop" > "$desk"
chmod 644 "$desk"
refresh
echo "Installed Protocol Bench $(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' "$app/manifest.json" | head -1) to $app"
case ":$PATH:" in *":$prefix/bin:"*) ;; *) echo "Note: add $prefix/bin to PATH to run 'protocol-bench' from a terminal." ;; esac
