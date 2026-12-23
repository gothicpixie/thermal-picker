//! iPhone and iPad.

#[path = "ios_scene.rs"]
mod scene;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use block2::RcBlock;
use eframe::egui::epaint::MarginF32;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, extern_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSData, NSError, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol,
    NSString, NSURL, NSValue, ns_string,
};
use objc2_photos_ui::{
    PHPickerConfiguration, PHPickerConfigurationAssetRepresentationMode, PHPickerFilter,
    PHPickerResult, PHPickerViewControllerDelegate,
};
use objc2_ui_kit::{UIActivityViewController, UIResponder, UIViewController};

use super::{Chosen, Deliver};
pub use scene::{prepare_scene, show_window};

extern_class!(
    /// `objc2_photos_ui` has it for macOS only.
    #[unsafe(super(UIViewController, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    struct PHPickerViewController;
);

define_class!(
    /// Told by the system's photo picker what was chosen.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ThermalPickerDelegate"]
    #[ivars = Cell<Option<Deliver>>]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl PHPickerViewControllerDelegate for Delegate {
        #[unsafe(method(picker:didFinishPicking:))]
        fn finished(&self, picker: &PHPickerViewController, results: &NSArray<PHPickerResult>) {
            picker.dismissViewControllerAnimated_completion(true, None);
            let chosen = results.firstObject();
            if let (Some(result), Some(deliver)) = (chosen, self.ivars().take()) {
                load(&result, deliver);
            }
        }
    }
);

thread_local! {
    /// The picker does not keep its delegate alive.
    static DELEGATE: RefCell<Option<Retained<Delegate>>> = const { RefCell::new(None) };
}

/// Shows the system's photo picker. It runs outside the app, which gets the
/// chosen photo only, so no permission is needed.
pub fn choose_photo(deliver: Deliver) {
    let Some((main_thread, controller)) = top_controller() else {
        return;
    };
    let configuration = unsafe { PHPickerConfiguration::new() };
    unsafe {
        configuration.setFilter(Some(&PHPickerFilter::imagesFilter()));
        // The file as it is: converting it would lose the temperatures.
        configuration.setPreferredAssetRepresentationMode(
            PHPickerConfigurationAssetRepresentationMode::Current,
        );
    }
    let delegate = Delegate::alloc(main_thread).set_ivars(Cell::new(Some(deliver)));
    let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
    let picker = PHPickerViewController::alloc(main_thread);
    let picker: Retained<PHPickerViewController> =
        unsafe { msg_send![picker, initWithConfiguration: &*configuration] };
    let _: () = unsafe { msg_send![&picker, setDelegate: &*delegate] };
    DELEGATE.set(Some(delegate));
    controller.presentViewController_animated_completion(&picker, true, None);
}

fn load(result: &PHPickerResult, deliver: Deliver) {
    let provider = unsafe { result.itemProvider() };
    let name = provider.suggestedName().map(|name| name.to_string());
    let name = name.unwrap_or_else(|| "Photo".into());
    let kinds = [
        (ns_string!("public.png"), "png"),
        (ns_string!("public.jpeg"), "jpg"),
    ];
    let has = |kind: &&(&NSString, _)| provider.hasItemConformingToTypeIdentifier(kind.0);
    let Some(&(kind, extension)) = kinds.iter().find(has) else {
        deliver(Err(format!(
            "{name} could not be opened: only JPEG and PNG photos work."
        )));
        return;
    };
    let deliver = Mutex::new(Some(deliver));
    let done = RcBlock::new(move |data: *mut NSData, error: *mut NSError| {
        let data = unsafe { data.as_ref() }.map(NSData::to_vec);
        let chosen = data.ok_or_else(|| {
            let error = unsafe { error.as_ref() };
            let error = error.map(|error| error.localizedDescription().to_string());
            let error = error.unwrap_or_else(|| "it could not be loaded.".into());
            format!("{name} could not be opened: {error}")
        });
        let chosen = chosen.map(|file| Chosen {
            name: format!("{name}.{extension}"),
            file,
        });
        if let Some(deliver) = deliver.lock().ok().and_then(|mut deliver| deliver.take()) {
            deliver(chosen);
        }
    });
    let _progress =
        unsafe { provider.loadDataRepresentationForTypeIdentifier_completionHandler(kind, &done) };
}

