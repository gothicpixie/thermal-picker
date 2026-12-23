//! What the app has open, and everything it can do.

mod layout;

use std::io::{Cursor, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui::{self, Event, Key, KeyboardShortcut, Modifiers, TextureHandle};
use image::{DynamicImage, ImageError};

use crate::aim::Aim;
use crate::camera::{Driver, Frame};
use crate::camera_photo::{self, Measured};
use crate::export;
use crate::grey_photo::GreyPhoto;
use crate::model::Remembered;
use crate::open_photo::OpenPhoto;
use crate::photo::{Photo, PhotoError};
use crate::saved_photo::SavedPhoto;
use crate::system::{self, Chosen};
use crate::temperatures::Unit;
use crate::theme;
use crate::thermal::ThermalPhoto;
use crate::work::{Store, Work};

const OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const EXPORT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::E);

/// What the app uses outside its window. Tests bring their own.
pub struct Outside {
    /// `None` where the camera cannot be used.
    pub camera: Option<Driver>,
    /// For photos taken with the app.
    pub photos: PathBuf,
    /// For what was added to each photo, and for the cameras the app got to know.
    pub work: PathBuf,
    pub is_phone: bool,
}

impl Outside {
    pub fn real() -> Self {
        let home = || dirs::home_dir().unwrap_or_default();
        let folder = |usual: Option<PathBuf>| usual.unwrap_or_else(home).join("Thermal Picker");
        Self {
            camera: crate::camera::driver(),
            photos: folder(dirs::picture_dir()),
            #[cfg(not(target_os = "android"))]
            work: folder(dirs::data_dir()),
            #[cfg(target_os = "android")]
            work: system::data_folder(),
            is_phone: cfg!(phone),
        }
    }
}

pub struct App {
    camera: Option<Driver>,
    /// What was found out about cameras that are not built in.
    cameras: Arc<Remembered>,
    is_phone: bool,
    photos: PathBuf,
    store: Store,
    photo: Option<OpenPhoto>,
    /// The part of `photo` that is on disk.
    kept: Work,
    /// While the camera is on.
    aim: Option<Aim>,
    problem: Option<String>,
    saved: Option<Saved>,
    /// Unit for showing readings.
    unit: Unit,
    command_last_held: f64,
    /// The photo that was chosen on a phone.
    inbox: Inbox,
    icon: Option<TextureHandle>,
    was_full_screen: Option<bool>,
}

type Inbox = Arc<Mutex<Option<Result<Chosen, String>>>>;

#[cfg(phone)]
fn deliver_to(inbox: &Inbox, ctx: &egui::Context) -> system::Deliver {
    let (inbox, ctx) = (inbox.clone(), ctx.clone());
    Box::new(move |chosen| {
        *inbox.lock().unwrap_or_else(PoisonError::into_inner) = Some(chosen);
        ctx.request_repaint();
    })
}

/// A file that was just saved.
struct Saved {
    message: String,
    file: PathBuf,
    /// When it was first shown.
    since: Option<f64>,
}

impl App {
    pub fn new(ctx: &egui::Context, outside: Outside) -> Self {
        theme::apply(ctx);
        #[cfg(phone)]
        {
            let ctx = ctx.clone();
            system::watch_keyboard(move || ctx.request_repaint());
        }
        let inbox = Arc::default();
        #[cfg(target_os = "android")]
        system::finish_choosing(deliver_to(&inbox, ctx));
        Self {
            camera: outside.camera,
            cameras: Arc::new(Remembered::load(outside.work.join("Cameras"))),
            is_phone: outside.is_phone,
            photos: outside.photos,
            store: Store::new(outside.work),
            photo: None,
            kept: Work::default(),
            aim: None,
            problem: None,
            saved: None,
            unit: Unit::Fahrenheit,
            command_last_held: f64::NEG_INFINITY,
            inbox,
            icon: None,
            was_full_screen: None,
        }
    }

    pub fn open_file(&mut self, ctx: &egui::Context, path: &Path) {
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy().into_owned();
        match std::fs::read(path) {
            Ok(file) => self.open_bytes(ctx, name, &file, Some(path)),
            Err(error) => {
                let error = match error.kind() {
                    ErrorKind::NotFound => "the file is not there.".into(),
                    ErrorKind::PermissionDenied => "this app is not allowed to read it.".into(),
                    _ => error.to_string(),
                };
                self.problem = Some(format!("{name} could not be opened: {error}"));
            }
        }
    }

