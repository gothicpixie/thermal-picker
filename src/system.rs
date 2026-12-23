//! What the app asks of the computer or phone it runs on.

#[cfg(any(phone, all(test, unix)))]
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[cfg(not(phone))]
#[path = "system/desktop.rs"]
mod platform;
#[cfg(target_os = "ios")]
#[path = "system/ios.rs"]
mod platform;
#[cfg(target_os = "android")]
#[path = "system/android.rs"]
mod platform;

pub use platform::*;

/// A photo someone chose on a phone.
pub struct Chosen {
    pub name: String,
    pub file: Vec<u8>,
}

/// Gets the photo, or why there is none. It may be called from any thread, long
/// after the photo was asked for, or never if nobody chose one.
#[cfg(phone)]
pub type Deliver = Box<dyn Fn(Result<Chosen, String>) + Send>;

/// Makes a folder in `all` for files to share, and removes those older than a day.
/// Every export has its own: the app that gets the files may read them only later,
/// and must not find those of another export in their place.
#[cfg(any(phone, all(test, unix)))]
fn new_folder_in(all: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(all)?;
    let now = SystemTime::now();
    for old in fs::read_dir(all)?.flatten() {
        let made = old.metadata().and_then(|folder| folder.modified());
        let age = made.map(|made| now.duration_since(made).unwrap_or_default());
        if age.is_ok_and(|age| age > Duration::from_secs(24 * 60 * 60)) {
            let _ = fs::remove_dir_all(old.path());
        }
    }
    let name = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let new = all.join(name.as_micros().to_string());
    fs::create_dir(&new)?;
    Ok(new)
}

// Windows does not let the test change the date of a folder.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn shared_files_stay_for_a_day_and_never_change() {
        let all = std::env::temp_dir().join(format!("thermal-share-{}", std::process::id()));
        let share = |text: &str| {
            let file = new_folder_in(&all).unwrap().join("photo.png");
            fs::write(&file, text).unwrap();
            file
        };
        let made = |file: &Path, hours: u64| {
            let time = SystemTime::now() - Duration::from_secs(hours * 60 * 60);
            let folder = fs::File::open(file.parent().unwrap()).unwrap();
            folder.set_modified(time).unwrap();
        };
        let (first, second) = (share("first"), share("second"));
        assert_eq!(fs::read(&first).unwrap(), b"first");
        assert_eq!(fs::read(&second).unwrap(), b"second");

        made(&first, 25);
        made(&second, 23);
        share("third");
        assert!(!first.exists() && second.exists());
        fs::remove_dir_all(all).unwrap();
    }
}
