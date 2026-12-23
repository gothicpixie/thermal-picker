//! Reads whole photos and compares every answer with the truth.

use std::path::{Path, PathBuf};
use std::time::Instant;

use thermal_picker::photo::{Photo, PhotoError};
use thermal_picker::thermal::{Pixel, Selection, ThermalPhoto, Unit};

fn root(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn open(path: &Path) -> ThermalPhoto {
    let image = image::open(path).unwrap();
    ThermalPhoto::read(&Photo::new(&image).unwrap()).unwrap()
}

/// These were drawn by tools/make_assets.py, so the truth is known everywhere.
#[test]
fn drawn_photos_read_correctly() {
    let truth = std::fs::read_to_string(root("tests/photos/truth.json")).unwrap();
    let truth: serde_json::Value = serde_json::from_str(&truth).unwrap();
    let mut wrong = Vec::new();
    for photo in truth.as_array().unwrap() {
        let name = photo["name"].as_str().unwrap();
        let number = |key: &str| photo[key].as_f64().unwrap() as f32;
        let start = Instant::now();
        let read = open(&root(&format!("tests/photos/{name}.jpg")));
        let time = start.elapsed();

        let mut check = |what: &str, got: Option<f32>, want: f32| {
            if got.is_none_or(|got| (got - want).abs() > 0.01) {
                wrong.push(format!("{name}: {what} is {want} but read as {got:?}"));
            }
        };
        check("coldest", read.coldest.printed, number("cold"));
        check("hottest", read.hottest.printed, number("hot"));
        check(
            "centre",
            read.centre.and_then(|c| c.printed),
            number("centre"),
        );
        for (key, anchor) in [("cold_at", read.coldest), ("hot_at", read.hottest)] {
            check(
                key,
                Some(anchor.column as f32),
                photo[key][0].as_f64().unwrap() as f32,
            );
            check(
                key,
                Some(anchor.row as f32),
                photo[key][1].as_f64().unwrap() as f32,
            );
        }
        let unit = if photo["unit"] == "C" {
            Unit::Celsius
        } else {
            Unit::Fahrenheit
        };
        if read.unit != unit {
            wrong.push(format!("{name}: unit read as {:?}", read.unit));
        }

        let (cold, hot) = (number("cold"), number("hot"));
        let scale = read.scale(cold, hot).unwrap();
        let (mut worst, mut covered) = (0.0f32, 0);
        for probe in photo["probes"].as_array().unwrap() {
            let at = |i: usize| probe[i].as_f64().unwrap();
            match read.brightness(at(0) as usize, at(1) as usize) {
                Some(b) => worst = worst.max((scale.temperature(b) - at(2) as f32).abs()),
                None => covered += 1,
            }
        }
        let temperatures = read
            .temperatures(cold, hot, Some(number("centre")))
            .unwrap();
        let mut worst_box = 0.0f32;
        for (i, truth) in photo["boxes"].as_array().unwrap().iter().enumerate() {
            let side = |i: usize| truth[i].as_u64().unwrap() as usize;
            let selection = Selection::between((side(0), side(1)), (side(2), side(3)));
            let found = temperatures.extremes(selection).unwrap();
            let off =
                |got: Pixel, i: usize| (got.temperature - truth[i].as_f64().unwrap() as f32).abs();
            worst_box = worst_box
                .max(off(found.lowest, 4))
                .max(off(found.highest, 5));
            if i == 0 {
                // The whole photo: exactly what the app marked and printed.
                let at = |pixel: Pixel| (pixel.column, pixel.row, pixel.temperature);
                assert_eq!(
                    at(found.lowest),
                    (read.coldest.column, read.coldest.row, cold)
                );
                assert_eq!(
                    at(found.highest),
                    (read.hottest.column, read.hottest.row, hot)
                );
            }
        }
        let share_box = worst_box / (hot - cold) * 100.0;
        println!("{name}: highest and lowest in a box off by {worst_box:.2} ({share_box:.1}%)");
        if share_box > 3.0 {
            wrong.push(format!("{name}: a box is {worst_box} off"));
        }
        let share = worst / (hot - cold) * 100.0;
        println!(
            "{name}: worst error {worst:.2} ({share:.1}% of range), {covered} covered, {time:.0?}"
        );
        if share > 2.0 || covered > 3 {
            wrong.push(format!(
                "{name}: {worst} off at worst, {covered} probes covered"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A real HT-203H photo. It is private, so it is not part of the project.
#[test]
fn real_photo_agrees_with_its_own_centre_label() {
    let path = root("samples/white-hot-1.jpg");
    if !path.exists() {
        eprintln!("skipped: {} is not here", path.display());
        return;
    }
    let read = open(&path);
    println!("{:?}\n{:?}\n{:?}", read.coldest, read.hottest, read.centre);
    assert_eq!(read.unit, Unit::Fahrenheit);
    assert_eq!((read.coldest.column, read.coldest.row), (110, 42));
    assert_eq!((read.hottest.column, read.hottest.row), (40, 147));
    assert_eq!(read.coldest.printed, Some(68.5));
    assert_eq!(read.hottest.printed, Some(89.7));
    let centre = read.centre.unwrap();
    assert_eq!(centre.printed, Some(85.1));
    let estimate = read
        .scale(68.5, 89.7)
        .unwrap()
        .temperature(centre.brightness);
    println!("centre: printed 85.1, estimated {estimate:.2}");
    assert!((estimate - 85.1).abs() < 0.5, "{estimate}");
}

#[test]
fn other_pictures_are_refused_with_a_reason() {
    let refuse = |image: image::RgbImage| {
        Photo::new(&image.into())
            .and_then(|photo| ThermalPhoto::read(&photo))
            .unwrap_err()
    };
    let plain = |w, h, colour| image::RgbImage::from_pixel(w, h, image::Rgb(colour));
    assert_eq!(refuse(plain(1280, 960, [90; 3])), PhotoError::NoMarks);
    assert_eq!(
        refuse(plain(1280, 960, [200, 60, 20])),
        PhotoError::ColourPalette
    );
    assert_eq!(
        refuse(plain(1170, 2532, [90; 3])),
        PhotoError::WrongShape {
            width: 1170,
            height: 2532
        }
    );
}

/// Messaging apps often resize photos.
#[test]
fn resized_photos_still_read_correctly() {
    let mut paths = vec![root("tests/photos/room.jpg")];
    paths.extend(Some(root("samples/white-hot-1.jpg")).filter(|path| path.exists()));
    let found = |photo: &ThermalPhoto| {
        [Some(photo.coldest), Some(photo.hottest), photo.centre]
            .map(|mark| mark.map(|m| (m.column, m.row, m.printed)))
    };
    for path in &paths {
        let original = image::open(path).unwrap();
        let expected = found(&open(path));
        std::thread::scope(|scope| {
            for (width, height) in [(800, 600), (1024, 768), (1600, 1200), (2560, 1920)] {
                let original = &original;
                scope.spawn(move || {
                    let filter = image::imageops::FilterType::Triangle;
                    let resized = original.resize_exact(width, height, filter);
                    let read = ThermalPhoto::read(&Photo::new(&resized).unwrap()).unwrap();
                    assert_eq!(found(&read), expected, "{} at {width}", path.display());
                });
            }
        });
    }
}
