# Packaging and releases

Everything lands in `dist/` (git-ignored).

| Command | Produces |
|---|---|
| `packaging/linux/build-linux.sh` | `protocolbench-<ver>-linux-x64.tar.gz` (with `install.sh`) |
| `packaging/windows/build-installer.sh` | `ProtocolBench-<ver>-setup-x64.exe` (NSIS, cross-built on Linux) |
| `packaging/release.sh [notes.md]` | both of the above, plus the update-server folder `dist/release/` |

`SKIP_BUILD=1` reuses the last release build in either script.

## What an install holds

One folder: the bench (`protocol-bench[.exe]`), the service (`pb-service[.exe]`), the protocol
modules (`modules/`), the project templates (`templates/`), the launcher and `manifest.json`.
The manifest lists every file with its SHA-256 (`pb-release manifest`). Per user by default:

- Windows: `%LOCALAPPDATA%\Programs\Protocol Bench` (all-users optional on the first page).
- Linux: `~/.local/lib/protocolbench`, launcher symlink `~/.local/bin/protocol-bench`, desktop
  entry and icon under `~/.local/share` (`sudo ./install.sh /opt` for everyone).

User data stays outside it and survives uninstall: settings in the config folder,
projects in `Documents/Protocol Bench`.

## Templates

`templates/*.json` are generated from `pb-ui/src/demos.rs` (`templates()`); a test fails when they
drift. Regenerate with `PB_WRITE_TEMPLATES=1 cargo test -p pb-ui shipped_templates_match_builders`.
Only self-contained projects belong there (no devices, files, simulators or outside brokers —
`templates_are_self_contained` checks). `scripts/demo-smoke.sh templates` runs each one in a real
service and checks its points.

On first start the app copies the templates into `Documents/Protocol Bench` and opens Generator
plant (once; skipped for anyone who already has recent projects). File › New from template copies
one at any time.

## Updates

The app's updater (About › Check for Updates, or `protocol-bench --update`) reads
`protocolbench/latest.json` from clients.agileautomation.ca, then `manifest-<platform>.json` from
the version folder. It hashes the installed files, downloads only those that differ, stops the
service, swaps every file together (`.bak` copies, rolled back on any failure), restarts the
service and relaunches the bench. A module that is out of date is offered even when the version
number matches. Copies without `manifest.json` (dev builds) can check but not install.

`packaging/release.sh` writes `dist/release/`:

```text
latest.json                      upload last, to protocolbench/latest.json
<ver>/manifest-linux-x64.json    per-platform file lists (asset name, SHA-256, size)
<ver>/manifest-windows-x64.json
<ver>/linux-x64__modules__libpb_mqtt.so …   one flat file per installed file
<ver>/protocolbench-linux-x64    the bench alone, for updaters that predate manifests
<ver>/protocolbench-windows-x64.exe
<ver>/SHA256SUMS.txt
<ver>/ProtocolBench-<ver>-setup-x64.exe, protocolbench-<ver>-linux-x64.tar.gz
```

Test a release before uploading it: `PB_UPDATE_DIR=$PWD/dist/release protocol-bench --update`
reads the same layout from disk.
