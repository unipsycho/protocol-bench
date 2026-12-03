//! Title-drag docking. The top of an area adds a tab; the other edges dock; the center swaps.

use egui::{Color32, Context, Id, LayerId, Order, Painter, Pos2, Rect, CornerRadius, Stroke, Vec2};

use crate::dock::DockPane;
use crate::layout::TileEdge;
use crate::theme::{
    self, tint, ThemePalette, DROP_THRESHOLD, EDGE_BAND, HEADER_H, MIN_PANE, RADIUS, SEP,
};

#[derive(Clone)]
pub struct PaneHit {
    /// Pane the area is showing. Drop commits name the area by this pane.
    pub pane: DockPane,
    /// Every tab in the area, including the active one.
    pub tabs: Vec<DockPane>,
    pub rect: Rect,
    /// Header strip. A drop here adds a tab.
    pub strip: Rect,
    /// Tab chip rects when the area shows a strip of two or more tabs (else empty).
    pub chips: Vec<Rect>,
}

/// Drag payload for a whole area: every tab in the area holding this pane moves together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupDrag(pub DockPane);

/// Width reserved at the left of a tab strip for the group grip.
pub const GROUP_GRIP_W: f32 = 22.0;

/// Tab chip rects inside an area header (shared by painting and drop targeting).
pub fn tab_chip_rects(header: Rect, count: usize) -> Vec<Rect> {
    if count == 0 {
        return Vec::new();
    }
    let right = header.max.x - 44.0;
    let left = header.min.x + GROUP_GRIP_W;
    let gap = 4.0;
    let avail = (right - left - gap * (count.saturating_sub(1) as f32)).max(1.0);
    let width = (avail / count as f32).clamp(1.0, 156.0);
    (0..count)
        .map(|i| {
            let x = left + i as f32 * (width + gap);
            Rect::from_min_max(
                Pos2::new(x, header.min.y + 7.0),
                Pos2::new(x + width, header.max.y - 5.0),
            )
        })
        .collect()
}

/// Insertion slot (0..=len) nearest the pointer along a chip strip.
fn insert_index(chips: &[Rect], x: f32) -> usize {
    chips.iter().position(|c| x < c.center().x).unwrap_or(chips.len())
}

/// Thin vertical caret marking where an insertion lands.
fn caret_at(chips: &[Rect], index: usize) -> Rect {
    let (x, r) = if index < chips.len() {
        (chips[index].min.x - 2.0, chips[index])
    } else {
        let last = chips[chips.len() - 1];
        (last.max.x + 2.0, last)
    };
    Rect::from_center_size(Pos2::new(x, r.center().y), Vec2::new(3.0, r.height() + 6.0))
}

impl PaneHit {
    pub fn area(pane: DockPane, tabs: Vec<DockPane>, rect: Rect) -> Self {
        let strip = Rect::from_min_size(
            rect.min,
            Vec2::new(rect.width(), HEADER_H.min(rect.height())),
        );
        let chips = if tabs.len() >= 2 { tab_chip_rects(strip, tabs.len()) } else { Vec::new() };
        Self {
            pane,
            tabs,
            rect,
            strip,
            chips,
        }
    }
}

