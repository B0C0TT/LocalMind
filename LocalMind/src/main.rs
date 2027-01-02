#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod catalog;
mod chat;
mod database;
mod hardware;
mod image_studio;
mod localization;
mod models;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("LocalMind")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "LocalMind",
        options,
        Box::new(|cc| Ok(Box::new(app::LocalMindApp::new(cc)))),
    )
}
