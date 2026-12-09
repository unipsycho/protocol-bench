//! Aggregator node properties — combine members (or one point over time) → host `agg_N`.

use egui::{Align, Layout, RichText, Vec2};
use crate::engine_api::EngineHandle;
use crate::form;
use pb_engine::{
    agg_point_name, fixed_window_ms, min_members, next_fixed_boundary_ms, peek_agg, AggConfig,
    PointSnapshot,
};
use pb_points::{PointValue, Quality};

use crate::hubs::HubStep;
use crate::theme::{font_semi, font_ui, ThemePalette};

/// Function: (id, label, what it does).
const AGG_MODES: &[(&str, &str, &str)] = &[
    ("mean", "Mean", "Average of the values."),
    ("sum", "Sum", "Values added together."),
    ("min", "Min", "Lowest value."),
    ("max", "Max", "Highest value."),
    ("median", "Median", "Middle value (robust to spikes)."),
    ("range", "Range (max − min)", "Spread between highest and lowest."),
    ("delta", "Delta (last − first)", "Change from the oldest to the newest value."),
    ("first", "First", "Oldest value."),
    ("last", "Last", "Newest value."),
    ("count", "Count", "How many values there are."),
    ("any-good", "Any good", "Good if any member has good quality. Uses current values only."),
    ("majority", "Majority", "Most common current value. Uses current values only."),
];

/// How values are gathered before the function runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WindowKind {
    Current,
    Fixed,
    Sliding,
    Samples,
}

impl WindowKind {
    const ALL: [WindowKind; 4] = [Self::Current, Self::Fixed, Self::Sliding, Self::Samples];

    fn label(self) -> &'static str {
        match self {
            Self::Current => "Current values",
            Self::Fixed => "Fixed interval",
            Self::Sliding => "Sliding time window",
            Self::Samples => "Last N samples",
        }
    }

    fn describe(self) -> &'static str {
        match self {
            Self::Current => "Combines the members' current values; updates whenever a member changes. Needs two or more members.",
            Self::Fixed => "Collects samples over a clock-aligned interval and outputs one value when it closes (e.g. every 10 s at :00, :10, :20). Output changes once per interval.",
            Self::Sliding => "Uses the samples from the trailing time frame; updates whenever a new sample arrives, so the output can change many times per window.",
            Self::Samples => "Uses the most recent N samples; updates whenever a new sample arrives.",
        }
    }

    /// Spec prefix stored in the project (`b:` / `t:` / `n:`).
    fn of(spec: &str) -> Self {
        let t = spec.trim();
        if t.starts_with("b:") {
            Self::Fixed
        } else if t.starts_with("t:") {
            Self::Sliding
        } else if t.starts_with("n:") || t.parse::<usize>().is_ok_and(|n| n > 0) {
            Self::Samples
        } else {
            Self::Current
        }
    }

    /// Time frames offered for this kind: (spec, label).
    fn frames(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Current => &[],
            Self::Fixed => &[
                ("b:5", "Every 5 s"),
                ("b:10", "Every 10 s"),
                ("b:15", "Every 15 s"),
                ("b:30", "Every 30 s"),
                ("b:60", "Every 1 min"),
                ("b:300", "Every 5 min"),
                ("b:600", "Every 10 min"),
                ("b:900", "Every 15 min"),
                ("b:3600", "Every 1 h"),
            ],
            Self::Sliding => &[
                ("t:5", "Last 5 s"),
                ("t:10", "Last 10 s"),
                ("t:15", "Last 15 s"),
                ("t:30", "Last 30 s"),
                ("t:60", "Last 1 min"),
                ("t:300", "Last 5 min"),
                ("t:600", "Last 10 min"),
                ("t:900", "Last 15 min"),
                ("t:3600", "Last 1 h"),
            ],
            Self::Samples => &[
                ("n:5", "Last 5 samples"),
                ("n:10", "Last 10 samples"),
                ("n:20", "Last 20 samples"),
                ("n:50", "Last 50 samples"),
            ],
        }
    }

    /// Spec used when switching to this kind.
    fn default_spec(self) -> &'static str {
        match self {
            Self::Current => "none",
            Self::Fixed => "b:60",
            Self::Sliding => "t:10",
            Self::Samples => "n:10",
        }
    }
}

