//! Shared Points table (headers + columns + live values).
//!
//! Used by the Points panel (all points) and Hub Input binds (this node).

use egui::{Align2, Color32, FontId, Id, Pos2, Rect, CornerRadius, Sense, Stroke, Vec2};
use pb_engine::PointSnapshot;

use crate::hubs::{HubModel, HubProto};
use crate::theme::{font_ui, tint, ThemePalette};

/// Drag payload: Points bus → Streams emit map, or reorder within that map.
#[derive(Clone, Debug)]
pub enum PointEmitDrag {
    /// Live / bound point id from the Points panel.
    FromPoints(String),
    /// Index into a Streams Output `stream_outputs` list (same-port reorder).
    ReorderEmit(usize),
}

/// Drag payload: Streams Input preview field chip → bind list (`stream_N`).
#[derive(Clone, Debug)]
pub struct StreamScanFieldDrag {
    /// Field index string (`"0"`, `"1"`, …) or empty for whole-line.
    pub field: String,
}

/// Skip placeholder template ids (`mqtt_N`, `stream_N`, …).
pub fn is_draggable_point_id(id: &str) -> bool {
    let id = id.trim();
    !id.is_empty() && !id.ends_with("_N")
}

const ROW_H: f32 = 18.0;
const GAP: f32 = 5.0;
const DOT: f32 = 12.0;
const REMOVE: f32 = 18.0;
/// Breathing room added to each measured column.
const CELL_PAD: f32 = 8.0;
/// Source is the flex column: it absorbs slack and is cropped first.
const SOURCE_MIN: f32 = 48.0;
/// Name only gives ground once Source is at its floor.
const NAME_MIN: f32 = 72.0;
/// LABEL column bounds (longer labels crop; full text in the tooltip).
const LABEL_MIN: f32 = 64.0;
const LABEL_MAX: f32 = 220.0;
const CELL_FONT: f32 = 12.0;
const HEADER_FONT: f32 = 10.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PointsSort {
    #[default]
    Name,
    Label,
    Value,
    Source,
    Updated,
}

/// Sort state for a Points table instance (panel or Input binds).
#[derive(Debug, Clone)]
pub struct PointsTableState {
    pub sort: PointsSort,
    pub ascending: bool,
    /// Show the editable LABEL column (Points panel only).
    pub show_label: bool,
    /// Row whose label is being edited: (point id, text buffer).
    pub edit_label: Option<(String, String)>,
    /// Finished label edit for the caller to store: (point id, new custom label; "" = automatic).
    pub label_commit: Option<(String, String)>,
}

impl Default for PointsTableState {
    fn default() -> Self {
        Self {
            sort: PointsSort::Name,
            ascending: true,
            show_label: false,
            edit_label: None,
            label_commit: None,
        }
    }
}

/// Column geometry for the full Points table.
#[derive(Clone, Copy)]
pub struct PointsCols {
    pub row_w: f32,
    gap: f32,
    dot: f32,
    name: f32,
    label: f32,
    value: f32,
    source: f32,
    updated: f32,
    remove: f32,
}

impl PointsCols {
    /// Auto-fit columns to their content. Value and Updated always get their
    /// full measured width; Source absorbs slack and is cropped first, then
    /// Name down to [`NAME_MIN`]. If even that does not fit, the row grows
    /// past `avail` (the caller's scroll area handles overflow).
    pub fn fit(ui: &egui::Ui, avail: f32, rows: &[PointsTableRow], with_remove: bool) -> Self {
        Self::fit_with(ui, avail, rows, with_remove, false)
    }

    /// [`Self::fit`] with an optional LABEL column after NAME.
    pub fn fit_with(
        ui: &egui::Ui,
        avail: f32,
        rows: &[PointsTableRow],
        with_remove: bool,
        with_label: bool,
    ) -> Self {
        let cell = font_ui(CELL_FONT);
        let head = font_ui(HEADER_FONT);
        let measure = |text: &str, font: &FontId| text_width(ui, text, font);
        // Headers measured with a sort mark so widths don't jump on sort.
        let mut name = measure("NAME ▼", &head);
        let mut value = measure("VALUE ▼", &head);
        let mut updated = measure("UPDATED ▼", &head);
        let mut label = if with_label { measure("LABEL ▼", &head).max(LABEL_MIN) } else { 0.0 };
        for row in rows {
            name = name.max(measure(&row.id, &cell));
            if with_label {
                label = label.max(measure(&row.label, &cell).min(LABEL_MAX));
            }
            value = value.max(measure(&display_value(&row.value), &cell));
            updated = updated.max(measure(&row.updated, &cell));
        }
        name += CELL_PAD;
        value += CELL_PAD;
        updated += CELL_PAD;
        if with_label {
            label += CELL_PAD;
        }

        let remove = if with_remove { REMOVE } else { 0.0 };
        let gaps = GAP * if with_remove { 5.0 } else { 4.0 };
        let avail = avail.max(1.0);
        let mut gaps = gaps + if with_label { GAP } else { 0.0 };
        let mut source = avail - DOT - name - label - value - updated - remove - gaps;
        if source < SOURCE_MIN {
            // Narrow pane: drop Source (it stays in the name tooltip) before cropping names —
            // a column of "…cdab" tails helps nobody, a readable name does.
            gaps -= GAP;
            source = 0.0;
            let room = avail - DOT - label - value - updated - remove - gaps;
            name = name.min(room.max(NAME_MIN));
        }
        let row_w = DOT + name + label + value + source + updated + remove + gaps;
        Self {
            row_w: row_w.max(avail),
            gap: GAP,
            dot: DOT,
            // Slack goes to Source when shown, else to Name.
            name: if source > 0.0 { name } else { name + (avail - row_w).max(0.0) },
            label,
            value,
            source: if source > 0.0 { source + (avail - row_w).max(0.0) } else { 0.0 },
            updated,
            remove,
        }
    }

