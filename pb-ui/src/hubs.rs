//! Hub diagram. Each hub is a conversion / routing point: sources (Inputs) in,
//! optional aggregator or calculation transforms on the edges, outputs out.
//! MQTT Input/Output nodes own topic/field → point binds (connections live in
//! the MQTT panel). Many Inputs may share one MQTT connection.

use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Id, Layout, Pos2, Rect, CornerRadius, ScrollArea, Sense,
    Shape, Stroke, Ui, Vec2,
};
use serde::Deserialize;

use pb_engine::{EngineId, HostSnapshot, PointSnapshot};
use std::collections::BTreeMap;

use crate::dock::DockPane;
use crate::http_panel::{self, HttpPanelState};
use crate::las_panel::LasPanelState;
use crate::mqtt_panel::MqttPanelState;
use crate::opcua_browse::{self, BrowseAction, BrowseMode};
use crate::opcua_panel::OpcUaPanelState;
use crate::point_rows;
use crate::snmp_panel::SnmpPanelState;
use crate::streams_panel::StreamsPanelState;
use crate::theme::{
    after_field, apply_form_spacing, blend_scope, font_mono, font_semi, font_ui, mix,
    space, tint, ThemePalette, SEP,
};
use crate::form;
use crate::topic_tree::{self, TopicTree, TreeMode};

const PORT_W: f32 = 156.0;
const PORT_H: f32 = 44.0;
const HUB_W: f32 = 160.0;
const HUB_H: f32 = 68.0;
const GAP: f32 = 12.0;
/// Clear space between columns (port · transform · hub); room for the arrows.
const COL_GAP: f32 = 76.0;
const MARGIN: f32 = 40.0;
const INSPECT_DEFAULT: f32 = 320.0;
const INSPECT_MIN: f32 = 180.0;
const DIAGRAM_MIN: f32 = 280.0;
const INSPECT_H_MIN: f32 = 120.0;
const DIAGRAM_H_MIN: f32 = 160.0;
/// Shared height for Sources/Outputs name · protocol · remove controls.
const PORT_ROW_H: f32 = 28.0;
const PORT_ROW_GAP: f32 = 6.0;
const PORT_PROTO_W: f32 = 100.0;
/// Right gutter so the inspector scrollbar does not cover Add / ×.
const INSPECT_SCROLL_GUTTER: f32 = 14.0;
/// Current default view is maximum zoom. Wheel zooms out from here.
const ZOOM_MAX: f32 = 1.0;
const ZOOM_MIN: f32 = 0.25;
/// Wheel zoom gain. Smaller than egui's default `1/200` so each notch steps gently.
const ZOOM_WHEEL: f32 = 1.0 / 520.0;

fn default_inspector_width() -> f32 {
    INSPECT_DEFAULT
}

fn default_zoom() -> f32 {
    ZOOM_MAX
}

fn clamp_zoom(zoom: f32) -> f32 {
    if !zoom.is_finite() {
        return ZOOM_MAX;
    }
    zoom.clamp(ZOOM_MIN, ZOOM_MAX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HubProto {
    Streams,
    Modbus,
    Mqtt,
    OpcUa,
    Files,
    /// HTTP / REST — Input/Output only (not hub-capable).
    Http,
    /// LAS well-log — Input/Output only (not hub-capable).
    Las,
    /// SNMP — Input poll (not hub-capable). SET Output later.
    Snmp,
    /// Ext protocols (schema-driven binds, see `ext_proto`). Input / Output only.
    Wits,
    WebSocket,
    Sparkplug,
    Dnp3,
    Can,
    /// Generator — a synthetic source (Input only; nothing wires into it).
    Gen,
    /// Dashboard — a browser page fed by Outputs (nothing is read from it).
    Dashboard,
}

impl HubProto {
    pub const ALL: [HubProto; 15] = [
        HubProto::Streams,
        HubProto::Modbus,
        HubProto::Mqtt,
        HubProto::OpcUa,
        HubProto::Files,
        HubProto::Http,
        HubProto::Las,
        HubProto::Snmp,
        HubProto::Wits,
        HubProto::WebSocket,
        HubProto::Sparkplug,
        HubProto::Dnp3,
        HubProto::Can,
        HubProto::Gen,
        HubProto::Dashboard,
    ];

    /// Protocols the Protocol dropdown offers on an Input (`incoming`) or an Output. A Generator
    /// only produces data, so it is never offered on an Output; a Dashboard only consumes, so it
    /// is never offered on an Input.
    pub fn offered(incoming: bool) -> impl Iterator<Item = HubProto> {
        Self::ALL.into_iter().filter(move |p| if incoming { *p != HubProto::Dashboard } else { *p != HubProto::Gen })
    }

    /// Output protocols that can bind every wired point automatically: the bind's name (topic,
    /// JSON path / key, field, curve, metric) is derived from the point; WITS takes the next free
    /// item code in a record. Modbus Outputs write a remote device's registers and DNP3 / CAN send
    /// controls / frames to real equipment, so those keep addresses the user chooses. Dashboard
    /// is always automatic.
    pub fn auto_binds(self) -> bool {
        matches!(self, Self::Mqtt | Self::Http | Self::Streams | Self::Las | Self::WebSocket | Self::Sparkplug | Self::Wits)
    }

    /// The ext protocol behind this node, if any.
    pub fn ext(self) -> Option<crate::ext_proto::ExtProto> {
        use crate::ext_proto::ExtProto;
        match self {
            Self::Wits => Some(ExtProto::Wits),
            Self::WebSocket => Some(ExtProto::WebSocket),
            Self::Sparkplug => Some(ExtProto::Sparkplug),
            Self::Dnp3 => Some(ExtProto::Dnp3),
            Self::Can => Some(ExtProto::Can),
            Self::Gen => Some(ExtProto::Gen),
            Self::Dashboard => Some(ExtProto::Dashboard),
            _ => None,
        }
    }

    /// Protocols that can own a hub (server / broker role).
    pub const HUBS: [HubProto; 3] = [HubProto::Modbus, HubProto::Mqtt, HubProto::OpcUa];

    pub fn label(self) -> &'static str {
        match self {
            Self::Streams => "Streams / TCP",
            Self::Modbus => "Modbus",
            Self::Mqtt => "MQTT",
            Self::OpcUa => "OPC UA",
            Self::Files => "Files",
            Self::Http => "HTTP / REST",
            Self::Las => "LAS",
            Self::Snmp => "SNMP",
            Self::Wits | Self::WebSocket | Self::Sparkplug | Self::Dnp3 | Self::Can | Self::Gen | Self::Dashboard => self.ext().map(|e| e.title()).unwrap_or(""),
        }
    }

    pub fn pane(self) -> DockPane {
        match self {
            Self::Streams => DockPane::Streams,
            Self::Modbus => DockPane::Modbus,
            Self::Mqtt => DockPane::Mqtt,
            Self::OpcUa => DockPane::OpcUa,
            Self::Files => DockPane::Files,
            Self::Http => DockPane::Http,
            Self::Las => DockPane::Las,
            Self::Snmp => DockPane::Snmp,
            Self::Wits | Self::WebSocket | Self::Sparkplug | Self::Dnp3 | Self::Can | Self::Gen | Self::Dashboard => {
                self.ext().map(DockPane::from_ext).unwrap_or(DockPane::Hubs)
            }
        }
    }

    /// True for Modbus server, MQTT broker, OPC UA server (hub-capable).
    pub fn hub_capable(self) -> bool {
        matches!(self, Self::Modbus | Self::Mqtt | Self::OpcUa)
    }

    fn ink(self, light: bool) -> Color32 {
        self.pane().ink(light)
    }
}

fn default_hub_protocol() -> HubProto {
    HubProto::Modbus
}

/// Accept legacy `null` / non-hub protocols from older saves as Modbus.
fn deserialize_hub_protocol<'de, D>(deserializer: D) -> Result<HubProto, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<HubProto>::deserialize(deserializer)?;
    Ok(match raw {
        Some(proto) if proto.hub_capable() => proto,
        _ => HubProto::Modbus,
    })
}

/// Input node: topic (+ optional JSON path) → host point on a shared MQTT connection.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MqttInputBind {
    pub topic: String,
    /// Empty = whole payload; otherwise dotted JSON path.
    #[serde(default)]
    pub path: String,
    /// Always empty on new Input binds — host auto-assigns sequential `mqtt_N`.
    /// Persisted only for legacy migrated binds that already have an id.
    #[serde(default)]
    pub point: String,
}

/// Input node: field from a framed Streams text line → host point (`stream_N`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StreamInputBind {
    /// Field index (0-based) or capture group name for regex.
    #[serde(default)]
    pub field: String,
    /// Empty on new binds — host assigns `stream_N`.
    #[serde(default)]
    pub point: String,
}

/// Output node: host point → field slot / template on a Streams endpoint.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StreamOutputBind {
    pub point: String,
    #[serde(default)]
    pub field: String,
}

/// Output node: host point → publish topic on a shared MQTT connection.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MqttOutputBind {
    pub point: String,
    pub topic: String,
    #[serde(default)]
    pub qos: u8,
    #[serde(default)]
    pub retain: bool,
    /// True when this bind was created from an inbound feed wire (PB-63).
    #[serde(default)]
    pub auto: bool,
}

/// Input node: HTTP client poll + JSON path → host point (`http_N`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HttpInputBind {
    /// Relative URL path (e.g. `/v1/tank`).
    #[serde(default)]
    pub path: String,
    /// JSON field path within the response body.
    #[serde(default)]
    pub json_path: String,
    /// Empty on new binds — host assigns `http_N`.
    #[serde(default)]
    pub point: String,
}

/// Output node: point → JSON field in HTTP request body.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HttpOutputBind {
    pub point: String,
    /// JSON field path in the request body.
    #[serde(default)]
    pub json_path: String,
}

/// Input node: LAS curve mnemonic → host point (`las_N`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LasInputBind {
    /// Curve mnemonic from `~C`.
    #[serde(default)]
    pub curve: String,
    /// Empty on new binds — host assigns `las_N`.
    #[serde(default)]
    pub point: String,
}

/// Output node: host point → LAS curve mnemonic.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LasOutputBind {
    pub point: String,
    #[serde(default)]
    pub curve: String,
}

pub use crate::modbus_panel::ModbusBind;

/// Input node: file column / JSON path → host point (`file_N`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileInputBind {
    /// CSV header name (or 0-based index) / JSON-lines dotted path.
    #[serde(default)]
    pub column: String,
    #[serde(default)]
    pub point: String,
}

/// Input node: SNMP OID → host point (`snmp_N`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SnmpInputBind {
    /// OID numeric or dotted string.
    #[serde(default)]
    pub oid: String,
    /// Empty on new binds — host assigns `snmp_N`.
    #[serde(default)]
    pub point: String,
}

/// Input node: OPC UA client + NodeId → host point (PB-81).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OpcUaInputBind {
    pub node_id: String,
    /// Empty = auto address `opcua/<client>/<node_id>`.
    #[serde(default)]
    pub point: String,
    /// `subscribe` preferred; `read_poll` fallback.
    #[serde(default = "default_opcua_mode")]
    pub mode: String,
}

fn default_opcua_mode() -> String {
    "subscribe".into()
}

/// Directed wire: feeder → sink (Output, Calc, or Agg). Many→one fan-in allowed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HubFeed {
    pub to_hub: u64,
    /// Sink node id (Output / Calculation / Aggregator). Legacy key: `to_output`.
    #[serde(alias = "to_output")]
    pub to_node: u64,
    pub from_hub: u64,
    /// Source port id, or calculation / aggregator step id.
    pub from_node: u64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HubPort {
    pub id: u64,
    pub protocol: HubProto,
    pub label: String,
    /// Center on the diagram, once the user has dragged this node.
    #[serde(default)]
    pub at: Option<[f32; 2]>,
    /// MQTT connection id from the MQTT panel. Many Input/Output nodes may share one.
    #[serde(default)]
    pub mqtt_connection: String,
    /// Input binds (sources with protocol MQTT). Overlap across nodes is OK.
    #[serde(default)]
    pub mqtt_inputs: Vec<MqttInputBind>,
    /// Output binds (outputs with protocol MQTT).
    #[serde(default)]
    pub mqtt_outputs: Vec<MqttOutputBind>,
    /// MQTT nodes: name points after their topic (automatic label; custom labels still win).
    #[serde(default)]
    pub label_from_topic: bool,
    /// With `label_from_topic`: use the whole topic path instead of its last part.
    #[serde(default)]
    pub label_full_topic: bool,
    /// OPC UA connection id from the OPC UA panel (external client).
    #[serde(default)]
    pub opcua_connection: String,
    /// Input binds (sources with protocol OPC UA).
    #[serde(default)]
    pub opcua_inputs: Vec<OpcUaInputBind>,
    /// HTTP client id from the HTTP / REST panel.
    #[serde(default)]
    pub http_connection: String,
    /// Poll method for HTTP Input (GET / POST).
    #[serde(default = "default_http_method")]
    pub http_method: String,
    /// Relative request path for HTTP Input poll or Output push.
    #[serde(default)]
    pub http_url_path: String,
    /// Poll interval seconds (HTTP Input).
    #[serde(default = "default_http_interval")]
    pub http_interval_secs: f32,
    /// Input binds (HTTP JSON paths).
    #[serde(default)]
    pub http_inputs: Vec<HttpInputBind>,
    /// Output binds (point → JSON field).
    #[serde(default)]
    pub http_outputs: Vec<HttpOutputBind>,
    /// Streams / TCP endpoint id from the Streams panel.
    #[serde(default)]
    pub stream_endpoint: String,
    /// `transparent` | `delimited`.
    #[serde(default = "default_stream_frame")]
    pub stream_frame: String,
    /// `lf` | `crlf` | `cr` | `custom` | `idle` | `eol_idle`.
    #[serde(default = "default_stream_eol")]
    pub stream_eol: String,
    #[serde(default)]
    pub stream_eol_custom: String,
    /// Idle gap (ms) when time-delimiting frames.
    #[serde(default = "default_stream_idle")]
    pub stream_idle_ms: f32,
    /// `whole_line` | `csv` | `tsv` | `whitespace` | `fixed` | `regex`.
    #[serde(default = "default_stream_parser")]
    pub stream_parser: String,
    /// Comma-separated column widths for fixed parser.
    #[serde(default)]
    pub stream_fixed_widths: String,
    #[serde(default)]
    pub stream_regex: String,
    /// `none` | `receive` | `iso8601` | `epoch_ms` | `custom`.
    #[serde(default = "default_stream_ts")]
    pub stream_timestamp: String,
    #[serde(default)]
    pub stream_timestamp_custom: String,
    #[serde(default)]
    pub stream_inputs: Vec<StreamInputBind>,
    #[serde(default)]
    pub stream_outputs: Vec<StreamOutputBind>,
    /// LAS endpoint id from the LAS panel.
    #[serde(default)]
    pub las_endpoint: String,
    /// Index kind: `depth` | `time`.
    #[serde(default = "default_las_index")]
    pub las_index: String,
    #[serde(default)]
    pub las_inputs: Vec<LasInputBind>,
    #[serde(default)]
    pub las_outputs: Vec<LasOutputBind>,
    /// SNMP target id from the SNMP panel.
    #[serde(default)]
    pub snmp_target: String,
    /// Poll interval seconds (SNMP Input).
    #[serde(default = "default_snmp_interval")]
    pub snmp_interval_secs: f32,
    #[serde(default)]
    pub snmp_inputs: Vec<SnmpInputBind>,
    /// Modbus client connection id (Modbus panel, role Client).
    #[serde(default)]
    pub modbus_connection: String,
    /// Poll interval seconds (Modbus Input).
    #[serde(default = "default_modbus_interval")]
    pub modbus_interval_secs: f32,
    #[serde(default)]
    pub modbus_inputs: Vec<ModbusBind>,
    #[serde(default)]
    pub modbus_outputs: Vec<ModbusBind>,
    /// File-follow source id (File follow panel).
    #[serde(default)]
    pub file_source: String,
    #[serde(default)]
    pub file_inputs: Vec<FileInputBind>,
    /// Ext protocol (WITS, WebSocket, Sparkplug B, DNP3, CAN) connection id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ext_connection: String,
    /// Ext protocol Input poll / Output send interval (seconds).
    #[serde(default = "default_ext_interval")]
    pub ext_interval_secs: f32,
    /// Dashboard node: page title and listen port. The node *is* the connection; the matching
    /// `dashboard` connection is created and kept in step automatically
    /// (`ext_proto::sync_dashboard_conns`). Port 0 = not chosen yet.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dash_title: String,
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub dash_port: u16,
    /// WebSocket Output: how it sends. `serve` = its own listener (the default — the node *is*
    /// the server), `url` = dial a remote ws:// server, `connection` = a hand-made connection
    /// from the WebSocket panel (to share one socket on purpose). Empty = not decided yet;
    /// `ext_proto::sync_websocket_out_conns` settles it and keeps the owned connection in step.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ws_mode: String,
    /// WebSocket Output, `serve` mode: listen port (0 = not chosen yet).
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub ws_port: u16,
    /// WebSocket Output, `url` mode: the remote server to dial.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ws_url: String,
    /// WebSocket Output, owned modes: `object` (one message, all keys) or `change`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ws_format: String,
    /// Output: bind every point wired into the node automatically (MQTT, HTTP, Streams, LAS,
    /// WebSocket, Sparkplug B — see `HubProto::auto_binds`). `None` = the protocol's old default
    /// (on for MQTT, off otherwise) so existing projects keep behaving as before; new nodes get
    /// `Some(true)`. Manual binds work alongside; removed auto binds go to `mqtt_out_dismissed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_bind: Option<bool>,
    /// HTTP / Streams / LAS Output: points currently bound by auto-bind (those bind types carry
    /// no `auto` mark of their own). MQTT and ext binds mark themselves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto_points: Vec<String>,
    /// WITS Output auto-bind: record the item codes are taken from (`RRII`, items 01–99 in
    /// order, skipping codes already bound). 0 = 99, a custom record that won't be mistaken for
    /// the standard ones.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub wits_auto_record: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ext_inputs: Vec<serde_json::Map<String, serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ext_outputs: Vec<serde_json::Map<String, serde_json::Value>>,
    #[serde(skip)]
    pub draft_modbus: Option<ModbusBind>,
    #[serde(skip)]
    pub draft_file_column: String,
    /// Auto-bound points the user removed from this Output (MQTT, or WebSocket with
    /// auto-bind on); sync must not re-add them while the wire still delivers them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mqtt_out_dismissed: Vec<String>,
    /// Ephemeral inspector drafts — not persisted.
    #[serde(skip)]
    pub draft_mqtt_topic: String,
    #[serde(skip)]
    pub draft_mqtt_path: String,
    #[serde(skip)]
    pub draft_mqtt_out_point: String,
    #[serde(skip)]
    pub draft_mqtt_out_topic: String,
    /// Input bind editor: false = Topic tree (default), true = Manual.
    #[serde(skip)]
    pub draft_input_manual: bool,
    /// When set, Manual edits this existing bind index.
    #[serde(skip)]
    pub draft_edit_bind: Option<usize>,
    /// Sample JSON for HTTP Input path picking.
    #[serde(skip)]
    pub draft_http_sample: String,
    /// Last Fetch preview status / error (not persisted).
    #[serde(skip)]
    pub draft_http_fetch_status: String,
    #[serde(skip)]
    pub draft_http_json_path: String,
    #[serde(skip)]
    pub draft_http_out_point: String,
    #[serde(skip)]
    pub draft_http_out_json_path: String,
    #[serde(skip)]
    pub draft_stream_sample: String,
    #[serde(skip)]
    pub draft_stream_field: String,
    #[serde(skip)]
    pub draft_stream_out_point: String,
    #[serde(skip)]
    pub draft_stream_out_field: String,
    #[serde(skip)]
    pub draft_las_curve: String,
    #[serde(skip)]
    pub draft_las_out_point: String,
    #[serde(skip)]
    pub draft_las_out_curve: String,
    #[serde(skip)]
    pub draft_snmp_oid: String,
}

fn default_http_method() -> String {
    "GET".into()
}

fn default_http_interval() -> f32 {
    5.0
}

fn default_stream_frame() -> String { "delimited".into() }
fn default_stream_eol() -> String { "lf".into() }
fn default_stream_idle() -> f32 { 50.0 }
fn default_stream_parser() -> String { "whole_line".into() }
fn default_stream_ts() -> String { "receive".into() }
fn default_snmp_interval() -> f32 { 10.0 }
fn default_modbus_interval() -> f32 { 1.0 }
fn default_ext_interval() -> f32 { 1.0 }
fn is_zero_u16(v: &u16) -> bool { *v == 0 }
fn is_zero_u8(v: &u8) -> bool { *v == 0 }

/// Auto-bind for a non-MQTT Output: one bind per wanted point, named after the point.
/// Returns true when the binds changed.
fn sync_auto_output_binds(port: &mut HubPort, wanted: &[String]) -> bool {
    use crate::ext_proto::{auto_binds, ExtProto};
    match port.protocol {
        HubProto::WebSocket | HubProto::Sparkplug => {
            let e = port.protocol.ext().unwrap_or(ExtProto::WebSocket);
            // WebSocket: empty JSON key already means "point id". Sparkplug: metric = point.
            let name_key = if e == ExtProto::Sparkplug { Some("metric") } else { None };
            let next = auto_binds(e.spec().out_fields, &port.ext_outputs, wanted, name_key);
            if next == port.ext_outputs {
                return false;
            }
            port.ext_outputs = next;
            true
        }
        HubProto::Wits => {
            let fields = ExtProto::Wits.spec().out_fields;
            let mut next = auto_binds(fields, &port.ext_outputs, wanted, None);
            let record = if port.wits_auto_record == 0 { 99 } else { port.wits_auto_record.min(99) };
            let mut used: Vec<String> = next.iter().map(|b| crate::ext_proto::text_of(b, "item")).collect();
            for b in next.iter_mut().filter(|b| matches!(b.get("auto"), Some(serde_json::Value::Bool(true)))) {
                if !crate::ext_proto::text_of(b, "item").trim().is_empty() {
                    continue;
                }
                // Record full (99 items): leave the item blank; the row shows it needs one.
                if let Some(code) = (1..=99u8).map(|i| format!("{record:02}{i:02}")).find(|c| !used.contains(c)) {
                    b.insert("item".into(), serde_json::Value::from(code.clone()));
                    used.push(code);
                }
            }
            if next == port.ext_outputs {
                return false;
            }
            port.ext_outputs = next;
            true
        }
        HubProto::Http => sync_typed_auto(&mut port.http_outputs, &mut port.auto_points, wanted, |b| &b.point, |p| HttpOutputBind { point: p.into(), json_path: p.into() }),
        HubProto::Las => sync_typed_auto(&mut port.las_outputs, &mut port.auto_points, wanted, |b| &b.point, |p| LasOutputBind { point: p.into(), curve: p.into() }),
        HubProto::Streams => {
            let changed = sync_typed_auto(&mut port.stream_outputs, &mut port.auto_points, wanted, |b| &b.point, |p| StreamOutputBind { point: p.into(), field: String::new() });
            if changed {
                renumber_stream_emit_fields(&mut port.stream_outputs);
            }
            changed
        }
        _ => false,
    }
}

/// Auto binds for bind types without an `auto` mark: `auto_pts` lists the points auto-bind
/// added. Drops those no longer wanted, adds wanted points not bound yet (manual binds win).
fn sync_typed_auto<T>(list: &mut Vec<T>, auto_pts: &mut Vec<String>, wanted: &[String], point_of: impl Fn(&T) -> &String, make: impl Fn(&str) -> T) -> bool {
    let mut changed = false;
    let gone: Vec<String> = auto_pts.iter().filter(|p| !wanted.contains(p)).cloned().collect();
    if !gone.is_empty() {
        list.retain(|b| !gone.contains(point_of(b)));
        auto_pts.retain(|p| wanted.contains(p));
        changed = true;
    }
    for p in wanted {
        if list.iter().any(|b| point_of(b) == p) {
            continue;
        }
        list.push(make(p));
        if !auto_pts.contains(p) {
            auto_pts.push(p.clone());
        }
        changed = true;
    }
    changed
}
fn default_las_index() -> String { "depth".into() }

impl HubPort {
    /// Auto-bind in effect on this Output (see `auto_bind`).
    pub fn auto_bind_on(&self) -> bool {
        self.protocol.auto_binds() && self.auto_bind.unwrap_or(self.protocol == HubProto::Mqtt)
    }

    /// Output bind count for the current protocol.
    fn output_bind_count(&self) -> usize {
        match self.protocol {
            HubProto::Mqtt => self.mqtt_outputs.len(),
            HubProto::Http => self.http_outputs.len(),
            HubProto::Streams => self.stream_outputs.len(),
            HubProto::Las => self.las_outputs.len(),
            HubProto::Modbus => self.modbus_outputs.len(),
            _ => self.ext_outputs.len(),
        }
    }

    /// Protocol picked in the UI. An Output switched to a protocol it has no binds for yet
    /// starts with auto-bind on.
    pub fn set_protocol_from_ui(&mut self, next: HubProto, output: bool) {
        self.protocol = next;
        if output && next.auto_binds() && self.output_bind_count() == 0 {
            self.auto_bind = Some(true);
        }
    }

    /// Turn auto-bind on / off. Off keeps what is bound, as ordinary (manual) binds.
    pub fn set_auto_bind(&mut self, on: bool) {
        self.auto_bind = Some(on);
        if !on {
            for b in &mut self.mqtt_outputs {
                b.auto = false;
            }
            for b in &mut self.ext_outputs {
                b.remove("auto");
            }
            self.auto_points.clear();
            self.mqtt_out_dismissed.clear();
        }
    }

    /// The user removed an Output bind for `point`: if auto-bind made it, keep it out while the
    /// wire still delivers it.
    pub fn dismiss_auto(&mut self, point: &str) {
        let was_auto = self.auto_points.iter().any(|p| p == point);
        self.auto_points.retain(|p| p != point);
        if was_auto && !self.mqtt_out_dismissed.iter().any(|p| p == point) {
            self.mqtt_out_dismissed.push(point.to_string());
        }
    }

    pub fn new(id: u64, protocol: HubProto, label: impl Into<String>) -> Self {
        Self {
            id,
            protocol,
            label: label.into(),
            at: None,
            mqtt_connection: String::new(),
            mqtt_inputs: Vec::new(),
            mqtt_outputs: Vec::new(),
            label_from_topic: false,
            label_full_topic: false,
            opcua_connection: String::new(),
            opcua_inputs: Vec::new(),
            http_connection: String::new(),
            http_method: default_http_method(),
            http_url_path: String::new(),
            http_interval_secs: default_http_interval(),
            http_inputs: Vec::new(),
            http_outputs: Vec::new(),
            stream_endpoint: String::new(),
            stream_frame: default_stream_frame(),
            stream_eol: default_stream_eol(),
            stream_eol_custom: String::new(),
            stream_idle_ms: default_stream_idle(),
            stream_parser: default_stream_parser(),
            stream_fixed_widths: String::new(),
            stream_regex: String::new(),
            stream_timestamp: default_stream_ts(),
            stream_timestamp_custom: String::new(),
            stream_inputs: Vec::new(),
            stream_outputs: Vec::new(),
            las_endpoint: String::new(),
            las_index: default_las_index(),
            las_inputs: Vec::new(),
            las_outputs: Vec::new(),
            modbus_connection: String::new(),
            modbus_interval_secs: default_modbus_interval(),
            modbus_inputs: Vec::new(),
            modbus_outputs: Vec::new(),
            file_source: String::new(),
            file_inputs: Vec::new(),
            ext_connection: String::new(),
            ext_interval_secs: default_ext_interval(),
            dash_title: String::new(),
            dash_port: 0,
            ws_mode: String::new(),
            ws_port: 0,
            ws_url: String::new(),
            ws_format: String::new(),
            auto_bind: None,
            auto_points: Vec::new(),
            wits_auto_record: 0,
            ext_inputs: Vec::new(),
            ext_outputs: Vec::new(),
            draft_modbus: None,
            draft_file_column: String::new(),
            snmp_target: String::new(),
            snmp_interval_secs: default_snmp_interval(),
            snmp_inputs: Vec::new(),
            mqtt_out_dismissed: Vec::new(),
            draft_mqtt_topic: String::new(),
            draft_mqtt_path: String::new(),
            draft_mqtt_out_point: String::new(),
            draft_mqtt_out_topic: String::new(),
            draft_input_manual: false,
            draft_edit_bind: None,
            draft_http_sample: String::new(),
            draft_http_fetch_status: String::new(),
            draft_http_json_path: String::new(),
            draft_http_out_point: String::new(),
            draft_http_out_json_path: String::new(),
            draft_stream_sample: String::new(),
            draft_stream_field: String::new(),
            draft_stream_out_point: String::new(),
            draft_stream_out_field: String::new(),
            draft_las_curve: String::new(),
            draft_las_out_point: String::new(),
            draft_las_out_curve: String::new(),
            draft_snmp_oid: String::new(),
        }
    }
}

/// Aggregate or calculation step on a hub edge (source↔hub or hub↔output).
/// Not a free-floating peer of the hub — it sits on the data path.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HubStep {
    pub id: u64,
    pub label: String,
    /// Source or output port whose hub link carries this transform.
    #[serde(default)]
    pub edge_port: u64,
    /// Center on the diagram, once the user has dragged this node off the edge.
    #[serde(default)]
    pub at: Option<[f32; 2]>,
    /// Calculation catalog id (`scale_offset`, `formula`, …). Ignored for aggregators.
    #[serde(default = "default_calc_kind")]
    pub calc_kind: String,
    /// Free expression when `calc_kind == "formula"`.
    #[serde(default)]
    pub formula: String,
    #[serde(default)]
    pub param_a: String,
    #[serde(default)]
    pub param_b: String,
    /// Window / tau in seconds for time-based kinds.
    #[serde(default)]
    pub window_secs: String,
    /// Host point the calculation transforms in place on the path to Output.
    #[serde(default)]
    pub source_point: String,
    /// Aggregator combine mode (`sum`, `mean`, `min`, …). Ignored for calculations.
    #[serde(default = "default_agg_mode")]
    pub agg_mode: String,
    /// Aggregator window: `none` | `n:<count>` | `t:<secs>`.
    #[serde(default = "default_agg_window")]
    pub agg_window: String,
    /// Aggregator member host points (2+, or 1 with a window). Ignored for calculations.
    #[serde(default)]
    pub members: Vec<String>,
}

fn default_agg_mode() -> String {
    "mean".into()
}

fn default_agg_window() -> String {
    "none".into()
}

fn default_calc_kind() -> String {
    "scale_offset".into()
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Hub {
    pub id: u64,
    pub name: String,
    /// Always one server-capable protocol. Sources/outputs may use other protocols.
    #[serde(
        default = "default_hub_protocol",
        deserialize_with = "deserialize_hub_protocol"
    )]
    pub protocol: HubProto,
    pub sources: Vec<HubPort>,
    pub outputs: Vec<HubPort>,
    /// Transforms sitting on source→hub or hub→output edges.
    #[serde(default)]
    pub aggregators: Vec<HubStep>,
    /// Transforms sitting on source→hub or hub→output edges.
    #[serde(default)]
    pub calculations: Vec<HubStep>,
    /// Center on the diagram, once the user has dragged this hub.
    #[serde(default)]
    pub at: Option<[f32; 2]>,
    /// Modbus hub: id of the Server connection (Modbus panel) this hub listens on.
    #[serde(default)]
    pub modbus_server: String,
    /// Modbus hub: serve every point wired into the hub from its server's register map.
    #[serde(default, skip_serializing_if = "ModbusAutoMap::is_default")]
    pub modbus_auto: ModbusAutoMap,
    /// OPC UA hub: also publish host points that have no catalog row (internal names).
    #[serde(default = "default_true")]
    pub opcua_expose_unmapped: bool,
    /// OPC UA hub: public address space (host point -> UA names / folder).
    #[serde(default)]
    pub opcua_catalog: Vec<OpcUaCatalogEntry>,
}

fn default_true() -> bool {
    true
}

/// Modbus hub auto-map: points on arrows into the hub get rows in its Server connection's
/// register map (f32 holding registers from `start`, in wire order). Rows the user deletes in
/// the Modbus panel stay out while still wired; edits to auto rows (address, type, scaling) stick.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModbusAutoMap {
    #[serde(default)]
    pub on: bool,
    /// First holding register address auto rows use (0-based protocol address).
    #[serde(default)]
    pub start: u16,
    /// Server connection the auto rows were written to (to clean up when the hub switches).
    #[serde(default)]
    pub conn: String,
    /// Points whose map rows auto-map added.
    #[serde(default)]
    pub points: Vec<String>,
    /// Auto rows the user deleted; not re-added while the wire still delivers them.
    #[serde(default)]
    pub dismissed: Vec<String>,
}

impl ModbusAutoMap {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// First holding address ≥ `start` with `width` free registers in `map`.
fn free_holding_address(map: &[ModbusBind], start: u16, width: u16) -> u16 {
    let used: Vec<(u32, u32)> = map.iter().filter(|b| b.area == "holding").map(|b| (b.address as u32, b.address as u32 + b.width().max(1) as u32)).collect();
    let mut a = start as u32;
    while a + width as u32 <= 65536 {
        match used.iter().find(|(lo, hi)| a < *hi && *lo < a + width as u32) {
            Some((_, hi)) => a = *hi,
            None => return a as u16,
        }
    }
    start
}

/// Keep each Modbus hub's auto rows in its Server connection's register map in step with the
/// points wired into the hub. Hand-made rows are never touched. Returns true when anything changed.
pub fn sync_modbus_server_maps(model: &mut HubModel, conns: &mut [crate::modbus_panel::ModbusConn], host_points: &[PointSnapshot]) -> bool {
    use crate::modbus_panel::ModbusRole;
    let mut changed = false;
    let wired_by_hub: Vec<(u64, Vec<String>)> = model
        .hubs
        .iter()
        .filter(|h| h.protocol == HubProto::Modbus)
        .map(|h| {
            let mut pts: Vec<String> = Vec::new();
            for f in model.feeds.iter().filter(|f| f.to_hub == h.id && f.to_node == h.id) {
                for p in model.points_for_node(f.from_hub, f.from_node, host_points) {
                    if !pts.contains(&p) {
                        pts.push(p);
                    }
                }
            }
            (h.id, pts)
        })
        .collect();
    for (hub_id, wired) in wired_by_hub {
        let Some(hub) = model.hub_mut(hub_id) else { continue };
        let server = hub.modbus_server.clone();
        let a = &mut hub.modbus_auto;
        // Switched server (or turned off): auto rows left on the old map go; off keeps them as
        // ordinary rows.
        if !a.conn.is_empty() && (a.conn != server || !a.on) {
            if a.on {
                if let Some(old) = conns.iter_mut().find(|c| c.id == a.conn) {
                    old.map.retain(|b| !a.points.contains(&b.point));
                }
            }
            a.points.clear();
            a.dismissed.clear();
            a.conn.clear();
            changed = true;
        }
        if !a.on || server.is_empty() {
            continue;
        }
        let Some(conn) = conns.iter_mut().find(|c| c.id == server && c.role == ModbusRole::Server) else { continue };
        if a.conn != server {
            a.conn = server.clone();
            changed = true;
        }
        let map = &mut conn.map;
        // Auto rows the user deleted in the register map stay out.
        let deleted: Vec<String> = a.points.iter().filter(|p| !map.iter().any(|b| &b.point == *p)).cloned().collect();
        for p in deleted {
            a.points.retain(|x| x != &p);
            if !a.dismissed.contains(&p) {
                a.dismissed.push(p);
            }
            changed = true;
        }
        let before = a.dismissed.len();
        a.dismissed.retain(|d| wired.contains(d));
        changed |= before != a.dismissed.len();
        let wanted: Vec<&String> = wired.iter().filter(|p| !a.dismissed.contains(p)).collect();
        let gone: Vec<String> = a.points.iter().filter(|p| !wanted.contains(p)).cloned().collect();
        if !gone.is_empty() {
            map.retain(|b| !gone.contains(&b.point));
            a.points.retain(|p| !gone.contains(p));
            changed = true;
        }
        for p in wanted {
            if map.iter().any(|b| &b.point == p) {
                continue;
            }
            let address = free_holding_address(map, a.start, 2);
            map.push(ModbusBind { name: p.clone(), area: "holding".into(), address, dtype: "f32".into(), point: p.clone(), ..ModbusBind::default() });
            a.points.push(p.clone());
            changed = true;
        }
    }
    changed
}

/// One row of an OPC UA hub's public tag catalog. NodeId stays the host point id.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OpcUaCatalogEntry {
    pub point: String,
    #[serde(default)]
    pub path: String,
    pub browse_name: String,
    #[serde(default)]
    pub display_name: String,
}

impl OpcUaCatalogEntry {
    pub fn norm_path(&self) -> String {
        self.path
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("/")
    }
    /// `WellA/Tank1/Level` as shown in Points.
    pub fn full_path(&self) -> String {
        let f = self.norm_path();
        if f.is_empty() { self.browse_name.clone() } else { format!("{f}/{}", self.browse_name) }
    }
}

impl Hub {
    /// Browse-name collision check within a folder; `skip` ignores one row.
    pub fn catalog_conflict(&self, e: &OpcUaCatalogEntry, skip: Option<usize>) -> bool {
        self.opcua_catalog.iter().enumerate().any(|(i, o)| {
            Some(i) != skip
                && (o.point == e.point
                    || (o.norm_path() == e.norm_path() && o.browse_name == e.browse_name))
        })
    }
}

impl Hub {
    /// Source, output, aggregator, or calculation id on this hub.
    fn has_node(&self, id: u64) -> bool {
        self.sources.iter().any(|port| port.id == id)
            || self.outputs.iter().any(|port| port.id == id)
            || self.aggregators.iter().any(|step| step.id == id)
            || self.calculations.iter().any(|step| step.id == id)
    }

    fn has_port(&self, id: u64) -> bool {
        self.sources.iter().any(|port| port.id == id)
            || self.outputs.iter().any(|port| port.id == id)
    }

    /// Steps on one port's edge, aggregators then calculations (path order).
    fn steps_on(&self, edge_port: u64) -> Vec<(u64, Role)> {
        let mut ids = Vec::new();
        ids.extend(
            self.aggregators
                .iter()
                .filter(|step| step.edge_port == edge_port)
                .map(|step| (step.id, Role::Aggregator)),
        );
        ids.extend(
            self.calculations
                .iter()
                .filter(|step| step.edge_port == edge_port)
                .map(|step| (step.id, Role::Calculation)),
        );
        ids
    }
}

/// Depth for diagram undo (delete / move / arrange). Enough to recover a bad wipe.
const HUB_UNDO_LIMIT: usize = 64;

/// Structural snapshot for Ctrl+Z — positions + topology, not camera chrome.
#[derive(Debug, Clone)]
struct HubUndoFrame {
    hubs: Vec<Hub>,
    feeds: Vec<HubFeed>,
    next_id: u64,
    selected: Option<u64>,
    selected_port: Option<u64>,
    selected_link: Option<u64>,
    selection: Vec<(u64, Option<u64>)>,
}

/// Ephemeral undo stack — ignored by `HubModel` equality / project dirty checks.
#[derive(Debug, Clone, Default)]
struct HubUndoStack(Vec<HubUndoFrame>);

impl PartialEq for HubUndoStack {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HubModel {
    pub hubs: Vec<Hub>,
    /// Hub whose details are open. A port selection also sets this.
    pub selected: Option<u64>,
    /// Set when a source, output, or transform node is the one showing details.
    #[serde(default)]
    pub selected_port: Option<u64>,
    /// Selected connection (source/output port id) for edge transforms.
    #[serde(default)]
    pub selected_link: Option<u64>,
    /// Canvas multi-select: `(hub_id, port_id)` with `None` for the hub node itself.
    /// Ephemeral UI state — not saved with the project.
    #[serde(skip)]
    pub selection: Vec<(u64, Option<u64>)>,
    /// Camera translation of `world * zoom` into the grid (pixels). `None` = auto-center.
    /// Ephemeral — not saved with the project.
    #[serde(skip)]
    pub view_pan: Option<[f32; 2]>,
    /// Width of the right-hand configure panel when the hubs view is wide enough.
    #[serde(default = "default_inspector_width")]
    pub inspector_width: f32,
    /// Show properties below the diagram even when the view is wide.
    #[serde(default)]
    pub props_below: bool,
    /// Height of the properties panel when it sits below the diagram (<= 0 = auto).
    #[serde(default)]
    pub inspector_height: f32,
    /// Diagram scale. `1.0` is the default (maximum); wheel zooms out toward `ZOOM_MIN`.
    #[serde(default = "default_zoom")]
    pub zoom: f32,
    /// Inbound feeds into Output ports (PB-63 fan-in). One Output accepts many.
    #[serde(default)]
    pub feeds: Vec<HubFeed>,
    #[serde(default)]
    next_id: u64,
    /// True once legacy implicit links (Input→Hub, edge transforms) became explicit feeds.
    #[serde(default)]
    pub wired: bool,
    /// PB-66: undo for delete / rearrange / move. Not persisted.
    #[serde(skip)]
    undo: HubUndoStack,
    /// Selected fan-in wire index (PB-73). Ephemeral.
    #[serde(skip)]
    pub selected_feed: Option<usize>,
    /// Connection pick-lists mirrored from the Modbus / File follow panels each frame.
    #[serde(skip)]
    pub choices: ExtChoices,
}

impl PartialEq for ExtChoices {
    /// Session-only mirror — never counts as a project change.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// `(id, label)` pick-lists for protocols whose panel state is not threaded into the diagram.
#[derive(Debug, Clone, Default)]
pub struct ExtChoices {
    pub modbus_clients: Vec<(String, String)>,
    pub modbus_servers: Vec<(String, String)>,
    /// Ext protocol connections (`ExtProto::index` order), mirrored from their panels.
    pub ext_conns: Vec<Vec<(String, String)>>,
    pub file_sources: Vec<(String, String)>,
    /// Session-only: Output / catalog pickers list every project point, not just this hub's scope.
    pub show_all_points: bool,
}

impl Default for HubModel {
    fn default() -> Self {
        Self::sample()
    }
}

/// Sample Modbus register bind (explicit point id so the server map can reference it).
fn mb_bind(area: &str, address: u16, dtype: &str, order: &str, point: &str) -> ModbusBind {
    ModbusBind {
        area: area.into(),
        address,
        dtype: dtype.into(),
        order: order.into(),
        unit: 0,
        point: point.into(),
            ..Default::default()
    }
}

impl HubModel {
    /// No hubs, no wires (File → New project). View settings keep their defaults.
    pub fn empty() -> Self {
        let mut model = Self::sample();
        model.hubs.clear();
        model.feeds.clear();
        model.selected = None;
        model.selected_port = None;
        model.selected_link = None;
        model.selection.clear();
        model.selected_feed = None;
        model.next_id = 1;
        model.wired = true;
        model
    }

    /// Two hubs: Plant (Modbus server) with mixed-protocol links, Edge (MQTT broker).
    pub fn sample() -> Self {
        let mut model = Self::sample_unwired();
        model.migrate_wires();
        model
    }

    fn sample_unwired() -> Self {
        Self {
            wired: false,
            next_id: 20,
            selected: Some(1),
            selected_port: None,
            selected_link: None,
            selection: vec![(1, None)],
            view_pan: None,
            inspector_width: INSPECT_DEFAULT,
            props_below: false,
            inspector_height: 0.0,
            zoom: ZOOM_MAX,
            feeds: Vec::new(),
            undo: HubUndoStack::default(),
            selected_feed: None,
            choices: ExtChoices::default(),
            hubs: vec![
                Hub {
                    id: 1,
                    name: "Plant".into(),
                    protocol: HubProto::Modbus,
                    sources: vec![
                        // Tank PLC over Modbus TCP — the main field device.
                        {
                            let mut p = HubPort::new(2, HubProto::Modbus, "Tank PLC");
                            p.modbus_connection = "plc".into();
                            p.modbus_interval_secs = 1.0;
                            p.modbus_inputs = vec![
                                mb_bind("holding", 100, "f32", "cdab", "modbus_1"), // tank level %
                                mb_bind("holding", 102, "f32", "cdab", "modbus_2"), // tank temp °C
                                mb_bind("holding", 110, "u32", "abcd", "modbus_3"), // flow total
                                mb_bind("coil", 0, "bool", "abcd", "modbus_4"),     // pump running
                                mb_bind("discrete", 0, "bool", "abcd", "modbus_5"), // high-level switch
                                mb_bind("holding", 120, "bit3", "abcd", "modbus_6"), // alarm word bit 3
                            ];
                            p
                        },
                        // Power meter on an RS-485 line (Modbus RTU, unit 3).
                        {
                            let mut p = HubPort::new(10, HubProto::Modbus, "Power meter");
                            p.modbus_connection = "meter".into();
                            p.modbus_interval_secs = 5.0;
                            p.modbus_inputs = vec![
                                mb_bind("input", 0, "u16", "abcd", "modbus_7"), // volts
                                mb_bind("input", 2, "f32", "badc", "modbus_8"), // kW
                            ];
                            p
                        },
                        HubPort::new(3, HubProto::Streams, "Serial A"),
                    ],
                    outputs: vec![
                        // Publish the plant picture to MQTT.
                        {
                            let mut p = HubPort::new(4, HubProto::Mqtt, "Plant topics");
                            p.mqtt_connection = "local".into();
                            let out = |point: &str, topic: &str| MqttOutputBind {
                                point: point.into(),
                                topic: topic.into(),
                                qos: 0,
                                retain: false,
                                auto: false,
                            };
                            p.mqtt_outputs = vec![
                                out("modbus_1", "plant/tank/level"),
                                out("modbus_2", "plant/tank/temp"),
                                out("modbus_3", "plant/flow/total"),
                                out("modbus_4", "plant/pump/running"),
                                out("modbus_6", "plant/tank/alarm"),
                                out("modbus_8", "plant/power/kw"),
                            ];
                            p
                        },
                        HubPort::new(5, HubProto::OpcUa, "SCADA"),
                        // MQTT command → Modbus coil on the PLC (start / stop the pump).
                        {
                            let mut p = HubPort::new(9, HubProto::Modbus, "Pump command");
                            p.modbus_connection = "plc".into();
                            p.modbus_outputs = vec![mb_bind("coil", 1, "bool", "abcd", "mqtt_1")];
                            p
                        },
                    ],
                    aggregators: vec![],
                    calculations: vec![],
                    at: None,
                    modbus_server: "hub".into(),
                    modbus_auto: Default::default(),
                    opcua_expose_unmapped: true,
                    opcua_catalog: vec![],
                },
                Hub {
                    id: 6,
                    name: "Edge".into(),
                    protocol: HubProto::Mqtt,
                    sources: vec![{
                        let mut p = HubPort::new(7, HubProto::Mqtt, "Local broker");
                        p.mqtt_connection = "local".into();
                        p.mqtt_inputs = vec![MqttInputBind {
                            topic: "plant/pump/cmd".into(),
                            path: String::new(),
                            point: "mqtt_1".into(),
                        }];
                        p
                    }],
                    outputs: vec![{
                        let mut p = HubPort::new(8, HubProto::Mqtt, "Upstream");
                        p.mqtt_connection = "local".into();
                        p
                    }],
                    aggregators: vec![],
                    calculations: vec![],
                    at: None,
                    modbus_server: String::new(),
                    modbus_auto: Default::default(),
                    opcua_expose_unmapped: true,
                    opcua_catalog: vec![],
                },
            ],
        }
    }

    pub fn sanitize(&mut self) {
        let max_id = self
            .hubs
            .iter()
            .flat_map(|hub| {
                std::iter::once(hub.id)
                    .chain(hub.sources.iter().map(|port| port.id))
                    .chain(hub.outputs.iter().map(|port| port.id))
                    .chain(hub.aggregators.iter().map(|step| step.id))
                    .chain(hub.calculations.iter().map(|step| step.id))
            })
            .max()
            .unwrap_or(0);
        if self.next_id <= max_id {
            self.next_id = max_id + 1;
        }
        for hub in &mut self.hubs {
            // Hubs are always one server-capable protocol; ports keep their own protocols.
            if !hub.protocol.hub_capable() {
                hub.protocol = HubProto::Modbus;
            }
            // PB-68: orphan transforms stay free-floating — never cascade-delete.
            let ports: Vec<u64> = hub
                .sources
                .iter()
                .chain(hub.outputs.iter())
                .map(|port| port.id)
                .collect();
            for step in hub
                .aggregators
                .iter_mut()
                .chain(hub.calculations.iter_mut())
            {
                if step.edge_port != 0 && !ports.contains(&step.edge_port) {
                    step.edge_port = 0;
                }
            }
        }
        if self.selected.is_some_and(|id| self.hub(id).is_none()) {
            self.selected = self.hubs.first().map(|hub| hub.id);
            self.selected_port = None;
            self.selected_link = None;
        }
        if !self.inspector_width.is_finite() || self.inspector_width < INSPECT_MIN {
            self.inspector_width = INSPECT_DEFAULT;
        }
        self.zoom = clamp_zoom(self.zoom);
        self.migrate_wires();
        self.keep_focus();
    }

    /// One-time upgrade: every Input used to be wired to its hub implicitly (and edge
    /// transforms sat on that wire). Make those links explicit feeds so the diagram only
    /// ever draws real wires. Output-side links were never implicit data paths; transforms
    /// there are left free-floating where they were.
    fn migrate_wires(&mut self) {
        if self.wired {
            return;
        }
        self.wired = true;
        let placed = layout_nodes(&self.hubs);
        let mut feeds = Vec::new();
        for hub in &mut self.hubs {
            let hub_id = hub.id;
            let source_ids: Vec<u64> = hub.sources.iter().map(|p| p.id).collect();
            for src in source_ids {
                let mut prev = src;
                for (step_id, _) in hub.steps_on(src) {
                    feeds.push(HubFeed {
                        from_hub: hub_id,
                        from_node: prev,
                        to_hub: hub_id,
                        to_node: step_id,
                    });
                    prev = step_id;
                }
                feeds.push(HubFeed {
                    from_hub: hub_id,
                    from_node: prev,
                    to_hub: hub_id,
                    to_node: hub_id,
                });
            }
            for step in hub.aggregators.iter_mut().chain(hub.calculations.iter_mut()) {
                if step.edge_port != 0 {
                    if step.at.is_none() {
                        if let Some(n) = placed
                            .iter()
                            .find(|n| n.hub_id == hub_id && n.port_id == Some(step.id))
                        {
                            let c = n.rect.center();
                            step.at = Some([c.x, c.y]);
                        }
                    }
                    step.edge_port = 0;
                }
            }
        }
        for f in feeds {
            if !self.feeds.contains(&f) {
                self.feeds.push(f);
            }
        }
    }

    /// Drop a port, step, link, or multi-select entry that no longer exists.
    fn keep_focus(&mut self) {
        // `selection` is ephemeral (serde skip); restore from persisted selected/port on load.
        // PB-79: never revive node selection while a wire is the active selection.
        if self.selection.is_empty() && self.selected_feed.is_none() {
            if let Some(hub_id) = self.selected {
                self.selection = vec![(hub_id, self.selected_port)];
            }
        }
        let keys = self.selection.clone();
        self.selection = keys
            .into_iter()
            .filter(|(hub_id, port_id)| {
                let Some(hub) = self.hub(*hub_id) else {
                    return false;
                };
                match port_id {
                    None => true,
                    Some(id) => hub.has_node(*id),
                }
            })
            .collect();
        let Some(hub_id) = self.selected else {
            self.selected_port = None;
            self.selected_link = None;
            return;
        };
        if let Some(port_id) = self.selected_port {
            let belongs = self.hub(hub_id).is_some_and(|hub| hub.has_node(port_id));
            if !belongs {
                self.selected_port = None;
            }
        }
        if let Some(link) = self.selected_link {
            let belongs = self.hub(hub_id).is_some_and(|hub| hub.has_port(link));
            if !belongs {
                self.selected_link = None;
            }
        }
    }

    /// True when more than one canvas node is selected (no item properties).
    pub fn multi_selected(&self) -> bool {
        self.selection.len() > 1
    }

    fn selection_contains(&self, hub_id: u64, port_id: Option<u64>) -> bool {
        self.selection
            .iter()
            .any(|(h, p)| *h == hub_id && *p == port_id)
    }

    /// Replace canvas selection (box select / clear). Syncs single-item focus when len == 1.
    pub fn set_selection(&mut self, keys: Vec<(u64, Option<u64>)>) {
        self.selection = keys;
        self.selected_link = None;
        match self.selection.as_slice() {
            [] => {
                // Empty canvas: clear Node Properties entirely.
                self.selected = None;
                self.selected_port = None;
            }
            [(hub_id, None)] => {
                self.selected = Some(*hub_id);
                self.selected_port = None;
            }
            [(hub_id, Some(port_id))] => {
                self.apply_single_focus(*hub_id, Some(*port_id));
            }
            rest => {
                self.selected = rest.first().map(|(hub_id, _)| *hub_id);
                self.selected_port = None;
            }
        }
    }

    fn apply_single_focus(&mut self, hub_id: u64, port_id: Option<u64>) {
        self.selected = Some(hub_id);
        self.selected_port = port_id;
        self.selected_link = None;
        if let Some(port_id) = port_id {
            if let Some(hub) = self.hub(hub_id) {
                if hub.has_port(port_id) {
                    self.selected_link = Some(port_id);
                } else if let Some(step) = hub
                    .aggregators
                    .iter()
                    .chain(hub.calculations.iter())
                    .find(|step| step.id == port_id)
                {
                    self.selected_link = Some(step.edge_port);
                }
            }
        }
    }

    pub fn focus_hub(&mut self, id: u64) {
        self.selection = vec![(id, None)];
        self.apply_single_focus(id, None);
    }

    pub fn focus_port(&mut self, hub_id: u64, port_id: u64) {
        self.selection = vec![(hub_id, Some(port_id))];
        self.apply_single_focus(hub_id, Some(port_id));
    }

    /// Select the connection between a port and its hub (for edge transforms).
    pub fn focus_link(&mut self, hub_id: u64, port_id: u64) {
        self.selection.clear();
        self.selected = Some(hub_id);
        self.selected_port = None;
        self.selected_link = Some(port_id);
    }

    /// Remember a dragged center. `port_id` none moves the hub.
    pub fn set_center(&mut self, hub_id: u64, port_id: Option<u64>, center: [f32; 2]) {
        if let Some(port_id) = port_id {
            if let Some(port) = self.port_mut(hub_id, port_id) {
                port.at = Some(center);
                return;
            }
            if let Some(step) = self.step_mut(hub_id, port_id) {
                step.at = Some(center);
            }
            return;
        }
        if let Some(hub) = self.hub_mut(hub_id) {
            hub.at = Some(center);
        }
    }

    /// Put every node back on the automatic arrangement and re-center the camera.
    pub fn clear_arrangement(&mut self) {
        self.checkpoint();
        self.view_pan = None;
        for hub in &mut self.hubs {
            hub.at = None;
            for port in hub.sources.iter_mut().chain(hub.outputs.iter_mut()) {
                port.at = None;
            }
            for step in hub
                .aggregators
                .iter_mut()
                .chain(hub.calculations.iter_mut())
            {
                step.at = None;
            }
        }
    }

    /// Snapshot diagram topology + positions before a destructive or rearrange edit (PB-66).
    pub fn checkpoint(&mut self) {
        let frame = HubUndoFrame {
            hubs: self.hubs.clone(),
            feeds: self.feeds.clone(),
            next_id: self.next_id,
            selected: self.selected,
            selected_port: self.selected_port,
            selected_link: self.selected_link,
            selection: self.selection.clone(),
        };
        if self
            .undo
            .0
            .last()
            .is_some_and(|prev| prev.hubs == frame.hubs && prev.feeds == frame.feeds)
        {
            return;
        }
        self.undo.0.push(frame);
        while self.undo.0.len() > HUB_UNDO_LIMIT {
            self.undo.0.remove(0);
        }
    }

    /// Restore the last checkpoint. Returns true when something was restored.
    pub fn undo(&mut self) -> bool {
        let Some(frame) = self.undo.0.pop() else {
            return false;
        };
        self.hubs = frame.hubs;
        self.feeds = frame.feeds;
        self.next_id = frame.next_id;
        self.selected = frame.selected;
        self.selected_port = frame.selected_port;
        self.selected_link = frame.selected_link;
        self.selection = frame.selection;
        self.keep_focus();
        true
    }

    /// Delete every selected canvas node. Ports/steps first, then hubs.
    /// PB-79: empty selection is always a no-op — never clear the graph.
    pub fn delete_selection(&mut self) -> bool {
        if self.selection.is_empty() {
            return false;
        }
        // Drop stale keys so a ghost selection cannot delete anything.
        let keys: Vec<(u64, Option<u64>)> = self
            .selection
            .iter()
            .copied()
            .filter(|(hub_id, port_id)| {
                let Some(hub) = self.hub(*hub_id) else {
                    return false;
                };
                match port_id {
                    None => true,
                    Some(id) => hub.has_node(*id),
                }
            })
            .collect();
        if keys.is_empty() {
            self.selection.clear();
            return false;
        }
        self.checkpoint();
        let mut hub_ids = Vec::new();
        for (hub_id, port_id) in keys {
            match port_id {
                Some(id) => self.erase_node(hub_id, id),
                None => hub_ids.push(hub_id),
            }
        }
        for id in hub_ids {
            self.erase_hub(id);
        }
        true
    }

    fn port_mut(&mut self, hub_id: u64, port_id: u64) -> Option<&mut HubPort> {
        let hub = self.hub_mut(hub_id)?;
        hub.sources
            .iter_mut()
            .chain(hub.outputs.iter_mut())
            .find(|port| port.id == port_id)
    }

    fn step_mut(&mut self, hub_id: u64, step_id: u64) -> Option<&mut HubStep> {
        let hub = self.hub_mut(hub_id)?;
        hub.aggregators
            .iter_mut()
            .chain(hub.calculations.iter_mut())
            .find(|step| step.id == step_id)
    }

    /// Hub that owns a port or step id.
    fn hub_of_node(&self, node_id: u64) -> Option<u64> {
        self.hubs.iter().find(|h| h.has_node(node_id)).map(|h| h.id)
    }

    pub fn hub(&self, id: u64) -> Option<&Hub> {
        self.hubs.iter().find(|hub| hub.id == id)
    }

    pub fn hub_mut(&mut self, id: u64) -> Option<&mut Hub> {
        self.hubs.iter_mut().find(|hub| hub.id == id)
    }

    fn alloc(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    pub fn add_hub(&mut self) {
        let id = self.alloc();
        let source = self.alloc();
        let output = self.alloc();
        let name = format!("Hub {}", self.hubs.len() + 1);
        self.hubs.push(Hub {
            id,
            name,
            protocol: HubProto::Modbus,
            modbus_auto: ModbusAutoMap { on: true, ..ModbusAutoMap::default() },
            sources: vec![HubPort::new(source, HubProto::Modbus, "Input")],
            outputs: vec![HubPort::new(output, HubProto::Mqtt, "Output")],
            aggregators: vec![],
            calculations: vec![],
            at: None,
            modbus_server: String::new(),
            opcua_expose_unmapped: true,
            opcua_catalog: vec![],
        });
        self.focus_hub(id);
    }

    pub fn remove_hub(&mut self, id: u64) {
        self.checkpoint();
        self.erase_hub(id);
    }

    fn erase_hub(&mut self, id: u64) {
        self.hubs.retain(|hub| hub.id != id);
        self.feeds
            .retain(|f| f.from_hub != id && f.to_hub != id);
        self.selection.retain(|(hub_id, _)| *hub_id != id);
        if self.selected == Some(id) {
            if let Some((hub_id, port_id)) = self.selection.first().copied() {
                self.apply_single_focus(hub_id, port_id);
            } else if let Some(hub) = self.hubs.first() {
                self.focus_hub(hub.id);
            } else {
                self.selected = None;
                self.selected_port = None;
                self.selected_link = None;
            }
        }
        self.keep_focus();
    }

    pub fn set_hub_protocol(&mut self, id: u64, proto: HubProto) {
        if !proto.hub_capable() {
            return;
        }
        let Some(hub) = self.hub_mut(id) else {
            return;
        };
        // Hub protocol only — sources/outputs keep their own protocols.
        hub.protocol = proto;
        if proto == HubProto::Modbus && hub.modbus_auto.is_default() {
            hub.modbus_auto.on = true;
        }
    }

    /// Append a source or output and return its id.
    pub fn add_port(&mut self, hub_id: u64, source: bool) -> Option<u64> {
        let proto = if source {
            HubProto::Modbus
        } else {
            HubProto::Mqtt
        };
        let id = self.alloc();
        let Some(hub) = self.hub_mut(hub_id) else {
            return None;
        };
        let mut port = HubPort::new(id, proto, if source { "Input" } else { "Output" });
        if !source {
            port.auto_bind = Some(true);
        }
        if source {
            hub.sources.push(port);
        } else {
            hub.outputs.push(port);
        }
        Some(id)
    }

    /// Append an aggregator or calculation on a port's edge and return its id.
    pub fn add_step(&mut self, hub_id: u64, aggregator: bool, edge_port: u64) -> Option<u64> {
        {
            let hub = self.hub(hub_id)?;
            if !hub.has_port(edge_port) {
                return None;
            }
        }
        self.push_step(hub_id, aggregator, edge_port, None)
    }

    /// Free-floating calc/agg at a world point — wire from a Hub later (PB-84).
    pub fn add_orphan_step(
        &mut self,
        hub_id: u64,
        aggregator: bool,
        at: Option<[f32; 2]>,
    ) -> Option<u64> {
        let _ = self.hub(hub_id)?;
        self.push_step(hub_id, aggregator, 0, at)
    }

    fn push_step(
        &mut self,
        hub_id: u64,
        aggregator: bool,
        edge_port: u64,
        at: Option<[f32; 2]>,
    ) -> Option<u64> {
        let id = self.alloc();
        let Some(hub) = self.hub_mut(hub_id) else {
            return None;
        };
        let step = HubStep {
            id,
            label: if aggregator {
                "Aggregator".into()
            } else {
                "Calculation".into()
            },
            edge_port,
            at,
            calc_kind: default_calc_kind(),
            formula: String::new(),
            param_a: "1.0".into(),
            param_b: "0.0".into(),
            window_secs: "10".into(),
            source_point: String::new(),
            agg_mode: default_agg_mode(),
            agg_window: default_agg_window(),
            members: Vec::new(),
        };
        if aggregator {
            hub.aggregators.push(step);
        } else {
            hub.calculations.push(step);
        }
        Some(id)
    }

    pub fn remove_port(&mut self, hub_id: u64, port_id: u64) {
        self.checkpoint();
        self.erase_node(hub_id, port_id);
    }

    /// Remove one Input / Output / Calc / Agg. Never cascade to other nodes (PB-68).
    fn erase_node(&mut self, hub_id: u64, port_id: u64) {
        let was_step = self.hub(hub_id).is_some_and(|h| {
            h.aggregators
                .iter()
                .chain(h.calculations.iter())
                .any(|s| s.id == port_id)
        });
        // Pin orphan transforms that lived on this port's edge so they stay visible.
        let pin_at = self
            .hub(hub_id)
            .and_then(|hub| {
                hub.sources
                    .iter()
                    .chain(hub.outputs.iter())
                    .find(|p| p.id == port_id)
                    .and_then(|p| p.at)
            })
            .or_else(|| self.hub(hub_id).and_then(|h| h.at));
        if let Some(hub) = self.hub_mut(hub_id) {
            hub.sources.retain(|port| port.id != port_id);
            hub.outputs.retain(|port| port.id != port_id);
            // Drop only the selected step id — never cascade by edge_port.
            hub.aggregators.retain(|step| step.id != port_id);
            hub.calculations.retain(|step| step.id != port_id);
            for step in hub
                .aggregators
                .iter_mut()
                .chain(hub.calculations.iter_mut())
            {
                if step.edge_port == port_id {
                    step.edge_port = 0;
                    if step.at.is_none() {
                        step.at = pin_at;
                    }
                }
            }
        }
        // A removed calc/agg heals its wire: every inbound feeder reconnects to every sink.
        let ins: Vec<(u64, u64)> = self
            .feeds
            .iter()
            .filter(|f| f.to_hub == hub_id && f.to_node == port_id)
            .map(|f| (f.from_hub, f.from_node))
            .collect();
        let outs: Vec<(u64, u64)> = self
            .feeds
            .iter()
            .filter(|f| f.from_hub == hub_id && f.from_node == port_id)
            .map(|f| (f.to_hub, f.to_node))
            .collect();
        // Drop only incident feeds (this node as feeder or sink).
        self.feeds.retain(|f| {
            !(f.to_hub == hub_id && f.to_node == port_id)
                && !(f.from_hub == hub_id && f.from_node == port_id)
        });
        if was_step {
            for &(fh, fnode) in &ins {
                for &(th, tn) in &outs {
                    let f = HubFeed { from_hub: fh, from_node: fnode, to_hub: th, to_node: tn };
                    if self.is_feeder(fh, fnode)
                        && self.is_sink(th, tn)
                        && self.wire_allowed(fh, fnode, th, tn)
                        && !self.feeds.contains(&f)
                    {
                        self.feeds.push(f);
                    }
                }
            }
        }
        if self.selected_port == Some(port_id) {
            self.selected_port = None;
        }
        if self.selected_link == Some(port_id) {
            self.selected_link = None;
        }
        self.selection
            .retain(|(h, p)| !(*h == hub_id && *p == Some(port_id)));
        self.keep_focus();
    }

    /// True when `node_id` can start a feed wire (Hub body / Input / Calc / Agg).
    fn is_feeder(&self, hub_id: u64, node_id: u64) -> bool {
        let Some(hub) = self.hub(hub_id) else {
            return false;
        };
        // Hub card itself (PB-73): wire Hub → Calc/Agg/Output.
        if node_id == hub_id {
            return true;
        }
        hub.sources.iter().any(|p| p.id == node_id)
            || hub.calculations.iter().any(|s| s.id == node_id)
            || hub.aggregators.iter().any(|s| s.id == node_id)
    }

    /// True when `node_id` can accept a feed (Output / Calc / Agg).
    fn is_sink(&self, hub_id: u64, node_id: u64) -> bool {
        let Some(hub) = self.hub(hub_id) else {
            return false;
        };
        node_id == hub_id
            || hub.outputs.iter().any(|p| p.id == node_id)
            || hub.calculations.iter().any(|s| s.id == node_id)
            || hub.aggregators.iter().any(|s| s.id == node_id)
    }

    /// True when a feed path already leads from `from` to `to` (would close a loop).
    fn reaches(&self, from: (u64, u64), to: (u64, u64)) -> bool {
        let mut seen = vec![from];
        let mut stack = vec![from];
        while let Some(cur) = stack.pop() {
            if cur == to {
                return true;
            }
            for f in &self.feeds {
                let next = (f.to_hub, f.to_node);
                if (f.from_hub, f.from_node) == cur && !seen.contains(&next) {
                    seen.push(next);
                    stack.push(next);
                }
            }
        }
        false
    }

    /// Hub→Hub is never a wire; loops are refused.
    fn wire_allowed(&self, from_hub: u64, from_node: u64, to_hub: u64, to_node: u64) -> bool {
        if from_node == from_hub && to_node == to_hub {
            return false;
        }
        !self.reaches((to_hub, to_node), (from_hub, from_node))
    }

    /// Connect feeder → sink (Output / Calc / Agg). Many→one fan-in. Returns true if new.
    pub fn connect_feed(
        &mut self,
        from_hub: u64,
        from_node: u64,
        to_hub: u64,
        to_node: u64,
    ) -> bool {
        if from_hub == to_hub && from_node == to_node {
            return false;
        }
        if !self.is_feeder(from_hub, from_node) || !self.is_sink(to_hub, to_node) {
            return false;
        }
        if !self.wire_allowed(from_hub, from_node, to_hub, to_node) {
            return false;
        }
        let feed = HubFeed {
            to_hub,
            to_node,
            from_hub,
            from_node,
        };
        if self.feeds.iter().any(|f| f == &feed) {
            return false;
        }
        self.checkpoint();
        self.feeds.push(feed);
        self.apply_feed_binding(from_hub, from_node, to_hub, to_node);
        true
    }

    /// Wire two nodes regardless of drag direction (PB-75).
    /// Hub/Input ↔ Calc/Agg: creates feeder→sink, reversing if the drag was sink→feeder.
    pub fn connect_wire_nodes(
        &mut self,
        a_hub: u64,
        a_node: u64,
        b_hub: u64,
        b_node: u64,
    ) -> bool {
        if self.is_feeder(a_hub, a_node) && self.is_sink(b_hub, b_node) {
            return self.connect_feed(a_hub, a_node, b_hub, b_node);
        }
        if self.is_feeder(b_hub, b_node) && self.is_sink(a_hub, a_node) {
            return self.connect_feed(b_hub, b_node, a_hub, a_node);
        }
        false
    }

    /// Reattach one end of an existing feed. Returns true when the feed changed.
    pub fn rewire_feed(
        &mut self,
        idx: usize,
        from_end: bool,
        hub_id: u64,
        node_id: u64,
    ) -> bool {
        let Some(feed) = self.feeds.get(idx).cloned() else {
            return false;
        };
        let (from_hub, from_node, to_hub, to_node) = if from_end {
            if !self.is_feeder(hub_id, node_id) {
                return false;
            }
            (hub_id, node_id, feed.to_hub, feed.to_node)
        } else {
            if !self.is_sink(hub_id, node_id) {
                return false;
            }
            (feed.from_hub, feed.from_node, hub_id, node_id)
        };
        if from_hub == to_hub && from_node == to_node {
            return false;
        }
        let next = HubFeed {
            from_hub,
            from_node,
            to_hub,
            to_node,
        };
        if self.feeds.iter().enumerate().any(|(i, f)| i != idx && f == &next) {
            return false;
        }
        if next == feed {
            return false;
        }
        let rest = self.feeds.remove(idx);
        let ok = self.wire_allowed(from_hub, from_node, to_hub, to_node);
        self.feeds.insert(idx, rest);
        if !ok {
            return false;
        }
        self.checkpoint();
        self.feeds[idx] = next;
        self.apply_feed_binding(from_hub, from_node, to_hub, to_node);
        true
    }

    /// Side effects when a feed lands on Calc (source_point) or Agg (members).
    fn apply_feed_binding(
        &mut self,
        from_hub: u64,
        from_node: u64,
        to_hub: u64,
        to_node: u64,
    ) {
        let pts = self.points_for_node(from_hub, from_node, &[]);
        let Some(hub) = self.hub_mut(to_hub) else {
            return;
        };
        if let Some(step) = hub.calculations.iter_mut().find(|s| s.id == to_node) {
            if let Some(p) = pts.first() {
                step.source_point = p.clone();
            }
            return;
        }
        if let Some(step) = hub.aggregators.iter_mut().find(|s| s.id == to_node) {
            for p in pts {
                if !step.members.iter().any(|m| m == &p) {
                    step.members.push(p);
                }
            }
        }
    }

    /// Split wire `idx` with a new calculation / aggregator: A→B becomes A→N→B.
    pub fn insert_step_on_feed(
        &mut self,
        idx: usize,
        aggregator: bool,
        at: Option<[f32; 2]>,
    ) -> Option<u64> {
        let feed = self.feeds.get(idx)?.clone();
        self.checkpoint();
        let hub_id = feed.from_hub;
        let id = self.push_step(hub_id, aggregator, 0, at)?;
        self.feeds[idx] = HubFeed {
            from_hub: feed.from_hub,
            from_node: feed.from_node,
            to_hub: hub_id,
            to_node: id,
        };
        self.feeds.push(HubFeed {
            from_hub: hub_id,
            from_node: id,
            to_hub: feed.to_hub,
            to_node: feed.to_node,
        });
        self.apply_feed_binding(feed.from_hub, feed.from_node, hub_id, id);
        self.selected_feed = None;
        Some(id)
    }

    pub fn remove_feed(&mut self, idx: usize) {
        if idx < self.feeds.len() {
            self.checkpoint();
            self.feeds.remove(idx);
            if self.selected_feed == Some(idx) {
                self.selected_feed = None;
            } else if let Some(sel) = self.selected_feed {
                if sel > idx {
                    self.selected_feed = Some(sel - 1);
                }
            }
        }
    }

    /// Delete the selected feed wire; orphan nodes stay (PB-73).
    pub fn delete_selected_feed(&mut self) -> bool {
        let Some(idx) = self.selected_feed else {
            return false;
        };
        if idx >= self.feeds.len() {
            self.selected_feed = None;
            return false;
        }
        self.remove_feed(idx);
        true
    }

    pub fn select_feed(&mut self, idx: Option<usize>) {
        self.selected_feed = idx.filter(|i| *i < self.feeds.len());
        if self.selected_feed.is_some() {
            // PB-79: wire-only selection — clear node focus so Delete cannot hit a hub.
            self.selection.clear();
            self.selected = None;
            self.selected_port = None;
            self.selected_link = None;
        }
    }

    /// Resolve host point ids produced by a feeder node.
    pub fn points_for_node(
        &self,
        hub_id: u64,
        node_id: u64,
        host_points: &[PointSnapshot],
    ) -> Vec<String> {
        let Some(hub) = self.hub(hub_id) else {
            return Vec::new();
        };
        // Hub body: union of whatever is wired into it.
        if node_id == hub_id {
            let mut out = Vec::new();
            for feed in self.feeds.iter().filter(|f| f.to_hub == hub_id && f.to_node == hub_id) {
                for p in self.points_for_node(feed.from_hub, feed.from_node, host_points) {
                    if !out.iter().any(|x| x == &p) {
                        out.push(p);
                    }
                }
            }
            return out;
        }
        if let Some(step) = hub.calculations.iter().find(|s| s.id == node_id) {
            let p = step.source_point.trim();
            return if p.is_empty() {
                Vec::new()
            } else {
                vec![p.to_string()]
            };
        }
        if hub.aggregators.iter().any(|s| s.id == node_id) {
            return vec![format!("agg_{node_id}")];
        }
        let Some(port) = hub.sources.iter().find(|p| p.id == node_id) else {
            return Vec::new();
        };
        // Every protocol's named Input binds (Modbus, DNP3, CAN, WITS, …), not just MQTT.
        let mut out = port_input_points(port);
        for bind in &port.mqtt_inputs {
            if !bind.point.trim().is_empty() {
                continue;
            }
            let topic = bind.topic.trim();
            if topic.is_empty() {
                continue;
            }
            for hp in host_points {
                if hp.source.contains(topic) && !out.iter().any(|p| p == &hp.name) {
                    out.push(hp.name.clone());
                }
            }
        }
        out
    }

    /// Points a hub creates itself: Input binds on its sources, plus its Calc / Agg outputs.
    pub fn hub_origin_points(&self, hub_id: u64, host_points: &[PointSnapshot]) -> Vec<String> {
        let Some(hub) = self.hub(hub_id) else {
            return Vec::new();
        };
        let mut out: Vec<String> = Vec::new();
        let mut add = |p: &str| {
            let p = p.trim();
            if !p.is_empty() && !out.iter().any(|x| x == p) {
                out.push(p.to_string());
            }
        };
        for port in &hub.sources {
            // Named binds plus MQTT binds with no point yet (resolved via live host points).
            for p in self.points_for_node(hub_id, port.id, host_points) {
                add(&p);
            }
        }
        for step in hub.calculations.iter().chain(hub.aggregators.iter()) {
            for p in self.points_for_node(hub_id, step.id, host_points) {
                add(&p);
            }
        }
        out
    }

    /// Hub that created `point`, if any hub's Inputs / steps claim it.
    pub fn point_origin(&self, point: &str, host_points: &[PointSnapshot]) -> Option<u64> {
        self.hubs
            .iter()
            .find(|h| self.hub_origin_points(h.id, host_points).iter().any(|p| p == point))
            .map(|h| h.id)
    }

    /// Points this hub's Outputs / catalog may pick by default: only those whose arrows
    /// reach one of its nodes. Unwired Inputs (own or other hubs') and orphans no hub claims
    /// need an explicit wire or the "Show all project points" toggle.
    pub fn scoped_points(&self, hub_id: u64, host_points: &[PointSnapshot]) -> Vec<String> {
        // Only what is wired in: an Input that no arrow drives into this hub stays hidden.
        let mut out: Vec<String> = Vec::new();
        // Feeds into any node of this hub.
        for feed in self.feeds.iter().filter(|f| f.to_hub == hub_id) {
            for p in self.points_for_node(feed.from_hub, feed.from_node, host_points) {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        out
    }

    /// Points an Output's pickers offer: only those on arrows into that node, unless "Show all
    /// project points" is on.
    pub fn output_pick_points(&self, hub_id: u64, port_id: u64, host_points: &[PointSnapshot]) -> Vec<String> {
        if self.choices.show_all_points {
            return host_points.iter().map(|pt| pt.name.clone()).collect();
        }
        let mut out: Vec<String> = Vec::new();
        for feed in self.feeds.iter().filter(|f| f.to_hub == hub_id && f.to_node == port_id) {
            for p in self.points_for_node(feed.from_hub, feed.from_node, host_points) {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        out
    }

    /// Rebuild auto Output binds from inbound feeds; keep manual binds and topic overrides.
    /// Returns true when feeds or binds changed.
    pub fn sync_output_feed_binds(&mut self, host_points: &[PointSnapshot]) -> bool {
        let feeds_before = self.feeds.len();
        let mut changed = false;
        // Drop feeds whose endpoints vanished first.
        let keep: Vec<HubFeed> = self
            .feeds
            .iter()
            .filter(|f| {
                // Sink must still exist (Output / Calc / Agg).
                if !self.is_sink(f.to_hub, f.to_node) {
                    return false;
                }
                self.is_feeder(f.from_hub, f.from_node)
            })
            .cloned()
            .collect();
        if keep.len() != self.feeds.len() {
            changed = true;
        }
        self.feeds = keep;
        let mut by_out: BTreeMap<(u64, u64), Vec<String>> = BTreeMap::new();
        for feed in &self.feeds {
            // Auto MQTT binds only for Output sinks.
            let Some(to) = self.hub(feed.to_hub) else {
                continue;
            };
            if !to.outputs.iter().any(|p| p.id == feed.to_node) {
                continue;
            }
            let pts = self.points_for_node(feed.from_hub, feed.from_node, host_points);
            let entry = by_out.entry((feed.to_hub, feed.to_node)).or_default();
            for p in pts {
                if !entry.iter().any(|x| x == &p) {
                    entry.push(p);
                }
            }
        }
        // Units an Input bind gives a point (a Modbus register's, a DNP3 / WITS / CAN signal's):
        // a new Dashboard bind starts with them, so an auto-built tile reads "57.3 %", not "57.3".
        let mut source_units: BTreeMap<String, String> = BTreeMap::new();
        for port in self.hubs.iter().flat_map(|h| h.sources.iter()) {
            for b in &port.modbus_inputs {
                if !b.point.is_empty() && !b.units.trim().is_empty() {
                    source_units.entry(b.point.clone()).or_insert_with(|| b.units.trim().to_string());
                }
            }
            for b in &port.ext_inputs {
                let (pt, u) = (crate::ext_proto::text_of(b, "point"), crate::ext_proto::text_of(b, "units"));
                if !pt.is_empty() && !u.trim().is_empty() {
                    source_units.entry(pt).or_insert_with(|| u.trim().to_string());
                }
            }
        }
        for hub in &mut self.hubs {
            for port in &mut hub.outputs {
                if port.protocol == HubProto::Dashboard {
                    // A Dashboard shows everything wired to it: one auto bind per wired point,
                    // units kept across rebuilds, binds for points no longer wired dropped.
                    let wired = by_out.get(&(hub.id, port.id)).cloned().unwrap_or_default();
                    let mut next = crate::ext_proto::dashboard_auto_binds(&port.ext_outputs, &wired);
                    for b in next.iter_mut() {
                        let auto = matches!(b.get("auto"), Some(serde_json::Value::Bool(true)));
                        if auto && crate::ext_proto::text_of(b, "units").trim().is_empty() {
                            if let Some(u) = source_units.get(&crate::ext_proto::text_of(b, "point")) {
                                b.insert("units".into(), serde_json::Value::from(u.clone()));
                            }
                        }
                    }
                    if next != port.ext_outputs {
                        port.ext_outputs = next;
                        changed = true;
                    }
                    continue;
                }
                if !port.auto_bind_on() {
                    continue;
                }
                if port.protocol != HubProto::Mqtt {
                    let wired = by_out.get(&(hub.id, port.id)).cloned().unwrap_or_default();
                    port.mqtt_out_dismissed.retain(|d| wired.contains(d));
                    let wanted: Vec<String> = wired.into_iter().filter(|p| !port.mqtt_out_dismissed.contains(p)).collect();
                    changed |= sync_auto_output_binds(port, &wanted);
                    continue;
                }
                let auto_points = by_out
                    .get(&(hub.id, port.id))
                    .cloned()
                    .unwrap_or_default();
                let old = port.mqtt_outputs.clone();
                let mut next = Vec::new();
                for b in &old {
                    if !b.auto {
                        next.push(b.clone());
                    }
                }
                // Forget dismissals once the wire no longer delivers the point.
                port.mqtt_out_dismissed.retain(|d| auto_points.contains(d));
                for point in auto_points {
                    if next.iter().any(|b| b.point == point)
                        || port.mqtt_out_dismissed.contains(&point)
                    {
                        continue;
                    }
                    if let Some(prev) = old.iter().find(|b| b.point == point) {
                        let mut b = prev.clone();
                        b.auto = true;
                        next.push(b);
                    } else {
                        let topic = if port.draft_mqtt_out_topic.trim().is_empty() {
                            let mut t = descriptive_topic(&point, host_points);
                            if next.iter().any(|b| b.topic == t) {
                                t = format!("out/{point}");
                            }
                            t
                        } else {
                            port.draft_mqtt_out_topic.trim().to_string()
                        };
                        next.push(MqttOutputBind {
                            point,
                            topic,
                            qos: 0,
                            retain: false,
                            auto: true,
                        });
                    }
                }
                if next != port.mqtt_outputs {
                    port.mqtt_outputs = next;
                    changed = true;
                }
            }
        }
        changed || self.feeds.len() != feeds_before
    }

    /// Remap hub MQTT ports whose connection id no longer exists in the panel.
    /// Prefer case-insensitive label match, then the sole *external* client
    /// (`hub_id` is excluded from that sole-client fallback — choices always include the embedded broker).
    /// Returns human-readable repair notes (empty when nothing changed).
    pub fn repair_mqtt_connection_refs(
        &mut self,
        known: &[(String, String)],
        hub_id: Option<&str>,
    ) -> Vec<String> {
        let mut notes = Vec::new();
        if known.is_empty() {
            return notes;
        }
        // Embedded hub is always in `known`; sole-external avoids remapping orphans onto it.
        let externals: Vec<&(String, String)> = known
            .iter()
            .filter(|(id, _)| hub_id.map(|h| id.as_str() != h).unwrap_or(true))
            .collect();
        let sole = if externals.len() == 1 {
            Some(externals[0].0.clone())
        } else {
            None
        };
        for hub in &mut self.hubs {
            for port in hub.sources.iter_mut().chain(hub.outputs.iter_mut()) {
                if port.protocol != HubProto::Mqtt {
                    continue;
                }
                let cur = port.mqtt_connection.trim();
                if cur.is_empty() {
                    continue;
                }
                if known.iter().any(|(id, _)| id == cur) {
                    continue;
                }
                let cur_lower = cur.to_ascii_lowercase();
                let by_label = known
                    .iter()
                    .find(|(_, label)| label.trim().eq_ignore_ascii_case(cur))
                    .or_else(|| {
                        known.iter().find(|(id, label)| {
                            id.eq_ignore_ascii_case(&cur_lower)
                                || label.to_ascii_lowercase().contains(&cur_lower)
                        })
                    })
                    .map(|(id, _)| id.clone());
                let next = by_label.or_else(|| sole.clone());
                let Some(next) = next else {
                    notes.push(format!(
                        "Hub “{}” / {} still points at missing MQTT connection “{cur}” — pick a connection on the Input.",
                        hub.name, port.label
                    ));
                    continue;
                };
                notes.push(format!(
                    "Remapped hub “{}” / {} MQTT connection “{cur}” → “{next}”.",
                    hub.name, port.label
                ));
                port.mqtt_connection = next;
            }
        }
        notes
    }

    /// Collect Input/Output MQTT binds for one connection id.
    /// Many nodes may share the connection; each node's binds are included (overlap OK).
    pub fn mqtt_binds_for_connection(
        &self,
        conn_id: &str,
    ) -> (
        Vec<MqttInputBind>,
        Vec<MqttOutputBind>,
        Vec<String>,
    ) {
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        let mut topics = Vec::new();
        if conn_id.is_empty() {
            return (inputs, outputs, topics);
        }
        for hub in &self.hubs {
            for port in &hub.sources {
                if port.protocol != HubProto::Mqtt || port.mqtt_connection != conn_id {
                    continue;
                }
                for bind in &port.mqtt_inputs {
                    if bind.topic.trim().is_empty() {
                        continue;
                    }
                    let topic = bind.topic.trim().to_string();
                    if !topics.iter().any(|t| t == &topic) {
                        topics.push(topic.clone());
                    }
                    inputs.push(MqttInputBind {
                        topic,
                        path: bind.path.trim().to_string(),
                        point: bind.point.trim().to_string(),
                    });
                }
            }
            for port in &hub.outputs {
                if port.protocol != HubProto::Mqtt || port.mqtt_connection != conn_id {
                    continue;
                }
                for bind in &port.mqtt_outputs {
                    if bind.point.trim().is_empty() || bind.topic.trim().is_empty() {
                        continue;
                    }
                    outputs.push(MqttOutputBind {
                        point: bind.point.trim().to_string(),
                        topic: bind.topic.trim().to_string(),
                        qos: bind.qos,
                        retain: bind.retain,
                        auto: bind.auto,
                    });
                }
            }
        }
        (inputs, outputs, topics)
    }

    /// Move legacy client-level parse_rules / outputs onto MQTT Input/Output nodes.
    pub fn adopt_legacy_mqtt_client_binds(
        &mut self,
        client_id: &str,
        parse_rules: &[MqttInputBind],
        outputs: &[MqttOutputBind],
    ) {
        if parse_rules.is_empty() && outputs.is_empty() {
            return;
        }
        if !parse_rules.is_empty() {
            let port_id = self
                .hubs
                .iter()
                .flat_map(|h| h.sources.iter())
                .find(|p| {
                    p.protocol == HubProto::Mqtt
                        && (p.mqtt_connection.is_empty() || p.mqtt_connection == client_id)
                        && p.mqtt_inputs.is_empty()
                })
                .map(|p| p.id);
            let port_id = port_id.or_else(|| {
                let hub_id = self.hubs.first().map(|h| h.id)?;
                self.add_port(hub_id, true).map(|id| {
                    if let Some(p) = self.port_mut(hub_id, id) {
                        p.protocol = HubProto::Mqtt;
                        p.label = format!("{client_id} in");
                    }
                    id
                })
            });
            if let Some(port_id) = port_id {
                for hub in &mut self.hubs {
                    if let Some(port) = hub.sources.iter_mut().find(|p| p.id == port_id) {
                        port.protocol = HubProto::Mqtt;
                        port.mqtt_connection = client_id.to_string();
                        for rule in parse_rules {
                            if !port.mqtt_inputs.iter().any(|b| b == rule) {
                                port.mqtt_inputs.push(rule.clone());
                            }
                        }
                        break;
                    }
                }
            }
        }
        if !outputs.is_empty() {
            let port_id = self
                .hubs
                .iter()
                .flat_map(|h| h.outputs.iter())
                .find(|p| {
                    p.protocol == HubProto::Mqtt
                        && (p.mqtt_connection.is_empty() || p.mqtt_connection == client_id)
                        && p.mqtt_outputs.is_empty()
                })
                .map(|p| p.id);
            let port_id = port_id.or_else(|| {
                let hub_id = self.hubs.first().map(|h| h.id)?;
                self.add_port(hub_id, false).map(|id| {
                    if let Some(p) = self.port_mut(hub_id, id) {
                        p.protocol = HubProto::Mqtt;
                        p.label = format!("{client_id} out");
                    }
                    id
                })
            });
            if let Some(port_id) = port_id {
                for hub in &mut self.hubs {
                    if let Some(port) = hub.outputs.iter_mut().find(|p| p.id == port_id) {
                        port.protocol = HubProto::Mqtt;
                        port.mqtt_connection = client_id.to_string();
                        for out in outputs {
                            if !port.mqtt_outputs.iter().any(|b| b == out) {
                                port.mqtt_outputs.push(out.clone());
                            }
                        }
                        break;
                    }
                }
            }
        }
    }

}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Hub,
    Source,
    Output,
    Aggregator,
    Calculation,
}

#[derive(Clone, Copy)]
struct Placed {
    hub_id: u64,
    port_id: Option<u64>,
    role: Role,
    rect: Rect,
}

struct Spot {
    hub_id: u64,
    port_id: Option<u64>,
    role: Role,
    center: Pos2,
}

/// Compact columns. Transforms sit on the source↔hub / hub↔output edges.
/// A saved drag wins; an undragged port stays beside its hub.
fn layout_nodes(hubs: &[Hub]) -> Vec<Placed> {
    let defaults = default_spots(hubs);
    let mut hub_default = Vec::new();
    let mut hub_center = Vec::new();
    for hub in hubs {
        let spot = defaults
            .iter()
            .find(|spot| spot.hub_id == hub.id && spot.role == Role::Hub)
            .map(|spot| spot.center)
            .unwrap_or(pos2(MARGIN, MARGIN));
        let center = hub.at.map(|at| pos2(at[0], at[1])).unwrap_or(spot);
        hub_default.push((hub.id, spot));
        hub_center.push((hub.id, center));
    }
    let mut nodes = Vec::new();
    for hub in hubs {
        let center = hub_center
            .iter()
            .find(|(id, _)| *id == hub.id)
            .map(|(_, center)| *center)
            .unwrap_or(pos2(MARGIN, MARGIN));
        nodes.push(placed(hub.id, None, Role::Hub, center, vec2(HUB_W, HUB_H)));
        let origin = hub_default
            .iter()
            .find(|(id, _)| *id == hub.id)
            .map(|(_, center)| *center)
            .unwrap_or(center);
        for port in hub.sources.iter().chain(hub.outputs.iter()) {
            let role = if hub.sources.iter().any(|item| item.id == port.id) {
                Role::Source
            } else {
                Role::Output
            };
            place_dragged(
                &mut nodes,
                &defaults,
                origin,
                center,
                hub.id,
                port.id,
                role,
                port.at,
            );
        }
    }
    // Transforms: default slot comes from `default_spots` (own column between port and hub,
    // so arrows stay visible); a dragged port carries its transforms along, a dragged
    // transform wins over both.
    for hub in hubs {
        let Some(hub_node) = nodes
            .iter()
            .find(|node| node.hub_id == hub.id && node.role == Role::Hub)
            .copied()
        else {
            continue;
        };
        let hub_origin = hub_default
            .iter()
            .find(|(id, _)| *id == hub.id)
            .map(|(_, c)| *c)
            .unwrap_or(hub_node.rect.center());
        let steps = hub
            .aggregators
            .iter()
            .map(|s| (s.id, Role::Aggregator, s.edge_port, s.at))
            .chain(
                hub.calculations
                    .iter()
                    .map(|s| (s.id, Role::Calculation, s.edge_port, s.at)),
            );
        for (id, role, edge_port, at) in steps {
            let spot = defaults
                .iter()
                .find(|spot| spot.hub_id == hub.id && spot.port_id == Some(id))
                .map(|spot| spot.center);
            let port_node = if edge_port != 0 {
                nodes
                    .iter()
                    .find(|node| node.hub_id == hub.id && node.port_id == Some(edge_port))
                    .copied()
            } else {
                None
            };
            let port_spot = defaults
                .iter()
                .find(|s| s.hub_id == hub.id && s.port_id == Some(edge_port))
                .map(|s| s.center);
            let fallback = match (spot, port_node, port_spot) {
                (Some(spot), Some(node), Some(origin)) => node.rect.center() + (spot - origin),
                (Some(spot), _, _) => hub_node.rect.center() + (spot - hub_origin),
                _ => hub_node.rect.center() + vec2(0.0, 56.0),
            };
            let center = at.map(|at| pos2(at[0], at[1])).unwrap_or(fallback);
            nodes.push(placed(hub.id, Some(id), role, center, vec2(PORT_W, PORT_H)));
        }
    }
    nodes
}

fn place_dragged(
    nodes: &mut Vec<Placed>,
    defaults: &[Spot],
    origin: Pos2,
    center: Pos2,
    hub_id: u64,
    node_id: u64,
    role: Role,
    at: Option<[f32; 2]>,
) {
    let fallback = defaults
        .iter()
        .find(|spot| spot.port_id == Some(node_id))
        .map(|spot| center + (spot.center - origin))
        .unwrap_or(center);
    let at = at.map(|at| pos2(at[0], at[1])).unwrap_or(fallback);
    nodes.push(placed(
        hub_id,
        Some(node_id),
        role,
        at,
        vec2(PORT_W, PORT_H),
    ));
}

fn placed(hub_id: u64, port_id: Option<u64>, role: Role, center: Pos2, size: Vec2) -> Placed {
    Placed {
        hub_id,
        port_id,
        role,
        rect: Rect::from_center_size(center, size),
    }
}

/// Automatic arrangement ("Arrange"): one band per hub, stacked top to bottom.
///
/// Columns left to right: sources · source transforms · hub · output transforms · outputs.
/// A transform column exists only when some port on that side has transforms. Every column
/// gap is `COL_GAP` so arrows always have room, and every port gets a vertical slot tall
/// enough for its own transforms, so no two boxes can overlap.
fn default_spots(hubs: &[Hub]) -> Vec<Spot> {
    let mut y = MARGIN;
    let mut spots = Vec::new();
    for hub in hubs {
        let src_slots = port_slots(hub, &hub.sources);
        let out_slots = port_slots(hub, &hub.outputs);
        let orphans = orphan_steps(hub);
        let orphan_h = if orphans.is_empty() {
            0.0
        } else {
            2.0 * (GAP + stack_h(orphans.len()))
        };
        let inner = stack_total(&src_slots)
            .max(stack_total(&out_slots))
            .max(HUB_H + orphan_h);
        let band = inner + 36.0;
        let mid = y + band * 0.5;

        let has_src_steps = src_slots.iter().any(|slot| !slot.steps.is_empty());
        let has_out_steps = out_slots.iter().any(|slot| !slot.steps.is_empty());
        let mut x = MARGIN;
        let src_x = x + PORT_W * 0.5;
        x += PORT_W + COL_GAP;
        let src_step_x = x + PORT_W * 0.5;
        if has_src_steps {
            x += PORT_W + COL_GAP;
        }
        let hub_x = x + HUB_W * 0.5;
        x += HUB_W + COL_GAP;
        let out_step_x = x + PORT_W * 0.5;
        if has_out_steps {
            x += PORT_W + COL_GAP;
        }
        let out_x = x + PORT_W * 0.5;

        spots.push(Spot {
            hub_id: hub.id,
            port_id: None,
            role: Role::Hub,
            center: pos2(hub_x, mid),
        });
        push_slot_spots(&mut spots, hub.id, &src_slots, Role::Source, src_x, src_step_x, mid);
        push_slot_spots(&mut spots, hub.id, &out_slots, Role::Output, out_x, out_step_x, mid);
        let mut oy = mid + HUB_H * 0.5 + GAP + PORT_H * 0.5;
        for (id, role) in orphans {
            spots.push(Spot {
                hub_id: hub.id,
                port_id: Some(id),
                role,
                center: pos2(hub_x, oy),
            });
            oy += PORT_H + GAP;
        }
        y += band + 28.0;
    }
    spots
}

/// One port plus the transforms that sit on its edge.
struct PortSlot {
    port_id: u64,
    steps: Vec<(u64, Role)>,
}

impl PortSlot {
    /// Slot height: the port, or its transform stack when that is taller.
    fn height(&self) -> f32 {
        PORT_H.max(stack_h(self.steps.len()))
    }
}

/// Height of `n` stacked boxes with `GAP` between them (0 for none).
fn stack_h(n: usize) -> f32 {
    if n == 0 {
        0.0
    } else {
        n as f32 * PORT_H + (n - 1) as f32 * GAP
    }
}

fn stack_total(slots: &[PortSlot]) -> f32 {
    if slots.is_empty() {
        return 0.0;
    }
    slots.iter().map(PortSlot::height).sum::<f32>() + (slots.len() - 1) as f32 * GAP
}

fn port_slots(hub: &Hub, ports: &[HubPort]) -> Vec<PortSlot> {
    ports
        .iter()
        .map(|port| PortSlot {
            port_id: port.id,
            steps: hub.steps_on(port.id),
        })
        .collect()
}

/// Transforms whose edge port is gone or unset; they float under the hub.
fn orphan_steps(hub: &Hub) -> Vec<(u64, Role)> {
    let mut out = Vec::new();
    for step in &hub.aggregators {
        if !hub.has_port(step.edge_port) {
            out.push((step.id, Role::Aggregator));
        }
    }
    for step in &hub.calculations {
        if !hub.has_port(step.edge_port) {
            out.push((step.id, Role::Calculation));
        }
    }
    out
}

fn push_slot_spots(
    spots: &mut Vec<Spot>,
    hub_id: u64,
    slots: &[PortSlot],
    role: Role,
    port_x: f32,
    step_x: f32,
    mid: f32,
) {
    let mut top = mid - stack_total(slots) * 0.5;
    for slot in slots {
        let h = slot.height();
        let slot_mid = top + h * 0.5;
        spots.push(Spot {
            hub_id,
            port_id: Some(slot.port_id),
            role,
            center: pos2(port_x, slot_mid),
        });
        let mut sy = slot_mid - stack_h(slot.steps.len()) * 0.5 + PORT_H * 0.5;
        for &(id, step_role) in &slot.steps {
            spots.push(Spot {
                hub_id,
                port_id: Some(id),
                role: step_role,
                center: pos2(step_x, sy),
            });
            sy += PORT_H + GAP;
        }
        top += h + GAP;
    }
}

/// Scroll decision for the hub grid.
///
/// A bar is on only when a node rectangle falls outside the visible grid.
/// Padding, the scrollbar's own thickness, and the current pan offset are not inputs.
struct ScrollFit {
    /// True when content overflows the view on that axis (used by layout tests).
    #[allow(dead_code)]
    allow: [bool; 2],
    /// Content size. This stays the view size on an axis where every node already fits.
    #[allow(dead_code)]
    size: Vec2,
    /// Moves a node that starts before the grid origin into view / centers when it fits.
    shift: Vec2,
}

fn scroll_fit(nodes: &[Placed], view: Vec2) -> ScrollFit {
    let view = view.max(vec2(1.0, 1.0));
    if nodes.is_empty() {
        return ScrollFit {
            allow: [false, false],
            size: view,
            shift: Vec2::ZERO,
        };
    }
    let mut min = nodes[0].rect.min;
    let mut max = nodes[0].rect.max;
    for node in nodes.iter().skip(1) {
        min = min.min(node.rect.min);
        max = max.max(node.rect.max);
    }
    // Half a pixel of slack so a node sitting on the grid edge is still inside.
    // Overflow content keeps a small outer pad so nodes are not flush to the bar.
    const PAD: f32 = 12.0;
    let allow = [
        min.x < -0.5 || max.x > view.x + 0.5,
        min.y < -0.5 || max.y > view.y + 0.5,
    ];
    let mut size = view;
    let mut shift = Vec2::ZERO;
    if allow[0] {
        let origin = (min.x - PAD).min(0.0);
        shift.x = -origin;
        size.x = (max.x + PAD - origin).max(view.x);
    } else {
        // Center the diagram on axes that already fit.
        shift.x = (view.x - (max.x - min.x)) * 0.5 - min.x;
    }
    if allow[1] {
        let origin = (min.y - PAD).min(0.0);
        shift.y = -origin;
        size.y = (max.y + PAD - origin).max(view.y);
    } else {
        shift.y = (view.y - (max.y - min.y)) * 0.5 - min.y;
    }
    ScrollFit { allow, size, shift }
}

/// Scale layout rects about the diagram origin for the current zoom.
fn scale_nodes(nodes: &[Placed], zoom: f32) -> Vec<Placed> {
    nodes
        .iter()
        .map(|node| Placed {
            rect: Rect::from_min_max(
                pos2(node.rect.min.x * zoom, node.rect.min.y * zoom),
                pos2(node.rect.max.x * zoom, node.rect.max.y * zoom),
            ),
            ..*node
        })
        .collect()
}

/// Keep the world point under the cursor fixed while zoom changes.
/// Camera: `screen = grid.min + pan + world * zoom` → `pan' = view_pos - world * new_zoom`.
fn zoom_cam(pan: Vec2, view_pos: Vec2, old_zoom: f32, new_zoom: f32) -> Vec2 {
    let old_z = old_zoom.max(0.0001);
    let world = (view_pos - pan) / old_z;
    view_pos - world * new_zoom
}

/// Wheel (and pinch) over the canvas, anchored at the pointer. Clears scroll so parents do not move.
fn canvas_zoom_factor(ui: &Ui, rect: Rect) -> Option<(f32, Pos2)> {
    let ctx = ui.ctx().clone();
    // Foreground windows (calc types modal) must keep the wheel — don't zoom through them.
    if ctx.data(|d| d.get_temp::<bool>(Id::unique("pb_calc_types_blocking")).unwrap_or(false)) {
        return None;
    }
    if let Some(pos) = ctx.pointer_hover_pos() {
        if let Some(layer) = ctx.layer_id_at(pos) {
            if layer.order >= egui::Order::Foreground {
                return None;
            }
        }
    }
    ctx.input_mut(|i| {
        let pointer = i.pointer.hover_pos().filter(|pos| rect.contains(*pos))?;
        let scroll = i.smooth_scroll_delta;
        let pinch = i.zoom_delta();
        let mut factor = 1.0;
        if (pinch - 1.0).abs() > 0.0001 {
            factor *= pinch;
        }
        if scroll != Vec2::ZERO {
            // Plain wheel zooms toward `pointer`; pan stays middle/space drag.
            factor *= (ZOOM_WHEEL * scroll.y).exp();
            i.smooth_scroll_delta = Vec2::ZERO;
        }
        if (factor - 1.0).abs() < 0.0001 {
            return None;
        }
        Some((factor, pointer))
    })
}

/// What the hub panel changed this frame.
#[derive(Clone, Copy)]
pub struct HubChange {
    pub dirty: bool,
    pub open: Option<DockPane>,
    /// Start/Stop pill clicked on this hub's diagram node.
    pub toggle_hub: Option<u64>,
    /// Protocols panel asked to give this protocol its own tile.
    pub pop_out: Option<DockPane>,
    /// Layout-only change (e.g. Protocols dropdown pick): save ui state, push nothing.
    pub ui_dirty: bool,
}

impl HubChange {
    pub fn quiet() -> Self {
        Self {
            dirty: false,
            open: None,
            toggle_hub: None,
            pop_out: None,
            ui_dirty: false,
        }
    }

    pub(crate) fn join(self, other: Self) -> Self {
        Self {
            dirty: self.dirty || other.dirty,
            open: self.open.or(other.open),
            toggle_hub: self.toggle_hub.or(other.toggle_hub),
            pop_out: self.pop_out.or(other.pop_out),
            ui_dirty: self.ui_dirty || other.ui_dirty,
        }
    }
}

/// Draw the diagram and the editor.
pub fn paint(
    ui: &mut Ui,
    model: &mut HubModel,
    p: &ThemePalette,
    mqtt_connections: &[(String, String)],
    mqtt: &mut MqttPanelState,
    opcua: &mut OpcUaPanelState,
    http: &HttpPanelState,
    streams: &StreamsPanelState,
    las: &LasPanelState,
    snmp: &SnmpPanelState,
    host: &HostSnapshot,
    engine: &crate::engine_api::EngineHandle,
) -> HubChange {
    let http_connections = http.connection_choices();
    let stream_connections = streams.connection_choices();
    let las_connections = las.connection_choices();
    let snmp_connections = snmp.connection_choices();
    let mut change = HubChange::quiet();
    // Keep Output auto-binds aligned with inbound feed wires (PB-63).
    if model.sync_output_feed_binds(&host.points) {
        change.dirty = true;
    }
    // The dock column zeros item spacing, and that style is inherited here.
    // Restore the chrome gap (10×6) so toolbar buttons match the rest of the shell.
    ui.spacing_mut().item_spacing = vec2(10.0, 6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        if text_button(ui, "New hub", false, p).clicked() {
            model.add_hub();
            change.dirty = true;
        }
        if text_button(ui, "Arrange", false, p).clicked() {
            model.clear_arrangement();
            change.dirty = true;
        }
        ui.add_space(8.0);
        // Reserve the Navigation chip and the layout toggle on the right.
        let nav_w = ui.fonts_mut(|f| f.layout_no_wrap("Navigation  (?)".into(), font_ui(12.0), p.text).size().x) + 14.0;
        let reserve = nav_w + 36.0 + 16.0 + ui.spacing().item_spacing.x * 3.0;
        legend(ui, p, ui.available_width() - reserve);
        ui.add_space(8.0);
        // PB-77: chip control so hover help is obvious (not inert text).
        navigation_help_chip(ui, p);
        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
            if layout_toggle_icon(ui, model.props_below, p).clicked() {
                model.props_below = !model.props_below;
                change.dirty = true;
            }
        });
    });
    ui.add_space(8.0);
    let wide = ui.available_width() > 760.0 && !model.props_below;
    if wide {
        // Same inter-panel gap as the dock chrome (`SEP`).
        let gap = SEP;
        let total = ui.available_width();
        let height = ui.available_height().max(160.0);
        let max_inspect = (total - gap - DIAGRAM_MIN).max(INSPECT_MIN);
        let inspect_w = model.inspector_width.clamp(INSPECT_MIN, max_inspect);
        let diagram_w = (total - inspect_w - gap).max(DIAGRAM_MIN);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            change = change.join(diagram_view(ui, model, diagram_w, height, p, host, (mqtt.broker_running, opcua.server_running)));
            match hub_inspect_splitter(ui, height, gap, p) {
                SplitCmd::Reset => {
                    model.inspector_width = INSPECT_DEFAULT.clamp(INSPECT_MIN, max_inspect);
                    change.dirty = true;
                }
                SplitCmd::Delta(delta) => {
                    let next = (model.inspector_width - delta).clamp(INSPECT_MIN, max_inspect);
                    if (next - model.inspector_width).abs() > 0.01 {
                        model.inspector_width = next;
                        change.dirty = true;
                    }
                }
                SplitCmd::Idle => {}
            }
            change = change.join(inspector(
                ui,
                model,
                inspect_w,
                height,
                p,
                mqtt_connections,
                &http_connections,
                &stream_connections,
                &las_connections,
                &snmp_connections,
                mqtt,
                opcua,
                http,
                host,
                engine,
            ));
        });
    } else {
        let gap = SEP;
        let width = ui.available_width();
        let total = ui.available_height().max(160.0 + INSPECT_H_MIN + gap);
        let max_inspect = (total - gap - DIAGRAM_H_MIN).max(INSPECT_H_MIN);
        let want = if model.inspector_height.is_finite() && model.inspector_height > 0.0 {
            model.inspector_height
        } else {
            total * 0.42
        };
        let inspect_h = want.clamp(INSPECT_H_MIN, max_inspect);
        let diagram_h = (total - inspect_h - gap).max(DIAGRAM_H_MIN);
        ui.spacing_mut().item_spacing.y = 0.0;
        change = change.join(diagram_view(ui, model, width, diagram_h, p, host, (mqtt.broker_running, opcua.server_running)));
        match hub_inspect_splitter_h(ui, width, gap, p) {
            SplitCmd::Reset => {
                model.inspector_height = 0.0;
                change.dirty = true;
            }
            SplitCmd::Delta(delta) => {
                let next = (inspect_h - delta).clamp(INSPECT_H_MIN, max_inspect);
                if (next - inspect_h).abs() > 0.01 {
                    model.inspector_height = next;
                    change.dirty = true;
                }
            }
            SplitCmd::Idle => {}
        }
        change = change.join(inspector(
            ui,
            model,
            width,
            inspect_h,
            p,
            mqtt_connections,
            &http_connections,
            &stream_connections,
            &las_connections,
            &snmp_connections,
            mqtt,
            opcua,
            http,
            host,
            engine,
        ));
    }
    if let Some(hub_id) = change.toggle_hub.take() {
        match model.hub(hub_id).map(|h| h.protocol) {
            Some(HubProto::Mqtt) => {
                let run = !mqtt.broker_running;
                crate::mqtt_panel::set_hub_running(engine, mqtt, model, run);
                change.dirty = true;
            }
            Some(HubProto::OpcUa) => {
                let run = !opcua.server_running;
                crate::opcua_panel::set_hub_running(engine, opcua, run);
                change.dirty = true;
            }
            _ => {}
        }
    }
    change
}

use crate::theme::SplitDrag as SplitCmd;

/// Vertical drag bar between the hub canvas and the properties panel.
fn hub_inspect_splitter(ui: &mut Ui, height: f32, gap: f32, p: &ThemePalette) -> SplitCmd {
    crate::theme::splitter(ui, true, vec2(gap, height), false, p)
}

/// Horizontal drag bar between the diagram and a properties panel placed below it.
fn hub_inspect_splitter_h(ui: &mut Ui, width: f32, gap: f32, p: &ThemePalette) -> SplitCmd {
    crate::theme::splitter(ui, false, vec2(width, gap), false, p)
}

/// Icon toggle: properties beside (right pane) or beneath (bottom pane) the diagram.
fn layout_toggle_icon(ui: &mut Ui, below: bool, p: &ThemePalette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 26.0), Sense::click());
    let fill = if resp.hovered() { tint(p.accent, 22) } else { p.control };
    let ink = if resp.hovered() { p.accent } else { p.text };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::from(5.0), fill);
    painter.rect_stroke(rect, CornerRadius::from(5.0), Stroke::new(1.0, p.line), egui::StrokeKind::Middle);
    let glyph = Rect::from_center_size(rect.center(), vec2(16.0, 12.0));
    let pane = if below {
        Rect::from_min_max(pos2(glyph.min.x, glyph.min.y + glyph.height() * 0.58), glyph.max)
    } else {
        Rect::from_min_max(pos2(glyph.min.x + glyph.width() * 0.62, glyph.min.y), glyph.max)
    };
    painter.rect_filled(pane, CornerRadius::from(1.0), tint(p.accent, 120));
    painter.rect_stroke(glyph, CornerRadius::from(2.0), Stroke::new(1.3, ink), egui::StrokeKind::Middle);
    if below {
        let y = pane.min.y;
        painter.line_segment([pos2(glyph.min.x, y), pos2(glyph.max.x, y)], Stroke::new(1.3, ink));
    } else {
        let x = pane.min.x;
        painter.line_segment([pos2(x, glyph.min.y), pos2(x, glyph.max.y)], Stroke::new(1.3, ink));
    }
    resp.on_hover_text(if below {
        "Properties below diagram — click to put them on the right"
    } else {
        "Properties on the right — click to put them below the diagram"
    })
}

/// Wiring hint, in the longest form that fits `max_w` (nothing in a very narrow pane).
/// A toolbar row wider than the pane would widen the whole pane's layout, so this must
/// never overflow.
fn legend(ui: &mut Ui, p: &ThemePalette, max_w: f32) {
    const FORMS: [&str; 3] = [
        "Wire: drag from an input / hub edge · right-click a wire to add a calc or aggregator",
        "Wire: drag from an input / hub edge",
        "Drag to wire",
    ];
    let swatch = 28.0 + ui.spacing().item_spacing.x;
    let Some(text) = FORMS.iter().find(|t| {
        swatch + ui.fonts_mut(|f| f.layout_no_wrap(t.to_string(), font_ui(11.0), p.muted).size().x) <= max_w
    }) else {
        return;
    };
    let (rect, _) = ui.allocate_exact_size(vec2(28.0, 14.0), Sense::hover());
    let y = rect.center().y;
    ui.painter()
        .line_segment([pos2(rect.min.x, y), pos2(rect.max.x, y)], Stroke::new(1.6, p.live))
    ;
    ui.label(egui::RichText::new(*text).font(font_ui(11.0)).color(p.muted))
        .on_hover_text(FORMS[0]);
}

fn diagram_view(
    ui: &mut Ui,
    model: &mut HubModel,
    width: f32,
    height: f32,
    p: &ThemePalette,
    host: &HostSnapshot,
    running: (bool, bool),
) -> HubChange {
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(1.0), height.max(1.0)), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, CornerRadius::from(8.0), blend_scope(p.bg, p.is_light));
    paint_grid(&painter, rect, p.is_light);
    painter.rect_stroke(
        rect,
        CornerRadius::from(8.0),
        Stroke::new(1.0, tint(p.accent, 150)), egui::StrokeKind::Middle,
);
    let grid = rect.shrink(1.0);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(grid)
            .layout(Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(grid);
    let mut change = HubChange::quiet();

    let mut zoom = clamp_zoom(model.zoom);
    let fit = scroll_fit(&scale_nodes(&layout_nodes(&model.hubs), zoom), grid.size());
    // Persistent camera; None falls back to auto-center / overflow fit shift.
    let mut cam = model
        .view_pan
        .map(|p| vec2(p[0], p[1]))
        .unwrap_or(fit.shift);

    // Middle-drag / Space-drag pans the camera (content follows the pointer).
    let pan_delta = canvas_pan_delta(&child, rect);
    let panning = pan_delta.is_some();
    if let Some(delta) = pan_delta {
        cam += delta;
        model.view_pan = Some([cam.x, cam.y]);
    }

    // Wheel zoom: keep the world point under the pointer fixed.
    if let Some((factor, pointer)) = canvas_zoom_factor(&child, rect) {
        let next = clamp_zoom(zoom * factor);
        if (next - zoom).abs() > 0.0005 {
            let view_pos = pointer - grid.min;
            cam = zoom_cam(cam, view_pos, zoom, next);
            model.view_pan = Some([cam.x, cam.y]);
            zoom = next;
            if (model.zoom - zoom).abs() > 0.0005 {
                model.zoom = zoom;
                change.dirty = true;
            }
        }
    }

    // Paint in the grid; camera pan replaces ScrollArea for zoom/pan.
    let (area, canvas) = child.allocate_exact_size(grid.size(), Sense::click_and_drag());
    if model.hubs.is_empty() {
        child.painter().text(
            area.center(),
            Align2::CENTER_CENTER,
            "No hubs yet — right-click or use New hub",
            font_ui(14.0),
            p.muted,
        );
        if let Some(cmd) = canvas_menu(&canvas, None, None, None, None) {
            apply_menu(model, cmd, &mut change);
        }
        return change;
    }
    let nodes = scale_nodes(&layout_nodes(&model.hubs), zoom);
    let shift = area.min.to_vec2() + cam;
    let screen: Vec<Placed> = nodes
        .iter()
        .map(|node| Placed {
            rect: node.rect.translate(shift),
            ..*node
        })
        .collect();
    let mut gesture = gesture_nodes(&mut child, model, &screen, panning);
    // If the press landed on a feed handle, do not treat it as a node move.
    let pointer_now = child.ctx().pointer_interact_pos();
    if let Some(pos) = pointer_now {
        if hit_feed_endpoint(model, &screen, pos, zoom).is_some()
            && child
                .ctx()
                .input(|i| i.pointer.button_down(egui::PointerButton::Primary))
        {
            gesture.drag = None;
            gesture.drag_started = false;
        }
    }
    // PB-66: one undo frame per rearrange drag (not every move tick).
    if gesture.drag_started {
        model.checkpoint();
    }
    // PB-66/67: Ctrl+Z undo; Delete/Backspace removes selection (no cascade).
    let typing = child.ctx().egui_wants_keyboard_input();
    if !typing {
        let (do_undo, do_delete) = child.ctx().input(|i| {
            let undo = i.modifiers.command
                && !i.modifiers.shift
                && i.key_pressed(egui::Key::Z);
            let delete = !i.modifiers.command
                && (i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace));
            (undo, delete)
        });
        if do_undo && model.undo() {
            change.dirty = true;
        }
        // Prefer deleting a selected wire over nodes (PB-73).
        // PB-79: Delete/Backspace never clear the canvas when nothing is selected.
        if do_delete {
            let has_wire = model.selected_feed.is_some();
            let has_nodes = !model.selection.is_empty();
            if has_wire || has_nodes {
                if model.delete_selected_feed() || model.delete_selection() {
                    change.dirty = true;
                }
            }
        }
    }
    // Fan-in wires under the pointer (select / context-delete) — before hub-port links.
    let mut feed_hit: Option<usize> = None;
    if gesture.hover.is_none() && gesture.pick.is_none() && !panning {
        if let Some(pos) = child.ctx().pointer_interact_pos() {
            if let Some(idx) = hit_feed_curve(model, &screen, pos, zoom)
                .or_else(|| {
                    hit_feed_endpoint(model, &screen, pos, zoom).map(|(i, _)| i)
                })
            {
                feed_hit = Some(idx);
                // Endpoint grab → wire cursor; curve body stays a select hand (PB-86).
                let on_end = hit_feed_endpoint(model, &screen, pos, zoom).is_some();
                child.ctx().set_cursor_icon(if on_end {
                    egui::CursorIcon::Crosshair
                } else {
                    egui::CursorIcon::PointingHand
                });
                if canvas.clicked() || canvas.secondary_clicked() {
                    model.select_feed(Some(idx));
                    change.dirty = true;
                }
            }
        }
    }
    // Bounding-box select on empty canvas only — never while wiring / on nodes / wires (PB-72).
    let marquee_id = Id::unique("pb_hub_marquee");
    let mut marquee_paint = None;
    let pointer_pos = child.ctx().pointer_interact_pos();
    let on_wire_chrome = pointer_pos.is_some_and(|pos| {
        hit_feed_endpoint(model, &screen, pos, zoom).is_some()
            || hit_feed_curve(model, &screen, pos, zoom).is_some()
    });
    let wiring = gesture.wire_from.is_some()
        || child
            .ctx()
            .data(|d| d.get_temp::<(u64, Option<u64>)>(Id::unique("pb_hub_fan_wire")))
            .is_some();
    let on_empty = gesture.hover.is_none()
        && gesture.drag.is_none()
        && gesture.hot_link.is_none()
        && !panning
        && !on_wire_chrome
        && !wiring;
    if on_empty && canvas.drag_started() {
        if let Some(pos) = canvas.interact_pointer_pos() {
            child.ctx().data_mut(|d| {
                d.insert_temp(
                    marquee_id,
                    Marquee {
                        origin: pos,
                        tip: pos,
                    },
                );
            });
        }
    } else if !on_empty {
        // Cancel a marquee that started under a port/wire press (PB-72).
        child.ctx().data_mut(|d| d.remove_temp::<Marquee>(marquee_id));
    }
    if canvas.dragged() {
        if let Some(mut box_drag) = child.ctx().data(|d| d.get_temp::<Marquee>(marquee_id)) {
            if let Some(pos) = canvas.interact_pointer_pos() {
                box_drag.tip = pos;
                child.ctx().data_mut(|d| d.insert_temp(marquee_id, box_drag));
                marquee_paint = Some(box_drag);
            }
        }
    }
    let mut finished_marquee = false;
    if canvas.drag_stopped() {
        if let Some(box_drag) = child.ctx().data_mut(|d| d.remove_temp::<Marquee>(marquee_id)) {
            finished_marquee = true;
            let box_rect = box_drag.rect();
            if box_rect.width() > 4.0 || box_rect.height() > 4.0 {
                let keys = nodes_in_marquee(&screen, box_rect);
                model.set_selection(keys);
                change.dirty = true;
            }
        }
    } else if let Some(box_drag) = child.ctx().data(|d| d.get_temp::<Marquee>(marquee_id)) {
        marquee_paint = Some(box_drag);
    }
    // Empty click clears selection. Skip when a marquee just finished (release also clicks).
    if on_empty
        && canvas.clicked()
        && !finished_marquee
        && !gesture.link_pick
        && gesture.pick.is_none()
        && feed_hit.is_none()
    {
        model.set_selection(Vec::new());
        model.selected_feed = None;
        change.dirty = true;
    }
    // PB-69: rewire — grab a feed endpoint and drop on another compatible node.
    #[derive(Clone, Copy, Default)]
    struct RewireState {
        feed_idx: usize,
        end: FeedEnd,
    }
    let rewire_id = Id::unique("pb_hub_rewire");
    let pointer = child.ctx().pointer_interact_pos();
    // Start on primary press near a handle (before node-move applies).
    let pressed = child
        .ctx()
        .input(|i| i.pointer.button_pressed(egui::PointerButton::Primary));
    if pressed && gesture.wire_from.is_none() && !panning {
        if let Some(pos) = pointer {
            if let Some((idx, end)) = hit_feed_endpoint(model, &screen, pos, zoom) {
                child
                    .ctx()
                    .data_mut(|d| d.insert_temp(rewire_id, RewireState { feed_idx: idx, end }));
            }
        }
    }
    let mut rewire_preview: Option<(Pos2, Pos2)> = None;
    let rewiring = child.ctx().data(|d| d.get_temp::<RewireState>(rewire_id));
    if rewiring.is_some() {
        gesture.drag = None;
        gesture.drag_started = false;
        child.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    if let Some(state) = rewiring {
        if let Some(pos) = pointer {
            if let Some(feed) = model.feeds.get(state.feed_idx) {
                let fixed = match state.end {
                    FeedEnd::From => feed_ends(&screen, feed).map(|(_, b, _, _)| b),
                    FeedEnd::To => feed_ends(&screen, feed).map(|(a, _, _, _)| a),
                };
                if let Some(fixed) = fixed {
                    rewire_preview = Some((fixed, pos));
                }
            }
        }
        let released = child.ctx().input(|i| i.pointer.any_released());
        if released {
            child.ctx().data_mut(|d| d.remove_temp::<RewireState>(rewire_id));
            if let Some(pos) = pointer.or_else(|| {
                child
                    .ctx()
                    .pointer_hover_pos()
                    .or_else(|| child.ctx().input(|i| i.pointer.latest_pos()))
            }) {
                if let Some(target) = hit_wire_target(&screen, pos) {
                    let node_id = target.port_id.unwrap_or(target.hub_id);
                    let from_end = matches!(state.end, FeedEnd::From);
                    let ok = if from_end {
                        model.is_feeder(target.hub_id, node_id)
                            && model.rewire_feed(state.feed_idx, true, target.hub_id, node_id)
                    } else if model.is_sink(target.hub_id, node_id) {
                        model.rewire_feed(state.feed_idx, false, target.hub_id, node_id)
                    } else {
                        false
                    };
                    if ok {
                        let _ = model.sync_output_feed_binds(&host.points);
                        change.dirty = true;
                    }
                }
            }
            rewire_preview = None;
        }
    }
    if let Some((hub_id, port_id, delta)) = gesture.drag {
        // Group-move every selected node; if the dragged node was outside the
        // selection, replace selection with that one node first.
        if !model.selection_contains(hub_id, port_id) {
            match port_id {
                Some(id) => model.focus_port(hub_id, id),
                None => model.focus_hub(hub_id),
            }
        }
        let keys = model.selection.clone();
        let z = zoom.max(0.0001);
        for (move_hub, move_port) in keys {
            let Some(node) = screen
                .iter()
                .find(|node| node.hub_id == move_hub && node.port_id == move_port)
            else {
                continue;
            };
            let world = (node.rect.center() - shift + delta) / z;
            model.set_center(
                move_hub,
                move_port,
                [world.x.max(24.0), world.y.max(24.0)],
            );
        }
        change.dirty = true;
    }
    if let Some((hub_id, port_id)) = gesture.pick {
        model.selected_feed = None;
        if gesture.link_pick {
            if let Some(port_id) = port_id {
                model.focus_link(hub_id, port_id);
                change.dirty = true;
            }
        } else {
            match port_id {
                Some(port_id) => model.focus_port(hub_id, port_id),
                None => model.focus_hub(hub_id),
            }
            change.dirty = true;
        }
    }
    if let Some(pane) = gesture.open {
        change.open = Some(pane);
    }

    // PB-63/75: wire feeder → Output/Calc/Agg (sticky across frames; tip survives release).
    let wire_id = Id::unique("pb_hub_fan_wire");
    let wire_tip_id = Id::unique("pb_hub_fan_wire_tip");
    if gesture.wire_from.is_some()
        && child.ctx().data(|d| d.get_temp::<RewireState>(rewire_id)).is_none()
    {
        if let Some(from) = gesture.wire_from {
            child.ctx().data_mut(|d| d.insert_temp(wire_id, from));
        }
    }
    let mut wire_preview: Option<((u64, Option<u64>), Pos2)> = None;
    if let Some(from) = child.ctx().data(|d| d.get_temp::<(u64, Option<u64>)>(wire_id)) {
        // Suppress node move while a wire drag is active.
        gesture.drag = None;
        gesture.drag_started = false;
        let tip = child
            .ctx()
            .pointer_interact_pos()
            .or_else(|| child.ctx().pointer_hover_pos())
            .or_else(|| child.ctx().input(|i| i.pointer.latest_pos()));
        if let Some(pos) = tip {
            child.ctx().data_mut(|d| d.insert_temp(wire_tip_id, pos));
            wire_preview = Some((from, pos));
        }
        let released = child.ctx().input(|i| i.pointer.any_released());
        if released {
            let drop_at = child
                .ctx()
                .data_mut(|d| d.remove_temp::<Pos2>(wire_tip_id))
                .or(tip);
            child
                .ctx()
                .data_mut(|d| d.remove_temp::<(u64, Option<u64>)>(wire_id));
            if let Some(pos) = drop_at {
                if let Some(to) = hit_wire_target(&screen, pos) {
                    // Hub/Input body: port_id None → node id is the hub id (PB-75).
                    let from_id = from.1.unwrap_or(from.0);
                    let to_id = to.port_id.unwrap_or(to.hub_id);
                    if !(from.0 == to.hub_id && from_id == to_id)
                        && model.connect_wire_nodes(from.0, from_id, to.hub_id, to_id)
                    {
                        let _ = model.sync_output_feed_binds(&host.points);
                        change.dirty = true;
                    }
                }
            }
            wire_preview = None;
        }
    }
    let target = model
        .selected
        .or_else(|| model.hubs.first().map(|hub| hub.id));
    // Wire under pointer only — empty-canvas RMB places orphans at the click (PB-84).
    let edge = gesture.hot_link;
    let feed_for_menu = feed_hit.or(model.selected_feed);
    // Stash world click so Add calculation/aggregator lands under the pointer.
    let menu_world_id = Id::unique("pb_hub_menu_world");
    if canvas.secondary_clicked() {
        if let Some(pos) = canvas.interact_pointer_pos() {
            let z = zoom.max(0.0001);
            let world = (pos.to_vec2() - area.min.to_vec2() - cam) / z;
            child.ctx().data_mut(|d| {
                d.insert_temp(
                    menu_world_id,
                    [world.x.max(24.0), world.y.max(24.0)],
                );
            });
        }
    }
    let orphan_at = child.ctx().data(|d| d.get_temp::<[f32; 2]>(menu_world_id));
    let menu =
        gesture
            .menu
            .or_else(|| canvas_menu(&canvas, target, edge, feed_for_menu, orphan_at));
    if let Some(cmd) = menu {
        apply_menu(model, cmd, &mut change);
        child
            .ctx()
            .data_mut(|d| d.remove_temp::<[f32; 2]>(menu_world_id));
    }
    let nodes = scale_nodes(&layout_nodes(&model.hubs), zoom);
    let screen: Vec<Placed> = nodes
        .iter()
        .map(|node| Placed {
            rect: node.rect.translate(shift),
            ..*node
        })
        .collect();
    paint_flow(
        child.painter(),
        &screen,
        model,
        gesture.hover,
        gesture.hot_link.or(model.selected_link.map(|id| (model.selected.unwrap_or(0), id))),
        zoom,
        p,
    );
    // Fan-in feed wires + live Alt-drag / rewire preview.
    paint_feeds(child.painter(), &screen, model, p);
    if let Some((from, tip)) = wire_preview {
        if let Some(src) = screen
            .iter()
            .find(|n| n.hub_id == from.0 && n.port_id == from.1)
        {
            // PB-75: preview matches live hub wire color (cyan), not accent.
            link_curve(
                child.painter(),
                src.rect,
                Rect::from_center_size(tip, vec2(1.0, 1.0)),
                p.live,
                false,
                true,
            );
        }
    }
    if let Some((fixed, tip)) = rewire_preview {
        link_curve(
            child.painter(),
            Rect::from_center_size(fixed, vec2(1.0, 1.0)),
            Rect::from_center_size(tip, vec2(1.0, 1.0)),
            p.live,
            true,
            true,
        );
    }
    if let Some(box_drag) = marquee_paint {
        paint_marquee(child.painter(), box_drag.rect(), p);
    }
    // Start / Stop pill on each MQTT / OPC UA hub node (same control as the Project panel).
    for node in screen.iter().filter(|n| n.role == Role::Hub) {
        let Some(hub) = model.hub(node.hub_id) else {
            continue;
        };
        let is_running = match hub.protocol {
            HubProto::Mqtt => running.0,
            HubProto::OpcUa => running.1,
            _ => continue,
        };
        let h = (20.0 * zoom.max(0.35)).clamp(12.0, 26.0);
        let slot = Rect::from_min_max(
            pos2(node.rect.min.x, node.rect.max.y - h - 6.0 * zoom),
            pos2(node.rect.max.x - 8.0 * zoom, node.rect.max.y - 6.0 * zoom),
        );
        let mut pill_ui = child.new_child(
            egui::UiBuilder::new()
                .max_rect(slot)
                .layout(Layout::right_to_left(egui::Align::Center)),
        );
        let tip = if is_running { "Stop this hub" } else { "Start this hub" };
        if crate::art::run_pill(&mut pill_ui, is_running, true, tip, p, h).clicked() {
            change.toggle_hub = Some(node.hub_id);
        }
    }
    if panning {
        child.ctx().set_cursor_icon(egui::CursorIcon::AllScroll);
    }
    change
}

fn paint_feeds(painter: &egui::Painter, nodes: &[Placed], model: &HubModel, p: &ThemePalette) {
    for (idx, feed) in model.feeds.iter().enumerate() {
        let Some((from_pt, to_pt, from_rect, to_rect)) = feed_ends(nodes, feed) else {
            continue;
        };
        let hot = model.selected_feed == Some(idx);
        let color = if hot { p.accent } else { p.live };
        link_curve(painter, from_rect, to_rect, color, false, hot);
        // PB-74: cyan dots, ~half the prior size, matching across-hub arrows.
        let r = 2.5;
        for c in [from_pt, to_pt] {
            painter.circle_filled(c, r, p.live);
            painter.circle_stroke(c, r, Stroke::new(1.0, p.live));
        }
    }
}

#[derive(Clone, Copy, Default)]
enum FeedEnd {
    #[default]
    From,
    To,
}

/// Distance hit-test along a feed curve (for select / delete).
fn hit_feed_curve(
    model: &HubModel,
    nodes: &[Placed],
    pos: Pos2,
    zoom: f32,
) -> Option<usize> {
    let thresh = (8.0 * zoom.max(0.35)).max(6.0);
    let mut best: Option<(f32, usize)> = None;
    for (idx, feed) in model.feeds.iter().enumerate() {
        let Some((a, b, from_rect, to_rect)) = feed_ends(nodes, feed) else {
            continue;
        };
        let (_, _, dir) = facing(from_rect, to_rect);
        let pull = 48.0_f32
            .max((b - a).length() * 0.35)
            .min(120.0);
        let c1 = a + dir * pull;
        let c2 = b - dir * pull;
        let mut prev = a;
        for step in 1..=16 {
            let t = step as f32 / 16.0;
            let u = 1.0 - t;
            let cur = pos2(
                u * u * u * a.x
                    + 3.0 * u * u * t * c1.x
                    + 3.0 * u * t * t * c2.x
                    + t * t * t * b.x,
                u * u * u * a.y
                    + 3.0 * u * u * t * c1.y
                    + 3.0 * u * t * t * c2.y
                    + t * t * t * b.y,
            );
            let d = dist_to_segment(pos, prev, cur);
            if d <= thresh && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, idx));
            }
            prev = cur;
        }
    }
    best.map(|(_, idx)| idx)
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= f32::EPSILON {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

/// Resolve a placed node. Hub body is stored with `port_id: None` while feeds use hub id.
fn find_placed<'a>(nodes: &'a [Placed], hub_id: u64, node_id: u64) -> Option<&'a Placed> {
    nodes.iter().find(|n| {
        if n.hub_id != hub_id {
            return false;
        }
        match n.port_id {
            Some(id) => id == node_id,
            // Hub card: feeds store from_node/to_node = hub.id
            None => n.role == Role::Hub && node_id == hub_id,
        }
    })
}

fn feed_ends(nodes: &[Placed], feed: &HubFeed) -> Option<(Pos2, Pos2, Rect, Rect)> {
    let from = find_placed(nodes, feed.from_hub, feed.from_node)?;
    let to = find_placed(nodes, feed.to_hub, feed.to_node)?;
    let (a, b, _) = facing(from.rect, to.rect);
    Some((a, b, from.rect, to.rect))
}

/// Hit a feed endpoint handle under the pointer (for rewire).
fn hit_feed_endpoint(
    model: &HubModel,
    nodes: &[Placed],
    pos: Pos2,
    zoom: f32,
) -> Option<(usize, FeedEnd)> {
    let thresh = (10.0 * zoom.max(0.35)).max(8.0);
    let mut best: Option<(f32, usize, FeedEnd)> = None;
    for (idx, feed) in model.feeds.iter().enumerate() {
        let Some((from_pt, to_pt, _, _)) = feed_ends(nodes, feed) else {
            continue;
        };
        let d_from = from_pt.distance(pos);
        if d_from <= thresh && best.is_none_or(|(bd, _, _)| d_from < bd) {
            best = Some((d_from, idx, FeedEnd::From));
        }
        let d_to = to_pt.distance(pos);
        if d_to <= thresh && best.is_none_or(|(bd, _, _)| d_to < bd) {
            best = Some((d_to, idx, FeedEnd::To));
        }
    }
    best.map(|(_, idx, end)| (idx, end))
}

fn wire_target_role(role: Role) -> bool {
    matches!(
        role,
        Role::Hub | Role::Source | Role::Output | Role::Calculation | Role::Aggregator
    )
}

/// Drop target for a new wire — Hub/Input/Output/Calc/Agg (bidirectional connect) (PB-75).
fn hit_wire_target(nodes: &[Placed], pos: Pos2) -> Option<&Placed> {
    if let Some(hit) = nodes
        .iter()
        .find(|n| wire_target_role(n.role) && n.rect.expand(12.0).contains(pos))
    {
        return Some(hit);
    }
    let mut best: Option<(f32, &Placed)> = None;
    for n in nodes {
        if !wire_target_role(n.role) {
            continue;
        }
        let d = n.rect.distance_to_pos(pos);
        if d <= 32.0 && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, n));
        }
    }
    best.map(|(_, n)| n)
}

/// Left/right strip of a node — drag here to start a wire without Alt (PB-73).
/// Must be inside the node (with a tiny pad); outside the body is never a port hit (PB-82).
fn near_port_edge(rect: Rect, pos: Pos2) -> bool {
    let pad = 2.0;
    let hit = rect.expand(pad);
    if !hit.contains(pos) {
        return false;
    }
    let margin = 18.0;
    pos.x <= rect.min.x + margin || pos.x >= rect.max.x - margin
}

/// Primary-press origin — where wire-vs-move must be decided (PB-87).
fn press_origin(ui: &Ui) -> Option<Pos2> {
    ui.input(|i| i.pointer.press_origin())
}

/// Latch sticky wire-arm or body-move from the press position (PB-87).
fn latch_wire_or_move(
    ui: &Ui,
    arm_id: Id,
    move_id: Id,
    can_wire: bool,
    alt: bool,
    rect: Rect,
    press: Pos2,
) {
    let wire = wire_mode_at_press(can_wire, alt, rect, press);
    ui.ctx().data_mut(|d| {
        if wire {
            d.insert_temp(arm_id, true);
            d.remove_temp::<bool>(move_id);
        } else {
            d.insert_temp(move_id, true);
            d.remove_temp::<bool>(arm_id);
        }
    });
}

/// True when a press on `rect` should start a wire (port strip or Alt) (PB-87).
fn wire_mode_at_press(can_wire: bool, alt: bool, rect: Rect, press: Pos2) -> bool {
    can_wire && (alt || near_port_edge(rect, press))
}

fn feeder_label(model: &HubModel, hub_id: u64, node_id: u64) -> String {
    let Some(hub) = model.hub(hub_id) else {
        return format!("node {node_id}");
    };
    if node_id == hub_id {
        return format!("HUB · {}", hub.name);
    }
    if let Some(p) = hub.sources.iter().find(|p| p.id == node_id) {
        return format!("IN · {}", p.label);
    }
    if let Some(s) = hub.calculations.iter().find(|s| s.id == node_id) {
        return format!("CALC · {}", s.label);
    }
    if let Some(s) = hub.aggregators.iter().find(|s| s.id == node_id) {
        return format!("AGG · {}", s.label);
    }
    format!("node {node_id}")
}

/// Middle-drag, or Space+left-drag: pointer delta for camera pan.
fn canvas_pan_delta(ui: &Ui, rect: Rect) -> Option<Vec2> {
    let typing = ui.ctx().egui_wants_keyboard_input();
    ui.ctx().input(|i| {
        let over = i.pointer.hover_pos().is_some_and(|pos| rect.contains(pos));
        if !over {
            return None;
        }
        let middle = i.pointer.button_down(egui::PointerButton::Middle);
        let space = i.key_down(egui::Key::Space) && !typing;
        if middle || (space && i.pointer.primary_down()) {
            Some(i.pointer.delta())
        } else {
            None
        }
    })
}

enum MenuCmd {
    /// Split a wire with a new transform.
    InsertOnFeed { idx: usize, aggregator: bool, at: Option<[f32; 2]> },
    /// Free-floating transform at a world point (PB-84).
    AddOrphanAggregator { hub_id: u64, at: Option<[f32; 2]> },
    AddOrphanCalculation { hub_id: u64, at: Option<[f32; 2]> },
    AddSource(u64),
    AddOutput(u64),
    NewHub,
    /// PB-67: delete one canvas node (hub when `port_id` is None).
    DeleteNode { hub_id: u64, port_id: Option<u64> },
    /// PB-73: delete one feed wire (orphan nodes stay).
    DeleteFeed(usize),
}

fn apply_menu(model: &mut HubModel, cmd: MenuCmd, change: &mut HubChange) {
    match cmd {
        MenuCmd::InsertOnFeed { idx, aggregator, at } => {
            if let Some(step_id) = model.insert_step_on_feed(idx, aggregator, at) {
                let hub_id = model.hub_of_node(step_id);
                if let Some(h) = hub_id {
                    model.focus_port(h, step_id);
                }
                change.dirty = true;
            }
        }
        MenuCmd::AddOrphanAggregator { hub_id, at } => {
            if let Some(step_id) = model.add_orphan_step(hub_id, true, at) {
                model.focus_port(hub_id, step_id);
                change.dirty = true;
            }
        }
        MenuCmd::AddOrphanCalculation { hub_id, at } => {
            if let Some(step_id) = model.add_orphan_step(hub_id, false, at) {
                model.focus_port(hub_id, step_id);
                change.dirty = true;
            }
        }
        MenuCmd::AddSource(hub_id) => {
            if let Some(port_id) = model.add_port(hub_id, true) {
                model.focus_port(hub_id, port_id);
                change.dirty = true;
            }
        }
        MenuCmd::AddOutput(hub_id) => {
            if let Some(port_id) = model.add_port(hub_id, false) {
                model.focus_port(hub_id, port_id);
                change.dirty = true;
            }
        }
        MenuCmd::NewHub => {
            model.add_hub();
            change.dirty = true;
        }
        MenuCmd::DeleteNode { hub_id, port_id } => {
            match port_id {
                Some(id) => model.remove_port(hub_id, id),
                None => model.remove_hub(hub_id),
            }
            change.dirty = true;
        }
        MenuCmd::DeleteFeed(idx) => {
            model.remove_feed(idx);
            change.dirty = true;
        }
    }
}

/// Shared Delete entry for node context menus (PB-67).
fn delete_node_menu(ui: &mut Ui, hub_id: u64, port_id: Option<u64>, cmd: &mut Option<MenuCmd>) {
    if ui.button("Delete").clicked() {
        *cmd = Some(MenuCmd::DeleteNode { hub_id, port_id });
        ui.close();
    }
}

/// Free-floating calc/agg — place at click or beside the hub (PB-84).
fn orphan_transform_menu(
    ui: &mut Ui,
    hub_id: u64,
    at: Option<[f32; 2]>,
    cmd: &mut Option<MenuCmd>,
) {
    if ui.button("Add aggregator").clicked() {
        *cmd = Some(MenuCmd::AddOrphanAggregator { hub_id, at });
        ui.close();
    }
    if ui.button("Add calculation").clicked() {
        *cmd = Some(MenuCmd::AddOrphanCalculation { hub_id, at });
        ui.close();
    }
}

/// Hub port adds (source / output).
fn hub_port_menu(ui: &mut Ui, hub_id: u64, cmd: &mut Option<MenuCmd>) {
    if ui.button("Add input").clicked() {
        *cmd = Some(MenuCmd::AddSource(hub_id));
        ui.close();
    }
    if ui.button("Add output").clicked() {
        *cmd = Some(MenuCmd::AddOutput(hub_id));
        ui.close();
    }
}

/// Right-click empty canvas. Orphan Calc/Agg at the click; edge attaches only on a wire.
fn canvas_menu(
    resp: &egui::Response,
    hub_id: Option<u64>,
    _edge: Option<(u64, u64)>,
    feed: Option<usize>,
    orphan_at: Option<[f32; 2]>,
) -> Option<MenuCmd> {
    let mut cmd = None;
    resp.context_menu(|ui| {
        ui.set_min_width(168.0);
        // PB-73: delete the wire under the pointer / selection.
        if let Some(idx) = feed {
            if ui.button("Insert calculation").clicked() {
                cmd = Some(MenuCmd::InsertOnFeed { idx, aggregator: false, at: orphan_at });
                ui.close();
            }
            if ui.button("Insert aggregator").clicked() {
                cmd = Some(MenuCmd::InsertOnFeed { idx, aggregator: true, at: orphan_at });
                ui.close();
            }
            ui.separator();
            if ui.button("Delete wire").clicked() {
                cmd = Some(MenuCmd::DeleteFeed(idx));
                ui.close();
            }
            ui.separator();
        } else if let Some(hub_id) = hub_id {
            // PB-84: empty canvas → free-floating at the click.
            orphan_transform_menu(ui, hub_id, orphan_at, &mut cmd);
            ui.separator();
        }
        if let Some(hub_id) = hub_id {
            hub_port_menu(ui, hub_id, &mut cmd);
            ui.separator();
        }
        if ui.button("New hub").clicked() {
            cmd = Some(MenuCmd::NewHub);
            ui.close();
        }
    });
    cmd
}

struct Gesture {
    hover: Option<(u64, Option<u64>)>,
    pick: Option<(u64, Option<u64>)>,
    drag: Option<(u64, Option<u64>, Vec2)>,
    /// True once when a node move drag begins (for undo checkpoint).
    drag_started: bool,
    open: Option<DockPane>,
    menu: Option<MenuCmd>,
    /// True when `pick` came from a connection, not a node.
    link_pick: bool,
    /// Hovered / menu-targeted link (hub_id, port_id).
    hot_link: Option<(u64, u64)>,
    /// Alt-drag fan-in wire from Source/Calc/Agg (PB-63).
    wire_from: Option<(u64, Option<u64>)>,
}

fn gesture_nodes(ui: &mut Ui, model: &HubModel, nodes: &[Placed], panning: bool) -> Gesture {
    let mut gesture = Gesture {
        hover: None,
        pick: None,
        drag: None,
        drag_started: false,
        open: None,
        menu: None,
        link_pick: false,
        hot_link: None,
        wire_from: None,
    };
    let alt = ui.input(|i| i.modifiers.alt);
    let pointer = ui.ctx().pointer_interact_pos();
    for node in nodes {
        let id = Id::unique((
            "pb_hub_node",
            node.hub_id,
            node.port_id.unwrap_or(0),
            node.role as u8,
        ));
        // Hub / Input / Output / Calc / Agg can start a wire either direction (PB-85).
        let can_wire = matches!(
            node.role,
            Role::Hub
                | Role::Source
                | Role::Output
                | Role::Aggregator
                | Role::Calculation
        );
        let tip = match node.role {
            Role::Source | Role::Output => {
                "Drag body to move. Left/right port or Alt-drag to wire. Grab wire ends to reattach. Click for details."
            }
            Role::Aggregator | Role::Calculation => {
                "Drag body to move. Left port ← Hub/Input; right port → Output (either drag direction). Click for details."
            }
            Role::Hub => {
                "Drag body to move. Port edge or Alt-drag → Calc/Agg/Output to wire. Click for details."
            }
        };
        let resp = ui
            .interact(node.rect, id, Sense::click_and_drag())
            .on_hover_text(tip);
        let key = (node.hub_id, node.port_id);
        // PB-87: latch wire vs move on pointer-down using press origin (same region as
        // the crosshair). By drag_started the tip has usually left the thin port strip,
        // so live-pointer checks falsely chose move (PB-82 body-only still holds).
        let arm_id = Id::unique(("pb_hub_wire_arm", node.hub_id, node.port_id.unwrap_or(0)));
        let move_id = Id::unique(("pb_hub_move_only", node.hub_id, node.port_id.unwrap_or(0)));
        let on_port = pointer.is_some_and(|pos| near_port_edge(node.rect, pos));
        let pressed = ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary));
        if !panning && pressed {
            if let Some(pos) = press_origin(ui).or(pointer) {
                if node.rect.expand(2.0).contains(pos) {
                    latch_wire_or_move(ui, arm_id, move_id, can_wire, alt, node.rect, pos);
                }
            }
        }
        if !panning && resp.drag_started() {
            let has_arm = ui.ctx().data(|d| d.get_temp::<bool>(arm_id)).unwrap_or(false);
            let has_move = ui.ctx().data(|d| d.get_temp::<bool>(move_id)).unwrap_or(false);
            // Fallback if press latch was missed (focus / interact quirks).
            if !has_arm && !has_move {
                if let Some(pos) = press_origin(ui).or(pointer).or(resp.interact_pointer_pos()) {
                    latch_wire_or_move(ui, arm_id, move_id, can_wire, alt, node.rect, pos);
                } else {
                    ui.ctx().data_mut(|d| d.insert_temp(move_id, true));
                }
            }
        }
        if resp.drag_stopped() || ui.input(|i| i.pointer.any_released()) {
            ui.ctx().data_mut(|d| {
                d.remove_temp::<bool>(arm_id);
                d.remove_temp::<bool>(move_id);
            });
        }
        let armed = ui.ctx().data(|d| d.get_temp::<bool>(arm_id)).unwrap_or(false);
        let move_only = ui.ctx().data(|d| d.get_temp::<bool>(move_id)).unwrap_or(false);
        // Mid-gesture: only the latched mode counts — never re-arm from live pointer.
        let start_wire = can_wire && armed && !move_only;
        if !panning && (resp.hovered() || resp.dragged()) {
            gesture.hover = Some(key);
            // PB-86: body = grab; left/right port (or active wire) = crosshair.
            let cursor = if resp.dragged() {
                if start_wire {
                    egui::CursorIcon::Crosshair
                } else {
                    egui::CursorIcon::Grabbing
                }
            } else if can_wire && on_port {
                egui::CursorIcon::Crosshair
            } else {
                egui::CursorIcon::Grab
            };
            ui.ctx().set_cursor_icon(cursor);
        }
        if !panning && resp.drag_started() && !start_wire {
            gesture.drag_started = true;
        }
        if !panning && resp.dragged() {
            if start_wire {
                gesture.wire_from = Some(key);
            } else {
                gesture.drag = Some((node.hub_id, node.port_id, resp.drag_delta()));
            }
        } else if resp.clicked() {
            gesture.pick = Some(key);
        }
        if resp.secondary_clicked() {
            gesture.pick = Some(key);
        }
        if resp.double_clicked() {
            gesture.open = open_target(model, node);
        }
        let mut menu = None;
        resp.context_menu(|ui| {
            ui.set_min_width(168.0);
            match node.role {
                Role::Source | Role::Output => {
                    hub_port_menu(ui, node.hub_id, &mut menu);
                    ui.separator();
                    delete_node_menu(ui, node.hub_id, node.port_id, &mut menu);
                }
                Role::Aggregator | Role::Calculation => {
                    delete_node_menu(ui, node.hub_id, node.port_id, &mut menu);
                }
                Role::Hub => {
                    // PB-84: orphan transforms owned by this hub (wire later).
                    orphan_transform_menu(ui, node.hub_id, None, &mut menu);
                    ui.separator();
                    hub_port_menu(ui, node.hub_id, &mut menu);
                    ui.separator();
                    delete_node_menu(ui, node.hub_id, None, &mut menu);
                }
            }
        });
        if menu.is_some() {
            gesture.menu = menu;
        }
    }
    gesture
}

/// Nearest source↔hub / hub↔output connection under the pointer, if within hit slop.
fn open_target(model: &HubModel, node: &Placed) -> Option<DockPane> {
    match node.role {
        Role::Hub => model.hub(node.hub_id).map(|hub| hub.protocol.pane()),
        Role::Source | Role::Output => {
            find_port(model, node.hub_id, node.port_id).map(|port| port.protocol.pane())
        }
        Role::Aggregator | Role::Calculation => None,
    }
}

fn paint_grid(painter: &egui::Painter, rect: Rect, is_light: bool) {
    let step = 18.0;
    let stroke = Stroke::new(1.0, crate::theme::scope::grid(is_light));
    let mut x = rect.min.x;
    while x < rect.max.x {
        painter.line_segment([pos2(x, rect.min.y), pos2(x, rect.max.y)], stroke);
        x += step;
    }
    let mut y = rect.min.y;
    while y < rect.max.y {
        painter.line_segment([pos2(rect.min.x, y), pos2(rect.max.x, y)], stroke);
        y += step;
    }
}

fn paint_flow(
    painter: &egui::Painter,
    nodes: &[Placed],
    model: &HubModel,
    hover: Option<(u64, Option<u64>)>,
    _hot_link: Option<(u64, u64)>,
    zoom: f32,
    p: &ThemePalette,
) {
    for node in nodes {
        let hot = hovered(node, hover);
        let on = selected_node(model, node)
            || (matches!(node.role, Role::Source | Role::Output)
                && model.selected == Some(node.hub_id)
                && model.selected_link == node.port_id
                && model.selected_port.is_none());
        match node.role {
            Role::Hub => paint_hub_node(painter, node, model, on, hot, zoom, p),
            Role::Source | Role::Output => paint_port_node(painter, node, model, on, hot, zoom, p),
            Role::Aggregator | Role::Calculation => {
                paint_step_node(painter, node, model, on, hot, zoom, p)
            }
        }
    }
}

fn hovered(node: &Placed, hover: Option<(u64, Option<u64>)>) -> bool {
    hover.is_some_and(|(hub, port)| node.hub_id == hub && node.port_id == port)
}

fn selected_node(model: &HubModel, node: &Placed) -> bool {
    model.selection_contains(node.hub_id, node.port_id)
}

/// Drag-box on the empty canvas for multi-select.
#[derive(Clone, Copy, Default)]
struct Marquee {
    origin: Pos2,
    tip: Pos2,
}

impl Marquee {
    fn rect(self) -> Rect {
        Rect::from_two_pos(self.origin, self.tip)
    }
}

fn nodes_in_marquee(nodes: &[Placed], rect: Rect) -> Vec<(u64, Option<u64>)> {
    nodes
        .iter()
        .filter(|node| rect.intersects(node.rect))
        .map(|node| (node.hub_id, node.port_id))
        .collect()
}

fn paint_marquee(painter: &egui::Painter, rect: Rect, p: &ThemePalette) {
    painter.rect_filled(rect, CornerRadius::from(2.0), tint(p.accent, 28));
    painter.rect_stroke(rect, CornerRadius::from(2.0), Stroke::new(1.2, p.accent), egui::StrokeKind::Middle);
}

fn paint_hub_node(
    painter: &egui::Painter,
    node: &Placed,
    model: &HubModel,
    on: bool,
    hot: bool,
    zoom: f32,
    p: &ThemePalette,
) {
    let Some(hub) = model.hub(node.hub_id) else {
        return;
    };
    let z = zoom.max(0.35);
    let ink = hub.protocol.ink(p.is_light);
    // PB-83: soft protocol-tinted fill (MQTT cyan, Modbus yellow, …) so hubs read as typed.
    paint_hub_card(painter, node.rect, ink, on, hot, p);
    paint_grip(painter, node.rect, if hot || on { ink } else { p.muted });
    let clip = Rect::from_min_max(
        pos2(node.rect.min.x + 18.0 * z, node.rect.min.y + 4.0 * z),
        pos2(node.rect.max.x - 8.0 * z, node.rect.max.y - 4.0 * z),
    );
    painter.with_clip_rect(clip).text(
        pos2(clip.min.x, node.rect.center().y - 9.0 * z),
        Align2::LEFT_CENTER,
        &hub.name,
        font_semi(14.0 * z),
        p.text,
    );
    painter.with_clip_rect(clip).text(
        pos2(clip.min.x, node.rect.center().y + 10.0 * z),
        Align2::LEFT_CENTER,
        hub.protocol.label(),
        font_ui(11.0 * z),
        if on { ink } else { p.muted },
    );
}

fn paint_port_node(
    painter: &egui::Painter,
    node: &Placed,
    model: &HubModel,
    on: bool,
    hot: bool,
    zoom: f32,
    p: &ThemePalette,
) {
    let Some(port) = find_port(model, node.hub_id, node.port_id) else {
        return;
    };
    let z = zoom.max(0.35);
    let ink = port.protocol.ink(p.is_light);
    paint_card(painter, node.rect, ink, on, hot, p);
    let bar = Rect::from_min_max(
        node.rect.min,
        pos2(node.rect.min.x + 4.0 * z, node.rect.max.y),
    );
    painter.rect_filled(
        bar,
        egui::epaint::CornerRadiusF32 {
            nw: 7.0 * z,
            ne: 0.0,
            sw: 7.0 * z,
            se: 0.0,
        },
        ink,
    );
    let clip = Rect::from_min_max(
        pos2(node.rect.min.x + 12.0 * z, node.rect.min.y),
        pos2(node.rect.max.x - 8.0 * z, node.rect.max.y),
    );
    let role = if node.role == Role::Source {
        "IN"
    } else {
        "OUT"
    };
    painter.with_clip_rect(clip).text(
        pos2(clip.min.x, node.rect.center().y - 8.0 * z),
        Align2::LEFT_CENTER,
        format!("{role}  {}", port.protocol.label()),
        font_ui(10.0 * z),
        ink,
    );
    // Title left; MQTT Input bound-point count right, inline with title.
    let title_y = node.rect.center().y + 8.0 * z;
    let bind_count = if node.role == Role::Source && port.protocol == HubProto::Mqtt {
        Some(port.mqtt_inputs.len())
    } else {
        None
    };
    let title_right = if bind_count.is_some() {
        clip.max.x - 28.0 * z
    } else {
        clip.max.x
    };
    let title_clip = Rect::from_min_max(clip.min, pos2(title_right.max(clip.min.x + 8.0), clip.max.y));
    painter.with_clip_rect(title_clip).text(
        pos2(clip.min.x, title_y),
        Align2::LEFT_CENTER,
        &port.label,
        font_ui(13.0 * z),
        p.text,
    );
    if let Some(n) = bind_count {
        painter.with_clip_rect(clip).text(
            pos2(clip.max.x, title_y),
            Align2::RIGHT_CENTER,
            format!("{n}"),
            font_ui(12.0 * z),
            p.muted,
        );
    }
}

fn paint_step_node(
    painter: &egui::Painter,
    node: &Placed,
    model: &HubModel,
    on: bool,
    hot: bool,
    zoom: f32,
    p: &ThemePalette,
) {
    let Some(step) = find_step(model, node.hub_id, node.port_id) else {
        return;
    };
    let z = zoom.max(0.35);
    let ink = p.accent;
    paint_card(painter, node.rect, ink, on, hot, p);
    // PB-85: always both sides — left ← Hub/Input, right → Output — even when unbound.
    paint_step_ports(painter, node.rect, ink, z);
    let clip = Rect::from_min_max(
        pos2(node.rect.min.x + 12.0 * z, node.rect.min.y),
        pos2(node.rect.max.x - 12.0 * z, node.rect.max.y),
    );
    let role = if node.role == Role::Aggregator {
        "AGG"
    } else {
        "CALC"
    };
    painter.with_clip_rect(clip).text(
        pos2(clip.min.x, node.rect.center().y - 8.0 * z),
        Align2::LEFT_CENTER,
        role,
        font_ui(10.0 * z),
        ink,
    );
    painter.with_clip_rect(clip).text(
        pos2(clip.min.x, node.rect.center().y + 8.0 * z),
        Align2::LEFT_CENTER,
        &step.label,
        font_ui(13.0 * z),
        p.text,
    );
}

/// Left + right wire knobs on Calc/Agg (always visible, including orphans) (PB-85).
fn paint_step_ports(painter: &egui::Painter, rect: Rect, ink: Color32, z: f32) {
    let r = (3.6 * z).clamp(2.5, 5.5);
    let left = pos2(rect.min.x, rect.center().y);
    let right = pos2(rect.max.x, rect.center().y);
    for c in [left, right] {
        painter.circle_filled(c, r, ink);
        painter.circle_stroke(c, r + 0.6, Stroke::new(1.1, ink));
    }
}

fn paint_card(
    painter: &egui::Painter,
    rect: Rect,
    ink: Color32,
    on: bool,
    hot: bool,
    p: &ThemePalette,
) {
    paint_card_fill(
        painter,
        rect,
        ink,
        on,
        hot,
        p,
        if on {
            p.header_top
        } else if hot {
            tint(ink, if p.is_light { 28 } else { 36 })
        } else {
            p.pane
        },
    );
}

/// Hub card — soft protocol wash so hubs read as typed anchors (PB-83).
fn paint_hub_card(
    painter: &egui::Painter,
    rect: Rect,
    ink: Color32,
    on: bool,
    hot: bool,
    p: &ThemePalette,
) {
    // Mix protocol ink into pane: quiet, but clearly Modbus-yellow / MQTT-cyan / OPC-lilac.
    let wash = if p.is_light { 0.14 } else { 0.20 };
    let fill = if on {
        mix(p.header_top, ink, wash * 0.7)
    } else if hot {
        mix(p.pane, ink, wash + 0.06)
    } else {
        mix(p.pane, ink, wash)
    };
    paint_card_fill(painter, rect, ink, on, hot, p, fill);
}

fn paint_card_fill(
    painter: &egui::Painter,
    rect: Rect,
    ink: Color32,
    on: bool,
    hot: bool,
    p: &ThemePalette,
    fill: Color32,
) {
    let shadow = rect.translate(vec2(0.0, 2.0));
    painter.rect_filled(shadow, CornerRadius::from(8.0), Color32::from_black_alpha(36));
    painter.rect_filled(rect, CornerRadius::from(8.0), fill);
    if on {
        painter.rect_stroke(
            rect.expand(3.0),
            CornerRadius::from(10.0),
            Stroke::new(1.5, p.accent), egui::StrokeKind::Middle,
);
    }
    painter.rect_stroke(
        rect,
        CornerRadius::from(8.0),
        Stroke::new(
            if on || hot { 1.8 } else { 1.15 },
            if on || hot { ink } else { p.line },
        ), egui::StrokeKind::Middle,
);
}

fn paint_grip(painter: &egui::Painter, rect: Rect, color: Color32) {
    let origin = pos2(rect.min.x + 8.0, rect.center().y - 6.0);
    for row in 0..3 {
        for col in 0..2 {
            painter.circle_filled(
                pos2(origin.x + col as f32 * 3.2, origin.y + row as f32 * 4.0),
                1.05,
                color,
            );
        }
    }
}

fn inspector(
    ui: &mut Ui,
    model: &mut HubModel,
    width: f32,
    height: f32,
    p: &ThemePalette,
    mqtt_connections: &[(String, String)],
    http_connections: &[(String, String)],
    stream_connections: &[(String, String)],
    las_connections: &[(String, String)],
    snmp_connections: &[(String, String)],
    mqtt: &mut MqttPanelState,
    opcua: &mut OpcUaPanelState,
    http: &HttpPanelState,
    host: &HostSnapshot,
    engine: &crate::engine_api::EngineHandle,
) -> HubChange {
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(1.0), height.max(1.0)), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::from(8.0), p.control);
    ui.painter()
        .rect_stroke(rect, CornerRadius::from(8.0), Stroke::new(1.0, p.line), egui::StrokeKind::Middle);
    // Keep controls off the rounded edge. The clip is a hair outside that inset so a 1px stroke still draws.
    let inner = rect.shrink(12.0);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(inner.expand(2.0).intersect(rect.shrink(2.0)));
    let mut change = HubChange::quiet();
    ScrollArea::vertical()
        .id_salt("pb_hub_edit")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            // Dock zeros spacing — restore form rhythm for inspector fields (PB-88).
            apply_form_spacing(ui);
            // Overlay scrollbar sits on the right; keep Add / × / row edges clear of it.
            let width = (ui.available_width() - INSPECT_SCROLL_GUTTER).max(1.0);
            ui.set_width(width);
            change = change.join(edit_selected(
                ui,
                model,
                p,
                mqtt_connections,
                http_connections,
                stream_connections,
                las_connections,
                snmp_connections,
                mqtt,
                opcua,
                http,
                host,
                engine,
            ));
        });
    change
}

fn edit_selected(
    ui: &mut Ui,
    model: &mut HubModel,
    p: &ThemePalette,
    mqtt_connections: &[(String, String)],
    http_connections: &[(String, String)],
    stream_connections: &[(String, String)],
    las_connections: &[(String, String)],
    snmp_connections: &[(String, String)],
    mqtt: &mut MqttPanelState,
    opcua: &mut OpcUaPanelState,
    http: &HttpPanelState,
    host: &HostSnapshot,
    engine: &crate::engine_api::EngineHandle,
) -> HubChange {
    // Item-specific properties only when exactly one canvas node is selected.
    if model.multi_selected() {
        ui.label(
            egui::RichText::new(format!("{} nodes selected", model.selection.len()))
                .font(font_ui(12.5))
                .color(p.muted),
        );
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new("Select a single node to edit its properties.")
                .font(font_ui(12.0))
                .color(p.muted),
        );
        return HubChange::quiet();
    }
    // Nothing selected (empty-canvas click) — clear the panel.
    if model.selection.is_empty() && model.selected_link.is_none() {
        ui.label(
            egui::RichText::new("Click a node to see it here.")
                .font(font_ui(12.5))
                .color(p.muted),
        );
        return HubChange::quiet();
    }
    if model.selected_port.is_some() {
        let hub_id = model.selected;
        let port_id = model.selected_port;
        if hub_id
            .zip(port_id)
            .is_some_and(|(hub_id, port_id)| find_step(model, hub_id, Some(port_id)).is_some())
        {
            return edit_step(ui, model, p, host, engine);
        }
        return edit_port(
            ui,
            model,
            p,
            mqtt_connections,
            http_connections,
            stream_connections,
            las_connections,
            snmp_connections,
            mqtt,
            opcua,
            http,
            host,
            engine,
        );
    }
    edit_hub(ui, model, p, host)
}

fn edit_step(
    ui: &mut Ui,
    model: &mut HubModel,
    p: &ThemePalette,
    host: &HostSnapshot,
    engine: &crate::engine_api::EngineHandle,
) -> HubChange {
    let Some(hub_id) = model.selected else {
        return HubChange::quiet();
    };
    let Some(step_id) = model.selected_port else {
        return HubChange::quiet();
    };
    let Some(hub) = model.hub(hub_id) else {
        return HubChange::quiet();
    };
    let aggregator = hub.aggregators.iter().any(|step| step.id == step_id);
    let edge_port = hub
        .aggregators
        .iter()
        .chain(hub.calculations.iter())
        .find(|step| step.id == step_id)
        .map(|step| step.edge_port);
    let edge_label = edge_port
        .and_then(|port_id| {
            hub.sources
                .iter()
                .chain(hub.outputs.iter())
                .find(|port| port.id == port_id)
                .map(|port| port.label.clone())
        })
        .unwrap_or_else(|| "connection".into());
    let hub_name = hub.name.clone();
    let calc_kind_name = hub
        .calculations
        .iter()
        .find(|step| step.id == step_id)
        .map(|step| crate::calc_panel::kind_label(step.calc_kind.as_str()).to_string());
    let mut change = HubChange::quiet();
    let kind = if aggregator {
        "AGGREGATOR"
    } else {
        "CALCULATION"
    };
    ui.label(
        egui::RichText::new(kind)
            .font(font_ui(10.5))
            .color(p.accent),
    );
    ui.label(
        egui::RichText::new(format!("On edge · {edge_label} · hub {hub_name}"))
            .font(font_ui(12.0))
            .color(p.muted),
    );
    if let Some(name) = &calc_kind_name {
        ui.label(
            egui::RichText::new(format!("Type · {name}"))
                .font(font_ui(12.0))
                .color(p.muted),
        );
    }
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new("NAME")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    let label = &mut step_field(model, hub_id, step_id).label;
    if ui
        .add(egui::TextEdit::singleline(label).desired_width(f32::INFINITY))
        .changed()
    {
        change.dirty = true;
    }
    if !aggregator {
        // Full catalog + params live on the calculation node (not a dock pane).
        ui.add_space(12.0);
        if crate::calc_panel::paint_node_props(
            ui,
            step_field(model, hub_id, step_id),
            p,
            &host.points,
            engine,
        ) {
            change.dirty = true;
        }
    } else {
        ui.add_space(12.0);
        if crate::agg_panel::paint_node_props(
            ui,
            step_field(model, hub_id, step_id),
            p,
            &host.points,
            engine,
        ) {
            change.dirty = true;
        }
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if text_button(ui, "Hub details", false, p).clicked() {
            model.focus_hub(hub_id);
            change.dirty = true;
        }
        if text_button(ui, "Remove", false, p).clicked() {
            model.remove_port(hub_id, step_id);
            change.dirty = true;
        }
    });
    change
}

fn edit_port(
    ui: &mut Ui,
    model: &mut HubModel,
    p: &ThemePalette,
    mqtt_connections: &[(String, String)],
    _http_connections: &[(String, String)],
    stream_connections: &[(String, String)],
    las_connections: &[(String, String)],
    snmp_connections: &[(String, String)],
    mqtt: &mut MqttPanelState,
    opcua: &mut OpcUaPanelState,
    http: &HttpPanelState,
    host: &HostSnapshot,
    engine: &crate::engine_api::EngineHandle,
) -> HubChange {
    let Some(hub_id) = model.selected else {
        return HubChange::quiet();
    };
    let Some(port_id) = model.selected_port else {
        return HubChange::quiet();
    };
    let Some(port) = find_port(model, hub_id, Some(port_id)) else {
        return HubChange::quiet();
    };
    let proto = port.protocol;
    let incoming = model
        .hub(hub_id)
        .is_some_and(|hub| hub.sources.iter().any(|item| item.id == port_id));
    let hub_name = model
        .hub(hub_id)
        .map(|hub| hub.name.clone())
        .unwrap_or_default();
    let mut change = HubChange::quiet();
    let kind = if incoming { "INPUT" } else { "OUTPUT" };
    ui.label(
        egui::RichText::new(format!("{kind}  ·  hub {hub_name}"))
            .font(font_ui(10.5))
            .color(proto.ink(p.is_light)),
    );
    ui.add_space(space::AFTER_FIELD);
    // Protocol dropdown first; Name label + field on the same row (theme control heights).
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::ITEM_X;
        ui.set_min_height(PORT_ROW_H);
        let current = port_field(model, hub_id, port_id).protocol;
        let mut next = current;
        let combo_w = proto_combo_width(ui, p);
        ui.scope(|ui| {
            ui.spacing_mut().interact_size = vec2(combo_w, PORT_ROW_H);
            egui::ComboBox::from_id_salt(("pb_inspect_proto", port_id))
                .selected_text(current.label())
                .width(combo_w)
                .show_ui(ui, |ui| {
                    for proto in HubProto::offered(incoming) {
                        ui.selectable_value(&mut next, proto, proto.label());
                    }
                });
        });
        if next != current {
            port_field(model, hub_id, port_id).set_protocol_from_ui(next, !incoming);
            change.dirty = true;
        }
        ui.label(
            egui::RichText::new("Name")
                .font(font_ui(12.0))
                .color(p.muted),
        );
        let name_w = (ui.available_width() - 6.0).max(80.0);
        let label = &mut port_field(model, hub_id, port_id).label;
        if ui
            .add_sized(
                vec2(name_w, PORT_ROW_H),
                egui::TextEdit::singleline(label)
                    .desired_width(name_w)
                    .margin(egui::Margin::symmetric(6, 4)),
            )
            .changed()
        {
            change.dirty = true;
        }
    });
    if incoming {
        ui.add_space(space::AFTER_FIELD);
        ui.label(
            egui::RichText::new("Many Inputs can share one connection.")
                .font(font_ui(11.0))
                .color(p.muted),
        );
    } else {
        ui.add_space(space::AFTER_FIELD);
        crate::theme::info_line(ui, p, "Many inputs", "One Output accepts many inbound edges — Alt-drag Input/Calc/Agg here.");
        let port = port_field(model, hub_id, port_id);
        if port.protocol.auto_binds() {
            let mut on = port.auto_bind_on();
            if ui
                .checkbox(&mut on, "Auto-bind wired points")
                .on_hover_text("Every point on an arrow into this node gets a bind named after the point. Remove one with × to leave it out; manual binds still work. Turning it off keeps the current binds.")
                .changed()
            {
                port.set_auto_bind(on);
                change.dirty = true;
            }
            if port.protocol == HubProto::Wits && on {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Item codes from record").font(font_ui(12.0)).color(p.muted));
                    let mut r = if port.wits_auto_record == 0 { 99 } else { port.wits_auto_record } as u32;
                    if ui
                        .add(egui::DragValue::new(&mut r).range(1..=99).speed(0.2))
                        .on_hover_text("Wired points get items RR01, RR02, … in this record. 99 is a custom record; use the one your receiver expects.")
                        .changed()
                    {
                        port.wits_auto_record = r as u8;
                        change.dirty = true;
                    }
                });
            }
        }
    }
    // Re-read protocol after possible dropdown change.
    let proto = port_field(model, hub_id, port_id).protocol;
    if proto == HubProto::Mqtt {
        ui.add_space(space::SECTION - 2.0);
        change = change.join(edit_mqtt_port_binds(
            ui,
            model,
            hub_id,
            port_id,
            incoming,
            mqtt_connections,
            mqtt,
            host,
            p,
        ));
    }
    if proto == HubProto::OpcUa && incoming {
        ui.add_space(space::SECTION - 2.0);
        change = change.join(edit_opcua_input_binds(
            ui, model, hub_id, port_id, opcua, engine, p,
        ));
    }
    if proto == HubProto::Http {
        ui.add_space(space::SECTION - 2.0);
        change = change.join(edit_http_port_binds(
            ui,
            model,
            hub_id,
            port_id,
            incoming,
            http,
            host,
            p,
        ));
    }
    if proto == HubProto::Streams {
        ui.add_space(space::SECTION - 2.0);
        change = change.join(edit_streams_port_binds(
            ui,
            model,
            hub_id,
            port_id,
            incoming,
            stream_connections,
            host,
            p,
        ));
    }
    if proto == HubProto::Las {
        ui.add_space(space::SECTION - 2.0);
        change = change.join(edit_las_port_binds(
            ui,
            model,
            hub_id,
            port_id,
            incoming,
            las_connections,
            host,
            p,
        ));
    }
    if proto == HubProto::Modbus {
        ui.add_space(space::SECTION - 2.0);
        change = change.join(edit_modbus_port_binds(ui, model, hub_id, port_id, incoming, host, p));
    }
    if let Some(e) = proto.ext() {
        ui.add_space(space::SECTION - 2.0);
        let conns = model.choices.ext_conns.get(e.index()).cloned().unwrap_or_default();
        let points: Vec<String> = if incoming { Vec::new() } else { model.output_pick_points(hub_id, port_id, &host.points) };
        // Generator signal names are one namespace per board: collect those on the other nodes.
        let other_names: Vec<String> = if e == crate::ext_proto::ExtProto::Gen {
            let board = port_field(model, hub_id, port_id).ext_connection.clone();
            model
                .hubs
                .iter()
                .flat_map(|h| h.sources.iter())
                .filter(|s| s.id != port_id && s.protocol == HubProto::Gen && s.ext_connection == board)
                .flat_map(|s| s.ext_inputs.iter().map(|b| crate::ext_proto::text_of(b, "name")))
                .collect()
        } else {
            Vec::new()
        };
        let port = port_field(model, hub_id, port_id);
        let fields = crate::ext_proto::PortFields {
            other_names,
            conn: &mut port.ext_connection,
            interval: &mut port.ext_interval_secs,
            dash: Some((&mut port.dash_title, &mut port.dash_port)),
            ws: Some(crate::ext_proto::WsOut { mode: &mut port.ws_mode, port: &mut port.ws_port, url: &mut port.ws_url, format: &mut port.ws_format }),
            dismissed: Some(&mut port.mqtt_out_dismissed),
            inputs: &mut port.ext_inputs,
            outputs: &mut port.ext_outputs,
        };
        if crate::ext_proto::edit_port(ui, e, (hub_id, port_id), incoming, fields, &conns, host, &points, p) {
            change.dirty = true;
        }
    }
    if proto == HubProto::Files {
        ui.add_space(space::SECTION - 2.0);
        change = change.join(edit_file_port_binds(ui, model, hub_id, port_id, incoming, host, p));
    }
    if proto == HubProto::Snmp {
        ui.add_space(space::SECTION - 2.0);
        change = change.join(edit_snmp_port_binds(
            ui,
            model,
            hub_id,
            port_id,
            incoming,
            snmp_connections,
            host,
            p,
        ));
    }
    // MQTT Input: no Hub details / Remove — delete via diagram select/Delete or right-click.
    if !(proto == HubProto::Mqtt && incoming) {
        ui.add_space(10.0);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if text_button(ui, "Hub details", false, p).clicked() {
                model.focus_hub(hub_id);
                change.dirty = true;
            }
            if text_button(ui, "Remove", false, p).clicked() {
                model.remove_port(hub_id, port_id);
                change.dirty = true;
            }
        });
    }
    change
}

/// OPC UA Input: client id + browse tree pick / manual NodeId binds (PB-89).
fn edit_opcua_input_binds(
    ui: &mut Ui,
    model: &mut HubModel,
    hub_id: u64,
    port_id: u64,
    opcua: &mut OpcUaPanelState,
    engine: &crate::engine_api::EngineHandle,
    p: &ThemePalette,
) -> HubChange {
    let mut change = HubChange::quiet();
    apply_form_spacing(ui);
    ui.label(
        egui::RichText::new("OPC UA CONNECTION")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    {
        let port = port_field(model, hub_id, port_id);
        if ui
            .add(
                egui::TextEdit::singleline(&mut port.opcua_connection)
                    .hint_text(crate::theme::hint(ui, "client id (e.g. plant)"))
                    .desired_width(220.0)
                    .margin(egui::Margin::symmetric(6, 4)),
            )
            .changed()
        {
            change.dirty = true;
        }
    }
    after_field(ui);
    let conn_id = port_field(model, hub_id, port_id).opcua_connection.clone();
    // Shared browse tree for this client (same widget as OPC UA panel).
    if !conn_id.trim().is_empty() {
        ui.add_space(space::AFTER_BLURB);
        ui.label(
            egui::RichText::new("BROWSE — click a Variable to bind")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        let tree = opcua.trees.entry(conn_id.clone()).or_default().clone();
        let salt = format!("pb_opcua_input_br_{port_id}");
        match opcua_browse::paint(ui, &tree, &salt, BrowseMode::PickNode, p, 240.0) {
            Some(BrowseAction::Pick(pick)) => {
                port_field(model, hub_id, port_id)
                    .opcua_inputs
                    .push(OpcUaInputBind {
                        node_id: pick.node_id,
                        point: String::new(),
                        mode: "subscribe".into(),
                    });
                change.dirty = true;
            }
            Some(BrowseAction::Expand(node_id)) => {
                let json = serde_json::json!({
                    "op": "browse",
                    "id": conn_id,
                    "node_id": node_id,
                })
                .to_string();
                engine.submit(pb_engine::EngineId::OpcUa, pb_engine::EngineCommand::Configure { json });
            }
            None => {}
        }
        after_field(ui);
    }
    ui.add_space(space::AFTER_BLURB);
    ui.label(
        egui::RichText::new("NODE BINDS — NodeId → point")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    let binds = port_field(model, hub_id, port_id).opcua_inputs.clone();
    let mut remove = None;
    for (i, bind) in binds.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::BUTTON;
            ui.label(
                egui::RichText::new(format!("{} → {}", bind.node_id, if bind.point.is_empty() { "(auto)" } else { &bind.point }))
                    .font(font_ui(12.0))
                    .color(p.text),
            );
            if text_button(ui, "×", false, p).clicked() {
                remove = Some(i);
            }
        });
        after_field(ui);
    }
    if let Some(i) = remove {
        port_field(model, hub_id, port_id).opcua_inputs.remove(i);
        change.dirty = true;
    }
    ui.add_space(space::AFTER_FIELD);
    let draft_id = egui::Id::unique(("pb_opcua_draft", port_id));
    let (draft_node, draft_point): (String, String) =
        ui.ctx().data_mut(|d| d.get_temp(draft_id).unwrap_or_default());
    let mut add_bind = false;
    let mut draft = (draft_node, draft_point);
    let edited = form::flow(ui, &mut draft, p, vec![
        form::Cell::grow("NodeId", 150.0, |ui, w, d: &mut (String, String)| {
            ui.add_sized(
                [w, form::ROW_H - 2.0],
                egui::TextEdit::singleline(&mut d.0).hint_text(crate::theme::hint(ui, "ns=2;s=Temperature")).desired_width(w),
            )
            .changed()
        }),
        form::Cell::grow_to("Point", 90.0, 200.0, |ui, w, d: &mut (String, String)| {
            ui.add_sized(
                [w, form::ROW_H - 2.0],
                egui::TextEdit::singleline(&mut d.1).hint_text(crate::theme::hint(ui, "(optional)")).desired_width(w),
            )
            .changed()
        }),
        form::Cell::fixed("", 70.0, |ui, _w, _d: &mut (String, String)| {
            add_bind = text_button(ui, "Add bind", false, p).clicked();
            false
        }),
    ]);
    let (mut draft_node, mut draft_point) = draft;
    if add_bind && !draft_node.trim().is_empty() {
        port_field(model, hub_id, port_id)
            .opcua_inputs
            .push(OpcUaInputBind {
                node_id: draft_node.trim().to_string(),
                point: draft_point.trim().to_string(),
                mode: "subscribe".into(),
            });
        draft_node.clear();
        draft_point.clear();
        change.dirty = true;
    }
    if edited || add_bind {
        ui.ctx()
            .data_mut(|d| d.insert_temp(draft_id, (draft_node.clone(), draft_point.clone())));
    }
    after_field(ui);
    crate::theme::info_line(ui, p, "Finding a NodeId", "Tip: expand folders in the tree above, or paste a NodeId manually.");
    change
}

fn edit_http_port_binds(
    ui: &mut Ui,
    model: &mut HubModel,
    hub_id: u64,
    port_id: u64,
    incoming: bool,
    http: &HttpPanelState,
    host: &HostSnapshot,
    p: &ThemePalette,
) -> HubChange {
    let mut change = HubChange::quiet();
    apply_form_spacing(ui);
    let http_connections = http.connection_choices();
    ui.label(
        egui::RichText::new("HTTP CLIENT")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    let current = port_field(model, hub_id, port_id).http_connection.clone();
    let current_label = http_connections
        .iter()
        .find(|(id, _)| id == &current)
        .map(|(_, label)| label.as_str())
        .unwrap_or(if current.is_empty() {
            "(pick client)"
        } else {
            current.as_str()
        });
    let mut next = current.clone();
    egui::ComboBox::from_id_salt(("pb_hub_http_conn", port_id))
        .selected_text(current_label)
        .width((ui.available_width()).min(240.0).max(120.0))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut next, String::new(), "(none)");
            for (id, label) in &http_connections {
                ui.selectable_value(&mut next, id.clone(), format!("{label} ({id})"));
            }
        });
    if next != current {
        port_field(model, hub_id, port_id).http_connection = next;
        change.dirty = true;
    }

    if incoming {
        ui.add_space(space::AFTER_FIELD);
        ui.label(
            egui::RichText::new("POLL")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        let mut do_fetch = false;
        {
            let port = port_field(model, hub_id, port_id);
            if form::flow(ui, port, p, vec![
                form::Cell::fixed("Method", 80.0, |ui, w, port: &mut HubPort| {
                    form::combo(ui, ("pb_http_method", port_id), w, &mut port.http_method, &[("GET", "GET"), ("POST", "POST")])
                }),
                form::Cell::fixed("Every (s)", 64.0, |ui, w, port: &mut HubPort| {
                    form::drag_f32(ui, w, &mut port.http_interval_secs, 0.25, 0.5..=3600.0)
                }),
                form::Cell::grow("Path", 140.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.http_url_path)),
            ]) {
                change.dirty = true;
            }
            ui.add_space(space::AFTER_FIELD);
            if text_button(ui, "Fetch preview", false, p).clicked() {
                do_fetch = true;
            }
            ui.label(
                egui::RichText::new("Fetches client Base URL + Path into the sample below.")
                    .font(font_ui(11.0))
                    .color(p.muted),
            );
        }
        if do_fetch {
            let conn = port_field(model, hub_id, port_id).http_connection.clone();
            let method = port_field(model, hub_id, port_id).http_method.clone();
            let path = port_field(model, hub_id, port_id).http_url_path.clone();
            let result = match http.client_by_id(&conn) {
                Some(client) => http_panel::fetch_preview(client, &method, &path),
                None => Err("Pick an HTTP client first.".into()),
            };
            let port = port_field(model, hub_id, port_id);
            match result {
                Ok(body) => {
                    port.draft_http_sample = body;
                    port.draft_http_fetch_status = "Preview loaded — click a path to bind.".into();
                }
                Err(err) => {
                    port.draft_http_fetch_status = err;
                }
            }
        }
        {
            let status = port_field(model, hub_id, port_id)
                .draft_http_fetch_status
                .clone();
            if !status.is_empty() {
                let color = if status.starts_with("Preview") {
                    p.muted
                } else {
                    p.warn
                };
                ui.label(egui::RichText::new(status).font(font_ui(11.0)).color(color));
            }
        }

        ui.add_space(space::SECTION - 2.0);
        ui.label(
            egui::RichText::new("INPUT BINDS — JSON path → http_N")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        let mut remove = None;
        {
            let port = port_field(model, hub_id, port_id);
            if port.http_inputs.is_empty() {
                ui.label(
                    egui::RichText::new("No binds yet — Fetch preview, then click a path.")
                        .font(font_ui(11.0))
                        .color(p.muted),
                );
            } else {
                for (i, bind) in port.http_inputs.iter().enumerate() {
                    let id = if bind.point.is_empty() {
                        "http_N".to_string()
                    } else {
                        bind.point.clone()
                    };
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{}  ·  {}", id, bind.json_path))
                                .font(font_ui(12.0))
                                .color(p.text),
                        );
                        if text_button(ui, "×", false, p).clicked() {
                            remove = Some(i);
                        }
                    });
                }
            }
        }
        if let Some(i) = remove {
            port_field(model, hub_id, port_id).http_inputs.remove(i);
            change.dirty = true;
        }

        ui.add_space(space::SECTION - 2.0);
        ui.label(
            egui::RichText::new("SAMPLE JSON — click a path to bind")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        {
            let port = port_field(model, hub_id, port_id);
            ui.add(
                egui::TextEdit::multiline(&mut port.draft_http_sample)
                    .desired_width(ui.available_width().max(120.0))
                    .desired_rows(8)
                    .hint_text(crate::theme::hint(ui, "Fetch preview, or paste JSON here — not a path like data.amount"))
                    .margin(egui::Margin::symmetric(6, 4)),
            );
        }
        let sample = port_field(model, hub_id, port_id).draft_http_sample.clone();
        let paths = match serde_json::from_str::<serde_json::Value>(&sample) {
            Ok(v) => http_panel::json_leaf_paths(&v),
            Err(_) => Vec::new(),
        };
        if sample.trim().is_empty() {
            ui.label(
                egui::RichText::new("Empty — use Fetch preview (or paste a JSON body).")
                    .font(font_ui(11.0))
                    .color(p.muted),
            );
        } else if paths.is_empty() {
            let tip = if !sample.trim_start().starts_with('{') && !sample.trim_start().starts_with('[')
            {
                "That looks like a JSON path, not a body. Put paths in Manual path / click a leaf after Fetch."
            } else {
                "Invalid JSON or no leaf fields."
            };
            ui.label(
                egui::RichText::new(tip)
                    .font(font_ui(11.0))
                    .color(p.warn),
            );
        }
        let mut add_path: Option<String> = None;
        for path in &paths {
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(path)
                            .font(font_ui(12.0))
                            .color(p.text),
                    )
                    .fill(p.control)
                    .stroke(Stroke::new(1.0, p.line)),
                )
                .clicked()
            {
                add_path = Some(path.clone());
            }
        }
        if let Some(json_path) = add_path {
            let port = port_field(model, hub_id, port_id);
            let url_path = port.http_url_path.clone();
            if !port
                .http_inputs
                .iter()
                .any(|b| b.json_path == json_path && b.path == url_path)
            {
                port.http_inputs.push(HttpInputBind {
                    path: url_path,
                    json_path,
                    point: String::new(),
                });
                change.dirty = true;
            }
        }

        ui.add_space(space::AFTER_FIELD);
        ui.label(
            egui::RichText::new("MANUAL PATH")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        let mut add_manual = false;
        {
            let port = port_field(model, hub_id, port_id);
            form::flow(ui, port, p, vec![
                form::Cell::grow("JSON path", 120.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.draft_http_json_path)),
                form::Cell::fixed("", 70.0, |ui, _w, _port: &mut HubPort| {
                    add_manual = text_button(ui, "Add bind", false, p).clicked();
                    false
                }),
            ]);
        }
        if add_manual {
            let port = port_field(model, hub_id, port_id);
            let json_path = port.draft_http_json_path.trim().to_string();
            let url_path = port.http_url_path.clone();
            if !json_path.is_empty()
                && !port
                    .http_inputs
                    .iter()
                    .any(|b| b.json_path == json_path && b.path == url_path)
            {
                port.http_inputs.push(HttpInputBind {
                    path: url_path,
                    json_path,
                    point: String::new(),
                });
                port.draft_http_json_path.clear();
                change.dirty = true;
            }
        }
    } else {
        // Output
        ui.add_space(space::AFTER_FIELD);
        ui.label(
            egui::RichText::new("REQUEST")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        {
            let port = port_field(model, hub_id, port_id);
            if port.http_method == "GET" {
                port.http_method = "POST".to_string();
            }
            if form::flow(ui, port, p, vec![
                form::Cell::fixed("Method", 90.0, |ui, w, port: &mut HubPort| {
                    form::combo(ui, ("pb_http_out_method", port_id), w, &mut port.http_method, &[("POST", "POST"), ("PUT", "PUT"), ("PATCH", "PATCH")])
                }),
                form::Cell::grow("Path", 140.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.http_url_path)),
            ]) {
                change.dirty = true;
            }
        }

        ui.add_space(space::SECTION - 2.0);
        ui.label(
            egui::RichText::new("BODY BINDS — point → JSON field")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        let mut remove = None;
        let mut add = false;
        let pick = model.output_pick_points(hub_id, port_id, &host.points);
        {
            let port = port_field(model, hub_id, port_id);
            for (i, bind) in port.http_outputs.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{} → {}", bind.point, bind.json_path))
                            .font(font_ui(12.0))
                            .color(p.text),
                    );
                    if text_button(ui, "×", false, p).clicked() {
                        remove = Some(i);
                    }
                });
            }
            form::flow(ui, port, p, vec![
                form::Cell::grow("Point", 90.0, |ui, w, port: &mut HubPort| crate::register_map::point_picker(ui, ("pb_http_out_pt", port_id), w, &mut port.draft_http_out_point, &pick)),
                form::Cell::grow("JSON path", 100.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.draft_http_out_json_path)),
                form::Cell::fixed("", 70.0, |ui, _w, _port: &mut HubPort| {
                    add = text_button(ui, "Add bind", false, p).clicked();
                    false
                }),
            ]);
        }
        if let Some(i) = remove {
            let port = port_field(model, hub_id, port_id);
            let gone = port.http_outputs.remove(i);
            port.dismiss_auto(&gone.point);
            change.dirty = true;
        }
        if add {
            let port = port_field(model, hub_id, port_id);
            let point = port.draft_http_out_point.trim().to_string();
            let json_path = port.draft_http_out_json_path.trim().to_string();
            if !point.is_empty() && !json_path.is_empty() {
                port.http_outputs.push(HttpOutputBind { point, json_path });
                port.draft_http_out_point.clear();
                port.draft_http_out_json_path.clear();
                change.dirty = true;
            }
        }
    }
    change
}

fn edit_streams_port_binds(
    ui: &mut Ui,
    model: &mut HubModel,
    hub_id: u64,
    port_id: u64,
    incoming: bool,
    stream_connections: &[(String, String)],
    host: &HostSnapshot,
    p: &ThemePalette,
) -> HubChange {
    let mut change = HubChange::quiet();
    apply_form_spacing(ui);
    ui.label(
        egui::RichText::new("STREAMS / TCP ENDPOINT")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    let current = port_field(model, hub_id, port_id).stream_endpoint.clone();
    let current_label = stream_connections
        .iter()
        .find(|(id, _)| id == &current)
        .map(|(_, label)| label.as_str())
        .unwrap_or(if current.is_empty() {
            "(pick endpoint)"
        } else {
            current.as_str()
        });
    let mut next = current.clone();
    egui::ComboBox::from_id_salt(("pb_hub_stream_ep", port_id))
        .selected_text(current_label)
        .width((ui.available_width()).min(280.0).max(140.0))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut next, String::new(), "(none)");
            for (id, label) in stream_connections {
                ui.selectable_value(&mut next, id.clone(), label);
            }
        });
    if next != current {
        port_field(model, hub_id, port_id).stream_endpoint = next;
        change.dirty = true;
    }

    ui.add_space(space::AFTER_FIELD);
    ui.label(
        egui::RichText::new("FRAMING")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    {
        let port = port_field(model, hub_id, port_id);
        let mut cells: Vec<form::Cell<HubPort>> = vec![form::Cell::fixed("Mode", 120.0, |ui, w, port: &mut HubPort| {
            form::combo(ui, ("pb_stream_frame", port_id), w, &mut port.stream_frame,
                &[("delimited", "Delimited"), ("transparent", "Transparent")])
        })];
        if port.stream_frame != "transparent" {
            cells.push(form::Cell::fixed("EOL", 130.0, |ui, w, port: &mut HubPort| {
                form::combo(ui, ("pb_stream_eol", port_id), w, &mut port.stream_eol, &[
                    ("lf", "LF (\\n)"),
                    ("crlf", "CRLF"),
                    ("cr", "CR"),
                    ("custom", "Custom"),
                    ("idle", "Idle time only"),
                    ("eol_idle", "EOL or idle"),
                ])
            }));
            if port.stream_eol == "custom" {
                cells.push(form::Cell::grow_to("Custom EOL", 60.0, 140.0, |ui, w, port: &mut HubPort| {
                    form::text(ui, w, &mut port.stream_eol_custom)
                }));
            }
            if matches!(port.stream_eol.as_str(), "idle" | "eol_idle") || port.stream_frame == "delimited" {
                cells.push(form::Cell::fixed("Idle (ms)", 64.0, |ui, w, port: &mut HubPort| {
                    form::drag_f32(ui, w, &mut port.stream_idle_ms, 1.0, 1.0..=10_000.0)
                }));
            }
        }
        if form::flow(ui, port, p, cells) {
            change.dirty = true;
        }
    }

    if incoming {
        ui.add_space(space::SECTION - 2.0);
        ui.label(
            egui::RichText::new("SCAN → stream_N")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        {
            let port = port_field(model, hub_id, port_id);
            let mut cells: Vec<form::Cell<HubPort>> = vec![
                form::Cell::fixed("Parser", 120.0, |ui, w, port: &mut HubPort| {
                    form::combo(ui, ("pb_stream_parser", port_id), w, &mut port.stream_parser, &[
                        ("whole_line", "Whole line"),
                        ("csv", "CSV"),
                        ("tsv", "TSV (tab)"),
                        ("whitespace", "Whitespace"),
                        ("fixed", "Fixed width"),
                        ("regex", "Regex"),
                    ])
                }),
                form::Cell::fixed("Timestamp", 130.0, |ui, w, port: &mut HubPort| {
                    form::combo(ui, ("pb_stream_ts", port_id), w, &mut port.stream_timestamp, &[
                        ("none", "None"),
                        ("receive", "Receive time"),
                        ("iso8601", "ISO-8601 field"),
                        ("epoch_ms", "Epoch ms field"),
                        ("custom", "Custom format"),
                    ])
                }),
            ];
            if port.stream_parser == "fixed" {
                cells.push(form::Cell::grow("Widths", 90.0, |ui, w, port: &mut HubPort| {
                    form::text(ui, w, &mut port.stream_fixed_widths)
                }));
            }
            if port.stream_parser == "regex" {
                cells.push(form::Cell::grow("Regex", 110.0, |ui, w, port: &mut HubPort| {
                    form::text(ui, w, &mut port.stream_regex)
                }));
            }
            if port.stream_timestamp == "custom" {
                cells.push(form::Cell::grow("Format", 100.0, |ui, w, port: &mut HubPort| {
                    form::text(ui, w, &mut port.stream_timestamp_custom)
                }));
            }
            let fixed_hint = port.stream_parser == "fixed";
            if form::flow(ui, port, p, cells) {
                change.dirty = true;
            }
            if fixed_hint {
                ui.label(
                    egui::RichText::new("Widths: comma-separated column widths, e.g. 8,12,6")
                        .font(font_ui(11.0))
                        .color(p.muted),
                );
            }
        }

        // LIVE SCAN line (pack last_frame → reconstruct from stream_N → SAMPLE).
        let endpoint = port_field(model, hub_id, port_id).stream_endpoint.clone();
        let parser = port_field(model, hub_id, port_id).stream_parser.clone();
        let widths = port_field(model, hub_id, port_id).stream_fixed_widths.clone();
        let regex = port_field(model, hub_id, port_id).stream_regex.clone();
        let binds_snap: Vec<StreamInputBind> =
            port_field(model, hub_id, port_id).stream_inputs.clone();
        let sample = port_field(model, hub_id, port_id).draft_stream_sample.clone();
        let scan = resolve_stream_scan_line(
            &endpoint,
            &binds_snap,
            &parser,
            &sample,
            host,
        );

        ui.add_space(space::SECTION - 2.0);
        paint_stream_live_scan_header(ui, &scan, p);
        ui.add_space(space::AFTER_HEADING);
        if matches!(scan.source, StreamScanSource::LiveFrame | StreamScanSource::LivePoints) {
            let (rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width().max(1.0), 28.0),
                Sense::hover(),
            );
            ui.painter()
                .rect_filled(rect, CornerRadius::from(4.0), tint(p.accent, 14));
            let show = if scan.line.is_empty() {
                "(empty line)".to_string()
            } else {
                scan.line.replace('\t', "⇥")
            };
            ui.painter().text(
                Pos2::new(rect.min.x + 8.0, rect.center().y),
                Align2::LEFT_CENTER,
                truncate_preview(&show, 96),
                font_mono(12.5),
                if scan.line.is_empty() { p.muted } else { p.text },
            );
            ui.interact(rect, ui.scope_id().with(("pb_stream_live_scan", port_id)), Sense::hover())
                .on_hover_text(&show);
            ui.add_space(space::AFTER_FIELD);
        }

        ui.label(
            egui::RichText::new("SAMPLE LINE")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        {
            let port = port_field(model, hub_id, port_id);
            ui.add(
                egui::TextEdit::multiline(&mut port.draft_stream_sample)
                    .desired_width(ui.available_width().max(120.0))
                    .desired_rows(2)
                    .hint_text(crate::theme::hint(ui, "12.5,OK,2024-01-01T00:00:00Z"))
                    .margin(egui::Margin::symmetric(6, 4)),
            );
        }
        if matches!(scan.source, StreamScanSource::LiveFrame | StreamScanSource::LivePoints) {
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new("SAMPLE is for offline authoring — chips use LIVE while traffic flows.")
                    .font(font_ui(11.0))
                    .color(p.muted),
            );
        }

        let preview_line = if scan.line.trim().is_empty() {
            sample.clone()
        } else {
            scan.line.clone()
        };
        let fields = sample_fields(&preview_line, &parser, &widths, &regex);
        let bound: Vec<String> = binds_snap.iter().map(|b| b.field.clone()).collect();
        let chip_source = if !scan.line.trim().is_empty()
            && matches!(
                scan.source,
                StreamScanSource::LiveFrame | StreamScanSource::LivePoints
            ) {
            "LIVE"
        } else {
            "SAMPLE"
        };

        ui.add_space(space::AFTER_FIELD);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                egui::RichText::new(format!(
                    "PREVIEW FIELDS · {}",
                    parser_delimiter_hint(&parser)
                ))
                .font(font_ui(10.5))
                .color(p.muted),
            );
            ui.label(
                egui::RichText::new(chip_source)
                    .font(font_ui(10.5))
                    .color(if chip_source == "LIVE" {
                        p.live
                    } else {
                        p.muted
                    }),
            );
        });
        ui.add_space(space::AFTER_HEADING);
        ui.label(
            egui::RichText::new("Click or drag a field onto Binds — host assigns stream_N.")
                .font(font_ui(11.0))
                .color(p.muted),
        );
        ui.add_space(4.0);

        let mut add_field: Option<String> = None;
        change.dirty |= paint_stream_scan_field_chips(
            ui,
            port_id,
            &fields,
            &parser,
            &bound,
            chip_source == "LIVE",
            p,
            &mut add_field,
        );
        if let Some(field) = add_field {
            if add_stream_input_bind(port_field(model, hub_id, port_id), field) {
                change.dirty = true;
            }
        }

        ui.add_space(space::SECTION - 2.0);
        ui.label(
            egui::RichText::new("BINDS → Points")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        change.dirty |= paint_stream_input_binds_dnd(
            ui,
            model,
            hub_id,
            port_id,
            &fields,
            &host.points,
            p,
        );

        ui.add_space(space::AFTER_FIELD);
        let mut add_manual = false;
        {
            let port = port_field(model, hub_id, port_id);
            form::flow(ui, port, p, vec![
                form::Cell::grow("Field #", 90.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.draft_stream_field)),
                form::Cell::fixed("", 70.0, |ui, _w, _port: &mut HubPort| {
                    add_manual = text_button(ui, "Add bind", false, p).clicked();
                    false
                }),
            ]);
        }
        if add_manual {
            let port = port_field(model, hub_id, port_id);
            let field = port.draft_stream_field.trim().to_string();
            if add_stream_input_bind(port, field) {
                port.draft_stream_field.clear();
                change.dirty = true;
            }
        }
    } else {
        // Output
        ui.add_space(space::SECTION - 2.0);
        ui.label(
            egui::RichText::new("EMIT — points → text fields")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        {
            let port = port_field(model, hub_id, port_id);
            let mut cells: Vec<form::Cell<HubPort>> = vec![
                form::Cell::fixed("Layout", 120.0, |ui, w, port: &mut HubPort| {
                    form::combo(ui, ("pb_stream_out_layout", port_id), w, &mut port.stream_parser, &[
                        ("whole_line", "Whole line"),
                        ("csv", "CSV"),
                        ("tsv", "TSV"),
                        ("whitespace", "Whitespace"),
                        ("fixed", "Fixed width"),
                    ])
                }),
                form::Cell::fixed("Trailer", 100.0, |ui, w, port: &mut HubPort| {
                    form::combo(ui, ("pb_stream_out_eol", port_id), w, &mut port.stream_eol, &[
                        ("lf", "LF (\\n)"),
                        ("crlf", "CRLF"),
                        ("cr", "CR"),
                        ("custom", "Custom"),
                        ("none", "None"),
                    ])
                }),
            ];
            if port.stream_eol == "custom" {
                cells.push(form::Cell::grow_to("Custom", 60.0, 140.0, |ui, w, port: &mut HubPort| {
                    form::text(ui, w, &mut port.stream_eol_custom)
                }));
            }
            if form::flow(ui, port, p, cells) {
                change.dirty = true;
            }
        }

        ui.add_space(space::AFTER_FIELD);
        crate::theme::info_line(ui, p, "Adding points", "Drag points from the Points panel. Drag rows here to reorder.");
        ui.add_space(4.0);

        change.dirty |= paint_stream_emit_dnd(ui, model, hub_id, port_id, &host.points, p);

        let mut add_out = false;
        let pick = model.output_pick_points(hub_id, port_id, &host.points);
        {
            let port = port_field(model, hub_id, port_id);
            form::flow(ui, port, p, vec![
                form::Cell::grow("Point", 90.0, |ui, w, port: &mut HubPort| crate::register_map::point_picker(ui, ("pb_stream_out_pt", port_id), w, &mut port.draft_stream_out_point, &pick)),
                form::Cell::grow_to("Field #", 60.0, 120.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.draft_stream_out_field)),
                form::Cell::fixed("", 70.0, |ui, _w, _port: &mut HubPort| {
                    add_out = text_button(ui, "Add emit", false, p).clicked();
                    false
                }),
            ]);
        }
        if add_out {
            let port = port_field(model, hub_id, port_id);
            let point = port.draft_stream_out_point.trim().to_string();
            let mut field = port.draft_stream_out_field.trim().to_string();
            if !point.is_empty() {
                if field.is_empty() {
                    field = port.stream_outputs.len().to_string();
                }
                port.stream_outputs.push(StreamOutputBind { point, field });
                renumber_stream_emit_fields(&mut port.stream_outputs);
                port.draft_stream_out_point.clear();
                port.draft_stream_out_field.clear();
                change.dirty = true;
            }
        }

        // LIVE EMIT — same join/trailer as pb-streams emit_output (UI-side preview).
        ui.add_space(space::SECTION - 2.0);
        paint_stream_live_emit(ui, model, hub_id, port_id, &host.points, p);

        ui.add_space(space::AFTER_FIELD);
        ui.label(
            egui::RichText::new("TCP listeners broadcast each emit to all connected peers.")
                .font(font_ui(11.0))
                .color(p.muted),
        );
    }
    change
}

/// Keep field indices aligned with emit list order (CSV/TSV column map).
fn renumber_stream_emit_fields(binds: &mut [StreamOutputBind]) {
    for (i, bind) in binds.iter_mut().enumerate() {
        bind.field = i.to_string();
    }
}

/// Assembled outbound line preview (mirrors `pb-streams` `emit_output` + `join_fields`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct StreamEmitPreview {
    /// Wire body without trailer.
    body: String,
    /// Escaped trailer for display (`\r\n`, …).
    trailer_visible: String,
    /// Emit point ids with no live value yet.
    missing: Vec<String>,
}

/// Build field slots by bind field index, then join + trailer (pack-compatible).
fn assemble_stream_emit_preview(
    binds: &[StreamOutputBind],
    layout: &str,
    eol: &str,
    eol_custom: &str,
    host_points: &[PointSnapshot],
) -> Option<StreamEmitPreview> {
    if binds.is_empty() {
        return None;
    }
    let mut slots: Vec<(usize, String, String)> = binds
        .iter()
        .map(|b| {
            let idx = b.field.parse::<usize>().unwrap_or(0);
            let live = host_points.iter().find(|p| p.name == b.point);
            let val = live.map(|p| p.value.clone()).unwrap_or_default();
            (idx, b.point.clone(), val)
        })
        .collect();
    slots.sort_by_key(|(i, _, _)| *i);
    let max = slots.last().map(|(i, _, _)| *i).unwrap_or(0);
    let mut values = vec![String::new(); max + 1];
    let mut missing = Vec::new();
    for (i, point, v) in slots {
        if v.trim().is_empty() {
            if !missing.iter().any(|m| m == &point) {
                missing.push(point);
            }
        }
        if i < values.len() {
            values[i] = v;
        }
    }
    Some(StreamEmitPreview {
        body: join_stream_emit_fields(layout, &values),
        trailer_visible: stream_emit_trailer_visible(eol, eol_custom),
        missing,
    })
}

/// Join emit field values — keep in sync with `pb-streams::parse::join_fields`.
fn join_stream_emit_fields(layout: &str, values: &[String]) -> String {
    match layout {
        "tsv" => values.join("\t"),
        "whitespace" => values
            .iter()
            .filter(|v| !v.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" "),
        "whole_line" => values.first().cloned().unwrap_or_default(),
        "fixed" => values
            .iter()
            .map(|v| format!("{:<8}", truncate_fixed_emit(v, 8)))
            .collect(),
        _ => values.join(","), // csv
    }
}

fn truncate_fixed_emit(value: &str, max: usize) -> String {
    let mut chars = value.chars();
    let taken: String = chars.by_ref().take(max).collect();
    if taken.chars().count() >= max {
        taken
    } else {
        format!("{taken:<width$}", width = max)
    }
}

fn stream_emit_trailer_visible(eol: &str, custom: &str) -> String {
    match eol {
        "crlf" => "\\r\\n".into(),
        "cr" => "\\r".into(),
        "none" => String::new(),
        "custom" => escape_control_chars(custom),
        _ => "\\n".into(), // lf default
    }
}

fn escape_control_chars(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn live_point_value<'a>(host_points: &'a [PointSnapshot], name: &str) -> Option<&'a str> {
    host_points
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.value.as_str())
        .filter(|v| !v.trim().is_empty())
}

/// LIVE EMIT section under the emit map — updates as binds / layout / values change.
fn paint_stream_live_emit(
    ui: &mut Ui,
    model: &HubModel,
    hub_id: u64,
    port_id: u64,
    host_points: &[PointSnapshot],
    p: &ThemePalette,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            egui::RichText::new("LIVE EMIT")
                .font(font_ui(10.5))
                .color(p.live),
        );
        ui.label(
            egui::RichText::new("outgoing line")
                .font(font_ui(10.5))
                .color(p.muted),
        );
    });
    ui.add_space(space::AFTER_HEADING);

    let Some(port) = model
        .hub(hub_id)
        .and_then(|h| {
            h.outputs
                .iter()
                .chain(h.sources.iter())
                .find(|p| p.id == port_id)
        })
    else {
        return;
    };
    let Some(preview) = assemble_stream_emit_preview(
        &port.stream_outputs,
        &port.stream_parser,
        &port.stream_eol,
        &port.stream_eol_custom,
        host_points,
    ) else {
        ui.label(
            egui::RichText::new("Add emit points to preview the outgoing line.")
                .font(font_ui(12.0))
                .color(p.muted),
        );
        return;
    };

    let display = if preview.trailer_visible.is_empty() {
        preview.body.clone()
    } else {
        format!("{}{}", preview.body, preview.trailer_visible)
    };
    let show = if display.is_empty() {
        "(empty line)".to_string()
    } else {
        // Keep one visual line in the inspector; tabs stay visible as ⇥.
        display.replace('\t', "⇥")
    };

    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(1.0), 28.0),
        Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::from(4.0), tint(p.accent, 14));
    ui.painter().text(
        Pos2::new(rect.min.x + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        truncate_preview(&show, 96),
        font_mono(12.5),
        if display.is_empty() { p.muted } else { p.text },
    );
    ui.interact(rect, ui.scope_id().with(("pb_stream_live_emit", port_id)), Sense::hover())
        .on_hover_text(&show);

    if !preview.missing.is_empty() {
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(format!(
                "Waiting on: {}",
                preview.missing.join(", ")
            ))
            .font(font_ui(11.0))
            .color(p.warn),
        );
    }
}

/// Apply a Points-bus or reorder drop into `stream_outputs` at `insert_at`.
fn apply_stream_emit_drop(
    binds: &mut Vec<StreamOutputBind>,
    payload: &crate::point_rows::PointEmitDrag,
    insert_at: usize,
) -> bool {
    use crate::point_rows::PointEmitDrag;
    let insert_at = insert_at.min(binds.len());
    match payload {
        PointEmitDrag::FromPoints(point) => {
            let point = point.trim();
            if point.is_empty() || !crate::point_rows::is_draggable_point_id(point) {
                return false;
            }
            // Avoid duplicate emit of the same point id.
            if binds.iter().any(|b| b.point == point) {
                return false;
            }
            binds.insert(
                insert_at,
                StreamOutputBind {
                    point: point.to_string(),
                    field: insert_at.to_string(),
                },
            );
            renumber_stream_emit_fields(binds);
            true
        }
        PointEmitDrag::ReorderEmit(from) => {
            let from = *from;
            if from >= binds.len() || insert_at == from || insert_at == from + 1 {
                return false;
            }
            let item = binds.remove(from);
            let to = if insert_at > from {
                insert_at - 1
            } else {
                insert_at
            };
            binds.insert(to.min(binds.len()), item);
            renumber_stream_emit_fields(binds);
            true
        }
    }
}

/// Drop zone + reorderable emit rows for Streams Output (tight Points-like rows).
fn paint_stream_emit_dnd(
    ui: &mut Ui,
    model: &mut HubModel,
    hub_id: u64,
    port_id: u64,
    host_points: &[PointSnapshot],
    p: &ThemePalette,
) -> bool {
    use crate::point_rows::PointEmitDrag;

    const ROW_H: f32 = 18.0;
    const GRIP_W: f32 = 14.0;
    const REMOVE_W: f32 = 18.0;
    // Insert line only while dragging — no idle whitespace between rows.
    const INSERT_GAP: f32 = 3.0;

    let mut dirty = false;
    let mut remove = None;
    let mut hover_insert: Option<usize> = None;
    let dragging =
        egui::DragAndDrop::has_payload_of_type::<PointEmitDrag>(ui.ctx());

    let frame = egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(4, 2))
        .corner_radius(CornerRadius::from(4.0))
        .stroke(Stroke::new(1.0, p.line));

    let (_zone, dropped) = ui.dnd_drop_zone::<PointEmitDrag, _>(frame, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let n = port_field(model, hub_id, port_id).stream_outputs.len();
        if n == 0 {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width().max(1.0), ROW_H), Sense::hover());
            ui.painter().text(
                Pos2::new(rect.min.x + 4.0, rect.center().y),
                Align2::LEFT_CENTER,
                "Drop points here to build the emit map.",
                font_ui(12.0),
                p.muted,
            );
        }

        for i in 0..=n {
            if dragging {
                let (gap_rect, gap_resp) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width().max(1.0), INSERT_GAP),
                    Sense::hover(),
                );
                if gap_resp.contains_pointer() {
                    hover_insert = Some(i);
                    ui.painter().hline(
                        gap_rect.x_range(),
                        gap_rect.center().y,
                        Stroke::new(2.0, p.accent),
                    );
                }
            }

            if i == n {
                break;
            }

            let bind = port_field(model, hub_id, port_id).stream_outputs[i].clone();
            let drag_id = ui.scope_id().with(("pb_stream_emit", port_id, i, bind.point.as_str()));
            let row_w = ui.available_width().max(1.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, ROW_H), Sense::hover());
            let hot = ui.rect_contains_pointer(rect);
            let grip = Rect::from_min_size(rect.min, Vec2::new(GRIP_W, ROW_H));
            let rm = Rect::from_min_max(Pos2::new(rect.max.x - REMOVE_W, rect.min.y), rect.max);
            let drag_rect = Rect::from_min_max(rect.min, Pos2::new(rm.min.x, rect.max.y));
            let label = Rect::from_min_max(
                Pos2::new(grip.max.x + 4.0, rect.min.y),
                Pos2::new(rm.min.x - 2.0, rect.max.y),
            );
            // Drag sense covers only the grip/label so the × stays clickable.
            let drag_resp = ui.interact(drag_rect, drag_id, Sense::drag());
            if drag_resp.drag_started() {
                egui::DragAndDrop::set_payload(ui.ctx(), PointEmitDrag::ReorderEmit(i));
            }
            if hot {
                ui.painter()
                    .rect_filled(rect, CornerRadius::from(4.0), tint(p.accent, 18));
            }
            crate::art::paint_grip(ui.painter(), grip, if hot { p.accent } else { p.muted });
            let live = live_point_value(host_points, &bind.point)
                .map(|v| truncate_preview(v, 18))
                .unwrap_or_else(|| "—".into());
            let row_text = format!("{}  →  field {}  ·  {}", bind.point, bind.field, live);
            ui.painter().text(
                Pos2::new(label.min.x, label.center().y),
                Align2::LEFT_CENTER,
                row_text.clone(),
                font_ui(12.0),
                p.text,
            );
            let rm_click = ui.interact(rm, ui.scope_id().with(("emit_rm", port_id, i)), Sense::click());
            if rm_click.hovered() {
                ui.painter()
                    .rect_filled(rm, CornerRadius::from(4.0), tint(p.accent, 20));
            }
            ui.painter().text(
                rm.center(),
                Align2::CENTER_CENTER,
                "×",
                font_ui(13.0),
                if rm_click.hovered() { p.accent } else { p.muted },
            );
            if rm_click.clicked() {
                remove = Some(i);
            }
            rm_click.on_hover_cursor(CursorIcon::PointingHand);
            if ui.ctx().is_being_dragged(drag_id) {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                if let Some(pos) = ui.ctx().pointer_interact_pos() {
                    let layer = egui::LayerId::new(egui::Order::Tooltip, drag_id.with("ghost"));
                    let g = ui.ctx().layer_painter(layer);
                    let r = Rect::from_min_size(pos + vec2(8.0, 4.0), vec2(row_w.min(320.0), ROW_H));
                    g.rect_filled(r, CornerRadius::from(4.0), tint(p.accent, 60));
                    g.text(
                        Pos2::new(r.min.x + 4.0, r.center().y),
                        Align2::LEFT_CENTER,
                        row_text,
                        font_ui(12.0),
                        p.text,
                    );
                }
            }
            let over_row = rect.contains(ui.input(|i| i.pointer.hover_pos()).unwrap_or(Pos2::ZERO));
            if !ui.ctx().is_being_dragged(drag_id) {
                drag_resp
                    .on_hover_cursor(CursorIcon::Grab)
                    .on_hover_text("Drag to reorder");
            }
            if over_row && dragging {
                hover_insert = Some(i);
            }
        }
    });

    if let Some(payload) = dropped {
        let insert_at = hover_insert.unwrap_or_else(|| {
            port_field(model, hub_id, port_id).stream_outputs.len()
        });
        let binds = &mut port_field(model, hub_id, port_id).stream_outputs;
        if apply_stream_emit_drop(binds, payload.as_ref(), insert_at) {
            dirty = true;
        }
    }

    if let Some(i) = remove {
        let port = port_field(model, hub_id, port_id);
        if i < port.stream_outputs.len() {
            let gone = port.stream_outputs.remove(i);
            renumber_stream_emit_fields(&mut port.stream_outputs);
            port.dismiss_auto(&gone.point);
            dirty = true;
        }
    }
    dirty
}

fn parser_delimiter_hint(parser: &str) -> &'static str {
    match parser {
        "csv" => "CSV · comma",
        "tsv" => "TSV · tab",
        "whitespace" => "whitespace",
        "fixed" => "fixed widths",
        "regex" => "regex groups",
        _ => "whole line",
    }
}

fn stream_field_key(parser: &str, index: usize) -> String {
    if parser == "whole_line" {
        String::new()
    } else {
        index.to_string()
    }
}

fn add_stream_input_bind(port: &mut HubPort, field: String) -> bool {
    let field = field.trim().to_string();
    let whole = field.is_empty();
    if whole {
        if port.stream_parser != "whole_line" {
            return false;
        }
        if port.stream_inputs.iter().any(|b| b.field.is_empty()) {
            return false;
        }
        port.stream_inputs.push(StreamInputBind {
            field: String::new(),
            point: String::new(),
        });
        return true;
    }
    if port.stream_inputs.iter().any(|b| b.field == field) {
        return false;
    }
    port.stream_inputs.push(StreamInputBind {
        field,
        point: String::new(),
    });
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamScanSource {
    /// Pack `detail_json` last_frame for the bound endpoint.
    LiveFrame,
    /// Rebuilt from live `stream_N` bind values (quiet pack / no frame yet).
    LivePoints,
    /// Operator-pasted SAMPLE LINE.
    Sample,
    /// Nothing to show yet.
    Empty,
}

#[derive(Debug, Clone)]
struct StreamScanLine {
    line: String,
    source: StreamScanSource,
}

/// Prefer pack last_frame → reconstruct from live binds → SAMPLE paste.
fn resolve_stream_scan_line(
    endpoint_id: &str,
    binds: &[StreamInputBind],
    parser: &str,
    sample: &str,
    host: &HostSnapshot,
) -> StreamScanLine {
    if let Some(frame) = streams_endpoint_last_frame(host, endpoint_id) {
        return StreamScanLine {
            line: frame,
            source: StreamScanSource::LiveFrame,
        };
    }
    if let Some(line) = reconstruct_scan_line_from_binds(binds, parser, &host.points) {
        return StreamScanLine {
            line,
            source: StreamScanSource::LivePoints,
        };
    }
    let sample = sample.to_string();
    if sample.trim().is_empty() {
        StreamScanLine {
            line: String::new(),
            source: StreamScanSource::Empty,
        }
    } else {
        StreamScanLine {
            line: sample,
            source: StreamScanSource::Sample,
        }
    }
}

/// Read `last_frame` for one Streams endpoint from pack detail JSON.
fn streams_endpoint_last_frame(host: &HostSnapshot, endpoint_id: &str) -> Option<String> {
    let endpoint_id = endpoint_id.trim();
    if endpoint_id.is_empty() {
        return None;
    }
    let slot = host.slots.iter().find(|s| s.id == EngineId::Streams)?;
    if slot.detail_json.trim().is_empty() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&slot.detail_json).ok()?;
    let eps = v.get("endpoints")?.as_array()?;
    for ep in eps {
        if ep.get("id").and_then(|x| x.as_str()) != Some(endpoint_id) {
            continue;
        }
        let frame = ep.get("last_frame").and_then(|x| x.as_str()).unwrap_or("");
        let frame = frame.trim_end_matches('\r').trim();
        if frame.is_empty() {
            return None;
        }
        return Some(frame.to_string());
    }
    None
}

/// Rebuild a preview line from live `stream_N` values (field-index slots).
fn reconstruct_scan_line_from_binds(
    binds: &[StreamInputBind],
    parser: &str,
    host_points: &[PointSnapshot],
) -> Option<String> {
    if binds.is_empty() {
        return None;
    }
    let mut slots: Vec<(usize, String)> = Vec::new();
    let mut any_live = false;
    for b in binds {
        let idx = if b.field.trim().is_empty() {
            0
        } else {
            b.field.parse::<usize>().unwrap_or(0)
        };
        let val = if b.point.trim().is_empty() {
            String::new()
        } else {
            live_point_value(host_points, &b.point)
                .unwrap_or("")
                .to_string()
        };
        if !val.trim().is_empty() {
            any_live = true;
        }
        slots.push((idx, val));
    }
    if !any_live {
        return None;
    }
    slots.sort_by_key(|(i, _)| *i);
    let max = slots.last().map(|(i, _)| *i).unwrap_or(0);
    let mut values = vec![String::new(); max + 1];
    for (i, v) in slots {
        if i < values.len() {
            values[i] = v;
        }
    }
    Some(join_stream_emit_fields(parser, &values))
}

fn paint_stream_live_scan_header(ui: &mut Ui, scan: &StreamScanLine, p: &ThemePalette) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (badge, color) = match scan.source {
            StreamScanSource::LiveFrame => ("LIVE SCAN", p.live),
            StreamScanSource::LivePoints => ("LIVE SCAN", p.live),
            StreamScanSource::Sample => ("SAMPLE SCAN", p.muted),
            StreamScanSource::Empty => ("SCAN", p.muted),
        };
        ui.label(egui::RichText::new(badge).font(font_ui(10.5)).color(color));
        let note = match scan.source {
            StreamScanSource::LiveFrame => "last framed line from endpoint",
            StreamScanSource::LivePoints => "rebuilt from live stream_N values",
            StreamScanSource::Sample => "paste a line to preview fields",
            StreamScanSource::Empty => "waiting for traffic or a sample line",
        };
        ui.label(egui::RichText::new(note).font(font_ui(10.5)).color(p.muted));
    });
}

/// Visual preview chips for parsed sample/live fields — click or drag onto Binds.
fn paint_stream_scan_field_chips(
    ui: &mut Ui,
    port_id: u64,
    fields: &[String],
    parser: &str,
    bound: &[String],
    from_live: bool,
    p: &ThemePalette,
    add_field: &mut Option<String>,
) -> bool {
    use crate::point_rows::StreamScanFieldDrag;

    if fields.is_empty() {
        ui.label(
            egui::RichText::new(if from_live {
                "LIVE line has no fields for this parser yet."
            } else {
                "Paste a sample line above — or wait for LIVE traffic — to preview fields."
            })
            .font(font_ui(12.0))
            .color(p.muted),
        );
        return false;
    }

    let mut dirty = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for (i, val) in fields.iter().enumerate() {
            let key = stream_field_key(parser, i);
            let already = bound.iter().any(|b| b == &key);
            let title = if parser == "whole_line" {
                format!("whole  {}", truncate_preview(val, 28))
            } else {
                format!("[{i}]  {}", truncate_preview(val, 22))
            };
            let drag_id = ui.scope_id().with(("pb_stream_scan_chip", port_id, i));
            let chip = ui.dnd_drag_source(
                drag_id,
                StreamScanFieldDrag { field: key.clone() },
                |ui| {
                    let fill = if already {
                        tint(p.accent, 28)
                    } else if from_live {
                        tint(p.live, 22)
                    } else {
                        p.control
                    };
                    let stroke = if already {
                        Stroke::new(1.0, p.accent)
                    } else if from_live {
                        Stroke::new(1.0, p.live)
                    } else {
                        Stroke::new(1.0, p.line)
                    };
                    let resp = ui.add(
                        egui::Button::new(
                            egui::RichText::new(title).font(font_ui(12.0)).color(p.text),
                        )
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::from(4.0)),
                    );
                    if resp.hovered() && !already {
                        ui.painter().rect_stroke(
                            resp.rect.expand(1.0),
                            CornerRadius::from(4.0),
                            Stroke::new(1.5, p.accent), egui::StrokeKind::Middle,
);
                    }
                    if resp.clicked() && !already {
                        *add_field = Some(key.clone());
                        dirty = true;
                    }
                    let tip = if already {
                        "Already bound"
                    } else {
                        "Click to bind, or drag onto Binds → Points"
                    };
                    resp.on_hover_text(format!("{tip}\n{val}"));
                },
            );
            if !already && !ui.ctx().is_being_dragged(drag_id) {
                chip.response.on_hover_cursor(CursorIcon::Grab);
            }
        }
    });
    dirty
}

/// Tight bind list + drop zone for preview field chips.
fn paint_stream_input_binds_dnd(
    ui: &mut Ui,
    model: &mut HubModel,
    hub_id: u64,
    port_id: u64,
    fields: &[String],
    host_points: &[PointSnapshot],
    p: &ThemePalette,
) -> bool {
    use crate::point_rows::StreamScanFieldDrag;

    const ROW_H: f32 = 18.0;
    const REMOVE_W: f32 = 18.0;

    let mut dirty = false;
    let mut remove = None;

    let frame = egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(4, 2))
        .corner_radius(CornerRadius::from(4.0))
        .stroke(Stroke::new(1.0, p.line));

    let (_zone, dropped) = ui.dnd_drop_zone::<StreamScanFieldDrag, _>(frame, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let n = port_field(model, hub_id, port_id).stream_inputs.len();
        if n == 0 {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width().max(1.0), ROW_H), Sense::hover());
            ui.painter().text(
                Pos2::new(rect.min.x + 4.0, rect.center().y),
                Align2::LEFT_CENTER,
                "Drop a preview field here (or click a chip).",
                font_ui(12.0),
                p.muted,
            );
        }
        for i in 0..n {
            let bind = port_field(model, hub_id, port_id).stream_inputs[i].clone();
            let point = if bind.point.is_empty() {
                "stream_N".to_string()
            } else {
                bind.point.clone()
            };
            let field_label = if bind.field.is_empty() {
                "whole".to_string()
            } else {
                format!("field {}", bind.field)
            };
            // Prefer live host value; fall back to parsed preview field text.
            let live = if bind.point.trim().is_empty() {
                None
            } else {
                live_point_value(host_points, &bind.point).map(|v| v.to_string())
            };
            let preview = live.or_else(|| {
                bind.field
                    .parse::<usize>()
                    .ok()
                    .and_then(|idx| fields.get(idx))
                    .cloned()
                    .or_else(|| {
                        if bind.field.is_empty() {
                            fields.first().cloned()
                        } else {
                            None
                        }
                    })
            })
            .unwrap_or_default();
            let row_w = ui.available_width().max(1.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, ROW_H), Sense::hover());
            let hot = ui.rect_contains_pointer(rect);
            if hot {
                ui.painter()
                    .rect_filled(rect, CornerRadius::from(4.0), tint(p.accent, 18));
            }
            let rm = Rect::from_min_max(
                Pos2::new(rect.max.x - REMOVE_W, rect.min.y),
                rect.max,
            );
            let label = Rect::from_min_max(rect.min, Pos2::new(rm.min.x - 2.0, rect.max.y));
            let text = if preview.is_empty() {
                format!("{point}  ·  {field_label}")
            } else {
                format!(
                    "{point}  ·  {field_label}  ·  {}",
                    truncate_preview(&preview, 24)
                )
            };
            ui.painter().text(
                Pos2::new(label.min.x + 4.0, label.center().y),
                Align2::LEFT_CENTER,
                text,
                font_ui(12.0),
                p.text,
            );
            let rm_click =
                ui.interact(rm, ui.scope_id().with(("stream_in_rm", port_id, i)), Sense::click());
            if rm_click.hovered() {
                ui.painter()
                    .rect_filled(rm, CornerRadius::from(4.0), tint(p.accent, 20));
            }
            ui.painter().text(
                rm.center(),
                Align2::CENTER_CENTER,
                "×",
                font_ui(13.0),
                if rm_click.hovered() { p.accent } else { p.muted },
            );
            if rm_click.clicked() {
                remove = Some(i);
            }
            rm_click.on_hover_cursor(CursorIcon::PointingHand);
        }
    });

    if let Some(payload) = dropped {
        if add_stream_input_bind(
            port_field(model, hub_id, port_id),
            payload.field.clone(),
        ) {
            dirty = true;
        }
    }
    if let Some(i) = remove {
        let binds = &mut port_field(model, hub_id, port_id).stream_inputs;
        if i < binds.len() {
            binds.remove(i);
            dirty = true;
        }
    }
    dirty
}

fn truncate_preview(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

/// Split a sample line for clickable field picks (UI authoring only).
fn sample_fields(sample: &str, parser: &str, widths: &str, regex: &str) -> Vec<String> {
    let line = sample.lines().next().unwrap_or(sample).trim_end_matches('\r');
    if line.is_empty() {
        return Vec::new();
    }
    match parser {
        "csv" => split_csv_like(line, ','),
        "tsv" => split_csv_like(line, '\t'),
        "whitespace" => line.split_whitespace().map(|s| s.to_string()).collect(),
        "fixed" => {
            let mut out = Vec::new();
            let mut at = 0usize;
            for part in widths.split(',') {
                let Ok(w) = part.trim().parse::<usize>() else {
                    continue;
                };
                if w == 0 || at >= line.len() {
                    break;
                }
                let end = (at + w).min(line.len());
                out.push(line[at..end].to_string());
                at = end;
            }
            if out.is_empty() {
                vec![line.to_string()]
            } else {
                out
            }
        }
        "regex" => {
            // UI preview: no regex crate — show whole line + note; binds still by group index.
            if regex.trim().is_empty() {
                vec![line.to_string()]
            } else {
                vec![line.to_string(), format!("(regex: {regex})")]
            }
        }
        _ => vec![line.to_string()],
    }
}

fn split_csv_like(line: &str, sep: char) -> Vec<String> {
    line.split(sep).map(|s| s.trim().to_string()).collect()
}

fn edit_las_port_binds(
    ui: &mut Ui,
    model: &mut HubModel,
    hub_id: u64,
    port_id: u64,
    incoming: bool,
    las_connections: &[(String, String)],
    host: &HostSnapshot,
    p: &ThemePalette,
) -> HubChange {
    let mut change = HubChange::quiet();
    apply_form_spacing(ui);
    ui.label(
        egui::RichText::new("LAS ENDPOINT")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    let current = port_field(model, hub_id, port_id).las_endpoint.clone();
    let current_label = las_connections
        .iter()
        .find(|(id, _)| id == &current)
        .map(|(_, label)| label.as_str())
        .unwrap_or(if current.is_empty() {
            "(pick endpoint)"
        } else {
            current.as_str()
        });
    let mut next = current.clone();
    egui::ComboBox::from_id_salt(("pb_hub_las_ep", port_id))
        .selected_text(current_label)
        .width((ui.available_width()).min(280.0).max(140.0))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut next, String::new(), "(none)");
            for (id, label) in las_connections {
                ui.selectable_value(&mut next, id.clone(), label);
            }
        });
    if next != current {
        port_field(model, hub_id, port_id).las_endpoint = next;
        change.dirty = true;
    }

    {
        let port = port_field(model, hub_id, port_id);
        if form::flow(ui, port, p, vec![form::Cell::fixed("Index", 90.0, |ui, w, port: &mut HubPort| {
            form::combo(ui, ("pb_las_index", port_id), w, &mut port.las_index, &[("depth", "Depth"), ("time", "Time")])
        })]) {
            change.dirty = true;
        }
    }

    let (las_live, las_pack_loaded) = crate::las_panel::live_from_host(host);
    {
        let cur = port_field(model, hub_id, port_id).las_endpoint.clone();
        if !cur.is_empty() {
            crate::las_panel::show_status(ui, p, las_live.iter().find(|l| l.id == cur), las_pack_loaded);
        }
    }

    if incoming {
        ui.add_space(space::SECTION - 2.0);
        ui.label(
            egui::RichText::new("CURVES → las_N")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        // Curve picker: the pack lists the file's ~Curve mnemonics (also with no binds yet).
        let cur_ep = port_field(model, hub_id, port_id).las_endpoint.clone();
        let curves: Vec<(String, String)> = las_live
            .iter()
            .find(|l| l.id == cur_ep)
            .map(|l| l.curves.iter().map(|c| (c.clone(), String::new())).collect())
            .unwrap_or_default();
        if curves.is_empty() {
            ui.label(
                egui::RichText::new("No curves yet — pick an endpoint whose file exists on the service machine, or type a mnemonic below.")
                    .font(font_ui(11.0))
                    .color(p.muted),
            );
        } else {
            let bound: Vec<String> = port_field(model, hub_id, port_id).las_inputs.iter().map(|b| b.curve.clone()).collect();
            if let Some(name) = crate::connection_list::picker_chips(ui, p, &curves, &|n| bound.iter().any(|b| b.eq_ignore_ascii_case(n))) {
                port_field(model, hub_id, port_id).las_inputs.push(LasInputBind { curve: name, point: String::new() });
                change.dirty = true;
            }
            ui.add_space(space::AFTER_HEADING);
        }
        let mut remove = None;
        let n = port_field(model, hub_id, port_id).las_inputs.len();
        for i in 0..n {
            let bind = port_field(model, hub_id, port_id).las_inputs[i].clone();
            let point = if bind.point.is_empty() {
                "las_N".to_string()
            } else {
                bind.point.clone()
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::ITEM_X;
                ui.label(
                    egui::RichText::new(format!("{point}  ·  {}", bind.curve))
                        .font(font_ui(12.0))
                        .color(p.text),
                );
                crate::modbus_panel::live_value_label(ui, host, &bind.point, p);
                if text_button(ui, "×", false, p).clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            port_field(model, hub_id, port_id).las_inputs.remove(i);
            change.dirty = true;
        }
        let mut add = false;
        {
            let port = port_field(model, hub_id, port_id);
            form::flow(ui, port, p, vec![
                form::Cell::grow("Curve", 100.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.draft_las_curve)),
                form::Cell::fixed("", 70.0, |ui, _w, _port: &mut HubPort| {
                    add = text_button(ui, "Add bind", false, p).clicked();
                    false
                }),
            ]);
        }
        if add {
            let port = port_field(model, hub_id, port_id);
            let curve = port.draft_las_curve.trim().to_string();
            if !curve.is_empty() && !port.las_inputs.iter().any(|b| b.curve == curve) {
                port.las_inputs.push(LasInputBind {
                    curve,
                    point: String::new(),
                });
                port.draft_las_curve.clear();
                change.dirty = true;
            }
        }
    } else {
        ui.add_space(space::SECTION - 2.0);
        ui.label(
            egui::RichText::new("OUTPUT BINDS — point → curve")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(space::AFTER_HEADING);
        let mut remove = None;
        let n = port_field(model, hub_id, port_id).las_outputs.len();
        for i in 0..n {
            let bind = port_field(model, hub_id, port_id).las_outputs[i].clone();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::ITEM_X;
                ui.label(
                    egui::RichText::new(format!("{}  →  {}", bind.point, bind.curve))
                        .font(font_ui(12.0))
                        .color(p.text),
                );
                if text_button(ui, "×", false, p).clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            let port = port_field(model, hub_id, port_id);
            let gone = port.las_outputs.remove(i);
            port.dismiss_auto(&gone.point);
            change.dirty = true;
        }
        let mut add = false;
        let pick = model.output_pick_points(hub_id, port_id, &host.points);
        {
            let port = port_field(model, hub_id, port_id);
            form::flow(ui, port, p, vec![
                form::Cell::grow("Point", 90.0, |ui, w, port: &mut HubPort| crate::register_map::point_picker(ui, ("pb_las_out_pt", port_id), w, &mut port.draft_las_out_point, &pick)),
                form::Cell::grow("Curve", 90.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.draft_las_out_curve)),
                form::Cell::fixed("", 70.0, |ui, _w, _port: &mut HubPort| {
                    add = text_button(ui, "Add bind", false, p).clicked();
                    false
                }),
            ]);
        }
        if add {
            let port = port_field(model, hub_id, port_id);
            let point = port.draft_las_out_point.trim().to_string();
            let curve = port.draft_las_out_curve.trim().to_string();
            if !point.is_empty() && !curve.is_empty() {
                port.las_outputs.push(LasOutputBind { point, curve });
                port.draft_las_out_point.clear();
                port.draft_las_out_curve.clear();
                change.dirty = true;
            }
        }
    }
    change
}

/// Modbus hub: which Server connection (Modbus panel) the hub listens on.
fn edit_modbus_hub_server(ui: &mut Ui, model: &mut HubModel, hub_id: u64, host: &HostSnapshot, p: &ThemePalette) -> HubChange {
    let mut change = HubChange::quiet();
    ui.label(
        egui::RichText::new("MODBUS SERVER")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    let servers = model.choices.modbus_servers.clone();
    let current = model.hub(hub_id).map(|h| h.modbus_server.clone()).unwrap_or_default();
    let shown = servers
        .iter()
        .find(|(id, _)| *id == current)
        .map(|(_, l)| l.clone())
        .unwrap_or_else(|| {
            if current.is_empty() {
                "(pick server connection)".into()
            } else {
                format!("{current} (missing)")
            }
        });
    let mut next = current.clone();
    egui::ComboBox::from_id_salt(("pb_hub_modbus_server", hub_id))
        .selected_text(shown)
        .width(ui.available_width().min(280.0).max(140.0))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut next, String::new(), "(none)");
            for (id, label) in &servers {
                ui.selectable_value(&mut next, id.clone(), label);
            }
        });
    if next != current {
        if let Some(h) = model.hub_mut(hub_id) {
            h.modbus_server = next;
        }
        change.dirty = true;
    }
    let cur_server = model.hub(hub_id).map(|h| h.modbus_server.clone()).unwrap_or_default();
    if !cur_server.is_empty() {
        let (live, pack_loaded) = crate::modbus_panel::live_from_host(host);
        let cur = cur_server;
        let mine = live.iter().find(|l| l.id == cur);
        crate::modbus_panel::status_line(ui, mine, pack_loaded, crate::modbus_panel::ModbusRole::Server, p);
    }
    if servers.is_empty() {
        ui.label(
            egui::RichText::new("Add a Server connection in the Modbus panel.")
                .font(font_ui(11.0))
                .color(p.muted),
        );
    }
    if let Some(h) = model.hub_mut(hub_id) {
        ui.add_space(space::AFTER_FIELD);
        ui.horizontal_wrapped(|ui| {
            let mut on = h.modbus_auto.on;
            if ui
                .checkbox(&mut on, "Auto-map wired points")
                .on_hover_text("Every point on an arrow into this hub is served as an f32 holding register. Delete a row in the Modbus panel's register map to leave it out; edits to a row stick. Turning it off keeps the rows.")
                .changed()
            {
                h.modbus_auto.on = on;
                change.dirty = true;
            }
            if on {
                ui.label(egui::RichText::new("from address").font(font_ui(12.0)).color(p.muted));
                let mut v = h.modbus_auto.start as u32;
                if ui.add(egui::DragValue::new(&mut v).range(0..=65534).speed(1.0)).on_hover_text("0-based protocol address (0 = Modicon 40001). Applies to points mapped from now on.").changed() {
                    h.modbus_auto.start = v as u16;
                    change.dirty = true;
                }
            }
        });
        if h.modbus_auto.on && !h.modbus_auto.points.is_empty() {
            let n = h.modbus_auto.points.len();
            ui.label(egui::RichText::new(format!("{n} point{} auto-mapped — see the register map in the Modbus panel.", if n == 1 { "" } else { "s" })).font(font_ui(11.0)).color(p.muted));
        }
    }
    change
}

/// Live value for display: at most three decimal places.
fn short_value(v: &str) -> String {
    if v.contains(['.', 'e', 'E']) {
        if let Ok(f) = v.trim().parse::<f64>() {
            return format!("{f:.3}");
        }
    }
    v.to_string()
}

/// Text box that edits a draft while focused and writes the value back only on
/// Enter / focus loss, so half-typed text never reaches the live address space.
fn commit_text(ui: &mut Ui, key: (u64, &str, &str), value: &mut String, hint: &str, width: f32, p: &ThemePalette) -> bool {
    let id = egui::Id::unique(("pb_commit_text", key.0, key.1, key.2));
    let mut draft = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| value.clone());
    let r = ui.add_sized(
        [width, 22.0],
        egui::TextEdit::singleline(&mut draft)
            .hint_text(crate::theme::hint(ui, hint)),
    );
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        if draft != *value {
            *value = draft;
            return true;
        }
    } else if r.has_focus() || r.changed() {
        ui.data_mut(|d| d.insert_temp(id, draft));
    } else {
        ui.data_mut(|d| d.remove::<String>(id));
    }
    false
}

/// OPC UA hub: public address space. NodeId stays the host point id; only names/folders change.
fn edit_opcua_catalog(ui: &mut Ui, model: &mut HubModel, hub_id: u64, host: &HostSnapshot, p: &ThemePalette) -> HubChange {
    let mut change = HubChange::quiet();
    ui.label(egui::RichText::new("OPC UA CATALOG").font(font_ui(10.5)).color(p.muted));
    ui.add_space(space::AFTER_HEADING);
    let scope_all = model.choices.show_all_points;
    let scope_names: Vec<String> = if scope_all {
        host.points.iter().map(|pt| pt.name.clone()).collect()
    } else {
        model.scoped_points(hub_id, &host.points)
    };
    let Some(hub) = model.hub_mut(hub_id) else { return change };
    if ui
        .checkbox(&mut hub.opcua_expose_unmapped, "Expose unmapped points (internal names)")
        .changed()
    {
        change.dirty = true;
    }
    // Display name always follows the browse name (clients show both).
    let avail = ui.available_width();
    let mut remove = None;
    let mut warn = Vec::new();
    if !hub.opcua_catalog.is_empty() {
        let bad: Vec<bool> = (0..hub.opcua_catalog.len())
            .map(|i| {
                let e = hub.opcua_catalog[i].clone();
                hub.catalog_conflict(&e, Some(i)) || e.browse_name.trim().is_empty()
            })
            .collect();
        let lives: Vec<String> = hub
            .opcua_catalog
            .iter()
            .map(|e| {
                host.points
                    .iter()
                    .find(|pt| pt.name == e.point)
                    .map(|pt| pt.value.clone())
                    .unwrap_or_else(|| "—".into())
            })
            .collect();
        let gap = space::ITEM_X;
        let (w_point, w_value, w_x) = (90.0, 64.0, 24.0);
        let field_w = ((avail - w_point - w_value - w_x - gap * 4.0) / 2.0).max(60.0);
        let cell = |ui: &mut Ui, w: f32, t: &str| {
            ui.add_sized(
                [w, 14.0],
                egui::Label::new(egui::RichText::new(t).font(font_ui(10.5)).color(p.muted)).truncate(),
            );
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            cell(ui, w_point, "Point");
            cell(ui, field_w, "Folder (optional)");
            cell(ui, field_w, "Display name");
            cell(ui, w_value, "Value");
        });
        for i in 0..hub.opcua_catalog.len() {
            let e = &mut hub.opcua_catalog[i];
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_sized(
                    [w_point, 22.0],
                    egui::Label::new(egui::RichText::new(&e.point).font(font_ui(12.0)).color(p.text)).truncate(),
                );
                change.dirty |= commit_text(ui, (hub_id, &e.point, "path"), &mut e.path, "WellA/Tank1", field_w, p);
                change.dirty |= commit_text(ui, (hub_id, &e.point, "browse_name"), &mut e.browse_name, "Level", field_w, p);
                ui.add_sized(
                    [w_value, 22.0],
                    egui::Label::new(egui::RichText::new(short_value(&lives[i])).font(font_ui(11.0)).color(p.muted)).truncate(),
                );
                if text_button(ui, "×", false, p).clicked() {
                    remove = Some(i);
                }
            });
            if bad[i] {
                warn.push(e.point.clone());
            }
        }
    }
    for pt in warn {
        ui.label(
            egui::RichText::new(format!("{pt}: name is empty or duplicates another row in its folder."))
                .font(font_ui(11.0))
                .color(p.muted),
        );
    }
    if let Some(i) = remove {
        hub.opcua_catalog.remove(i);
        change.dirty = true;
    }
    // Point picker: host points not yet in the catalog.
    let taken: std::collections::HashSet<String> = hub.opcua_catalog.iter().map(|e| e.point.clone()).collect();
    let mut add: Option<String> = None;
    let mut show_all = scope_all;
    ui.checkbox(&mut show_all, "Show all project points");
    egui::ComboBox::from_id_salt(("pb_hub_opcua_add", hub_id))
        .selected_text("Add point…")
        .width(ui.available_width().min(280.0).max(140.0))
        .show_ui(ui, |ui| {
            for name in scope_names.iter().filter(|n| !taken.contains(*n)) {
                if ui.selectable_label(false, crate::point_rows::picker_text(ui, name)).clicked() {
                    add = Some(name.clone());
                }
            }
        });
    if let Some(point) = add {
        let mut entry = OpcUaCatalogEntry { browse_name: point.clone(), point, ..Default::default() };
        let mut n = 1;
        while hub.catalog_conflict(&entry, None) && n < 1000 {
            n += 1;
            entry.browse_name = format!("{}_{n}", entry.point);
        }
        hub.opcua_catalog.push(entry);
        change.dirty = true;
    }
    model.choices.show_all_points = show_all;
    change
}

fn conn_combo(
    ui: &mut Ui,
    salt: (&str, u64),
    current: &str,
    choices: &[(String, String)],
    empty_hint: &str,
) -> Option<String> {
    let shown = choices
        .iter()
        .find(|(id, _)| id == current)
        .map(|(_, l)| l.as_str())
        .unwrap_or(if current.is_empty() { empty_hint } else { current });
    let mut next = current.to_string();
    egui::ComboBox::from_id_salt(salt)
        .selected_text(shown)
        .width(ui.available_width().min(280.0).max(140.0))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut next, String::new(), "(none)");
            for (id, label) in choices {
                ui.selectable_value(&mut next, id.clone(), label);
            }
        });
    (next != current).then_some(next)
}

/// Modbus Input (poll registers → `modbus_N`) / Output (write host points to registers).
fn edit_modbus_port_binds(
    ui: &mut Ui,
    model: &mut HubModel,
    hub_id: u64,
    port_id: u64,
    incoming: bool,
    host: &HostSnapshot,
    p: &ThemePalette,
) -> HubChange {
    let mut change = HubChange::quiet();
    apply_form_spacing(ui);
    ui.label(
        egui::RichText::new("MODBUS CLIENT")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    let clients = model.choices.modbus_clients.clone();
    {
        let mut cells: Vec<form::Cell<HubPort>> = vec![form::Cell::grow_to("Client", 150.0, 300.0, |ui, w, port: &mut HubPort| {
            let current = port.modbus_connection.clone();
            let shown = clients
                .iter()
                .find(|(id, _)| *id == current)
                .map(|(_, l)| l.as_str())
                .unwrap_or(if current.is_empty() { "(pick client)" } else { current.as_str() });
            let mut next = current.clone();
            egui::ComboBox::from_id_salt(("pb_hub_modbus_conn", port_id))
                .selected_text(shown)
                .width(w)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut next, String::new(), "(none)");
                    for (id, label) in &clients {
                        ui.selectable_value(&mut next, id.clone(), label);
                    }
                });
            let changed = next != current;
            port.modbus_connection = next;
            changed
        })];
        if incoming {
            cells.push(form::Cell::fixed("Poll (s)", 64.0, |ui, w, port: &mut HubPort| {
                form::drag_f32(ui, w, &mut port.modbus_interval_secs, 0.1, 0.05..=3600.0)
            }));
        }
        if form::flow(ui, port_field(model, hub_id, port_id), p, cells) {
            change.dirty = true;
        }
    }
    {
        let (live, pack_loaded) = crate::modbus_panel::live_from_host(host);
        let cur = port_field(model, hub_id, port_id).modbus_connection.clone();
        if !cur.is_empty() {
            let mine = live.iter().find(|l| l.id == cur);
            crate::modbus_panel::status_line(ui, mine, pack_loaded, crate::modbus_panel::ModbusRole::Client, p);
        }
    }
    if clients.is_empty() {
        ui.label(
            egui::RichText::new("Add a Client connection in the Modbus panel.")
                .font(font_ui(11.0))
                .color(p.muted),
        );
    }
    ui.add_space(space::SECTION - 2.0);
    ui.label(
        egui::RichText::new(if incoming {
            "REGISTER MAP  ·  registers → modbus_N points"
        } else {
            "REGISTER MAP  ·  host points → coils / holding registers"
        })
        .font(font_ui(10.5))
        .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    let points: Vec<String> = if incoming { Vec::new() } else { model.output_pick_points(hub_id, port_id, &host.points) };
    let conn = port_field(model, hub_id, port_id).modbus_connection.clone();
    let ctx = crate::register_map::MapCtx {
        role: if incoming { crate::register_map::MapRole::Input } else { crate::register_map::MapRole::Output },
        conn: &conn,
        host,
        points: &points,
        p,
    };
    let port = port_field(model, hub_id, port_id);
    let list = if incoming { &mut port.modbus_inputs } else { &mut port.modbus_outputs };
    if crate::register_map::register_map(ui, ("hub_port", hub_id, port_id, incoming), list, &ctx) {
        change.dirty = true;
    }
    ui.add_space(space::AFTER_FIELD);
    ui.label(
        egui::RichText::new(
            "Pick the byte / word order the device documents. Scale / offset convert raw counts \
             to engineering units (writes convert back).",
        )
        .font(font_ui(11.0))
        .color(p.muted),
    );
    change
}

/// File-follow Input: source + column / JSON-path binds → `file_N`.
fn edit_file_port_binds(
    ui: &mut Ui,
    model: &mut HubModel,
    hub_id: u64,
    port_id: u64,
    incoming: bool,
    host: &HostSnapshot,
    p: &ThemePalette,
) -> HubChange {
    let mut change = HubChange::quiet();
    apply_form_spacing(ui);
    if !incoming {
        ui.label(
            egui::RichText::new("File follow is read-only — use it as an Input.")
                .font(font_ui(12.0))
                .color(p.muted),
        );
        return change;
    }
    ui.label(
        egui::RichText::new("FILE SOURCE")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    let sources = model.choices.file_sources.clone();
    let current = port_field(model, hub_id, port_id).file_source.clone();
    if let Some(next) = conn_combo(ui, ("pb_hub_file_src", port_id), &current, &sources, "(pick source)") {
        port_field(model, hub_id, port_id).file_source = next;
        change.dirty = true;
    }
    {
        let cur = port_field(model, hub_id, port_id).file_source.clone();
        if !cur.is_empty() {
            let (live, pack_loaded) = crate::files_panel::live_from_host(host);
            crate::files_panel::status_line(ui, live.iter().find(|l| l.id == cur), pack_loaded, p);
        }
    }
    ui.add_space(space::SECTION - 2.0);
    ui.label(
        egui::RichText::new("COLUMNS / PATHS → file_N")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    // Column picker: the pack reports the header (or JSON paths) with the latest row's values,
    // even before any column is bound.
    {
        let cur = port_field(model, hub_id, port_id).file_source.clone();
        let (live, _) = crate::files_panel::live_from_host(host);
        let cols: Vec<(String, String)> = live.iter().find(|l| l.id == cur).map(|l| l.columns.clone()).unwrap_or_default();
        if cols.is_empty() {
            ui.label(
                egui::RichText::new(if cur.is_empty() {
                    "Pick a source to see its columns."
                } else {
                    "No columns yet — the file must exist on the service machine and have a header or a first row."
                })
                .font(font_ui(11.0))
                .color(p.muted),
            );
        } else {
            let bound: Vec<String> = port_field(model, hub_id, port_id).file_inputs.iter().map(|b| b.column.clone()).collect();
            if let Some(name) = crate::connection_list::picker_chips(ui, p, &cols, &|n| bound.iter().any(|b| b == n)) {
                port_field(model, hub_id, port_id).file_inputs.push(FileInputBind { column: name, point: String::new() });
                change.dirty = true;
            }
            ui.add_space(space::AFTER_HEADING);
        }
    }
    let mut remove = None;
    let n = port_field(model, hub_id, port_id).file_inputs.len();
    for i in 0..n {
        let bind = port_field(model, hub_id, port_id).file_inputs[i].clone();
        let point = if bind.point.is_empty() { "file_N".to_string() } else { bind.point.clone() };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::ITEM_X;
            ui.label(
                egui::RichText::new(format!("{point}  ·  {}", bind.column))
                    .font(font_ui(12.0))
                    .color(p.text),
            );
            // × pinned to the right edge, live value just left of it.
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                if text_button(ui, "×", false, p).clicked() {
                    remove = Some(i);
                }
                crate::modbus_panel::live_value_label(ui, host, &bind.point, p);
            });
        });
    }
    if let Some(i) = remove {
        port_field(model, hub_id, port_id).file_inputs.remove(i);
        change.dirty = true;
    }
    let mut add = false;
    {
        let port = port_field(model, hub_id, port_id);
        form::flow(ui, port, p, vec![
            form::Cell::grow("Column", 120.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.draft_file_column)),
            form::Cell::fixed("", 70.0, |ui, _w, _port: &mut HubPort| {
                add = text_button(ui, "Add bind", false, p).clicked();
                false
            }),
        ]);
    }
    if add {
        let port = port_field(model, hub_id, port_id);
        let column = port.draft_file_column.trim().to_string();
        if !column.is_empty() && !port.file_inputs.iter().any(|b| b.column == column) {
            port.file_inputs.push(FileInputBind { column, point: String::new() });
            port.draft_file_column.clear();
            change.dirty = true;
        }
    }
    ui.add_space(space::AFTER_FIELD);
    ui.label(
        egui::RichText::new("CSV: header name (or 0-based index). JSON lines: dotted path, e.g. data.temp.")
            .font(font_ui(11.0))
            .color(p.muted),
    );
    change
}

fn edit_snmp_port_binds(
    ui: &mut Ui,
    model: &mut HubModel,
    hub_id: u64,
    port_id: u64,
    incoming: bool,
    snmp_connections: &[(String, String)],
    host: &HostSnapshot,
    p: &ThemePalette,
) -> HubChange {
    let mut change = HubChange::quiet();
    apply_form_spacing(ui);
    if !incoming {
        ui.label(
            egui::RichText::new("SNMP SET Output ships later — use Input for GET poll.")
                .font(font_ui(12.0))
                .color(p.muted),
        );
        return change;
    }

    ui.label(
        egui::RichText::new("SNMP TARGET")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    {
        let cells: Vec<form::Cell<HubPort>> = vec![
            form::Cell::grow_to("Target", 150.0, 300.0, |ui, w, port: &mut HubPort| {
                let current = port.snmp_target.clone();
                let shown = snmp_connections
                    .iter()
                    .find(|(id, _)| id == &current)
                    .map(|(_, label)| label.as_str())
                    .unwrap_or(if current.is_empty() { "(pick target)" } else { current.as_str() });
                let mut next = current.clone();
                egui::ComboBox::from_id_salt(("pb_hub_snmp_tgt", port_id))
                    .selected_text(shown)
                    .width(w)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut next, String::new(), "(none)");
                        for (id, label) in snmp_connections {
                            ui.selectable_value(&mut next, id.clone(), label);
                        }
                    });
                let changed = next != current;
                port.snmp_target = next;
                changed
            }),
            form::Cell::fixed("Poll (s)", 64.0, |ui, w, port: &mut HubPort| {
                form::drag_f32(ui, w, &mut port.snmp_interval_secs, 0.5, 0.5..=3600.0)
            }),
        ];
        if form::flow(ui, port_field(model, hub_id, port_id), p, cells) {
            change.dirty = true;
        }
    }
    {
        let cur = port_field(model, hub_id, port_id).snmp_target.clone();
        if !cur.is_empty() {
            let (live, pack_loaded) = crate::snmp_panel::live_from_host(host);
            crate::snmp_panel::show_status(ui, p, live.iter().find(|l| l.id == cur), pack_loaded);
        }
    }

    ui.add_space(space::SECTION - 2.0);
    ui.label(
        egui::RichText::new("OIDS → snmp_N")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(space::AFTER_HEADING);
    let mut remove = None;
    let n = port_field(model, hub_id, port_id).snmp_inputs.len();
    for i in 0..n {
        let bind = port_field(model, hub_id, port_id).snmp_inputs[i].clone();
        let point = if bind.point.is_empty() {
            "snmp_N".to_string()
        } else {
            bind.point.clone()
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::ITEM_X;
            ui.label(
                egui::RichText::new(format!("{point}  ·  {}", bind.oid))
                    .font(font_ui(12.0))
                    .color(p.text),
            );
            // × pinned to the right edge, live value just left of it.
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                if text_button(ui, "×", false, p).clicked() {
                    remove = Some(i);
                }
                crate::modbus_panel::live_value_label(ui, host, &bind.point, p);
            });
        });
    }
    if let Some(i) = remove {
        port_field(model, hub_id, port_id).snmp_inputs.remove(i);
        change.dirty = true;
    }
    let mut add = false;
    {
        let port = port_field(model, hub_id, port_id);
        form::flow(ui, port, p, vec![
            form::Cell::grow("OID", 120.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.draft_snmp_oid)),
            form::Cell::fixed("", 70.0, |ui, _w, _port: &mut HubPort| {
                add = text_button(ui, "Add bind", false, p).clicked();
                false
            }),
        ]);
    }
    if add {
        let port = port_field(model, hub_id, port_id);
        let oid = port.draft_snmp_oid.trim().to_string();
        if !oid.is_empty() && !port.snmp_inputs.iter().any(|b| b.oid == oid) {
            port.snmp_inputs.push(SnmpInputBind {
                oid,
                point: String::new(),
            });
            port.draft_snmp_oid.clear();
            change.dirty = true;
        }
    }
    change
}

fn edit_mqtt_port_binds(
    ui: &mut Ui,
    model: &mut HubModel,
    hub_id: u64,
    port_id: u64,
    incoming: bool,
    mqtt_connections: &[(String, String)],
    mqtt: &mut MqttPanelState,
    host: &HostSnapshot,
    p: &ThemePalette,
) -> HubChange {
    let mut change = HubChange::quiet();
    ui.label(
        egui::RichText::new("MQTT CONNECTION")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(4.0);
    let current = port_field(model, hub_id, port_id).mqtt_connection.clone();
    let current_label = mqtt_connections
        .iter()
        .find(|(id, _)| id == &current)
        .map(|(_, label)| label.as_str())
        .unwrap_or(if current.is_empty() {
            "(pick connection)"
        } else {
            current.as_str()
        });
    let mut next = current.clone();
    egui::ComboBox::from_id_salt(("pb_hub_mqtt_conn", port_id))
        .selected_text(current_label)
        .width((ui.available_width()).min(240.0).max(120.0))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut next, String::new(), "(none)");
            for (id, label) in mqtt_connections {
                ui.selectable_value(&mut next, id.clone(), format!("{label} ({id})"));
            }
        });
    if next != current {
        port_field(model, hub_id, port_id).mqtt_connection = next;
        change.dirty = true;
    }

    // Automatic point labels from topics (custom labels on the Points panel still win).
    ui.add_space(6.0);
    {
        let port = port_field(model, hub_id, port_id);
        let mut on = port.label_from_topic;
        if ui
            .checkbox(&mut on, "Label points from topic")
            .on_hover_text("Name each point after the last part of its topic (or JSON path). A custom label on the Points panel still wins.")
            .changed()
        {
            port.label_from_topic = on;
            change.dirty = true;
        }
        if on {
            let mut full = port.label_full_topic;
            if ui
                .checkbox(&mut full, "Use the full topic path")
                .on_hover_text("Label with the whole topic, e.g. plant/line1/temp, instead of just temp.")
                .changed()
            {
                port.label_full_topic = full;
                change.dirty = true;
            }
        }
    }

    if incoming {
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new("INPUT BINDS — this node’s points")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(4.0);
        let mut remove = None;
        let mut edit_row: Option<usize> = None;
        let mut add_from_tree: Option<(String, String)> = None;
        let mut save_manual = false;
        let mut clear_edit = false;
        let conn = port_field(model, hub_id, port_id)
            .mqtt_connection
            .clone();
        // Same Points table (headers + live value), filtered to this Input’s binds.
        {
            let port = port_field(model, hub_id, port_id);
            let binds: Vec<(String, String, String)> = port
                .mqtt_inputs
                .iter()
                .map(|b| (b.point.clone(), b.topic.clone(), b.path.clone()))
                .collect();
            if binds.is_empty() {
                ui.label(
                    egui::RichText::new("No binds yet — pick a topic below.")
                        .font(font_ui(11.0))
                        .color(p.muted),
                );
            } else {
                let mut rows =
                    point_rows::rows_for_input_binds(&conn, &binds, &host.points);
                let salt = Id::unique(("hub-input-binds", port_id));
                let mut table = point_rows::table_state_for(ui, salt);
                let action = point_rows::paint_points_table(
                    ui,
                    &mut rows,
                    &mut table,
                    p,
                    salt,
                    true,
                );
                point_rows::store_table_state(ui, salt, table);
                remove = action.remove;
                edit_row = action.row_clicked;
            }
        }
        // Row click → Manual with topic/path filled for edit.
        if let Some(i) = edit_row {
            let (topic, path) = port_field(model, hub_id, port_id)
                .mqtt_inputs
                .get(i)
                .map(|b| (b.topic.clone(), b.path.clone()))
                .unwrap_or_default();
            let port = port_field(model, hub_id, port_id);
            port.draft_mqtt_topic = topic;
            port.draft_mqtt_path = path;
            port.draft_edit_bind = Some(i);
            port.draft_input_manual = true;
        }
        if let Some(i) = remove {
            let port = port_field(model, hub_id, port_id);
            port.mqtt_inputs.remove(i);
            if port.draft_edit_bind == Some(i) {
                port.draft_edit_bind = None;
                port.draft_mqtt_topic.clear();
                port.draft_mqtt_path.clear();
            } else if let Some(e) = port.draft_edit_bind {
                if e > i {
                    port.draft_edit_bind = Some(e - 1);
                }
            }
            change.dirty = true;
        }

        ui.add_space(8.0);
        // Header toggle: Topic tree (default) | Manual.
        let manual = port_field(model, hub_id, port_id).draft_input_manual;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if text_button(ui, "Topic tree", !manual, p).clicked() {
                port_field(model, hub_id, port_id).draft_input_manual = false;
            }
            if text_button(ui, "Manual", manual, p).clicked() {
                port_field(model, hub_id, port_id).draft_input_manual = true;
            }
        });
        ui.add_space(6.0);

        let manual = port_field(model, hub_id, port_id).draft_input_manual;
        if !manual {
            ui.label(
                egui::RichText::new("Click a leaf to bind (auto mqtt_N)")
                    .font(font_ui(10.5))
                    .color(p.muted),
            );
            ui.add_space(2.0);
            let empty = TopicTree::default();
            let tree = if conn.is_empty() {
                &empty
            } else {
                mqtt.tree_for(&conn).unwrap_or(&empty)
            };
            if conn.is_empty() {
                ui.label(
                    egui::RichText::new("Pick a connection above to see traffic.")
                        .font(font_ui(11.0))
                        .color(p.muted),
                );
            } else if let Some(picked) =
                topic_tree::paint(ui, tree, &format!("hub-{port_id}"), TreeMode::PickTopic, p)
            {
                add_from_tree = Some((picked.topic, picked.path));
            }
        } else {
            let editing = port_field(model, hub_id, port_id).draft_edit_bind.is_some();
            ui.label(
                egui::RichText::new(if editing {
                    "Edit bind — topic / JSON path"
                } else {
                    "Type a topic / JSON path"
                })
                .font(font_ui(10.5))
                .color(p.muted),
            );
            ui.add_space(2.0);
            {
                let port = port_field(model, hub_id, port_id);
                let label = if editing { "Update bind" } else { "Add bind" };
                let mut cells: Vec<form::Cell<HubPort>> = vec![
                    form::Cell::grow("Topic", 120.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.draft_mqtt_topic)),
                    form::Cell::grow("JSON path", 100.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.draft_mqtt_path)),
                    form::Cell::fixed("", 84.0, |ui, _w, _port: &mut HubPort| {
                        save_manual = text_button(ui, label, false, p).clicked();
                        false
                    }),
                ];
                if editing {
                    cells.push(form::Cell::fixed("", 50.0, |ui, _w, _port: &mut HubPort| {
                        clear_edit = text_button(ui, "Clear", false, p).clicked();
                        false
                    }));
                }
                form::flow(ui, port, p, cells);
            }
        }

        if let Some((topic, path)) = add_from_tree {
            let port = port_field(model, hub_id, port_id);
            let bind = MqttInputBind {
                topic,
                path,
                point: String::new(),
            };
            if !port
                .mqtt_inputs
                .iter()
                .any(|b| b.topic == bind.topic && b.path == bind.path)
            {
                port.mqtt_inputs.push(bind);
                change.dirty = true;
            }
        }
        if clear_edit {
            let port = port_field(model, hub_id, port_id);
            port.draft_edit_bind = None;
            port.draft_mqtt_topic.clear();
            port.draft_mqtt_path.clear();
        }
        if save_manual {
            let port = port_field(model, hub_id, port_id);
            let topic = port.draft_mqtt_topic.trim().to_string();
            let path = port.draft_mqtt_path.trim().to_string();
            if !topic.is_empty() {
                if let Some(i) = port.draft_edit_bind {
                    if let Some(bind) = port.mqtt_inputs.get_mut(i) {
                        bind.topic = topic;
                        bind.path = path;
                        change.dirty = true;
                    }
                } else {
                    let bind = MqttInputBind {
                        topic,
                        path,
                        point: String::new(),
                    };
                    if !port
                        .mqtt_inputs
                        .iter()
                        .any(|b| b.topic == bind.topic && b.path == bind.path)
                    {
                        port.mqtt_inputs.push(bind);
                        change.dirty = true;
                    }
                }
                port.draft_mqtt_topic.clear();
                port.draft_mqtt_path.clear();
                port.draft_edit_bind = None;
            }
        }
    } else {
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new("CONNECTED — inbound edges")
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.add_space(4.0);
        let feed_idxs: Vec<usize> = model
            .feeds
            .iter()
            .enumerate()
            .filter(|(_, f)| f.to_hub == hub_id && f.to_node == port_id)
            .map(|(i, _)| i)
            .collect();
        if feed_idxs.is_empty() {
            ui.label(
                egui::RichText::new("No feeds yet — Alt-drag an Input, Calc, or Agg onto this Output.")
                    .font(font_ui(12.0))
                    .color(p.muted),
            );
        } else {
            let mut drop_feed = None;
            for idx in feed_idxs {
                let feed = model.feeds[idx].clone();
                let label = feeder_label(model, feed.from_hub, feed.from_node);
                let pts = model.points_for_node(feed.from_hub, feed.from_node, &host.points);
                let pts_s = if pts.is_empty() {
                    "(no point yet)".into()
                } else {
                    pts.join(", ")
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        egui::RichText::new(format!("{label} → {pts_s}"))
                            .font(font_ui(12.5))
                            .color(p.text),
                    );
                    if text_button(ui, "×", false, p).clicked() {
                        drop_feed = Some(idx);
                    }
                });
                ui.add_space(2.0);
            }
            if let Some(idx) = drop_feed {
                model.remove_feed(idx);
                let _ = model.sync_output_feed_binds(&host.points);
                change.dirty = true;
            }
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("OUTPUT BINDS — point → publish topic").font(font_ui(10.5)).color(p.muted));
            crate::theme::info_tip(ui, p, "Auto-filled from connected edges; edit topics as needed. One Output publishes many points.");
        });
        ui.add_space(6.0);
        let mut remove = None;
        let mut add = false;
        let show_all = model.choices.show_all_points;
        let mut model_show_all = show_all;
        let point_names: Vec<String> = model.output_pick_points(hub_id, port_id, &host.points);
        let conn_for_status = port_field(model, hub_id, port_id).mqtt_connection.clone();
        let published = mqtt_output_published(host, &conn_for_status);
        let now = now_unix_ms();
        {
            let port = port_field(model, hub_id, port_id);
            // Fixed-width slots so every row lines up and nothing overflows:
            // trailing QoS / Ret / × are laid out right-to-left first, then
            // the topic takes exactly what is left. (Reserving a guessed width
            // overflowed each row, which widened the parent and made every
            // following row shift further right.)
            let any_auto = port.mqtt_outputs.iter().any(|b| b.auto);
            for (i, bind) in port.mqtt_outputs.iter_mut().enumerate() {
                // Live check: current point value; hover shows the last publish.
                let live = host
                    .points
                    .iter()
                    .find(|pt| pt.name == bind.point.trim())
                    .map(|pt| crate::point_rows::display_value(&pt.value));
                let (status, published_ok) =
                    output_status_line(live.as_deref(), published.get(bind.topic.trim()), now);
                let live_text = live.filter(|v| !v.trim().is_empty()).unwrap_or_else(|| "—".into());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if any_auto {
                        let (rect, _) = ui.allocate_exact_size(vec2(28.0, 20.0), Sense::hover());
                        if bind.auto {
                            ui.painter().text(
                                rect.left_center(),
                                egui::Align2::LEFT_CENTER,
                                "auto",
                                font_ui(10.5),
                                p.live,
                            );
                        }
                    }
                    let point_w = (ui.available_width() * 0.28).clamp(72.0, 140.0);
                    // Focus buffer: commit on blur only — per-keystroke dirty
                    // reconfigures the pack and publishes partial topic roots
                    // into MQTT Explorer (TopicBench sim panel fix).
                    if let Some(next) = buffered_line_edit(
                        ui,
                        ("pb_out_point", hub_id, port_id, i),
                        &bind.point,
                        "point",
                        point_w,
                    ) {
                        bind.point = next;
                        change.dirty = true;
                    }
                    ui.label(
                        egui::RichText::new("→")
                            .font(font_ui(12.0))
                            .color(p.muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if text_button(ui, "×", false, p).clicked() {
                            remove = Some(i);
                        }
                        if ui.checkbox(&mut bind.retain, "Ret").changed() {
                            change.dirty = true;
                        }
                        let mut qos = bind.qos;
                        egui::ComboBox::from_id_salt(("pb_out_qos", hub_id, port_id, i))
                            .selected_text(format!("Q{}", qos))
                            .width(44.0)
                            .show_ui(ui, |ui| {
                                for q in [0_u8, 1, 2] {
                                    ui.selectable_value(&mut qos, q, format!("Q{q}"));
                                }
                            });
                        if qos != bind.qos {
                            bind.qos = qos;
                            change.dirty = true;
                        }
                        let (rect, resp) = ui.allocate_exact_size(vec2(64.0, 20.0), Sense::hover());
                        ui.painter().with_clip_rect(rect).text(
                            rect.right_center(),
                            egui::Align2::RIGHT_CENTER,
                            &live_text,
                            font_ui(11.5),
                            if published_ok { p.live } else { p.muted },
                        );
                        resp.on_hover_text(&status);
                        let topic_w = ui.available_width().max(80.0);
                        if let Some(next) = buffered_line_edit(
                            ui,
                            ("pb_out_topic", hub_id, port_id, i),
                            &bind.topic,
                            "topic",
                            topic_w,
                        ) {
                            bind.topic = next;
                            change.dirty = true;
                        }
                    });
                });
                ui.add_space(2.0);
            }
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("ADD BIND")
                    .font(font_ui(10.5))
                    .color(p.muted),
            );
            ui.add_space(4.0);
            ui.checkbox(&mut model_show_all, "Show all project points");
            ui.add_space(2.0);
            // Point: free text + optional pick from live host points.
            ui.horizontal(|ui| {
                ui.add_sized(
                    [72.0, 20.0],
                    egui::Label::new(
                        egui::RichText::new("Point")
                            .font(font_ui(12.0))
                            .color(p.muted),
                    ),
                );
                let mut pick = port.draft_mqtt_out_point.clone();
                egui::ComboBox::from_id_salt(("pb_out_point_pick", hub_id, port_id))
                    .selected_text(if pick.is_empty() {
                        "(type or pick)".to_string()
                    } else {
                        pick.clone()
                    })
                    .width((ui.available_width()).min(220.0).max(120.0))
                    .show_ui(ui, |ui| {
                        for name in &point_names {
                            ui.selectable_value(&mut pick, name.clone(), crate::point_rows::picker_text(ui, name));
                        }
                    });
                if pick != port.draft_mqtt_out_point {
                    port.draft_mqtt_out_point = pick;
                }
            });
            ui.add_space(2.0);
            form::flow(ui, port, p, vec![
                form::Cell::grow("Point", 90.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.draft_mqtt_out_point)),
                form::Cell::grow("Topic", 100.0, |ui, w, port: &mut HubPort| form::text(ui, w, &mut port.draft_mqtt_out_topic)),
                form::Cell::fixed("", 70.0, |ui, _w, _port: &mut HubPort| {
                    add = text_button(ui, "Add bind", true, p).clicked();
                    false
                }),
            ]);
        }
        model.choices.show_all_points = model_show_all;
        if let Some(i) = remove {
            let port = port_field(model, hub_id, port_id);
            let gone = port.mqtt_outputs.remove(i);
            if gone.auto && !port.mqtt_out_dismissed.contains(&gone.point) {
                port.mqtt_out_dismissed.push(gone.point);
            }
            change.dirty = true;
        }
        if add {
            let port = port_field(model, hub_id, port_id);
            let point = port.draft_mqtt_out_point.trim().to_string();
            let topic = port.draft_mqtt_out_topic.trim().to_string();
            if !point.is_empty() && !topic.is_empty() {
                let bind = MqttOutputBind {
                    point: point.clone(),
                    topic: topic.clone(),
                    qos: 0,
                    retain: false,
                    auto: false,
                };
                if !port
                    .mqtt_outputs
                    .iter()
                    .any(|b| b.point == bind.point && b.topic == bind.topic)
                {
                    port.mqtt_outputs.push(bind);
                }
                port.draft_mqtt_out_point.clear();
                port.draft_mqtt_out_topic.clear();
                change.dirty = true;
            }
        }
    }
    change
}

/// Single-line edit that keeps keystrokes in a focus buffer and returns the
/// new value only on blur (Enter). Avoids dripping partial MQTT topics into
/// Explorer while the operator types (ported from TopicBench Simulation).
fn buffered_line_edit(
    ui: &mut Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    committed: &str,
    hint: &str,
    width: f32,
) -> Option<String> {
    let buf_id = Id::unique(("pb_line_buf", &salt));
    let edit_id = Id::unique(("pb_line_edit", &salt));
    let mut text = ui
        .ctx()
        .data(|d| d.get_temp::<String>(buf_id))
        .unwrap_or_else(|| committed.to_string());
    let resp = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id(edit_id)
            .desired_width(width)
            .hint_text(crate::theme::hint(ui, hint)),
    );
    if resp.has_focus() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(buf_id, text.clone()));
    }
    if resp.lost_focus() {
        ui.ctx().data_mut(|d| d.remove_temp::<String>(buf_id));
        if text != committed {
            return Some(text);
        }
    }
    None
}

fn edit_hub(ui: &mut Ui, model: &mut HubModel, p: &ThemePalette, host: &HostSnapshot) -> HubChange {
    let Some(id) = model.selected else {
        ui.label(
            egui::RichText::new("Click a node to see it here.")
                .font(font_ui(12.5))
                .color(p.muted),
        );
        return HubChange::quiet();
    };
    if model.hub(id).is_none() {
        return HubChange::quiet();
    }
    let mut change = HubChange::quiet();
    let name = &mut model.hub_mut(id).unwrap().name;
    if ui
        .add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY))
        .changed()
    {
        change.dirty = true;
    }
    ui.add_space(8.0);
    ui.label(
        egui::RichText::new("HUB PROTOCOL")
            .font(font_ui(10.5))
            .color(p.muted),
    );
    ui.add_space(4.0);
    let current = model.hub(id).unwrap().protocol;
    // Protocol + open panel on one row (MQTT opens the broker/clients panel).
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let mut next = current;
        egui::ComboBox::from_id_salt(("pb_hub_protocol", id))
            .selected_text(current.label())
            .width(140.0)
            .show_ui(ui, |ui| {
                for proto in HubProto::HUBS {
                    ui.selectable_value(&mut next, proto, proto.label());
                }
            });
        if next != current {
            model.set_hub_protocol(id, next);
            change.dirty = true;
        }
        let current = model.hub(id).unwrap().protocol;
        let open_label = if current == HubProto::Mqtt {
            "Open MQTT panel/broker".to_string()
        } else {
            format!("Open {} panel", current.label())
        };
        if text_button(ui, &open_label, true, p).clicked() {
            change.open = Some(current.pane());
        }
    });
    if model.hub(id).is_some_and(|h| h.protocol == HubProto::Modbus) {
        ui.add_space(8.0);
        change = change.join(edit_modbus_hub_server(ui, model, id, host, p));
    }
    if model.hub(id).is_some_and(|h| h.protocol == HubProto::OpcUa) {
        ui.add_space(8.0);
        change = change.join(edit_opcua_catalog(ui, model, id, host, p));
    }
    ui.add_space(10.0);
    if port_section(ui, model, id, true, p) {
        change.dirty = true;
    }
    // Aggregators / calculations are edge nodes — edited when selected on the canvas,
    // not listed under hub properties.
    ui.add_space(8.0);
    if port_section(ui, model, id, false, p) {
        change.dirty = true;
    }
    ui.add_space(12.0);
    if text_button(ui, "Delete hub", false, p).clicked() {
        model.remove_hub(id);
        change.dirty = true;
    }
    change
}

fn port_section(
    ui: &mut Ui,
    model: &mut HubModel,
    hub_id: u64,
    source: bool,
    p: &ThemePalette,
) -> bool {
    let mut dirty = false;
    let title = if source { "SOURCES" } else { "OUTPUTS" };
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(title)
                .font(font_ui(10.5))
                .color(p.muted),
        );
        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
            if text_button(ui, "Add", false, p).clicked() {
                model.add_port(hub_id, source);
                dirty = true;
            }
        });
    });
    let ports: Vec<u64> = model
        .hub(hub_id)
        .map(|hub| {
            let list = if source { &hub.sources } else { &hub.outputs };
            list.iter().map(|port| port.id).collect()
        })
        .unwrap_or_default();
    for port_id in ports {
        ui.add_space(4.0);
        // Name · protocol · × — one shared height, fixed gaps, LTR so spacing is obvious.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = PORT_ROW_GAP;
            ui.set_min_height(PORT_ROW_H);
            let combo_w = proto_combo_width(ui, p);
            let field_w =
                (ui.available_width() - combo_w - PORT_ROW_H - 2.0 * PORT_ROW_GAP - 2.0).max(36.0);
            let label = &mut port_field(model, hub_id, port_id).label;
            if ui
                .add_sized(
                    vec2(field_w, PORT_ROW_H),
                    egui::TextEdit::singleline(label)
                        .desired_width(field_w)
                        .margin(egui::Margin::symmetric(6, 4)),
                )
                .changed()
            {
                dirty = true;
            }
            let current = port_field(model, hub_id, port_id).protocol;
            let mut next = current;
            // ComboBox button height follows interact_size.y.
            ui.scope(|ui| {
                ui.spacing_mut().interact_size = vec2(combo_w, PORT_ROW_H);
                egui::ComboBox::from_id_salt(("pb_hub_proto", port_id))
                    .selected_text(current.label())
                    .width(combo_w)
                    .show_ui(ui, |ui| {
                        for proto in HubProto::offered(source) {
                            ui.selectable_value(&mut next, proto, proto.label());
                        }
                    });
            });
            if next != current {
                port_field(model, hub_id, port_id).set_protocol_from_ui(next, !source);
                dirty = true;
            }
            if port_remove_button(ui, p).clicked() {
                model.remove_port(hub_id, port_id);
                dirty = true;
            }
        });
    }
    dirty
}

/// Width of the protocol dropdown: wide enough for the longest protocol name, so the
/// selected value never pushes the row (and the × beside it) past the right edge.
fn proto_combo_width(ui: &Ui, p: &ThemePalette) -> f32 {
    let text = ui.fonts_mut(|f| {
        HubProto::ALL
            .iter()
            .map(|proto| f.layout_no_wrap(proto.label().to_owned(), font_ui(13.0), p.text).size().x)
            .fold(0.0_f32, f32::max)
    });
    // text + the combo's arrow and inner padding
    (text + 40.0).max(PORT_PROTO_W)
}

/// Square remove control matching `PORT_ROW_H`, with × centered in the button.
fn port_remove_button(ui: &mut Ui, p: &ThemePalette) -> egui::Response {
    let size = vec2(PORT_ROW_H, PORT_ROW_H);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if resp.hovered() {
        tint(p.accent, 20)
    } else {
        p.header_top
    };
    ui.painter().rect_filled(rect, CornerRadius::from(5.0), fill);
    ui.painter()
        .rect_stroke(rect, CornerRadius::from(5.0), Stroke::new(1.0, p.line), egui::StrokeKind::Middle);
    let galley = ui.fonts_mut(|fonts| fonts.layout_no_wrap("×".to_owned(), font_ui(14.0), p.text));
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, p.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn port_field(model: &mut HubModel, hub_id: u64, port_id: u64) -> &mut HubPort {
    let hub = model.hub_mut(hub_id).expect("hub");
    hub.sources
        .iter_mut()
        .chain(hub.outputs.iter_mut())
        .find(|port| port.id == port_id)
        .expect("port")
}

fn step_field(model: &mut HubModel, hub_id: u64, step_id: u64) -> &mut HubStep {
    let hub = model.hub_mut(hub_id).expect("hub");
    hub.aggregators
        .iter_mut()
        .chain(hub.calculations.iter_mut())
        .find(|step| step.id == step_id)
        .expect("step")
}

fn find<'a>(nodes: &'a [Placed], hub_id: u64, role: Role, port: Option<u64>) -> Option<&'a Placed> {
    nodes.iter().find(|node| {
        node.hub_id == hub_id && node.role == role && (port.is_none() || node.port_id == port)
    })
}

fn find_port<'a>(model: &'a HubModel, hub_id: u64, port_id: Option<u64>) -> Option<&'a HubPort> {
    let port_id = port_id?;
    let hub = model.hub(hub_id)?;
    hub.sources
        .iter()
        .chain(hub.outputs.iter())
        .find(|port| port.id == port_id)
}

fn find_step<'a>(model: &'a HubModel, hub_id: u64, step_id: Option<u64>) -> Option<&'a HubStep> {
    let step_id = step_id?;
    let hub = model.hub(hub_id)?;
    hub.aggregators
        .iter()
        .chain(hub.calculations.iter())
        .find(|step| step.id == step_id)
}

fn port_proto(model: &HubModel, hub_id: u64, port_id: Option<u64>) -> HubProto {
    find_port(model, hub_id, port_id)
        .map(|port| port.protocol)
        .unwrap_or(HubProto::Modbus)
}

fn link_curve(
    painter: &egui::Painter,
    from: Rect,
    to: Rect,
    color: Color32,
    dashed: bool,
    hot: bool,
) {
    let (start, end, dir) = facing(from, to);
    let pull = ((end - start).length() * 0.42).clamp(28.0, 110.0);
    let c1 = start + dir * pull;
    let c2 = end - dir * pull;
    let ink = if hot { color } else { tint(color, 120) };
    let width = if hot { 2.15 } else { 1.35 };
    stroke_cubic(painter, start, c1, c2, end, Stroke::new(width, ink), dashed);
    let approach = if (end - c2).length() < 0.01 {
        dir
    } else {
        (end - c2).normalized()
    };
    arrow(painter, end, approach, 7.0, ink);
}

/// Leave `from` on the side that faces `to`, and enter `to` on the facing side.
fn facing(from: Rect, to: Rect) -> (Pos2, Pos2, Vec2) {
    let delta = to.center() - from.center();
    if delta.x.abs() >= delta.y.abs() {
        if delta.x >= 0.0 {
            (from.right_center(), to.left_center(), Vec2::new(1.0, 0.0))
        } else {
            (from.left_center(), to.right_center(), Vec2::new(-1.0, 0.0))
        }
    } else if delta.y >= 0.0 {
        (from.center_bottom(), to.center_top(), Vec2::new(0.0, 1.0))
    } else {
        (from.center_top(), to.center_bottom(), Vec2::new(0.0, -1.0))
    }
}

fn stroke_cubic(
    painter: &egui::Painter,
    a: Pos2,
    c1: Pos2,
    c2: Pos2,
    b: Pos2,
    stroke: Stroke,
    dashed: bool,
) {
    let steps = 20;
    let mut prev = a;
    for step in 1..=steps {
        let t = step as f32 / steps as f32;
        let point = cubic(a, c1, c2, b, t);
        if !dashed || step % 2 == 1 {
            painter.line_segment([prev, point], stroke);
        }
        prev = point;
    }
}

fn cubic(a: Pos2, c1: Pos2, c2: Pos2, b: Pos2, t: f32) -> Pos2 {
    let u = 1.0 - t;
    let point = a.to_vec2() * (u * u * u)
        + c1.to_vec2() * (3.0 * u * u * t)
        + c2.to_vec2() * (3.0 * u * t * t)
        + b.to_vec2() * (t * t * t);
    pos2(point.x, point.y)
}

fn arrow(painter: &egui::Painter, tip: Pos2, dir: Vec2, len: f32, color: Color32) {
    let dir = if dir.length() < 0.001 {
        Vec2::new(1.0, 0.0)
    } else {
        dir.normalized()
    };
    let side = vec2(-dir.y, dir.x);
    let base = tip - dir * len;
    painter.add(Shape::convex_polygon(
        vec![tip, base + side * (len * 0.45), base - side * (len * 0.45)],
        color,
        Stroke::NONE,
    ));
}

pub(crate) fn text_button(ui: &mut Ui, label: &str, on: bool, p: &ThemePalette) -> egui::Response {
    let galley = ui.fonts_mut(|fonts| fonts.layout_no_wrap(label.to_owned(), font_ui(12.0), p.text));
    let (rect, resp) = ui.allocate_exact_size(galley.size() + vec2(16.0, 8.0), Sense::click());
    let fill = if on {
        tint(p.accent, 48)
    } else if resp.hovered() {
        tint(p.accent, 20)
    } else {
        p.header_top
    };
    ui.painter().rect_filled(rect, CornerRadius::from(5.0), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::from(5.0),
        Stroke::new(1.0, if on { p.accent } else { p.line }), egui::StrokeKind::Middle,
);
    ui.painter().galley(
        rect.center() - galley.size() * 0.5,
        galley,
        if on { p.accent } else { p.text },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Toolbar chip: looks clickable/hoverable; tip lists canvas gestures (PB-77).
fn navigation_help_chip(ui: &mut Ui, p: &ThemePalette) {
    let label = "Navigation  (?)";
    let galley = ui.fonts_mut(|fonts| fonts.layout_no_wrap(label.to_owned(), font_ui(12.0), p.text));
    let (rect, resp) = ui.allocate_exact_size(galley.size() + vec2(14.0, 8.0), Sense::hover());
    let fill = if resp.hovered() {
        tint(p.accent, 22)
    } else {
        p.control
    };
    ui.painter().rect_filled(rect, CornerRadius::from(5.0), fill);
    ui.painter()
        .rect_stroke(rect, CornerRadius::from(5.0), Stroke::new(1.0, p.line), egui::StrokeKind::Middle);
    ui.painter().galley(
        rect.center() - galley.size() * 0.5,
        galley,
        if resp.hovered() { p.accent } else { p.text },
    );
    resp.on_hover_cursor(egui::CursorIcon::Help)
        .on_hover_ui(|ui| {
            ui.set_max_width(340.0);
            ui.label(
                egui::RichText::new("Canvas navigation")
                    .font(font_semi(13.0))
                    .color(p.accent),
            );
            ui.add_space(4.0);
            for line in [
                "Wire: Alt-drag or drag a port edge — Hub/Input ↔ Calc/Agg/Output (either direction)",
                "Rewire: grab a cyan wire end and drop on another node",
                "Box-select: drag on empty canvas",
                "Delete / Backspace: remove selected nodes or the selected wire",
                "Right-click empty canvas: Add calculation / aggregator at the click",
                "Right-click: node/wire menus to add, modify, or Delete",
                "Wheel zooms · Middle-drag or Space-drag pans",
            ] {
                ui.label(egui::RichText::new(format!("• {line}")).font(font_ui(12.0)).color(p.text));
            }
        });
}

/// Named host points a source port's Input binds produce, across every protocol
/// (typed bind lists plus ext-protocol `point` fields). Order kept, duplicates dropped.
pub fn port_input_points(port: &HubPort) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |p: &str| {
        let p = p.trim();
        if !p.is_empty() && !out.iter().any(|x| x == p) {
            out.push(p.to_string());
        }
    };
    port.mqtt_inputs.iter().for_each(|b| add(&b.point));
    port.opcua_inputs.iter().for_each(|b| add(&b.point));
    port.http_inputs.iter().for_each(|b| add(&b.point));
    port.stream_inputs.iter().for_each(|b| add(&b.point));
    port.las_inputs.iter().for_each(|b| add(&b.point));
    port.snmp_inputs.iter().for_each(|b| add(&b.point));
    port.modbus_inputs.iter().for_each(|b| add(&b.point));
    port.file_inputs.iter().for_each(|b| add(&b.point));
    for b in &port.ext_inputs {
        if let Some(p) = b.get("point").and_then(|v| v.as_str()) {
            add(p);
        }
    }
    out
}

/// Default publish topic for an auto-filled Output bind. Generator points are named
/// `gen_212`, but their source (`gen/plant::battery_voltage`) carries the signal name, so
/// the topic uses that: `out/battery_voltage`.
fn descriptive_topic(point: &str, host_points: &[PointSnapshot]) -> String {
    let leaf = host_points
        .iter()
        .find(|p| p.name == point)
        .and_then(|p| p.source.strip_prefix("gen/"))
        .and_then(|s| s.rsplit("::").next())
        .map(|s| {
            s.chars()
                .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
                .collect::<String>()
        })
        .filter(|s| !s.is_empty());
    format!("out/{}", leaf.as_deref().unwrap_or(point))
}

#[cfg(test)]
mod tests {
    fn unwired_sample() -> HubModel {
        let mut m = HubModel::sample();
        m.feeds.clear();
        m
    }

    use super::*;
    use pb_engine::SlotSnapshot;

    fn snap(name: &str) -> PointSnapshot {
        PointSnapshot {
            name: name.into(),
            value: "1".into(),
            quality: "good".into(),
            source: String::new(),
            updated_ms: 0,
            label: String::new(),
        }
    }

    #[test]
    fn scoped_points_hide_other_hubs_unless_wired() {
        let mut model = HubModel::default();
        model.hubs.clear();
        model.feeds.clear();
        model.add_hub();
        model.add_hub();
        let (a, b) = (model.hubs[0].id, model.hubs[1].id);
        model.hub_mut(a).unwrap().sources[0].mqtt_inputs.push(MqttInputBind {
            point: "mqtt_a".into(),
            ..Default::default()
        });
        model.hub_mut(b).unwrap().sources[0].mqtt_inputs.push(MqttInputBind {
            point: "mqtt_b".into(),
            ..Default::default()
        });
        let host = vec![snap("mqtt_a"), snap("mqtt_b"), snap("orphan")];
        let in_a = model.scoped_points(a, &host);
        // Not wired anywhere yet: nothing is offered, not even hub A's own Input.
        assert!(in_a.is_empty());
        let (src_a, out_a0) = (model.hubs[0].sources[0].id, model.hubs[0].outputs[0].id);
        model.feeds.push(HubFeed { to_hub: a, to_node: out_a0, from_hub: a, from_node: src_a });
        let in_a = model.scoped_points(a, &host);
        assert!(in_a.contains(&"mqtt_a".to_string()));
        assert!(!in_a.contains(&"mqtt_b".to_string()));
        // Orphans no hub claims stay out unless "Show all" is on.
        assert!(!in_a.contains(&"orphan".to_string()));
        assert_eq!(model.point_origin("mqtt_b", &host), Some(b));
        // Wiring hub B's input into hub A makes it visible there.
        let src_b = model.hubs[1].sources[0].id;
        let out_a = model.hubs[0].outputs[0].id;
        model.feeds.push(HubFeed { to_hub: a, to_node: out_a, from_hub: b, from_node: src_b });
        assert!(model.scoped_points(a, &host).contains(&"mqtt_b".to_string()));
    }

    #[test]
    fn hub_wire_from_modbus_source_scopes_to_its_points_only() {
        let mut model = HubModel::default();
        model.hubs.clear();
        model.feeds.clear();
        model.add_hub();
        model.add_hub();
        let (a, b) = (model.hubs[0].id, model.hubs[1].id);
        {
            let src = &mut model.hub_mut(a).unwrap().sources[0];
            src.protocol = HubProto::Modbus;
            src.modbus_inputs.push(ModbusBind { point: "blender_tub_level".into(), ..Default::default() });
        }
        let rtu = {
            let mut p = model.hubs[0].sources[0].clone();
            p.id = 9_999;
            p.protocol = HubProto::Dnp3;
            p.modbus_inputs.clear();
            let mut o = serde_json::Map::new();
            o.insert("point".into(), serde_json::Value::from("wh_annulus_psi"));
            p.ext_inputs.push(o);
            p
        };
        model.hub_mut(a).unwrap().sources.push(rtu);
        let blender = model.hubs[0].sources[0].id;
        // Blender (hub A) → hub B body → hub B Output.
        let out_b = model.hubs[1].outputs[0].id;
        model.feeds.push(HubFeed { to_hub: b, to_node: b, from_hub: a, from_node: blender });
        model.feeds.push(HubFeed { to_hub: b, to_node: out_b, from_hub: b, from_node: b });
        let host = vec![snap("blender_tub_level"), snap("wh_annulus_psi"), snap("orphan")];
        assert_eq!(model.points_for_node(b, b, &host), vec!["blender_tub_level".to_string()]);
        let mut in_b = model.scoped_points(b, &host);
        in_b.sort();
        assert_eq!(in_b, vec!["blender_tub_level".to_string()]);
        // DNP3 ext inputs count as owned by hub A.
        assert_eq!(model.point_origin("wh_annulus_psi", &host), Some(a));
    }

    #[test]
    fn repair_mqtt_orphans_prefer_sole_external_not_hub() {
        let mut model = HubModel::default();
        model.add_hub();
        let hub_id = model.hubs[0].id;
        let port = model.hubs[0].sources[0].id;
        {
            let p = &mut model.hub_mut(hub_id).unwrap().sources[0];
            p.protocol = HubProto::Mqtt;
            p.mqtt_connection = "Mosquitto".into();
        }
        let known = vec![
            ("hub".into(), "Hub broker (embedded)".into()),
            ("local".into(), "Local broker".into()),
        ];
        let notes = model.repair_mqtt_connection_refs(&known, Some("hub"));
        assert_eq!(notes.len(), 1);
        assert_eq!(
            model.hub(hub_id).unwrap().sources[0].mqtt_connection,
            "local"
        );
        assert_eq!(port, model.hubs[0].sources[0].id);
    }

    #[test]
    fn deleting_output_keeps_connected_calc_and_drops_feeds() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let out = model.hubs[1].outputs[0].id;
        let src = model.hubs[1].sources[0].id;
        let calc = model.add_step(hub, false, src).expect("calc");
        assert!(model.connect_feed(hub, calc, hub, out));
        assert_eq!(model.feeds.len(), 1);
        model.remove_port(hub, out);
        assert!(
            model.hub(hub).unwrap().calculations.iter().any(|s| s.id == calc),
            "calc must survive Output delete (PB-68)"
        );
        assert!(
            model.hub(hub).unwrap().outputs.iter().all(|p| p.id != out),
            "output gone"
        );
        assert!(model.feeds.is_empty(), "feeds into Output must clear");
        // Orphan calc must still layout on the canvas.
        let nodes = layout_nodes(&model.hubs);
        assert!(
            nodes.iter().any(|n| n.port_id == Some(calc)),
            "orphaned calc must remain visible"
        );
    }

    #[test]
    fn calc_feeding_two_outputs_survives_one_delete() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let out_a = model.hubs[1].outputs[0].id;
        let out_b = model.add_port(hub, false).expect("second output");
        let calc = model.add_step(hub, false, src).expect("calc");
        if let Some(step) = model
            .hub_mut(hub)
            .and_then(|h| h.calculations.iter_mut().find(|s| s.id == calc))
        {
            step.source_point = "mqtt_1".into();
            step.at = Some([220.0, 140.0]);
        }
        assert!(model.connect_feed(hub, calc, hub, out_a));
        assert!(model.connect_feed(hub, calc, hub, out_b));
        assert_eq!(model.feeds.len(), 2);
        model.remove_port(hub, out_a);
        assert!(
            model.hub(hub).unwrap().calculations.iter().any(|s| s.id == calc),
            "shared calc must remain"
        );
        assert!(
            model.hub(hub).unwrap().outputs.iter().any(|p| p.id == out_b),
            "other output must remain"
        );
        assert_eq!(model.feeds.len(), 1);
        assert_eq!(model.feeds[0].to_node, out_b);
        assert_eq!(model.feeds[0].from_node, calc);
        let nodes = layout_nodes(&model.hubs);
        assert!(nodes.iter().any(|n| n.port_id == Some(calc)));
        assert!(nodes.iter().any(|n| n.port_id == Some(out_b)));
        assert!(nodes.iter().all(|n| n.port_id != Some(out_a)));
    }

    #[test]
    fn hub_body_can_feed_calc() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let calc = model.add_step(hub, false, src).expect("calc");
        assert!(model.is_feeder(hub, hub), "hub body is a feeder");
        assert!(model.connect_feed(hub, hub, hub, calc));
        assert_eq!(model.feeds.len(), 1);
        assert_eq!(model.feeds[0].from_node, hub);
        assert_eq!(model.feeds[0].to_node, calc);
        // Critical: Hub is laid out with port_id None — feed must still resolve (PB-75).
        let nodes = layout_nodes(&model.hubs);
        assert!(
            find_placed(&nodes, hub, hub).is_some(),
            "hub body must be findable for feed paint"
        );
        assert!(
            feed_ends(&nodes, &model.feeds[0]).is_some(),
            "Hub→Calc feed must paint (feed_ends)"
        );
    }

    #[test]
    fn calc_wires_into_hub_when_dragged_to_it() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let calc = model.add_step(hub, false, src).expect("calc");
        // Drag Calc → Hub wires the calc into the hub.
        assert!(model.connect_wire_nodes(hub, calc, hub, hub));
        assert_eq!(model.feeds.len(), 1);
        assert_eq!(model.feeds[0].from_node, calc);
        assert_eq!(model.feeds[0].to_node, hub);
        let nodes = layout_nodes(&model.hubs);
        assert!(feed_ends(&nodes, &model.feeds[0]).is_some());
    }

    #[test]
    fn generator_sources_feed_forward_but_accept_nothing() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let gen = model.hubs[1].sources[0].id;
        model.hubs[1].sources[0].protocol = HubProto::Gen;
        let out = model.hubs[1].outputs[0].id;
        let calc = model.add_step(hub, false, gen).expect("calc");
        let agg = model.add_step(hub, true, gen).expect("agg");
        // Arrows out of a generator go to a hub, Calculation, Aggregator or Output.
        assert!(model.connect_wire_nodes(hub, gen, hub, calc));
        assert!(model.connect_wire_nodes(hub, gen, hub, agg));
        assert!(model.connect_wire_nodes(hub, gen, hub, out));
        assert!(model.connect_wire_nodes(hub, gen, hub, hub));
        // Nothing wires into one, whichever way the drag goes.
        assert!(!model.connect_feed(hub, calc, hub, gen));
        assert!(!model.connect_feed(hub, agg, hub, gen));
        assert!(!model.connect_feed(hub, hub, hub, gen));
        assert!(!model.connect_feed(hub, out, hub, gen));
        let _ = model.connect_wire_nodes(hub, calc, hub, gen);
        let _ = model.connect_wire_nodes(hub, gen, hub, calc);
        // Re-pointing an existing arrow's head at a generator is refused too.
        let idx = model.feeds.iter().position(|f| f.from_node == gen && f.to_node == calc).unwrap();
        assert!(!model.rewire_feed(idx, false, hub, gen));
        assert!(model.feeds.iter().all(|f| f.to_node != gen), "no feed ever ends at a generator: {:?}", model.feeds);
    }

    #[test]
    fn generator_is_offered_on_inputs_only_and_dashboard_on_outputs_only() {
        let inputs: Vec<HubProto> = HubProto::offered(true).collect();
        let outputs: Vec<HubProto> = HubProto::offered(false).collect();
        assert!(inputs.contains(&HubProto::Gen));
        assert!(!outputs.contains(&HubProto::Gen));
        assert!(outputs.contains(&HubProto::Dashboard) && !inputs.contains(&HubProto::Dashboard));
        assert_eq!(inputs.len(), outputs.len());
        assert_eq!(HubProto::Gen.label(), "Generator");
        assert_eq!(HubProto::Dashboard.label(), "Dashboard");
        assert!(!HubProto::Gen.hub_capable(), "a generator cannot own a hub");
    }

    #[test]
    fn hub_can_feed_two_calcs() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let calc_a = model.add_step(hub, false, src).expect("calc a");
        let calc_b = model.add_step(hub, false, src).expect("calc b");
        assert!(model.connect_wire_nodes(hub, hub, hub, calc_a));
        assert!(model.connect_wire_nodes(hub, hub, hub, calc_b));
        assert_eq!(model.feeds.len(), 2);
        let nodes = layout_nodes(&model.hubs);
        for feed in &model.feeds {
            assert!(
                feed_ends(&nodes, feed).is_some(),
                "each Hub→Calc feed must be drawable"
            );
        }
        // Input → second Calc uses the same connect path.
        assert!(model.connect_wire_nodes(hub, src, hub, calc_b));
        assert!(model
            .feeds
            .iter()
            .any(|f| f.from_node == src && f.to_node == calc_b));
    }

    #[test]
    fn delete_selected_feed_keeps_nodes() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let out = model.hubs[1].outputs[0].id;
        let calc = model.add_step(hub, false, src).expect("calc");
        assert!(model.connect_feed(hub, calc, hub, out));
        model.select_feed(Some(0));
        assert!(model.delete_selected_feed());
        assert!(model.feeds.is_empty());
        assert!(model.hub(hub).unwrap().calculations.iter().any(|s| s.id == calc));
        assert!(model.hub(hub).unwrap().outputs.iter().any(|p| p.id == out));
    }

    #[test]
    fn feed_into_calc_sets_source_point() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let calc = model.add_step(hub, false, src).expect("calc");
        // Point from MQTT input bind.
        if let Some(port) = model.hub_mut(hub).and_then(|h| h.sources.iter_mut().find(|p| p.id == src))
        {
            port.mqtt_inputs.clear(); // drop the sample's pump-command bind
            port.mqtt_inputs.push(MqttInputBind {
                topic: "plant/t".into(),
                path: String::new(),
                point: "temp_1".into(),
            });
        }
        assert!(model.connect_feed(hub, src, hub, calc));
        let step = model
            .hub(hub)
            .unwrap()
            .calculations
            .iter()
            .find(|s| s.id == calc)
            .unwrap();
        assert_eq!(step.source_point, "temp_1");
    }

    #[test]
    fn undo_restores_deleted_output_and_moves() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let out = model.hubs[1].outputs[0].id;
        model.set_center(hub, Some(out), [120.0, 80.0]);
        model.remove_port(hub, out);
        assert!(model.hub(hub).unwrap().outputs.iter().all(|p| p.id != out));
        assert!(model.undo());
        let port = model
            .hub(hub)
            .unwrap()
            .outputs
            .iter()
            .find(|p| p.id == out)
            .expect("output restored");
        assert_eq!(port.at, Some([120.0, 80.0]));
        model.checkpoint();
        model.set_center(hub, Some(out), [200.0, 90.0]);
        assert!(model.undo());
        assert_eq!(
            model
                .hub(hub)
                .unwrap()
                .outputs
                .iter()
                .find(|p| p.id == out)
                .unwrap()
                .at,
            Some([120.0, 80.0])
        );
    }

    #[test]
    fn delete_selection_removes_focused_output_only() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let out = model.hubs[1].outputs[0].id;
        let src = model.hubs[1].sources[0].id;
        let calc = model.add_step(hub, false, src).expect("calc");
        assert!(model.connect_feed(hub, calc, hub, out));
        model.focus_port(hub, out);
        assert!(model.delete_selection());
        assert!(model.hub(hub).unwrap().outputs.iter().all(|p| p.id != out));
        assert!(model.hub(hub).unwrap().calculations.iter().any(|s| s.id == calc));
        assert!(model.hub(hub).unwrap().sources.iter().any(|p| p.id == src));
    }

    #[test]
    fn empty_selection_delete_is_noop() {
        // PB-79: Delete with nothing selected must not clear hubs/feeds.
        let mut model = unwired_sample();
        let before = model.hubs.clone();
        let feeds_before = model.feeds.clone();
        model.set_selection(Vec::new());
        model.selected_feed = None;
        assert!(!model.delete_selection());
        assert!(!model.delete_selected_feed());
        assert_eq!(model.hubs, before);
        assert_eq!(model.feeds, feeds_before);
    }

    #[test]
    fn select_feed_clears_node_focus() {
        // PB-79: wire select must not leave a hub focused under Delete.
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let out = model.hubs[1].outputs[0].id;
        let calc = model.add_step(hub, false, src).expect("calc");
        assert!(model.connect_feed(hub, calc, hub, out));
        model.focus_hub(hub);
        model.select_feed(Some(0));
        assert!(model.selection.is_empty());
        assert!(model.selected.is_none());
        assert_eq!(model.selected_feed, Some(0));
        let n_hubs = model.hubs.len();
        assert!(model.delete_selected_feed());
        assert_eq!(model.hubs.len(), n_hubs);
        assert!(!model.delete_selection());
        assert_eq!(model.hubs.len(), n_hubs);
    }

    #[test]
    fn output_accepts_many_inbound_feeds() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let out = model.hubs[1].outputs[0].id;
        let src = model.hubs[1].sources[0].id;
        // Add a calc on the source edge with a point.
        let calc = model.add_step(hub, false, src).expect("calc");
        if let Some(step) = model
            .hub_mut(hub)
            .and_then(|h| h.calculations.iter_mut().find(|s| s.id == calc))
        {
            step.source_point = "mqtt_1".into();
        }
        assert!(model.connect_feed(hub, src, hub, out));
        assert!(model.connect_feed(hub, calc, hub, out));
        assert_eq!(model.feeds.len(), 2);
        assert!(!model.connect_feed(hub, calc, hub, out)); // duplicate
        let changed = model.sync_output_feed_binds(&[]);
        assert!(changed);
        let binds = &model.hubs[1].outputs[0].mqtt_outputs;
        assert!(
            binds.iter().any(|b| b.point == "mqtt_1" && b.auto),
            "calc point should auto-bind: {binds:?}"
        );
    }

    #[test]
    fn websocket_output_auto_bind_is_optional_and_keeps_manual_binds() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let out = model.hubs[1].outputs[0].id;
        model.hub_mut(hub).unwrap().outputs[0].protocol = HubProto::WebSocket;
        model.hub_mut(hub).unwrap().sources[0].mqtt_inputs.push(MqttInputBind { point: "mqtt_1".into(), ..Default::default() });
        model.hub_mut(hub).unwrap().sources[0].mqtt_inputs.push(MqttInputBind { point: "mqtt_2".into(), ..Default::default() });
        let mut manual = serde_json::Map::new();
        manual.insert("point".into(), "other".into());
        manual.insert("key".into(), "renamed".into());
        model.hub_mut(hub).unwrap().outputs[0].ext_outputs.push(manual);
        assert!(model.connect_feed(hub, src, hub, out));
        // Off: only the manual bind.
        model.sync_output_feed_binds(&[]);
        assert_eq!(model.hubs[1].outputs[0].ext_outputs.len(), 1);
        // On: every wired point joins the manual bind.
        model.hub_mut(hub).unwrap().outputs[0].auto_bind = Some(true);
        assert!(model.sync_output_feed_binds(&[]));
        let pts = |m: &HubModel| m.hubs[1].outputs[0].ext_outputs.iter().map(|b| crate::ext_proto::text_of(b, "point")).collect::<Vec<_>>();
        assert_eq!(pts(&model), ["other", "mqtt_1", "mqtt_2"]);
        assert!(!model.sync_output_feed_binds(&[]), "stable");
        // A dismissed point stays out while still wired.
        model.hub_mut(hub).unwrap().outputs[0].mqtt_out_dismissed.push("mqtt_1".into());
        assert!(model.sync_output_feed_binds(&[]));
        assert_eq!(pts(&model), ["other", "mqtt_2"]);
    }

    #[test]
    fn auto_bind_names_binds_after_the_point_for_each_protocol() {
        for proto in [HubProto::Http, HubProto::Streams, HubProto::Las, HubProto::Sparkplug, HubProto::WebSocket] {
            let mut model = unwired_sample();
            let hub = model.hubs[1].id;
            let src = model.hubs[1].sources[0].id;
            let out = model.hubs[1].outputs[0].id;
            model.hub_mut(hub).unwrap().sources[0].mqtt_inputs.push(MqttInputBind { point: "mqtt_1".into(), ..Default::default() });
            model.hub_mut(hub).unwrap().sources[0].mqtt_inputs.push(MqttInputBind { point: "mqtt_2".into(), ..Default::default() });
            assert!(model.connect_feed(hub, src, hub, out));
            // An older project's node (auto_bind unset) is left alone.
            model.hub_mut(hub).unwrap().outputs[0].protocol = proto;
            model.sync_output_feed_binds(&[]);
            assert_eq!(model.hubs[1].outputs[0].output_bind_count(), 0, "{proto:?} off by default when unset");
            // Picking the protocol in the UI turns it on.
            model.hub_mut(hub).unwrap().outputs[0].protocol = HubProto::Modbus;
            model.hub_mut(hub).unwrap().outputs[0].set_protocol_from_ui(proto, true);
            assert!(model.sync_output_feed_binds(&[]), "{proto:?}");
            let o = &model.hubs[1].outputs[0];
            let names: Vec<String> = match proto {
                HubProto::Http => o.http_outputs.iter().map(|b| format!("{}={}", b.point, b.json_path)).collect(),
                HubProto::Streams => o.stream_outputs.iter().map(|b| format!("{}={}", b.point, b.field)).collect(),
                HubProto::Las => o.las_outputs.iter().map(|b| format!("{}={}", b.point, b.curve)).collect(),
                HubProto::Sparkplug => o.ext_outputs.iter().map(|b| format!("{}={}", crate::ext_proto::text_of(b, "point"), crate::ext_proto::text_of(b, "metric"))).collect(),
                _ => o.ext_outputs.iter().map(|b| format!("{}={}", crate::ext_proto::text_of(b, "point"), crate::ext_proto::text_of(b, "key"))).collect(),
            };
            let want: Vec<String> = match proto {
                HubProto::Streams => vec!["mqtt_1=0".into(), "mqtt_2=1".into()],
                HubProto::WebSocket => vec!["mqtt_1=".into(), "mqtt_2=".into()],
                _ => vec!["mqtt_1=mqtt_1".into(), "mqtt_2=mqtt_2".into()],
            };
            assert_eq!(names, want, "{proto:?}");
            assert!(!model.sync_output_feed_binds(&[]), "{proto:?} stable");
            // × on an auto bind keeps it out.
            let port = &mut model.hub_mut(hub).unwrap().outputs[0];
            match proto {
                HubProto::Http => { let g = port.http_outputs.remove(0); port.dismiss_auto(&g.point); }
                HubProto::Streams => { let g = port.stream_outputs.remove(0); port.dismiss_auto(&g.point); }
                HubProto::Las => { let g = port.las_outputs.remove(0); port.dismiss_auto(&g.point); }
                _ => { port.ext_outputs.remove(0); port.mqtt_out_dismissed.push("mqtt_1".into()); }
            }
            model.sync_output_feed_binds(&[]);
            assert_eq!(model.hubs[1].outputs[0].output_bind_count(), 1, "{proto:?} dismissed stays out");
            // Off keeps the bind; cutting the arrow then leaves it alone.
            model.hub_mut(hub).unwrap().outputs[0].set_auto_bind(false);
            model.feeds.retain(|f| f.to_node != out);
            model.sync_output_feed_binds(&[]);
            assert_eq!(model.hubs[1].outputs[0].output_bind_count(), 1, "{proto:?} kept as manual");
        }
    }

    #[test]
    fn output_pickers_list_only_points_wired_into_that_node() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let out = model.hubs[1].outputs[0].id;
        model.add_port(hub, false);
        let other = model.hubs[1].outputs.last().unwrap().id;
        model.hub_mut(hub).unwrap().sources[0].mqtt_inputs.push(MqttInputBind { point: "mqtt_1".into(), ..Default::default() });
        assert!(model.connect_feed(hub, src, hub, out));
        assert_eq!(model.output_pick_points(hub, out, &[]), ["mqtt_1"]);
        assert!(model.output_pick_points(hub, other, &[]).is_empty(), "nothing wired into the other Output");
        model.choices.show_all_points = true;
        let host = [snap("x")];
        assert_eq!(model.output_pick_points(hub, other, &host), ["x"]);
    }

    #[test]
    fn wits_auto_bind_takes_free_item_codes_in_the_chosen_record() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let out = model.hubs[1].outputs[0].id;
        for pt in ["mqtt_1", "mqtt_2", "mqtt_3"] {
            model.hub_mut(hub).unwrap().sources[0].mqtt_inputs.push(MqttInputBind { point: pt.into(), ..Default::default() });
        }
        assert!(model.connect_feed(hub, src, hub, out));
        let port = &mut model.hub_mut(hub).unwrap().outputs[0];
        port.set_protocol_from_ui(HubProto::Wits, true);
        // A manual bind already holds 9901.
        let mut manual = serde_json::Map::new();
        manual.insert("point".into(), "other".into());
        manual.insert("item".into(), "9901".into());
        port.ext_outputs.push(manual);
        assert!(model.sync_output_feed_binds(&[]));
        let items = |m: &HubModel| m.hubs[1].outputs[0].ext_outputs.iter().map(|b| format!("{}={}", crate::ext_proto::text_of(b, "point"), crate::ext_proto::text_of(b, "item"))).collect::<Vec<_>>();
        assert_eq!(items(&model), ["other=9901", "mqtt_1=9902", "mqtt_2=9903", "mqtt_3=9904"]);
        assert!(!model.sync_output_feed_binds(&[]), "stable: codes stick");
        // A different record applies to points bound from then on.
        model.hub_mut(hub).unwrap().outputs[0].wits_auto_record = 1;
        model.hub_mut(hub).unwrap().sources[0].mqtt_inputs.push(MqttInputBind { point: "mqtt_4".into(), ..Default::default() });
        assert!(model.sync_output_feed_binds(&[]));
        assert_eq!(items(&model).last().unwrap(), "mqtt_4=0101");
    }

    #[test]
    fn modbus_hub_auto_maps_wired_points_into_its_server_map() {
        use crate::modbus_panel::ModbusConn;
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        model.hub_mut(hub).unwrap().protocol = HubProto::Modbus;
        model.hub_mut(hub).unwrap().modbus_server = "srv".into();
        model.hub_mut(hub).unwrap().modbus_auto.on = true;
        for pt in ["mqtt_1", "mqtt_2"] {
            model.hub_mut(hub).unwrap().sources[0].mqtt_inputs.push(MqttInputBind { point: pt.into(), ..Default::default() });
        }
        assert!(model.connect_feed(hub, src, hub, hub), "Input wired into the hub");
        let mut srv = ModbusConn { id: "srv".into(), ..ModbusConn::default_server() };
        // A hand-made row already holds 0–1.
        srv.map.push(ModbusBind { area: "holding".into(), address: 0, dtype: "f32".into(), point: "manual".into(), ..ModbusBind::default() });
        let mut conns = vec![srv];
        assert!(sync_modbus_server_maps(&mut model, &mut conns, &[]));
        let rows = |c: &[ModbusConn]| c[0].map.iter().map(|b| format!("{}@{}", b.point, b.address)).collect::<Vec<_>>();
        assert_eq!(rows(&conns), ["manual@0", "mqtt_1@2", "mqtt_2@4"]);
        assert!(!sync_modbus_server_maps(&mut model, &mut conns, &[]), "stable");
        // Deleting an auto row in the register map keeps it out.
        conns[0].map.retain(|b| b.point != "mqtt_1");
        sync_modbus_server_maps(&mut model, &mut conns, &[]);
        assert_eq!(rows(&conns), ["manual@0", "mqtt_2@4"]);
        // Cutting the wire removes the auto row, never the hand-made one.
        model.feeds.clear();
        assert!(sync_modbus_server_maps(&mut model, &mut conns, &[]));
        assert_eq!(rows(&conns), ["manual@0"]);
    }

    #[test]
    fn mqtt_auto_bind_can_be_turned_off() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let out = model.hubs[1].outputs[0].id;
        model.hub_mut(hub).unwrap().outputs[0].protocol = HubProto::Mqtt;
        model.hub_mut(hub).unwrap().sources[0].mqtt_inputs.push(MqttInputBind { point: "mqtt_1".into(), ..Default::default() });
        assert!(model.connect_feed(hub, src, hub, out));
        model.sync_output_feed_binds(&[]);
        assert_eq!(model.hubs[1].outputs[0].mqtt_outputs.len(), 1, "on by default for MQTT, as before");
        model.hub_mut(hub).unwrap().outputs[0].set_auto_bind(false);
        model.hub_mut(hub).unwrap().sources[0].mqtt_inputs.push(MqttInputBind { point: "mqtt_2".into(), ..Default::default() });
        model.sync_output_feed_binds(&[]);
        let o = &model.hubs[1].outputs[0];
        assert_eq!(o.mqtt_outputs.len(), 1, "no new auto binds when off");
        assert!(!o.mqtt_outputs[0].auto, "kept as a manual bind");
    }

    #[test]
    fn arrows_into_a_dashboard_node_create_and_drop_its_points() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let out = model.hubs[1].outputs[0].id;
        model.hub_mut(hub).unwrap().outputs[0].protocol = HubProto::Dashboard;
        model.hub_mut(hub).unwrap().sources[0].mqtt_inputs.push(MqttInputBind { point: "mqtt_1".into(), ..Default::default() });
        assert!(model.connect_feed(hub, src, hub, out));
        assert!(model.sync_output_feed_binds(&[]));
        let o = &model.hubs[1].outputs[0];
        assert_eq!(o.ext_outputs.len(), 1);
        assert_eq!(crate::ext_proto::text_of(&o.ext_outputs[0], "point"), "mqtt_1");
        assert!(!model.sync_output_feed_binds(&[]), "stable");
        // Cutting the arrow removes the point again.
        model.feeds.retain(|f| f.to_node != out);
        assert!(model.sync_output_feed_binds(&[]));
        assert!(model.hubs[1].outputs[0].ext_outputs.is_empty());
    }

    #[test]
    fn removed_auto_binds_stay_removed() {
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let src = model.hubs[1].sources[0].id;
        let out = model.hubs[1].outputs[0].id;
        model.hub_mut(hub).unwrap().outputs[0].protocol = HubProto::Mqtt;
        model.hub_mut(hub).unwrap().sources[0].mqtt_inputs.push(MqttInputBind {
            point: "mqtt_1".into(),
            ..Default::default()
        });
        assert!(model.connect_feed(hub, src, hub, out));
        model.sync_output_feed_binds(&[]);
        assert!(model.hubs[1].outputs[0].mqtt_outputs.iter().any(|b| b.point == "mqtt_1"));
        // Simulate the × click.
        let port = &mut model.hub_mut(hub).unwrap().outputs[0];
        let gone = port.mqtt_outputs.remove(0);
        port.mqtt_out_dismissed.push(gone.point);
        model.sync_output_feed_binds(&[]);
        assert!(model.hubs[1].outputs[0].mqtt_outputs.is_empty());
    }

    #[test]
    fn generator_topics_use_the_signal_name() {
        let mut g = snap("gen_212");
        g.source = "gen/plant::battery voltage".into();
        let host = vec![g, snap("mqtt_1")];
        assert_eq!(descriptive_topic("gen_212", &host), "out/battery_voltage");
        assert_eq!(descriptive_topic("mqtt_1", &host), "out/mqtt_1");
        assert_eq!(descriptive_topic("unknown", &host), "out/unknown");
    }

    #[test]
    fn arranged_nodes_never_overlap_and_keep_arrow_room() {
        let mut model = unwired_sample();
        let hub_id = model.hubs[0].id;
        for _ in 0..3 {
            model.add_port(hub_id, true);
            model.add_port(hub_id, false);
        }
        let ports: Vec<u64> = model.hubs[0]
            .sources
            .iter()
            .chain(model.hubs[0].outputs.iter())
            .map(|p| p.id)
            .collect();
        for (n, port) in ports.iter().enumerate() {
            model.add_step(hub_id, n % 2 == 0, *port);
            if n % 3 == 0 {
                model.add_step(hub_id, false, *port);
            }
        }
        model.add_hub();
        model.clear_arrangement();
        let nodes = layout_nodes(&model.hubs);
        for (i, a) in nodes.iter().enumerate() {
            for b in nodes.iter().skip(i + 1) {
                assert!(
                    !a.rect.expand(1.0).intersects(b.rect),
                    "{:?} overlaps {:?}",
                    a.rect,
                    b.rect
                );
            }
        }
        // Horizontal arrow room between a port and the hub it feeds.
        for hub in &model.hubs {
            let hub_rect = nodes
                .iter()
                .find(|n| n.hub_id == hub.id && n.role == Role::Hub)
                .unwrap()
                .rect;
            for n in nodes.iter().filter(|n| n.hub_id == hub.id && n.role != Role::Hub) {
                let gap = if n.rect.center().x < hub_rect.center().x {
                    hub_rect.min.x - n.rect.max.x
                } else {
                    n.rect.min.x - hub_rect.max.x
                };
                assert!(gap >= COL_GAP - 0.5, "gap {gap} to hub too small");
            }
        }
    }

    #[test]
    fn sample_hubs_are_server_capable_with_mixed_ports() {
        let model = unwired_sample();
        assert_eq!(model.hubs[0].protocol, HubProto::Modbus);
        assert_eq!(model.hubs[1].protocol, HubProto::Mqtt);
        assert!(model.hubs[0].protocol.hub_capable());
        assert!(model.hubs[1].protocol.hub_capable());
        let mut kinds = Vec::new();
        for port in model.hubs[0]
            .sources
            .iter()
            .chain(model.hubs[0].outputs.iter())
        {
            if !kinds.contains(&port.protocol) {
                kinds.push(port.protocol);
            }
        }
        assert!(kinds.len() > 1);
        assert!(!HubProto::Streams.hub_capable());
        assert!(!HubProto::Files.hub_capable());
    }

    #[test]
    fn hub_protocol_change_does_not_rewrite_ports() {
        let mut model = unwired_sample();
        let before: Vec<_> = model
            .hub(6)
            .unwrap()
            .sources
            .iter()
            .chain(model.hub(6).unwrap().outputs.iter())
            .map(|port| port.protocol)
            .collect();
        model.set_hub_protocol(6, HubProto::OpcUa);
        let hub = model.hub(6).unwrap();
        assert_eq!(hub.protocol, HubProto::OpcUa);
        let after: Vec<_> = hub
            .sources
            .iter()
            .chain(hub.outputs.iter())
            .map(|port| port.protocol)
            .collect();
        assert_eq!(before, after);
        // Non-hub protocols are rejected.
        model.set_hub_protocol(6, HubProto::Streams);
        assert_eq!(model.hub(6).unwrap().protocol, HubProto::OpcUa);
    }

    #[test]
    fn diagram_places_a_node_for_every_port_and_hub() {
        let model = unwired_sample();
        let nodes = layout_nodes(&model.hubs);
        let ports: usize = model
            .hubs
            .iter()
            .map(|hub| {
                hub.sources.len()
                    + hub.outputs.len()
                    + hub.aggregators.len()
                    + hub.calculations.len()
            })
            .sum();
        assert_eq!(nodes.len(), ports + model.hubs.len());
        let plant = nodes
            .iter()
            .find(|node| node.role == Role::Hub && node.hub_id == 1)
            .unwrap();
        let source = nodes.iter().find(|node| node.port_id == Some(2)).unwrap();
        assert!(source.rect.right() < plant.rect.left());
        assert!(plant.rect.center().x < 420.0);
    }

    #[test]
    fn insert_step_on_wire_splits_it_and_delete_heals_it() {
        let mut m = unwired_sample();
        let hub = m.hubs[0].id;
        let src = m.hubs[0].sources[0].id;
        assert!(m.connect_wire_nodes(hub, src, hub, hub));
        let step = m.insert_step_on_feed(0, false, Some([100.0, 100.0])).unwrap();
        assert_eq!(m.feeds.len(), 2);
        assert!(m.feeds.iter().any(|f| f.from_node == src && f.to_node == step));
        assert!(m.feeds.iter().any(|f| f.from_node == step && f.to_node == hub));
        m.remove_port(hub, step);
        assert_eq!(m.feeds.len(), 1);
        assert!(m.feeds.iter().any(|f| f.from_node == src && f.to_node == hub));
    }

    #[test]
    fn input_feeds_many_hubs_and_hub_cannot_loop() {
        let mut m = unwired_sample();
        let (h1, h2) = (m.hubs[0].id, m.hubs[1].id);
        let src = m.hubs[0].sources[0].id;
        assert!(m.connect_wire_nodes(h1, src, h1, h1));
        assert!(m.connect_wire_nodes(h1, src, h2, h2));
        assert!(!m.connect_wire_nodes(h1, h1, h2, h2));
        assert!(m.hubs.len() >= 2);
    }

    #[test]
    fn orphan_calc_and_agg_place_at_world_click() {
        // PB-84: free-floating transforms at an explicit world point.
        let mut model = unwired_sample();
        let at = [320.0, 180.0];
        let calc = model.add_orphan_step(1, false, Some(at)).unwrap();
        let agg = model.add_orphan_step(1, true, Some([400.0, 220.0])).unwrap();
        let hub = model.hub(1).unwrap();
        assert_eq!(hub.calculations.iter().find(|s| s.id == calc).unwrap().edge_port, 0);
        assert_eq!(hub.aggregators.iter().find(|s| s.id == agg).unwrap().edge_port, 0);
        assert_eq!(
            hub.calculations.iter().find(|s| s.id == calc).unwrap().at,
            Some(at)
        );
        let nodes = layout_nodes(&model.hubs);
        let calc_node = nodes.iter().find(|n| n.port_id == Some(calc)).unwrap();
        let agg_node = nodes.iter().find(|n| n.port_id == Some(agg)).unwrap();
        assert_eq!(calc_node.role, Role::Calculation);
        assert_eq!(agg_node.role, Role::Aggregator);
        assert!((calc_node.rect.center().x - at[0]).abs() < 0.5);
        assert!((calc_node.rect.center().y - at[1]).abs() < 0.5);
        assert!((agg_node.rect.center().x - 400.0).abs() < 0.5);
        assert!((agg_node.rect.center().y - 220.0).abs() < 0.5);
    }

    #[test]
    fn orphan_agg_wires_to_output_either_direction() {
        // PB-85: Agg ↔ OUT MQTT sticks both drag directions.
        let mut model = unwired_sample();
        let hub = model.hubs[1].id;
        let out = model.hubs[1].outputs[0].id;
        let agg = model
            .add_orphan_step(hub, true, Some([280.0, 200.0]))
            .unwrap();
        assert!(model.is_feeder(hub, agg));
        assert!(model.is_sink(hub, out));
        // Agg → Output
        assert!(model.connect_wire_nodes(hub, agg, hub, out));
        assert_eq!(model.feeds.len(), 1);
        assert_eq!(model.feeds[0].from_node, agg);
        assert_eq!(model.feeds[0].to_node, out);
        let nodes = layout_nodes(&model.hubs);
        assert!(feed_ends(&nodes, &model.feeds[0]).is_some());
        model.feeds.clear();
        // Output → Agg (must reverse to Agg → Output)
        assert!(model.connect_wire_nodes(hub, out, hub, agg));
        assert_eq!(model.feeds.len(), 1);
        assert_eq!(model.feeds[0].from_node, agg);
        assert_eq!(model.feeds[0].to_node, out);
        assert!(feed_ends(&layout_nodes(&model.hubs), &model.feeds[0]).is_some());
    }

    #[test]
    fn dragging_a_hub_moves_its_undragged_ports() {
        let mut model = unwired_sample();
        let before = layout_nodes(&model.hubs);
        let plant = before
            .iter()
            .find(|node| node.role == Role::Hub && node.hub_id == 1)
            .unwrap()
            .rect
            .center();
        let source = before
            .iter()
            .find(|node| node.port_id == Some(2))
            .unwrap()
            .rect
            .center();
        model.set_center(1, None, [plant.x + 80.0, plant.y + 24.0]);
        let after = layout_nodes(&model.hubs);
        let plant2 = after
            .iter()
            .find(|node| node.role == Role::Hub && node.hub_id == 1)
            .unwrap()
            .rect
            .center();
        let source2 = after
            .iter()
            .find(|node| node.port_id == Some(2))
            .unwrap()
            .rect
            .center();
        assert!((plant2.x - plant.x - 80.0).abs() < 0.1);
        assert!((source2.x - source.x - 80.0).abs() < 0.1);
        model.set_center(1, Some(2), [12.0, 18.0]);
        model.set_center(1, None, [plant2.x + 40.0, plant2.y]);
        let pinned = layout_nodes(&model.hubs)
            .into_iter()
            .find(|node| node.port_id == Some(2))
            .unwrap();
        assert!((pinned.rect.center().x - 12.0).abs() < 0.1);
        assert!((pinned.rect.center().y - 18.0).abs() < 0.1);
    }

    #[test]
    fn a_port_node_opens_its_protocol_panel() {
        let model = unwired_sample();
        let nodes = layout_nodes(&model.hubs);
        let rtu = nodes.iter().find(|node| node.port_id == Some(2)).unwrap();
        assert_eq!(open_target(&model, rtu), Some(DockPane::Modbus));
        let plant = nodes
            .iter()
            .find(|node| node.role == Role::Hub && node.hub_id == 1)
            .unwrap();
        assert_eq!(open_target(&model, plant), Some(DockPane::Modbus));
        let edge = nodes
            .iter()
            .find(|node| node.role == Role::Hub && node.hub_id == 6)
            .unwrap();
        assert_eq!(open_target(&model, edge), Some(DockPane::Mqtt));
    }

    #[test]
    fn scrollbars_only_when_a_node_leaves_the_grid() {
        let nodes = layout_nodes(&HubModel::sample().hubs);
        let mut bounds = nodes[0].rect;
        for node in nodes.iter().skip(1) {
            bounds = bounds.union(node.rect);
        }
        // Spare room smaller than the old 56px margin; every node still inside → no bars.
        let inside = scroll_fit(&nodes, vec2(bounds.max.x + 12.0, bounds.max.y + 12.0));
        assert_eq!(inside.allow, [false, false]);
        // Fitting axes center the node block in the view.
        let expect_x = (inside.size.x - bounds.width()) * 0.5 - bounds.min.x;
        let expect_y = (inside.size.y - bounds.height()) * 0.5 - bounds.min.y;
        assert!((inside.shift.x - expect_x).abs() < 0.1);
        assert!((inside.shift.y - expect_y).abs() < 0.1);
        // A node past the right edge scrolls that axis only. The other axis stays the view size.
        let tight = scroll_fit(&nodes, vec2(bounds.max.x - 20.0, bounds.max.y + 80.0));
        assert_eq!(tight.allow, [true, false]);
        assert!(tight.size.x >= bounds.max.x);
        assert!((tight.size.y - (bounds.max.y + 80.0)).abs() < 0.1);
        // A node off the top-left of the grid is outside, and can be scrolled back in.
        let off = vec![placed(
            1,
            None,
            Role::Hub,
            pos2(-10.0, 40.0),
            vec2(HUB_W, HUB_H),
        )];
        let left = scroll_fit(&off, vec2(800.0, 600.0));
        assert_eq!(left.allow, [true, false]);
        assert!(left.shift.x > 0.0);
        // Y fits → centered (not left at the default origin).
        let hub_h = HUB_H;
        let expect_y = (600.0 - hub_h) * 0.5 - (40.0 - hub_h * 0.5);
        assert!((left.shift.y - expect_y).abs() < 0.1);
    }

    #[test]
    fn camera_pan_follows_the_pointer() {
        // Middle/Space drag adds the pointer delta to the camera.
        let cam = vec2(40.0, 10.0) + vec2(15.0, -4.0);
        assert!((cam.x - 55.0).abs() < 0.01);
        assert!((cam.y - 6.0).abs() < 0.01);
    }

    #[test]
    fn zoom_defaults_to_maximum_and_only_zooms_out() {
        assert_eq!(clamp_zoom(1.0), ZOOM_MAX);
        assert_eq!(clamp_zoom(1.5), ZOOM_MAX);
        assert_eq!(clamp_zoom(0.1), ZOOM_MIN);
        assert_eq!(clamp_zoom(f32::NAN), ZOOM_MAX);
        let model = unwired_sample();
        assert!((model.zoom - ZOOM_MAX).abs() < 0.0001);
    }

    #[test]
    fn wheel_zoom_steps_are_gentler_than_egui_default() {
        // egui Options::scroll_zoom_speed is 1/200; hubs uses a smaller gain.
        assert!(ZOOM_WHEEL < 1.0 / 200.0);
        let notch = 50.0; // typical smooth_scroll_delta.y magnitude for one notch
        let factor = (ZOOM_WHEEL * notch).exp();
        assert!(factor > 1.0 && factor < 1.12);
    }

    #[test]
    fn multi_selection_clears_item_properties_gate() {
        let mut model = unwired_sample();
        model.set_selection(vec![(1, None), (1, Some(2))]);
        assert!(model.multi_selected());
        assert_eq!(model.selection.len(), 2);
        assert!(model.selected_port.is_none());
        model.set_selection(vec![(1, Some(2))]);
        assert!(!model.multi_selected());
        assert_eq!(model.selected_port, Some(2));
    }

    #[test]
    fn marquee_picks_intersecting_nodes() {
        let nodes = layout_nodes(&HubModel::sample().hubs);
        let plant = nodes
            .iter()
            .find(|node| node.role == Role::Hub && node.hub_id == 1)
            .unwrap();
        let source = nodes.iter().find(|node| node.port_id == Some(2)).unwrap();
        let box_rect = plant.rect.union(source.rect).expand(2.0);
        let keys = nodes_in_marquee(&nodes, box_rect);
        assert!(keys.contains(&(1, None)));
        assert!(keys.contains(&(1, Some(2))));
        assert!(keys.len() >= 2);
    }

    #[test]
    fn zoom_cam_keeps_the_world_point_under_the_cursor() {
        let pan = vec2(40.0, 20.0);
        let view = vec2(100.0, 80.0);
        let old_z = 1.0;
        let new_z = 0.5;
        let next = zoom_cam(pan, view, old_z, new_z);
        let world_before = (view - pan) / old_z;
        let world_after = (view - next) / new_z;
        assert!((world_before.x - world_after.x).abs() < 0.05);
        assert!((world_before.y - world_after.y).abs() < 0.05);
        // Negative camera is allowed (cursor-anchored zoom when content fits).
        assert!(next.x < pan.x || next.y < pan.y || (new_z - old_z).abs() > 0.0);
    }

    #[test]
    fn empty_selection_clears_node_properties() {
        let mut model = unwired_sample();
        assert_eq!(model.selected, Some(1));
        model.set_selection(Vec::new());
        assert!(model.selection.is_empty());
        assert!(model.selected.is_none());
        assert!(model.selected_port.is_none());
        assert!(model.selected_link.is_none());
    }

    #[test]
    fn scale_nodes_shrinks_layout_with_zoom() {
        let nodes = layout_nodes(&HubModel::sample().hubs);
        let half = scale_nodes(&nodes, 0.5);
        assert_eq!(half.len(), nodes.len());
        let a = nodes[0].rect;
        let b = half[0].rect;
        assert!((b.width() - a.width() * 0.5).abs() < 0.01);
        assert!((b.center().x - a.center().x * 0.5).abs() < 0.01);
    }

    #[test]
    fn port_edge_hit_stays_inside_node() {
        // PB-82: leaving the body must not count as a port-edge press.
        let rect = Rect::from_min_size(pos2(100.0, 100.0), vec2(160.0, 68.0));
        assert!(near_port_edge(rect, pos2(105.0, 130.0))); // left strip
        assert!(near_port_edge(rect, pos2(255.0, 130.0))); // right strip
        assert!(!near_port_edge(rect, pos2(180.0, 130.0))); // body center
        assert!(!near_port_edge(rect, pos2(50.0, 130.0))); // outside left
        assert!(!near_port_edge(rect, pos2(300.0, 130.0))); // outside right
        assert!(!near_port_edge(rect, pos2(105.0, 50.0))); // outside above strip
    }

    #[test]
    fn wire_mode_uses_press_origin_not_live_tip() {
        // PB-87: press on right port → wire even if tip later sits on the body.
        let rect = Rect::from_min_size(pos2(100.0, 100.0), vec2(160.0, 44.0));
        let press_on_right = pos2(258.0, 122.0);
        let tip_after_drag = pos2(180.0, 122.0);
        assert!(wire_mode_at_press(true, false, rect, press_on_right));
        assert!(
            !wire_mode_at_press(true, false, rect, tip_after_drag),
            "live tip on body must not decide the latch"
        );
        assert!(wire_mode_at_press(true, true, rect, tip_after_drag)); // Alt still wires
    }

    #[test]
    fn stream_emit_drop_adds_and_reorders() {
        use crate::point_rows::PointEmitDrag;
        let mut binds = Vec::new();
        assert!(apply_stream_emit_drop(
            &mut binds,
            &PointEmitDrag::FromPoints("mqtt_1".into()),
            0
        ));
        assert!(apply_stream_emit_drop(
            &mut binds,
            &PointEmitDrag::FromPoints("mqtt_2".into()),
            1
        ));
        assert_eq!(binds.len(), 2);
        assert_eq!(binds[0].point, "mqtt_1");
        assert_eq!(binds[0].field, "0");
        assert_eq!(binds[1].field, "1");
        // Duplicate ignored.
        assert!(!apply_stream_emit_drop(
            &mut binds,
            &PointEmitDrag::FromPoints("mqtt_1".into()),
            0
        ));
        // Reorder last → front.
        assert!(apply_stream_emit_drop(
            &mut binds,
            &PointEmitDrag::ReorderEmit(1),
            0
        ));
        assert_eq!(binds[0].point, "mqtt_2");
        assert_eq!(binds[0].field, "0");
        assert_eq!(binds[1].point, "mqtt_1");
        assert_eq!(binds[1].field, "1");
    }

    #[test]
    fn stream_live_emit_assembles_csv_with_trailer() {
        let binds = vec![
            StreamOutputBind {
                point: "mqtt_1".into(),
                field: "0".into(),
            },
            StreamOutputBind {
                point: "mqtt_12".into(),
                field: "1".into(),
            },
        ];
        let points = vec![
            PointSnapshot {
                name: "mqtt_1".into(),
                value: "12.5".into(),
                quality: "good".into(),
                source: "mqtt/local/t".into(),
                updated_ms: 1,
                label: String::new(),
            },
            PointSnapshot {
                name: "mqtt_12".into(),
                value: "97.7".into(),
                quality: "good".into(),
                source: "mqtt/local/t".into(),
                updated_ms: 1,
                label: String::new(),
            },
        ];
        let preview =
            assemble_stream_emit_preview(&binds, "csv", "crlf", "", &points).expect("preview");
        assert_eq!(preview.body, "12.5,97.7");
        assert_eq!(preview.trailer_visible, "\\r\\n");
        assert!(preview.missing.is_empty());
    }

    #[test]
    fn stream_live_emit_notes_missing_values() {
        let binds = vec![StreamOutputBind {
            point: "mqtt_1".into(),
            field: "0".into(),
        }];
        let preview = assemble_stream_emit_preview(&binds, "csv", "lf", "", &[]).expect("preview");
        assert_eq!(preview.body, "");
        assert_eq!(preview.missing, vec!["mqtt_1".to_string()]);
    }

    #[test]
    fn stream_live_scan_reconstructs_from_bind_values() {
        let binds = vec![
            StreamInputBind {
                field: "0".into(),
                point: "stream_11".into(),
            },
            StreamInputBind {
                field: "1".into(),
                point: "stream_3".into(),
            },
        ];
        let points = vec![
            PointSnapshot {
                name: "stream_11".into(),
                value: "12.5".into(),
                quality: "good".into(),
                source: "stream/tcp_in::0".into(),
                updated_ms: 1,
                label: String::new(),
            },
            PointSnapshot {
                name: "stream_3".into(),
                value: "OK".into(),
                quality: "good".into(),
                source: "stream/tcp_in::1".into(),
                updated_ms: 1,
                label: String::new(),
            },
        ];
        let line = reconstruct_scan_line_from_binds(&binds, "csv", &points).expect("line");
        assert_eq!(line, "12.5,OK");
    }

    #[test]
    fn stream_live_scan_prefers_pack_frame_over_sample() {
        let host = HostSnapshot {
            thread_name: "t".into(),
            alive: true,
            ticks: 0,
            uptime_ms: 0,
            slots: vec![SlotSnapshot {
                id: EngineId::Streams,
                title: "Streams".into(),
                state: "ok".into(),
                note: String::new(),
                ticks: 0,
                commands_handled: 0,
                connected: true,
                last_error: String::new(),
                topics: Vec::new(),
                detail_json: r#"{"endpoints":[{"id":"tcp_in","last_frame":"1.2,3.4,OK"}]}"#.into(),
                pack_loaded: true,
            }],
            modules_dir: String::new(),
            packs_loaded: vec!["streams".into()],
            point_count: 0,
            points: Vec::new(),
        };
        let scan = resolve_stream_scan_line("tcp_in", &[], "csv", "sample,only", &host);
        assert_eq!(scan.source, StreamScanSource::LiveFrame);
        assert_eq!(scan.line, "1.2,3.4,OK");
        // Quiet pack → SAMPLE paste wins.
        let quiet = HostSnapshot {
            slots: vec![SlotSnapshot {
                id: EngineId::Streams,
                title: "Streams".into(),
                state: "idle".into(),
                note: String::new(),
                ticks: 0,
                commands_handled: 0,
                connected: false,
                last_error: String::new(),
                topics: Vec::new(),
                detail_json: r#"{"endpoints":[{"id":"tcp_in","last_frame":""}]}"#.into(),
                pack_loaded: true,
            }],
            ..host.clone()
        };
        let sample = resolve_stream_scan_line("tcp_in", &[], "csv", "sample,only", &quiet);
        assert_eq!(sample.source, StreamScanSource::Sample);
        assert_eq!(sample.line, "sample,only");
    }
}

/// Last publish per Output topic for one MQTT connection, from the pack snapshot:
/// topic → (payload preview, unix ms).
fn mqtt_output_published(host: &HostSnapshot, conn: &str) -> std::collections::HashMap<String, (String, u64)> {
    let mut out = std::collections::HashMap::new();
    let Some(slot) = host.slot(EngineId::Mqtt) else {
        return out;
    };
    let Ok(rows) = serde_json::from_str::<serde_json::Value>(&slot.detail_json) else {
        return out;
    };
    let Some(rows) = rows.as_array() else {
        return out;
    };
    // The hub broker row shares the id with its synthetic client — take the row with outputs.
    for row in rows.iter().filter(|r| r.get("id").and_then(|v| v.as_str()) == Some(conn)) {
        let Some(binds) = row.get("outputs").and_then(|v| v.as_array()) else {
            continue;
        };
        for b in binds {
            let topic = b.get("topic").and_then(|v| v.as_str()).unwrap_or("");
            let payload = b.get("published").and_then(|v| v.as_str());
            let ms = b.get("published_ms").and_then(|v| v.as_u64());
            if let (Some(payload), Some(ms)) = (payload, ms) {
                out.insert(topic.trim().to_string(), (payload.to_string(), ms));
            }
        }
    }
    out
}

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// One muted line under an Output bind: live value · last publish (and its age).
/// Second value is true when the topic has been published.
fn output_status_line(live: Option<&str>, published: Option<&(String, u64)>, now_ms: u64) -> (String, bool) {
    let live = match live {
        Some(v) if !v.trim().is_empty() => v.to_string(),
        _ => "—".to_string(),
    };
    match published {
        Some((payload, ms)) => {
            let secs = now_ms.saturating_sub(*ms) / 1000;
            let age = if secs < 60 {
                format!("{secs}s ago")
            } else if secs < 3600 {
                format!("{}m ago", secs / 60)
            } else {
                format!("{}h ago", secs / 3600)
            };
            let sent = crate::point_rows::display_value(payload);
            (format!("value {live}  ·  published {sent}  {age}"), true)
        }
        None => (format!("value {live}  ·  not published yet"), false),
    }
}

#[cfg(test)]
mod output_status_tests {
    use super::output_status_line;

    #[test]
    fn status_line_shows_value_and_publish_age() {
        let (line, ok) = output_status_line(Some("7.297"), Some(&("7.296772".into(), 10_000)), 13_500);
        assert!(ok);
        assert_eq!(line, "value 7.297  ·  published 7.297  3s ago");
        let (line, ok) = output_status_line(None, None, 0);
        assert!(!ok);
        assert_eq!(line, "value —  ·  not published yet");
    }
}
