//! A photo saved by HTi's phone app, at the size the app saves it.

use std::fmt;

use image::DynamicImage;
use image::imageops::FilterType;

use crate::temperatures::Size;

pub const WIDTH: usize = 1280;
pub const HEIGHT: usize = 960;

/// The sensor is 256x192, and the app saves it five times larger. One sensor
/// pixel is the finest detail a photo really has, so that is what gets picked.
pub const CELL: usize = 5;
pub const COLUMNS: usize = WIDTH / CELL;
pub const ROWS: usize = HEIGHT / CELL;
pub const SIZE: Size = Size::new(COLUMNS, ROWS);

pub struct Photo {
    pixels: Vec<[u8; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotoError {
    WrongShape { width: u32, height: u32 },
    ColourPalette,
    NoMarks,
    NoContrast,
}

impl fmt::Display for PhotoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongShape { width, height } => write!(
                f,
                "This picture is {width} x {height}. The camera's app saves 1280 x 960, so this one \
                 may be cropped or a screenshot. Open the original photo."
            ),
            Self::ColourPalette => write!(
                f,
                "This picture uses a colour palette and has no temperatures saved with it, so it \
                 cannot be read. White hot and black hot pictures can."
            ),
            Self::NoMarks => write!(
                f,
                "The green coldest mark and red hottest mark were not found. They must be switched \
                 on in the camera's app when the photo is taken."
            ),
            Self::NoContrast => write!(
                f,
                "The coldest and hottest marks are equally bright, so there is no scale to read \
                 temperatures from."
            ),
        }
    }
}

impl std::error::Error for PhotoError {}

impl Photo {
    pub fn new(image: &DynamicImage) -> Result<Self, PhotoError> {
        let (width, height) = (image.width(), image.height());
        if width * 3 != height * 4 || width < WIDTH as u32 / 2 {
            return Err(PhotoError::WrongShape { width, height });
        }
        let rgb = if width as usize == WIDTH {
            image.to_rgb8()
        } else {
            image
                .resize_exact(WIDTH as u32, HEIGHT as u32, FilterType::Triangle)
                .to_rgb8()
        };
        let photo = Self {
            pixels: rgb.pixels().map(|p| p.0).collect(),
        };
        let coloured = photo.pixels.iter().filter(|p| colourfulness(**p) > 24);
        if coloured.count() > photo.pixels.len() / 10 {
            return Err(PhotoError::ColourPalette);
        }
        Ok(photo)
    }

    /// `None` outside the photo.
    pub fn get(&self, x: i32, y: i32) -> Option<[u8; 3]> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        (x < WIDTH && y < HEIGHT).then(|| self.pixels[y * WIDTH + x])
    }

    pub fn brightness(&self, x: i32, y: i32) -> Option<f32> {
        self.get(x, y)
            .map(|[r, g, b]| (f32::from(r) + f32::from(g) + f32::from(b)) / 3.0)
    }

    pub fn pixels(&self) -> &[[u8; 3]] {
        &self.pixels
    }
}

pub fn colourfulness([r, g, b]: [u8; 3]) -> u8 {
    r.max(g).max(b) - r.min(g).min(b)
}
