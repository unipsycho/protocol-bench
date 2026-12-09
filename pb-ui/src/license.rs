//! Startup license check (shared `aai-license` crate, product `protocol-bench`).
//!
//! Unlicensed, the app does nothing else: a blocking panel shows the reason, the
//! machine ID to send in, Install license… and Quit. About shows the status.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use aai_license::{license, machine_id, products::PROTOCOL_BENCH, Found};
use eframe::egui::{self, Align2, Color32, CornerRadius, Stroke, Vec2};

use crate::theme::ThemePalette;

pub struct LicenseGate {
    state: Result<Found, String>,
    /// Neutral `aai1:` ID the customer sends in for a license.
    machine_id: String,
    warning_open: bool,
    /// Last install outcome, shown under the buttons.
    note: Option<(String, bool)>,
    pick: Option<Receiver<Option<PathBuf>>>,
}

impl LicenseGate {
    pub fn check() -> Self {
        let state = aai_license::check(&PROTOCOL_BENCH).map_err(|e| {
            eprintln!("protocolbench: license: {e}");
            e.customer_reason().to_string()
        });
        let machine_id = machine_id::current_neutral().unwrap_or_else(|e| format!("unavailable ({e})"));
        let warning_open = state.is_err();
        Self { state, machine_id, warning_open, note: None, pick: None }
    }

    pub fn licensed(&self) -> bool {
        self.state.is_ok()
    }

    /// Short line for the About window.
    pub fn summary(&self) -> String {
        match &self.state {
            Ok(f) => {
                let who = f.payload.licensee.as_deref().unwrap_or("this computer");
                match &f.payload.expires {
                    Some(d) => format!("Licensed to {who} (until {d})"),
                    None => format!("Licensed to {who}"),
                }
            }
            Err(reason) => format!("Not licensed: {reason}"),
        }
    }

    pub fn open_warning(&mut self) {
        self.warning_open = true;
    }

    fn start_pick(&mut self) {
        if self.pick.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        // Off the UI thread: a blocking portal dialog stalls Hyprland.
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Install Protocol Bench license")
                .add_filter("License", &["json", "lic"])
                .add_filter("All files", &["*"])
                .pick_file();
            let _ = tx.send(picked);
        });
        self.pick = Some(rx);
    }

    fn poll_pick(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.pick.as_ref() else { return };
        ctx.request_repaint_after(Duration::from_millis(100));
        match rx.try_recv() {
            Ok(Some(path)) => {
                self.pick = None;
                match license::install(&PROTOCOL_BENCH, &path) {
                    Ok(found) => {
                        self.note = Some((format!("License installed to {}. Quit and start Protocol Bench again so the service starts.", found.path.display()), true));
                        self.state = Ok(found);
                    }
                    Err(e) => self.note = Some((format!("Not installed: {}", e.customer_reason()), false)),
                }
            }
            Ok(None) | Err(mpsc::TryRecvError::Disconnected) => self.pick = None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    /// Machine ID row with Copy, Install license… and the last install note.
    pub fn controls(&mut self, ui: &mut egui::Ui, p: &ThemePalette) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(&self.machine_id).monospace().size(11.0).color(p.text));
            if ui.small_button("Copy").on_hover_text("Copy the machine ID").clicked() {
                ui.ctx().copy_text(self.machine_id.clone());
            }
        });
        ui.add_space(6.0);
        let label = if self.pick.is_some() { "Choosing file…" } else { "Install license…" };
        if ui
            .add_enabled(self.pick.is_none(), egui::Button::new(label).min_size(Vec2::new(160.0, 28.0)))
            .clicked()
        {
            self.start_pick();
        }
        if let Some((text, ok)) = &self.note {
            let color = if *ok { Color32::from_rgb(110, 190, 130) } else { Color32::from_rgb(220, 110, 110) };
            ui.label(egui::RichText::new(text).size(12.0).color(color));
        }
    }

    /// Per-frame: finish a pending install and draw the license panel.
    /// Returns true when the user chose Quit.
    pub fn show(&mut self, ctx: &egui::Context, p: &ThemePalette) -> bool {
        self.poll_pick(ctx);
        if !self.warning_open {
            return false;
        }
        let mut quit = false;
        let frame = egui::Frame::NONE
            .fill(p.pane)
            .stroke(Stroke::new(1.0, p.line))
            .corner_radius(CornerRadius::same(crate::theme::radius::WINDOW))
            .inner_margin(egui::Margin::symmetric(24, 18));
        let mut close = false;
        egui::Window::new("Protocol Bench license")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                let warn = Color32::from_rgb(230, 170, 80);
                match &self.state {
                    Ok(_) => {
                        ui.label(egui::RichText::new("Protocol Bench is licensed").size(16.0).strong());
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(self.summary()).color(p.muted));
                    }
                    Err(reason) => {
                        ui.label(egui::RichText::new("Protocol Bench is not licensed").size(16.0).strong().color(warn));
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(format!("Reason: {reason}.")).color(p.text));
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(
                                "Send this machine ID to Agile Automation to get a license, then install the file you receive.",
                            )
                            .size(12.0)
                            .color(p.muted),
                        );
                    }
                }
                ui.add_space(10.0);
                self.controls(ui, p);
                ui.add_space(12.0);
                if self.licensed() {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                } else if ui.button("Quit").clicked() {
                    quit = true;
                }
            });
        if close {
            self.warning_open = false;
        }
        quit
    }

    /// Full-window scrim that swallows input while unlicensed.
    pub fn block_input(&self, ctx: &egui::Context) {
        if self.licensed() {
            return;
        }
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("pb_license_scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .interactable(true)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click_and_drag());
                ui.painter().rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(160));
            });
    }
}
