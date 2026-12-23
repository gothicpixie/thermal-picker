// Without this, Windows opens a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    // Windows passes a photo this way when it is dropped on the app's icon.
    let photo = std::env::args_os().nth(1).map(Into::into);
    thermal_picker::run(eframe::NativeOptions::default(), photo)
}
