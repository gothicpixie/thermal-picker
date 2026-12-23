//! Reads whole photos and compares every answer with the truth.

use std::path::{Path, PathBuf};
use std::time::Instant;

use thermal_picker::photo::{Photo, PhotoError};
use thermal_picker::temperatures::{Limit, Reading, Selection, Unit};
use thermal_picker::thermal::{End, ThermalPhoto, Trust};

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
        let (found, trust) = read
            .temperatures(unit, cold, hot, Some(number("centre")))
            .unwrap();
        let as_expected = match name {
            // The centre is almost as cold as the coldest spot, so it cannot
            // fix the scale either. The app must say so.
            "hotter_than_white_cold_centre" => {
                assert_eq!(trust, Trust::Clipped(End::Hottest));
                continue;
            }
            "hotter_than_white" => trust == Trust::CentreSetsScale(End::Hottest),
            _ => matches!(trust, Trust::Centre { .. }),
        };
        if !as_expected {
            wrong.push(format!("{name}: unexpected {trust:?}"));
        }

        // How far off, as a share of the photo's range. A limit is only wrong
        // if the truth lies on the other side of it.
        let off = |got: Reading, truth: &serde_json::Value| {
            let above = got.temperature - truth.as_f64().unwrap() as f32;
            let off = match got.limit {
                Limit::None => above.abs(),
                Limit::AtLeast => above.max(0.0),
                Limit::AtMost => (-above).max(0.0),
            };
            off / (hot - cold)
        };
        let (mut worst, mut covered) = (0.0f32, 0);
        for probe in photo["probes"].as_array().unwrap() {
            let at = |i: usize| probe[i].as_u64().unwrap() as usize;
            match found.at(at(0), at(1), unit) {
                Some(reading) => worst = worst.max(off(reading, &probe[2])),
                None => covered += 1,
            }
        }
        let (mut worst_box, mut worst_average) = (0.0f32, 0.0f32);
        for (i, truth) in photo["boxes"].as_array().unwrap().iter().enumerate() {
            let side = |i: usize| truth[i].as_u64().unwrap() as usize;
            let selection = Selection::between((side(0), side(1)), (side(2), side(3)));
            let summary = found.summary(selection, unit).unwrap();
            let extremes = [(summary.lowest, 4), (summary.highest, 5)];
            for (pixel, i) in extremes {
                worst_box = worst_box.max(off(pixel.reading, &truth[i]));
            }
            // Covered pixels are left out, which can shift the average a bit.
            worst_average = worst_average.max(off(summary.average, &truth[6]));
            if i == 0 {
                // The whole photo: exactly what the app marked and printed.
                let anchors = [(read.coldest, cold), (read.hottest, hot)];
                for ((pixel, _), (anchor, printed)) in extremes.into_iter().zip(anchors) {
                    assert_eq!((pixel.column, pixel.row), (anchor.column, anchor.row));
                    assert_eq!(pixel.reading, Reading::exactly(printed));
                }
            }
        }
        println!(
            "{name}: off by {:.1}% of the range, {:.1}% for highest and lowest in a box, {:.1}% \
             for averages; {covered} covered, {time:.0?}",
            worst * 100.0,
            worst_box * 100.0,
            worst_average * 100.0
        );
        if worst > 0.02 || worst_box > 0.03 || worst_average > 0.02 || covered > 3 {
            wrong.push(format!(
                "{name}: off by {worst}, {worst_box} and {worst_average}, {covered} covered"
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
    let (_, trust) = read
        .temperatures(Unit::Fahrenheit, 68.5, 89.7, Some(85.1))
        .unwrap();
    let Trust::Centre { estimate, .. } = trust else {
        panic!("{trust:?}");
    };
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
