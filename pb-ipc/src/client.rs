//! UI-side localhost TCP client (no in-process engine).

use std::io::{BufReader, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pb_engine::{
    AggConfig, AggRuntime, CalcConfig, CalcRuntime, EngineCommand, EngineId, HostSnapshot,
};
use pb_points::PointStore;

use crate::frame::{read_json, write_json};
use crate::paths::{self, IpcEndpoint};
use crate::proto::*;

const CONNECT_TIMEOUT: Duration = Duration::from_millis(250);
const IO_TIMEOUT: Duration = Duration::from_millis(800);

/// Drop-in style handle used by the UI instead of `EngineHandle::spawn`.
pub struct RemoteHandle {
    stream: Mutex<Option<TcpStream>>,
    next_id: AtomicU64,
    points: Arc<Mutex<PointStore>>,
    calc_rt: Arc<Mutex<CalcRuntime>>,
    agg_rt: Arc<Mutex<AggRuntime>>,
    pub last_status: Mutex<ServiceStatus>,
    /// `project_rev` returned by this client's own put / open calls.
    own_rev: AtomicU64,
}

impl RemoteHandle {
    /// Offline stub — UI can open without pb-service; call [`Self::reconnect`].
    pub fn disconnected() -> Self {
        Self {
            stream: Mutex::new(None),
            next_id: AtomicU64::new(1),
            points: Arc::new(Mutex::new(PointStore::new())),
            calc_rt: Arc::new(Mutex::new(CalcRuntime::default())),
            agg_rt: Arc::new(Mutex::new(AggRuntime::default())),
            last_status: Mutex::new(ServiceStatus::default()),
            own_rev: AtomicU64::new(0),
        }
    }

    /// Connect using `ipc.json` + `ipc.token` from the config dir.
    pub fn connect() -> Result<Self, String> {
        let handle = Self::disconnected();
        handle.reconnect()?;
        Ok(handle)
    }

    /// Connect to an explicit endpoint (tests; normal code uses [`RemoteHandle::connect`]).
    pub fn connect_to(ep: &IpcEndpoint, token: &str) -> Result<Self, String> {
        let handle = Self::disconnected();
        handle.connect_stream(ep, token)?;
        Ok(handle)
    }

    /// Re-read endpoint files and open a fresh hello'd socket.
    pub fn reconnect(&self) -> Result<(), String> {
        let ep = paths::read_endpoint()?;
        let token = paths::read_token()?;
        self.connect_stream(&ep, &token)
    }

    fn connect_stream(&self, ep: &IpcEndpoint, token: &str) -> Result<(), String> {
        let addr = format!("{}:{}", ep.host, ep.port);
        let sock = resolve_loopback(&addr)?;
        let stream = TcpStream::connect_timeout(&sock, CONNECT_TIMEOUT).map_err(|e| {
            format!("cannot connect to Protocol Bench service at {addr}: {e}")
        })?;
        stream.set_nodelay(true).ok();
        stream.set_read_timeout(Some(IO_TIMEOUT)).ok();
        stream.set_write_timeout(Some(IO_TIMEOUT)).ok();
        {
            let mut g = self
                .stream
                .lock()
                .map_err(|_| "IPC stream lock poisoned".to_string())?;
            *g = Some(stream);
        }
        self.call(
            METHOD_HELLO,
            serde_json::to_value(HelloParams {
                token: token.into(),
                client: "pb-ui".into(),
            })
            .unwrap_or(serde_json::Value::Null),
        )
        .inspect_err(|_e| {
            let _ = self.clear_stream();
        })?;
        Ok(())
    }

    fn clear_stream(&self) -> Result<(), String> {
        let mut g = self
            .stream
            .lock()
            .map_err(|_| "IPC stream lock poisoned".to_string())?;
        *g = None;
        Ok(())
    }

    fn call(&self, method: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let req = Request {
            id,
            method: method.into(),
            params,
        };
        let mut guard = self
            .stream
            .lock()
            .map_err(|_| "IPC stream lock poisoned".to_string())?;
        let Some(stream) = guard.as_mut() else {
            return Err("service disconnected".into());
        };
        // Transport trouble (write/read failure, id mismatch) drops the socket so the next
        // probe reconnects. An error *reply* ("not valid JSON", "unknown point") is the
        // service answering normally: the connection stays up.
        let transport = (|| {
            write_json(stream, &req)?;
            let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
            let resp: Response = read_json(&mut reader)?;
            if resp.id != id {
                return Err(format!("IPC id mismatch: sent {id}, got {}", resp.id));
            }
            Ok(resp)
        })();
        match transport {
            Ok(resp) => match resp.error {
                Some(err) => Err(err),
                None => Ok(resp.result.unwrap_or(serde_json::Value::Null)),
            },
            Err(err) => {
                *guard = None;
                Err(err)
            }
        }
    }

    /// Status with auto-reconnect when the socket is dead.
    pub fn probe_status(&self) -> Result<ServiceStatus, String> {
        match self.status() {
            Ok(st) => Ok(st),
            Err(_) => {
                self.reconnect()?;
                self.status()
            }
        }
    }

    /// Round-trip check; `Err` when the service is unreachable.
    pub fn ping(&self) -> Result<(), String> {
        self.call(METHOD_PING, serde_json::Value::Null).map(|_| ())
    }

    /// Ask the service to stop its hubs and exit. It answers before exiting.
    pub fn quit_service(&self) -> Result<(), String> {
        self.call(METHOD_QUIT, serde_json::Value::Null).map(|_| ())
    }

    /// Stop every embedded hub and disconnect every client the service is running.
    pub fn stop_all_hubs(&self) -> Result<(), String> {
        self.call(METHOD_STOP_ALL, serde_json::Value::Null).map(|_| ())
    }

    /// Service status (uptime, packs, hub state). Caches it for [`RemoteHandle::status_or_reconnect`].
    pub fn status(&self) -> Result<ServiceStatus, String> {
        let v = self.call(METHOD_STATUS, serde_json::Value::Null)?;
        let st: ServiceStatus = serde_json::from_value(v).map_err(|e| e.to_string())?;
        if let Ok(mut g) = self.last_status.lock() {
            *g = st.clone();
        }
        Ok(st)
    }

    /// Current host snapshot. Never fails: an unreachable service yields an empty snapshot so the UI keeps painting.
    pub fn snapshot(&self) -> HostSnapshot {
        match self.call(METHOD_SNAPSHOT, serde_json::Value::Null) {
            Ok(v) => serde_json::from_value(v).unwrap_or_else(|_| empty_snap()),
            Err(_) => empty_snap(),
        }
    }

    /// Send an engine command (Configure / Connect / Publish …). Fire-and-forget: errors surface in the next snapshot.
    pub fn submit(&self, id: EngineId, command: EngineCommand) {
        let _ = self.call(
            METHOD_SUBMIT,
            serde_json::to_value(SubmitParams {
                engine: id,
                command,
            })
            .unwrap_or(serde_json::Value::Null),
        );
    }

    /// Replace the calculation set the service evaluates.
    pub fn set_calcs(&self, next: Vec<CalcConfig>) {
        let _ = self.call(
            METHOD_SET_CALCS,
            serde_json::to_value(SetCalcsParams { calcs: next })
                .unwrap_or(serde_json::Value::Null),
        );
    }

    /// Replace the aggregator set the service evaluates.
    pub fn set_aggs(&self, next: Vec<AggConfig>) {
        let _ = self.call(
            METHOD_SET_AGGS,
            serde_json::to_value(SetAggsParams { aggs: next }).unwrap_or(serde_json::Value::Null),
        );
    }

    /// Local mirror of the service point store (refreshed from snapshots).
    pub fn points(&self) -> Arc<Mutex<PointStore>> {
        Arc::clone(&self.points)
    }

    /// Local mirror of calculation runtime state.
    pub fn calc_runtime(&self) -> Arc<Mutex<CalcRuntime>> {
        Arc::clone(&self.calc_rt)
    }

    /// Local mirror of aggregator runtime state.
    pub fn agg_runtime(&self) -> Arc<Mutex<AggRuntime>> {
        Arc::clone(&self.agg_rt)
    }

    /// Data logger status as JSON (`pb_historian::HistorianStatus`).
    pub fn history_status(&self) -> Result<serde_json::Value, String> {
        self.call(crate::proto::METHOD_HISTORY_STATUS, serde_json::Value::Null)
    }

    /// Start a backup of one month (`YYYY-MM`) of logged data.
    pub fn history_backup(&self, month: &str) -> Result<(), String> {
        self.call(crate::proto::METHOD_HISTORY_BACKUP, serde_json::json!({ "month": month })).map(|_| ())
    }

    /// Logged history of `points` over `[from, to)` ms, about `max` rows each.
    pub fn history_query(&self, points: &[String], from: i64, to: i64, max: usize) -> Result<serde_json::Value, String> {
        self.call(crate::proto::METHOD_HISTORY_QUERY, serde_json::json!({ "points": points, "from": from, "to": to, "max": max }))
    }

    /// The service's current project document.
    pub fn get_project_json(&self) -> Result<serde_json::Value, String> {
        self.call(METHOD_GET_PROJECT, serde_json::Value::Null)
    }

    /// Replace the service project. The service applies it (reconfigures every pack) and, when `path` is given, saves it there.
    pub fn put_project_json(
        &self,
        project: serde_json::Value,
        auto_run_hubs: bool,
        path: Option<String>,
    ) -> Result<(), String> {
        self.call(
            METHOD_PUT_PROJECT,
            serde_json::to_value(PutProjectParams {
                project,
                auto_run_hubs,
                path,
            })
            .map_err(|e| e.to_string())?,
        )
        .map(|v| self.note_rev(&v))
    }

    /// Ask the service to load a project file from its own disk and apply it.
    pub fn open_project(&self, path: &str, auto_run_hubs: bool) -> Result<(), String> {
        self.call(
            METHOD_OPEN_PROJECT,
            serde_json::to_value(OpenProjectParams {
                path: path.into(),
                auto_run_hubs,
            })
            .map_err(|e| e.to_string())?,
        )
        .map(|v| self.note_rev(&v))
    }

    /// Remember the project revision a put / open reply carried.
    fn note_rev(&self, reply: &serde_json::Value) {
        if let Some(rev) = reply.get("rev").and_then(|r| r.as_u64()) {
            self.own_rev.fetch_max(rev, Ordering::SeqCst);
        }
    }

    /// True when the service's project changed since this client last put or opened it
    /// (for example an MCP agent edited it).
    pub fn project_changed_elsewhere(&self, st: &ServiceStatus) -> bool {
        st.project_rev > self.own_rev.load(Ordering::SeqCst)
    }

    /// Accept the service's current revision as seen (after reloading it).
    pub fn accept_rev(&self, rev: u64) {
        self.own_rev.fetch_max(rev, Ordering::SeqCst);
    }

    /// Seed the service point store with saved short-id bindings and the next sequence number.
    pub fn import_bindings(
        &self,
        points: Vec<PointBindingWire>,
        next_point_seq: u64,
    ) -> Result<(), String> {
        self.call(
            METHOD_IMPORT_BINDINGS,
            serde_json::to_value(ImportBindingsParams {
                points,
                next_point_seq,
            })
            .map_err(|e| e.to_string())?,
        )
        .map(|_| ())
    }

    /// No-op join — service outlives the UI.
    pub fn shutdown(&mut self) {}
}

fn resolve_loopback(addr: &str) -> Result<SocketAddr, String> {
    let mut addrs = addr
        .to_socket_addrs()
        .map_err(|e| format!("resolve {addr}: {e}"))?;
    addrs
        .next()
        .ok_or_else(|| format!("resolve {addr}: no addresses"))
}

fn empty_snap() -> HostSnapshot {
    HostSnapshot {
        thread_name: "disconnected".into(),
        alive: false,
        ticks: 0,
        uptime_ms: 0,
        slots: Vec::new(),
        modules_dir: String::new(),
        packs_loaded: Vec::new(),
        point_count: 0,
        points: Vec::new(),
    }
}

impl Drop for RemoteHandle {
    fn drop(&mut self) {
        // Leave the service running; just close the TCP socket.
        if let Ok(mut s) = self.stream.lock() {
            if let Some(ref mut stream) = *s {
                let _ = stream.flush();
            }
            *s = None;
        }
    }
}
