//! Start / restart / stop the background service from the status-bar chip.
//!
//! Start launches `pb-service` from the UI's own folder (as the launcher does), with
//! `PB_MODULES` pointing at the `modules/` folder beside it when there is one. Its
//! output goes to `service.log` in the config folder; if it exits straight away
//! (e.g. not licensed) the last lines of that log are reported.

use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use crate::engine_api::EngineHandle;

pub struct ServiceCtl {
    job: Option<(&'static str, Receiver<Result<String, String>>)>,
    /// Last outcome: (message, ok).
    pub last: Option<(String, bool)>,
}

impl ServiceCtl {
    pub fn new() -> Self {
        Self { job: None, last: None }
    }

    /// "Starting…" etc. while a job runs.
    pub fn busy(&self) -> Option<&'static str> {
        self.job.as_ref().map(|(l, _)| *l)
    }

    pub fn start(&mut self) {
        self.run("Starting service…", || {
            if service_reachable() {
                return Ok("The service is already running.".into());
            }
            spawn_service()
        });
    }

    pub fn stop(&mut self, engine: &EngineHandle) {
        let quit = engine.quit_service();
        self.run("Stopping service…", move || {
            quit?;
            wait_gone()?;
            Ok("Service stopped.".into())
        });
    }

    pub fn restart(&mut self, engine: &EngineHandle) {
        // An unreachable service has nothing to stop; just start it.
        let quit = if service_reachable() { Some(engine.quit_service()) } else { None };
        self.run("Restarting service…", move || {
            if let Some(q) = quit {
                q?;
                wait_gone()?;
            }
            spawn_service().map(|_| "Service restarted.".into())
        });
    }

    fn run(&mut self, label: &'static str, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
        if self.job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        self.last = None;
        self.job = Some((label, rx));
    }

    /// Returns the finished job's message once.
    pub fn poll(&mut self) -> Option<(String, bool)> {
        let (_, rx) = self.job.as_ref()?;
        let out = match rx.try_recv() {
            Ok(Ok(msg)) => (msg, true),
            Ok(Err(e)) => (e, false),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => ("Service control stopped unexpectedly.".into(), false),
        };
        self.job = None;
        self.last = Some(out.clone());
        Some(out)
    }
}

/// True when something answers on the port in `ipc.json`.
pub(crate) fn service_reachable() -> bool {
    let Ok(ep) = pb_ipc::read_endpoint() else { return false };
    let Ok(mut addrs) = (ep.host.as_str(), ep.port).to_socket_addrs() else { return false };
    addrs.next().is_some_and(|a| TcpStream::connect_timeout(&a, Duration::from_millis(300)).is_ok())
}

pub(crate) fn wait_gone() -> Result<(), String> {
    let until = Instant::now() + Duration::from_secs(6);
    while Instant::now() < until {
        if !service_reachable() {
            // Let the process finish exiting and release its ports.
            std::thread::sleep(Duration::from_millis(500));
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err("The service did not stop within 6 s.".into())
}

fn service_exe() -> Result<PathBuf, String> {
    let ui = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = ui.parent().ok_or("no program folder")?;
    let name = if cfg!(windows) { "pb-service.exe" } else { "pb-service" };
    let exe = dir.join(name);
    if exe.is_file() {
        Ok(exe)
    } else {
        Err(format!("{} not found next to the Protocol Bench program.", exe.display()))
    }
}

pub(crate) fn spawn_service() -> Result<String, String> {
    let exe = service_exe()?;
    let log_path = pb_ipc::config_dir().ok_or("no config folder")?.join("service.log");
    if let Some(dir) = log_path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let log = std::fs::File::create(&log_path).map_err(|e| format!("{}: {e}", log_path.display()))?;
    let log2 = log.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&exe);
    cmd.stdin(Stdio::null()).stdout(log).stderr(log2);
    if std::env::var_os("PB_MODULES").is_none() {
        if let Some(m) = exe.parent().map(|d| d.join("modules")).filter(|m| m.is_dir()) {
            cmd.env("PB_MODULES", m);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        // Own session: the service outlives the UI and is not hit by its signals.
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| format!("could not start {}: {e}", exe.display()))?;
    // Watch briefly: an immediate exit (not licensed, port in use…) is reported.
    let until = Instant::now() + Duration::from_secs(4);
    while Instant::now() < until {
        if let Ok(Some(status)) = child.try_wait() {
            let tail = std::fs::read_to_string(&log_path).unwrap_or_default();
            let last = tail.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
            let last = last.strip_prefix("pb-service: ").unwrap_or(last);
            return Err(format!("The service exited ({status}): {last}"));
        }
        if service_reachable() {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Ok("Service started.".into())
}
