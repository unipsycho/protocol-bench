//! Release manifests for Protocol Bench.
//!
//! An install is one folder: the bench (`protocol-bench[.exe]`), the service
//! (`pb-service[.exe]`), the protocol modules (`modules/`), the templates (`templates/`) and
//! `manifest.json`, which lists every file with its SHA-256. Each release publishes the same
//! kind of manifest per platform. An update compares the release manifest with the files on
//! disk (by hash, so a module that is out of date is caught even when the version number
//! matches), downloads only what differs, and swaps it all in as one step with `.bak` copies
//! for rollback ([`apply_staged`]).
//!
//! The `pb-release` binary builds the manifests and the release folder (see `main.rs`).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read};
use std::path::{Component as PathComponent, Path, PathBuf};

/// The manifest an install keeps next to the program.
pub const MANIFEST_FILE: &str = "manifest.json";
/// Folder (inside the install) where an update is downloaded before it is swapped in.
pub const STAGING_DIR: &str = ".update-staging";
pub const PRODUCT: &str = "protocolbench";

/// This build's platform key (`linux-x64`, `windows-x64`).
pub fn platform() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows-x64"
    } else if cfg!(target_os = "macos") {
        "macos-x64"
    } else {
        "linux-x64"
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default)]
    pub product: String,
    pub version: String,
    #[serde(default)]
    pub platform: String,
    pub files: Vec<FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Path inside the install, `/`-separated (`modules/libpb_mqtt.so`).
    pub path: String,
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
    /// File name on the release server (release manifests only).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub asset: String,
}

impl Manifest {
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let m: Manifest = serde_json::from_str(text).map_err(|e| format!("manifest: {e}"))?;
        m.validate()?;
        Ok(m)
    }

    /// Every path stays inside the install and every hash is a SHA-256.
    pub fn validate(&self) -> Result<(), String> {
        for f in &self.files {
            if !safe_rel(&f.path) {
                return Err(format!("manifest: unsafe path {:?}", f.path));
            }
            if f.sha256.len() != 64 || !f.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(format!("manifest: bad sha256 for {}", f.path));
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }

    /// The same manifest without server asset names (what an install keeps).
    pub fn for_install(&self) -> Self {
        let mut m = self.clone();
        m.files.iter_mut().for_each(|f| f.asset.clear());
        m
    }
}

/// A relative, `/`-separated path with only normal components (no `..`, no root, no drive).
pub fn safe_rel(path: &str) -> bool {
    if path.is_empty() || path.contains('\\') || path.contains(':') {
        return false;
    }
    Path::new(path).components().all(|c| matches!(c, PathComponent::Normal(_)))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Files the updater itself leaves behind; never part of a manifest.
fn is_scratch(rel: &str) -> bool {
    rel == MANIFEST_FILE || rel.ends_with(".bak") || rel.ends_with(".new") || rel.split('/').any(|c| c.starts_with('.'))
}

/// Manifest of every file under `root` (sorted by path).
pub fn scan(root: &Path, version: &str, platform: &str) -> io::Result<Manifest> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                stack.push(path);
                continue;
            }
            let rel = rel_string(root, &path);
            if is_scratch(&rel) {
                continue;
            }
            files.push(FileEntry { sha256: sha256_file(&path)?, size: entry.metadata()?.len(), path: rel, asset: String::new() });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Manifest { product: PRODUCT.into(), version: version.into(), platform: platform.into(), files })
}

fn rel_string(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Flat file name for `path` on the release server: `linux-x64__modules__libpb_mqtt.so`.
pub fn asset_name(platform: &str, path: &str) -> String {
    format!("{platform}__{}", path.replace('/', "__"))
}

/// What a file is, for messages.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Component {
    Bench,
    Service,
    Module(String),
    Template(String),
    Other(String),
}

pub fn component_of(path: &str) -> Component {
    let name = path.rsplit('/').next().unwrap_or(path);
    let stem = name.split('.').next().unwrap_or(name);
    match path.split('/').next() {
        _ if path == "protocol-bench" || path == "protocol-bench.exe" => Component::Bench,
        _ if path == "pb-service" || path == "pb-service.exe" => Component::Service,
        Some("modules") => Component::Module(stem.trim_start_matches("libpb_").trim_start_matches("pb_").to_string()),
        Some("templates") => Component::Template(stem.to_string()),
        _ => Component::Other(path.to_string()),
    }
}

