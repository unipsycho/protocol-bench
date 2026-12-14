//! Lean Traffic panel — listeners, connected clients, point-update throughput.
//!
//! Not a frame/trace pane. Stats only (PB-107 lean plan).

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use egui::{Align2, Layout, RichText, Sense};
use pb_engine::{EngineId, HostSnapshot};

use crate::mqtt_panel::MqttPanelState;
use crate::opcua_panel::OpcUaPanelState;
use crate::panels;
use crate::theme::{apply_form_spacing, font_ui, form_inset, space, ThemePalette};

/// Session UI state for throughput sampling.
#[derive(Debug, Clone)]
pub struct TrafficPanelState {
    last_sample: Instant,
    prev_updated: BTreeMap<String, u64>,
    updates_per_sec: f32,
    /// (sample time, changes since previous sample) within the averaging window.
    window: VecDeque<(Instant, u32)>,
}

/// Averaging window for the updates/s readout.
const RATE_WINDOW: Duration = Duration::from_secs(5);

impl Default for TrafficPanelState {
    fn default() -> Self {
        Self {
            last_sample: Instant::now(),
            prev_updated: BTreeMap::new(),
            updates_per_sec: 0.0,
            window: VecDeque::new(),
        }
    }
}

impl TrafficPanelState {
    /// Refresh updates/s from point `updated_ms` deltas (averaged over a 5 s sliding window).
    fn sample_point_rate(&mut self, host: &HostSnapshot) {
        let elapsed = self.last_sample.elapsed().as_secs_f32();
        if elapsed < 0.45 {
            return;
        }
        let mut changes = 0u32;
        let mut next = BTreeMap::new();
        for pt in &host.points {
            next.insert(pt.name.clone(), pt.updated_ms);
            match self.prev_updated.get(&pt.name) {
                Some(&prev) if prev != pt.updated_ms => changes += 1,
                None => {
                    // First sight of a point counts as activity once sampling is warm.
                    if !self.prev_updated.is_empty() {
                        changes += 1;
                    }
                }
                _ => {}
            }
        }
        if !self.prev_updated.is_empty() || !host.points.is_empty() {
            let now = Instant::now();
            self.window.push_back((now, changes));
            while self
                .window
                .front()
                .is_some_and(|(t, _)| now.duration_since(*t) > RATE_WINDOW)
            {
                self.window.pop_front();
            }
            // Each sample covers the interval before it; span = oldest sample's
            // interval start (approximated) to now, capped at the window.
            let total: u32 = self.window.iter().map(|(_, c)| *c).sum();
            let span = self
                .window
                .front()
                .map(|(t, _)| now.duration_since(*t).as_secs_f32() + elapsed)
                .unwrap_or(elapsed)
                .clamp(elapsed, RATE_WINDOW.as_secs_f32() + elapsed);
            self.updates_per_sec = total as f32 / span.max(0.001);
        }
        self.prev_updated = next;
        self.last_sample = Instant::now();
    }
}

pub fn paint(
    ui: &mut egui::Ui,
    host: &HostSnapshot,
    mqtt: &mut MqttPanelState,
    opcua: &mut OpcUaPanelState,
    state: &mut TrafficPanelState,
    p: &ThemePalette,
) {
    // Keep OPC UA server flag fresh without opening that panel.
    opcua.sync_from_host(host);
    state.sample_point_rate(host);

    let full = ui.available_rect_before_wrap();
    let inner = form_inset(full);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(egui::Align::Min)),
        |ui| paint_body(ui, host, mqtt, opcua, state, p),
    );
    ui.allocate_rect(full, Sense::hover());
}

fn paint_body(
    ui: &mut egui::Ui,
    host: &HostSnapshot,
    mqtt: &MqttPanelState,
    opcua: &OpcUaPanelState,
    state: &TrafficPanelState,
    p: &ThemePalette,
) {
    apply_form_spacing(ui);
    ui.label(
        RichText::new("Listeners, connected clients, and point throughput — not a message trace.")
            .font(font_ui(12.5))
            .color(p.muted),
    );
    ui.add_space(space::SECTION);

    section(ui, "LISTENERS", p);
    paint_listeners(ui, host, mqtt, opcua, p);
    ui.add_space(space::SECTION);

    section(ui, "CONNECTED CLIENTS", p);
    paint_connected(ui, host, mqtt, opcua, p);
    ui.add_space(space::SECTION);

    if paint_ext_links(ui, host, p) {
        ui.add_space(space::SECTION);
    }

    section(ui, "ACTIVITY", p);
    paint_activity(ui, host, state, p);
}

