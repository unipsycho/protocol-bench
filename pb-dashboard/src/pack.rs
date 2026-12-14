//! Dashboard pack worker.

use std::collections::BTreeMap;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use pb_dash_model::{PointState, ServerMsg};
use pb_extkit::{now_ms, ConnExt, LinkCtx, Val};
use pb_webserve::{Asset, Incoming, Request, Response};
use serde_json::{Map, Value};
use tungstenite::{Message, WebSocket};

use crate::store::{History, Store};

pub struct PackState(pub pb_extkit::ExtPack);

/// The browser app. Rebuild with `scripts/build-dashboard.sh`.
static ASSETS: &[Asset] = &[
    Asset { path: "/index.html", content_type: "text/html; charset=utf-8", bytes: include_bytes!("../dist/index.html") },
    Asset { path: "/pb-dash-web.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../dist/pb-dash-web.js") },
    Asset { path: "/pb-dash-web_bg.wasm", content_type: "application/wasm", bytes: include_bytes!("../dist/pb-dash-web_bg.wasm") },
];

pub fn endpoint(c: &Map<String, Value>) -> String {
    format!("http://{}:{}/", c.s("host", "0.0.0.0"), c.n("port", 8780.0) as u16)
}

pub fn check(c: &Map<String, Value>) -> Result<(), String> {
    let p = c.n("port", 8780.0);
    if !(1.0..=65535.0).contains(&p) {
        return Err(format!("port {p} out of range"));
    }
    Ok(())
}

/// What a browser sees of one point.
fn point_state(ctx: &LinkCtx, name: &str, value: &str) -> Option<PointState> {
    if value.trim().is_empty() {
        return None;
    }
    let units = ctx.outputs_for(name).map(|b| b.text("units")).find(|u| !u.is_empty()).unwrap_or_default();
    let label = ctx.outputs_for(name).map(|b| b.text("label")).find(|l| !l.is_empty()).unwrap_or_default();
    Some(PointState { v: Val::parse_text(value).to_json(), q: 0, ts: now_ms(), u: units, l: label })
}

/// Every exposed point (Output binds only) with a value so far.
fn snapshot(ctx: &LinkCtx, title: &str) -> ServerMsg {
    let mut points = BTreeMap::new();
    for b in &ctx.outputs {
        if let Some(v) = ctx.latest.get(&b.point) {
            if let Some(s) = point_state(ctx, &b.point, v) {
                points.insert(b.point.clone(), s);
            }
        }
    }
    ServerMsg::Snap { title: title.to_string(), points }
}

/// State shared by the worker and the HTTP threads of one connection.
pub struct Shared {
    pub title: String,
    /// False = layouts are read-only (kiosk displays).
    pub allow_edit: bool,
    pub store: Mutex<Store>,
    pub history: Mutex<History>,
    /// Host callbacks (data logger queries); `None` in tests without a host.
    pub host: Option<pb_abi::HostRef>,
    /// Points a browser may see: the connection's Output binds.
    pub allowed: Vec<String>,
    /// Display label per allowed point (from the service), for CSV exports.
    pub labels: std::collections::HashMap<String, String>,
    /// Span a history request without `from` covers (the in-memory history length).
    pub default_span_ms: i64,
    /// Bumped on every saved-layout change; the worker tells open pages to reload.
    pub layout_rev: AtomicU64,
}

/// Quote a CSV field when it holds a comma, quote or newline.
fn pb_historian_csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

/// `points`, `from`, `to` of a history request. Only Output-bound points are answered.
/// `since` (older pages) is the same as `from`; `to` defaults to now.
fn history_args(req: &Request, sh: &Shared) -> (Vec<String>, i64, i64) {
    let points: Vec<String> = req
        .query_param("points")
        .map(|p| p.split(',').filter(|p| !p.is_empty() && sh.allowed.iter().any(|a| a == p)).take(32).map(str::to_string).collect())
        .unwrap_or_default();
    let to = req.query_param("to").and_then(|v| v.parse().ok()).filter(|t: &i64| *t > 0).unwrap_or(now_ms() as i64 + 1);
    let from = req.query_param("from").or_else(|| req.query_param("since")).and_then(|v| v.parse().ok()).filter(|f: &i64| *f > 0).unwrap_or(to - sh.default_span_ms).min(to);
    (points, from, to)
}

