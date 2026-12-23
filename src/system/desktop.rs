//! macOS and Windows.

use std::path::{Path, PathBuf};
use std::process::Command;

use image::RgbaImage;

pub fn choose_photo() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Open a thermal photo")
        .add_filter("Photos", &["jpg", "jpeg", "png", "is2", "irg"])
        .pick_file()
}

/// Where to save an export.
pub fn choose_export(name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Export the marked-up photo and its readings")
        .set_file_name(name)
        .add_filter("Picture, with a table next to it", &["png"])
        .save_file()
}

/// The picture on the clipboard.
pub fn paste() -> Option<RgbaImage> {
    let picture = arboard::Clipboard::new().ok()?.get_image().ok()?;
    let (width, height) = (picture.width as u32, picture.height as u32);
    RgbaImage::from_raw(width, height, picture.bytes.into_owned())
}

/// Opens a Finder or Explorer window with this file selected.
pub fn show_in_folder(file: &Path) {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("explorer");
        command.raw_arg(format!("/select,\"{}\"", file.display()));
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = Command::new("open");
        command.arg("-R").arg(file);
        command
    };
    // If this fails, no window opens. The message still says where the file is.
    let _ = command.spawn();
}
