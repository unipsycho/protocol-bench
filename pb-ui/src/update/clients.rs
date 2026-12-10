//! clients.agileautomation.ca — login, latest.json pointer, authenticated download.

use super::auth_embed::{self, CLIENTS_USER};
use serde::Deserialize;
use std::io::Read;
use std::time::Duration;

/// Portal origin (no trailing slash).
pub const CLIENTS_ORIGIN: &str = "https://clients.agileautomation.ca";
/// Client home / version-folder prefix on the portal.
pub const CLIENT_HOME: &str = "protocolbench";
/// Pointer object under the client home (not inside a version folder).
pub const LATEST_JSON_PATH: &str = "protocolbench/latest.json";

const USER_AGENT: &str = concat!("Protocol-Bench/", env!("CARGO_PKG_VERSION"));
// Keep About "Checking…" short — login + latest.json must fail fast.
const API_TIMEOUT_SECS: u64 = 10;
const DOWNLOAD_TIMEOUT_SECS: u64 = 300;

/// Platform binary name shipped under `protocolbench/<version>/`.
#[cfg(target_os = "windows")]
pub const ASSET_NAME: &str = "protocolbench-windows-x64.exe";
/// Linux binary name on the clients host (the updater swaps the bare executable).
#[cfg(not(target_os = "windows"))]
pub const ASSET_NAME: &str = "protocolbench-linux-x64";

/// Checksums file name on the clients host.
pub const SHA256SUMS_NAME: &str = "SHA256SUMS.txt";

/// Parsed `latest.json` from the clients host.
#[derive(Debug, Clone)]
pub struct LatestInfo {
    /// Version without leading `v`.
    pub version: String,
    pub notes: String,
    /// Absolute download URL for this platform's binary.
    pub asset_url: String,
    /// Absolute download URL for SHA256SUMS.txt.
    pub sha256sums_url: String,
    /// Absolute download URL of this platform's release manifest (whole-install updates).
    /// `None` for releases that only publish the bench binary.
    pub manifest_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LatestJson {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    asset_url: Option<String>,
    #[serde(default)]
    sha256sums_url: Option<String>,
    #[serde(default)]
    assets: Option<LatestAssets>,
    #[serde(default)]
    sha256sums: Option<String>,
    /// Platform key (`linux-x64`) → release manifest file.
    #[serde(default)]
    manifests: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct LatestAssets {
    #[serde(default, rename = "linux-x64")]
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    linux_x64: Option<String>,
    #[serde(default, rename = "windows-x64")]
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    windows_x64: Option<String>,
}

/// `PB_UPDATE_DIR=<folder>`: read releases from a local folder laid out like the portal
/// (`latest.json`, `<version>/…`, as `pb-release assemble` writes it) instead of logging in.
/// For testing a release before it is uploaded, and for offline sites.
fn local_release_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("PB_UPDATE_DIR").map(std::path::PathBuf::from).filter(|d| !d.as_os_str().is_empty())
}

/// Cookie-aware agent after a successful form login.
fn logged_in_agent(timeout_secs: u64) -> Result<ureq::Agent, String> {
    if local_release_dir().is_some() {
        return Ok(ureq::AgentBuilder::new().timeout(Duration::from_secs(timeout_secs)).build());
    }
    let password = auth_embed::clients_password()
        .ok_or_else(|| "updates are not configured in this build".to_string())?;
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(timeout_secs))
        .cookie_store(cookie_store::CookieStore::default())
        .build();
    let resp = agent
        .post(&format!("{CLIENTS_ORIGIN}/login"))
        .set("User-Agent", USER_AGENT)
        .send_form(&[("username", CLIENTS_USER), ("password", password)])
        .map_err(friendly_http_err)?;
    let status = resp.status();
    if status == 401 || status == 403 {
        return Err("update server login refused".into());
    }
    // Consume body so cookies are stored; ignore redirect body.
    let _ = resp.into_string();
    Ok(agent)
}