fn route(req: &Request, sh: &Shared) -> Response {
    let json = |v: Value| Response::json(200, v.to_string());
    if let Some(name) = req.path.strip_prefix("/api/dashboards/") {
        return match req.method.as_str() {
            "GET" | "HEAD" => match sh.store.lock().ok().and_then(|s| s.get(name)) {
                Some(text) => Response::json(200, text),
                None => Response::not_found(),
            },
            "PUT" => {
                if !sh.allow_edit {
                    return Response::text(403, "This dashboard is read-only");
                }
                let text = String::from_utf8_lossy(&req.body).into_owned();
                match sh.store.lock().map_err(|_| "busy".to_string()).and_then(|mut s| s.put(name, &text)) {
                    Ok(()) => {
                        sh.layout_rev.fetch_add(1, Ordering::SeqCst);
                        Response::json(200, r#"{"ok":true}"#)
                    }
                    Err(e) => Response::bad_request(&e),
                }
            }
            "DELETE" => {
                if !sh.allow_edit {
                    return Response::text(403, "This dashboard is read-only");
                }
                if sh.store.lock().map(|mut s| s.delete(name)).unwrap_or(false) {
                    sh.layout_rev.fetch_add(1, Ordering::SeqCst);
                    Response::json(200, r#"{"ok":true}"#)
                } else {
                    Response::not_found()
                }
            }
            _ => Response::method_not_allowed(),
        };
    }
    if req.method != "GET" && req.method != "HEAD" {
        return Response::method_not_allowed();
    }
    match req.path.as_str() {
        "/api/health" => json(serde_json::json!({"ok": true, "title": sh.title})),
        "/api/dashboards" => {
            let names = sh.store.lock().map(|s| s.list()).unwrap_or_default();
            json(serde_json::json!({"names": names, "title": sh.title, "can_edit": sh.allow_edit}))
        }
        "/api/history" => {
            let (points, from, to) = history_args(req, sh);
            let max = req.query_param("max").and_then(|v| v.parse().ok()).unwrap_or(600usize).clamp(4, 5000);
            // The service's data logger first; points it does not log (or a host without one)
            // fall back to the rolling in-memory history.
            let logged: Value = sh
                .host
                .and_then(|h| h.history_query(&serde_json::json!({"op": "query", "points": points, "from": from, "to": to, "max": max}).to_string()))
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or(Value::Null);
            let mut out = serde_json::Map::new();
            if let Ok(h) = sh.history.lock() {
                for p in &points {
                    match logged.get(p).and_then(|v| v.as_array()).filter(|a| !a.is_empty()) {
                        Some(rows) => out.insert(p.clone(), Value::Array(rows.clone())),
                        None => {
                            let rows = h.query(p, from.max(0) as u64, max).into_iter().filter(|(t, _)| (*t as i64) < to).map(|(t, v)| serde_json::json!([t, v])).collect();
                            out.insert(p.clone(), Value::Array(rows))
                        }
                    };
                }
            }
            json(Value::Object(out))
        }
        "/api/history.csv" => {
            let (points, from, to) = history_args(req, sh);
            let csv = sh.host.and_then(|h| h.history_query(&serde_json::json!({"op": "csv", "points": points, "from": from, "to": to}).to_string()));
            let csv = match csv.filter(|c| c.lines().count() > 1) {
                Some(c) => c,
                None => {
                    // No logger data: export what the in-memory history holds.
                    let mut s = String::from("time_utc,epoch_ms,point,label,value\n");
                    if let Ok(h) = sh.history.lock() {
                        for p in &points {
                            let label = pb_historian_csv_field(sh.labels.get(p).map(String::as_str).unwrap_or(""));
                            for (t, v) in h.query(p, from.max(0) as u64, usize::MAX) {
                                if (t as i64) < to {
                                    s.push_str(&format!(",{t},{p},{label},{v}\n"));
                                }
                            }
                        }
                    }
                    s
                }
            };
            let name: String = sh.title.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
            Response::new(200, "text/csv; charset=utf-8", csv).with_header("Content-Disposition", &format!("attachment; filename=\"{name}-history.csv\""))
        }
        p => pb_webserve::serve_asset(ASSETS, p),
    }
}

/// How often the layout directory is checked for files changed outside this server.
const LAYOUT_POLL: Duration = Duration::from_secs(2);

pub fn run(mut ctx: LinkCtx) {
    let host = ctx.conn.s("host", "0.0.0.0");
    let port = ctx.conn.n("port", 8780.0) as u16;
    let title = ctx.conn.s("title", "Dashboard");
    let every = ctx.output_interval(Duration::from_millis(250));
    let dir = Some(ctx.conn.s("data_dir", "")).filter(|d| !d.is_empty()).map(PathBuf::from);
    let shared = Arc::new(Shared {
        title: title.clone(),
        allow_edit: !matches!(ctx.conn.get("allow_edit"), Some(Value::Bool(false))),
        store: Mutex::new(Store::new(dir)),
        history: Mutex::new(History::new(ctx.conn.n("history_minutes", 60.0) as u32, 1000)),
        host: Some(ctx.host),
        allowed: ctx.outputs.iter().map(|b| b.point.clone()).collect(),
        labels: ctx.outputs.iter().filter(|b| !b.text("label").is_empty()).map(|b| (b.point.clone(), b.text("label"))).collect(),
        default_span_ms: ctx.conn.n("history_minutes", 60.0).max(1.0) as i64 * 60_000,
        layout_rev: AtomicU64::new(0),
    });
    // Layout files edited outside this server (another tool, a restore) count as changes too.
    let mut disk_sig = shared.store.lock().ok().and_then(|s| s.disk_signature());
    let mut disk_checked = Instant::now();
    let mut sent_rev = 0u64;
    while !ctx.stopped() {
        let listener = match TcpListener::bind((host.as_str(), port)) {
            Ok(l) => l,
            Err(e) => {
                ctx.down(format!("bind {host}:{port}: {e}"));
                if !pb_extkit::sleep_stop(&ctx.stop, Duration::from_secs(2)) {
                    return;
                }
                continue;
            }
        };
        let _ = listener.set_nonblocking(true);
        ctx.up(format!("serving http://{host}:{port}/"));
        let mut peers: Vec<WebSocket<TcpStream>> = Vec::new();
        let (joined_tx, joined_rx) = mpsc::channel::<WebSocket<TcpStream>>();
        let mut pending: Vec<String> = Vec::new();
        let mut next = Instant::now();
        while !ctx.stopped() {
            while let Ok((s, _)) = listener.accept() {
                let tx = joined_tx.clone();
                let shared = shared.clone();
                // Classification and the WS handshake happen off this thread so a slow client
                // can't stall the live feed.
                std::thread::spawn(move || {
                    let _ = s.set_nonblocking(false);
                    match pb_webserve::classify(s, Duration::from_secs(3)) {
                        Incoming::WebSocket(s) => {
                            if let Ok(ws) = tungstenite::accept(s) {
                                let _ = tx.send(ws);
                            }
                        }
                        Incoming::Http(req, mut s) => {
                            let _ = pb_webserve::respond(&mut s, route(&req, &shared));
                        }
                        Incoming::Dropped => {}
                    }
                });
            }
            while let Ok(mut ws) = joined_rx.try_recv() {
                let _ = ws.get_ref().set_read_timeout(Some(Duration::from_millis(5)));
                let snap = serde_json::to_string(&snapshot(&ctx, &title)).unwrap_or_default();
                if ws.send(Message::text(snap)).is_ok() {
                    peers.push(ws);
                }
            }
            // Drop closed peers; browsers send nothing yet (control writes come in phase 5).
            peers.retain_mut(|ws| loop {
                match ws.read() {
                    Ok(Message::Close(_)) => return false,
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return true,
                    Err(_) => return false,
                }
            });
            let n = peers.len() as u64;
            ctx.status(|s| {
                s.peers = Some(n);
                s.state = format!("serving http://{host}:{port}/ — {n} viewer{}", if n == 1 { "" } else { "s" });
            });
            let got = ctx.wait_writes(Duration::from_millis(20));
            if !got.is_empty() {
                let mut points = BTreeMap::new();
                for (p, v) in &got {
                    if ctx.outputs_for(p).next().is_some() {
                        if let Some(s) = point_state(&ctx, p, v) {
                            if let (Some(x), Ok(mut h)) = (Val::parse_text(v).as_f64(), shared.history.lock()) {
                                h.record(p, s.ts, x);
                            }
                            points.insert(p.clone(), s);
                        }
                    }
                }
                if !points.is_empty() {
                    // Latest value per point wins within a batch (BTreeMap insert order = arrival).
                    pending.push(serde_json::to_string(&ServerMsg::Chg { points }).unwrap_or_default());
                }
            }
            if disk_checked.elapsed() >= LAYOUT_POLL {
                disk_checked = Instant::now();
                let sig = shared.store.lock().ok().and_then(|s| s.disk_signature());
                if sig != disk_sig {
                    disk_sig = sig;
                    shared.layout_rev.fetch_add(1, Ordering::SeqCst);
                }
            }
            let rev = shared.layout_rev.load(Ordering::SeqCst);
            if rev != sent_rev {
                sent_rev = rev;
                // Our own saves change the files too: take the new signature so they count once.
                disk_sig = shared.store.lock().ok().and_then(|s| s.disk_signature());
                let m = serde_json::to_string(&ServerMsg::Layouts { rev }).unwrap_or_default();
                peers.retain_mut(|ws| ws.send(Message::text(m.clone())).is_ok());
            }
            if !pending.is_empty() && Instant::now() >= next {
                next = Instant::now() + every;
                let msgs = std::mem::take(&mut pending);
                peers.retain_mut(|ws| msgs.iter().all(|m| ws.send(Message::text(m.clone())).is_ok()));
                ctx.status(|s| s.tx += msgs.len() as u64);
            }
        }
        for mut ws in peers {
            let _ = ws.close(None);
        }
    }
}

pb_extkit::ext_pack_impl!(PackState, b"dashboard\0", b"Dashboard\0", "dashboard", run, endpoint, check);
pb_abi::export_pack!(PackState);

#[cfg(test)]
mod tests {
    use super::*;
    use pb_extkit::{testhost, ExtPack};
    use std::io::{Read, Write};

    fn http(port: u16, method: &str, path: &str, body: &str) -> (u16, String) {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(format!("{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        let status = out.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        (status, out.split("\r\n\r\n").nth(1).unwrap_or("").to_string())
    }

    fn http_get(port: u16, path: &str) -> Vec<u8> {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).unwrap();
        let mut out = Vec::new();
        c.read_to_end(&mut out).unwrap();
        out
    }

    fn started_with(extra: Value, outputs: &str) -> (u16, ExtPack) {
        let (_log, host) = testhost::host();
        let port = testhost::free_port();
        let mut conn = serde_json::json!({"id":"d","host":"127.0.0.1","port":port,"title":"Pumps"});
        for (k, v) in extra.as_object().unwrap() {
            conn[k] = v.clone();
        }
        let mut p = ExtPack::new(host, "dashboard", run, endpoint, check);
        p.configure(
            &serde_json::json!({
                "connections":[conn],
                "outputs":[{"connection":"d","interval_secs":0.05,"binds":serde_json::from_str::<Value>(outputs).unwrap()}]
            })
            .to_string(),
        )
        .unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < end, "server never listened");
            std::thread::sleep(Duration::from_millis(20));
        }
        (port, p)
    }

    fn started(outputs: &str) -> (u16, ExtPack) {
        started_with(serde_json::json!({}), outputs)
    }

    #[test]
    fn serves_the_app_and_health() {
        let (port, _p) = started("[]");
        let index = String::from_utf8_lossy(&http_get(port, "/")).into_owned();
        assert!(index.starts_with("HTTP/1.1 200") && index.contains("pb-dash-web"), "{}", &index[..index.len().min(300)]);
        let wasm = http_get(port, "/pb-dash-web_bg.wasm");
        assert!(wasm.starts_with(b"HTTP/1.1 200") && wasm.windows(5).any(|w| w == b"\0asm\x01"));
        assert!(String::from_utf8_lossy(&http_get(port, "/api/health")).contains(r#""title":"Pumps""#));
        assert!(String::from_utf8_lossy(&http_get(port, "/nope")).starts_with("HTTP/1.1 404"));
        assert_eq!(http(port, "DELETE", "/", "").0, 405);
    }

    #[test]
    fn layouts_are_saved_listed_loaded_and_deleted() {
        let dir = std::env::temp_dir().join(format!("pb-dash-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (port, _p) = started_with(serde_json::json!({"data_dir": dir.to_string_lossy()}), "[]");
        assert_eq!(http(port, "GET", "/api/dashboards", "").1, r#"{"can_edit":true,"names":[],"title":"Pumps"}"#);
        assert_eq!(http(port, "GET", "/api/dashboards/Main", "").0, 404);
        let layout = r#"{"v":1,"tiles":[{"id":1,"x":0,"y":0,"w":4,"h":3,"widget":"numeric","point":"psi"}]}"#;
        assert_eq!(http(port, "PUT", "/api/dashboards/Main", layout).0, 200);
        assert_eq!(http(port, "PUT", "/api/dashboards/Pump%20room", layout).0, 200, "percent-encoded names");
        assert!(dir.join("Pump room.json").is_file());
        let listed: Value = serde_json::from_str(&http(port, "GET", "/api/dashboards", "").1).unwrap();
        assert_eq!(listed["names"], serde_json::json!(["Main", "Pump room"]));
        let got: Value = serde_json::from_str(&http(port, "GET", "/api/dashboards/Main", "").1).unwrap();
        assert_eq!(got["tiles"][0]["point"], "psi");
        // Bad input is refused and never stored.
        assert_eq!(http(port, "PUT", "/api/dashboards/Main", "junk").0, 400);
        assert_eq!(http(port, "PUT", "/api/dashboards/..%2Fevil", layout).0, 400);
        assert_eq!(http(port, "PUT", "/api/dashboards/Bad", r#"{"v":1,"tiles":[{"id":1,"x":23,"y":0,"w":4,"h":3,"widget":"numeric"}]}"#).0, 400);
        assert_eq!(http(port, "DELETE", "/api/dashboards/Main", "").0, 200);
        assert_eq!(http(port, "DELETE", "/api/dashboards/Main", "").0, 404);
        assert_eq!(http(port, "GET", "/api/dashboards", "").0, 200);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_only_dashboards_refuse_edits() {
        let (port, _p) = started_with(serde_json::json!({"allow_edit": false}), "[]");
        assert!(http(port, "GET", "/api/dashboards", "").1.contains(r#""can_edit":false"#));
        assert_eq!(http(port, "PUT", "/api/dashboards/Main", r#"{"v":1}"#).0, 403);
        assert_eq!(http(port, "DELETE", "/api/dashboards/Main", "").0, 403);
    }

    #[test]
    fn history_serves_numeric_points_for_charts() {
        let (port, mut p) = started(r#"[{"point":"psi"},{"point":"mode"}]"#);
        for i in 0..5 {
            p.write_point("psi", &(3000 + i * 10).to_string());
            p.write_point("mode", "auto");
            std::thread::sleep(Duration::from_millis(1100)); // history keeps one sample per second
        }
        let h: Value = serde_json::from_str(&http(port, "GET", "/api/history?points=psi,mode,nope&max=100", "").1).unwrap();
        let psi = h["psi"].as_array().unwrap();
        assert!(psi.len() >= 4, "{psi:?}");
        assert_eq!(psi.last().unwrap()[1], 3040.0);
        assert!(psi.windows(2).all(|w| w[0][0].as_u64() <= w[1][0].as_u64()));
        assert!(h["mode"].as_array().unwrap().is_empty(), "text points have no history");
        assert!(h.get("nope").is_none(), "points that are not Output binds are never answered");
        let since = psi[2][0].as_u64().unwrap();
        let h2: Value = serde_json::from_str(&http(port, "GET", &format!("/api/history?points=psi&since={since}"), "").1).unwrap();
        assert_eq!(h2["psi"].as_array().unwrap().len(), psi.len() - 2);
    }

    #[test]
    fn history_csv_exports_bound_points() {
        let (port, mut p) = started(r#"[{"point":"psi","label":"Discharge, psi"}]"#);
        p.write_point("psi", "12.5");
        p.write_point("secret", "1");
        std::thread::sleep(Duration::from_millis(300));
        let (status, body) = http(port, "GET", "/api/history.csv?points=psi,secret", "");
        assert_eq!(status, 200);
        let lines: Vec<&str> = body.lines().collect();
        assert_eq!(lines[0], "time_utc,epoch_ms,point,label,value");
        assert!(lines[1..].iter().all(|l| l.ends_with(",psi,\"Discharge, psi\",12.5")), "{body}");
        assert!(!body.contains("secret"));
    }

    #[test]
    fn websocket_gets_snapshot_then_changes_for_bound_points_only() {
        let (port, mut p) = started(r#"[{"point":"psi","units":"psi"},{"point":"rate"}]"#);
        p.write_point("psi", "3400");
        p.write_point("secret", "1"); // not an Output bind: must never reach a browser
        std::thread::sleep(Duration::from_millis(150));
        let (mut ws, _) = tungstenite::connect(format!("ws://127.0.0.1:{port}/ws")).unwrap();
        let snap: ServerMsg = serde_json::from_str(&ws.read().unwrap().into_text().unwrap()).unwrap();
        let ServerMsg::Snap { title, points } = snap else { panic!("expected snap") };
        assert_eq!(title, "Pumps");
        assert_eq!(points.keys().map(String::as_str).collect::<Vec<_>>(), vec!["psi"]);
        assert_eq!((points["psi"].v.clone(), points["psi"].u.as_str()), (serde_json::json!(3400), "psi"));
        p.write_point("rate", "8.5");
        p.write_point("secret", "2");
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let ServerMsg::Chg { points } = serde_json::from_str(&ws.read().unwrap().into_text().unwrap()).unwrap() else { panic!("expected chg") };
            assert!(!points.contains_key("secret"));
            if points.get("rate").map(|s| s.v.clone()) == Some(serde_json::json!(8.5)) {
                break;
            }
            assert!(Instant::now() < end);
        }
        let d: Value = serde_json::from_str(&p.detail_json()).unwrap();
        assert_eq!(d["connections"][0]["peers"], 1);
    }

    /// Next `Layouts` message on the socket (skipping point messages), or `None` after `secs`.
    fn next_layouts(ws: &mut WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>, secs: u64) -> Option<u64> {
        if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
            let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
        }
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if let Ok(m) = ws.read() {
                if let Ok(ServerMsg::Layouts { rev }) = serde_json::from_str(&m.into_text().unwrap_or_default()) {
                    return Some(rev);
                }
            }
        }
        None
    }

    #[test]
    fn open_pages_hear_about_layout_changes_from_saves_and_from_disk() {
        let dir = std::env::temp_dir().join(format!("pb-dash-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (port, _p) = started_with(serde_json::json!({"data_dir": dir.to_string_lossy()}), "[]");
        let (mut ws, _) = tungstenite::connect(format!("ws://127.0.0.1:{port}/ws")).unwrap();
        let _snap = ws.read().unwrap();
        assert_eq!(http(port, "PUT", "/api/dashboards/Main", r#"{"v":1}"#).0, 200);
        let first = next_layouts(&mut ws, 3).expect("a save is announced");
        // Edited on disk by something else: noticed by the directory poll.
        std::fs::write(dir.join("Main.json"), r#"{"v":1,"tiles":[]}"#).unwrap();
        std::fs::write(dir.join("Spare.json"), r#"{"v":1}"#).unwrap();
        let second = next_layouts(&mut ws, 6).expect("a file change is announced");
        assert!(second > first);
        assert_eq!(next_layouts(&mut ws, 3), None, "nothing more without changes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn port_is_checked() {
        assert!(check(serde_json::json!({"port": 0}).as_object().unwrap()).is_err());
        assert!(check(serde_json::json!({"port": 8780}).as_object().unwrap()).is_ok());
    }
}
