//! Photos that handheld cameras save together with the temperature of every
//! pixel: those of FLIR, Fluke, InfiRay and HTi.

use std::io::{self, Cursor, Read};
use std::panic;

use image::RgbImage;
use libblackbody::{PngThermogram, Thermogram, ThermogramTrait, TiffThermogram};

use zip::ZipArchive;
use zip::result::ZipResult;

use crate::brightness::automatic;
use crate::camera_photo::enlarged;
use crate::temperatures::{POSSIBLE, Size};

/// No camera sees less than this in either direction.
const SMALLEST: usize = 16;
/// Or more than this. Graphics cards have a limit.
const LARGEST: usize = 2560;
/// In bytes. Fluke's files unpack to a small part of this.
const LARGEST_UNPACKED: u64 = 64 << 20;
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
        // The decoder panics on some damaged files.
        panic::catch_unwind(|| Self::decode(file)).ok()?
    }

    fn decode(file: &[u8]) -> Option<Self> {
        // The decoder would take the grey of any such picture for degrees.
        if PngThermogram::matches_magic(file) || TiffThermogram::matches_magic(file) {
            return None;
        }
        if file.starts_with(b"PK") && !unpacks_to_little(file).ok()? {
            return None;
        }
        let photo = Thermogram::from_bytes(file).ok()?;

        let kelvin = photo.thermal();
        let size = Size::new(kelvin.width(), kelvin.height());
        if size.columns.min(size.rows) < SMALLEST || size.columns.max(size.rows) > LARGEST {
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
        enlarged(automatic(&celsius), self.size).to_rgb8()
    }
}

/// Fluke's files are ZIP archives. A small one can unpack to more than there is
/// memory for, and the decoder does not check.
fn unpacks_to_little(file: &[u8]) -> ZipResult<bool> {
    let mut archive = ZipArchive::new(Cursor::new(file))?;
    let mut left = LARGEST_UNPACKED;
    for i in 0..archive.len() {
        let packed = archive.by_index(i)?;
        // What it says and what is in it can differ. The decoder makes room for
        // the first before it unpacks the second.
        if packed.size() > left {
            return Ok(false);
        }
        let size = io::copy(&mut packed.take(left + 1), &mut io::sink())?;
        let Some(rest) = left.checked_sub(size) else {
            return Ok(false);
        };
        left = rest;
    }
    Ok(true)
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
