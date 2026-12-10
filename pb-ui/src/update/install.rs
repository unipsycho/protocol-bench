//! Download the Protocol Bench asset, verify SHA-256 and swap it in for the running binary.
//! Relaunch happens from the UI thread after a normal shutdown (see `ProtocolBenchApp::on_exit`),
//! so the workspace is saved and live servers are stopped first.

use super::clients::{self, LatestInfo, ASSET_NAME, SHA256SUMS_NAME};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Download + verify + replace the running `protocolbench` binary. Returns the replaced exe path.
pub fn apply_update(info: &LatestInfo) -> Result<PathBuf, String> {
    let mut files = clients::download_all(&[&info.asset_url, &info.sha256sums_url])?;
    let sums = files.pop().unwrap_or_default();
    let bytes = files.pop().unwrap_or_default();
    let sums_text =
        String::from_utf8(sums).map_err(|e| format!("{SHA256SUMS_NAME} not UTF-8: {e}"))?;
    let expected = parse_sha256_for_asset(&sums_text, ASSET_NAME)
        .ok_or_else(|| format!("no SHA-256 line for `{ASSET_NAME}` in {SHA256SUMS_NAME}"))?;
    let actual = hex_sha256(&bytes);
    if !actual.eq_ignore_ascii_case(&expected) {
        return Err(format!("SHA-256 mismatch (got {actual}, expected {expected})"));
    }

    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    replace_exe(&exe, &bytes)?;
    Ok(exe)
}

/// The folder the running program was installed into (where `manifest.json` lives).
pub fn install_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    exe.parent().map(Path::to_path_buf)
}

/// The install's own manifest, when this copy was installed by an installer / install.sh.
pub fn installed_manifest() -> Option<pb_release::Manifest> {
    pb_release::Manifest::read(&install_root()?.join(pb_release::MANIFEST_FILE)).ok()
}

/// Whole-install update: download every file the plan changes (verified against the release
/// manifest), stop the service, swap everything in at once (rollback on failure), start the
/// service again if it was running. Returns the bench to relaunch.
pub fn apply_release(info: &LatestInfo, release: &pb_release::Manifest, plan: &pb_release::Plan) -> Result<PathBuf, String> {
    let root = install_root().ok_or("cannot find the install folder")?;
    if !root.join(pb_release::MANIFEST_FILE).is_file() {
        return Err("this copy was not installed by the Protocol Bench installer (no manifest.json next to it) — install the latest release instead".into());
    }
    let bench = root.join(if cfg!(windows) { "protocol-bench.exe" } else { "protocol-bench" });
    let elevated = !dir_is_writable(&root);
    #[cfg(windows)]
    if elevated {
        return Err("the install folder needs administrator rights (all-users install) — run the latest installer instead".into());
    }
    // 1. Download + verify into a staging folder (inside the install, so the swap is a rename).
    let staging = if elevated {
        std::env::temp_dir().join(format!("protocolbench-update-{}", std::process::id()))
    } else {
        root.join(pb_release::STAGING_DIR)
    };
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let urls: Vec<String> = plan
        .changed
        .iter()
        .map(|f| clients::release_file_url(&info.version, if f.asset.is_empty() { &f.path } else { &f.asset }))
        .collect();
    let staged = clients::download_each(&urls, |i, bytes| {
        let f = &plan.changed[i];
        let got = pb_release::sha256_hex(&bytes);
        if !got.eq_ignore_ascii_case(&f.sha256) {
            return Err(format!("{}: SHA-256 mismatch (got {got}, expected {})", f.path, f.sha256));
        }
        let dst = staging.join(&f.path);
        if let Some(dir) = dst.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        write_bytes(&dst, &bytes)?;
        #[cfg(unix)]
        if matches!(pb_release::component_of(&f.path), pb_release::Component::Bench | pb_release::Component::Service) {
            set_executable(&dst)?;
        }
        Ok(())
    });
    if let Err(e) = staged {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }
    // 2. Stop the service so its program and modules can be replaced.
    let was_running = crate::service_ctl::service_reachable();
    if was_running {
        let stopped = pb_ipc::RemoteHandle::connect()
            .and_then(|h| h.quit_service())
            .and_then(|_| crate::service_ctl::wait_gone());
        if let Err(e) = stopped {
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("could not stop the service for the update: {e}"));
        }
    }
    // 3. Swap.
    let swapped = if elevated {
        #[cfg(not(windows))]
        {
            apply_elevated(&root, &staging, plan, release)
        }
        #[cfg(windows)]
        {
            Err(String::new())
        }
    } else {
        pb_release::apply_staged(&root, &staging, plan, release)
    };
    if elevated {
        let _ = fs::remove_dir_all(&staging);
    }
    // 4. Bring the service back either way (old files after a rollback, new ones otherwise).
    let restarted = if was_running { crate::service_ctl::spawn_service().err() } else { None };
    swapped?;
    if let Some(e) = restarted {
        eprintln!("protocolbench: update installed, service did not restart: {e}");
    }
    Ok(bench)
}

