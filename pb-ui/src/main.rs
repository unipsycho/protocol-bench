#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Stroke widths are f32. Rust 1.99 warns when an untyped float hits that generic slot.
#![allow(float_literal_f32_fallback)]

mod agg_panel;
mod app;
mod art;
mod brand_logo;
mod calc_panel;
mod connection_list;
#[cfg(test)]
mod demos;
mod dnd;
mod dock;
mod engine_api;
mod ext_proto;
mod hub_status;
mod help_catalog;
mod help_panel;
mod logging_panel;
mod hubs;
mod http_panel;
mod las_panel;
mod layout;
mod mqtt_panel;
mod snmp_panel;
mod modbus_panel;
mod file_pick;
mod files_panel;
mod form;
mod gen_ui;
mod opcua_browse;
mod opcua_panel;
mod panels;
mod persist;
mod point_rows;
mod project;
#[cfg(test)]
mod project_load_tests;
mod register_map;
mod streams_panel;
mod templates;
mod service_ctl;
mod theme;
mod topic_tree;
mod traffic_panel;
mod update;

use eframe::egui;

fn main() -> eframe::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--update") {
        std::process::exit(update::run_cli());
    }
    // Nothing of the app is built without a valid license; the shared gate window stands in.
    let licensed = aai_license::check(&aai_license::products::PROTOCOL_BENCH);
    if let Err(e) = &licensed {
        eprintln!("protocolbench: license: {e}");
    }
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1600.0, 980.0])
        .with_min_inner_size([1200.0, 760.0])
        .with_app_id("protocol-bench")
        // Product name only — Omarchy/Hyprland groups by title; version lives in About.
        .with_title("Protocol Bench");

    // Vsync swap waits on a Wayland frame callback. Hyprland does not send one
    // for a window on another workspace, so the wait blocks the event loop and
    // the compositor reports "not responding". Presentation is still paced by
    // the compositor; this only stops the GL swap from stalling the thread.
    let options = eframe::NativeOptions {
        viewport,
        glow_options: eframe::egui_glow::GlowConfiguration { vsync: false, ..Default::default() },
        ..Default::default()
    };

    eframe::run_native(
        "protocol-bench",
        options,
        Box::new(move |cc| {
            Ok(match licensed {
                Ok(_) => Box::new(app::ProtocolBenchApp::new(cc)) as Box<dyn eframe::App>,
                Err(e) => Box::new(aai_license::gate::GateApp::new(
                    &aai_license::products::PROTOCOL_BENCH,
                    e,
                    || {
                        rfd::FileDialog::new()
                            .set_title("Install Protocol Bench license")
                            .add_filter("License", &["json", "lic"])
                            .pick_file()
                    },
                )),
            })
        }),
    )
}
