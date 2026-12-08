//! Logging panel — the built-in data logger: which points are logged, how long data is kept,
//! and the monthly backup. Settings live in the project's `logging` section; the service does
//! the logging and reports its status over IPC.

use std::time::{Duration, Instant};

use egui::{Grid, RichText};
use pb_engine::HostSnapshot;
use pb_historian::{BackupFormat, HistorianStatus, LogSource, LoggingConfig, PointLog};

use crate::connection_list::{self, Dot};
use crate::engine_api::EngineHandle;
use crate::theme::{font_semi, font_ui, space, ThemePalette};

/// Panel state: the settings (saved with the project) plus what the service last reported.
#[derive(Debug, Clone, Default)]
pub struct LoggingPanelState {
    pub cfg: LoggingConfig,
    status: Option<HistorianStatus>,
    status_err: String,
    fetched: Option<Instant>,
    add_point: String,
    month: String,
    msg: String,
}

impl LoggingPanelState {
    pub fn new(cfg: LoggingConfig) -> Self {
        Self { cfg, ..Self::default() }
    }

    fn refresh(&mut self, engine: &EngineHandle) {
        if self.fetched.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return;
        }
        self.fetched = Some(Instant::now());
        match engine.history_status().and_then(|v| serde_json::from_value::<HistorianStatus>(v).map_err(|e| e.to_string())) {
            Ok(s) => {
                self.status = Some(s);
                self.status_err.clear();
            }
            Err(e) => self.status_err = e,
        }
    }
}

/// One row of the logged-points table.
struct Row {
    id: String,
    source: LogSource,
    cfg: PointLog,
}

