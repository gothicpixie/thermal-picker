//! Opens the window.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
use eframe::egui_wgpu::{WgpuSetup, wgpu};

use crate::app::{App, Outside};

/// `options` say what is special about this system. `photo` is opened first.
pub fn run(options: eframe::NativeOptions, photo: Option<PathBuf>) -> eframe::Result {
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
    let mut options = eframe::NativeOptions {
        viewport,
        ..options
    };
    // Not every phone can do all that eframe asks for. This app needs little.
    if cfg!(phone)
        && let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup
    {
        setup.device_descriptor = Arc::new(|adapter| wgpu::DeviceDescriptor {
            required_limits: adapter.limits(),
            ..Default::default()
        });
    }
    #[cfg(target_os = "ios")]
    crate::system::prepare_scene();
    #[cfg(target_os = "android")]
    use crate::system::run_native;
    #[cfg(not(target_os = "android"))]
    use eframe::run_native;
    run_native(
        "Thermal Picker",
        options,
        Box::new(move |cc| {
            #[cfg(target_os = "ios")]
            crate::system::show_window(cc);
            let mut app = App::new(&cc.egui_ctx, Outside::real());
            if let Some(photo) = photo {
                app.open_file(&cc.egui_ctx, &photo);
            }
            Ok(Box::new(app))
        }),
    )
}