    /// Source column hidden (narrow pane).
    pub fn source_hidden(&self) -> bool {
        self.source <= 0.0
    }

    pub fn cell_rects(&self, row: Rect) -> (Rect, Rect, Rect, Rect, Rect, Option<Rect>) {
        let (dot, name, _label, value, source, updated, remove) = self.cell_rects_all(row);
        (dot, name, value, source, updated, remove)
    }

    /// LABEL column cell (zero width when hidden).
    pub fn label_rect(&self, row: Rect) -> Rect {
        self.cell_rects_all(row).2
    }

    #[allow(clippy::type_complexity)]
    fn cell_rects_all(&self, row: Rect) -> (Rect, Rect, Rect, Rect, Rect, Rect, Option<Rect>) {
        let y0 = row.min.y;
        let y1 = row.max.y;
        let mut x = row.min.x;
        let dot = Rect::from_min_max(Pos2::new(x, y0), Pos2::new(x + self.dot, y1));
        x += self.dot + self.gap;
        let name = Rect::from_min_max(Pos2::new(x, y0), Pos2::new(x + self.name, y1));
        x += self.name + self.gap;
        let label = Rect::from_min_max(Pos2::new(x, y0), Pos2::new(x + self.label, y1));
        if self.label > 0.0 {
            x += self.label + self.gap;
        }
        let value = Rect::from_min_max(Pos2::new(x, y0), Pos2::new(x + self.value, y1));
        x += self.value + self.gap;
        let source = Rect::from_min_max(Pos2::new(x, y0), Pos2::new(x + self.source, y1));
        if self.source > 0.0 {
            x += self.source + self.gap;
        }
        let updated = Rect::from_min_max(Pos2::new(x, y0), Pos2::new(x + self.updated, y1));
        x += self.updated;
        let remove = if self.remove > 0.0 {
            x += self.gap;
            Some(Rect::from_min_max(
                Pos2::new(x, y0),
                Pos2::new(x + self.remove, y1),
            ))
        } else {
            None
        };
        (dot, name, label, value, source, updated, remove)
    }
}

/// One painted row (live host point or pending Input bind).
#[derive(Clone, Debug)]
pub struct PointsTableRow {
    pub id: String,
    pub source: String,
    pub value: String,
    pub quality: String,
    pub updated: String,
    pub updated_ms: u64,
    /// When set, × removes / click edits this bind index on the Input node.
    pub bind_index: Option<usize>,
    /// Topic / JSON path for Manual edit fill (Input binds only).
    pub topic: String,
    pub path: String,
    /// Display label (custom or automatic); "" = none.
    pub label: String,
    /// `label` is the project's custom label (not filled in automatically).
    pub label_custom: bool,
    /// Another point shares this label.
    pub label_dup: bool,
}

impl PointsTableRow {
    pub fn from_snapshot(point: &PointSnapshot) -> Self {
        let value = if point.value.trim().is_empty() {
            "—".into()
        } else {
            point.value.clone()
        };
        Self {
            id: point.name.clone(),
            source: point.source.clone(),
            value,
            quality: point.quality.clone(),
            updated: format_updated(point.updated_ms),
            updated_ms: point.updated_ms,
            bind_index: None,
            topic: String::new(),
            path: String::new(),
            label: point.label.clone(),
            label_custom: false,
            label_dup: false,
        }
    }
}

/// Labels for this frame's points, kept in egui memory so any point picker can show them.
#[derive(Clone, Default)]
struct FrameLabels(std::sync::Arc<std::collections::HashMap<String, String>>);

/// Publish point labels (from the host snapshot) for [`picker_text`]. Call once per frame.
pub fn publish_labels(ctx: &egui::Context, points: &[PointSnapshot]) {
    let id = Id::new("pb_point_labels");
    let changed = ctx.data(|d| {
        d.get_temp::<FrameLabels>(id).is_none_or(|old| {
            let labelled = points.iter().filter(|p| !p.label.is_empty()).count();
            old.0.len() != labelled || points.iter().any(|p| !p.label.is_empty() && old.0.get(&p.name) != Some(&p.label))
        })
    });
    if changed {
        let map = points.iter().filter(|p| !p.label.is_empty()).map(|p| (p.name.clone(), p.label.clone())).collect();
        ctx.data_mut(|d| d.insert_temp(id, FrameLabels(std::sync::Arc::new(map))));
    }
}

/// Label of a point id published this frame, if any.
pub fn label_of(ctx: &egui::Context, id: &str) -> Option<String> {
    ctx.data(|d| d.get_temp::<FrameLabels>(Id::new("pb_point_labels")))
        .and_then(|m| m.0.get(id).cloned())
}

/// Picker text for a point: "Label · id", or just the id when it has no label.
pub fn picker_text(ui: &egui::Ui, id: &str) -> String {
    match label_of(ui.ctx(), id) {
        Some(l) if l != id => format!("{l} · {id}"),
        _ => id.to_string(),
    }
}

/// Mark custom labels and labels shared by more than one point.
pub fn annotate_labels(rows: &mut [PointsTableRow], custom: &std::collections::BTreeMap<String, String>) {
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for row in rows.iter_mut() {
        if let Some(c) = custom.get(&row.id).filter(|c| !c.trim().is_empty()) {
            row.label = c.trim().to_string();
            row.label_custom = true;
        }
        if !row.label.is_empty() {
            *counts.entry(row.label.to_lowercase()).or_default() += 1;
        }
    }
    for row in rows.iter_mut() {
        row.label_dup = !row.label.is_empty() && counts.get(&row.label.to_lowercase()).copied().unwrap_or(0) > 1;
    }
}

/// One row's display fields for painters that borrow.
#[derive(Clone, Copy)]
pub struct PointRowRef<'a> {
    pub id: &'a str,
    pub source: &'a str,
    pub value: Option<&'a str>,
    pub quality: Option<&'a str>,
    pub updated: Option<&'a str>,
}

