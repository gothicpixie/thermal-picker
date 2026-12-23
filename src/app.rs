//! What the app has open, and everything it can do.

mod layout;

use std::io::{Cursor, ErrorKind, Write};
use std::path::{Path, PathBuf};

use eframe::egui::{self, Event, Key, KeyboardShortcut, Modifiers, TextureHandle};
use image::DynamicImage;

use crate::aim::Aim;
use crate::camera::{self, Driver, Frame};
use crate::camera_photo;
use crate::export;
use crate::open_photo::OpenPhoto;
use crate::photo::{HEIGHT, Photo, WIDTH};
use crate::temperatures::Unit;
use crate::theme;
use crate::thermal::ThermalPhoto;
use crate::work::{Store, Work};

const OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const EXPORT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::E);

/// What the app uses outside its window. Tests bring their own.
pub struct Outside {
    pub camera: Driver,
    /// For photos taken with the app.
    pub photos: PathBuf,
    /// For the spots, boxes and corrected numbers of each photo.
    pub work: PathBuf,
}

impl Outside {
    pub fn real() -> Self {
        let home = || dirs::home_dir().unwrap_or_default();
        let folder = |usual: Option<PathBuf>| usual.unwrap_or_else(home).join("Thermal Picker");
        Self {
            camera: camera::driver(),
            photos: folder(dirs::picture_dir()),
            work: folder(dirs::data_dir()),
        }
    }
}

pub struct App {
    camera: Driver,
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
    icon: Option<TextureHandle>,
    was_full_screen: Option<bool>,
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
        Self {
            camera: outside.camera,
            photos: outside.photos,
            store: Store::new(outside.work),
            photo: None,
            kept: Work::default(),
            aim: None,
            problem: None,
            saved: None,
            unit: Unit::Fahrenheit,
            command_last_held: f64::NEG_INFINITY,
            icon: None,
            was_full_screen: None,
        }
    }

    pub fn open_file(&mut self, ctx: &egui::Context, path: &Path) {
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy().into_owned();
        let file = std::fs::read(path).map_err(|error| match error.kind() {
            ErrorKind::NotFound => "the file is not there.".into(),
            ErrorKind::PermissionDenied => "this app is not allowed to read it.".into(),
            _ => error.to_string(),
        });
        let read = file.and_then(|file| {
            let reader = image::ImageReader::new(Cursor::new(&file)).with_guessed_format();
            let reader = reader.map_err(|error| error.to_string())?;
            let picture = reader.decode().map_err(|error| error.to_string())?;
            Ok((picture, camera_photo::temperatures(&file)))
        });
        match read {
            Ok((picture, raw)) => self.open_picture(ctx, name, &picture, raw, Some(path)),
            Err(error) => self.problem = Some(format!("{name} could not be opened: {error}")),
        }
    }

    /// `raw` is the temperatures, if the file has them.
    fn open_picture(
        &mut self,
        ctx: &egui::Context,
        name: String,
        picture: &DynamicImage,
        raw: Option<Vec<u16>>,
        path: Option<&Path>,
    ) {
        let is_full_size = (picture.width(), picture.height()) == (WIDTH as u32, HEIGHT as u32);
        let opened = match raw.filter(|_| is_full_size) {
            Some(raw) => Ok(OpenPhoto::from_camera(
                ctx,
                name.clone(),
                &picture.to_rgb8(),
                &raw,
            )),
            None => Photo::new(picture).and_then(|photo| {
                let read = ThermalPhoto::read(&photo)?;
                Ok(OpenPhoto::from_phone(ctx, name.clone(), &photo, read))
            }),
        };
        match opened {
            Ok(mut photo) => {
                photo.path = path.map(Path::to_owned);
                self.open(ctx, photo);
            }
            Err(error) => self.problem = Some(format!("{name}: {error}")),
        }
    }

    fn open(&mut self, ctx: &egui::Context, mut photo: OpenPhoto) {
        self.kept = self.store.load(&photo.id);
        photo.restore(self.kept.clone());
        self.unit = photo.usual_unit().unwrap_or(self.unit);
        self.photo = Some(photo);
        self.problem = None;
        self.saved = None;
        if let Some(aim) = &mut self.aim {
            aim.hide(ctx);
        }
    }

    fn choose_file(&mut self, ctx: &egui::Context) {
        let dialog = rfd::FileDialog::new()
            .set_title("Open a thermal photo")
            .add_filter("Photos", &["jpg", "jpeg", "png"]);
        if let Some(path) = dialog.pick_file() {
            self.open_file(ctx, &path);
        }
    }

    fn paste(&mut self, ctx: &egui::Context) {
        let pasted = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get_image());
        let image = pasted.ok().and_then(|picture| {
            let (width, height) = (picture.width as u32, picture.height as u32);
            image::RgbaImage::from_raw(width, height, picture.bytes.into_owned())
        });
        match image {
            Some(image) => self.open_picture(ctx, "Pasted photo".into(), &image.into(), None, None),
            None => self.problem = Some("There is no picture on the clipboard to paste.".into()),
        }
    }

    /// Shows what the camera sees.
    fn aim(&mut self, ctx: &egui::Context) {
        self.problem = None;
        self.saved = None;
        match &mut self.aim {
            Some(aim) => aim.show(),
            None => self.aim = Some(Aim::start(ctx, self.camera.clone())),
        }
    }

    fn is_aiming(&self) -> bool {
        self.aim.as_ref().is_some_and(Aim::is_shown)
    }

    fn take_photo(&mut self, ctx: &egui::Context, frame: &Frame) {
        let name = chrono::Local::now().format("Thermal %Y-%m-%d at %H.%M.%S.png");
        let (name, picture) = (name.to_string(), camera_photo::picture(frame).to_rgb8());
        let mut photo = OpenPhoto::from_camera(ctx, name.clone(), &picture, &frame.raw);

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
        let dialog = rfd::FileDialog::new()
            .set_title("Export the marked-up photo and its readings")
            .set_file_name(format!("{} readings.png", stem.to_string_lossy()))
            .add_filter("Picture, with a table next to it", &["png"]);
        if let Some(path) = dialog.save_file() {
            self.export_to(&path);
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
