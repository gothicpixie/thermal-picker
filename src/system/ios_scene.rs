//! iOS only starts apps whose windows belong to a scene, which winit 0.30 does
//! not know about.

use objc2::ffi::class_addMethod;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, sel};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_ui_kit::{
    UIApplication, UICoordinateSpace, UIKeyboardType, UIResponder, UIScene, UISceneDelegate,
    UIView, UIWindowScene, UIWindowSceneDelegate,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

define_class!(
    /// `Info.plist` names this class.
    #[unsafe(super(UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ThermalPickerScene"]
    struct Scene;

    unsafe impl NSObjectProtocol for Scene {}
    unsafe impl UISceneDelegate for Scene {}
    unsafe impl UIWindowSceneDelegate for Scene {}
);

/// Call before the app starts, so that iOS finds the class.
pub fn prepare_scene() {
    let _ = Scene::class();
}

/// Puts the window that winit made into the scene that iOS made.
pub fn show_window(app: &eframe::CreationContext<'_>) {
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    let handle = app.window_handle().map(|handle| handle.as_raw());
    let Ok(RawWindowHandle::UiKit(handle)) = handle else {
        return;
    };
    let view = unsafe { handle.ui_view.cast::<UIView>().as_ref() };
    ask_for_number_keys(view);
    if let (Some(window), Some(scene)) = (view.window(), scenes(main_thread).next()) {
        window.setWindowScene(Some(&scene));
        let space = scene.effectiveGeometry().coordinateSpace(main_thread);
        window.setFrame(space.bounds());
        window.makeKeyAndVisible();
    }
}

pub fn scenes(main_thread: MainThreadMarker) -> impl Iterator<Item = Retained<UIWindowScene>> {
    let scenes = UIApplication::sharedApplication(main_thread).connectedScenes();
    let scenes: Vec<_> = scenes.iter().collect();
    let as_window_scene = |scene: Retained<UIScene>| scene.downcast::<UIWindowScene>().ok();
    scenes.into_iter().filter_map(as_window_scene)
}

/// Every field in the app is for a number. iOS asks the view that is typed in
/// which keys to show, and winit's view has no answer.
fn ask_for_number_keys(view: &UIView) {
    extern "C-unwind" fn keyboard_type(_: *mut AnyObject, _: Sel) -> UIKeyboardType {
        UIKeyboardType::NumbersAndPunctuation
    }
    let method: extern "C-unwind" fn(*mut AnyObject, Sel) -> UIKeyboardType = keyboard_type;
    // SAFETY: the function has the arguments and the result that "q@:" says,
    // an NSInteger, and all functions can be cast to `Imp` for registration.
    unsafe {
        let class: *const AnyClass = view.class();
        let method: Imp = std::mem::transmute(method);
        class_addMethod(
            class.cast_mut(),
            sel!(keyboardType),
            method,
            c"q@:".as_ptr(),
        );
    }
}