#[derive(Clone, Copy)]
pub enum DropCommit {
    Swap {
        a: DockPane,
        b: DockPane,
    },
    /// Add `moving` to the tab strip of the area that holds `target`.
    Tab {
        moving: DockPane,
        target: DockPane,
    },
    Dock {
        moving: DockPane,
        target: DockPane,
        edge: TileEdge,
    },
    /// Insert `moving` before slot `index` of the strip holding `target` (another area).
    TabAt {
        moving: DockPane,
        target: DockPane,
        index: usize,
    },
    /// Move `pane` to slot `index` of its own strip.
    Reorder {
        pane: DockPane,
        index: usize,
    },
    /// Whole-area moves: `member` names the dragged area.
    GroupDock {
        member: DockPane,
        target: DockPane,
        edge: TileEdge,
    },
    GroupMerge {
        member: DockPane,
        target: DockPane,
        index: usize,
    },
    GroupSwap {
        member: DockPane,
        target: DockPane,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeZone {
    Center,
    West,
    East,
    North,
    South,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandingKind {
    Swap,
    Tab,
    SplitLeft,
    SplitRight,
    SplitBottom,
    /// Insertion caret inside a tab strip (`preview` is the caret).
    Insert,
    Blocked,
}

pub struct Landing {
    pub preview: Rect,
    pub label: &'static str,
    pub kind: LandingKind,
    pub commit: Option<DropCommit>,
}

const PAD: f32 = 32.0;
const INSET: f32 = 14.0;

/// Center swap pill plus the four dock pads.
pub fn favnyr_pads(rect: Rect) -> (Rect, [(EdgeZone, Rect); 4]) {
    let swap = Rect::from_center_size(rect.center(), Vec2::new(108.0, 34.0));
    let edges = [
        (
            EdgeZone::North,
            Rect::from_center_size(
                Pos2::new(rect.center().x, rect.top() + INSET + PAD * 0.5),
                Vec2::splat(PAD),
            ),
        ),
        (
            EdgeZone::South,
            Rect::from_center_size(
                Pos2::new(rect.center().x, rect.bottom() - INSET - PAD * 0.5),
                Vec2::splat(PAD),
            ),
        ),
        (
            EdgeZone::West,
            Rect::from_center_size(
                Pos2::new(rect.left() + INSET + PAD * 0.5, rect.center().y),
                Vec2::splat(PAD),
            ),
        ),
        (
            EdgeZone::East,
            Rect::from_center_size(
                Pos2::new(rect.right() - INSET - PAD * 0.5, rect.center().y),
                Vec2::splat(PAD),
            ),
        ),
    ];
    (swap, edges)
}

/// Pads win. The rest of the pane uses the nearest edge, unless the pointer is in the center.
pub fn favnyr_zone(rect: Rect, pos: Pos2) -> EdgeZone {
    let (swap, edges) = favnyr_pads(rect);
    for (zone, pad) in edges {
        if pad.expand(6.0).contains(pos) {
            return zone;
        }
    }
    if swap.expand(8.0).contains(pos) {
        return EdgeZone::Center;
    }
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let rx = ((pos.x - rect.min.x) / w).clamp(0.0, 1.0);
    let ry = ((pos.y - rect.min.y) / h).clamp(0.0, 1.0);
    if rx >= EDGE_BAND && rx <= 1.0 - EDGE_BAND && ry >= EDGE_BAND && ry <= 1.0 - EDGE_BAND {
        return EdgeZone::Center;
    }
    let mut best = EdgeZone::West;
    let mut best_d = rx;
    for (zone, dist) in [
        (EdgeZone::East, 1.0 - rx),
        (EdgeZone::North, ry),
        (EdgeZone::South, 1.0 - ry),
    ] {
        if dist < best_d {
            best = zone;
            best_d = dist;
        }
    }
    let _ = best_d;
    best
}

/// What a release would do if the pointer is over `hit`.
pub fn landing_at(moving: DockPane, hit: &PaneHit, pos: Pos2) -> Landing {
    let tabs = if hit.tabs.is_empty() {
        vec![hit.pane]
    } else {
        hit.tabs.clone()
    };
    let in_area = tabs.contains(&moving);
    // A lone pane has nowhere to dock onto itself.
    if in_area && tabs.len() == 1 {
        return blocked(hit.rect.shrink(4.0));
    }
    let strip = tab_strip(hit);
    let zone = favnyr_zone(hit.rect, pos);
    // Over a strip of chips: insert at the slot under the pointer (reorder in the same area).
    if strip.contains(pos) && !hit.chips.is_empty() {
        let index = insert_index(&hit.chips, pos.x);
        let caret = caret_at(&hit.chips, index);
        let commit = if in_area {
            let from = tabs.iter().position(|t| *t == moving).unwrap_or(0);
            (index != from && index != from + 1).then_some(DropCommit::Reorder { pane: moving, index })
        } else {
            Some(DropCommit::TabAt { moving, target: hit.pane, index })
        };
        return Landing {
            preview: caret,
            label: if in_area { "Move tab" } else { "Insert tab" },
            kind: LandingKind::Insert,
            commit,
        };
    }
    // The header and the top band both add a tab. They do not split the area.
    if strip.contains(pos) || zone == EdgeZone::North {
        if in_area {
            return blocked(strip);
        }
        return Landing {
            preview: strip,
            label: "Add tab",
            kind: LandingKind::Tab,
            commit: Some(DropCommit::Tab {
                moving,
                target: hit.pane,
            }),
        };
    }
    let too_small = match zone {
        EdgeZone::West | EdgeZone::East => hit.rect.width() < MIN_PANE * 2.0 + SEP,
        EdgeZone::South => hit.rect.height() < MIN_PANE * 2.0 + SEP,
        EdgeZone::North | EdgeZone::Center => false,
    };
    let anchor = if in_area {
        tabs.iter()
            .copied()
            .find(|pane| *pane != moving)
            .unwrap_or(hit.pane)
    } else {
        hit.pane
    };
    let (preview, label, kind, edge) = match zone {
        EdgeZone::Center => {
            if moving == hit.pane {
                return blocked(hit.rect.shrink(4.0));
            }
            (hit.rect.shrink(4.0), "Swap", LandingKind::Swap, None)
        }
        EdgeZone::South => (
            bottom_half(hit.rect),
            if too_small { "blocked" } else { "dock bottom" },
            if too_small {
                LandingKind::Blocked
            } else {
                LandingKind::SplitBottom
            },
            Some(TileEdge::South),
        ),
        EdgeZone::West => (
            left_half(hit.rect),
            if too_small { "blocked" } else { "dock left" },
            if too_small {
                LandingKind::Blocked
            } else {
                LandingKind::SplitLeft
            },
            Some(TileEdge::West),
        ),
        EdgeZone::East => (
            right_half(hit.rect),
            if too_small { "blocked" } else { "dock right" },
            if too_small {
                LandingKind::Blocked
            } else {
                LandingKind::SplitRight
            },
            Some(TileEdge::East),
        ),
        EdgeZone::North => return blocked(strip),
    };
    let commit = if kind == LandingKind::Blocked {
        None
    } else if kind == LandingKind::Swap {
        Some(DropCommit::Swap {
            a: moving,
            b: hit.pane,
        })
    } else if let Some(edge) = edge {
        Some(DropCommit::Dock {
            moving,
            target: anchor,
            edge,
        })
    } else {
        None
    };
    Landing {
        preview,
        label,
        kind,
        commit,
    }
}

/// What releasing a dragged area (all its tabs) over `hit` would do.
pub fn landing_for_group(member: DockPane, hit: &PaneHit, pos: Pos2) -> Landing {
    if hit.pane == member || hit.tabs.contains(&member) {
        return blocked(hit.rect.shrink(4.0));
    }
    let strip = tab_strip(hit);
    let zone = favnyr_zone(hit.rect, pos);
    if strip.contains(pos) && !hit.chips.is_empty() {
        let index = insert_index(&hit.chips, pos.x);
        return Landing {
            preview: caret_at(&hit.chips, index),
            label: "Merge tabs here",
            kind: LandingKind::Insert,
            commit: Some(DropCommit::GroupMerge { member, target: hit.pane, index }),
        };
    }
    if strip.contains(pos) || zone == EdgeZone::North {
        let index = hit.tabs.len().max(1);
        return Landing {
            preview: strip,
            label: "Merge tabs",
            kind: LandingKind::Tab,
            commit: Some(DropCommit::GroupMerge { member, target: hit.pane, index }),
        };
    }
    let (preview, label, kind, edge) = match zone {
        EdgeZone::Center => {
            return Landing {
                preview: hit.rect.shrink(4.0),
                label: "Swap",
                kind: LandingKind::Swap,
                commit: Some(DropCommit::GroupSwap { member, target: hit.pane }),
            }
        }
        EdgeZone::South => (bottom_half(hit.rect), "dock group bottom", LandingKind::SplitBottom, TileEdge::South),
        EdgeZone::West => (left_half(hit.rect), "dock group left", LandingKind::SplitLeft, TileEdge::West),
        EdgeZone::East => (right_half(hit.rect), "dock group right", LandingKind::SplitRight, TileEdge::East),
        EdgeZone::North => return blocked(strip),
    };
    let too_small = match edge {
        TileEdge::West | TileEdge::East => hit.rect.width() < MIN_PANE * 2.0 + SEP,
        _ => hit.rect.height() < MIN_PANE * 2.0 + SEP,
    };
    if too_small {
        return Landing { preview, label: "blocked", kind: LandingKind::Blocked, commit: None };
    }
    Landing {
        preview,
        label,
        kind,
        commit: Some(DropCommit::GroupDock { member, target: hit.pane, edge }),
    }
}

fn blocked(preview: Rect) -> Landing {
    Landing {
        preview,
        label: "",
        kind: LandingKind::Blocked,
        commit: None,
    }
}

fn tab_strip(hit: &PaneHit) -> Rect {
    if hit.strip.width() > 1.0 && hit.strip.height() > 1.0 {
        hit.strip
    } else {
        Rect::from_min_size(
            hit.rect.min,
            Vec2::new(hit.rect.width(), HEADER_H.min(hit.rect.height())),
        )
    }
}

pub fn paint_ghost(ctx: &Context, pane: DockPane, pos: Pos2, src: Vec2, p: &ThemePalette) {
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("pb_drag_ghost")));
    let ghost = Rect::from_min_size(
        Pos2::new(pos.x + 16.0, pos.y + 12.0),
        Vec2::new(src.x.clamp(220.0, 420.0), src.y.clamp(140.0, 280.0)),
    );
    let ink = pane.ink(p.is_light);
    painter.rect_filled(ghost, CornerRadius::same(crate::theme::radius::CARD), tint(p.pane, 230));
    painter.rect_stroke(ghost, CornerRadius::same(crate::theme::radius::CARD), Stroke::new(1.5, ink), egui::StrokeKind::Middle);
    let header = Rect::from_min_size(ghost.min, Vec2::new(ghost.width(), HEADER_H));
    painter.rect_filled(
        header,
        egui::epaint::CornerRadiusF32 {
            nw: RADIUS,
            ne: RADIUS,
            sw: 0.0,
            se: 0.0,
        },
        p.header_top,
    );
    let cap = Rect::from_center_size(
        Pos2::new(header.min.x + 12.0, header.center().y),
        Vec2::new(3.0, 16.0),
    );
    painter.rect_filled(cap, CornerRadius::from(1.5), ink);
    let icon = Rect::from_center_size(
        Pos2::new(header.min.x + 32.0, header.center().y),
        Vec2::splat(16.0),
    );
    crate::art::paint_pane_icon(&painter, icon, pane, ink);
    painter.text(
        Pos2::new(header.min.x + 48.0, header.center().y),
        egui::Align2::LEFT_CENTER,
        pane.title(),
        theme::font_semi(15.0),
        p.text,
    );
}

pub fn paint_landing(ctx: &Context, hit: Rect, landing: &Landing, p: &ThemePalette) {
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("pb_favnyr")));
    if landing.kind == LandingKind::Insert {
        paint_insert_caret(&painter, landing, p);
        return;
    }
    let blocked = landing.kind == LandingKind::Blocked;
    let accent = if blocked { p.err } else { p.accent };
    let splitting = matches!(
        landing.kind,
        LandingKind::SplitLeft | LandingKind::SplitRight | LandingKind::SplitBottom
    );
    let marking = splitting || landing.kind == LandingKind::Tab;
    painter.rect_filled(
        hit,
        CornerRadius::same(crate::theme::radius::CARD),
        Color32::from_black_alpha(if marking { 70 } else { 40 }),
    );
    if marking {
        painter.rect_filled(landing.preview, CornerRadius::same(crate::theme::radius::CONTROL), tint(accent, 80));
        painter.rect_stroke(
            landing.preview,
            CornerRadius::same(crate::theme::radius::CONTROL),
            Stroke::new(2.0, accent), egui::StrokeKind::Middle,
);
    }
    let (swap, edges) = favnyr_pads(hit);
    for (zone, pad) in edges {
        let kind = match zone {
            EdgeZone::North => LandingKind::Tab,
            EdgeZone::South => LandingKind::SplitBottom,
            EdgeZone::West => LandingKind::SplitLeft,
            EdgeZone::East => LandingKind::SplitRight,
            EdgeZone::Center => LandingKind::Swap,
        };
        let active = landing.kind == kind;
        painter.circle_filled(
            pad.center(),
            PAD * 0.5,
            if active {
                tint(accent, 220)
            } else {
                tint(p.bar, 210)
            },
        );
        painter.circle_stroke(
            pad.center(),
            PAD * 0.5,
            Stroke::new(1.5, if active { accent } else { p.line }),
        );
        if zone == EdgeZone::North {
            paint_tab_glyph(
                &painter,
                pad.center(),
                if active { p.text } else { p.muted },
            );
        } else {
            paint_chevron(
                &painter,
                pad.center(),
                zone,
                if active { p.text } else { p.muted },
            );
        }
    }
    painter.rect_filled(
        swap,
        CornerRadius::same(crate::theme::radius::CARD),
        if landing.kind == LandingKind::Swap {
            tint(accent, 220)
        } else {
            tint(p.bar, 230)
        },
    );
    painter.rect_stroke(
        swap,
        CornerRadius::same(crate::theme::radius::CARD),
        Stroke::new(
            1.5,
            if landing.kind == LandingKind::Swap {
                accent
            } else {
                p.line
            },
        ), egui::StrokeKind::Middle,
);
    painter.text(
        swap.center(),
        egui::Align2::CENTER_CENTER,
        "Swap",
        theme::font_semi(13.0),
        p.text,
    );
    if !landing.label.is_empty() && landing.kind != LandingKind::Swap {
        let galley = ctx.fonts_mut(|fonts| {
            fonts.layout_no_wrap(landing.label.to_owned(), theme::font_ui(12.5), p.text)
        });
        let chip = Rect::from_center_size(
            landing.preview.center(),
            galley.size() + Vec2::new(20.0, 10.0),
        );
        painter.rect_filled(chip, CornerRadius::same(crate::theme::radius::CONTROL), p.bar);
        painter.rect_stroke(chip, CornerRadius::same(crate::theme::radius::CONTROL), Stroke::new(1.0, accent), egui::StrokeKind::Middle);
        painter.galley(chip.min + Vec2::new(10.0, 5.0), galley, p.text);
    }
}