/// What an update changes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    /// Release files whose content differs from the install (or that are missing).
    pub changed: Vec<FileEntry>,
    /// Modules / templates the install has (per its manifest) that the release dropped.
    pub removed: Vec<String>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.removed.is_empty()
    }

    pub fn download_bytes(&self) -> u64 {
        self.changed.iter().map(|f| f.size).sum()
    }

    /// "Protocol Bench, the service, 3 protocol modules (can, modbus, mqtt) and 1 template".
    pub fn summary(&self) -> String {
        let mut comps: Vec<Component> = self.changed.iter().map(|f| component_of(&f.path)).collect();
        comps.extend(self.removed.iter().map(|p| component_of(p)));
        comps.sort();
        comps.dedup();
        let mut parts = Vec::new();
        if comps.contains(&Component::Bench) {
            parts.push("Protocol Bench".to_string());
        }
        if comps.contains(&Component::Service) {
            parts.push("the service".to_string());
        }
        let modules: Vec<&str> = comps.iter().filter_map(|c| if let Component::Module(m) = c { Some(m.as_str()) } else { None }).collect();
        if !modules.is_empty() {
            let noun = if modules.len() == 1 { "protocol module" } else { "protocol modules" };
            parts.push(format!("{} {noun} ({})", modules.len(), modules.join(", ")));
        }
        let templates = comps.iter().filter(|c| matches!(c, Component::Template(_))).count();
        if templates > 0 {
            parts.push(format!("{templates} template{}", if templates == 1 { "" } else { "s" }));
        }
        let other = comps.iter().filter(|c| matches!(c, Component::Other(_))).count();
        if other > 0 {
            parts.push(format!("{other} other file{}", if other == 1 { "" } else { "s" }));
        }
        match parts.len() {
            0 => "nothing".into(),
            1 => parts.remove(0),
            _ => {
                let last = parts.pop().unwrap_or_default();
                format!("{} and {last}", parts.join(", "))
            }
        }
    }
}

/// Compare a release manifest with the install at `root`. `local` is the install's own
/// manifest (when it has one); only it can say which files the release dropped.
pub fn plan(root: &Path, remote: &Manifest, local: Option<&Manifest>) -> Plan {
    let changed = remote
        .files
        .iter()
        .filter(|f| sha256_file(&root.join(&f.path)).map(|h| !h.eq_ignore_ascii_case(&f.sha256)).unwrap_or(true))
        .cloned()
        .collect();
    let removed = local
        .map(|l| {
            l.files
                .iter()
                .filter(|f| matches!(component_of(&f.path), Component::Module(_) | Component::Template(_)))
                .filter(|f| safe_rel(&f.path) && !remote.files.iter().any(|r| r.path == f.path))
                .filter(|f| root.join(&f.path).is_file())
                .map(|f| f.path.clone())
                .collect()
        })
        .unwrap_or_default();
    Plan { changed, removed }
}

fn bak(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".bak");
    PathBuf::from(s)
}

