//! Turns a photo into a temperature for every sensor pixel.
//!
//! In a white hot photo, brightness rises evenly with temperature. The coldest
//! and hottest marks each give a brightness and its printed temperature, which
//! fixes the scale. The centre mark is not used for that, so comparing its
//! printed temperature with the scale's answer shows how well it worked.

use crate::label::{self, Area};
use crate::marks::{self, Kind, Mark};
use crate::photo::{CELL, COLUMNS, HEIGHT, Photo, PhotoError, ROWS, WIDTH, colourfulness};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Celsius,
    Fahrenheit,
}

impl Unit {
    pub fn convert(self, value: f32, to: Unit) -> f32 {
        match (self, to) {
            (Unit::Celsius, Unit::Fahrenheit) => value * 1.8 + 32.0,
            (Unit::Fahrenheit, Unit::Celsius) => (value - 32.0) / 1.8,
            _ => value,
        }
    }

    /// For a difference between two temperatures, which has no zero offset.
    pub fn convert_difference(self, difference: f32, to: Unit) -> f32 {
        self.convert(difference, to) - self.convert(0.0, to)
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Celsius => "°C",
            Unit::Fahrenheit => "°F",
        }
    }
}

/// A marked pixel, with the temperature printed next to it if it was readable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub column: usize,
    pub row: usize,
    pub brightness: f32,
    pub printed: Option<f32>,
}

#[derive(Debug)]
pub struct ThermalPhoto {
    pub coldest: Anchor,
    pub hottest: Anchor,
    pub centre: Option<Anchor>,
    /// Unit of the printed temperatures.
    pub unit: Unit,
    /// Row by row. `None` where a mark or label covers the picture.
    brightness: Vec<Option<f32>>,
}

impl ThermalPhoto {
    pub fn read(photo: &Photo) -> Result<Self, PhotoError> {
        let find = |kind| marks::find(photo, kind).ok_or(PhotoError::NoMarks);
        let (cold, hot) = (find(Kind::Coldest)?, find(Kind::Hottest)?);
        let centre = marks::centre(hot.half_height);

        let mut covered = coloured_ink(photo);
        let cold_text = label::locate(photo, &cold);
        let hot_text = label::locate(photo, &hot);
        let read = |mark: &Mark, text: Option<(Area, label::TextSize)>| {
            text.map(|(area, size)| label::read(photo, mark, area, size))
        };
        let cold_read = read(&cold, cold_text);
        let hot_read = read(&hot, hot_text);
        let cold_label = cold_read.and_then(|(label, _)| label);
        let hot_label = hot_read.and_then(|(label, _)| label);

        // White can also be the picture itself, so cover no more than needed.
        let centre_lines: Vec<_> = if centre.is_visible(photo) {
            centre.points().collect()
        } else {
            centre.drawn(photo).collect()
        };
        for (x, y) in centre_lines {
            cover(&mut covered, x, y, 3);
        }
        let mut centre_label = None;
        if let Some((_, size)) = hot_read.or(cold_read) {
            let (area, label) = label::read_centre(photo, &centre, size);
            if label.is_some() || centre.is_visible(photo) {
                cover_white_text(photo, &mut covered, area);
            }
            centre_label = label;
        }

        let anchor = |mark: &Mark, label: Option<label::Label>| Anchor {
            column: mark.column,
            row: mark.row,
            brightness: brightness_near(photo, &covered, mark),
            printed: label.map(|l| l.value),
        };
        let coldest = anchor(&cold, cold_label);
        let hottest = anchor(&hot, hot_label);
        if (coldest.brightness - hottest.brightness).abs() < 10.0 {
            return Err(PhotoError::NoContrast);
        }
        let unit = [cold_label, hot_label]
            .into_iter()
            .flatten()
            .find_map(|label| label.unit);
        Ok(Self {
            coldest,
            hottest,
            centre: (centre_label.is_some() || centre.is_visible(photo))
                .then(|| anchor(&centre, centre_label)),
            unit: unit.unwrap_or(Unit::Fahrenheit),
            brightness: average_cells(photo, &covered),
        })
    }

    /// `None` where a mark or label covers the picture.
    pub fn brightness(&self, column: usize, row: usize) -> Option<f32> {
        self.brightness[row * COLUMNS + column]
    }

    /// Fixes the scale. `None` unless `hot` is above `cold`.
    pub fn scale(&self, cold: f32, hot: f32) -> Option<Scale> {
        (hot > cold).then_some(Scale {
            cold,
            hot,
            from: self.coldest.brightness,
            to: self.hottest.brightness,
        })
    }

