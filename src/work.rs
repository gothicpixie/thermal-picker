//! What someone added to a photo, kept so that it is there the next time.
//!
//! The photo itself is never changed. Each photo has a small file in the app's
//! own folder, named after what the photo looks like. It is found again even if
//! the photo was renamed, moved or pasted.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::brightness::Range;
use crate::known::Known;
use crate::temperatures::{Selection, Size, Unit};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub number: usize,
    pub column: usize,
    pub row: usize,
}

/// A box searched for its highest and lowest temperature.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NamedBox {
    pub id: usize,
    pub area: Selection,
}

impl NamedBox {
    /// A to Z, then A2 to Z2 and so on.
    pub fn name(self) -> String {
        let letter = char::from(b'A' + (self.id % 26) as u8);
        match self.id / 26 {
            0 => letter.into(),
            round => format!("{letter}{}", round + 1),
        }
    }
}

/// The temperatures printed on a photo, as text that can be corrected.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Printed {
    pub coldest: String,
    pub centre: String,
    pub hottest: String,
    pub unit: Unit,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Work {
    /// Only if it was corrected.
    pub printed: Option<Printed>,
    pub spots: Vec<Spot>,
    pub boxes: Vec<NamedBox>,
    /// Version 0.5.0 did not have these.
    #[serde(default)]
    pub known: Vec<Known>,
    /// Which temperatures are black and white in the picture, unless that is
    /// automatic. Version 0.6.0 did not have it.
    #[serde(default)]
    pub brightness: Option<Range>,
}

pub struct Store {
    folder: PathBuf,
}

impl Store {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    fn file(&self, photo: &str) -> PathBuf {
        self.folder.join(format!("{photo}.json"))
    }

    /// Nothing if there is no file for this photo, or it is damaged. `size` is
    /// the photo's.
    pub fn load(&self, photo: &str, size: Size) -> Work {
        let text = fs::read(self.file(photo)).unwrap_or_default();
        let mut work: Work = serde_json::from_slice(&text).unwrap_or_default();
        let is_inside = |column, row| column < size.columns && row < size.rows;
        work.spots.retain(|spot| is_inside(spot.column, spot.row));
        work.known.retain(|k| is_inside(k.column, k.row));
        work.boxes.retain(|shown| shown.area.is_inside(size));
        let range = work.brightness;
        work.brightness = range.and_then(|range| Range::new(range.black, range.white));
        work
    }

    pub fn save(&self, photo: &str, work: &Work) -> io::Result<()> {
        let file = self.file(photo);
        if *work == Work::default() {
            return match fs::remove_file(file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        write(&file, &serde_json::to_vec_pretty(work)?)
    }
}

/// Writes a file in one of the app's own folders. Never leaves half of it behind.
pub fn write(file: &Path, text: &[u8]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let unfinished = file.with_extension("new");
    fs::write(&unfinished, text)?;
    fs::rename(unfinished, file)
}

/// Names a photo after its pixels (64-bit FNV-1a).
pub fn name_for(pixels: &[u8]) -> String {
    let add = |hash: u64, byte: &u8| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    format!("{:016x}", pixels.iter().fold(0xcbf2_9ce4_8422_2325, add))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size::new(256, 192);

    #[test]
    fn work_is_kept_until_it_is_all_removed() {
        let folder = std::env::temp_dir().join(format!("thermal-work-{}", std::process::id()));
        let store = Store::new(folder.clone());
        assert_eq!(store.load("a", SIZE), Work::default());
        store.save("a", &Work::default()).unwrap(); // Nothing to remove yet.
        assert!(!folder.exists());

        let work = Work {
            printed: None,
            spots: vec![Spot {
                number: 3,
                column: 255,
                row: 191,
            }],
            boxes: vec![NamedBox {
                id: 27,
                area: Selection::between((9, 8), (2, 1)),
            }],
            known: vec![Known {
                column: 255,
                row: 3,
                temperature: 98.6,
                unit: Unit::Fahrenheit,
            }],
            brightness: Range::new(-3.5, 21.25),
        };
        store.save("a", &work).unwrap();
        assert_eq!(store.load("a", SIZE), work);
        assert_eq!(store.load("b", SIZE), Work::default());
        assert_eq!(work.boxes[0].name(), "B2");

        // Places outside the photo would crash the app.
        let text = fs::read_to_string(folder.join("a.json")).unwrap();
        fs::write(
            folder.join("c.json"),
            text.replace("255", "256")
                .replace("9", "900")
                .replace("21.25", "-4"),
        )
        .unwrap();
        assert_eq!(store.load("c", SIZE), Work::default());
        fs::write(folder.join("d.json"), "{").unwrap();
        assert_eq!(store.load("d", SIZE), Work::default());

        store.save("a", &Work::default()).unwrap();
        assert!(!folder.join("a.json").exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn work_from_version_0_5_still_loads() {
        let text = r#"{ "printed": null, "boxes": [],
            "spots": [{ "number": 1, "column": 2, "row": 3 }] }"#;
        let work: Work = serde_json::from_str(text).unwrap();
        assert!(work.spots.len() == 1 && work.known.is_empty());
        assert_eq!(work.brightness, None);
    }

    #[test]
    fn names_never_change() {
        // Otherwise earlier work would no longer be found.
        assert_eq!(name_for(b""), "cbf29ce484222325");
        assert_eq!(name_for(b"foobar"), "85944171f73967e8");
    }
}