/// Switch window kind, keeping the same length when the new kind offers it.
fn switch_kind(spec: &str, to: WindowKind) -> String {
    // Only time lengths carry over (fixed ↔ sliding); sample counts are not seconds.
    let timed = matches!(WindowKind::of(spec), WindowKind::Fixed | WindowKind::Sliding);
    let secs = if timed { spec.trim().get(2..).unwrap_or("") } else { "" };
    let same = match to {
        WindowKind::Fixed => format!("b:{secs}"),
        WindowKind::Sliding => format!("t:{secs}"),
        _ => String::new(),
    };
    if to.frames().iter().any(|(k, _)| *k == same) {
        same
    } else {
        to.default_spec().to_string()
    }
}

fn frame_label(spec: &str) -> String {
    WindowKind::of(spec)
        .frames()
        .iter()
        .find(|(k, _)| *k == spec.trim())
        .map(|(_, l)| l.to_string())
        .unwrap_or_else(|| spec.trim().to_string())
}

/// Build engine aggregator configs from hub steps with ≥1 configured member.
pub fn configs_from_hubs(hubs: &crate::hubs::HubModel) -> Vec<AggConfig> {
    let mut out = Vec::new();
    for hub in &hubs.hubs {
        for step in &hub.aggregators {
            let members: Vec<String> = step
                .members
                .iter()
                .map(|m| m.trim().to_string())
                .filter(|m| !m.is_empty())
                .collect();
            if members.is_empty() {
                continue;
            }
            out.push(AggConfig {
                id: step.id,
                label: step.label.clone(),
                mode: if step.agg_mode.trim().is_empty() {
                    "mean".into()
                } else {
                    step.agg_mode.clone()
                },
                window: if step.agg_window.trim().is_empty() {
                    "none".into()
                } else {
                    step.agg_window.clone()
                },
                members,
            });
        }
    }
    out
}

fn config_from_step(step: &HubStep) -> AggConfig {
    AggConfig {
        id: step.id,
        label: step.label.clone(),
        mode: step.agg_mode.clone(),
        window: step.agg_window.clone(),
        members: step.members.clone(),
    }
}

fn mode_label(id: &str) -> &str {
    AGG_MODES
        .iter()
        .find(|(k, _, _)| *k == id)
        .map(|(_, l, _)| *l)
        .unwrap_or(id)
}

fn mode_describe(id: &str) -> &'static str {
    AGG_MODES
        .iter()
        .find(|(k, _, _)| *k == id)
        .map(|(_, _, d)| *d)
        .unwrap_or("")
}