/// Manual points from the settings, plus points the service logs for dashboard charts.
fn rows(st: &LoggingPanelState) -> Vec<Row> {
    let mut out: Vec<Row> = st.cfg.points.iter().map(|(id, c)| Row { id: id.clone(), source: LogSource::Manual, cfg: *c }).collect();
    if let Some(s) = &st.status {
        for l in s.logged.iter().filter(|l| l.source == LogSource::Dashboard && !st.cfg.points.contains_key(&l.id)) {
            out.push(Row { id: l.id.clone(), source: LogSource::Dashboard, cfg: st.cfg.dashboard_defaults });
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

pub fn human_bytes(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.2} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

fn date(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

/// The month before this one, as `YYYY-MM` (the default for "Back up now").
fn last_month() -> String {
    use chrono::Datelike;
    let d = chrono::Local::now();
    if d.month() == 1 {
        format!("{:04}-12", d.year() - 1)
    } else {
        format!("{:04}-{:02}", d.year(), d.month() - 1)
    }
}

fn section(ui: &mut egui::Ui, p: &ThemePalette, title: &str, blurb: &str) {
    ui.add_space(14.0);
    ui.label(RichText::new(title).font(font_semi(14.0)).color(p.text));
    if !blurb.is_empty() {
        ui.label(RichText::new(blurb).font(font_ui(11.5)).color(p.muted));
    }
    ui.add_space(4.0);
}

fn drag_u32(ui: &mut egui::Ui, v: &mut u32, range: std::ops::RangeInclusive<u32>, suffix: &str) -> bool {
    ui.add(egui::DragValue::new(v).range(range).suffix(suffix)).changed()
}

/// Paint the panel. Returns true when the settings changed (the project needs saving).
pub fn paint(ui: &mut egui::Ui, p: &ThemePalette, st: &mut LoggingPanelState, engine: &EngineHandle, host: &HostSnapshot) -> bool {
    st.refresh(engine);
    let mut dirty = false;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        // The dock hands panels a zero horizontal gap; restore the theme gaps so inputs
        // don't sit tight against their labels and neighbours.
        ui.spacing_mut().item_spacing.x = space::ITEM_X;
        ui.spacing_mut().icon_spacing = ui.spacing().icon_spacing.max(6.0);
        ui.add_space(6.0);
        // ---- status ------------------------------------------------------------------------
        let logged = st.status.as_ref().map(|s| s.logged.len()).unwrap_or(0);
        let (dot, text, err) = match &st.status {
            None => (Dot::Idle, "Waiting for the service".to_string(), st.status_err.clone()),
            Some(_) if !st.cfg.enabled => (Dot::Warn, "Logging is off — stored history is kept".to_string(), String::new()),
            Some(s) => {
                let span = if s.oldest_ms > 0 { format!(" · history since {}", date(s.oldest_ms)) } else { String::new() };
                let dot = if s.last_error.is_empty() { if logged > 0 { Dot::Ok } else { Dot::Idle } } else { Dot::Err };
                (dot, format!("Logging {logged} point{} · {}{span}", if logged == 1 { "" } else { "s" }, human_bytes(s.db_bytes)), s.last_error.clone())
            }
        };
        connection_list::status_line(ui, p, dot, &text, &err);
        if let Some(s) = &st.status {
            ui.label(RichText::new(format!("{}  ·  {} samples written since the service started", s.db_path, s.samples_written)).font(font_ui(11.0)).color(p.muted));
        }
        ui.add_space(4.0);
        dirty |= ui.checkbox(&mut st.cfg.enabled, "Log data").on_hover_text("Off stops recording new samples; stored history and backups stay").changed();

        // ---- logged points -----------------------------------------------------------------
        section(ui, p, "Logged points", "A sample is stored when the value moves more than the deadband, and at least once per interval while it holds still. Points on dashboard charts are logged automatically.");
        let table = rows(st);
        let mut remove: Option<String> = None;
        let mut promote: Option<(String, PointLog)> = None;
        if table.is_empty() {
            ui.label(RichText::new("No points logged yet. Add one below, or put a point on a dashboard chart.").font(font_ui(12.0)).color(p.muted));
        } else {
            Grid::new("pb_logging_points").striped(true).num_columns(6).spacing([14.0, 6.0]).show(ui, |ui| {
                for h in ["POINT", "VALUE", "WHY", "DEADBAND", "EVERY", ""] {
                    ui.label(RichText::new(h).font(font_ui(10.5)).color(p.muted));
                }
                ui.end_row();
                for r in &table {
                    let snap = host.points.iter().find(|x| x.name == r.id);
                    match snap.map(|x| x.label.as_str()).filter(|l| !l.is_empty()) {
                        Some(label) => {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(label).font(font_ui(12.5)).color(p.text));
                                ui.label(RichText::new(&r.id).font(font_ui(11.0)).color(p.muted));
                            });
                        }
                        None => {
                            ui.label(RichText::new(&r.id).font(font_ui(12.5)).color(p.text));
                        }
                    }
                    let value = snap.map(|x| x.value.clone()).unwrap_or_else(|| "—".into());
                    ui.label(RichText::new(value).font(font_ui(12.0)).color(p.muted));
                    match r.source {
                        LogSource::Manual => ui.label(RichText::new("chosen").font(font_ui(11.5)).color(p.muted)),
                        LogSource::Dashboard => ui
                            .label(RichText::new("dashboard").font(font_ui(11.5)).color(p.accent))
                            .on_hover_text("Logged because a dashboard chart shows it. Changing its settings makes it a chosen point."),
                    };
                    let mut c = r.cfg;
                    let mut changed = ui.add(egui::DragValue::new(&mut c.deadband).range(0.0..=1e9).speed(0.01).max_decimals(4)).on_hover_text("0 = log every change").changed();
                    changed |= drag_u32(ui, &mut c.interval_secs, 1..=86_400, " s");
                    if changed {
                        promote = Some((r.id.clone(), c));
                    }
                    match r.source {
                        LogSource::Manual => {
                            if ui.small_button("Remove").on_hover_text("Stop logging this point (its stored history is kept until retention removes it)").clicked() {
                                remove = Some(r.id.clone());
                            }
                        }
                        LogSource::Dashboard => {
                            ui.label("");
                        }
                    }
                    ui.end_row();
                }
            });
        }
        if let Some((id, c)) = promote {
            st.cfg.points.insert(id, c);
            dirty = true;
        }
        if let Some(id) = remove {
            st.cfg.points.remove(&id);
            dirty = true;
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let mut names: Vec<&str> = host.points.iter().map(|x| x.name.as_str()).filter(|n| !table.iter().any(|r| r.id == *n)).collect();
            names.sort();
            egui::ComboBox::from_id_salt("pb_logging_add")
                .width(220.0)
                .selected_text(if st.add_point.is_empty() { "Choose a point…".to_string() } else { crate::point_rows::picker_text(ui, &st.add_point) })
                .show_ui(ui, |ui| {
                    for n in names {
                        ui.selectable_value(&mut st.add_point, n.to_string(), crate::point_rows::picker_text(ui, n));
                    }
                });
            if ui.add_enabled(!st.add_point.is_empty(), egui::Button::new("Log this point")).clicked() {
                st.cfg.points.insert(std::mem::take(&mut st.add_point), st.cfg.dashboard_defaults);
                dirty = true;
            }
        });

        // ---- dashboard defaults ------------------------------------------------------------
        section(ui, p, "Dashboard chart points", "Settings for points logged because a dashboard chart shows them.");
        ui.horizontal(|ui| {
            ui.label("Deadband");
            dirty |= ui.add(egui::DragValue::new(&mut st.cfg.dashboard_defaults.deadband).range(0.0..=1e9).speed(0.01).max_decimals(4)).changed();
            ui.add_space(12.0);
            ui.label("At least every");
            dirty |= drag_u32(ui, &mut st.cfg.dashboard_defaults.interval_secs, 1..=86_400, " s");
        });

        // ---- retention ---------------------------------------------------------------------
        section(ui, p, "How long data is kept", "Every sample is kept as is for the first hours, then compressed (about a tenth of the space). Minute and hour summaries keep long charts fast and outlive the samples. When the size cap is reached the oldest compressed data goes first.");
        Grid::new("pb_logging_retention").num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Every sample");
            dirty |= drag_u32(ui, &mut st.cfg.raw_hours, 1..=720, " h");
            ui.label(RichText::new("fastest to chart").font(font_ui(11.0)).color(p.muted));
            ui.end_row();
            ui.label("Compressed samples");
            dirty |= drag_u32(ui, &mut st.cfg.compressed_days, 1..=3650, " days");
            ui.label(RichText::new("full detail, about 1–3 bytes a sample").font(font_ui(11.0)).color(p.muted));
            ui.end_row();
            ui.label("Hourly summaries");
            dirty |= drag_u32(ui, &mut st.cfg.rollup_days, 1..=36_500, " days");
            ui.label(RichText::new("min / max / average per hour, for long trends").font(font_ui(11.0)).color(p.muted));
            ui.end_row();
            ui.label("Size cap");
            dirty |= drag_u32(ui, &mut st.cfg.max_mb, 0..=1_000_000, " MB");
            ui.label(RichText::new("0 = no cap").font(font_ui(11.0)).color(p.muted));
            ui.end_row();
        });

        // ---- backup ------------------------------------------------------------------------
        section(ui, p, "Monthly backup", "When a month ends, its logged samples are written to files you can keep, archive or open elsewhere.");
        dirty |= ui.checkbox(&mut st.cfg.backup.enabled, "Back up each month automatically").changed();
        ui.horizontal(|ui| {
            ui.label("Formats");
            for f in BackupFormat::ALL {
                let mut on = st.cfg.backup.formats.contains(&f);
                let tip = match f {
                    BackupFormat::Csv => "Plain text: time, point, value. Opens in Excel.",
                    BackupFormat::Parquet => "Compact columns for Python, Power BI, DuckDB and data lakes.",
                    BackupFormat::Sqlite => "A standalone SQLite database of the month (samples table and samples_utc view).",
                };
                if ui.checkbox(&mut on, f.title()).on_hover_text(tip).changed() {
                    if on {
                        st.cfg.backup.formats.push(f);
                    } else {
                        st.cfg.backup.formats.retain(|x| *x != f);
                    }
                    dirty = true;
                }
            }
        });
        let mut browse = false;
        ui.horizontal(|ui| {
            ui.label("Folder");
            let hint = st.status.as_ref().map(|s| s.backup_dir.clone()).filter(|d| !d.is_empty()).unwrap_or_else(|| "default folder".into());
            dirty |= ui.add(egui::TextEdit::singleline(&mut st.cfg.backup.dir).hint_text(hint).desired_width(320.0)).changed();
            browse = ui.button("Browse…").clicked();
        });
        if browse {
            let start = st.cfg.backup.dir.clone();
            // Native dialog off the UI thread (Hyprland).
            let picked = std::thread::spawn(move || {
                let mut d = rfd::FileDialog::new();
                if !start.is_empty() {
                    d = d.set_directory(start);
                }
                d.pick_folder()
            })
            .join()
            .ok()
            .flatten();
            if let Some(dir) = picked {
                st.cfg.backup.dir = dir.display().to_string();
                dirty = true;
            }
        }
        if let Some(s) = &st.status {
            let last = if s.last_backup.is_empty() { "none yet".to_string() } else { s.last_backup.clone() };
            ui.label(RichText::new(format!("Last automatic backup: {last}{}", if s.backup_state.is_empty() { String::new() } else { format!("  ·  {}", s.backup_state) })).font(font_ui(11.5)).color(p.muted));
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if st.month.is_empty() {
                st.month = last_month();
            }
            ui.label("Back up month");
            ui.add(egui::TextEdit::singleline(&mut st.month).hint_text("YYYY-MM").desired_width(80.0));
            if ui.button("Back up now").on_hover_text("Write this month with the formats above (save the project first if you just changed them)").clicked() {
                st.msg = match engine.history_backup(st.month.trim()) {
                    Ok(()) => format!("Backing up {}…", st.month.trim()),
                    Err(e) => e,
                };
                st.fetched = None;
            }
        });
        if !st.msg.is_empty() {
            ui.label(RichText::new(&st.msg).font(font_ui(11.5)).color(p.muted));
        }
        ui.add_space(12.0);
    });
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use pb_historian::LoggedPoint;

    #[test]
    fn table_lists_chosen_and_dashboard_points_once() {
        let mut st = LoggingPanelState::default();
        st.cfg.points.insert("b".into(), PointLog { deadband: 1.0, interval_secs: 5 });
        st.status = Some(HistorianStatus {
            logged: vec![
                LoggedPoint { id: "a".into(), source: LogSource::Dashboard, cfg: PointLog::default() },
                LoggedPoint { id: "b".into(), source: LogSource::Manual, cfg: PointLog::default() },
            ],
            ..HistorianStatus::default()
        });
        let r = rows(&st);
        assert_eq!(r.iter().map(|x| (x.id.as_str(), x.source)).collect::<Vec<_>>(), vec![("a", LogSource::Dashboard), ("b", LogSource::Manual)]);
        assert_eq!(r[1].cfg.deadband, 1.0, "chosen settings come from the project");
    }

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(3 << 20), "3.0 MB");
        assert_eq!(human_bytes(5 << 30), "5.00 GB");
    }
}