    /// Temperatures of the whole photo, given the ones printed on it. `None`
    /// unless `hottest` is above `coldest`.
    pub fn temperatures(
        &self,
        coldest: f32,
        hottest: f32,
        centre: Option<f32>,
    ) -> Option<Temperatures<'_>> {
        let marked = |anchor: Anchor, temperature: f32| Pixel {
            column: anchor.column,
            row: anchor.row,
            temperature,
        };
        // A centre outside the range must have been misread or mistyped.
        let centre = centre.filter(|t| (coldest..=hottest).contains(t));
        let marked_centre = self.centre.zip(centre).map(|(a, t)| marked(a, t));
        let mut marks = vec![marked(self.coldest, coldest), marked(self.hottest, hottest)];
        marks.extend(marked_centre);
        Some(Temperatures {
            photo: self,
            scale: self.scale(coldest, hottest)?,
            marks,
        })
    }
}

/// A box of sensor pixels. All four sides are included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
}

impl Selection {
    /// The box with these two pixels in opposite corners.
    pub fn between(a: (usize, usize), b: (usize, usize)) -> Self {
        Self {
            left: a.0.min(b.0),
            top: a.1.min(b.1),
            right: a.0.max(b.0),
            bottom: a.1.max(b.1),
        }
    }

    /// Moved by this many pixels, stopping at the photo's edges.
    pub fn moved(self, dx: isize, dy: isize) -> Self {
        let dx = dx.clamp(-(self.left as isize), (COLUMNS - 1 - self.right) as isize);
        let dy = dy.clamp(-(self.top as isize), (ROWS - 1 - self.bottom) as isize);
        Self {
            left: self.left.strict_add_signed(dx),
            top: self.top.strict_add_signed(dy),
            right: self.right.strict_add_signed(dx),
            bottom: self.bottom.strict_add_signed(dy),
        }
    }

    pub fn contains(&self, column: usize, row: usize) -> bool {
        (self.left..=self.right).contains(&column) && (self.top..=self.bottom).contains(&row)
    }