/// Fetch `protocolbench/latest.json` and, when the release has one, this platform's manifest.
pub fn fetch_latest_and_manifest() -> Result<(LatestInfo, Option<pb_release::Manifest>), String> {
    let agent = logged_in_agent(API_TIMEOUT_SECS)?;
    let info = fetch_latest_with(&agent)?;
    let manifest = match &info.manifest_url {
        Some(url) => {
            let bytes = get_bytes(&agent, url)?;
            let text = String::from_utf8(bytes).map_err(|e| format!("release manifest not UTF-8: {e}"))?;
            if text.trim_start().starts_with('<') {
                return Err("update server login failed".into());
            }
            Some(pb_release::Manifest::parse(&text)?)
        }
        None => None,
    };
    Ok((info, manifest))
}

/// Fetch and parse `protocolbench/latest.json`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn fetch_latest() -> Result<LatestInfo, String> {
    let agent = logged_in_agent(API_TIMEOUT_SECS)?;
    fetch_latest_with(&agent)
}

fn fetch_latest_with(agent: &ureq::Agent) -> Result<LatestInfo, String> {
    if let Some(dir) = local_release_dir() {
        let path = dir.join("latest.json");
        let body = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let parsed: LatestJson = serde_json::from_str(&body).map_err(|e| format!("parse latest.json: {e}"))?;
        return from_latest_json(parsed);
    }
    // Authenticated download path (octet-stream); the browse path may be HTML.
    let url = format!("{CLIENTS_ORIGIN}/download/{LATEST_JSON_PATH}");
    let resp = agent
        .get(&url)
        .set("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => "no release published yet".to_string(),
            other => friendly_http_err(other),
        })?;
    let status = resp.status();
    if !(200..300).contains(&status) {
        return Err(format!("latest.json HTTP {status}"));
    }
    let body = resp
        .into_string()
        .map_err(|e| format!("latest.json read: {e}"))?;
    // Guard against the login page coming back when the session failed.
    if body.trim_start().starts_with('<') {
        return Err("update server login failed".into());
    }
    let parsed: LatestJson =
        serde_json::from_str(&body).map_err(|e| format!("parse latest.json: {e}"))?;
    from_latest_json(parsed)
}

fn from_latest_json(j: LatestJson) -> Result<LatestInfo, String> {
    let version = j.version.trim().trim_start_matches('v').to_string();
    if version.is_empty() {
        return Err("latest.json missing version".into());
    }
    let asset_file = j
        .asset_url
        .clone()
        .or_else(|| {
            j.assets.as_ref().and_then(|a| {
                #[cfg(target_os = "windows")]
                {
                    a.windows_x64.clone()
                }
                #[cfg(not(target_os = "windows"))]
                {
                    a.linux_x64.clone()
                }
            })
        })
        .unwrap_or_else(|| ASSET_NAME.to_string());
    let sums_file = j
        .sha256sums_url
        .clone()
        .or(j.sha256sums)
        .unwrap_or_else(|| SHA256SUMS_NAME.to_string());

    let manifest_url = j.manifests.get(pb_release::platform()).map(|m| absolute_download_url(&version, m));
    Ok(LatestInfo {
        manifest_url,
        asset_url: absolute_download_url(&version, &asset_file),
        sha256sums_url: absolute_download_url(&version, &sums_file),
        notes: j.notes.unwrap_or_default(),
        version,
    })
}

fn absolute_download_url(version: &str, file_or_url: &str) -> String {
    if file_or_url.starts_with("http://") || file_or_url.starts_with("https://") {
        return file_or_url.to_string();
    }
    // Bare filename → /download/protocolbench/<version>/<file>
    let file = file_or_url.rsplit('/').next().unwrap_or(file_or_url);
    if let Some(dir) = local_release_dir() {
        return format!("file://{}", dir.join(version).join(file).display());
    }
    format!("{CLIENTS_ORIGIN}/download/{CLIENT_HOME}/{version}/{file}")
}