/// One row per WITS / WebSocket / Sparkplug / DNP3 / CAN / Dashboard link the service runs, with
/// its endpoint, message counts and (for listeners) peers, then LAS endpoints, followed files,
/// SNMP targets and the HTTP clients. Returns false, painting nothing, when
/// there are none.
fn paint_ext_links(ui: &mut egui::Ui, host: &HostSnapshot, p: &ThemePalette) -> bool {
    use crate::ext_proto::{live_for, ExtProto};
    let rows: Vec<(String, String, String, bool, String)> = ExtProto::ALL
        .into_iter()
        .filter(|e| *e != ExtProto::Gen)
        .flat_map(|e| {
            let (live, loaded) = live_for(host, e);
            live.into_iter().filter(move |_| loaded).map(move |l| {
                let mut bits = vec![l.endpoint.clone()];
                if l.rx + l.tx > 0 {
                    bits.push(format!("{} in · {} out", l.rx, l.tx));
                }
                if let Some(n) = l.peers {
                    bits.push(format!("{n} peer{}", if n == 1 { "" } else { "s" }));
                }
                let bits: Vec<String> = bits.into_iter().filter(|b| !b.is_empty()).collect();
                // The pack's state line repeats the endpoint ("listen 0.0.0.0:5100 — 1 peer"),
                // which the row already shows: keep its first word.
                let state = match l.state.split_whitespace().next() {
                    Some("listen") => "listening".to_string(),
                    Some(w) => w.to_string(),
                    None if l.connected => "up".to_string(),
                    None => "down".to_string(),
                };
                (format!("{} · {}", e.title(), l.id), bits.join("  ·  "), state, l.connected, l.error)
            })
        })
        .collect();
    let mut rows = rows;
    rows.extend(other_link_rows(host));
    if rows.is_empty() {
        return false;
    }
    section(ui, "PROTOCOL LINKS", p);
    for (title, detail, state, ok, err) in rows {
        let err = (!err.is_empty()).then_some(err.as_str());
        status_row(ui, &title, &detail, &state, ok, err, p);
    }
    true
}

/// `(title, detail, state, ok, error)` of one Traffic link row.
type LinkRow = (String, String, String, bool, String);

/// First word of a pack's state line ("following /var/log/x.las" → "following").
fn state_word(state: &str, connected: bool) -> String {
    match state.split_whitespace().next() {
        Some("listen") => "listening".to_string(),
        Some(w) => w.trim_end_matches([':', ',']).to_string(),
        None if connected => "up".to_string(),
        None => "down".to_string(),
    }
}