/// Paint aggregator inspector. Returns true when mutated.
pub fn paint_node_props(
    ui: &mut egui::Ui,
    step: &mut HubStep,
    p: &ThemePalette,
    host_points: &[PointSnapshot],
    engine: &EngineHandle,
) -> bool {
    let mut dirty = false;
    let step_id = step.id;
    let point_names: Vec<String> = host_points
        .iter()
        .filter(|pt| !pt.name.starts_with("agg_"))
        .map(|pt| pt.name.clone())
        .collect();

    ui.label(
        RichText::new(
            "Combine member points into one derived host point. With a window, one point is enough: \
             its history is combined (e.g. max every minute).",
        )
            .font(font_ui(12.0))
            .color(p.muted),
    );
    ui.add_space(10.0);

    // 1) Function — what is computed.
    if form::flow(ui, step, p, vec![
        form::Cell::grow_to("Function", 100.0, 240.0, |ui, w, step: &mut HubStep| {
            let mut mode = step.agg_mode.clone();
            egui::ComboBox::from_id_salt(("pb_agg_mode", step_id))
                .selected_text(mode_label(&mode))
                .width(w)
                .show_ui(ui, |ui| {
                    for (id, label, desc) in AGG_MODES {
                        ui.selectable_value(&mut mode, (*id).to_string(), *label)
                            .on_hover_text(*desc);
                    }
                });
            let changed = mode != step.agg_mode;
            step.agg_mode = mode;
            changed
        }),
    ]) {
        dirty = true;
    }
    ui.label(RichText::new(mode_describe(&step.agg_mode)).font(font_ui(11.5)).color(p.muted));
    ui.add_space(8.0);

    // 2) Window type — how values are gathered; 3) time frame for that type.
    let kind = WindowKind::of(&step.agg_window);
    let current_only = matches!(step.agg_mode.as_str(), "any-good" | "majority");
    if form::flow(ui, step, p, vec![
        form::Cell::grow_to("Window", 100.0, 220.0, |ui, w, step: &mut HubStep| {
            let mut next = kind;
            egui::ComboBox::from_id_salt(("pb_agg_window_kind", step_id))
                .selected_text(kind.label())
                .width(w)
                .show_ui(ui, |ui| {
                    for k in WindowKind::ALL {
                        ui.selectable_value(&mut next, k, k.label()).on_hover_text(k.describe());
                    }
                });
            if next != kind {
                step.agg_window = switch_kind(&step.agg_window, next);
                return true;
            }
            false
        }),
        form::Cell::grow_to(
            if kind == WindowKind::Samples { "Samples" } else { "Time frame" },
            100.0,
            220.0,
            |ui, w, step: &mut HubStep| {
                let frames = WindowKind::of(&step.agg_window).frames();
                if frames.is_empty() {
                    ui.add_enabled_ui(false, |ui| {
                        egui::ComboBox::from_id_salt(("pb_agg_window", step_id))
                            .selected_text("—")
                            .width(w)
                            .show_ui(ui, |_| {});
                    });
                    return false;
                }
                let mut win = step.agg_window.clone();
                egui::ComboBox::from_id_salt(("pb_agg_window", step_id))
                    .selected_text(frame_label(&win))
                    .width(w)
                    .show_ui(ui, |ui| {
                        for (id, label) in frames {
                            ui.selectable_value(&mut win, (*id).to_string(), *label);
                        }
                    });
                let changed = win != step.agg_window;
                step.agg_window = win;
                changed
            },
        ),
    ]) {
        dirty = true;
    }
    let kind = WindowKind::of(&step.agg_window);
    let note = if current_only && kind != WindowKind::Current {
        format!("{} This function ignores the window and uses current values.", kind.describe())
    } else {
        kind.describe().to_string()
    };
    ui.label(RichText::new(note).font(font_ui(11.5)).color(p.muted));

    ui.add_space(12.0);
    ui.label(RichText::new("MEMBERS").font(font_ui(10.5)).color(p.muted));
    ui.add_space(4.0);
    ui.label(
        RichText::new(format!("Output point · {}", agg_point_name(step_id)))
            .font(font_ui(12.0))
            .color(p.muted),
    );
    ui.add_space(6.0);

    let need = min_members(&step.agg_mode, &step.agg_window);
    // Keep a picker row for each member the mode needs.
    while step.members.len() < need {
        step.members.push(String::new());
        dirty = true;
    }

    let mut remove: Option<usize> = None;
    for i in 0..step.members.len() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new(format!("{}", i + 1))
                    .font(font_ui(12.0))
                    .color(p.muted),
            );
            let mut pick = step.members[i].clone();
            let label = if pick.is_empty() {
                "(pick a point)".to_string()
            } else if point_names.iter().any(|n| n == &pick) {
                crate::point_rows::picker_text(ui, &pick)
            } else {
                format!("{pick} (missing)")
            };
            egui::ComboBox::from_id_salt(("pb_agg_member", step_id, i))
                .selected_text(label)
                // Reserve the × (28 + gap) plus the combo button's own padding, or
                // the row overflows and every following row widens with it.
                .width((ui.available_width() - 36.0 - 2.0 * ui.spacing().button_padding.x - 4.0).max(100.0))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut pick, String::new(), "(none)");
                    for name in &point_names {
                        ui.selectable_value(&mut pick, name.clone(), crate::point_rows::picker_text(ui, name));
                    }
                });
            if pick != step.members[i] {
                step.members[i] = pick;
                dirty = true;
            }
            if step.members.len() > need
                && ui
                    .add(egui::Button::new(RichText::new("×").font(font_ui(14.0))).min_size(Vec2::new(28.0, 24.0)))
                    .clicked()
            {
                remove = Some(i);
            }
        });
        ui.add_space(4.0);
    }
    if let Some(i) = remove {
        step.members.remove(i);
        dirty = true;
    }

    ui.add_space(4.0);
    if ui
        .add(egui::Button::new(
            RichText::new("Add member").font(font_ui(12.5)),
        ))
        .clicked()
    {
        step.members.push(String::new());
        dirty = true;
    }

    let filled = step
        .members
        .iter()
        .filter(|m| !m.trim().is_empty())
        .count();
    if filled < need {
        ui.add_space(6.0);
        let msg = if need == 1 {
            "Pick a member point to run this aggregator."
        } else if fixed_window_ms(&step.agg_window).is_some() || step.agg_window.trim() != "none" {
            "This mode compares current values: pick at least two member points."
        } else {
            "Pick at least two member points, or choose a window to use one point over time."
        };
        ui.label(
            RichText::new(msg)
                .font(font_ui(12.0))
                .color(p.muted),
        );
    }

    ui.add_space(14.0);
    live_preview(ui, step, host_points, engine, p);

    dirty
}