/// Log in once and download each URL (bytes), in order.
pub fn download_all(urls: &[&str]) -> Result<Vec<Vec<u8>>, String> {
    let agent = logged_in_agent(DOWNLOAD_TIMEOUT_SECS)?;
    urls.iter().map(|url| get_bytes(&agent, url)).collect()
}

/// Log in once and hand each downloaded file to `each` as it arrives (one in memory at a time).
pub fn download_each(urls: &[String], mut each: impl FnMut(usize, Vec<u8>) -> Result<(), String>) -> Result<(), String> {
    let agent = logged_in_agent(DOWNLOAD_TIMEOUT_SECS)?;
    for (i, url) in urls.iter().enumerate() {
        each(i, get_bytes(&agent, url)?)?;
    }
    Ok(())
}

fn get_bytes(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    if let Some(path) = url.strip_prefix("file://") {
        return std::fs::read(path).map_err(|e| format!("{path}: {e}"));
    }
    let resp = agent
        .get(url)
        .set("User-Agent", USER_AGENT)
        .call()
        .map_err(friendly_http_err)?;
    let status = resp.status();
    if !(200..300).contains(&status) {
        return Err(format!("download HTTP {status}"));
    }
    let mut buf = Vec::new();
    resp.into_reader()
        .read_to_end(&mut buf)
        .map_err(|e| format!("download read: {e}"))?;
    Ok(buf)
}

/// Absolute download URL of a release file (bare name → this version's folder).
pub fn release_file_url(version: &str, file: &str) -> String {
    absolute_download_url(version, file)
}

fn friendly_http_err(err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(code, _) => format!("update server HTTP {code}"),
        ureq::Error::Transport(t) => format!("network: {t}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_download_urls() {
        let j: LatestJson = serde_json::from_str(r#"{"version":"v0.7.0","notes":"hi"}"#).unwrap();
        let info = from_latest_json(j).unwrap();
        assert_eq!(info.version, "0.7.0");
        assert_eq!(
            info.asset_url,
            format!("{CLIENTS_ORIGIN}/download/protocolbench/0.7.0/{ASSET_NAME}")
        );
        assert!(info.sha256sums_url.ends_with("/0.7.0/SHA256SUMS.txt"));
        assert_eq!(info.manifest_url, None, "old-style release: bench binary only");
    }

    #[test]
    fn picks_this_platforms_manifest() {
        let j: LatestJson = serde_json::from_str(
            r#"{"version":"0.8.0","manifests":{"linux-x64":"manifest-linux-x64.json","windows-x64":"manifest-windows-x64.json"}}"#,
        )
        .unwrap();
        let info = from_latest_json(j).unwrap();
        let want = format!("{CLIENTS_ORIGIN}/download/protocolbench/0.8.0/manifest-{}.json", pb_release::platform());
        assert_eq!(info.manifest_url.as_deref(), Some(want.as_str()));
    }

    #[test]
    fn honours_assets_map() {
        let j: LatestJson = serde_json::from_str(
            r#"{"version":"0.7.0","assets":{"linux-x64":"a-linux","windows-x64":"a-win.exe"},
                "sha256sums":"https://example.com/sums.txt"}"#,
        )
        .unwrap();
        let info = from_latest_json(j).unwrap();
        #[cfg(not(target_os = "windows"))]
        assert!(info.asset_url.ends_with("/0.7.0/a-linux"));
        assert_eq!(info.sha256sums_url, "https://example.com/sums.txt");
    }

    #[test]
    #[ignore = "network: clients.agileautomation.ca"]
    fn live_fetch_latest_from_clients_host() {
        let info = fetch_latest().expect("fetch_latest");
        let sums = download_all(&[&info.sha256sums_url]).expect("download sums");
        let text = String::from_utf8(sums[0].clone()).expect("utf8");
        assert!(text.contains(ASSET_NAME), "sums missing {ASSET_NAME}: {text}");
        eprintln!("OK latest={} asset={}", info.version, info.asset_url);
    }
}
