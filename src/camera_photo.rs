//! Photos taken with the app: ordinary PNG pictures that also carry the
//! temperature of every pixel, which only this app reads.

use std::io::Cursor;
use std::sync::Arc;

use image::imageops::FilterType;
use image::{DynamicImage, GrayImage, ImageFormat};

use crate::camera::Frame;
use crate::model::Model;
use crate::temperatures::Size;

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The case of these letters tells other programs that they can ignore this
/// chunk, and should drop it if they change the picture.
const CHUNK: &[u8; 4] = b"thPK";
/// Only the numbers, from the first camera. Older versions of the app read it.
const FIRST_CAMERA: u8 = 1;
/// The length of the camera's description, the description and the numbers.
const ANY_CAMERA: u8 = 2;
/// The last chunk of every PNG, which is always the same.
const END: &[u8] = b"\0\0\0\0IEND\xAE\x42\x60\x82";

/// The numbers a camera sent for each pixel of a photo.
#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    pub model: Arc<Model>,
    pub raw: Vec<u16>,
}

/// The size of the saved picture. It is larger than what the camera sees, or it
/// would be tiny in other programs.
pub fn picture_size(size: Size) -> (u32, u32) {
    let times = 1280usize.div_ceil(size.columns.max(size.rows));
    ((size.columns * times) as u32, (size.rows * times) as u32)
}

pub fn picture(frame: &Frame) -> DynamicImage {
    enlarged(frame.brightness.clone(), frame.model.size)
}

pub fn enlarged(brightness: Vec<u8>, size: Size) -> DynamicImage {
    let small = GrayImage::from_raw(size.columns as u32, size.rows as u32, brightness);
    let small = small.expect("there is one brightness per pixel");
    let (width, height) = picture_size(size);
    if (width, height) == small.dimensions() {
        return small.into();
    }
    DynamicImage::from(small).resize_exact(width, height, FilterType::CatmullRom)
}

/// The whole file.
pub fn encode(frame: &Frame) -> image::ImageResult<Vec<u8>> {
    let mut file = Vec::new();
    picture(frame).write_to(&mut Cursor::new(&mut file), ImageFormat::Png)?;
    file.truncate(file.len() - END.len());

    let mut body = CHUNK.to_vec();
    if frame.model == Model::first() {
        body.push(FIRST_CAMERA);
    } else {
        let model = serde_json::to_vec(&*frame.model).map_err(std::io::Error::other)?;
        body.push(ANY_CAMERA);
        body.extend((model.len() as u32).to_be_bytes());
        body.extend(model);
    }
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
pub fn measured(file: &[u8]) -> Option<Measured> {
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
        if crc32fast::hash(body) != u32::from_be_bytes(*check) {
            return None;
        }
        return decode(data);
    }
}

fn decode(data: &[u8]) -> Option<Measured> {
    let (model, numbers) = match data.split_first()? {
        (&FIRST_CAMERA, numbers) => (Model::first(), numbers),
        (&ANY_CAMERA, rest) => {
            let (length, rest) = rest.split_first_chunk::<4>()?;
            let (model, numbers) = rest.split_at_checked(u32::from_be_bytes(*length) as usize)?;
            (Arc::new(serde_json::from_slice(model).ok()?), numbers)
        }
        _ => return None,
    };
    if !model.is_sound() || numbers.len() != model.size.pixels() * 2 {
        return None;
    }
    let numbers = numbers.as_chunks().0.iter();
    let raw = numbers.map(|pair| u16::from_le_bytes(*pair)).collect();
    Some(Measured { model, raw })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Scale;

    fn frame(model: Arc<Model>) -> Frame {
        let pixels = 0..model.size.pixels();
        Frame {
            brightness: pixels.clone().map(|i| (i % 251) as u8).collect(),
            raw: pixels.map(|i| (i * 7 % 65_521) as u16).collect(),
            model,
        }
    }

    fn other_camera() -> Model {
        Model {
            name: "Wärmebild 3".into(),
            device: Some("Wärmebild 3".into()),
            sends: Size::new(384, 292),
            size: Size::new(384, 288),
            picture_row: None,
            temperature_row: 0,
            big_endian: true,
            scale: Some(Scale {
                steps_per_degree: 31.7,
                celsius_at_zero: -211.3,
            }),
            confirmed: false,
        }
    }

    #[test]
    fn a_saved_photo_keeps_every_temperature() {
        let without_scale = Model {
            scale: None,
            ..other_camera()
        };
        for (model, size) in [
            (Model::first(), (1280, 960)),
            (Arc::new(other_camera()), (1536, 1152)),
            (Arc::new(without_scale), (1536, 1152)),
        ] {
            let frame = frame(model);
            let mut file = encode(&frame).unwrap();
            let expected = Measured {
                model: frame.model,
                raw: frame.raw,
            };
            assert_eq!(measured(&file), Some(expected));
            // Other programs still see a picture.
            let picture = image::load_from_memory(&file).unwrap();
            assert_eq!((picture.width(), picture.height()), size);

            for cut in [0, 7, 30, file.len() / 2, file.len() - 20] {
                assert_eq!(measured(&file[..cut]), None);
            }
            let near_the_end = file.len() - 100;
            file[near_the_end] ^= 1;
            assert_eq!(measured(&file), None);
        }
        assert_eq!(measured(include_bytes!("../assets/icon.png")), None);
    }

    /// Version 0.5.0 opens nothing else.
    #[test]
    fn photos_from_the_first_camera_have_not_changed() {
        let file = encode(&frame(Model::first())).unwrap();
        let at = file.windows(4).position(|name| name == CHUNK).unwrap();
        assert_eq!(file[at - 4..at], (256 * 192 * 2 + 1u32).to_be_bytes());
        assert_eq!(file[at + 4..at + 9], [1, 0, 0, 7, 0]);
    }

    #[test]
    fn a_camera_that_cannot_be_is_not_opened() {
        let mut frame = frame(Arc::new(other_camera()));
        for size in [
            Size::new(384, 300),
            Size::new(0, 0),
            Size::new(1 << 40, 1 << 40),
        ] {
            let model = Model {
                size,
                ..other_camera()
            };
            let text = serde_json::to_vec(&model).unwrap();
            let mut data = vec![ANY_CAMERA];
            data.extend((text.len() as u32).to_be_bytes());
            data.extend(text);
            data.extend(frame.raw.iter().flat_map(|raw| raw.to_le_bytes()));
            assert_eq!(decode(&data), None);
        }
        frame.raw.pop();
        assert_eq!(measured(&encode(&frame).unwrap()), None);
    }
}
