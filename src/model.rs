//! What the app knows about a camera, as plain data.
//!
//! To the computer, these cameras are webcams with an unusual picture: some of
//! its rows hold a number for every pixel instead of a brightness. A [`Model`]
//! says where those numbers are and how to turn them into degrees. The built-in
//! ones are the files in `assets/cameras`. The app writes the same kind of file
//! for a camera it got to know by itself.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::temperatures::Size;
use crate::work::name_for;

/// To add a camera, put its file here.
const BUILT_IN: [&str; 1] = [include_str!("../assets/cameras/hti-ht-203h.json")];

/// No camera of this kind has anywhere near as many pixels in a row or column.
pub const LARGEST: usize = 4096;

/// Turns the numbers a camera sends into degrees.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scale {
    pub steps_per_degree: f32,
    pub celsius_at_zero: f32,
}

impl Scale {
    pub const fn kelvin(steps_per_degree: f32) -> Self {
        Self {
            steps_per_degree,
            celsius_at_zero: -273.15,
        }
    }

    pub fn celsius(self, number: f32) -> f32 {
        number / self.steps_per_degree + self.celsius_at_zero
    }

    fn is_sound(self) -> bool {
        let ends = [0, u16::MAX].map(|number| self.celsius(f32::from(number)));
        self.steps_per_degree.is_normal() && ends.into_iter().all(f32::is_finite)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub name: String,
    /// What the computer calls the camera. Built-in cameras have none, because
    /// many different ones are simply called "USB Camera".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// The whole picture that comes over USB, two bytes per pixel.
    pub sends: Size,
    /// The part of it that shows what the camera sees.
    pub size: Size,
    /// The first row of the picture to look at. Without it, the picture is made
    /// from the temperatures.
    pub picture_row: Option<usize>,
    /// The first row of the temperatures.
    pub temperature_row: usize,
    /// Whether the first of the two bytes counts more.
    pub big_endian: bool,
    /// `None` if the numbers are not in any known kind of degrees.
    pub scale: Option<Scale>,
    /// Whether someone compared it with a temperature they know.
    pub confirmed: bool,
}

impl Model {
    /// Whether everything is where it can be. Files may come from anywhere.
    pub fn is_sound(&self) -> bool {
        let Size { columns, rows } = self.size;
        let is_inside = |row: usize| row <= LARGEST && row + rows <= self.sends.rows;
        (2..=LARGEST).contains(&columns)
            && (2..=LARGEST).contains(&rows)
            && self.sends.columns == columns
            && self.sends.rows <= LARGEST
            && is_inside(self.temperature_row)
            && self.picture_row.is_none_or(is_inside)
            && self.scale.is_none_or(Scale::is_sound)
            && (self.scale.is_some() || !self.confirmed)
    }

    /// Whether both send the same kind of picture, whatever its scale.
    pub fn is_laid_out_like(&self, other: &Self) -> bool {
        self.layout() == other.layout()
    }

    fn layout(&self) -> (Size, Size, Option<usize>, usize, bool) {
        let Self { sends, size, .. } = *self;
        let (picture, temperatures) = (self.picture_row, self.temperature_row);
        (sends, size, picture, temperatures, self.big_endian)
    }

    pub fn is_built_in(&self) -> bool {
        built_in().iter().any(|model| **model == *self)
    }

    /// The camera the app was first made for.
    pub fn first() -> Arc<Self> {
        built_in()[0].clone()
    }
}

pub fn built_in() -> &'static [Arc<Model>] {
    static MODELS: LazyLock<Vec<Arc<Model>>> = LazyLock::new(|| {
        let read = |text: &&str| serde_json::from_str(text).expect("tested below");
        BUILT_IN.iter().map(read).map(Arc::new).collect()
    });
    &MODELS
}

/// The cameras this computer got to know, each in a file of its own.
pub struct Remembered {
    folder: PathBuf,
    models: Mutex<Vec<(PathBuf, Arc<Model>)>>,
}

