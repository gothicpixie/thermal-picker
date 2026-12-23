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

/// To add a camera, put its file here.
const BUILT_IN: [&str; 1] = [include_str!("../assets/cameras/hti-ht-203h.json")];

/// No camera of this kind has anywhere near as many pixels in a row or column.
const LARGEST: usize = 4096;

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
        self.steps_per_degree.is_normal() && self.celsius_at_zero.is_finite()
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
    }

    /// Whether both send the same kind of picture, whatever its scale.
    pub fn is_laid_out_like(&self, other: &Self) -> bool {
        let layout = |model: &Self| {
            let rows = (model.picture_row, model.temperature_row);
            (model.sends, model.size, rows, model.big_endian)
        };
        layout(self) == layout(other)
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
    models: Mutex<Vec<Arc<Model>>>,
}

impl Remembered {
    /// Files that make no sense are left alone and not used.
    pub fn load(folder: PathBuf) -> Self {
        let files = fs::read_dir(&folder).into_iter().flatten().flatten();
        let is_json = |path: &PathBuf| path.extension().is_some_and(|e| e == "json");
        let mut paths: Vec<PathBuf> = files.map(|file| file.path()).filter(is_json).collect();
        paths.sort();
        let read = |path: PathBuf| serde_json::from_slice(&fs::read(path).ok()?).ok();
        let models = paths.into_iter().filter_map(read);
        let models = models.filter(Model::is_sound).map(Arc::new).collect();
        Self {
            folder,
            models: Mutex::new(models),
        }
    }

    fn models(&self) -> std::sync::MutexGuard<'_, Vec<Arc<Model>>> {
        self.models.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is known about this camera by now.
    pub fn newest(&self, model: &Arc<Model>) -> Arc<Model> {
        if model.confirmed {
            return model.clone();
        }
        let models = self.models();
        let found = models.iter().find(|known| is_same_camera(known, model));
        found.unwrap_or(model).clone()
    }

    pub fn has(&self, device: &str, sends: Size) -> bool {
        let is_it = |m: &Arc<Model>| m.device.as_deref() == Some(device) && m.sends == sends;
        self.models().iter().any(is_it)
    }

    /// Takes the place of what was known about the same camera before.
    pub fn remember(&self, model: Arc<Model>) -> io::Result<()> {
        let text = serde_json::to_vec_pretty(&*model)?;
        let file = self.file(&model);
        self.models().retain(|known| !is_same_camera(known, &model));
        self.models().push(model);
        fs::create_dir_all(&self.folder)?;
        let unfinished = file.with_extension("new");
        fs::write(&unfinished, text)?;
        fs::rename(unfinished, file)
    }

    pub fn forget(&self, model: &Model) -> io::Result<()> {
        self.models().retain(|known| !is_same_camera(known, model));
        match fs::remove_file(self.file(model)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// The name has only letters, digits and dashes, so it is fine anywhere.
    fn file(&self, model: &Model) -> PathBuf {
        let device = model.device.as_deref().unwrap_or_default();
        let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
        let device: String = device.chars().map(plain).take(60).collect();
        let Size { columns, rows } = model.sends;
        let start = model.temperature_row;
        let order = if model.big_endian { "-big" } else { "" };
        let name = format!("{device}-{columns}x{rows}-{start}{order}.json");
        self.folder.join(name)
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
    }
}