/// For files to share.
pub fn new_export_folder() -> std::io::Result<PathBuf> {
    super::new_folder_in(&std::env::temp_dir().join("Export"))
}

/// Shows what can be done with these files: save, print, send and so on.
pub fn share(files: &[PathBuf]) {
    let Some((main_thread, controller)) = top_controller() else {
        return;
    };
    let urls = files.iter().filter_map(|file| {
        let path = NSString::from_str(file.to_str()?);
        Some(Retained::<AnyObject>::from(NSURL::fileURLWithPath(&path)))
    });
    let urls: Vec<_> = urls.collect();
    let sheet = unsafe {
        UIActivityViewController::initWithActivityItems_applicationActivities(
            UIActivityViewController::alloc(main_thread),
            &NSArray::from_retained_slice(&urls),
            None,
        )
    };
    // On an iPad the sheet is a bubble that must point at something.
    if let (Some(bubble), Some(view)) = (sheet.popoverPresentationController(), controller.view()) {
        let size = view.bounds().size;
        let place = CGPoint::new(size.width / 2.0, size.height - 60.0);
        bubble.setSourceView(Some(&view));
        bubble.setSourceRect(CGRect::new(place, CGSize::new(1.0, 1.0)));
    }
    controller.presentViewController_animated_completion(&sheet, true, None);
}

/// The one on top can show another. `None` while something is open already.
fn top_controller() -> Option<(MainThreadMarker, Retained<UIViewController>)> {
    let main_thread = MainThreadMarker::new()?;
    let mut scenes = scene::scenes(main_thread);
    let controller = scenes.find_map(|scene| scene.keyWindow()?.rootViewController())?;
    let is_free = controller.presentedViewController().is_none();
    is_free.then_some((main_thread, controller))
}

/// How much of the screen's bottom the keyboard covers, in tenths of a point.
static KEYBOARD: AtomicU32 = AtomicU32::new(0);

/// How much is covered at each side of the screen, in points.
pub fn covered() -> MarginF32 {
    let covered = MainThreadMarker::new().and_then(|main_thread| {
        let window = scene::scenes(main_thread).find_map(|scene| scene.keyWindow())?;
        Some(window.rootViewController()?.view()?.safeAreaInsets())
    });
    let keyboard = KEYBOARD.load(Ordering::Relaxed) as f32 / 10.0;
    let Some(covered) = covered else {
        return MarginF32::ZERO;
    };
    MarginF32 {
        left: covered.left as f32,
        right: covered.right as f32,
        top: covered.top as f32,
        bottom: keyboard.max(covered.bottom as f32),
    }
}

/// Call once at the start. `changed` is called when the keyboard comes or goes.
pub fn watch_keyboard(changed: impl Fn() + 'static) {
    let moved = RcBlock::new(move |notification: std::ptr::NonNull<NSNotification>| {
        let notification = unsafe { notification.as_ref() };
        let place = notification
            .userInfo()
            .and_then(|info| info.objectForKey(ns_string!("UIKeyboardFrameEndUserInfoKey")))
            .and_then(|value| value.downcast::<NSValue>().ok())
            .and_then(|value| value.get_rect());
        let is_leaving = notification.name().to_string() == "UIKeyboardWillHideNotification";
        let height = match place {
            Some(place) if !is_leaving => place.size.height,
            _ => 0.0,
        };
        KEYBOARD.store((height * 10.0) as u32, Ordering::Relaxed);
        changed();
    });
    let center = NSNotificationCenter::defaultCenter();
    for name in [
        ns_string!("UIKeyboardWillShowNotification"),
        ns_string!("UIKeyboardWillHideNotification"),
    ] {
        let observer = unsafe {
            center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &moved)
        };
        // For as long as the app runs.
        std::mem::forget(observer);
    }
}
