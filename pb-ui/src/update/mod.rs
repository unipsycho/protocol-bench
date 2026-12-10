//! Protocol Bench self-update via clients.agileautomation.ca, same portal as Chart Bench.
//!
//! A release publishes `latest.json` plus a manifest per platform listing every file of an
//! install — the bench, the service, the protocol modules and the templates — with SHA-256s.
//! A check compares that manifest with the files on disk and offers whatever differs; one
//! Install downloads it all, stops the service, swaps every file at once (rolling back on any
//! failure), restarts the service and relaunches the bench. Releases without a manifest fall
//! back to replacing the bench binary alone.

mod auth_embed;
mod clients;
mod install;

use clients::LatestInfo;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

pub use install::spawn_relaunch;

/// Minimum seconds between automatic (launch) checks.
const AUTO_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

fn stamp_path() -> Option<PathBuf> {
    let dirs = directories::ProjectDirs::from("ca", "AgileAutomation", "ProtocolBench")?;
    Some(dirs.config_dir().join("update-check.txt"))
}

/// True at most once per 24 h: records the attempt time so repeated launches don't re-check.
pub fn auto_check_due() -> bool {
    let Some(path) = stamp_path() else { return true };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let last = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| t.trim().parse::<u64>().ok())
        .unwrap_or(0);
    if now.saturating_sub(last) < AUTO_CHECK_INTERVAL_SECS {
        return false;
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&path, now.to_string());
    true
}

/// What a check found.
#[derive(Debug, Clone)]
struct Checked {
    info: LatestInfo,
    /// Whole-install update: the release manifest and what it changes here.
    release: Option<(pb_release::Manifest, pb_release::Plan)>,
}

/// Message from a background update thread to the UI.
#[derive(Debug)]
enum UpdateEvent {
    Checked(Result<Box<Checked>, String>),
    /// Binary swapped on disk — UI should shut down cleanly and relaunch this path.
    Installed(Result<PathBuf, String>),
}

/// Update state shown in About.
#[derive(Debug, Clone, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate { latest: String },
    /// `summary`: what the update replaces ("Protocol Bench, the service and 2 protocol
    /// modules · 14.2 MB"); `blocked`: why it cannot be installed from here, if so.
    Available { latest: String, notes: String, summary: String, blocked: Option<String> },
    Installing,
    /// Swap done; app is closing to relaunch.
    Restarting,
    CheckFailed(String),
    InstallFailed(String),
}

impl UpdateStatus {
    pub fn busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Installing | Self::Restarting)
    }
}

/// Background check / install handle — poll from the UI thread with [`UpdateService::poll`].
pub struct UpdateService {
    tx: Sender<UpdateEvent>,
    rx: Receiver<UpdateEvent>,
    pub status: UpdateStatus,
    /// Last successful check (what Install downloads).
    latest: Option<Checked>,
    /// Quiet checks (launch) don't surface errors in the status bar.
    quiet: bool,
}

/// What the UI should do after [`UpdateService::poll`].
pub enum UpdatePoll {
    Nothing,
    /// Status changed — repaint; `Some(msg)` is worth a status-bar line.
    Changed(Option<String>),
    /// New binary is in place: close the window and relaunch `exe` on exit.
    Relaunch(PathBuf),
}

impl UpdateService {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            status: UpdateStatus::Idle,
            latest: None,
            quiet: false,
        }
    }

    /// Fetch `latest.json` on a background thread. `quiet` = launch check (no error chatter).
    pub fn start_check(&mut self, quiet: bool) {
        if self.status.busy() {
            return;
        }
        self.quiet = quiet;
        self.status = UpdateStatus::Checking;
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("protocolbench-update-check".into())
            .spawn(move || {
                let _ = tx.send(UpdateEvent::Checked(check().map(Box::new)));
            });
    }

    /// Download, verify and swap in the release from the last check.
    pub fn start_install(&mut self) {
        if self.status.busy() {
            return;
        }
        let Some(checked) = self.latest.clone() else {
            self.status = UpdateStatus::InstallFailed("check for updates first".into());
            return;
        };
        self.status = UpdateStatus::Installing;
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("protocolbench-update-install".into())
            .spawn(move || {
                let result = match &checked.release {
                    Some((manifest, plan)) => install::apply_release(&checked.info, manifest, plan),
                    None => install::apply_update(&checked.info),
                };
                let _ = tx.send(UpdateEvent::Installed(result));
            });
    }

    /// Drain finished background work (non-blocking; call every frame).
    pub fn poll(&mut self) -> UpdatePoll {
        let Ok(ev) = self.rx.try_recv() else {
            return UpdatePoll::Nothing;
        };
        match ev {
            UpdateEvent::Checked(Ok(checked)) => {
                let info = &checked.info;
                let newer = is_newer(&info.version, env!("CARGO_PKG_VERSION"));
                let offer = match &checked.release {
                    // Whole install: anything that differs is worth installing, even at the
                    // same version (a module left behind by a failed copy, say).
                    Some((_, plan)) if install::installed_manifest().is_some() => {
                        (!plan.is_empty()).then(|| (plan_text(plan), None))
                    }
                    Some((_, plan)) => (newer && !plan.is_empty()).then(|| {
                        (plan_text(plan), Some("This copy was not installed by the Protocol Bench installer, so it cannot update itself. Install the latest release instead.".to_string()))
                    }),
                    None => newer.then(|| ("Protocol Bench".to_string(), None)),
                };
                let msg = match offer {
                    Some((summary, blocked)) => {
                        let msg = format!("Protocol Bench {} is available — open About to install", info.version);
                        self.status = UpdateStatus::Available { latest: info.version.clone(), notes: info.notes.clone(), summary, blocked };
                        Some(msg)
                    }
                    None => {
                        self.status = UpdateStatus::UpToDate { latest: info.version.clone() };
                        None
                    }
                };
                self.latest = Some(*checked);
                UpdatePoll::Changed(msg)
            }
            UpdateEvent::Checked(Err(e)) => {
                let msg = (!self.quiet).then(|| format!("Update check failed: {e}"));
                self.status = UpdateStatus::CheckFailed(e);
                UpdatePoll::Changed(msg)
            }
            UpdateEvent::Installed(Ok(exe)) => {
                self.status = UpdateStatus::Restarting;
                UpdatePoll::Relaunch(exe)
            }
            UpdateEvent::Installed(Err(e)) => {
                let msg = Some(format!("Update install failed: {e}"));
                self.status = UpdateStatus::InstallFailed(e);
                UpdatePoll::Changed(msg)
            }
        }
    }
}