    pub fn pixels(self) -> impl Iterator<Item = (usize, usize)> {
        (self.top..=self.bottom).flat_map(move |y| (self.left..=self.right).map(move |x| (x, y)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pixel {
    pub column: usize,
    pub row: usize,
    pub temperature: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extremes {
    pub highest: Pixel,
    pub lowest: Pixel,
}

/// How the temperature changes from one pixel to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gradient {
    /// Positive if the second pixel is warmer.
    pub difference: f32,
    /// In sensor pixels.
    pub distance: f32,
}

impl Gradient {
    /// `None` for two spots on the same pixel.
    pub fn per_pixel(self) -> Option<f32> {
        (self.distance > 0.0).then(|| self.difference.abs() / self.distance)
    }
}

pub struct Temperatures<'a> {
    photo: &'a ThermalPhoto,
    scale: Scale,
    /// The marked pixels. They are covered, but their temperature is printed.
    marks: Vec<Pixel>,
}

impl Temperatures<'_> {
    /// `None` where a mark or label covers the picture.
    pub fn at(&self, column: usize, row: usize) -> Option<f32> {
        let marked = |mark: &&Pixel| (mark.column, mark.row) == (column, row);
        let estimate = || {
            let brightness = self.photo.brightness(column, row)?;
            Some(self.scale.temperature(brightness))
        };
        let printed = self.marks.iter().find(marked).map(|mark| mark.temperature);
        printed.or_else(estimate)
    }

    /// `None` if either pixel is covered.
    pub fn gradient(&self, from: (usize, usize), to: (usize, usize)) -> Option<Gradient> {
        let across = to.0.abs_diff(from.0) as f32;
        let down = to.1.abs_diff(from.1) as f32;
        Some(Gradient {
            difference: self.at(to.0, to.1)? - self.at(from.0, from.1)?,
            distance: across.hypot(down),
        })
    }

    /// `None` if everything in the box is covered.
    pub fn extremes(&self, selection: Selection) -> Option<Extremes> {
        let marks = self.marks.iter().copied();
        let marks = marks.filter(|mark| selection.contains(mark.column, mark.row));
        let pixels = selection.pixels().filter_map(|(column, row)| {
            let temperature = self.at(column, row)?;
            Some(Pixel {
                column,
                row,
                temperature,
            })
        });
        // Marks go first so that they win against equally hot or cold pixels.
        marks.chain(pixels).fold(None, |found, pixel| {
            let Some(Extremes { highest, lowest }) = found else {
                return Some(Extremes {
                    highest: pixel,
                    lowest: pixel,
                });
            };
            let higher = pixel.temperature > highest.temperature;
            let lower = pixel.temperature < lowest.temperature;
            Some(Extremes {
                highest: if higher { pixel } else { highest },
                lowest: if lower { pixel } else { lowest },
            })
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Scale {
    cold: f32,
    hot: f32,
    from: f32,
    to: f32,
}

impl Scale {
    /// The camera found nothing colder or hotter than its two marks, so the
    /// answer never leaves that range.
    pub fn temperature(&self, brightness: f32) -> f32 {
        let along = (brightness - self.from) / (self.to - self.from);
        self.cold + (self.hot - self.cold) * along.clamp(0.0, 1.0)
    }
}

fn cover(covered: &mut [bool], x: i32, y: i32, reach: i32) {
    for y in (y - reach).max(0)..=(y + reach).min(HEIGHT as i32 - 1) {
        for x in (x - reach).max(0)..=(x + reach).min(WIDTH as i32 - 1) {
            covered[y as usize * WIDTH + x as usize] = true;
        }
    }
}

/// Everything coloured was drawn on by the app: the picture itself is grey.
fn coloured_ink(photo: &Photo) -> Vec<bool> {
    let mut covered = vec![false; WIDTH * HEIGHT];
    for (i, &pixel) in photo.pixels().iter().enumerate() {
        if colourfulness(pixel) > 40 {
            cover(&mut covered, (i % WIDTH) as i32, (i / WIDTH) as i32, 2);
        }
    }
    covered
}

fn cover_white_text(photo: &Photo, covered: &mut [bool], area: Area) {
    for y in area.top..=area.bottom {
        for x in area.left..=area.right {
            if photo.brightness(x, y).is_some_and(|b| b > 238.0) {
                cover(covered, x, y, 2);
            }
        }
    }
}

/// The cross hides the marked pixel itself, so look between its arms.
fn brightness_near(photo: &Photo, covered: &[bool], mark: &Mark) -> f32 {
    let average = |reach: i32| {
        let (mut sum, mut count) = (0.0, 0);
        for y in mark.y - reach..=mark.y + reach {
            for x in mark.x - reach..=mark.x + reach {
                if let Some(brightness) = photo.brightness(x, y)
                    && !covered[y as usize * WIDTH + x as usize]
                {
                    sum += brightness;
                    count += 1;
                }
            }
        }
        (count >= 12).then(|| sum / count as f32)
    };
    (6..30).find_map(average).unwrap_or_default()
}

fn average_cells(photo: &Photo, covered: &[bool]) -> Vec<Option<f32>> {
    let mut cells = Vec::with_capacity(COLUMNS * ROWS);
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let (mut sum, mut count) = (0.0, 0);
            for y in row * CELL..(row + 1) * CELL {
                for x in column * CELL..(column + 1) * CELL {
                    if !covered[y * WIDTH + x] {
                        sum += photo.brightness(x as i32, y as i32).unwrap_or_default();
                        count += 1;
                    }
                }
            }
            cells.push((count >= 6).then(|| sum / count as f32));
        }
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// White hot or black hot, a reading always lies between the two
        /// printed temperatures and moves one way as brightness does.
        #[test]
        fn scale_stays_in_range_and_keeps_order(
            cold in -40.0f32..500.0, span in 0.1f32..500.0,
            from in 0.0f32..=255.0, to in 0.0f32..=255.0,
            a in 0.0f32..=255.0, b in 0.0f32..=255.0,
        ) {
            prop_assume!((from - to).abs() >= 10.0);
            let scale = Scale { cold, hot: cold + span, from, to };
            let (ta, tb) = (scale.temperature(a), scale.temperature(b));
            prop_assert!((cold - 0.01..=cold + span + 0.01).contains(&ta));
            let brighter_is_hotter = from < to;
            let in_order = if (a <= b) == brighter_is_hotter { ta <= tb } else { ta >= tb };
            prop_assert!(a == b || in_order);
            prop_assert!((scale.temperature(from) - cold).abs() < 0.01);
            prop_assert!((scale.temperature(to) - (cold + span)).abs() < 0.01);
        }

        /// However far it is dragged, a box keeps its size and stays inside.
        #[test]
        fn moved_boxes_keep_their_size(
            a in (0..COLUMNS, 0..ROWS), b in (0..COLUMNS, 0..ROWS),
            dx in -400isize..400, dy in -400isize..400,
        ) {
            let before = Selection::between(a, b);
            let after = before.moved(dx, dy);
            prop_assert!(after.right < COLUMNS && after.bottom < ROWS);
            prop_assert_eq!(after.right - after.left, before.right - before.left);
            prop_assert_eq!(after.bottom - after.top, before.bottom - before.top);
            prop_assert!(before.contains(a.0, a.1) && before.contains(b.0, b.1));
        }

        #[test]
        fn units_round_trip(t in -50.0f32..600.0) {
            let f = Unit::Celsius.convert(t, Unit::Fahrenheit);
            prop_assert!((Unit::Fahrenheit.convert(f, Unit::Celsius) - t).abs() < 0.01);
        }

        #[test]
        fn differences_convert_like_the_temperatures_they_come_from(
            a in -50.0f32..600.0, b in -50.0f32..600.0,
        ) {
            let (from, to) = (Unit::Celsius, Unit::Fahrenheit);
            let converted = from.convert(b, to) - from.convert(a, to);
            prop_assert!((from.convert_difference(b - a, to) - converted).abs() < 0.01);
        }
    }
}
