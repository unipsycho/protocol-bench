//! Built-in data logger (historian) for Protocol Bench.
//!
//! One SQLite file per project, three tiers:
//!
//! 1. **raw** — one row per logged sample, kept `raw_hours` (default 48 h) for fast zoomed-in
//!    charts.
//! 2. **blocks** — older raw hours compressed into one row per point per hour (see [`codec`]),
//!    kept `compressed_days` (default 90 days).
//! 3. **rollups** — 1-minute and 1-hour min / max / sum / count per point, kept `rollup_days`
//!    (default 2 years). Week, month and year charts read these and never decode blocks.
//!
//! A size cap (default 2 GB) drops the oldest compressed hours first. A monthly backup can write
//! each finished month as CSV, Parquet and / or a standalone SQLite file.
//!
//! The configuration types in this file are always built. The storage engine (SQLite, Parquet)
//! sits behind the default `store` feature so the desktop UI can share the types without it.

pub mod codec;

#[cfg(feature = "store")]
mod backup;
#[cfg(feature = "store")]
mod historian;
#[cfg(feature = "store")]
mod store;

#[cfg(feature = "store")]
pub use backup::{month_bounds, month_label, previous_month};
#[cfg(feature = "store")]
pub use historian::Historian;
#[cfg(feature = "store")]
pub use store::{downsample, Store};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// When one point is logged: a change beyond `deadband`, or `interval_secs` since its last
/// sample (so flat signals still leave a trace). `deadband` 0 = every change.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PointLog {
    #[serde(default)]
    pub deadband: f64,
    #[serde(default = "default_interval")]
    pub interval_secs: u32,
}

fn default_interval() -> u32 {
    60
}

impl Default for PointLog {
    fn default() -> Self {
        PointLog { deadband: 0.0, interval_secs: 60 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackupFormat {
    Csv,
    Parquet,
    Sqlite,
}

impl BackupFormat {
    pub const ALL: [BackupFormat; 3] = [BackupFormat::Csv, BackupFormat::Parquet, BackupFormat::Sqlite];

    pub fn ext(self) -> &'static str {
        match self {
            BackupFormat::Csv => "csv",
            BackupFormat::Parquet => "parquet",
            BackupFormat::Sqlite => "db",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            BackupFormat::Csv => "CSV",
            BackupFormat::Parquet => "Parquet",
            BackupFormat::Sqlite => "SQLite",
        }
    }
}

/// Month-by-month export of logged data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackupConfig {
    /// Write each month once it has finished.
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_formats")]
    pub formats: Vec<BackupFormat>,
    /// Folder for the files; empty = `<config dir>/log-backups/<project>`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dir: String,
}

fn default_formats() -> Vec<BackupFormat> {
    vec![BackupFormat::Csv]
}

impl Default for BackupConfig {
    fn default() -> Self {
        BackupConfig { enabled: false, formats: default_formats(), dir: String::new() }
    }
}

/// The project's `logging` section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoggingConfig {
    /// Master switch; off = nothing new is recorded (stored history is kept).
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Points logged because the user chose them, by point id.
    #[serde(default)]
    pub points: BTreeMap<String, PointLog>,
    /// Settings for points logged because a dashboard chart shows them.
    #[serde(default)]
    pub dashboard_defaults: PointLog,
    #[serde(default = "d_raw_hours")]
    pub raw_hours: u32,
    #[serde(default = "d_compressed_days")]
    pub compressed_days: u32,
    #[serde(default = "d_rollup_days")]
    pub rollup_days: u32,
    /// Database size cap in MB (0 = none). The oldest compressed hours go first.
    #[serde(default = "d_max_mb")]
    pub max_mb: u32,
    #[serde(default)]
    pub backup: BackupConfig,
}

fn yes() -> bool {
    true
}
fn d_raw_hours() -> u32 {
    48
}
fn d_compressed_days() -> u32 {
    90
}
fn d_rollup_days() -> u32 {
    730
}
fn d_max_mb() -> u32 {
    2048
}

