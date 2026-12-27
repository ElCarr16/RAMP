mod app;
mod audio;
mod dsp;
mod library;
mod library_views;
mod lyrics;
mod models;
mod playlist;
mod theme;
mod widgets;

use app::RampApp;
use eframe::egui;
use theme::load_multilingual_fonts;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RAMP")
            .with_inner_size([1180.0, 740.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };

    eframe::run_native(
        "RAMP",
        options,
        Box::new(|cc| {
            load_multilingual_fonts(&cc.egui_ctx);
            Ok(Box::new(RampApp::new(&cc.egui_ctx)))
        }),
    )
}
