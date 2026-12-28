#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod dsp;
mod i18n;
mod library;
mod library_views;
mod lyrics;
mod media_controls;
mod models;
mod online_lookup;
mod playlist;
mod theme;
mod tray;
mod widgets;

use app::RampApp;
use eframe::egui;
use theme::load_multilingual_fonts;

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/ramp_icon.png");

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("RAMP")
        .with_inner_size([1180.0, 740.0])
        .with_min_inner_size([900.0, 560.0]);

    if let Ok(icon) = eframe::icon_data::from_png_bytes(APP_ICON_PNG) {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "RAMP",
        options,
        Box::new(|cc| {
            load_multilingual_fonts(&cc.egui_ctx);
            Ok(Box::new(RampApp::new(cc)))
        }),
    )
}