    fn open_bytes(&mut self, ctx: &egui::Context, name: String, file: &[u8], path: Option<&Path>) {
        if let Some(saved) = SavedPhoto::read(file) {
            let mut photo = OpenPhoto::from_handheld(ctx, name, saved, file);
            photo.path = path.map(Path::to_owned);
            self.open(ctx, photo);
            return;
        }
        let reader = image::ImageReader::new(Cursor::new(file)).with_guessed_format();
        let picture = reader.map_err(ImageError::from);
        match picture.and_then(|reader| reader.decode()) {
            Ok(picture) => {
                let measured = camera_photo::measured(file);
                self.open_picture(ctx, name, &picture, measured, path);
            }
            Err(ImageError::Unsupported(_)) => {
                self.problem = Some(format!(
                    "{name} is not a photo this app can read, or it is damaged."
                ));
            }
            Err(error) => self.problem = Some(format!("{name} could not be opened: {error}")),
        }
    }

    /// `measured` is what a camera measured, if the file has it.
    fn open_picture(
        &mut self,
        ctx: &egui::Context,
        name: String,
        picture: &DynamicImage,
        measured: Option<Measured>,
        path: Option<&Path>,
    ) {
        let size = (picture.width(), picture.height());
        let is_whole = |m: &Measured| camera_photo::picture_size(m.model.size) == size;
        let opened = if let Some(measured) = measured.filter(is_whole) {
            let picture = picture.to_rgb8();
            let (name, cameras) = (name.clone(), &self.cameras);
            Ok(OpenPhoto::from_camera(
                ctx, name, &picture, measured, cameras,
            ))
        } else {
            let from_phone = Photo::new(picture).and_then(|photo| {
                let read = ThermalPhoto::read(&photo)?;
                Ok(OpenPhoto::from_phone(ctx, name.clone(), &photo, read))
            });
            from_phone.or_else(|why| {
                let photo = GreyPhoto::read(picture, why)?;
                Ok(OpenPhoto::from_elsewhere(ctx, name.clone(), &photo))
            })
        };
        match opened {
            Ok(mut photo) => {
                photo.path = path.map(Path::to_owned);
                self.open(ctx, photo);
            }
            Err(error) => {
                let error: PhotoError = error;
                self.problem = Some(format!("{name}: {error}"));
            }
        }
    }

    fn open(&mut self, ctx: &egui::Context, mut photo: OpenPhoto) {
        self.kept = self.store.load(&photo.id, photo.size);
        photo.restore(self.kept.clone());
        photo.by_finger = self.is_phone;
        self.unit = photo.usual_unit().unwrap_or(self.unit);
        self.photo = Some(photo);
        self.problem = None;
        self.saved = None;
        if let Some(aim) = &mut self.aim {
            aim.hide(ctx);
        }
    }

    fn choose_file(&mut self, ctx: &egui::Context) {
        #[cfg(not(phone))]
        if let Some(path) = system::choose_photo() {
            self.open_file(ctx, &path);
        }
        #[cfg(phone)]
        system::choose_photo(deliver_to(&self.inbox, ctx));
    }

    /// Opens the photo that was chosen on a phone, once it is there.
    fn open_chosen(&mut self, ctx: &egui::Context) {
        let mut inbox = self.inbox.lock().unwrap_or_else(PoisonError::into_inner);
        let chosen = inbox.take();
        drop(inbox);
        match chosen {
            Some(Ok(chosen)) => self.open_bytes(ctx, chosen.name, &chosen.file, None),
            Some(Err(problem)) => self.problem = Some(problem),
            None => {}
        }
    }

    fn paste(&mut self, ctx: &egui::Context) {
        #[cfg(not(phone))]
        match system::paste() {
            Some(image) => self.open_picture(ctx, "Pasted photo".into(), &image.into(), None, None),
            None => self.problem = Some("There is no picture on the clipboard to paste.".into()),
        }
        #[cfg(phone)]
        let _ = ctx; // There is no button for it.
    }

    /// Shows what the camera sees.
    fn aim(&mut self, ctx: &egui::Context) {
        let Some(camera) = &self.camera else { return };
        self.problem = None;
        self.saved = None;
        match &mut self.aim {
            Some(aim) => aim.show(),
            None => self.aim = Some(Aim::start(ctx, camera.clone(), self.cameras.clone())),
        }
    }

    fn is_aiming(&self) -> bool {
        self.aim.as_ref().is_some_and(Aim::is_shown)
    }

    fn take_photo(&mut self, ctx: &egui::Context, frame: &Frame) {
        let name = chrono::Local::now().format("Thermal %Y-%m-%d at %H.%M.%S.png");
        let (name, picture) = (name.to_string(), camera_photo::picture(frame).to_rgb8());
        let measured = Measured {
            model: frame.model.clone(),
            raw: frame.raw.clone(),
        };
        let cameras = &self.cameras;
        let mut photo = OpenPhoto::from_camera(ctx, name.clone(), &picture, measured, cameras);

        let path = self.photos.join(&name);
        let file = camera_photo::encode(frame).map_err(std::io::Error::other);
        let result = file.and_then(|file| {
            std::fs::create_dir_all(&self.photos)?;
            std::fs::File::create_new(&path)?.write_all(&file)
        });
        photo.path = result.is_ok().then(|| path.clone());
        self.open(ctx, photo);
        let folder = self.photos.display();
        match result {
            Ok(()) => {
                let home = dirs::home_dir().unwrap_or_default();
                let folder = self.photos.strip_prefix(home).unwrap_or(&self.photos);
                self.saved = Some(Saved {
                    message: format!("Saved in {}", folder.display()),
                    file: path,
                    since: None,
                });
            }
            Err(error) => {
                self.problem = Some(format!("The photo could not be saved in {folder}: {error}"));
            }
        }
    }

