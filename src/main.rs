#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ui;

use eframe::egui;

fn main() -> eframe::Result {
    let path = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let icon =
        eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title("Glimpsee")
            .with_app_id("glimpsee")
            .with_inner_size([1100.0, 780.0])
            .with_min_inner_size([480.0, 320.0])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "Glimpsee",
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(&cc.egui_ctx, path)))),
    )
}
