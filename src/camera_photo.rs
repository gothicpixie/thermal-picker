//! Photos taken with the app: ordinary PNG pictures that also carry the
//! temperature of every pixel, which only this app reads.

use std::io::Cursor;

use image::imageops::FilterType;
use image::{DynamicImage, GrayImage, ImageFormat};

use crate::camera::Frame;
use crate::photo::{COLUMNS, HEIGHT, ROWS, WIDTH};

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The case of these letters tells other programs that they can ignore this
/// chunk, and should drop it if they change the picture.
const CHUNK: &[u8; 4] = b"thPK";
const VERSION: u8 = 1;
/// The last chunk of every PNG, which is always the same.
const END: &[u8] = b"\0\0\0\0IEND\xAE\x42\x60\x82";

pub fn picture(frame: &Frame) -> DynamicImage {
    let small = GrayImage::from_raw(COLUMNS as u32, ROWS as u32, frame.brightness.clone());
    let small = small.expect("a frame has one brightness per pixel");
    let large = (WIDTH as u32, HEIGHT as u32);
    DynamicImage::from(small).resize_exact(large.0, large.1, FilterType::CatmullRom)
}

/// The whole file.
pub fn encode(frame: &Frame) -> image::ImageResult<Vec<u8>> {
    let mut file = Vec::new();
    picture(frame).write_to(&mut Cursor::new(&mut file), ImageFormat::Png)?;
    file.truncate(file.len() - END.len());

    let mut body = CHUNK.to_vec();
    body.push(VERSION);
    body.extend(frame.raw.iter().flat_map(|raw| raw.to_le_bytes()));
    let length = (body.len() - CHUNK.len()) as u32;
    file.extend(length.to_be_bytes());
    file.extend(&body);
    file.extend(crc32fast::hash(&body).to_be_bytes());
    file.extend(END);
    Ok(file)
}

/// The temperatures in a file, as the camera sent them. `None` if this is any
/// other picture, or damaged.
pub fn temperatures(file: &[u8]) -> Option<Vec<u16>> {
    let mut rest = file.strip_prefix(SIGNATURE)?;
    loop {
        let (length, after) = rest.split_first_chunk::<4>()?;
        let length = u32::from_be_bytes(*length) as usize;
        let (body, after) = after.split_at_checked(length.checked_add(CHUNK.len())?)?;
        let (check, after) = after.split_first_chunk::<4>()?;
        rest = after;
        let Some(data) = body.strip_prefix(CHUNK) else {
            continue;
        };
        let data = data.strip_prefix(&[VERSION])?;
        let is_whole =
            data.len() == COLUMNS * ROWS * 2 && crc32fast::hash(body) == u32::from_be_bytes(*check);
        let numbers = data.as_chunks().0.iter();
        return is_whole.then(|| numbers.map(|pair| u16::from_le_bytes(*pair)).collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_photo_keeps_every_temperature() {
        let pixels = 0..COLUMNS * ROWS;
        let frame = Frame {
            brightness: pixels.clone().map(|i| (i % 251) as u8).collect(),
            raw: pixels.map(|i| (i * 7 % 65_521) as u16).collect(),
        };
        let mut file = encode(&frame).unwrap();
        assert_eq!(temperatures(&file), Some(frame.raw));
        // Other programs still see a picture.
        let picture = image::load_from_memory(&file).unwrap();
        assert_eq!((picture.width(), picture.height()), (1280, 960));

        for cut in [0, 7, 30, file.len() / 2, file.len() - 20] {
            assert_eq!(temperatures(&file[..cut]), None);
        }
        let near_the_end = file.len() - 100;
        file[near_the_end] ^= 1;
        assert_eq!(temperatures(&file), None);
        assert_eq!(temperatures(include_bytes!("../assets/icon.png")), None);
    }
}