impl<'a> PointRowRef<'a> {
    pub fn from_table_row(row: &'a PointsTableRow) -> Self {
        Self {
            id: row.id.as_str(),
            source: row.source.as_str(),
            value: Some(row.value.as_str()),
            quality: Some(row.quality.as_str()),
            updated: Some(row.updated.as_str()),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct PointRowAction {
    pub remove_clicked: bool,
    pub row_clicked: bool,
}

#[derive(Clone, Copy, Default)]
pub struct PointsTableAction {
    pub remove: Option<usize>,
    /// Bind index when a data row (not ×) is clicked — Input Manual edit.
    pub row_clicked: Option<usize>,
}

/// Sort + paint the shared Points table.
///
/// When `drag_from_bus` is true, each real point row is a drag source
/// ([`PointEmitDrag::FromPoints`]) for Streams Output emit maps.
pub fn paint_points_table(
    ui: &mut egui::Ui,
    rows: &mut [PointsTableRow],
    state: &mut PointsTableState,
    p: &ThemePalette,
    id_salt: impl Into<Id>,
    with_remove: bool,
) -> PointsTableAction {
    paint_points_table_ex(ui, rows, state, p, id_salt, with_remove, false)
}

/// Like [`paint_points_table`], with optional bus → emit drag handles.
pub fn paint_points_table_ex(
    ui: &mut egui::Ui,
    rows: &mut [PointsTableRow],
    state: &mut PointsTableState,
    p: &ThemePalette,
    id_salt: impl Into<Id>,
    with_remove: bool,
    drag_from_bus: bool,
) -> PointsTableAction {
    let id_salt = id_salt.into();
    sort_table_rows(rows, state);

    let cols = PointsCols::fit_with(ui, ui.available_width(), rows, with_remove, state.show_label);
    ui.set_min_width(cols.row_w);

    if let Some(col) = paint_points_header(ui, cols, state, p, id_salt) {
        if state.sort == col {
            state.ascending = !state.ascending;
        } else {
            state.sort = col;
            state.ascending = true;
        }
        sort_table_rows(rows, state);
    }
    ui.add_space(2.0);
    ui.separator();
    ui.add_space(1.0);

    let mut out = PointsTableAction::default();
    for row in rows.iter() {
        let row_top = ui.cursor().min;
        let can_drag = drag_from_bus && is_draggable_point_id(&row.id);
        let action = if can_drag {
            let point_id = row.id.clone();
            let drag_id = ui.scope_id().with(("pb_pt_drag", point_id.as_str()));
            let inner = drag_source_keep_grab(
                ui,
                drag_id,
                PointEmitDrag::FromPoints(point_id),
                |ui| {
                    paint_full_row(
                        ui,
                        cols,
                        PointRowRef::from_table_row(row),
                        p,
                        row.bind_index,
                        true,
                    )
                },
            );
            if !ui.ctx().is_being_dragged(drag_id) {
                inner
                    .response
                    .on_hover_cursor(egui::CursorIcon::Grab)
                    .on_hover_text("Drag onto a Streams Output emit list");
            }
            inner.inner
        } else {
            paint_full_row(
                ui,
                cols,
                PointRowRef::from_table_row(row),
                p,
                row.bind_index,
                false,
            )
        };
        if state.show_label {
            let row_rect = Rect::from_min_size(row_top, Vec2::new(cols.row_w, ROW_H));
            label_cell(ui, cols, row_rect, row, state, p, id_salt);
        }
        if action.remove_clicked {
            out.remove = row.bind_index;
        } else if action.row_clicked {
            out.row_clicked = row.bind_index;
        }
    }
    out
}

/// LABEL cell of the row just painted: shows the label (muted when automatic,
/// warning colour when shared) and edits it in place on click.
fn label_cell(
    ui: &mut egui::Ui,
    cols: PointsCols,
    row_rect: Rect,
    row: &PointsTableRow,
    state: &mut PointsTableState,
    p: &ThemePalette,
    id_salt: Id,
) {
    let r = cols.label_rect(row_rect);
    if r.width() <= 0.0 {
        return;
    }
    let editing = state.edit_label.as_ref().is_some_and(|(id, _)| id == &row.id);
    if editing {
        let edit_id = id_salt.with(("label_edit", row.id.as_str()));
        let mut done = None;
        if let Some((_, buf)) = state.edit_label.as_mut() {
            let resp = ui.put(
                r.shrink2(Vec2::new(0.0, 1.0)),
                egui::TextEdit::singleline(buf)
                    .id(edit_id)
                    .font(font_ui(CELL_FONT))
                    .hint_text("automatic"),
            );
            if !resp.has_focus() && !resp.lost_focus() {
                resp.request_focus();
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                done = Some(None);
            } else if resp.lost_focus() {
                done = Some(Some(buf.trim().to_string()));
            }
        }
        if let Some(result) = done {
            if let Some(text) = result {
                // Typing the automatic label back is the same as clearing the custom one.
                let text = if !row.label_custom && text == row.label { String::new() } else { text };
                state.label_commit = Some((row.id.clone(), text));
            }
            state.edit_label = None;
        }
        return;
    }
    let font = font_ui(CELL_FONT);
    let color = if row.label_dup {
        p.warn
    } else if row.label_custom {
        p.text
    } else {
        p.muted
    };
    let shown = if row.label.is_empty() { String::new() } else { fit_text_end(ui, &row.label, &font, (r.width() - CELL_PAD * 0.5).max(1.0)) };
    ui.painter().text(Pos2::new(r.min.x, r.center().y), Align2::LEFT_CENTER, shown, font, color);
    let resp = ui.interact(r, id_salt.with(("label_cell", row.id.as_str())), Sense::click());
    if resp.hovered() {
        ui.painter().rect_stroke(r, CornerRadius::from(3.0), egui::Stroke::new(1.0, tint(p.accent, 60)), egui::StrokeKind::Inside);
    }
    let tip = match (row.label.is_empty(), row.label_custom, row.label_dup) {
        (true, _, _) => "Click to give this point a label".to_string(),
        (_, true, false) => format!("Custom label \"{}\" — click to edit, clear it to go back to the automatic one", row.label),
        (_, false, false) => format!("Automatic label \"{}\" (from register / topic names) — click to override", row.label),
        (_, _, true) => format!("\"{}\" is used by more than one point — click to edit", row.label),
    };
    let resp = resp.on_hover_cursor(egui::CursorIcon::Text).on_hover_text(tip);
    if resp.clicked() {
        let start = if row.label_custom { row.label.clone() } else { String::new() };
        state.edit_label = Some((row.id.clone(), start));
    }
}

/// Like `Ui::dnd_drag_source`, but the dragged row keeps the spot you grabbed under the
/// pointer instead of snapping its center to it.
fn drag_source_keep_grab<Payload: std::any::Any + Send + Sync, R>(
    ui: &mut egui::Ui,
    id: Id,
    payload: Payload,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    if ui.ctx().is_being_dragged(id) {
        egui::DragAndDrop::set_payload(ui.ctx(), payload);
        let layer_id = egui::LayerId::new(egui::Order::Tooltip, id);
        let inner = ui.scope_builder(egui::UiBuilder::new().layer_id(layer_id), add_contents);
        let (origin, pos) = ui.ctx().input(|i| (i.pointer.press_origin(), i.pointer.interact_pos()));
        if let (Some(origin), Some(pos)) = (origin, pos) {
            ui.ctx()
                .transform_layer_shapes(layer_id, egui::emath::TSTransform::from_translation(pos - origin));
        }
        inner
    } else {
        let egui::InnerResponse { inner, response } = ui.scope(add_contents);
        let dnd = ui.interact(response.rect, id, egui::Sense::drag());
        egui::InnerResponse::new(inner, dnd | response)
    }
}

/// Load/store sort state in egui memory (Hub Input inspector).
pub fn table_state_for(ui: &egui::Ui, id_salt: impl Into<Id>) -> PointsTableState {
    let id = Id::unique(("pb_pts_tbl", id_salt.into()));
    ui.ctx()
        .data(|d| d.get_temp::<PointsTableState>(id))
        .unwrap_or_default()
}

pub fn store_table_state(ui: &egui::Ui, id_salt: impl Into<Id>, state: PointsTableState) {
    let id = Id::unique(("pb_pts_tbl", id_salt.into()));
    ui.ctx().data_mut(|d| d.insert_temp(id, state));
}

fn sort_table_rows(rows: &mut [PointsTableRow], state: &PointsTableState) {
    rows.sort_by(|a, b| {
        let ord = match state.sort {
            PointsSort::Name => a.id.cmp(&b.id),
            PointsSort::Label => a.label.to_lowercase().cmp(&b.label.to_lowercase()),
            PointsSort::Value => a.value.cmp(&b.value),
            PointsSort::Source => a.source.cmp(&b.source),
            PointsSort::Updated => a.updated_ms.cmp(&b.updated_ms),
        };
        if state.ascending {
            ord
        } else {
            ord.reverse()
        }
    });
}

fn sort_mark(state: &PointsTableState, col: PointsSort) -> &'static str {
    if state.sort != col {
        return "";
    }
    if state.ascending {
        " ▲"
    } else {
        " ▼"
    }
}

fn paint_points_header(
    ui: &mut egui::Ui,
    cols: PointsCols,
    state: &PointsTableState,
    p: &ThemePalette,
    id_salt: Id,
) -> Option<PointsSort> {
    let (row, _) = ui.allocate_exact_size(Vec2::new(cols.row_w, ROW_H), Sense::hover());
    let (_dot, name_r, value_r, source_r, updated_r, _rm) = cols.cell_rects(row);
    let font = font_ui(HEADER_FONT);
    let mut clicked = None;

    if header_label(
        ui,
        name_r,
        &format!("NAME{}", sort_mark(state, PointsSort::Name)),
        &font,
        p,
        false,
        id_salt.with("name"),
    )
    .clicked()
    {
        clicked = Some(PointsSort::Name);
    }
    if cols.label > 0.0
        && header_label(
            ui,
            cols.label_rect(row),
            &format!("LABEL{}", sort_mark(state, PointsSort::Label)),
            &font,
            p,
            false,
            id_salt.with("label"),
        )
        .clicked()
    {
        clicked = Some(PointsSort::Label);
    }
    if header_label(
        ui,
        value_r,
        &format!("VALUE{}", sort_mark(state, PointsSort::Value)),
        &font,
        p,
        false,
        id_salt.with("value"),
    )
    .clicked()
    {
        clicked = Some(PointsSort::Value);
    }
    if !cols.source_hidden()
        && header_label(
        ui,
        source_r,
        &format!("SOURCE{}", sort_mark(state, PointsSort::Source)),
        &font,
        p,
        false,
        id_salt.with("source"),
    )
    .clicked()
    {
        clicked = Some(PointsSort::Source);
    }
    if header_label(
        ui,
        updated_r,
        &format!("UPDATED{}", sort_mark(state, PointsSort::Updated)),
        &font,
        p,
        true,
        id_salt.with("updated"),
    )
    .clicked()
    {
        clicked = Some(PointsSort::Updated);
    }
    clicked
}

fn header_label(
    ui: &mut egui::Ui,
    rect: Rect,
    text: &str,
    font: &FontId,
    p: &ThemePalette,
    right: bool,
    id: Id,
) -> egui::Response {
    let resp = ui.interact(rect, id, Sense::click());
    let align = if right {
        Align2::RIGHT_CENTER
    } else {
        Align2::LEFT_CENTER
    };
    let pos = if right {
        Pos2::new(rect.max.x, rect.center().y)
    } else {
        Pos2::new(rect.min.x, rect.center().y)
    };
    let color = if resp.hovered() { p.accent } else { p.muted };
    ui.painter().text(pos, align, text, font.clone(), color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Full Points table data row (quality · id · value · source · updated [· ×]).
///
/// When `select_on_hover` is true (Points bus drag sources), wash the whole row
/// under the pointer so the grab target is obvious.
pub fn paint_full_row(
    ui: &mut egui::Ui,
    cols: PointsCols,
    row: PointRowRef<'_>,
    p: &ThemePalette,
    bind_index: Option<usize>,
    select_on_hover: bool,
) -> PointRowAction {
    // Reserve space first; bind-row click is registered last so it wins cell hovers.
    let (rect, _) = ui.allocate_exact_size(Vec2::new(cols.row_w, ROW_H), Sense::hover());
    let (dot_r, name_r, value_r, source_r, updated_r, remove_r) = cols.cell_rects(rect);
    let click_rect = match (bind_index, remove_r) {
        (Some(_), Some(rm)) => Rect::from_min_max(rect.min, Pos2::new(rm.min.x, rect.max.y)),
        (Some(_), None) => rect,
        _ => Rect::NOTHING,
    };
    // Wash under text when the bind row is hot, or when this row is a drag source.
    let hot = if select_on_hover {
        ui.rect_contains_pointer(rect)
    } else {
        bind_index.is_some() && ui.rect_contains_pointer(click_rect)
    };
    if hot {
        let wash = if select_on_hover { rect } else { click_rect };
        ui.painter()
            .rect_filled(wash, CornerRadius::from(4.0), tint(p.accent, 18));
    }

    if let Some(quality) = row.quality {
        paint_quality_dot(ui, dot_r, quality, row.id, p);
    }

    let font = font_ui(CELL_FONT);
    let fit_w = |r: Rect| (r.width() - CELL_PAD * 0.5).max(1.0);
    let name_shown = fit_text_end(ui, row.id, &font, fit_w(name_r));
    let name_resp = paint_cell_text(ui, name_r, &name_shown, font.clone(), p.text, false);
    if cols.source_hidden() && !row.source.is_empty() {
        name_resp.on_hover_text(format!("{}\n{}", row.id, row.source));
    } else if name_shown != row.id {
        name_resp.on_hover_text(row.id);
    }
    if let Some(value) = row.value {
        // Columns are sized so the value is never cropped.
        paint_cell_text(ui, value_r, &display_value(value), font.clone(), p.text, false)
            .on_hover_text(value);
    }
    if !cols.source_hidden() {
        let shown = fit_text_keep_end(ui, row.source, &font, fit_w(source_r));
        paint_cell_text(ui, source_r, &shown, font.clone(), p.muted, false).on_hover_text(row.source);
    }
    if let Some(updated) = row.updated {
        paint_cell_text(ui, updated_r, updated, font, p.muted, true);
    }

    let mut action = PointRowAction::default();
    if let (Some(r), Some(bi)) = (remove_r, bind_index) {
        let click = ui.interact(r, ui.scope_id().with(("rm", bi, row.id)), Sense::click());
        if click.hovered() {
            ui.painter()
                .rect_filled(r, CornerRadius::from(4.0), tint(p.accent, 20));
        }
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            "×",
            font_ui(13.0),
            if click.hovered() { p.accent } else { p.muted },
        );
        if click.clicked() {
            action.remove_clicked = true;
        }
        click.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    // Bind rows: click anywhere except × → Manual edit.
    if let Some(bi) = bind_index {
        let resp = ui.interact(
            click_rect,
            ui.scope_id().with(("bind_row", bi, row.id, row.source)),
            Sense::click(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() && !action.remove_clicked {
            action.row_clicked = true;
        }
        resp.on_hover_text("Click to edit topic in Manual");
    }
    action
}

// Wire-address formats live in `pb_points::addr` (shared with the service).
pub use pb_points::addr::{
    file_bind_source, http_bind_source, las_bind_source, mqtt_bind_source, snmp_bind_source,
    stream_bind_source,
};

/// Wire address for a Modbus register bind: `modbus/<conn>[/u<unit>]::<area>:<addr>:<type>[:<order>]`.
pub fn modbus_bind_source(conn: &str, bind: &crate::hubs::ModbusBind) -> String {
    pb_points::addr::modbus_bind_source(conn, bind.unit as u64, &bind.area, bind.address as u64, &bind.dtype, &bind.order)
}

/// Global Points panel rows: live bus + Hub Input bind / aggregator placeholders.
///
/// Honest empty only when there are no host points and no Input/agg binds.
pub fn rows_for_points_panel(
    hubs: &HubModel,
    host_points: &[PointSnapshot],
) -> Vec<PointsTableRow> {
    let mut rows: Vec<PointsTableRow> = host_points
        .iter()
        .map(PointsTableRow::from_snapshot)
        .collect();
    let mut seen: std::collections::BTreeSet<String> =
        rows.iter().map(|r| r.id.clone()).collect();

    for hub in &hubs.hubs {
        for port in hub.sources.iter().chain(hub.outputs.iter()) {
            match port.protocol {
                HubProto::Mqtt => {
                    let conn = port.mqtt_connection.as_str();
                    for bind in &port.mqtt_inputs {
                        let topic = bind.topic.trim();
                        if topic.is_empty() {
                            continue;
                        }
                        let source = mqtt_bind_source(conn, topic, bind.path.trim());
                        let id = if bind.point.trim().is_empty() {
                            "mqtt_N".to_string()
                        } else {
                            bind.point.trim().to_string()
                        };
                        if seen.contains(&id) {
                            continue;
                        }
                        seen.insert(id.clone());
                        rows.push(PointsTableRow {
                            id,
                            source,
                            value: "—".into(),
                            quality: "uncertain".into(),
                            updated: "—".into(),
                            updated_ms: 0,
                            bind_index: None,
                            topic: bind.topic.clone(),
                            path: bind.path.clone(),
                            label: String::new(),
                            label_custom: false,
                            label_dup: false,
                        });
                    }
                }
                HubProto::OpcUa => {
                    let conn = port.opcua_connection.trim();
                    for bind in &port.opcua_inputs {
                        let node = bind.node_id.trim();
                        if node.is_empty() {
                            continue;
                        }
                        let source = if conn.is_empty() {
                            format!("opcua/{node}")
                        } else {
                            format!("opcua/{conn}/{node}")
                        };
                        let id = if bind.point.trim().is_empty() {
                            "opc_N".to_string()
                        } else {
                            bind.point.trim().to_string()
                        };
                        if seen.contains(&id) {
                            continue;
                        }
                        seen.insert(id.clone());
                        rows.push(PointsTableRow {
                            id,
                            source,
                            value: "—".into(),
                            quality: "uncertain".into(),
                            updated: "—".into(),
                            updated_ms: 0,
                            bind_index: None,
                            topic: String::new(),
                            path: String::new(),
                            label: String::new(),
                            label_custom: false,
                            label_dup: false,
                        });
                    }
                }
                HubProto::Http => {
                    let conn = port.http_connection.as_str();
                    for bind in &port.http_inputs {
                        let json_path = bind.json_path.trim();
                        if json_path.is_empty() {
                            continue;
                        }
                        let source =
                            http_bind_source(conn, bind.path.trim(), json_path);
                        let id = if bind.point.trim().is_empty() {
                            "http_N".to_string()
                        } else {
                            bind.point.trim().to_string()
                        };
                        if seen.contains(&id) {
                            continue;
                        }
                        seen.insert(id.clone());
                        rows.push(PointsTableRow {
                            id,
                            source,
                            value: "—".into(),
                            quality: "uncertain".into(),
                            updated: "—".into(),
                            updated_ms: 0,
                            bind_index: None,
                            topic: String::new(),
                            path: bind.json_path.clone(),
                            label: String::new(),
                            label_custom: false,
                            label_dup: false,
                        });
                    }
                }
                HubProto::Streams => {
                    let endpoint = port.stream_endpoint.as_str();
                    for bind in &port.stream_inputs {
                        // Whole-line binds may leave field empty — still list them.
                        let source = stream_bind_source(endpoint, bind.field.trim());
                        let id = if bind.point.trim().is_empty() {
                            "stream_N".to_string()
                        } else {
                            bind.point.trim().to_string()
                        };
                        if seen.contains(&id) {
                            continue;
                        }
                        seen.insert(id.clone());
                        rows.push(PointsTableRow {
                            id,
                            source,
                            value: "—".into(),
                            quality: "uncertain".into(),
                            updated: "—".into(),
                            updated_ms: 0,
                            bind_index: None,
                            topic: String::new(),
                            path: bind.field.clone(),
                            label: String::new(),
                            label_custom: false,
                            label_dup: false,
                        });
                    }
                }
                HubProto::Modbus => {
                    let conn = port.modbus_connection.as_str();
                    for bind in &port.modbus_inputs {
                        let source = modbus_bind_source(conn, bind);
                        let id = if bind.point.trim().is_empty() {
                            "modbus_N".to_string()
                        } else {
                            bind.point.trim().to_string()
                        };
                        if seen.contains(&id) {
                            continue;
                        }
                        seen.insert(id.clone());
                        rows.push(PointsTableRow {
                            id,
                            source,
                            value: "—".into(),
                            quality: "uncertain".into(),
                            updated: "—".into(),
                            updated_ms: 0,
                            bind_index: None,
                            topic: String::new(),
                            path: bind.describe(),
                            label: String::new(),
                            label_custom: false,
                            label_dup: false,
                        });
                    }
                }
                HubProto::Files => {
                    let src = port.file_source.as_str();
                    for bind in &port.file_inputs {
                        let column = bind.column.trim();
                        if column.is_empty() {
                            continue;
                        }
                        let id = if bind.point.trim().is_empty() {
                            "file_N".to_string()
                        } else {
                            bind.point.trim().to_string()
                        };
                        if seen.contains(&id) {
                            continue;
                        }
                        seen.insert(id.clone());
                        rows.push(PointsTableRow {
                            id,
                            source: file_bind_source(src, column),
                            value: "—".into(),
                            quality: "uncertain".into(),
                            updated: "—".into(),
                            updated_ms: 0,
                            bind_index: None,
                            topic: String::new(),
                            path: bind.column.clone(),
                            label: String::new(),
                            label_custom: false,
                            label_dup: false,
                        });
                    }
                }
                HubProto::Snmp => {
                    let target = port.snmp_target.as_str();
                    for bind in &port.snmp_inputs {
                        let oid = bind.oid.trim();
                        if oid.is_empty() {
                            continue;
                        }
                        let source = snmp_bind_source(target, oid);
                        let id = if bind.point.trim().is_empty() {
                            "snmp_N".to_string()
                        } else {
                            bind.point.trim().to_string()
                        };
                        if seen.contains(&id) {
                            continue;
                        }
                        seen.insert(id.clone());
                        rows.push(PointsTableRow {
                            id,
                            source,
                            value: "—".into(),
                            quality: "uncertain".into(),
                            updated: "—".into(),
                            updated_ms: 0,
                            bind_index: None,
                            topic: String::new(),
                            path: bind.oid.clone(),
                            label: String::new(),
                            label_custom: false,
                            label_dup: false,
                        });
                    }
                }
                HubProto::Wits | HubProto::WebSocket | HubProto::Sparkplug | HubProto::Dnp3 | HubProto::Can | HubProto::Gen | HubProto::Dashboard => {
                    let Some(e) = port.protocol.ext() else { continue };
                    for bind in &port.ext_inputs {
                        let Some(source) = crate::ext_proto::bind_source(e, &port.ext_connection, bind) else { continue };
                        let point = crate::ext_proto::text_of(bind, "point");
                        let id = if point.trim().is_empty() { format!("{}_N", e.core().prefix) } else { point.trim().to_string() };
                        if seen.contains(&id) {
                            continue;
                        }
                        seen.insert(id.clone());
                        rows.push(PointsTableRow {
                            id,
                            source,
                            value: "—".into(),
                            quality: "uncertain".into(),
                            updated: "—".into(),
                            updated_ms: 0,
                            bind_index: None,
                            topic: String::new(),
                            path: crate::ext_proto::bind_label(e, bind),
                            label: String::new(),
                            label_custom: false,
                            label_dup: false,
                        });
                    }
                }
                HubProto::Las => {
                    let endpoint = port.las_endpoint.as_str();
                    for bind in &port.las_inputs {
                        let curve = bind.curve.trim();
                        if curve.is_empty() {
                            continue;
                        }
                        let source = las_bind_source(endpoint, curve);
                        let id = if bind.point.trim().is_empty() {
                            "las_N".to_string()
                        } else {
                            bind.point.trim().to_string()
                        };
                        if seen.contains(&id) {
                            continue;
                        }
                        seen.insert(id.clone());
                        rows.push(PointsTableRow {
                            id,
                            source,
                            value: "—".into(),
                            quality: "uncertain".into(),
                            updated: "—".into(),
                            updated_ms: 0,
                            bind_index: None,
                            topic: String::new(),
                            path: bind.curve.clone(),
                            label: String::new(),
                            label_custom: false,
                            label_dup: false,
                        });
                    }
                }
            }
        }
        for step in &hub.aggregators {
            let id = format!("agg_{}", step.id);
            if seen.contains(&id) {
                continue;
            }
            seen.insert(id.clone());
            rows.push(PointsTableRow {
                id,
                source: format!("agg/step/{}", step.id),
                value: "—".into(),
                quality: "uncertain".into(),
                updated: "—".into(),
                updated_ms: 0,
                bind_index: None,
                topic: String::new(),
                path: String::new(),
                label: String::new(),
                label_custom: false,
                label_dup: false,
            });
        }
    }
    rows
}

/// Build table rows for one Input node's binds (live host points + pending placeholders).
pub fn rows_for_input_binds(
    conn: &str,
    binds: &[(String, String, String)],
    host_points: &[PointSnapshot],
) -> Vec<PointsTableRow> {
    // binds: (point, topic, path)
    let mut out = Vec::with_capacity(binds.len());
    for (i, (point, topic, path)) in binds.iter().enumerate() {
        let source = mqtt_bind_source(conn, topic, path);
        if let Some(pt) = find_live_point(point, &source, host_points) {
            let mut row = PointsTableRow::from_snapshot(pt);
            row.bind_index = Some(i);
            row.topic = topic.clone();
            row.path = path.clone();
            // Prefer short id when host already remapped.
            if !is_short_point_id(&row.id) && !point.trim().is_empty() {
                row.id = point.clone();
            } else if !is_short_point_id(&row.id) {
                row.id = "mqtt_N".into();
            }
            if !row.source.starts_with("mqtt/") {
                row.source = source;
            }
            out.push(row);
        } else {
            out.push(PointsTableRow {
                id: if point.trim().is_empty() {
                    "mqtt_N".into()
                } else {
                    point.clone()
                },
                source,
                value: "—".into(),
                quality: "uncertain".into(),
                updated: "—".into(),
                updated_ms: 0,
                bind_index: Some(i),
                topic: topic.clone(),
                path: path.clone(),
                label: String::new(),
                label_custom: false,
                label_dup: false,
            });
        }
    }
    out
}

fn find_live_point<'a>(
    bind_point: &str,
    source: &str,
    host_points: &'a [PointSnapshot],
) -> Option<&'a PointSnapshot> {
    host_points.iter().find(|pt| {
        pt.source == source
            || (!bind_point.trim().is_empty() && pt.name == bind_point)
            || pt.name == source
    })
}

fn is_short_point_id(name: &str) -> bool {
    let Some((proto, rest)) = name.split_once('_') else {
        return false;
    };
    let plen = proto.len();
    (3..=6).contains(&plen) && !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
}

pub fn paint_quality_dot(
    ui: &mut egui::Ui,
    rect: Rect,
    quality: &str,
    id_salt: &str,
    p: &ThemePalette,
) {
    let color = match quality {
        "good" => crate::theme::success(p),
        "bad" => p.err,
        _ => p.warn,
    };
    let r = 3.0;
    ui.painter().circle_filled(rect.center(), r, color);
    ui.painter()
        .circle_stroke(rect.center(), r, Stroke::new(1.0, tint(p.text, 40)));
    ui.interact(rect, ui.scope_id().with(("q", id_salt)), Sense::hover())
        .on_hover_text(quality);
}

pub fn paint_cell_text(
    ui: &mut egui::Ui,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
    right: bool,
) -> egui::Response {
    let resp = ui.interact(
        rect,
        ui.scope_id()
            .with(("cell", rect.min.x.to_bits(), rect.min.y.to_bits(), text)),
        Sense::hover(),
    );
    let painter = ui.painter().with_clip_rect(rect);
    let align = if right {
        Align2::RIGHT_CENTER
    } else {
        Align2::LEFT_CENTER
    };
    let pos = if right {
        Pos2::new(rect.max.x, rect.center().y)
    } else {
        Pos2::new(rect.min.x, rect.center().y)
    };
    painter.text(pos, align, text, font, color);
    resp
}

/// Value as shown in the table: numbers with more than three decimals are rounded to three.
pub(crate) fn display_value(value: &str) -> String {
    let v = flat(value);
    let t = v.trim();
    if let Some((_, frac)) = t.split_once('.') {
        if frac.len() > 3 && frac.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(n) = t.parse::<f64>() {
                let s = format!("{n:.3}");
                return if s == "-0.000" { "0.000".into() } else { s };
            }
        }
    }
    v
}

fn flat(value: &str) -> String {
    value.replace('\n', " ")
}

fn text_width(ui: &egui::Ui, text: &str, font: &FontId) -> f32 {
    ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE)
            .size()
            .x
    })
}

