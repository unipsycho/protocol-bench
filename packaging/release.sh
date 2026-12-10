#!/usr/bin/env bash
# Build both platforms and lay out the update-server release folder.
#   packaging/release.sh [notes-file]
# Produces dist/ProtocolBench-<ver>-setup-x64.exe, dist/protocolbench-<ver>-linux-x64.tar.gz and
# dist/release/{latest.json,<ver>/…}. Upload dist/release/<ver>/* to protocolbench/<ver>/ on
# clients.agileautomation.ca first, then dist/release/latest.json to protocolbench/latest.json.
# Try it before uploading:  PB_UPDATE_DIR=$PWD/dist/release protocol-bench --update
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo"
ver="$(sed -n '/^\[workspace.package\]/,/^\[/{s/^version *= *"\(.*\)"/\1/p}' Cargo.toml | head -1)"
packaging/linux/build-linux.sh
packaging/windows/build-installer.sh
notes=()
[[ -n "${1:-}" ]] && notes=(--notes "$1")
target/release/pb-release assemble --out dist/release --version "$ver" "${notes[@]}" \
  --stage "linux-x64=dist/linux-staging/protocolbench-$ver-linux-x64/protocolbench" \
  --stage "windows-x64=dist/win-staging"
# The installers go next to the update files (the download page links them).
cp "dist/ProtocolBench-$ver-setup-x64.exe" "dist/protocolbench-$ver-linux-x64.tar.gz" "dist/release/$ver/"
(cd "dist/release/$ver" && sha256sum "ProtocolBench-$ver-setup-x64.exe" "protocolbench-$ver-linux-x64.tar.gz" >> SHA256SUMS.txt)
echo "release folder: dist/release"
