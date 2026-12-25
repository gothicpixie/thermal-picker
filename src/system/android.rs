//! Android. Its other half is Java, in `android/java`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Mutex, PoisonError};

use android_activity::AndroidApp;
use eframe::egui::epaint::MarginF32;
use eframe::{EframeWinitApplication, UserEvent};
use jni::errors::{Error, LogErrorAndDefault};
use jni::objects::{JByteArray, JClass, JObject, JObjectArray, JString, JValue};
use jni::refs::Global;
use jni::{Env, EnvUnowned, JavaVM, jni_mangle, jni_sig, jni_str};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::android::EventLoopBuilderExtAndroid;
use winit::window::WindowId;

use super::{Chosen, Deliver};

static APP: Mutex<Option<AndroidApp>> = Mutex::new(None);
static CHOOSING: Mutex<Choosing> = Mutex::new(Choosing::No);
/// Called when the keyboard comes or goes, or the phone is turned.
static CHANGED: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);
/// How many pixels are covered at the left, top, right and bottom.
static COVERED: [AtomicI32; 4] = [const { AtomicI32::new(0) }; 4];
/// Whether the app is in front, with nothing on top of it.
static IN_FRONT: AtomicBool = AtomicBool::new(false);

/// Android may end the app while the file picker is shown. It then starts it
/// again with the photo, which can be there before the app is ready for it.
enum Choosing {
    No,
    Waiting(Deliver),
    Early(Result<Chosen, String>),
}

/// Android starts the app here, in a thread of its own.
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    *lock(&APP) = Some(app.clone());
    let options = eframe::NativeOptions {
        android_app: Some(app),
        ..Default::default()
    };
    let result = crate::run(options, None);
    // Android keeps the process, but a window can only be opened once in it.
    std::process::exit(i32::from(result.is_err()));
}

/// The same as eframe's, but the app sleeps while it is not in front.
pub fn run_native(
    name: &str,
    mut options: eframe::NativeOptions,
    open: eframe::AppCreator<'_>,
) -> eframe::Result {
    let mut event_loop = EventLoop::with_user_event();
    if let Some(app) = options.android_app.take() {
        event_loop.with_android_app(app);
    }
    let event_loop = event_loop.build()?;
    let app = eframe::create_native(name, options, open, &event_loop);
    event_loop.run_app(&mut Sleepy(app))?;
    Ok(())
}

/// winit draws nothing while the app is not in front, but would go on asking
/// what to draw as fast as it can. That empties the battery.
struct Sleepy<'a>(EframeWinitApplication<'a>);

impl ApplicationHandler<UserEvent> for Sleepy<'_> {
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.0.about_to_wait(event_loop);
        if !IN_FRONT.load(Ordering::Relaxed) {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }

    // The rest only passes everything on.

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        self.0.new_events(event_loop, cause);
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.0.resumed(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        self.0.user_event(event_loop, event);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.0.window_event(event_loop, id, event);
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.0.device_event(event_loop, id, event);
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.0.suspended(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.0.exiting(event_loop);
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        self.0.memory_warning(event_loop);
    }
}

#[jni_mangle("com.github.gothicpixie.thermalpicker.MainActivity", "inFront")]
pub fn in_front(_: EnvUnowned, _: JClass, is_in_front: bool) {
    IN_FRONT.store(is_in_front, Ordering::Relaxed);
}

pub fn is_in_front() -> bool {
    IN_FRONT.load(Ordering::Relaxed)
}

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where the app can keep files that no other app can see.
pub fn data_folder() -> PathBuf {
    let app = lock(&APP);
    let folder = app.as_ref().and_then(AndroidApp::internal_data_path);
    folder.unwrap_or_default()
}

/// `ExportedFiles.java` reads the files to share from here. Android does not back
/// up its cache folder.
fn exports() -> PathBuf {
    data_folder().with_file_name("cache").join("export")
}

pub fn new_export_folder() -> std::io::Result<PathBuf> {
    super::new_folder_in(&exports())
}

/// Calls a method of `MainActivity.java`.
fn with_activity(call: impl FnOnce(&mut Env, &JObject) -> Result<(), Error>) {
    let Some(app) = lock(&APP).clone() else {
        return;
    };
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let _ = vm.attach_current_thread(|env| {
        let activity = app.activity_as_ptr().cast();
        let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&activity)? };
        call(env, &activity)
    });
}

/// The USB cameras that are plugged in, opened. They are closed when this is dropped.
pub struct UsbCameras {
    all: Vec<(String, i32)>,
}

impl UsbCameras {
    /// Waits until the questions that Android asks are answered. `None` if the app is
    /// not allowed to use any camera.
    pub fn open() -> Option<Self> {
        let mut count = -1;
        let mut all = Vec::new();
        with_activity(|env, activity| {
            let open = env.call_method(activity, jni_str!("openCameras"), jni_sig!("()I"), &[])?;
            count = open.i()?;
            for i in 0..count {
                let i = [JValue::Int(i)];
                let (name, file) = (jni_str!("cameraName"), jni_str!("cameraFile"));
                let name =
                    env.call_method(activity, name, jni_sig!("(I)Ljava/lang/String;"), &i)?;
                let name = env.cast_local::<JString>(name.l()?)?.to_string();
                let file = env.call_method(activity, file, jni_sig!("(I)I"), &i)?;
                all.push((name, file.i()?));
            }
            Ok(())
        });
        let cameras = Self { all };
        (count >= 0).then_some(cameras)
    }