/// Pixel-accurate crop with a leading ellipsis (keeps the end of a path).
fn fit_text_keep_end(ui: &egui::Ui, text: &str, font: &FontId, max_w: f32) -> String {
    let flat = flat(text);
    if text_width(ui, &flat, font) <= max_w {
        return flat;
    }
    let chars: Vec<char> = flat.chars().collect();
    // Binary search the longest suffix that fits after "…".
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let cand: String = std::iter::once('…')
            .chain(chars[chars.len() - mid..].iter().copied())
            .collect();
        if text_width(ui, &cand, font) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    std::iter::once('…')
        .chain(chars[chars.len() - lo..].iter().copied())
        .collect()
}

/// Pixel-accurate crop with a trailing ellipsis.
fn fit_text_end(ui: &egui::Ui, text: &str, font: &FontId, max_w: f32) -> String {
    let flat = flat(text);
    if text_width(ui, &flat, font) <= max_w {
        return flat;
    }
    let chars: Vec<char> = flat.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let cand: String = chars[..mid].iter().copied().chain(std::iter::once('…')).collect();
        if text_width(ui, &cand, font) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().copied().chain(std::iter::once('…')).collect()
}

pub fn format_updated(updated_ms: u64) -> String {
    if updated_ms == 0 {
        return "—".into();
    }
    let age_secs = pb_points::now_ms().saturating_sub(updated_ms) / 1000;

    // Fresh samples read as live.
    if age_secs < 5 {
        return "just now".into();
    }

    const WEEK_SECS: u64 = 7 * 24 * 3600;
    if age_secs < WEEK_SECS {
        if age_secs < 60 {
            return format!(
                "{} second{} ago",
                age_secs,
                if age_secs == 1 { "" } else { "s" }
            );
        }
        let minutes = age_secs / 60;
        if minutes < 60 {
            return format!(
                "{} minute{} ago",
                minutes,
                if minutes == 1 { "" } else { "s" }
            );
        }
        // ≥1h and <1 week: hours only (including multi-day ages).
        let hours = age_secs / 3600;
        return format!(
            "{} hour{} ago",
            hours,
            if hours == 1 { "" } else { "s" }
        );
    }

    // Older than a week: local date + time to the minute.
    let secs = (updated_ms / 1000) as i64;
    match chrono::DateTime::from_timestamp(secs, 0) {
        Some(utc) => utc
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
        None => "—".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, source: &str) -> PointsTableRow {
        PointsTableRow {
            id: id.into(),
            source: source.into(),
            value: "12.5".into(),
            quality: "good".into(),
            updated: "just now".into(),
            updated_ms: 0,
            bind_index: None,
            topic: String::new(),
            path: String::new(),
            label: String::new(),
            label_custom: false,
            label_dup: false,
        }
    }

    /// Run `f` inside a real egui frame so text measurement uses the default fonts.
    fn with_ui(f: impl FnOnce(&egui::Ui)) {
        let ctx = egui::Context::default();
        let mut f = Some(f);
        ctx.run_ui(Default::default(), |root| {
            egui::CentralPanel::default().show(root, |ui| {
                if let Some(f) = f.take() {
                    f(ui);
                }
            });
        }).textures_delta.clear();
    }

    fn rows() -> Vec<PointsTableRow> {
        vec![
            row("blender_rate_bpm", "modbus/blender::hr:0:f32:cdab"),
            row("p1_discharge_psi", "modbus/pump1::hr:0:f32:cdab"),
        ]
    }

    #[test]
    fn display_value_caps_three_decimals() {
        assert_eq!(display_value("3.14159"), "3.142");
        assert_eq!(display_value("12.5"), "12.5");
        assert_eq!(display_value("42"), "42");
        assert_eq!(display_value("-0.00001"), "0.000");
        assert_eq!(display_value("1.5e-7"), "1.5e-7");
        assert_eq!(display_value("RUNNING"), "RUNNING");
    }

    #[test]
    fn wide_pane_shows_every_column_and_fills_the_row() {
        with_ui(|ui| {
            let cols = PointsCols::fit(ui, 900.0, &rows(), false);
            assert!(!cols.source_hidden());
            assert!((cols.row_w - 900.0).abs() < 0.5, "row fills the pane: {}", cols.row_w);
            let (_, name, _, source, updated, rm) = cols.cell_rects(Rect::from_min_size(Pos2::ZERO, Vec2::new(cols.row_w, 20.0)));
            assert!(source.width() > SOURCE_MIN);
            assert!(name.max.x <= source.min.x && source.max.x <= updated.min.x, "columns in order, no overlap");
            assert!(rm.is_none());
        });
    }

    #[test]
    fn narrow_pane_drops_source_before_cropping_names() {
        with_ui(|ui| {
            let wide = PointsCols::fit(ui, 900.0, &rows(), false);
            let full_name = wide.name;
            let cols = PointsCols::fit(ui, 280.0, &rows(), false);
            assert!(cols.source_hidden(), "source hidden at 280px");
            assert!(cols.name >= full_name - 0.5, "names keep their full width: {} vs {}", cols.name, full_name);
            assert!(cols.row_w <= 280.5, "fits without horizontal scroll: {}", cols.row_w);
            let (_, name, value, _, updated, _) = cols.cell_rects(Rect::from_min_size(Pos2::ZERO, Vec2::new(cols.row_w, 20.0)));
            assert!(name.max.x <= value.min.x && value.max.x <= updated.min.x);
        });
    }

    #[test]
    fn tiny_pane_keeps_name_minimum_and_scrolls() {
        with_ui(|ui| {
            let cols = PointsCols::fit(ui, 120.0, &rows(), true);
            assert!(cols.source_hidden());
            assert!(cols.name >= NAME_MIN - 0.5);
            assert!(cols.row_w > 120.0, "row grows past the pane; the scroll area handles it");
        });
    }
}
