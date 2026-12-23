//! macOS and Windows.

use std::path::{Path, PathBuf};
use std::process::Command;

use image::RgbaImage;

use crate::update::UpdateError;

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

/// Gets a small file with the curl that comes with macOS and Windows. It knows the
/// certificates this computer trusts, and gets security updates with the system.
pub fn fetch(address: &str) -> Result<Vec<u8>, UpdateError> {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut command = Command::new(Path::new(&windows).join(r"System32\curl.exe"));
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    #[cfg(not(windows))]
    let mut command = Command::new("/usr/bin/curl");
    // The first one leaves out what someone set up for their own use of curl.
    command.args(["--disable", "--silent", "--fail", "--proto", "=https"]);
    command.args(["--location", "--max-redirs", "3"]);
    command.args(["--max-time", "20", "--max-filesize", "1000000"]);
    let result = command.arg(address).output();
    let result = result.map_err(|_| UpdateError::NoAnswer)?;
    match result.status.code() {
        Some(0) => Ok(result.stdout),
        // No such address, no connection, or it took too long.
        Some(6 | 7 | 28) => Err(UpdateError::Offline),
        _ => Err(UpdateError::NoAnswer),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs no internet: nothing on this computer answers there.
    #[test]
    fn curl_is_there_and_says_when_it_gets_no_connection() {
        assert_eq!(fetch("https://127.0.0.1:1/"), Err(UpdateError::Offline));
        // Never without encryption.
        assert_eq!(fetch("http://127.0.0.1:1/"), Err(UpdateError::NoAnswer));
    }

    #[test]
    #[ignore = "asks GitHub"]
    fn github_says_which_version_is_the_latest() {
        let answer = fetch(crate::update::LATEST).unwrap();
        assert!(crate::update::read(&answer).is_some());
    }
}