fn compute_agg_preview(
    step: &HubStep,
    host_points: &[PointSnapshot],
    engine: &EngineHandle,
) -> Option<pb_engine::AggOutput> {
    let cfg = config_from_step(step);
    let lookup = |name: &str| {
        host_points.iter().find(|pt| pt.name == name).map(|pt| {
            let value = pt
                .value
                .parse::<f64>()
                .map(PointValue::F64)
                .unwrap_or_else(|_| PointValue::String(pt.value.clone()));
            let quality = match pt.quality.as_str() {
                "bad" => Quality::Bad,
                "uncertain" => Quality::Uncertain,
                _ => Quality::Good,
            };
            pb_engine::MemberReading {
                name: pt.name.clone(),
                value,
                quality,
                updated_ms: pt.updated_ms,
            }
        })
    };
    let peeked = engine
        .agg_runtime()
        .lock()
        .ok()
        .and_then(|rt| peek_agg(&cfg, &rt, &lookup));
    if peeked.is_some() {
        return peeked;
    }
    // Fixed windows hold their last result, and a remote engine's runtime
    // isn't visible here, so show the published output point instead.
    let name = agg_point_name(cfg.id);
    host_points.iter().find(|pt| pt.name == name).map(|pt| pb_engine::AggOutput {
        name: name.clone(),
        value: pt.value.clone(),
        quality: match pt.quality.as_str() {
            "bad" => Quality::Bad,
            "uncertain" => Quality::Uncertain,
            _ => Quality::Good,
        },
    })
}