fn plural(n: u64, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// LAS endpoints, followed files, SNMP targets and the HTTP client pack, in the same shape as
/// the extension packs' rows.
fn other_link_rows(host: &HostSnapshot) -> Vec<LinkRow> {
    let (las, las_ok) = crate::las_panel::live_from_host(host);
    let (files, files_ok) = crate::files_panel::live_from_host(host);
    let (snmp, snmp_ok) = crate::snmp_panel::live_from_host(host);
    let http = host.slot(EngineId::Http).filter(|s| s.pack_loaded).map(|s| s.detail_json.clone());
    link_rows(
        if las_ok { &las } else { &[] },
        if files_ok { &files } else { &[] },
        if snmp_ok { &snmp } else { &[] },
        http.as_deref(),
    )
}

fn link_rows(
    las: &[crate::las_panel::LiveEp],
    files: &[crate::files_panel::LiveSrc],
    snmp: &[crate::snmp_panel::LiveTarget],
    http_detail: Option<&str>,
) -> Vec<LinkRow> {
    let mut rows = Vec::new();
    for l in las {
        let mut bits = vec![if l.role.is_empty() { "LAS".to_string() } else { l.role.clone() }];
        if l.rows > 0 {
            bits.push(plural(l.rows, "row"));
        }
        if l.bad_rows > 0 {
            bits.push(format!("{} bad", l.bad_rows));
        }
        rows.push((format!("LAS · {}", l.id), bits.join("  ·  "), state_word(&l.state, l.connected), l.connected, l.error.clone()));
    }
    for f in files {
        let mut bits = vec![plural(f.rows, "row")];
        if f.bad_rows > 0 {
            bits.push(format!("{} bad", f.bad_rows));
        }
        rows.push((format!("File follow · {}", f.id), bits.join("  ·  "), state_word(&f.state, f.connected), f.connected, f.error.clone()));
    }
    for t in snmp {
        let mut bits = vec![t.endpoint.clone(), plural(t.polls, "poll")];
        if t.errors > 0 {
            bits.push(plural(t.errors, "error"));
        }
        let bits: Vec<String> = bits.into_iter().filter(|b| !b.is_empty()).collect();
        rows.push((format!("SNMP · {}", t.id), bits.join("  ·  "), state_word(&t.state, t.connected), t.connected, t.error.clone()));
    }
    // HTTP reports one status for the pack (all clients together), not one per client.
    if let Some(v) = http_detail.and_then(|d| serde_json::from_str::<serde_json::Value>(d).ok()) {
        let clients = v.get("clients").and_then(|x| x.as_u64()).unwrap_or(0);
        if clients > 0 {
            let polls = v.get("poll_count").and_then(|x| x.as_u64()).unwrap_or(0);
            let state = v.get("state").and_then(|x| x.as_str()).unwrap_or("");
            let err = v.get("last_error").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let ok = err.is_empty() && polls > 0;
            rows.push((
                "HTTP / REST".to_string(),
                format!("{}  ·  {}", plural(clients, "client"), plural(polls, "request")),
                state_word(state, ok),
                ok,
                err,
            ));
        }
    }
    rows
}

fn section(ui: &mut egui::Ui, label: &str, p: &ThemePalette) {
    ui.label(
        RichText::new(label)
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
}

fn paint_listeners(
    ui: &mut egui::Ui,
    host: &HostSnapshot,
    mqtt: &MqttPanelState,
    opcua: &OpcUaPanelState,
    p: &ThemePalette,
) {
    let mut any = false;
    if mqtt.embedded.enabled {
        any = true;
        let running = mqtt_hub_running(host, mqtt);
        let addr = format!("{}:{}", mqtt.embedded.bind.trim(), mqtt.embedded.port);
        let name = mqtt.embedded.display_name().to_string();
        let err = mqtt_hub_error(host);
        status_row(
            ui,
            &format!("MQTT · {name}"),
            &addr,
            if running { "running" } else { "stopped" },
            running,
            err.as_deref(),
            p,
        );
    }
    if opcua.embedded.enabled {
        any = true;
        let running = opcua.server_running;
        let addr = format!("{}:{}", opcua.embedded.bind.trim(), opcua.embedded.port);
        let name = if opcua.embedded.name.trim().is_empty() {
            "Hub OPC UA".into()
        } else {
            opcua.embedded.name.clone()
        };
        let err = if !running && !opcua.server_status.is_empty() && opcua.server_status != "Stopped"
        {
            Some(opcua.server_status.as_str())
        } else {
            None
        };
        status_row(
            ui,
            &format!("OPC UA · {name}"),
            &addr,
            if running { "running" } else { "stopped" },
            running,
            err,
            p,
        );
    }
    // Modbus server connections a hub is serving (running or retrying).
    let (live, pack_loaded) = crate::modbus_panel::live_from_host(host);
    if pack_loaded {
        for l in live.iter().filter(|l| l.role == "server") {
            any = true;
            let err = (!l.error.is_empty()).then_some(l.error.as_str());
            status_row(
                ui,
                &format!("Modbus · {}", l.id),
                &l.endpoint,
                if l.connected { "running" } else { "stopped" },
                l.connected,
                err,
                p,
            );
        }
    }
    if !any {
        ui.label(
            RichText::new("No embedded hubs configured.")
                .font(font_ui(12.5))
                .color(p.muted),
        );
    }
}

fn paint_connected(
    ui: &mut egui::Ui,
    host: &HostSnapshot,
    mqtt: &MqttPanelState,
    opcua: &OpcUaPanelState,
    p: &ThemePalette,
) {
    let hub_id = mqtt.embedded.connection_id().to_string();
    let mut rows = Vec::new();

    // MQTT outbound clients that are up (skip the embedded hub id).
    if let Some(slot) = host.slot(EngineId::Mqtt) {
        if let Ok(arr) = serde_json::from_str::<serde_json::Value>(&slot.detail_json) {
            if let Some(clients) = arr.as_array() {
                for c in clients {
                    let id = c.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    if id.is_empty() || id == hub_id {
                        continue;
                    }
                    let connected = c
                        .get("connected")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if !connected {
                        continue;
                    }
                    let label = c
                        .get("label")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(id);
                    let host_s = c.get("host").and_then(|v| v.as_str()).unwrap_or("");
                    let port = c.get("port").and_then(|v| v.as_u64()).unwrap_or(0);
                    let endpoint = if host_s.is_empty() {
                        id.to_string()
                    } else if port > 0 {
                        format!("{host_s}:{port}")
                    } else {
                        host_s.to_string()
                    };
                    rows.push((format!("MQTT · {label}"), endpoint));
                }
            }
        }
    }

    // OPC UA clients that are up.
    if let Some(slot) = host.slot(EngineId::OpcUa) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&slot.detail_json) {
            if let Some(clients) = value.get("clients").and_then(|v| v.as_array()) {
                for c in clients {
                    let connected = c
                        .get("connected")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if !connected {
                        continue;
                    }
                    let id = c.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let label = c
                        .get("label")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(id);
                    let endpoint = c
                        .get("endpoint_url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    // Prefer panel label when snapshot is sparse.
                    let title = if label.is_empty() {
                        opcua
                            .clients
                            .iter()
                            .find(|pc| pc.id == id)
                            .map(|pc| {
                                if pc.label.trim().is_empty() {
                                    pc.id.clone()
                                } else {
                                    pc.label.clone()
                                }
                            })
                            .unwrap_or_else(|| id.to_string())
                    } else {
                        label.to_string()
                    };
                    let ep = if endpoint.is_empty() {
                        opcua
                            .clients
                            .iter()
                            .find(|pc| pc.id == id)
                            .map(|pc| pc.endpoint_url.clone())
                            .unwrap_or_default()
                    } else {
                        endpoint
                    };
                    rows.push((format!("OPC UA · {title}"), ep));
                }
            }
        }
    }

    // Modbus: outbound client links that are up, and masters connected to our servers.
    let (live, pack_loaded) = crate::modbus_panel::live_from_host(host);
    if pack_loaded {
        for l in &live {
            if l.role == "server" {
                if let Some(n) = l.clients.filter(|n| *n > 0) {
                    rows.push((
                        format!("Modbus · {}", l.id),
                        format!("{n} master{} on {}", if n == 1 { "" } else { "s" }, l.endpoint),
                    ));
                }
            } else if l.connected {
                rows.push((format!("Modbus · {}", l.id), l.endpoint.clone()));
            }
        }
    }

    if rows.is_empty() {
        ui.label(
            RichText::new("No connected clients.")
                .font(font_ui(12.5))
                .color(p.muted),
        );
        return;
    }
    for (title, endpoint) in rows {
        status_row(ui, &title, &endpoint, "connected", true, None, p);
    }
}

fn paint_activity(
    ui: &mut egui::Ui,
    host: &HostSnapshot,
    state: &TrafficPanelState,
    p: &ThemePalette,
) {
    let rate = if state.updates_per_sec < 0.05 {
        "0 point updates/s".into()
    } else if state.updates_per_sec < 10.0 {
        format!("~{:.1} point updates/s", state.updates_per_sec)
    } else {
        format!("~{:.0} point updates/s", state.updates_per_sec)
    };
    let up = panels::format_uptime(host.uptime_ms);
    let alive = if host.alive { "service up" } else { "host stopped" };
    ui.label(
        RichText::new(format!("{rate}  ·  up {up}  ·  {alive}"))
            .font(font_ui(12.5))
            .color(p.text),
    );
    ui.add_space(space::AFTER_BLURB);

    let bad = host
        .points
        .iter()
        .filter(|pt| {
            let q = pt.quality.to_ascii_lowercase();
            q.contains("bad") || q.contains("uncertain") || q == "error"
        })
        .count();
    let errors: Vec<_> = host
        .slots
        .iter()
        .filter(|s| !s.last_error.is_empty())
        .map(|s| format!("{}: {}", s.title, s.last_error))
        .collect();

    if errors.is_empty() && bad == 0 {
        ui.label(
            RichText::new(format!(
                "{} points · no slot errors",
                host.point_count
            ))
            .font(font_ui(12.0))
            .color(p.muted),
        );
    } else {
        if bad > 0 {
            ui.label(
                RichText::new(format!("{bad} point(s) with bad/uncertain quality"))
                    .font(font_ui(12.0))
                    .color(p.warn),
            );
        }
        for err in errors {
            ui.label(
                RichText::new(err)
                    .font(font_ui(12.0))
                    .color(p.warn),
            );
        }
    }
}

fn status_row(
    ui: &mut egui::Ui,
    title: &str,
    detail: &str,
    state: &str,
    ok: bool,
    err: Option<&str>,
    p: &ThemePalette,
) {
    // Title · address · state on one line when they fit, else the address drops below
    // (in a narrow pane the right-aligned state used to paint over the address).
    let width = |t: &str, size: f32| ui.fonts_mut(|f| f.layout_no_wrap(t.to_string(), font_ui(size), p.text).size().x);
    let one_line = width(title, 12.5) + width(detail, 12.0) + width(state, 12.0) + space::ITEM_X * 3.0
        <= ui.available_width();
    // Even narrower: title alone on the first line, state joins the address below.
    let state_up = width(title, 12.5) + width(state, 12.0) + space::ITEM_X * 2.0 <= ui.available_width();
    let state_label = |ui: &mut egui::Ui| {
        ui.label(
            RichText::new(state)
                .font(font_ui(12.0))
                .color(if ok { p.live } else { p.muted }),
        );
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::ITEM_X;
        ui.label(
            RichText::new(title)
                .font(font_ui(12.5))
                .color(p.text),
        );
        if one_line {
            ui.label(
                RichText::new(detail)
                    .font(font_ui(12.0))
                    .color(p.muted),
            );
        }
        if state_up {
            ui.with_layout(Layout::right_to_left(egui::Align::Center), state_label);
        }
    });
    if !one_line && (!detail.is_empty() || !state_up) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = space::ITEM_X;
            if !detail.is_empty() {
                ui.label(RichText::new(detail).font(font_ui(12.0)).color(p.muted));
            }
            if !state_up {
                state_label(ui);
            }
        });
    }
    if let Some(e) = err {
        if !e.is_empty() {
            ui.label(
                RichText::new(e)
                    .font(font_ui(11.5))
                    .color(p.warn),
            );
        }
    }
    ui.add_space(2.0);
}

