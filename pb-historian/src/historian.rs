//! The running logger: decides which updates become samples, writes them on its own thread,
//! runs tier maintenance and the monthly backup, and answers history queries.
//!
//! * [`Historian::offer`] is called for every point update (cheap: a map lookup and, when a
//!   sample is due, a channel send). It never touches the disk.
//! * A writer thread owns the write connection: it batches samples (one transaction a
//!   second), repeats flat values every `interval_secs`, and runs maintenance every minute.
//! * Queries use a second, read-only connection, so a chart never waits for a write.
//! * A backup runs on a thread of its own with its own connection.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::backup::{export_month, previous_month};
use crate::store::Store;
use crate::{HistorianStatus, LogSource, LoggedPoint, LoggingConfig, PointLog};

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Per logged point: its settings and what was last seen / logged.
struct Filter {
    cfg: PointLog,
    source: LogSource,
    last_logged: Option<(i64, f64)>,
    last_seen: Option<f64>,
}

enum Msg {
    Sample(String, i64, f64),
    BackupDone(String),
    Shutdown,
}

/// The open project database.
struct Open {
    db: PathBuf,
    stem: String,
    backup_dir: PathBuf,
    tx: Sender<Msg>,
    reader: Mutex<Store>,
    join: Option<JoinHandle<()>>,
}

struct Inner {
    cfg: Mutex<LoggingConfig>,
    filters: Mutex<HashMap<String, Filter>>,
    open: Mutex<Option<Open>>,
    status: Mutex<HistorianStatus>,
    backup_running: AtomicBool,
    written: AtomicU64,
    /// Display label per point id, written into CSV exports and backups.
    labels: Mutex<HashMap<String, String>>,
}

/// Cheap to clone; every clone is the same logger.
#[derive(Clone)]
pub struct Historian {
    inner: Arc<Inner>,
}

impl Default for Historian {
    fn default() -> Self {
        Self::new()
    }
}