/// Insertion marker: a glowing caret with end caps between two tab chips.
fn paint_insert_caret(painter: &Painter, landing: &Landing, p: &ThemePalette) {
    let live = landing.commit.is_some();
    let color = if live { p.accent } else { tint(p.muted, 180) };
    let c = landing.preview;
    painter.rect_filled(c.expand2(Vec2::new(4.0, 2.0)), CornerRadius::from(4.0), tint(color, 50));
    painter.rect_filled(c, CornerRadius::from(1.5), color);
    let top = Pos2::new(c.center().x, c.min.y);
    let bot = Pos2::new(c.center().x, c.max.y);
    let tri = |tip: Pos2, dir: f32| {
        egui::Shape::convex_polygon(
            vec![tip, Pos2::new(tip.x - 5.0, tip.y - 6.0 * dir), Pos2::new(tip.x + 5.0, tip.y - 6.0 * dir)],
            color,
            Stroke::NONE,
        )
    };
    painter.add(tri(top + Vec2::new(0.0, 5.0), 1.0));
    painter.add(tri(bot - Vec2::new(0.0, 5.0), -1.0));
}

/// Small tab-shaped ghost that follows the pointer while a tab is moved within a strip.
pub fn paint_tab_ghost(ctx: &Context, pane: DockPane, pos: Pos2, p: &ThemePalette) {
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("pb_drag_ghost")));
    let ink = pane.ink(p.is_light);
    let galley = ctx.fonts_mut(|f| f.layout_no_wrap(pane.title().to_owned(), theme::font_semi(13.0), p.text));
    let w = (galley.size().x + 40.0).clamp(90.0, 200.0);
    let tab = Rect::from_min_size(Pos2::new(pos.x - 18.0, pos.y - 14.0), Vec2::new(w, 28.0));
    let rounding = egui::epaint::CornerRadiusF32 { nw: 6.0, ne: 6.0, sw: 2.0, se: 2.0 };
    painter.rect_filled(tab.translate(Vec2::new(2.0, 3.0)), rounding, Color32::from_black_alpha(70));
    painter.rect_filled(tab, rounding, tint(p.pane, 240));
    painter.rect_filled(Rect::from_min_max(tab.min, Pos2::new(tab.max.x, tab.min.y + 2.0)), rounding, ink);
    painter.rect_stroke(tab, rounding, Stroke::new(1.5, ink), egui::StrokeKind::Middle);
    let icon = Rect::from_center_size(Pos2::new(tab.min.x + 14.0, tab.center().y + 1.0), Vec2::splat(13.0));
    crate::art::paint_pane_icon(&painter, icon, pane, ink);
    painter.galley(Pos2::new(tab.min.x + 26.0, tab.center().y - galley.size().y / 2.0 + 1.0), galley, p.text);
}

