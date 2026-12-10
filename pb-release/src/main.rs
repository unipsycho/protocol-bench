//! `pb-release` — build the manifests and the release folder for the update server.
//!
//! ```text
//! pb-release manifest <install-dir> --version V [--platform P]
//!     write <install-dir>/manifest.json (every file, SHA-256 and size)
//!
//! pb-release assemble --out <dir> --version V [--notes <file>] --stage <platform>=<install-dir> …
//!     <dir>/<V>/            one flat file per install file (<platform>__<path>), manifest-<platform>.json,
//!                           the bench alone as protocolbench-<platform>[.exe] (older updaters,
//!                           which replace only the bench, read that), SHA256SUMS.txt
//!     <dir>/latest.json     the pointer the apps read
//! ```
//! Upload `<dir>/<V>/*` to `protocolbench/<V>/` on the portal, then `latest.json` to
//! `protocolbench/latest.json` last, so nobody sees a release that is still uploading.

use pb_release::{asset_name, component_of, scan, sha256_file, Component, Manifest, MANIFEST_FILE};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("manifest") => cmd_manifest(&args[1..]),
        Some("assemble") => cmd_assemble(&args[1..]),
        _ => Err("usage: pb-release manifest <install-dir> --version V [--platform P]\n       pb-release assemble --out <dir> --version V [--notes <file>] --stage <platform>=<install-dir> …".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pb-release: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `--name value` pairs plus positional arguments; `--stage` may repeat.
struct Args {
    positional: Vec<String>,
    named: Vec<(String, String)>,
}

impl Args {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut positional = Vec::new();
        let mut named = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if let Some(name) = a.strip_prefix("--") {
                let v = it.next().ok_or_else(|| format!("--{name} needs a value"))?;
                named.push((name.to_string(), v.clone()));
            } else {
                positional.push(a.clone());
            }
        }
        Ok(Self { positional, named })
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.named.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    fn all(&self, name: &str) -> Vec<&str> {
        self.named.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str()).collect()
    }

    fn need(&self, name: &str) -> Result<&str, String> {
        self.get(name).ok_or_else(|| format!("--{name} is required"))
    }
}

fn cmd_manifest(args: &[String]) -> Result<(), String> {
    let a = Args::parse(args)?;
    let dir = PathBuf::from(a.positional.first().ok_or("install dir missing")?);
    let version = a.need("version")?;
    let platform = a.get("platform").unwrap_or(pb_release::platform());
    let m = scan(&dir, version, platform).map_err(|e| format!("{}: {e}", dir.display()))?;
    check_install(&m)?;
    fs::write(dir.join(MANIFEST_FILE), m.to_json()).map_err(|e| e.to_string())?;
    println!("{}: {} files, version {version}, {platform}", dir.join(MANIFEST_FILE).display(), m.files.len());
    Ok(())
}

/// An install must hold the bench and the service, or the updater would wreck it.
fn check_install(m: &Manifest) -> Result<(), String> {
    let has = |c: Component| m.files.iter().any(|f| component_of(&f.path) == c);
    if !has(Component::Bench) || !has(Component::Service) {
        return Err(format!("{} install has no protocol-bench / pb-service at its top level", m.platform));
    }
    Ok(())
}

fn legacy_asset(platform: &str) -> String {
    if platform.starts_with("windows") {
        format!("protocolbench-{platform}.exe")
    } else {
        format!("protocolbench-{platform}")
    }
}

fn cmd_assemble(args: &[String]) -> Result<(), String> {
    let a = Args::parse(args)?;
    let out = PathBuf::from(a.need("out")?);
    let version = a.need("version")?.trim_start_matches('v').to_string();
    let notes = match a.get("notes") {
        Some(p) => fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?.trim().to_string(),
        None => String::new(),
    };
    let stages = a.all("stage");
    if stages.is_empty() {
        return Err("at least one --stage <platform>=<install-dir>".into());
    }
    let rel_dir = out.join(&version);
    if rel_dir.exists() {
        fs::remove_dir_all(&rel_dir).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&rel_dir).map_err(|e| e.to_string())?;
    let mut manifests = serde_json::Map::new();
    let mut legacy = serde_json::Map::new();
    for stage in stages {
        let (platform, dir) = stage.split_once('=').ok_or_else(|| format!("--stage {stage}: want <platform>=<dir>"))?;
        let dir = Path::new(dir);
        let mut m = scan(dir, &version, platform).map_err(|e| format!("{}: {e}", dir.display()))?;
        check_install(&m)?;
        for f in &mut m.files {
            f.asset = asset_name(platform, &f.path);
            fs::copy(dir.join(&f.path), rel_dir.join(&f.asset)).map_err(|e| format!("{}: {e}", f.path))?;
            if component_of(&f.path) == Component::Bench {
                let name = legacy_asset(platform);
                fs::copy(dir.join(&f.path), rel_dir.join(&name)).map_err(|e| e.to_string())?;
                legacy.insert(platform.to_string(), name.into());
            }
        }
        let name = format!("manifest-{platform}.json");
        fs::write(rel_dir.join(&name), m.to_json()).map_err(|e| e.to_string())?;
        manifests.insert(platform.to_string(), name.into());
        println!("{platform}: {} files", m.files.len());
    }
    // SHA256SUMS.txt over everything in the version folder.
    let mut names: Vec<String> = fs::read_dir(&rel_dir).map_err(|e| e.to_string())?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut sums = format!("# Protocol Bench {version}\n");
    for n in &names {
        let h = sha256_file(&rel_dir.join(n)).map_err(|e| e.to_string())?;
        sums.push_str(&format!("{h}  {n}\n"));
    }
    fs::write(rel_dir.join("SHA256SUMS.txt"), sums).map_err(|e| e.to_string())?;
    let latest = serde_json::json!({
        "version": version,
        "notes": notes,
        "manifests": manifests,
        "assets": legacy,
        "sha256sums": "SHA256SUMS.txt",
    });
    fs::write(out.join("latest.json"), serde_json::to_string_pretty(&latest).unwrap_or_default() + "\n").map_err(|e| e.to_string())?;
    println!("release folder {} ({} files) + {}", rel_dir.display(), names.len() + 1, out.join("latest.json").display());
    Ok(())
}