    fn choose_export(&mut self) {
        let Some(photo) = &self.photo else { return };
        let stem = Path::new(&photo.name).file_stem().unwrap_or_default();
        let name = format!("{} readings.png", stem.to_string_lossy());
        #[cfg(not(phone))]
        if let Some(path) = system::choose_export(&name) {
            self.export_to(&path);
        }
        // Phones have no save dialog. The files are made first, and then one
        // chooses where they go.
        #[cfg(phone)]
        {
            let folder = system::export_folder();
            let _ = std::fs::remove_dir_all(&folder);
            if let Err(error) = std::fs::create_dir_all(&folder) {
                self.problem = Some(format!("The photo could not be exported: {error}."));
                return;
            }
            let picture = folder.join(name.replace('/', "-"));
            self.export_to(&picture);
            if self.saved.take().is_some() {
                let table = picture.with_extension("csv");
                system::share(&[picture, table]);
            }
        }
    }

    /// Saves a picture here and a table next to it.
    pub fn export_to(&mut self, picture: &Path) {
        let Some(photo) = &mut self.photo else { return };
        photo.update_temperatures();
        let is_png = |extension: &std::ffi::OsStr| extension.eq_ignore_ascii_case("png");
        let picture = match picture.extension() {
            Some(extension) if is_png(extension) => picture.to_owned(),
            _ => picture.with_added_extension("png"),
        };
        self.saved = None;
        self.problem = None;
        let name = |path: &Path| {
            let name = path.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        match export::export(photo, self.unit, &picture) {
            Ok(table) => {
                self.saved = Some(Saved {
                    message: format!("Exported {} and {}", name(&picture), name(&table)),
                    file: picture,
                    since: None,
                });
            }
            Err(error) => {
                let name = name(&picture);
                self.problem = Some(format!("{name} could not be exported: {error}."));
            }
        }
    }

    /// Remembers what was found out about a camera.
    fn learn(&mut self) {
        let Some(photo) = &mut self.photo else { return };
        if let Err(error) = photo.teach(&self.cameras) {
            self.problem = Some(format!(
                "What you found out about this camera will be gone when you close the app, because \
                 it could not be saved: {error}"
            ));
        }
    }

    /// Writes down new spots, boxes and corrections.
    fn keep_work(&mut self) {
        let Some(photo) = &self.photo else { return };
        if photo.is_being_dragged() {
            return;
        }
        let work = photo.work();
        if work == self.kept {
            return;
        }
        if let Err(error) = self.store.save(&photo.id, &work) {
            self.problem = Some(format!(
                "Your spots and boxes will be gone when you close this photo, because they could \
                 not be saved: {error}"
            ));
        }
        self.kept = work;
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()));
        if let Some(path) = dropped {
            self.open_file(ctx, &path);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&OPEN)) {
            self.choose_file(ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&EXPORT)) && !self.is_aiming() {
            self.choose_export();
        }

        // Pasting a picture sends no paste event, only the V key coming up,
        // and by then the command key may be up already.
        let (now, command) = ctx.input(|i| (i.time, i.modifiers.command));
        if command {
            self.command_last_held = now;
        }
        if ctx.text_edit_focused() {
            return;
        }
        let v_released = |event: &Event| {
            matches!(
                event,
                Event::Key {
                    key: Key::V,
                    pressed: false,
                    ..
                }
            )
        };
        if now - self.command_last_held < 0.5 && ctx.input(|i| i.events.iter().any(v_released)) {
            self.command_last_held = f64::NEG_INFINITY;
            self.paste(ctx);
        }
        if !self.is_aiming()
            && let Some(photo) = &mut self.photo
        {
            photo.handle_keys(ctx);
        }
    }

    fn update_camera(&mut self, ctx: &egui::Context) {
        let Some(aim) = &mut self.aim else { return };
        let result = aim.update(ctx);
        let is_shown = aim.is_shown();
        if aim.is_idle() || result.is_err() {
            self.aim = None;
        }
        // Nobody needs to know if it was unplugged after the photo was taken.
        if let (true, Err(error)) = (is_shown, result) {
            self.problem = Some(error.to_string());
        }
    }
}
