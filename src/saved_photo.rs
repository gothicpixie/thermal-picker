//! Photos that handheld cameras save together with the temperature of every
//! pixel: those of FLIR, Fluke, InfiRay and HTi.

use std::panic;

use image::RgbImage;
use libblackbody::{PngThermogram, Thermogram, ThermogramTrait, TiffThermogram};

use crate::camera::white_hot;
use crate::camera_photo::{enlarged, picture_size};
use crate::temperatures::{POSSIBLE, Size};

/// No camera sees less than this in either direction.
const SMALLEST: usize = 16;
/// Graphics cards have a limit.
const LARGEST: u32 = 2560;
const KELVIN: f32 = 273.15;

pub struct SavedPhoto {
    /// Its maker and model, as far as the file says.
    pub camera: Option<String>,
    /// How well things give off heat, as it was set on the camera.
    pub emissivity: Option<f32>,
    pub size: Size,
    /// Row by row. `None` where the camera could not tell.
    pub celsius: Vec<Option<f32>>,
}

impl SavedPhoto {
    /// `None` if this is any other file, or damaged.
    pub fn read(file: &[u8]) -> Option<Self> {
        // The decoder would take the grey of any such picture for degrees.
        if PngThermogram::matches_magic(file) || TiffThermogram::matches_magic(file) {
            return None;
        }
        // It panics on some damaged files.
        let decoded = panic::catch_unwind(|| Thermogram::from_bytes(file));
        let photo = decoded.ok()?.ok()?;

        let kelvin = photo.thermal();
        let size = Size::new(kelvin.width(), kelvin.height());
        if size.columns.min(size.rows) < SMALLEST {
            return None;
        }
        let (width, height) = picture_size(size);
        if width.max(height) > LARGEST {
            return None;
        }
        let celsius = kelvin.pixels().map(|t| t.value - KELVIN);
        let celsius: Vec<_> = celsius
            .map(|t| POSSIBLE.contains(&t).then_some(t))
            .collect();
        if celsius.iter().flatten().count() * 2 < size.pixels() {
            return None;
        }
        let (camera, settings) = (photo.camera_metadata(), photo.capture_parameters());
        Some(Self {
            camera: name(camera.make, camera.model),
            emissivity: settings.emissivity.filter(|e| (0.01..=1.0).contains(e)),
            size,
            celsius,
        })
    }

    /// The camera's own picture may have colours, numbers or an ordinary photo
    /// in it, and need not show the same area.
    pub fn picture(&self) -> RgbImage {
        let celsius = self.celsius.iter();
        let celsius: Vec<f32> = celsius.map(|t| t.unwrap_or(f32::NAN)).collect();
        enlarged(white_hot(&celsius), self.size).to_rgb8()
    }
}

/// "FLIR Systems AB" and "FLIR E5" is just a "FLIR E5".
fn name(make: Option<String>, model: Option<String>) -> Option<String> {
    let clean = |text: String| {
        let text: String = text.chars().filter(|c| !c.is_control()).take(40).collect();
        Some(text.trim().to_owned()).filter(|text| !text.is_empty())
    };
    match (make.and_then(clean), model.and_then(clean)) {
        (Some(make), Some(model)) => {
            let first = |text: &str| text.split(' ').next().unwrap_or_default().to_lowercase();
            let has_make = first(&make) == first(&model);
            Some(if has_make {
                model
            } else {
                format!("{make} {model}")
            })
        }
        (Some(make), None) => Some(format!("{make} camera")),
        (None, model) => model,
    }
}