/// Root-owned install (`sudo install.sh /opt/…`): one pkexec / sudo prompt swaps every file.
/// The script keeps `.bak` copies and puts them back if any step fails.
#[cfg(not(windows))]
fn apply_elevated(root: &Path, staging: &Path, plan: &pb_release::Plan, release: &pb_release::Manifest) -> Result<(), String> {
    let mut list = String::new();
    for f in &plan.changed {
        list.push_str(&format!("C {}\n", f.path));
    }
    for r in &plan.removed {
        list.push_str(&format!("X {r}\n"));
    }
    write_bytes(&staging.join(".plan"), list.as_bytes())?;
    write_bytes(&staging.join(".manifest"), release.for_install().to_json().as_bytes())?;
    let script = r#"
STAGE="$1"
ROOT="$2"
OWNER=$(stat -c '%u:%g' "$ROOT")
DONE="$STAGE/.done"
: > "$DONE"
rollback() {
  while IFS= read -r d; do
    if [ -e "$d.bak" ]; then mv -f "$d.bak" "$d"; else rm -f "$d"; fi
  done < "$DONE"
  exit 1
}
while IFS= read -r line; do
  op="${line%% *}"; rel="${line#* }"
  dst="$ROOT/$rel"
  case "$op" in
    C) mkdir -p "$(dirname "$dst")" || rollback
       rm -f "$dst.bak"
       if [ -e "$dst" ]; then mv -f "$dst" "$dst.bak" || rollback; fi
       printf '%s\n' "$dst" >> "$DONE"
       cp -f "$STAGE/$rel" "$dst" || rollback
       chown "$OWNER" "$dst"; chmod a+r "$dst" ;;
    X) if [ -e "$dst" ]; then rm -f "$dst.bak"; mv -f "$dst" "$dst.bak" || rollback; printf '%s\n' "$dst" >> "$DONE"; fi ;;
  esac
done < "$STAGE/.plan"
cp -f "$STAGE/.manifest" "$ROOT/manifest.json" || rollback
chmod a+r "$ROOT/manifest.json"
"#;
    run_elevated(script, &staging.to_string_lossy(), &root.to_string_lossy())
}

/// Start the (new) binary with the same arguments as this process.
pub fn spawn_relaunch(exe: &Path) -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    Command::new(exe)
        .args(&args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("relaunch {}: {e}", exe.display()))
}

fn hex_sha256(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// Parse `SHA256SUMS` / `sha256sum` style lines for `asset_name`.
pub fn parse_sha256_for_asset(text: &str, asset_name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        let base = Path::new(name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(name);
        (base == asset_name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| hash.to_string())
    })
}

/// Stage next to the exe, then rename dance: current → `.bak`, staging → current.
/// Renaming a running binary is allowed on both Linux and Windows.
fn replace_direct(exe: &Path, new_bytes: &[u8]) -> Result<(), String> {
    let mut staging = exe.as_os_str().to_os_string();
    staging.push(".new");
    let staging = PathBuf::from(staging);
    let backup = backup_path(exe);
    write_bytes(&staging, new_bytes)?;
    #[cfg(unix)]
    set_executable(&staging)?;

    if backup.exists() {
        let _ = fs::remove_file(&backup);
    }
    if let Err(e) = fs::rename(exe, &backup) {
        let _ = fs::remove_file(&staging);
        return Err(format!("rename current→backup: {e}"));
    }
    if let Err(e) = fs::rename(&staging, exe) {
        let _ = fs::rename(&backup, exe);
        return Err(format!("rename staging→current: {e}"));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn replace_exe(exe: &Path, new_bytes: &[u8]) -> Result<(), String> {
    // The Windows installers are per-user (no admin), so the install dir is writable.
    replace_direct(exe, new_bytes).map_err(|e| {
        if looks_like_permission_denied(&e) {
            format!("{e} — install folder is not writable; run the latest installer instead")
        } else {
            e
        }
    })
}

#[cfg(not(target_os = "windows"))]
fn replace_exe(exe: &Path, new_bytes: &[u8]) -> Result<(), String> {
    let dir = exe.parent().unwrap_or_else(|| Path::new("."));
    if !dir_is_writable(dir) {
        // `install.sh --system` puts the binary in /usr/local/bin (root-owned).
        return replace_elevated(exe, new_bytes);
    }
    match replace_direct(exe, new_bytes) {
        Err(e) if looks_like_permission_denied(&e) => replace_elevated(exe, new_bytes),
        other => other,
    }
}

/// True when `dir` allows creating a new file (probe + remove).
fn dir_is_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".protocolbench-write-test-{}", std::process::id()));
    match fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Stage in `$TMPDIR`, then `pkexec` / `sudo -n` to swap into a root-owned path.