fn mqtt_hub_running(host: &HostSnapshot, mqtt: &MqttPanelState) -> bool {
    if mqtt.broker_running {
        return true;
    }
    host.slot(EngineId::Mqtt)
        .map(|s| s.state == "broker" || s.state.starts_with("broker"))
        .unwrap_or(false)
}

fn mqtt_hub_error(host: &HostSnapshot) -> Option<String> {
    let slot = host.slot(EngineId::Mqtt)?;
    let err = slot.last_error.trim();
    if err.is_empty() {
        return None;
    }
    if err.to_ascii_lowercase().contains("broker") {
        Some(err.to_string())
    } else {
        None
    }
}

#[allow(dead_code)]
fn _align_bits() {
    let _ = Align2::LEFT_CENTER;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_files_snmp_and_http_links_get_rows() {
        let las = [crate::las_panel::LiveEp { id: "stage".into(), role: "outgoing".into(), state: "writing /tmp/s.las".into(), connected: true, rows: 12, ..Default::default() }];
        let files = [crate::files_panel::LiveSrc { id: "csv".into(), state: "error".into(), error: "no such file".into(), ..Default::default() }];
        let snmp = [crate::snmp_panel::LiveTarget { id: "ups".into(), endpoint: "10.0.0.5:161".into(), state: "answering".into(), connected: true, polls: 1, errors: 2, ..Default::default() }];
        let http = r#"{"state":"polling","poll_count":7,"last_error":"","clients":2}"#;
        let rows = link_rows(&las, &files, &snmp, Some(http));
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], ("LAS · stage".into(), "outgoing  ·  12 rows".into(), "writing".into(), true, String::new()));
        assert_eq!(rows[1], ("File follow · csv".into(), "0 rows".into(), "error".into(), false, "no such file".into()));
        assert_eq!(rows[2].1, "10.0.0.5:161  ·  1 poll  ·  2 errors");
        assert_eq!(rows[3], ("HTTP / REST".into(), "2 clients  ·  7 requests".into(), "polling".into(), true, String::new()));
        // An HTTP pack with no clients shows nothing.
        assert!(link_rows(&[], &[], &[], Some(r#"{"clients":0}"#)).is_empty());
    }
}
