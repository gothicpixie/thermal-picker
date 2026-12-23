//! Saves the marked-up photo, and its readings as a table for a spreadsheet.

use std::fmt::Write;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::open_photo::{OpenPhoto, show};
use crate::temperatures::{Limit, Reading, Unit};

/// Writes `picture`, a PNG, and a table with the same name next to it. Returns
/// where the table is.
pub fn export(photo: &OpenPhoto, unit: Unit, picture: &Path) -> io::Result<PathBuf> {
    let table = picture.with_extension("csv");
    // Saving over the photo would lose the original.
    let is_original = |original: &PathBuf| {
        let same = |path: &Path| path.canonicalize().ok();
        original == picture || (same(original).is_some() && same(original) == same(picture))
    };
    if photo.path.as_ref().is_some_and(is_original) {
        return Err(io::Error::other(
            "this is the original photo. Choose another name",
        ));
    }
    // Only the picture's name was chosen, and confirmed if it was taken.
    if table.exists() && !picture.exists() {
        let name = table.file_name().unwrap_or_default().to_string_lossy();
        return Err(io::Error::other(format!(
            "{name} already exists. Choose another name"
        )));
    }
    let marked_up = photo.marked_up(unit);
    marked_up
        .save_with_format(picture, image::ImageFormat::Png)
        .map_err(io::Error::other)?;
    fs::write(&table, readings(photo, unit))?;
    Ok(table)
}

fn readings(photo: &OpenPhoto, unit: Unit) -> String {
    let symbol = unit.symbol();
    // The first character tells Excel that this is UTF-8, so that "°" is right.
    let mut table = String::from("\u{feff}");
    let mut line = |cells: &[String]| {
        let cells: Vec<String> = cells.iter().map(|cell| quote(cell)).collect();
        let _ = write!(table, "{}\r\n", cells.join(","));
    };
    let titles = |titles: &[&str]| titles.iter().map(|t| t.to_string()).collect::<Vec<_>>();

    line(&["Photo".into(), photo.name.clone()]);
    for note in photo.notes(unit) {
        line(&["Note".into(), note]);
    }
    if !photo.spots.is_empty() {
        line(&[]);
        line(&titles(&[
            "Spot",
            &format!("Temperature ({symbol})"),
            "Column",
            "Row",
        ]));
        for spot in &photo.spots {
            let temperatures = photo.temperatures();
            let reading = temperatures.and_then(|t| t.at(spot.column, spot.row, unit));
            line(&[
                spot.number.to_string(),
                cell(reading, unit),
                spot.column.to_string(),
                spot.row.to_string(),
            ]);
        }
    }
    let pairs = photo.selected_pairs();
    if !pairs.is_empty() {
        line(&[]);
        line(&titles(&[
            "Between spots",
            &format!("Change ({symbol})"),
            &format!("Gradient ({symbol} per pixel)"),
            "Distance (pixels)",
        ]));
        for (a, b) in pairs {
            let found = photo.gradient(a, b, unit);
            let least = found.is_some_and(|found| found.at_least);
            let least = if least { "at least " } else { "" };
            let number = |value: Option<f32>, digits: usize| {
                value.map_or_else(String::new, |v| format!("{least}{v:.digits$}"))
            };
            line(&[
                format!("{} to {}", a.number, b.number),
                number(found.map(|f| f.difference), 1),
                number(found.and_then(|f| f.per_pixel()), 3),
                found.map_or_else(String::new, |f| format!("{:.1}", f.distance)),
            ]);
        }
    }
    if !photo.boxes.is_empty() {
        line(&[]);
        line(&titles(&[
            "Box",
            &format!("Highest ({symbol})"),
            &format!("Lowest ({symbol})"),
            &format!("Average ({symbol})"),
            "Left",
            "Top",
            "Width",
            "Height",
        ]));
        for shown in &photo.boxes {
            let area = shown.area;
            let found = photo.temperatures().and_then(|t| t.summary(area, unit));
            line(&[
                shown.name(),
                cell(found.map(|f| f.highest.reading), unit),
                cell(found.map(|f| f.lowest.reading), unit),
                cell(found.map(|f| f.average), unit),
                area.left.to_string(),
                area.top.to_string(),
                (area.right - area.left + 1).to_string(),
                (area.bottom - area.top + 1).to_string(),
            ]);
        }
    }
    table
}

/// A plain number, so that a spreadsheet can calculate with it. A limit such as
/// "≥ 101.0 °F" is not a number and stays text.
fn cell(reading: Option<Reading>, unit: Unit) -> String {
    match reading {
        None => String::new(),
        Some(reading) if reading.limit == Limit::None => format!("{:.1}", reading.temperature),
        Some(reading) => show(reading, unit),
    }
}

fn quote(cell: &str) -> String {
    if cell.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.into()
    }
}