/// Panel ghost for a whole area: header shows every tab it carries.
pub fn paint_group_ghost(ctx: &Context, tabs: &[DockPane], active: DockPane, pos: Pos2, src: Vec2, p: &ThemePalette) {
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("pb_drag_ghost")));
    let ghost = Rect::from_min_size(
        Pos2::new(pos.x + 16.0, pos.y + 12.0),
        Vec2::new(src.x.clamp(260.0, 460.0), src.y.clamp(140.0, 280.0)),
    );
    let ink = active.ink(p.is_light);
    painter.rect_filled(ghost.translate(Vec2::new(3.0, 4.0)), CornerRadius::same(crate::theme::radius::CARD), Color32::from_black_alpha(60));
    painter.rect_filled(ghost, CornerRadius::same(crate::theme::radius::CARD), tint(p.pane, 230));
    painter.rect_stroke(ghost, CornerRadius::same(crate::theme::radius::CARD), Stroke::new(1.5, ink), egui::StrokeKind::Middle);
    let header = Rect::from_min_size(ghost.min, Vec2::new(ghost.width(), HEADER_H));
    painter.rect_filled(header, egui::epaint::CornerRadiusF32 { nw: RADIUS, ne: RADIUS, sw: 0.0, se: 0.0 }, p.header_top);
    let chips = tab_chip_rects(header, tabs.len());
    for (pane, chip) in tabs.iter().zip(chips) {
        let on = *pane == active;
        let pink = pane.ink(p.is_light);
        let rounding = egui::epaint::CornerRadiusF32 { nw: 6.0, ne: 6.0, sw: 0.0, se: 0.0 };
        painter.rect_filled(chip, rounding, if on { p.pane } else { p.control });
        painter.rect_filled(Rect::from_min_max(chip.min, Pos2::new(chip.max.x, chip.min.y + 2.0)), rounding, if on { pink } else { tint(pink, 80) });
        if chip.width() >= 26.0 {
            let icon = Rect::from_center_size(Pos2::new(chip.min.x + 13.0, chip.center().y + 1.0), Vec2::splat(13.0));
            crate::art::paint_pane_icon(&painter, icon, *pane, if on { pink } else { p.muted });
        }
        if chip.width() >= 68.0 {
            let clip = Rect::from_min_max(Pos2::new(chip.min.x + 24.0, chip.min.y), Pos2::new(chip.max.x - 6.0, chip.max.y));
            painter.with_clip_rect(clip).text(
                Pos2::new(clip.min.x, chip.center().y + 1.0),
                egui::Align2::LEFT_CENTER,
                pane.title(),
                theme::font_semi(13.0),
                if on { p.text } else { p.muted },
            );
        }
    }
    let n = tabs.len();
    let label = if n == 1 { "Moving 1 panel".to_string() } else { format!("Moving {n} tabs together") };
    painter.text(
        Pos2::new(ghost.center().x, header.max.y + (ghost.max.y - header.max.y) / 2.0),
        egui::Align2::CENTER_CENTER,
        label,
        theme::font_ui(12.5),
        p.muted,
    );
}

