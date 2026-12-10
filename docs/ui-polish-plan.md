# UI polish + egui upgrade plan

Goal: bring the Topic Bench UI polish pass (commits `e8fc140`, `88e06af`, `88da19f` in `../topicbench`) to Protocol Bench, and move `pb-ui` to a newer egui so Topic Bench code can be copied. Work on a `ui-polish` branch, one commit per phase. All new code in Rust.

## Versions

| Crate | Now | Step 1 | Step 2 |
| --- | --- | --- | --- |
| `egui` / `eframe` (workspace, `pb-ui`) | 0.29 | **0.31.1** (matches Topic Bench) | **0.38.0** |
| `pb-dash-web` (wasm dashboard) | 0.36 | unchanged | 0.38.0 |

Topic Bench is on 0.31.1. Step 2 is deferred until the polish is verified, so a visual regression can be told apart from an upgrade regression. Before step 2, read the 0.32–0.38 changelogs; they have not been reviewed yet.

## Phase 0: Baseline (on 0.29)

- Run the full test suite (`cargo test --workspace`) and record the result.
- Take screenshots of every theme (Copper, Ink, Daylight, Harbor, Ember, Signal, Frost) for the main dock, a hub canvas with inspector, the settings drawer, and the Connections list.
- Use the isolated setup: netns, Xvfb and a private XDG, so nothing touches Mike's running service, ports or simulator.

## Phase 1: egui 0.29 → 0.31.1 (no visual change)

- Bump `eframe` and `egui` in the workspace `Cargo.toml`; check any other egui-dependent crate.
- Mechanical port, `cargo check` file by file. About 230 lines across 17 files:
  - `Rounding` → `CornerRadius` (values become `u8`; the struct-literal corners in `dnd.rs` and `art.rs` change shape)
  - `rect_stroke` takes a `StrokeKind`
  - `Margin` becomes `i8` (about 30 call sites)
  - `Frame::none()` → `Frame::NONE`
  - `allocate_ui_at_rect`, `id_source` and `ui.fonts()` renames
  - `Shadow` fields (`app.rs` around line 3135)
- Heaviest files: `hubs.rs`, `app.rs`, `art.rs`, `help_panel.rs`, `register_map.rs`, `dnd.rs`.
- Done when: tests pass as in Phase 0 and the screenshots match the baseline. Watch for text-metric shifts against the fixed sizes (`HEADER_H`, `BAR_H`, `STATUS_H`, `RAIL_W`).

## Phase 2: Shape and spacing in `theme.rs`

Port from Topic Bench `src/ui/theme.rs`:
- `radius` module (control, card = current `RADIUS` 8, window 10).
- `apply_shape_visuals`: `expansion = 0`, window and popup shadows, `striped = false`, hyperlink / warn / error / cursor colours from the palette.
- `apply_spacing` extras: scrollbar widths and `animation_time` (0.14).
- Derived `card_stroke` and `success` helpers (Protocol Bench already has `warn` and `err` in the palette).
- Replace radius literals in chrome files only (`chips.rs`, `help_panel.rs`, `calc_panel.rs`, `hub_status.rs`, `connection_list.rs`, `dnd.rs`, `app.rs`). Leave `art.rs` alone: those are the hand-drawn protocol icons.

## Phase 3: One splitter

Today there are three copies: `tile_splitter` ([app.rs:2988](../pb-ui/src/app.rs)), `hub_inspect_splitter` and `hub_inspect_splitter_h` ([hubs.rs:3226](../pb-ui/src/hubs.rs)).
- Replace them with one shared function, keeping the full 8px gap as the grab area, double-click reset to 0.5 and the red blocked state.
- Fade the bar with `animate_bool_with_time(…, 0.12)` instead of snapping.
- Resting visibility: hidden until hover or drag, as in Topic Bench (decided Dec 2; replaces the 40% alpha resting bar).
- Test with a modal or floating window open: in Topic Bench a dragged splitter popped in front of floating windows (fixed Nov 30; that fix was not read). Protocol Bench's splitters are inline, so likely unaffected, but verify.

## Phase 4: Side chrome as cards

- Make the settings drawer and pane rail inset floating cards (small gutter on the window edge, smaller on the seam side), as Topic Bench did in `side_panel_overlay`.
- The app bar and status bar stay flat.
- Watch for nested content overflowing the card width. Topic Bench needed a follow-up (`88e06af`) to pin section-header widths; `hubs.rs` is about 10,000 lines, so check hub panels in particular.

## Phase 5: Quieter interaction

- Hover-only row actions (the delete icon on Connections rows, `connection_list.rs:144`).
- "Connecting" status chip with a pulsing dot (`chips.rs`).
- Move always-visible hint lines into ⓘ hover tips. Done: `theme::info_tip` (glyph after a heading) and `theme::info_line` (ⓘ + short caption); empty-state messages and warnings stay visible.
- Optional: animated collapsibles, value-change flashes on point rows, sparkline gradient and latest-value dot, accent-tinted section headers (`88da19f`).

## Phase 6: Parity and tests

- Audit Daylight and Frost for hardcoded colours.
- Unit tests for the new theme helpers (contrast checks like the existing palette tests).
- Re-run `project_load_tests` and the screenshot set against the Phase 0 baseline.

## Phase 7 (step 2): egui 0.31.1 → 0.38.0

- Confirmed goal: finish on the latest egui once the polish phases are done.
- Read the 0.32–0.38 changelogs first, then bump `pb-ui` and `pb-dash-web` together.
- Remove `pb-dash-web`'s separate pin comment once both are on 0.38.
- Re-run the Phase 6 checks.

## Not in scope

- Phosphor pane icons: done after the plan (pane hero illustrations stay hand-drawn).
- Font changes (Inter and JetBrains Mono are already bundled).