impl Default for UpdateService {
    fn default() -> Self {
        Self::new()
    }
}

/// Background check: latest.json, the release manifest, and what it would change here.
fn check() -> Result<Checked, String> {
    let (info, manifest) = clients::fetch_latest_and_manifest()?;
    let release = match (manifest, install::install_root()) {
        (Some(m), Some(root)) => {
            let local = install::installed_manifest();
            let plan = pb_release::plan(&root, &m, local.as_ref());
            Some((m, plan))
        }
        _ => None,
    };
    Ok(Checked { info, release })
}

/// "Protocol Bench, the service and 2 protocol modules (can, mqtt) · 14.2 MB".
fn plan_text(plan: &pb_release::Plan) -> String {
    let mb = plan.download_bytes() as f64 / 1_048_576.0;
    if mb >= 0.05 {
        format!("{} · {mb:.1} MB", plan.summary())
    } else {
        plan.summary()
    }
}

/// `protocol-bench --update`: check, and install whatever the release changes, without the
/// window (scripted installs, testing). Exit code 0 = up to date or updated.
pub fn run_cli() -> i32 {
    let checked = match check() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("protocol-bench: update check failed: {e}");
            return 1;
        }
    };
    let Some((manifest, plan)) = &checked.release else {
        eprintln!("protocol-bench: release {} has no install manifest; update from the app's About box", checked.info.version);
        return 1;
    };
    if plan.is_empty() {
        println!("Up to date (release {}).", checked.info.version);
        return 0;
    }
    println!("Release {}: updating {}", checked.info.version, plan_text(plan));
    match install::apply_release(&checked.info, manifest, plan) {
        Ok(_) => {
            println!("Updated to {}.", checked.info.version);
            0
        }
        Err(e) => {
            eprintln!("protocol-bench: update failed: {e}");
            1
        }
    }
}

/// Remove `.bak` files a previous update left in the install (the old bench could not be
/// deleted while it was running). Cheap; call once at start.
pub fn cleanup_after_update() {
    if let Some(root) = install::install_root().filter(|r| r.join(pb_release::MANIFEST_FILE).is_file()) {
        pb_release::cleanup_backups(&root);
    }
}

/// "Release 0.66.0 · service, 15 protocol modules, 3 templates" for About, when installed.
pub fn installed_text() -> Option<String> {
    // Read once: an update relaunches the program, so this never goes stale.
    static TEXT: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| {
        let m = install::installed_manifest()?;
        let count = |f: fn(&pb_release::Component) -> bool| m.files.iter().filter(|e| f(&pb_release::component_of(&e.path))).count();
        let modules = count(|c| matches!(c, pb_release::Component::Module(_)));
        let templates = count(|c| matches!(c, pb_release::Component::Template(_)));
        Some(format!("Installed release {} · {modules} protocol modules · {templates} templates", m.version))
    })
    .clone()
}

/// Compare dotted numeric versions (ignores pre-release suffixes after `-`).
pub fn is_newer(latest: &str, current: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        let s = s.strip_prefix('v').unwrap_or(s);
        s.split('-')
            .next()
            .unwrap_or(s)
            .split('.')
            .filter_map(|p| p.parse().ok())
            .collect()
    };
    parse(latest) > parse(current)
}

#[cfg(test)]
mod tests {
    use super::is_newer;

    #[test]
    fn version_compare() {
        assert!(!is_newer("0.6.0", "0.6.0"));
        assert!(is_newer("0.7.0", "0.6.0"));
        assert!(!is_newer("0.5.9", "0.6.0"));
        assert!(is_newer("v1.0.0", "0.6.0"));
        assert!(is_newer("0.6.10", "0.6.9"));
        assert!(!is_newer("0.6.0-rc1", "0.6.0"));
    }
}