/// Group grip: three short bars, drawn at the left of a tab strip.
pub fn paint_group_grip(painter: &Painter, center: Pos2, color: Color32) {
    for i in -1..=1 {
        let y = center.y + i as f32 * 4.0;
        painter.line_segment([Pos2::new(center.x - 4.5, y), Pos2::new(center.x + 4.5, y)], Stroke::new(1.6, color));
    }
}

/// Two sheets, the front one raised. This pad adds a tab instead of splitting.
fn paint_tab_glyph(painter: &Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.4, color);
    let back = Rect::from_center_size(center + Vec2::new(2.0, 1.0), Vec2::new(11.0, 8.0));
    painter.rect_stroke(back, CornerRadius::from(1.5), stroke, egui::StrokeKind::Middle);
    let front = Rect::from_min_max(
        Pos2::new(center.x - 7.0, center.y - 5.0),
        Pos2::new(center.x + 3.0, center.y + 4.0),
    );
    painter.rect_filled(front, CornerRadius::from(1.5), color);
}

fn paint_chevron(painter: &Painter, center: Pos2, zone: EdgeZone, color: Color32) {
    let dir = match zone {
        EdgeZone::North => Vec2::new(0.0, -1.0),
        EdgeZone::South => Vec2::new(0.0, 1.0),
        EdgeZone::West => Vec2::new(-1.0, 0.0),
        EdgeZone::East => Vec2::new(1.0, 0.0),
        EdgeZone::Center => return,
    };
    let tip = center + dir * 6.0;
    let side = Vec2::new(-dir.y, dir.x);
    let base = center - dir * 3.0;
    painter.add(egui::Shape::convex_polygon(
        vec![tip, base + side * 5.0, base - side * 5.0],
        color,
        Stroke::NONE,
    ));
}

