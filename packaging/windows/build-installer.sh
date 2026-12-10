#!/usr/bin/env bash
# Build dist/ProtocolBench-<ver>-setup-x64.exe entirely on Linux: cross-compile the UI, the service
# and every protocol pack (pb_*.dll) with MinGW, stage them, then compile protocolbench.nsi (NSIS).
#
# Host needs: rustup target x86_64-pc-windows-gnu, MinGW-w64 (~/.local/opt/mingw-w64),
# NSIS (yay -S nsis); rsvg-convert + ImageMagick only if app.ico / wizard art are missing.
#   SKIP_BUILD=1   reuse target/x86_64-pc-windows-gnu/release
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
cd "$repo"
ver="$(sed -n '/^\[workspace.package\]/,/^\[/{s/^version *= *"\(.*\)"/\1/p}' Cargo.toml | head -1)"
target=x86_64-pc-windows-gnu
rel="target/$target/release"

[[ -d "$HOME/.local/opt/mingw-w64/usr/bin" ]] && export PATH="$HOME/.local/opt/mingw-w64/usr/bin:$PATH"
command -v makensis >/dev/null || { echo "makensis not found (yay -S nsis)" >&2; exit 1; }
command -v x86_64-w64-mingw32-gcc >/dev/null || { echo "MinGW-w64 gcc not on PATH" >&2; exit 1; }
[[ -f "$here/app.ico" && -f "$here/wizard-sidebar-100.bmp" ]] || "$here/make-assets.sh"

packs=$(grep -l cdylib pb-*/Cargo.toml | xargs -n1 dirname | sed 's/^/-p /' | tr '\n' ' ')
if [[ -z "${SKIP_BUILD:-}" ]]; then
  echo "==> cargo build --release --target $target (ui, service, packs)"
  # shellcheck disable=SC2086
  cargo build --release --target "$target" -p pb-ui -p pb-service $packs
  # The manifest tool runs here, on the build host.
  cargo build --release -p pb-release
fi

# The staging folder is exactly what gets installed (and what manifest.json describes).
stage="$repo/dist/win-staging"
rm -rf "$stage"; mkdir -p "$stage/modules" "$stage/templates"
cp "$rel/protocol-bench.exe" "$rel/pb-service.exe" "$stage/"
cp "$rel"/pb_*.dll "$stage/modules/"
cp "$repo"/templates/*.json "$stage/templates/"
cp "$here/app.ico" "$stage/"
cat > "$stage/protocol-bench-start.cmd" <<'CMD'
@echo off
rem Starts the always-on pb-service (once) with the protocol packs, then the UI.
set "PB_MODULES=%~dp0modules"
tasklist /FI "IMAGENAME eq pb-service.exe" 2>nul | find /I "pb-service.exe" >nul || start "Protocol Bench service" /min "%~dp0pb-service.exe"
timeout /t 2 /nobreak >nul
start "" "%~dp0protocol-bench.exe"
CMD
target/release/pb-release manifest "$stage" --version "$ver" --platform windows-x64
echo "packs staged: $(ls "$stage/modules" | wc -l), templates: $(ls "$stage/templates" | wc -l)"

echo "==> makensis"
mkdir -p "$repo/dist"
(cd "$here" && makensis -V2 -DAPP_VERSION="$ver" -DSTAGE_DIR="$stage" -DOUT_DIR="$repo/dist" protocolbench.nsi)
ls -l "$repo/dist/ProtocolBench-$ver-setup-x64.exe"
