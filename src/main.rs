// On Windows, no black console behind the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod advice;
mod android;
mod app;
mod branch;
mod camera;
mod colors;
mod film;
mod gallery;
mod list;
mod map;
mod menu;
mod models;
mod mtp;
mod phone;
mod pictures;
mod player;
mod reader;
mod report;
mod sort;
mod sound;
mod theme;
mod tree;
mod viewer;
mod widgets;
#[cfg(test)]
mod window_tests;
mod words;

use eframe::egui;

fn main() -> eframe::Result {
    words::start();
    let mut window = egui::ViewportBuilder::default()
        .with_app_id("phonediskgrid")
        .with_inner_size([1160.0, 680.0])
        .with_min_inner_size([760.0, 480.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        window = window.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport: window,
        // Windows would put it where it does not fit in a small screen.
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "PhoneDiskGrid",
        options,
        Box::new(|cc| {
            theme::install(&cc.egui_ctx);
            let ctx = cc.egui_ctx.clone();
            let link = phone::Link::start(move || ctx.request_repaint());
            Ok(Box::new(app::App::new(link)))
        }),
    )
}