fn bottom_half(rect: Rect) -> Rect {
    Rect::from_min_max(Pos2::new(rect.min.x, rect.center().y), rect.max)
}
fn left_half(rect: Rect) -> Rect {
    Rect::from_min_max(rect.min, Pos2::new(rect.center().x, rect.max.y))
}
fn right_half(rect: Rect) -> Rect {
    Rect::from_min_max(Pos2::new(rect.center().x, rect.min.y), rect.max)
}

/// Drag distance accumulated for one pane. Returns true once the gesture is armed.
pub fn arm_drag(ctx: &Context, key: impl std::hash::Hash + std::fmt::Debug, delta: Vec2, source: Vec2) -> bool {
    let key = Id::unique(("pb_drag_acc", key));
    let mut acc = ctx.data(|data| data.get_temp::<f32>(key).unwrap_or(0.0));
    acc += delta.length();
    ctx.data_mut(|data| data.insert_temp(key, acc));
    if acc >= DROP_THRESHOLD {
        ctx.data_mut(|data| data.insert_temp(Id::unique("pb_drag_src_size"), source));
        true
    } else {
        false
    }
}

pub fn clear_drag_arm(ctx: &Context, key: impl std::hash::Hash + std::fmt::Debug) {
    ctx.data_mut(|data| data.remove_temp::<f32>(Id::unique(("pb_drag_acc", key))));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    fn hit() -> PaneHit {
        PaneHit::area(
            DockPane::Points,
            vec![DockPane::Points],
            Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 300.0)),
        )
    }

    #[test]
    fn pads_and_center_pick_a_zone() {
        let rect = hit().rect;
        assert_eq!(favnyr_zone(rect, rect.center()), EdgeZone::Center);
        assert_eq!(favnyr_zone(rect, pos2(200.0, 30.0)), EdgeZone::North);
        assert_eq!(favnyr_zone(rect, pos2(30.0, 150.0)), EdgeZone::West);
        assert_eq!(favnyr_zone(rect, pos2(370.0, 150.0)), EdgeZone::East);
    }

    #[test]
    fn same_pane_does_not_commit() {
        let hit = hit();
        let landing = landing_at(DockPane::Points, &hit, hit.rect.center());
        assert!(landing.commit.is_none());
        assert_eq!(landing.kind, LandingKind::Blocked);
    }

    #[test]
    fn center_swaps_and_the_top_adds_a_tab() {
        let hit = PaneHit::area(
            DockPane::Points,
            vec![DockPane::Points],
            Rect::from_min_max(pos2(0.0, 0.0), pos2(500.0, 420.0)),
        );
        let swap = landing_at(DockPane::Modbus, &hit, hit.rect.center());
        assert!(matches!(swap.commit, Some(DropCommit::Swap { .. })));
        let tab = landing_at(DockPane::Modbus, &hit, pos2(250.0, 30.0));
        assert_eq!(tab.kind, LandingKind::Tab);
        assert!(matches!(
            tab.commit,
            Some(DropCommit::Tab {
                moving: DockPane::Modbus,
                target: DockPane::Points,
            })
        ));
        let below = landing_at(DockPane::Modbus, &hit, pos2(250.0, 390.0));
        assert!(matches!(
            below.commit,
            Some(DropCommit::Dock {
                edge: TileEdge::South,
                ..
            })
        ));
    }

    fn strip_hit() -> PaneHit {
        PaneHit::area(
            DockPane::Points,
            vec![DockPane::Project, DockPane::Points, DockPane::Mappings],
            Rect::from_min_max(pos2(0.0, 0.0), pos2(600.0, 420.0)),
        )
    }

    #[test]
    fn dragging_a_tab_along_its_strip_reorders() {
        let hit = strip_hit();
        let y = hit.chips[0].center().y;
        // Before the first chip → slot 0.
        let first = landing_at(DockPane::Mappings, &hit, pos2(hit.chips[0].min.x + 2.0, y));
        assert_eq!(first.kind, LandingKind::Insert);
        assert!(matches!(first.commit, Some(DropCommit::Reorder { pane: DockPane::Mappings, index: 0 })));
        // Past the last chip → end slot.
        let end = landing_at(DockPane::Project, &hit, pos2(hit.chips[2].max.x - 2.0, y));
        assert!(matches!(end.commit, Some(DropCommit::Reorder { pane: DockPane::Project, index: 3 })));
        // Its own slot: caret shows, nothing to commit.
        let stay = landing_at(DockPane::Points, &hit, pos2(hit.chips[1].min.x + 2.0, y));
        assert_eq!(stay.kind, LandingKind::Insert);
        assert!(stay.commit.is_none());
    }

    #[test]
    fn dragging_a_group_docks_merges_or_swaps() {
        let hit = strip_hit();
        let y = hit.chips[0].center().y;
        let merge = landing_for_group(DockPane::Hubs, &hit, pos2(hit.chips[1].min.x + 2.0, y));
        assert!(matches!(merge.commit, Some(DropCommit::GroupMerge { index: 1, .. })));
        let swap = landing_for_group(DockPane::Hubs, &hit, hit.rect.center());
        assert!(matches!(swap.commit, Some(DropCommit::GroupSwap { .. })));
        let dock = landing_for_group(DockPane::Hubs, &hit, pos2(300.0, 400.0));
        assert!(matches!(dock.commit, Some(DropCommit::GroupDock { edge: TileEdge::South, .. })));
        let own = landing_for_group(DockPane::Project, &hit, hit.rect.center());
        assert!(own.commit.is_none(), "a group cannot land on itself");
    }

    #[test]
    fn a_tab_strip_accepts_another_areas_pane() {
        let hit = PaneHit::area(
            DockPane::Points,
            vec![DockPane::Points, DockPane::Mappings],
            Rect::from_min_max(pos2(0.0, 0.0), pos2(500.0, 420.0)),
        );
        let onto = landing_at(DockPane::Modbus, &hit, hit.strip.center());
        assert!(matches!(onto.commit, Some(DropCommit::TabAt { index: 1, .. })));
        let already = landing_at(DockPane::Mappings, &hit, hit.strip.center());
        assert!(already.commit.is_none());
        let out = landing_at(DockPane::Mappings, &hit, pos2(250.0, 390.0));
        assert!(matches!(
            out.commit,
            Some(DropCommit::Dock {
                moving: DockPane::Mappings,
                target: DockPane::Points,
                edge: TileEdge::South,
            })
        ));
    }
}