    /// Their names and open files.
    pub fn list(&self) -> impl Iterator<Item = (String, i32)> {
        self.all.iter().cloned()
    }
}

impl Drop for UsbCameras {
    fn drop(&mut self) {
        with_activity(|env, activity| {
            env.call_method(activity, jni_str!("closeCameras"), jni_sig!("()V"), &[])?;
            Ok(())
        });
    }
}

/// Saves a photo in Pictures/Thermal Picker, where other apps find it too.
pub fn save_photo(name: &str, file: &[u8]) -> std::io::Result<()> {
    let mut problem = Some("Android did not answer.".to_owned());
    with_activity(|env, activity| {
        let name = JString::from_str(env, name)?;
        let file = env.byte_array_from_slice(file)?;
        let given = [JValue::Object(&name), JValue::Object(&file)];
        let kind = jni_sig!("(Ljava/lang/String;[B)Ljava/lang/String;");
        let answer = env.call_method(activity, jni_str!("savePhoto"), kind, &given)?;
        let answer = env.cast_local::<JString>(answer.l()?)?;
        problem = (!answer.is_null()).then(|| answer.to_string());
        Ok(())
    });
    problem.map_or(Ok(()), |problem| Err(std::io::Error::other(problem)))
}

/// Shows the system's file picker. The app gets the chosen photo only, so it
/// needs no permission.
pub fn choose_photo(deliver: Deliver) {
    *lock(&CHOOSING) = Choosing::Waiting(deliver);
    with_activity(|env, activity| {
        env.call_method(activity, jni_str!("choose"), jni_sig!("()V"), &[])?;
        Ok(())
    });
}

/// Call once at the start. It gets the photo that was being chosen when Android
/// ended the app, if there is one.
pub fn finish_choosing(deliver: Deliver) {
    let mut choosing = lock(&CHOOSING);
    if let Choosing::Early(chosen) = std::mem::replace(&mut *choosing, Choosing::No) {
        deliver(chosen);
    }
    *choosing = Choosing::Waiting(deliver);
}

#[jni_mangle("com.github.gothicpixie.thermalpicker.MainActivity")]
pub fn chosen<'a>(
    mut env: EnvUnowned<'a>,
    _: JClass<'a>,
    name: JString<'a>,
    file: JByteArray<'a>,
    problem: JString<'a>,
) {
    let done = env.with_env(|env| {
        let chosen = if problem.is_null() {
            Ok(Chosen {
                name: name.to_string(),
                file: env.convert_byte_array(&file)?,
            })
        } else {
            Err(problem.to_string())
        };
        match &mut *lock(&CHOOSING) {
            Choosing::Waiting(deliver) => deliver(chosen),
            early => *early = Choosing::Early(chosen),
        }
        Ok::<_, Error>(())
    });
    done.resolve::<LogErrorAndDefault>();
}

/// Shows what can be done with these files: save, print, send and so on.
pub fn share(files: &[PathBuf]) {
    let exports = exports();
    let paths = files.iter();
    let paths = paths.filter_map(|file| file.strip_prefix(&exports).ok()?.to_str());
    let paths: Vec<_> = paths.collect();
    with_activity(|env, activity| {
        let array = JObjectArray::<JString>::new(env, paths.len(), JString::null())?;
        for (i, path) in paths.iter().enumerate() {
            let path = JString::from_str(env, path)?;
            array.set_element(env, i, path)?;
        }
        let array = [JValue::Object(&array)];
        env.call_method(
            activity,
            jni_str!("share"),
            jni_sig!("([Ljava/lang/String;)V"),
            &array,
        )?;
        Ok(())
    });
}

/// How much is covered at each side of the screen, in points.
pub fn covered() -> MarginF32 {
    let density = lock(&APP).as_ref().and_then(|app| app.config().density());
    let points = |i: usize| {
        let pixels = COVERED[i].load(Ordering::Relaxed) as f32;
        pixels * 160.0 / density.unwrap_or(160) as f32
    };
    MarginF32 {
        left: points(0),
        top: points(1),
        right: points(2),
        bottom: points(3),
    }
}

#[jni_mangle("com.github.gothicpixie.thermalpicker.MainActivity", "covered")]
pub fn covered_changed(_: EnvUnowned, _: JClass, left: i32, top: i32, right: i32, bottom: i32) {
    for (covered, now) in COVERED.iter().zip([left, top, right, bottom]) {
        covered.store(now, Ordering::Relaxed);
    }
    if let Some(changed) = &*lock(&CHANGED) {
        changed();
    }
}

/// Call once at the start. `changed` is called when the keyboard comes or goes.
pub fn watch_keyboard(changed: impl Fn() + Send + 'static) {
    *lock(&CHANGED) = Some(Box::new(changed));
}
