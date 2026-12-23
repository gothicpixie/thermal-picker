// Without this, Windows opens a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use eframe::egui;
use thermal_picker::app::{App, Outside};

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"));
    let viewport = egui::ViewportBuilder::default()
        .with_icon(icon.expect("assets/icon.png is a valid picture"))
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([380.0, 480.0]);
    // On a Mac the window has no separate title bar: the app's own bar holds
    // the three window buttons.
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    // Windows passes a photo this way when it is dropped on the app's icon.
    let photo = std::env::args_os().nth(1).map(PathBuf::from);
    eframe::run_native(
        "Thermal Picker",
        options,
        Box::new(move |cc| {
            let mut app = App::new(&cc.egui_ctx, Outside::real());
            if let Some(photo) = photo {
                app.open_file(&cc.egui_ctx, &photo);
            }
            Ok(Box::new(app))
        }),
    )
}