impl Historian {
    /// A logger with no database open yet (offers are ignored until [`Historian::open`]).
    pub fn new() -> Historian {
        Historian {
            inner: Arc::new(Inner {
                cfg: Mutex::new(LoggingConfig::default()),
                filters: Mutex::new(HashMap::new()),
                open: Mutex::new(None),
                status: Mutex::new(HistorianStatus::default()),
                backup_running: AtomicBool::new(false),
                written: AtomicU64::new(0),
                labels: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// Switch to the database at `db` (closing the previous one). `stem` names backup files;
    /// `backup_dir` is where backups go when the config names no folder.
    pub fn open(&self, db: &Path, stem: &str, backup_dir: &Path) -> Result<(), String> {
        if self.inner.open.lock().map(|o| o.as_ref().is_some_and(|o| o.db == db)).unwrap_or(false) {
            return Ok(());
        }
        self.close();
        let writer = Store::open(db)?;
        let reader = Store::open(db)?;
        let (tx, rx) = mpsc::channel();
        let inner = Arc::clone(&self.inner);
        let join = std::thread::Builder::new()
            .name("pb-historian".into())
            .spawn(move || writer_loop(inner, writer, rx))
            .map_err(|e| e.to_string())?;
        if let Ok(mut f) = self.inner.filters.lock() {
            for flt in f.values_mut() {
                flt.last_logged = None;
                flt.last_seen = None;
            }
        }
        if let Ok(mut st) = self.inner.status.lock() {
            *st = HistorianStatus { db_path: db.display().to_string(), ..HistorianStatus::default() };
        }
        if let Ok(mut o) = self.inner.open.lock() {
            *o = Some(Open { db: db.to_path_buf(), stem: stem.to_string(), backup_dir: backup_dir.to_path_buf(), tx, reader: Mutex::new(reader), join: Some(join) });
        }
        self.refresh_status();
        Ok(())
    }

    /// Flush and close the database (pending samples are written first).
    pub fn close(&self) {
        let open = self.inner.open.lock().ok().and_then(|mut o| o.take());
        if let Some(mut o) = open {
            let _ = o.tx.send(Msg::Shutdown);
            if let Some(j) = o.join.take() {
                let _ = j.join();
            }
        }
    }

    /// Point display labels (custom or automatic) for exports. Points without one are left out.
    pub fn set_labels<I: IntoIterator<Item = (String, String)>>(&self, labels: I) {
        if let Ok(mut l) = self.inner.labels.lock() {
            *l = labels.into_iter().filter(|(_, v)| !v.trim().is_empty()).collect();
        }
    }

    fn labels(&self) -> HashMap<String, String> {
        self.inner.labels.lock().map(|l| l.clone()).unwrap_or_default()
    }

    /// New settings plus the points dashboards chart. Manual settings win over dashboard ones.
    pub fn configure(&self, cfg: LoggingConfig, dashboard_points: &[String]) {
        let cfg = cfg.sanitized();
        let mut want: HashMap<String, (PointLog, LogSource)> = HashMap::new();
        for p in dashboard_points {
            want.insert(p.clone(), (cfg.dashboard_defaults, LogSource::Dashboard));
        }
        for (p, c) in &cfg.points {
            want.insert(p.clone(), (*c, LogSource::Manual));
        }
        if let Ok(mut f) = self.inner.filters.lock() {
            f.retain(|k, _| want.contains_key(k));
            for (k, (c, src)) in want {
                let e = f.entry(k).or_insert(Filter { cfg: c, source: src, last_logged: None, last_seen: None });
                e.cfg = c;
                e.source = src;
            }
        }
        if let Ok(mut c) = self.inner.cfg.lock() {
            *c = cfg;
        }
        self.refresh_status();
    }

    /// Points logged right now, sorted by id.
    pub fn logged(&self) -> Vec<LoggedPoint> {
        let mut v: Vec<LoggedPoint> = self
            .inner
            .filters
            .lock()
            .map(|f| f.iter().map(|(k, x)| LoggedPoint { id: k.clone(), source: x.source, cfg: x.cfg }).collect())
            .unwrap_or_default();
        v.sort_by(|a, b| a.id.cmp(&b.id));
        v
    }

    /// A point update. `value` None = not numeric or bad quality (the point stops repeating
    /// until a good value arrives).
    pub fn offer(&self, point: &str, ts: i64, value: Option<f64>) {
        let due = {
            let Ok(mut f) = self.inner.filters.lock() else { return };
            let Some(flt) = f.get_mut(point) else { return };
            match value.filter(|v| v.is_finite()) {
                None => {
                    flt.last_seen = None;
                    None
                }
                Some(v) => {
                    flt.last_seen = Some(v);
                    let due = match flt.last_logged {
                        None => true,
                        Some((lt, lv)) => {
                            let moved = if flt.cfg.deadband > 0.0 { (v - lv).abs() > flt.cfg.deadband } else { v != lv };
                            moved || ts - lt >= flt.cfg.interval_secs as i64 * 1000
                        }
                    };
                    if due {
                        flt.last_logged = Some((ts, v));
                        Some(v)
                    } else {
                        None
                    }
                }
            }
        };
        if let Some(v) = due {
            if !self.enabled() {
                return;
            }
            if let Ok(o) = self.inner.open.lock() {
                if let Some(o) = o.as_ref() {
                    let _ = o.tx.send(Msg::Sample(point.to_string(), ts, v));
                }
            }
        }
    }

    fn enabled(&self) -> bool {
        self.inner.cfg.lock().map(|c| c.enabled).unwrap_or(false)
    }

    /// Flat values: re-log every point whose last sample is older than its interval.
    fn heartbeat(&self, now: i64) -> Vec<(String, i64, f64)> {
        let mut out = Vec::new();
        if let Ok(mut f) = self.inner.filters.lock() {
            for (k, flt) in f.iter_mut() {
                if let (Some(v), Some((lt, _))) = (flt.last_seen, flt.last_logged) {
                    if now - lt >= flt.cfg.interval_secs as i64 * 1000 {
                        flt.last_logged = Some((now, v));
                        out.push((k.clone(), now, v));
                    }
                }
            }
        }
        out
    }

    /// History of `points` over `[from, to)` (ms), about `max` rows each:
    /// `{"point": [[ms, value], …], …}`. Points with no stored data come back empty.
    pub fn query(&self, points: &[String], from: i64, to: i64, max: usize) -> Value {
        let mut out = serde_json::Map::new();
        let now = now_ms();
        if let Ok(o) = self.inner.open.lock() {
            if let Some(Ok(mut r)) = o.as_ref().map(|o| o.reader.lock()) {
                for p in points {
                    let rows = r.query(p, from, to, max, now).unwrap_or_default();
                    out.insert(p.clone(), Value::Array(rows.into_iter().map(|(t, v)| json!([t, v])).collect()));
                }
            }
        }
        Value::Object(out)
    }

    /// Full-resolution samples as CSV (`time_utc,epoch_ms,point,label,value`), at most `cap` rows.
    pub fn csv(&self, points: &[String], from: i64, to: i64, cap: usize) -> String {
        let mut s = String::from("time_utc,epoch_ms,point,label,value\n");
        let labels = self.labels();
        let mut left = cap;
        if let Ok(o) = self.inner.open.lock() {
            if let Some(Ok(mut r)) = o.as_ref().map(|o| o.reader.lock()) {
                for p in points {
                    let Some(tag) = r.tag(p) else { continue };
                    let rows = r.samples_tag(tag, from, to, left).unwrap_or_default();
                    left -= rows.len();
                    let name = crate::backup::csv_field(p);
                    let label = crate::backup::csv_field(labels.get(p).map(String::as_str).unwrap_or(""));
                    for (t, v) in rows {
                        let iso = chrono::DateTime::from_timestamp_millis(t).map(|d| d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()).unwrap_or_default();
                        s.push_str(&format!("{iso},{t},{name},{label},{v}\n"));
                    }
                }
            }
        }
        s
    }

    /// A JSON request from a pack (`{"op":"query"|"csv", "points":[…], "from":ms, "to":ms,
    /// "max":n}`). Query answers are JSON; CSV answers are the CSV text.
    pub fn handle_request(&self, req: &str) -> String {
        let Ok(v) = serde_json::from_str::<Value>(req) else { return "{}".into() };
        let points: Vec<String> = v["points"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).take(64).collect()).unwrap_or_default();
        let to = v["to"].as_i64().filter(|t| *t > 0).unwrap_or_else(|| now_ms() + 1);
        let from = v["from"].as_i64().unwrap_or(to - 3_600_000).min(to);
        match v["op"].as_str() {
            Some("csv") => self.csv(&points, from, to, 2_000_000),
            _ => self.query(&points, from, to, v["max"].as_u64().unwrap_or(1000) as usize).to_string(),
        }
    }

    /// Back up one month (`YYYY-MM`) now, on a background thread. Err if one is running.
    pub fn backup_now(&self, month: &str) -> Result<(), String> {
        crate::backup::month_bounds(month).ok_or_else(|| format!("'{month}' is not a month (YYYY-MM)"))?;
        self.start_backup(month.to_string())
    }

    fn start_backup(&self, month: String) -> Result<(), String> {
        let (db, stem, dir, tx) = {
            let o = self.inner.open.lock().map_err(|_| "busy".to_string())?;
            let o = o.as_ref().ok_or("no project database open")?;
            (o.db.clone(), o.stem.clone(), self.backup_dir_of(o), o.tx.clone())
        };
        let formats = self.inner.cfg.lock().map(|c| c.backup.formats.clone()).unwrap_or_default();
        if formats.is_empty() {
            return Err("no backup format chosen".into());
        }
        if self.inner.backup_running.swap(true, Ordering::SeqCst) {
            return Err("a backup is already running".into());
        }
        self.set_backup_state(format!("backing up {month}…"));
        let me = self.clone();
        std::thread::Builder::new()
            .name("pb-historian-backup".into())
            .spawn(move || {
                let r = export_month(&db, &month, &formats, &dir, &stem, &me.labels());
                me.set_backup_state(match &r {
                    Ok((files, _)) if files.is_empty() => format!("{month}: no data to back up"),
                    Ok((files, n)) => format!("{month}: {n} samples → {} file{}", files.len(), if files.len() == 1 { "" } else { "s" }),
                    Err(e) => format!("{month}: backup failed: {e}"),
                });
                if r.is_ok() {
                    let _ = tx.send(Msg::BackupDone(month));
                }
                me.inner.backup_running.store(false, Ordering::SeqCst);
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn backup_dir_of(&self, o: &Open) -> PathBuf {
        let d = self.inner.cfg.lock().map(|c| c.backup.dir.trim().to_string()).unwrap_or_default();
        if d.is_empty() {
            o.backup_dir.clone()
        } else {
            PathBuf::from(d)
        }
    }

    fn set_backup_state(&self, s: String) {
        if let Ok(mut st) = self.inner.status.lock() {
            st.backup_state = s;
        }
    }

    fn set_error(&self, e: String) {
        if let Ok(mut st) = self.inner.status.lock() {
            st.last_error = e;
        }
    }

    /// Re-read sizes and spans (done each maintenance pass; cheap enough on demand).
    fn refresh_status(&self) {
        let (bytes, span, last, dir) = {
            let Ok(o) = self.inner.open.lock() else { return };
            match o.as_ref() {
                Some(o) => match o.reader.lock() {
                    Ok(r) => (r.used_bytes(), r.span(), r.meta("last_backup").unwrap_or_default(), self.backup_dir_of(o).display().to_string()),
                    Err(_) => return,
                },
                None => (0, (0, 0), String::new(), String::new()),
            }
        };
        let logged = self.logged();
        let enabled = self.enabled();
        if let Ok(mut st) = self.inner.status.lock() {
            st.db_bytes = bytes;
            st.oldest_ms = span.0;
            st.newest_ms = span.1;
            st.last_backup = last;
            st.backup_dir = dir;
            st.logged = logged;
            st.enabled = enabled;
        }
    }

    pub fn status(&self) -> HistorianStatus {
        let mut st = self.inner.status.lock().map(|s| s.clone()).unwrap_or_default();
        st.samples_written = self.inner.written.load(Ordering::Relaxed);
        st
    }
}

fn writer_loop(inner: Arc<Inner>, mut store: Store, rx: Receiver<Msg>) {
    let h = Historian { inner };
    let mut batch: Vec<(String, i64, f64)> = Vec::new();
    let mut next_flush = Instant::now() + Duration::from_secs(1);
    // First maintenance soon after opening (catches up after downtime), then every minute.
    let mut next_maint = Instant::now() + Duration::from_secs(5);
    let mut next_ckpt = Instant::now() + Duration::from_secs(3600);
    let flush = |store: &mut Store, batch: &mut Vec<(String, i64, f64)>| {
        if batch.is_empty() {
            return;
        }
        match store.insert(batch) {
            Ok(n) => {
                h.inner.written.fetch_add(n as u64, Ordering::Relaxed);
            }
            Err(e) => h.set_error(format!("write: {e}")),
        }
        batch.clear();
    };
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(Msg::Sample(p, t, v)) => batch.push((p, t, v)),
            Ok(Msg::BackupDone(month)) => {
                if store.meta("last_backup").is_none_or(|l| l < month) {
                    let _ = store.set_meta("last_backup", &month);
                }
            }
            Ok(Msg::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                flush(&mut store, &mut batch);
                store.checkpoint();
                return;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = Instant::now();
        if now >= next_flush || batch.len() >= 20_000 {
            next_flush = now + Duration::from_secs(1);
            if h.enabled() {
                batch.extend(h.heartbeat(now_ms()));
            }
            flush(&mut store, &mut batch);
        }
        if now >= next_maint {
            next_maint = now + Duration::from_secs(60);
            let cfg = h.inner.cfg.lock().map(|c| c.clone()).unwrap_or_default();
            match store.maintain(now_ms(), &cfg) {
                Ok(()) => h.set_error(String::new()),
                Err(e) => h.set_error(format!("maintenance: {e}")),
            }
            if cfg.backup.enabled {
                let month = previous_month(now_ms());
                if store.meta("last_backup").is_none_or(|l| l < month) && !h.inner.backup_running.load(Ordering::SeqCst) {
                    let _ = h.start_backup(month);
                }
            }
            h.refresh_status();
        }
        if now >= next_ckpt {
            next_ckpt = now + Duration::from_secs(3600);
            store.checkpoint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pb-hist-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn deadband_interval_and_sources() {
        let h = Historian::new();
        let mut cfg = LoggingConfig::default();
        cfg.points.insert("m".into(), PointLog { deadband: 1.0, interval_secs: 10 });
        cfg.points.insert("both".into(), PointLog { deadband: 0.0, interval_secs: 5 });
        h.configure(cfg, &["d".to_string(), "both".to_string()]);
        let logged = h.logged();
        assert_eq!(logged.iter().map(|l| (l.id.as_str(), l.source)).collect::<Vec<_>>(), vec![("both", LogSource::Manual), ("d", LogSource::Dashboard), ("m", LogSource::Manual)]);
        // Without a database nothing is sent, but the filter still tracks what is due.
        let f = |h: &Historian, p: &str| h.inner.filters.lock().unwrap()[p].last_logged;
        h.offer("m", 0, Some(10.0));
        assert_eq!(f(&h, "m"), Some((0, 10.0)));
        h.offer("m", 1000, Some(10.5)); // inside the deadband
        assert_eq!(f(&h, "m"), Some((0, 10.0)));
        h.offer("m", 2000, Some(11.5));
        assert_eq!(f(&h, "m"), Some((2000, 11.5)));
        h.offer("m", 12_000, Some(11.5)); // interval elapsed
        assert_eq!(f(&h, "m"), Some((12_000, 11.5)));
        h.offer("unlogged", 0, Some(1.0));
        // Heartbeat repeats flat values, but not after a bad-quality update.
        assert_eq!(h.heartbeat(22_000).len(), 1);
        h.offer("m", 23_000, None);
        assert!(h.heartbeat(60_000).is_empty());
        // Dropping a point from the config stops logging it.
        h.configure(LoggingConfig::default(), &[]);
        assert!(h.logged().is_empty());
    }

    #[test]
    fn logs_queries_and_backs_up_end_to_end() {
        let dir = tmp("e2e");
        let h = Historian::new();
        h.open(&dir.join("h.db"), "Plant", &dir.join("backups")).unwrap();
        let mut cfg = LoggingConfig::default();
        cfg.points.insert("p".into(), PointLog::default());
        cfg.backup.formats = vec![crate::BackupFormat::Csv];
        h.configure(cfg, &[]);
        let t0 = now_ms() - 10_000;
        for i in 0..10 {
            h.offer("p", t0 + i * 1000, Some(i as f64));
        }
        // Wait for the writer's one-second flush.
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let q = h.query(&["p".into()], t0, t0 + 20_000, 100);
            if q["p"].as_array().map(|a| a.len()) == Some(10) {
                assert_eq!(q["p"][9], json!([t0 + 9000, 9.0]));
                break;
            }
            assert!(Instant::now() < end, "samples never landed: {q}");
            std::thread::sleep(Duration::from_millis(100));
        }
        let csv = h.handle_request(&json!({"op": "csv", "points": ["p"], "from": t0, "to": t0 + 20_000}).to_string());
        assert_eq!(csv.lines().count(), 11);
        assert!(h.status().samples_written >= 10);
        // Back up the current month by hand.
        let month = crate::backup::month_label(t0);
        h.backup_now(&month).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while !dir.join("backups").join(format!("Plant-{month}.csv")).is_file() {
            assert!(Instant::now() < end, "backup never written: {}", h.status().backup_state);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(h.backup_now("nope").is_err());
        // Reopening the same file keeps the data.
        h.close();
        h.open(&dir.join("h.db"), "Plant", &dir.join("backups")).unwrap();
        assert_eq!(h.query(&["p".into()], t0, t0 + 20_000, 100)["p"].as_array().unwrap().len(), 10);
        h.close();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
