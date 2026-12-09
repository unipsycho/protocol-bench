//! Protocol Bench self-update via clients.agileautomation.ca (latest.json + SHA256SUMS),
//! same scheme as Chart Bench.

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

/// Message from a background update thread to the UI.
#[derive(Debug)]
enum UpdateEvent {
    Checked(Result<LatestInfo, String>),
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
    Available { latest: String, notes: String },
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
    latest: Option<LatestInfo>,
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
                let _ = tx.send(UpdateEvent::Checked(clients::fetch_latest()));
            });
    }

    /// Download, verify and swap in the release from the last check.
    pub fn start_install(&mut self) {
        if self.status.busy() {
            return;
        }
        let Some(info) = self.latest.clone() else {
            self.status = UpdateStatus::InstallFailed("check for updates first".into());
            return;
        };
        self.status = UpdateStatus::Installing;
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("protocolbench-update-install".into())
            .spawn(move || {
                let _ = tx.send(UpdateEvent::Installed(install::apply_update(&info)));
            });
    }

    /// Drain finished background work (non-blocking; call every frame).
    pub fn poll(&mut self) -> UpdatePoll {
        let Ok(ev) = self.rx.try_recv() else {
            return UpdatePoll::Nothing;
        };
        match ev {
            UpdateEvent::Checked(Ok(info)) => {
                let msg = if is_newer(&info.version, env!("CARGO_PKG_VERSION")) {
                    self.status = UpdateStatus::Available {
                        latest: info.version.clone(),
                        notes: info.notes.clone(),
                    };
                    Some(format!(
                        "Protocol Bench {} is available — open About to install",
                        info.version
                    ))
                } else {
                    self.status = UpdateStatus::UpToDate {
                        latest: info.version.clone(),
                    };
                    None
                };
                self.latest = Some(info);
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