impl Default for LoggingConfig {
    fn default() -> Self {
        LoggingConfig {
            enabled: true,
            points: BTreeMap::new(),
            dashboard_defaults: PointLog::default(),
            raw_hours: d_raw_hours(),
            compressed_days: d_compressed_days(),
            rollup_days: d_rollup_days(),
            max_mb: d_max_mb(),
            backup: BackupConfig::default(),
        }
    }
}

impl LoggingConfig {
    /// Read the `logging` section of a project document (absent / broken → defaults).
    pub fn from_project(project: &serde_json::Value) -> LoggingConfig {
        project.get("logging").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }

    /// Clamp settings into sane ranges.
    pub fn sanitized(mut self) -> LoggingConfig {
        self.raw_hours = self.raw_hours.clamp(1, 24 * 30);
        self.compressed_days = self.compressed_days.clamp(1, 3650);
        self.rollup_days = self.rollup_days.clamp(1, 36500);
        for p in self.points.values_mut().chain(std::iter::once(&mut self.dashboard_defaults)) {
            if !p.deadband.is_finite() || p.deadband < 0.0 {
                p.deadband = 0.0;
            }
            p.interval_secs = p.interval_secs.clamp(1, 86_400);
        }
        self
    }
}

/// Why a point is logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogSource {
    Manual,
    Dashboard,
}

/// One logged point as the service reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoggedPoint {
    pub id: String,
    pub source: LogSource,
    pub cfg: PointLog,
}

/// What the logging service reports to the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct HistorianStatus {
    pub enabled: bool,
    pub db_path: String,
    pub db_bytes: u64,
    pub logged: Vec<LoggedPoint>,
    /// Oldest / newest stored sample (ms, 0 = none).
    pub oldest_ms: i64,
    pub newest_ms: i64,
    /// Samples written since the service started.
    pub samples_written: u64,
    pub backup_dir: String,
    /// Last month backed up (`YYYY-MM`), if any.
    pub last_backup: String,
    /// What the backup is doing right now, or how the last run ended.
    pub backup_state: String,
    pub last_error: String,
}

/// Chart points (series of chart tiles) in a dashboard layout document.
pub fn chart_points(layout: &serde_json::Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in layout.get("tiles").and_then(|v| v.as_array()).into_iter().flatten() {
        if t.get("widget").and_then(|v| v.as_str()) != Some("chart") {
            continue;
        }
        for s in t.get("series").and_then(|v| v.as_array()).into_iter().flatten() {
            if let Some(p) = s.get("point").and_then(|v| v.as_str()).filter(|p| !p.is_empty()) {
                if !out.iter().any(|o| o == p) {
                    out.push(p.to_string());
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_and_partial_documents() {
        let c = LoggingConfig::from_project(&serde_json::json!({}));
        assert_eq!(c, LoggingConfig::default());
        assert_eq!((c.raw_hours, c.compressed_days, c.rollup_days, c.max_mb), (48, 90, 730, 2048));
        let c = LoggingConfig::from_project(&serde_json::json!({"logging": {"points": {"mb_1": {"deadband": 0.5}}, "backup": {"enabled": true, "formats": ["parquet", "sqlite"]}}}));
        assert_eq!(c.points["mb_1"], PointLog { deadband: 0.5, interval_secs: 60 });
        assert_eq!(c.backup.formats, vec![BackupFormat::Parquet, BackupFormat::Sqlite]);
        assert!(c.enabled);
        let s = LoggingConfig { raw_hours: 0, ..LoggingConfig::default() }.sanitized();
        assert_eq!(s.raw_hours, 1);
    }

    #[test]
    fn chart_points_come_from_chart_series_only() {
        let l = serde_json::json!({"tiles": [
            {"widget": "numeric", "point": "a"},
            {"widget": "chart", "series": [{"point": "b"}, {"point": ""}, {"point": "c"}]},
            {"widget": "chart", "series": [{"point": "b"}]}
        ]});
        assert_eq!(chart_points(&l), vec!["b", "c"]);
    }
}