impl Remembered {
    /// Files that make no sense are left alone and not used.
    pub fn load(folder: PathBuf) -> Self {
        let files = fs::read_dir(&folder).into_iter().flatten().flatten();
        let is_json = |path: &PathBuf| path.extension().is_some_and(|e| e == "json");
        let mut paths: Vec<PathBuf> = files.map(|file| file.path()).filter(is_json).collect();
        paths.sort();
        let read = |path: PathBuf| {
            let model: Model = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
            model.is_sound().then(|| (path, Arc::new(model)))
        };
        let models = paths.into_iter().filter_map(read).collect();
        Self {
            folder,
            models: Mutex::new(models),
        }
    }

    fn models(&self) -> std::sync::MutexGuard<'_, Vec<(PathBuf, Arc<Model>)>> {
        self.models.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is known about this camera by now.
    pub fn newest(&self, model: &Arc<Model>) -> Arc<Model> {
        if model.is_built_in() {
            return model.clone();
        }
        let models = self.models();
        let mut models = models.iter().map(|(_, known)| known);
        let found = models.find(|known| is_same_camera(known, model));
        found.unwrap_or(model).clone()
    }

    pub fn has(&self, device: &str, sends: Size) -> bool {
        let is_it = |m: &Model| m.device.as_deref() == Some(device) && m.sends == sends;
        self.models().iter().any(|(_, known)| is_it(known))
    }

    /// Takes the place of what was known about the same camera before. If it
    /// cannot be saved, it still holds until the app is closed.
    pub fn remember(&self, model: Arc<Model>) -> io::Result<()> {
        let text = serde_json::to_vec_pretty(&*model)?;
        let mut models = self.models();
        let known = models.iter_mut();
        let file = match known.into_iter().find(|(_, m)| is_same_camera(m, &model)) {
            Some((file, known)) => {
                *known = model;
                file.clone()
            }
            None => {
                let file = self.file(&model);
                models.push((file.clone(), model));
                file
            }
        };
        drop(models);
        fs::create_dir_all(&self.folder)?;
        let unfinished = file.with_extension("new");
        fs::write(&unfinished, text)?;
        fs::rename(unfinished, file)
    }

    pub fn forget(&self, model: &Model) -> io::Result<()> {
        let mut models = self.models();
        let forgotten = models.extract_if(.., |(_, known)| is_same_camera(known, model));
        let mut result = Ok(());
        for (file, _) in forgotten {
            match fs::remove_file(file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => result = Err(error),
                _ => {}
            }
        }
        result
    }

    /// The name has only letters, digits and dashes, so it is fine anywhere. Its
    /// end is different for every camera.
    fn file(&self, model: &Model) -> PathBuf {
        let device = model.device.as_deref().unwrap_or_default();
        let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
        let start: String = device.chars().map(plain).take(60).collect();
        let whole = format!("{device:?} {:?}", model.layout());
        let end = name_for(whole.as_bytes());
        self.folder.join(format!("{start}-{end}.json"))
    }
}

