//! What the app asks of the computer or phone it runs on.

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
pub type Deliver = Box<dyn FnOnce(Result<Chosen, String>) + Send>;
