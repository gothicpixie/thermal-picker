//! Photos as handheld cameras save them, made by tools/make_saved_photos.py.

use std::cell::Cell;
use std::io::{Cursor, Read};
use std::panic;
use std::path::Path;

use thermal_picker::saved_photo::SavedPhoto;

const FILES: [&str; 4] = ["flir.jpg", "hti.jpg", "infiray.irg", "fluke.is2"];

fn file(name: &str) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved");
    std::fs::read(folder.join(name)).unwrap()
}

#[test]
fn they_have_their_real_temperatures() {
    let truth: Vec<(usize, usize, f32)> = serde_json::from_slice(&file("truth.json")).unwrap();
    let fluke = "Fluke Thermography camera";
    let cameras = [Some("FLIR E5"), Some("HTI HT-04D"), None, Some(fluke)];
    for (name, camera) in FILES.into_iter().zip(cameras) {
        let photo = SavedPhoto::read(&file(name)).unwrap();
        assert_eq!((photo.size.columns, photo.size.rows), (96, 72), "{name}");
        assert_eq!(photo.camera.as_deref(), camera);
        for &(x, y, celsius) in &truth {
            let read = photo.celsius[y * 96 + x].unwrap();
            let off = (read - celsius).abs();
            assert!(off < 0.06, "{name} at {x}, {y}: {read} is not {celsius}");
        }
        let picture = photo.picture();
        assert_eq!(picture.dimensions(), (1344, 1008));
        let brightness = |x: u32, y: u32| picture.get_pixel(x * 14 + 7, y * 14 + 7).0[0];
        assert!(brightness(25, 30) > 250 && brightness(70, 45) < 5, "{name}");
    }
    let emissivity = FILES.map(|name| SavedPhoto::read(&file(name)).unwrap().emissivity);
    // The decoder does not tell that of an InfiRay photo.
    assert_eq!(emissivity, [Some(0.95), Some(0.97), None, Some(0.9)]);
    // Nothing gives off none of its heat, or more than all of it.
    let mut photo = file("hti.jpg");
    let at = photo.len() - 24;
    assert_eq!(photo[at], 97);
    for percent in [0, 200] {
        photo[at] = percent;
        assert_eq!(SavedPhoto::read(&photo).unwrap().emissivity, None);
    }
}

#[test]
fn other_files_are_left_to_the_rest_of_the_app() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for path in ["docs/demo-photo.jpg", "docs/images/phone.png", "README.md"] {
        let file = std::fs::read(root.join(path)).unwrap();
        assert!(SavedPhoto::read(&file).is_none(), "{path}");
    }
    // The grey of such a picture could be anything, but the decoder takes it for
    // steps of 1/100 K.
    let grey = image::ImageBuffer::from_pixel(64, 48, image::Luma([29_500u16]));
    for format in [image::ImageFormat::Png, image::ImageFormat::Tiff] {
        let mut file = std::io::Cursor::new(Vec::new());
        grey.write_to(&mut file, format).unwrap();
        assert!(SavedPhoto::read(file.get_ref()).is_none(), "{format:?}");
    }
}

/// A photo from an InfiRay camera with the same number everywhere, in 1/16 K.
fn infiray([columns, rows]: [u16; 2], number: u16) -> Vec<u8> {
    let old = file("infiray.irg");
    let pixels = usize::from(columns) * usize::from(rows);
    let mut new = old[..128].to_vec();
    for (at, count) in [(4, pixels), (13, pixels * 2)] {
        new[at..at + 4].copy_from_slice(&(count as u32).to_le_bytes());
        new[at + 4..at + 6].copy_from_slice(&rows.to_le_bytes());
        new[at + 6..at + 8].copy_from_slice(&columns.to_le_bytes());
    }
    new.extend(vec![128; pixels]);
    new.extend(number.to_le_bytes().repeat(pixels));
    new.extend(&old[128 + 96 * 72 * 3..]);
    new
}

#[test]
fn photos_that_make_no_sense_are_not_read() {
    let read = SavedPhoto::read(&infiray([64, 48], 4700)).unwrap();
    assert!((read.celsius[0].unwrap() - 20.6).abs() < 0.01);
    assert!(SavedPhoto::read(&infiray([48, 8], 4700)).is_none());
    // Too large to show.
    assert!(SavedPhoto::read(&infiray([2561, 16], 4700)).is_none());
    // -273 °C and 3823 °C. A few such pixels are fine.
    for number in [0, u16::MAX] {
        assert!(SavedPhoto::read(&infiray([64, 48], number)).is_none());
        let mut photo = infiray([64, 48], 4700);
        let first = 128 + 64 * 48;
        photo[first..first + 2].copy_from_slice(&number.to_le_bytes());
        let celsius = SavedPhoto::read(&photo).unwrap().celsius;
        assert!(celsius[0].is_none() && celsius[1].is_some());
    }
}

#[test]
fn photos_can_be_wide_or_tall() {
    let pictures = [([64, 48], (1280, 960)), ([48, 64], (960, 1280))];
    let large = [([1600, 1200], (1600, 1200)), ([1200, 1600], (1200, 1600))];
    for (size, picture) in pictures.into_iter().chain(large) {
        let photo = SavedPhoto::read(&infiray(size, 4700)).unwrap();
        assert_eq!(photo.picture().dimensions(), picture);
    }
}

#[test]
fn archives_that_unpack_to_too_much_are_not_read() {
    let whole = file("fluke.is2");
    let with_silence = |size: u64| {
        let mut archive = zip::ZipWriter::new_append(Cursor::new(whole.clone())).unwrap();
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file("Audio.wav", options).unwrap();
        std::io::copy(&mut std::io::repeat(0).take(size), &mut archive).unwrap();
        archive.finish().unwrap().into_inner()
    };
    assert!(SavedPhoto::read(&with_silence(1 << 20)).is_some());
    let large = with_silence(64 << 20);
    assert!(large.len() < 200_000);
    assert!(SavedPhoto::read(&large).is_none());

    // The list at the end can say that something large is small, or the reverse.
    for (mut wrong, size) in [(large, 100u32), (whole.clone(), 1 << 31)] {
        let last = wrong.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
        wrong[last + 24..last + 28].copy_from_slice(&size.to_le_bytes());
        assert!(SavedPhoto::read(&wrong).is_none(), "{size}");
    }
}

thread_local! {
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

#[test]
fn damaged_photos_do_no_harm() {
    // The decoder's own panics would fill the screen.
    let show = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if !QUIET.get() {
            show(info);
        }
    }));
    let mut state = 1u32;
    let mut random = |below: usize| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as usize % below
    };
    for name in FILES {
        let whole = file(name);
        for i in 0..400 {
            let mut damaged = whole.clone();
            if i % 4 == 0 {
                damaged.truncate(random(whole.len()));
            } else {
                // Mostly in the first part, which says where everything is.
                let part = if i % 4 == 1 { whole.len() } else { 400 };
                for _ in 0..=i % 3 {
                    damaged[random(part)] = random(256) as u8;
                }
            }
            QUIET.set(true);
            let photo = SavedPhoto::read(&damaged);
            QUIET.set(false);
            if let Some(photo) = photo {
                assert_eq!(photo.celsius.len(), photo.size.pixels());
                // This takes longer than all the rest.
                if i % 40 < 4 {
                    photo.picture();
                }
            }
        }
    }
}
