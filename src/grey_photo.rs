//! A white hot or black hot photo from any other app or camera.
//!
//! It does not say what its brightness means in degrees, but someone who knows
//! two temperatures in it can.

use image::imageops::FilterType;
use image::{DynamicImage, RgbImage};

use crate::photo::{PhotoError, colourfulness};
use crate::temperatures::Size;

/// Few cameras of this kind have more pixels in a row. Apps enlarge the
/// picture, but that adds nothing to read.
const COLUMNS: usize = 320;
/// Smaller than this, there is nothing to see.
const SMALLEST: Size = Size::new(32, 24);
/// Larger pictures are made smaller, also because graphics cards have a limit.
const LARGEST: u32 = 2560;
/// No camera makes pictures that are longer than this, compared with their
/// other side.
const LONGEST: usize = 3;
/// Between the darkest and the brightest place.
const CONTRAST: f32 = 10.0;

pub struct GreyPhoto {
    /// What keeps it from being read like a photo from HTi's app.
    pub why: PhotoError,
    pub size: Size,
    pub picture: RgbImage,
    /// Row by row. `None` where something coloured is drawn over the picture.
    pub brightness: Vec<Option<f32>>,
}

impl GreyPhoto {
    /// `why` is also the answer if there is nothing to see here.
    pub fn read(image: &DynamicImage, why: PhotoError) -> Result<Self, PhotoError> {
        let picture = if image.width().max(image.height()) > LARGEST {
            let shrunk = image.resize(LARGEST, LARGEST, FilterType::Triangle);
            shrunk.to_rgb8()
        } else {
            image.to_rgb8()
        };
        let whole = Size::new(picture.width() as usize, picture.height() as usize);
        let columns = whole.columns.min(COLUMNS);
        let rows = (whole.rows * columns).div_ceil(whole.columns.max(1));
        let is_long = columns > rows * LONGEST || rows > columns * LONGEST;
        if columns < SMALLEST.columns || rows < SMALLEST.rows || is_long {
            return Err(why);
        }
        let coloured = picture.pixels().filter(|p| colourfulness(p.0) > 24);
        if coloured.count() > whole.pixels() / 10 {
            return Err(PhotoError::ColourPalette);
        }
        let size = Size::new(columns, rows);
        let brightness = average_cells(&picture, size);
        let seen = || brightness.iter().flatten().copied();
        let darkest = seen().fold(f32::INFINITY, f32::min);
        let brightest = seen().fold(f32::NEG_INFINITY, f32::max);
        if brightest - darkest < CONTRAST {
            return Err(why);
        }
        Ok(Self {
            why,
            size,
            picture,
            brightness,
        })
    }
}

fn average_cells(picture: &RgbImage, size: Size) -> Vec<Option<f32>> {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let covered = coloured_ink(picture);
    // Every pixel belongs to exactly one cell.
    let mut cells = vec![(0.0, 0, 0); size.pixels()];
    for (i, pixel) in picture.pixels().enumerate() {
        let column = (i % width) * size.columns / width;
        let row = (i / width) * size.rows / height;
        let (sum, count, all) = &mut cells[row * size.columns + column];
        *all += 1;
        if !covered[i] {
            *sum += pixel.0.iter().map(|&part| f32::from(part)).sum::<f32>() / 3.0;
            *count += 1;
        }
    }
    let average = |(sum, count, all)| (count * 4 > all).then(|| sum / count as f32);
    cells.into_iter().map(average).collect()
}

/// Everything coloured was drawn on: the picture itself is grey. Its edges are
/// smeared a little when the photo is saved.
fn coloured_ink(picture: &RgbImage) -> Vec<bool> {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let reach = if width > COLUMNS { 2 } else { 0 };
    let mut covered = vec![false; width * height];
    for (i, pixel) in picture.pixels().enumerate() {
        if colourfulness(pixel.0) <= 40 {
            continue;
        }
        let (x, y) = (i % width, i / width);
        for y in y.saturating_sub(reach)..=(y + reach).min(height - 1) {
            let columns = x.saturating_sub(reach)..=(x + reach).min(width - 1);
            covered[y * width..][columns].fill(true);
        }
    }
    covered
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;
    use proptest::prelude::*;

    /// Brighter to the right and further down, with a red line in the middle.
    fn picture(width: u32, height: u32) -> RgbImage {
        RgbImage::from_fn(width, height, |x, y| {
            if y == height / 2 {
                return Rgb([220, 30, 30]);
            }
            let across = x as f32 / (width - 1) as f32;
            let down = y as f32 / (height - 1) as f32;
            Rgb([(20.0 + 150.0 * across + 60.0 * down) as u8; 3])
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]
        /// Whatever its size, every cell has the brightness of its place.
        #[test]
        fn photos_of_any_size_are_read(width in 40u32..700, height in 40u32..700) {
            prop_assume!(width.max(height) * 2 < width.min(height) * 5);
            let read = GreyPhoto::read(&picture(width, height).into(), PhotoError::NoMarks);
            let photo = read.unwrap();
            let Size { columns, rows } = photo.size;
            prop_assert_eq!(columns, (width as usize).min(320));
            let shape = columns as f32 / rows as f32 / (width as f32 / height as f32);
            prop_assert!((shape - 1.0).abs() < 0.05);
            prop_assert_eq!(photo.brightness.len(), photo.size.pixels());
            let mut hidden = 0;
            for (i, found) in photo.brightness.iter().enumerate() {
                let Some(found) = found else {
                    hidden += 1;
                    continue;
                };
                let across = ((i % columns) as f32 + 0.5) / columns as f32;
                let down = ((i / columns) as f32 + 0.5) / rows as f32;
                let expected = 20.0 + 150.0 * across + 60.0 * down;
                prop_assert!((found - expected).abs() < 5.0, "{found} {expected}");
            }
            prop_assert!(hidden <= columns * 5);
        }
    }

    #[test]
    fn a_large_photo_is_made_smaller() {
        let photo = GreyPhoto::read(&picture(4000, 3000).into(), PhotoError::NoMarks).unwrap();
        assert_eq!(photo.picture.dimensions(), (2560, 1920));
        assert_eq!(photo.size, Size::new(320, 240));
    }

    #[test]
    fn pictures_with_nothing_to_read_keep_their_reason() {
        let refuse = |picture: RgbImage| {
            let read = GreyPhoto::read(&picture.into(), PhotoError::NoMarks);
            read.err().unwrap()
        };
        assert_eq!(refuse(RgbImage::new(800, 900)), PhotoError::NoMarks);
        assert_eq!(refuse(picture(20, 20)), PhotoError::NoMarks);
        assert_eq!(refuse(picture(1200, 60)), PhotoError::NoMarks);
        let coloured = RgbImage::from_fn(640, 480, |x, y| Rgb([(x / 3) as u8, (y / 2) as u8, 90]));
        assert_eq!(refuse(coloured), PhotoError::ColourPalette);
    }
}