fn is_same_camera(a: &Model, b: &Model) -> bool {
    a.device == b.device && a.is_laid_out_like(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_camera_is_sound() {
        assert_eq!(built_in().len(), BUILT_IN.len());
        for model in built_in() {
            assert!(model.is_sound() && model.confirmed && model.is_built_in());
            assert!(model.scale.is_some() && model.device.is_none());
        }
    }

    fn new_camera() -> Model {
        Model {
            name: "New".into(),
            device: Some("Maker: \"Camera\" / 2".into()),
            scale: None,
            confirmed: false,
            ..(*Model::first()).clone()
        }
    }

    #[test]
    fn cameras_are_remembered_and_forgotten() {
        let folder = std::env::temp_dir().join(format!("thermal-models-{}", std::process::id()));
        let found = Arc::new(new_camera());
        let cameras = Remembered::load(folder.clone());
        assert_eq!(cameras.newest(&found), found);
        assert!(!cameras.has("Maker: \"Camera\" / 2", found.sends));

        for steps in [10.0, 20.0] {
            let confirmed = Arc::new(Model {
                scale: Some(Scale::kelvin(steps)),
                confirmed: true,
                ..new_camera()
            });
            cameras.remember(confirmed.clone()).unwrap();
            // Now, and after a restart.
            for cameras in [&cameras, &Remembered::load(folder.clone())] {
                assert_eq!(cameras.newest(&found), confirmed);
                assert!(cameras.has("Maker: \"Camera\" / 2", found.sends));
                let other = Arc::new(Model {
                    big_endian: true,
                    ..new_camera()
                });
                assert_eq!(cameras.newest(&other), other);
            }
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

        // Files that would crash the app are not used.
        let bad = [
            r#"{"name": "#.to_owned(),
            serde_json::to_string(&new_camera())
                .unwrap()
                .replace("\"temperature_row\":192", "\"temperature_row\":193"),
        ];
        for (i, text) in bad.iter().enumerate() {
            fs::write(folder.join(format!("bad-{i}.json")), text).unwrap();
        }
        assert_eq!(Remembered::load(folder.clone()).models().len(), 1);

        cameras.forget(&found).unwrap();
        cameras.forget(&found).unwrap();
        assert_eq!(cameras.newest(&found), found);
        assert_eq!(Remembered::load(folder.clone()).models().len(), 0);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn similar_cameras_have_files_of_their_own() {
        let folder = std::env::temp_dir().join(format!("thermal-similar-{}", std::process::id()));
        let cameras = Remembered::load(folder.clone());
        let camera = |device: &str, picture_row| {
            Arc::new(Model {
                device: Some(device.into()),
                picture_row,
                ..new_camera()
            })
        };
        let all = [
            camera("Camera A", None),
            camera("Camera-A", None),
            camera("Camera-A", Some(0)),
        ];
        for model in &all {
            cameras.remember(model.clone()).unwrap();
        }
        cameras.forget(&all[1]).unwrap();
        let left = Remembered::load(folder.clone());
        assert_eq!(left.models().len(), 2);
        assert!([0, 2].iter().all(
            |&i| left.newest(&all[i]) == all[i] && left.models().iter().any(|m| m.1 == all[i])
        ));

        // A file that someone named themselves is used and forgotten as well.
        let file = folder.join("mine.json");
        fs::write(&file, serde_json::to_vec(&*all[1]).unwrap()).unwrap();
        let again = Remembered::load(folder.clone());
        again.remember(all[1].clone()).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        again.forget(&all[1]).unwrap();
        assert!(!file.exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn photos_follow_what_was_found_out_later() {
        let folder = std::env::temp_dir().join(format!("thermal-later-{}", std::process::id()));
        let cameras = Remembered::load(folder.clone());
        let confirmed = |steps| {
            Arc::new(Model {
                scale: Some(Scale::kelvin(steps)),
                confirmed: true,
                ..new_camera()
            })
        };
        let (wrong, right) = (confirmed(10.0), confirmed(20.0));
        assert_eq!(cameras.newest(&wrong), wrong);
        cameras.remember(right.clone()).unwrap();
        assert_eq!(cameras.newest(&wrong), right);
        assert_eq!(cameras.newest(&Model::first()), Model::first());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn impossible_cameras_are_not_sound() {
        let change = |change: fn(&mut Model)| {
            let mut model = new_camera();
            change(&mut model);
            model.is_sound()
        };
        assert!(change(|_| ()));
        assert!(change(|m| m.picture_row = None));
        assert!(!change(|m| m.picture_row = Some(usize::MAX)));
        assert!(!change(|m| m.size.rows = 0));
        assert!(!change(|m| m.size.columns = 255));
        assert!(!change(|m| m.sends.rows = usize::MAX));
        assert!(!change(|m| m.scale = Some(Scale::kelvin(0.0))));
        assert!(!change(|m| m.scale = Some(Scale::kelvin(1e-37))));
        assert!(!change(|m| m.confirmed = true)); // Without a scale.
    }
}