/// Swap the staged files (`staging/<path>`) into `root`, retire dropped files, and write the
/// new manifest. All or nothing: on any failure every file already moved is put back.
/// Replaced files are kept as `<file>.bak` (a running program can be renamed but not deleted on
/// Windows); [`cleanup_backups`] removes them on the next start.
pub fn apply_staged(root: &Path, staging: &Path, plan: &Plan, new_manifest: &Manifest) -> Result<(), String> {
    // (current path, its backup or None when the file is new)
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let rollback = |done: &[(PathBuf, Option<PathBuf>)]| {
        for (dst, backup) in done.iter().rev() {
            match backup {
                Some(b) => {
                    let _ = fs::remove_file(dst);
                    let _ = fs::rename(b, dst);
                }
                None => {
                    let _ = fs::remove_file(dst);
                }
            }
        }
    };
    let result = (|| -> Result<(), String> {
        for f in &plan.changed {
            if !safe_rel(&f.path) {
                return Err(format!("unsafe path {:?}", f.path));
            }
            let src = staging.join(&f.path);
            let dst = root.join(&f.path);
            if let Some(dir) = dst.parent() {
                fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            let backup = if dst.exists() {
                let b = bak(&dst);
                let _ = fs::remove_file(&b);
                fs::rename(&dst, &b).map_err(|e| format!("{} → .bak: {e}", dst.display()))?;
                Some(b)
            } else {
                None
            };
            done.push((dst.clone(), backup));
            fs::rename(&src, &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        }
        for rel in &plan.removed {
            let dst = root.join(rel);
            let b = bak(&dst);
            let _ = fs::remove_file(&b);
            fs::rename(&dst, &b).map_err(|e| format!("{} → .bak: {e}", dst.display()))?;
            // Rolling back a removal = putting the backup back.
            done.push((dst, Some(b)));
        }
        let manifest_path = root.join(MANIFEST_FILE);
        let tmp = root.join(format!("{MANIFEST_FILE}.new"));
        fs::write(&tmp, new_manifest.for_install().to_json()).map_err(|e| format!("{}: {e}", tmp.display()))?;
        fs::rename(&tmp, &manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
        Ok(())
    })();
    if let Err(e) = result {
        rollback(&done);
        return Err(e);
    }
    let _ = fs::remove_dir_all(staging);
    Ok(())
}

/// Delete `*.bak` files an earlier update left in the install (top level, `modules/`,
/// `templates/`). Files still in use (Windows) are skipped and retried next time.
pub fn cleanup_backups(root: &Path) {
    for dir in [root.to_path_buf(), root.join("modules"), root.join("templates")] {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("bak") && p.is_file() {
                let _ = fs::remove_file(&p);
            }
        }
    }
    let staging = root.join(STAGING_DIR);
    if staging.is_dir() {
        let _ = fs::remove_dir_all(staging);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pb-release-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    fn install(root: &Path, files: &[(&str, &str)], version: &str) -> Manifest {
        for (rel, body) in files {
            put(root, rel, body);
        }
        let m = scan(root, version, "linux-x64").unwrap();
        fs::write(root.join(MANIFEST_FILE), m.to_json()).unwrap();
        m
    }

    #[test]
    fn safe_paths_only() {
        assert!(safe_rel("modules/libpb_mqtt.so"));
        assert!(safe_rel("protocol-bench"));
        for bad in ["", "../x", "/etc/passwd", "modules/../../x", "C:/x", "a\\b", "./x"] {
            assert!(!safe_rel(bad), "{bad}");
        }
        let m = Manifest { product: PRODUCT.into(), version: "1".into(), platform: "linux-x64".into(), files: vec![FileEntry { path: "../evil".into(), sha256: "a".repeat(64), size: 1, asset: String::new() }] };
        assert!(Manifest::parse(&m.to_json()).is_err());
    }

    #[test]
    fn scan_skips_updater_scratch() {
        let root = scratch("scan");
        install(&root, &[("protocol-bench", "ui"), ("modules/libpb_mqtt.so", "m"), ("templates/a.json", "{}")], "1.0.0");
        put(&root, "protocol-bench.bak", "old");
        put(&root, &format!("{STAGING_DIR}/protocol-bench"), "x");
        let m = scan(&root, "1.0.0", "linux-x64").unwrap();
        let paths: Vec<&str> = m.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["modules/libpb_mqtt.so", "protocol-bench", "templates/a.json"]);
        assert_eq!(m.files[1].sha256, sha256_hex(b"ui"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn components_and_summary() {
        assert_eq!(component_of("protocol-bench.exe"), Component::Bench);
        assert_eq!(component_of("pb-service"), Component::Service);
        assert_eq!(component_of("modules/libpb_mqtt.so"), Component::Module("mqtt".into()));
        assert_eq!(component_of("modules/pb_modbus.dll"), Component::Module("modbus".into()));
        assert_eq!(component_of("templates/can-loopback.json"), Component::Template("can-loopback".into()));
        let e = |p: &str| FileEntry { path: p.into(), sha256: String::new(), size: 0, asset: String::new() };
        let plan = Plan { changed: vec![e("pb-service"), e("modules/libpb_mqtt.so"), e("modules/libpb_can.so"), e("protocol-bench"), e("templates/x.json")], removed: vec![] };
        assert_eq!(plan.summary(), "Protocol Bench, the service, 2 protocol modules (can, mqtt) and 1 template");
        assert_eq!(Plan { changed: vec![e("modules/libpb_gen.so")], removed: vec![] }.summary(), "1 protocol module (gen)");
    }

    /// Only files whose content differs are planned; dropped modules are found via the local manifest.
    #[test]
    fn plan_by_hash() {
        let root = scratch("plan");
        let local = install(&root, &[("protocol-bench", "ui1"), ("pb-service", "svc1"), ("modules/libpb_mqtt.so", "mqtt1"), ("modules/libpb_old.so", "old")], "1.0.0");
        let release = scratch("plan-release");
        put(&release, "protocol-bench", "ui1");
        put(&release, "pb-service", "svc2");
        put(&release, "modules/libpb_mqtt.so", "mqtt1");
        put(&release, "modules/libpb_can.so", "can");
        let remote = scan(&release, "1.1.0", "linux-x64").unwrap();
        let p = plan(&root, &remote, Some(&local));
        let changed: Vec<&str> = p.changed.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(changed, ["modules/libpb_can.so", "pb-service"]);
        assert_eq!(p.removed, ["modules/libpb_old.so"]);
        // Without a local manifest nothing is removed.
        assert!(plan(&root, &remote, None).removed.is_empty());
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&release);
    }

    #[test]
    fn apply_swaps_everything_and_keeps_backups() {
        let root = scratch("apply");
        let local = install(&root, &[("protocol-bench", "ui1"), ("pb-service", "svc1"), ("modules/libpb_old.so", "old")], "1.0.0");
        let staging = root.join(STAGING_DIR);
        put(&staging, "pb-service", "svc2");
        put(&staging, "modules/libpb_can.so", "can");
        let mut remote = local.clone();
        remote.version = "1.1.0".into();
        remote.files.retain(|f| f.path != "modules/libpb_old.so");
        let e = |p: &str, body: &[u8]| FileEntry { path: p.into(), sha256: sha256_hex(body), size: body.len() as u64, asset: "srv-name".into() };
        remote.files.retain(|f| f.path != "pb-service");
        remote.files.push(e("pb-service", b"svc2"));
        remote.files.push(e("modules/libpb_can.so", b"can"));
        let p = plan(&root, &remote, Some(&local));
        apply_staged(&root, &staging, &p, &remote).unwrap();
        assert_eq!(fs::read_to_string(root.join("pb-service")).unwrap(), "svc2");
        assert_eq!(fs::read_to_string(root.join("pb-service.bak")).unwrap(), "svc1");
        assert_eq!(fs::read_to_string(root.join("modules/libpb_can.so")).unwrap(), "can");
        assert!(!root.join("modules/libpb_old.so").exists());
        assert!(!staging.exists());
        let now = Manifest::read(&root.join(MANIFEST_FILE)).unwrap();
        assert_eq!(now.version, "1.1.0");
        assert!(now.files.iter().all(|f| f.asset.is_empty()), "install manifest has no server names");
        assert!(plan(&root, &now, Some(&now)).is_empty(), "nothing left to do");
        cleanup_backups(&root);
        assert!(!root.join("pb-service.bak").exists() && !root.join("modules/libpb_old.so.bak").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn apply_rolls_back_on_failure() {
        let root = scratch("rollback");
        let local = install(&root, &[("protocol-bench", "ui1"), ("pb-service", "svc1")], "1.0.0");
        let staging = root.join(STAGING_DIR);
        put(&staging, "pb-service", "svc2");
        // The second file was never staged: its swap fails after the first succeeded.
        let e = |p: &str| FileEntry { path: p.into(), sha256: "0".repeat(64), size: 1, asset: String::new() };
        let p = Plan { changed: vec![e("pb-service"), e("protocol-bench")], removed: vec![] };
        let mut remote = local.clone();
        remote.version = "2.0.0".into();
        assert!(apply_staged(&root, &staging, &p, &remote).is_err());
        assert_eq!(fs::read_to_string(root.join("pb-service")).unwrap(), "svc1");
        assert_eq!(fs::read_to_string(root.join("protocol-bench")).unwrap(), "ui1");
        assert_eq!(Manifest::read(&root.join(MANIFEST_FILE)).unwrap().version, "1.0.0");
        let _ = fs::remove_dir_all(&root);
    }
}