#[cfg(not(target_os = "windows"))]
fn replace_elevated(exe: &Path, new_bytes: &[u8]) -> Result<(), String> {
    let tmp = std::env::temp_dir().join(format!("protocolbench-update-{}", std::process::id()));
    write_bytes(&tmp, new_bytes)?;
    set_executable(&tmp)?;
    // Preserve owner/mode across the swap; keep a `.bak` for rollback.
    let script = r#"
set -e
SRC="$1"
DST="$2"
OWNER=$(stat -c '%u:%g' "$DST")
MODE=$(stat -c '%a' "$DST")
cp -f "$SRC" "$DST.new"
chmod "$MODE" "$DST.new"
chown "$OWNER" "$DST.new"
mv -f "$DST" "$DST.bak"
mv -f "$DST.new" "$DST"
"#;
    let result = run_elevated(script, &tmp.to_string_lossy(), &exe.to_string_lossy());
    let _ = fs::remove_file(&tmp);
    result
}

/// Match os/fs permission failures (and our `create …: Permission denied` strings).
fn looks_like_permission_denied(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("permission denied")
        || lower.contains("access is denied")
        || lower.contains("os error 13")
        || lower.contains("os error 5)")
        || lower.contains("read-only file system")
}

/// Run `script` as root with `$1=src`, `$2=dst`. Prefer pkexec (polkit GUI prompt).
#[cfg(not(target_os = "windows"))]
fn run_elevated(script: &str, src: &str, dst: &str) -> Result<(), String> {
    let run = |cmd: &str, pre: &[&str]| {
        Command::new(cmd)
            .args(pre)
            .args(["/bin/sh", "-c", script, "protocolbench-elevate", src, dst])
            .output()
    };
    if command_exists("pkexec") {
        let out = run("pkexec", &[]).map_err(|e| format!("pkexec: {e}"))?;
        if out.status.success() {
            return Ok(());
        }
        let code = out.status.code().unwrap_or(-1);
        // 126 = dialog dismissed, 127 = not authorized.
        if code == 126 || code == 127 {
            return Err("administrator authorization was cancelled or refused".into());
        }
    }
    if command_exists("sudo") {
        let out = run("sudo", &["-n"]).map_err(|e| format!("sudo: {e}"))?;
        if out.status.success() {
            return Ok(());
        }
    }
    Err("install folder needs administrator rights — re-run install.sh --system with the new release"
        .into())
}

#[cfg(not(target_os = "windows"))]
fn command_exists(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|d| d.join(name).is_file()))
        .unwrap_or(false)
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("chmod {}: {e}", path.display()))
}

fn backup_path(exe: &Path) -> PathBuf {
    let mut p = exe.as_os_str().to_os_string();
    p.push(".bak");
    PathBuf::from(p)
}

fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut f = fs::File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    f.write_all(bytes)
        .and_then(|_| f.sync_all())
        .map_err(|e| format!("write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_sha_sums() {
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let text = format!(
            "# Protocol Bench\n{a}  protocolbench-linux-x64\n{b} *dist/protocolbench-windows-x64.exe\n"
        );
        assert_eq!(parse_sha256_for_asset(&text, "protocolbench-linux-x64"), Some(a));
        assert_eq!(parse_sha256_for_asset(&text, "protocolbench-windows-x64.exe"), Some(b));
        assert_eq!(parse_sha256_for_asset(&text, "missing"), None);
    }

    #[test]
    fn direct_replace_swaps_and_keeps_backup() {
        let dir = std::env::temp_dir().join(format!("pb-update-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("protocolbench");
        fs::write(&exe, b"old").unwrap();
        replace_direct(&exe, b"new").unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert_eq!(fs::read(backup_path(&exe)).unwrap(), b"old");
        let _ = fs::remove_dir_all(&dir);
    }
}
