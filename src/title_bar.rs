//! The part of a Mac window that holds its red, yellow and green buttons.

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSToolbar, NSWindowToolbarStyle};

/// Makes room for the app's own bar: with an empty toolbar, macOS puts the
/// three buttons in the middle of a bar as tall as the app's. In full screen
/// the toolbar would cover the app's bar.
pub fn set_tall(tall: bool) {
    let Some(main_thread) = MainThreadMarker::new() else {
        return; // In tests.
    };
    for window in NSApplication::sharedApplication(main_thread).windows() {
        let toolbar = tall.then(|| NSToolbar::new(main_thread));
        window.setToolbar(toolbar.as_deref());
        window.setToolbarStyle(NSWindowToolbarStyle::Unified);
    }
}