fn live_preview(
    ui: &mut egui::Ui,
    step: &HubStep,
    host_points: &[PointSnapshot],
    engine: &EngineHandle,
    p: &ThemePalette,
) {
    ui.label(RichText::new("LIVE PREVIEW").font(font_ui(10.5)).color(p.muted));
    ui.add_space(4.0);
    let filled: Vec<&str> = step
        .members
        .iter()
        .map(|m| m.trim())
        .filter(|m| !m.is_empty())
        .collect();
    let need = min_members(&step.agg_mode, &step.agg_window);
    if filled.len() < need {
        ui.label(
            RichText::new(if need == 1 {
                "Preview needs a member."
            } else {
                "Preview needs two or more members."
            })
            .font(font_ui(12.0))
            .color(p.muted),
        );
        return;
    }
    if let Some(len_ms) = fixed_window_ms(&step.agg_window) {
        let next = next_fixed_boundary_ms(pb_points::now_ms(), len_ms);
        let at = chrono::DateTime::from_timestamp_millis(next as i64)
            .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string())
            .unwrap_or_default();
        ui.label(
            RichText::new(format!("Updates once per window · next at {at}"))
                .font(font_ui(11.5))
                .color(p.muted),
        );
        ui.add_space(4.0);
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }

    // PB-64: cache preview until member stamps/values or config change.
    let mut key = format!(
        "{}|{}|{}",
        step.agg_mode,
        step.agg_window,
        step.members.join(",")
    );
    for name in &filled {
        if let Some(pt) = host_points.iter().find(|pt| pt.name == *name) {
            key.push_str(&format!("|{}:{}:{}", pt.name, pt.updated_ms, pt.value));
        } else {
            key.push_str(&format!("|{name}:missing"));
        }
    }
    if let Some(pt) = host_points.iter().find(|pt| pt.name == agg_point_name(step.id)) {
        key.push_str(&format!("|out:{}:{}", pt.updated_ms, pt.value));
    }
    // Windowed history changes without member updates: refresh each second.
    if !step.agg_window.trim().is_empty() {
        key.push_str(&format!("|t:{}", pb_points::now_ms() / 1000));
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }
    let cache_id = egui::Id::unique(("pb_agg_live", step.id));
    let out = if let Some((k, cached)) = ui
        .ctx()
        .data(|d| d.get_temp::<(String, Option<pb_engine::AggOutput>)>(cache_id))
    {
        if k == key {
            cached
        } else {
            let computed = compute_agg_preview(step, host_points, engine);
            ui.ctx()
                .data_mut(|d| d.insert_temp(cache_id, (key, computed.clone())));
            computed
        }
    } else {
        let computed = compute_agg_preview(step, host_points, engine);
        ui.ctx()
            .data_mut(|d| d.insert_temp(cache_id, (key, computed.clone())));
        computed
    };

    match out {
        Some(o) => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(&o.name).font(font_ui(12.0)).color(p.muted));
                ui.label(RichText::new("→").font(font_ui(13.0)).color(p.muted));
                ui.label(RichText::new(o.value).font(font_semi(13.0)).color(p.accent));
                ui.label(
                    RichText::new(o.quality.label())
                        .font(font_ui(11.5))
                        .color(p.muted),
                );
            });
            ui.add_space(4.0);
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for name in filled {
                    if let Some(pt) = host_points.iter().find(|pt| pt.name == name) {
                        ui.label(
                            RichText::new(format!("{name}={}", pt.value))
                                .font(font_ui(11.5))
                                .color(p.text),
                        );
                    } else {
                        ui.label(
                            RichText::new(format!("{name}=?"))
                                .font(font_ui(11.5))
                                .color(p.muted),
                        );
                    }
                }
            });
        }
        None => {
            ui.label(
                RichText::new(if fixed_window_ms(&step.agg_window).is_some() {
                    "Collecting the first window…"
                } else {
                    "Waiting for live member values…"
                })
                    .font(font_ui(12.0))
                    .color(p.muted),
            );
        }
    }
}

#[cfg(test)]
mod window_picker_tests {
    use super::*;

    #[test]
    fn kind_round_trips_stored_specs() {
        assert_eq!(WindowKind::of("none"), WindowKind::Current);
        assert_eq!(WindowKind::of(""), WindowKind::Current);
        assert_eq!(WindowKind::of("b:10"), WindowKind::Fixed);
        assert_eq!(WindowKind::of("t:10"), WindowKind::Sliding);
        assert_eq!(WindowKind::of("n:5"), WindowKind::Samples);
        assert_eq!(WindowKind::of("5"), WindowKind::Samples);
    }

    #[test]
    fn switching_keeps_length_when_offered() {
        assert_eq!(switch_kind("t:10", WindowKind::Fixed), "b:10");
        assert_eq!(switch_kind("b:300", WindowKind::Sliding), "t:300");
        assert_eq!(switch_kind("t:10", WindowKind::Samples), "n:10");
        assert_eq!(switch_kind("n:5", WindowKind::Fixed), "b:60");
        assert_eq!(switch_kind("b:60", WindowKind::Current), "none");
    }

    #[test]
    fn fixed_frames_cover_requested_rates() {
        for spec in ["b:5", "b:15", "b:30", "b:60", "b:300"] {
            assert!(WindowKind::Fixed.frames().iter().any(|(k, _)| *k == spec), "{spec}");
            assert!(fixed_window_ms(spec).is_some(), "engine parses {spec}");
        }
    }
}
