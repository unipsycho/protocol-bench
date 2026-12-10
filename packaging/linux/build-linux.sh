#!/usr/bin/env bash
# Build dist/protocolbench-<ver>-linux-x64.tar.gz: release build of the bench, the service and
# every protocol module, staged as one install folder with the templates and manifest.json.
#   SKIP_BUILD=1   reuse target/release
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
cd "$repo"
ver="$(sed -n '/^\[workspace.package\]/,/^\[/{s/^version *= *"\(.*\)"/\1/p}' Cargo.toml | head -1)"
rel=target/release

packs=$(grep -l cdylib pb-*/Cargo.toml | xargs -n1 dirname | sed 's/^/-p /' | tr '\n' ' ')
if [[ -z "${SKIP_BUILD:-}" ]]; then
  echo "==> cargo build --release (ui, service, packs, pb-release)"
  # shellcheck disable=SC2086
  cargo build --release -p pb-ui -p pb-service -p pb-release $packs
fi

name="protocolbench-$ver-linux-x64"
top="$repo/dist/linux-staging/$name"
app="$top/protocolbench"
rm -rf "$repo/dist/linux-staging"; mkdir -p "$app/modules" "$app/templates"
install -m755 "$rel/protocol-bench" "$rel/pb-service" "$here/protocol-bench-start" "$app/"
install -m644 "$rel"/libpb_*.so "$app/modules/"
install -m644 "$repo"/templates/*.json "$app/templates/"
install -m644 "$here/protocol-bench.png" "$app/"
"$rel/pb-release" manifest "$app" --version "$ver" --platform linux-x64
install -m755 "$here/install.sh" "$top/"
install -m644 "$here/protocol-bench.desktop" "$here/protocol-bench.png" "$top/"
cat > "$top/README.txt" <<TXT
Protocol Bench $ver for Linux (x86-64)

  ./install.sh              install for this user (~/.local), no root needed
  sudo ./install.sh /opt    install for everyone
  ./install.sh --uninstall  remove (projects and settings are kept)

Then start "Protocol Bench" from the app launcher, or run protocol-bench.
On first start the templates are copied to ~/Documents/Protocol Bench and the
Generator plant template opens. Updates: About > Check for Updates (or
protocol-bench --update) updates the bench, the service and the protocol modules.
TXT
echo "modules staged: $(ls "$app/modules" | wc -l), templates: $(ls "$app/templates" | wc -l)"
mkdir -p "$repo/dist"
tar -C "$repo/dist/linux-staging" -czf "$repo/dist/$name.tar.gz" "$name"
ls -l "$repo/dist/$name.tar.gz"
