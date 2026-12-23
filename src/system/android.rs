//! Android. Its other half is Java, in `android/java`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, PoisonError};

use android_activity::AndroidApp;
use eframe::egui::epaint::MarginF32;
use jni::errors::{Error, LogErrorAndDefault};
use jni::objects::{JByteArray, JClass, JObject, JObjectArray, JString, JValue};
use jni::refs::Global;
use jni::{Env, EnvUnowned, JavaVM, jni_mangle, jni_sig, jni_str};

use super::{Chosen, Deliver};

static APP: Mutex<Option<AndroidApp>> = Mutex::new(None);
static CHOOSING: Mutex<Choosing> = Mutex::new(Choosing::No);
/// Called when the keyboard comes or goes, or the phone is turned.
static CHANGED: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);
/// How many pixels are covered at the left, top, right and bottom.
static COVERED: [AtomicI32; 4] = [const { AtomicI32::new(0) }; 4];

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

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where the app can keep files that no other app can see.
pub fn data_folder() -> PathBuf {
    let app = lock(&APP);
    let folder = app.as_ref().and_then(AndroidApp::internal_data_path);
    folder.unwrap_or_default()
}

/// For files to share. `ExportedFiles.java` reads them from here.
pub fn export_folder() -> PathBuf {
    data_folder().join("export")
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
    match std::mem::replace(&mut *choosing, Choosing::No) {
        Choosing::Early(chosen) => deliver(chosen),
        _ => *choosing = Choosing::Waiting(deliver),
    }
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
        let mut choosing = lock(&CHOOSING);
        match std::mem::replace(&mut *choosing, Choosing::No) {
            Choosing::Waiting(deliver) => deliver(chosen),
            _ => *choosing = Choosing::Early(chosen),
        }
        Ok::<_, Error>(())
    });
    done.resolve::<LogErrorAndDefault>();
}

/// Shows what can be done with these files: save, print, send and so on.
pub fn share(files: &[PathBuf]) {
    let names = files.iter().filter_map(|file| file.file_name()?.to_str());
    let names: Vec<_> = names.collect();
    with_activity(|env, activity| {
        let array = JObjectArray::<JString>::new(env, names.len(), JString::null())?;
        for (i, name) in names.iter().enumerate() {
            let name = JString::from_str(env, name)?;
            array.set_element(env, i, name)?;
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
