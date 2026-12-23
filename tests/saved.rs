//! Photos as handheld cameras save them, made by tools/make_saved_photos.py.

use std::panic;
use std::path::Path;

use thermal_picker::saved_photo::SavedPhoto;

const FILES: [&str; 3] = ["flir.jpg", "hti.jpg", "infiray.irg"];

fn file(name: &str) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved");
    std::fs::read(folder.join(name)).unwrap()
}

#[test]
fn they_have_their_real_temperatures() {
    let truth: Vec<(usize, usize, f32)> = serde_json::from_slice(&file("truth.json")).unwrap();
    let cameras = [Some("FLIR E5"), Some("HTI HT-04D"), None];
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
    assert_eq!(emissivity[0], Some(0.95));
    assert_eq!(emissivity[1], Some(0.97));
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

#[test]
fn damaged_photos_do_no_harm() {
    let show = panic::take_hook();
    // The decoder's own panics would fill the screen.
    panic::set_hook(Box::new(|_| {}));
    let result = panic::catch_unwind(|| {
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
                if let Some(photo) = SavedPhoto::read(&damaged) {
                    assert_eq!(photo.celsius.len(), photo.size.pixels());
                    // This takes longer than all the rest.
                    if i % 40 < 4 {
                        photo.picture();
                    }
                }
            }
        }
    });
    panic::set_hook(show);
    result.unwrap();
}
