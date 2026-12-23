//! A temperature for every sensor pixel, and what can be asked about them.

use std::ops::Range;

use serde::{Deserialize, Serialize};

/// In °C. Nothing that these cameras can see is colder or hotter.
pub const POSSIBLE: Range<f32> = -100.0..3000.0;

/// How many pixels a picture has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub columns: usize,
    pub rows: usize,
}

impl Size {
    pub const fn new(columns: usize, rows: usize) -> Self {
        Self { columns, rows }
    }

    pub fn pixels(self) -> usize {
        self.columns * self.rows
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Celsius => "°C",
            Unit::Fahrenheit => "°F",
        }
    }
}

/// Where a photo is pure white or black, the real temperature may lie beyond
/// what its brightness can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    None,
    AtLeast,
    AtMost,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub temperature: f32,
    pub limit: Limit,
}

impl Reading {
    pub fn exactly(temperature: f32) -> Self {
        Self {
            temperature,
            limit: Limit::None,
        }
    }
}

/// A box of sensor pixels. All four sides are included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

    pub fn everything(size: Size) -> Self {
        Self::between((0, 0), (size.columns - 1, size.rows - 1))
    }

    /// Whether a photo of this size has all of it.
    pub fn is_inside(self, size: Size) -> bool {
        self.left <= self.right
            && self.right < size.columns
            && self.top <= self.bottom
            && self.bottom < size.rows
    }

    /// Moved by this many pixels, stopping at the edges of a photo of this size.
    pub fn moved(self, dx: isize, dy: isize, size: Size) -> Self {
        let room = |last: usize, count: usize| (count - 1 - last) as isize;
        let dx = dx.clamp(-(self.left as isize), room(self.right, size.columns));
        let dy = dy.clamp(-(self.top as isize), room(self.bottom, size.rows));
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
    pub reading: Reading,
}

/// What a box holds, leaving out covered pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub highest: Pixel,
    pub lowest: Pixel,
    pub average: Reading,
    /// Pixels under a mark or label.
    pub covered: usize,
}

/// How the temperature changes from one pixel to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gradient {
    /// Positive if the second pixel is warmer.
    pub difference: f32,
    /// The real difference may be larger, never smaller.
    pub at_least: bool,
    /// In sensor pixels.
    pub distance: f32,
}

impl Gradient {
    /// `None` for two spots on the same pixel.
    pub fn per_pixel(self) -> Option<f32> {
        (self.distance > 0.0).then(|| self.difference.abs() / self.distance)
    }
}

#[derive(Clone, Debug)]
pub struct Temperatures {
    size: Size,
    unit: Unit,
    /// Row by row. `None` where a mark or label covers the picture.
    readings: Vec<Option<Reading>>,
    /// Pixels the camera itself marked as coldest and hottest.
    marked: Vec<(usize, usize)>,
}

impl Temperatures {
    pub fn new(
        size: Size,
        unit: Unit,
        readings: Vec<Option<Reading>>,
        marked: Vec<(usize, usize)>,
    ) -> Self {
        assert_eq!(readings.len(), size.pixels());
        Self {
            size,
            unit,
            readings,
            marked,
        }
    }

    /// `None` where a mark or label covers the picture.
    pub fn at(&self, column: usize, row: usize, unit: Unit) -> Option<Reading> {
        let reading = self.readings[row * self.size.columns + column]?;
        let temperature = self.unit.convert(reading.temperature, unit);
        Some(Reading {
            temperature,
            ..reading
        })
    }

    /// `None` if either pixel is covered, or both are beyond the same limit.
    pub fn gradient(
        &self,
        from: (usize, usize),
        to: (usize, usize),
        unit: Unit,
    ) -> Option<Gradient> {
        let (a, b) = (self.at(from.0, from.1, unit)?, self.at(to.0, to.1, unit)?);
        let limited = a.limit != Limit::None || b.limit != Limit::None;
        if limited && a.limit == b.limit && from != to {
            return None;
        }
        let across = to.0.abs_diff(from.0) as f32;
        let down = to.1.abs_diff(from.1) as f32;
        Some(Gradient {
            difference: b.temperature - a.temperature,
            at_least: limited && from != to,
            distance: across.hypot(down),
        })
    }

    /// `None` if everything in the box is covered.
    pub fn summary(&self, selection: Selection, unit: Unit) -> Option<Summary> {
        let pixel = |(column, row): (usize, usize)| {
            Some(Pixel {
                column,
                row,
                reading: self.at(column, row, unit)?,
            })
        };
        // Marked pixels go first so that they win against equal ones.
        let marked = self.marked.iter().copied();
        let marked = marked.filter(|&(column, row)| selection.contains(column, row));
        let first = marked.clone().chain(selection.pixels()).find_map(pixel)?;
        let (mut highest, mut lowest) = (first, first);
        for found in marked.chain(selection.pixels()).filter_map(pixel) {
            if found.reading.temperature > highest.reading.temperature {
                highest = found;
            }
            if found.reading.temperature < lowest.reading.temperature {
                lowest = found;
            }
        }

        let (mut sum, mut count, mut covered) = (0.0f64, 0, 0);
        let (mut at_least, mut at_most) = (false, false);
        for (column, row) in selection.pixels() {
            let Some(reading) = self.at(column, row, unit) else {
                covered += 1;
                continue;
            };
            sum += f64::from(reading.temperature);
            count += 1;
            at_least |= reading.limit == Limit::AtLeast;
            at_most |= reading.limit == Limit::AtMost;
        }
        let average = Reading {
            temperature: (sum / f64::from(count)) as f32,
            limit: match (at_least, at_most) {
                (true, false) => Limit::AtLeast,
                (false, true) => Limit::AtMost,
                _ => Limit::None,
            },
        };
        Some(Summary {
            highest,
            lowest,
            average,
            covered,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const CELSIUS: Unit = Unit::Celsius;
    /// Not the size of the camera the app was first made for.
    const COLUMNS: usize = 160;
    const ROWS: usize = 120;
    const SIZE: Size = Size::new(COLUMNS, ROWS);

    fn grid(readings: impl Fn(usize) -> Option<Reading>) -> Temperatures {
        let readings = (0..SIZE.pixels()).map(readings).collect();
        Temperatures::new(SIZE, Unit::Celsius, readings, Vec::new())
    }

    proptest! {
        /// However far it is dragged, a box keeps its size and stays inside.
        #[test]
        fn moved_boxes_keep_their_size(
            a in (0..COLUMNS, 0..ROWS), b in (0..COLUMNS, 0..ROWS),
            dx in -400isize..400, dy in -400isize..400,
        ) {
            let before = Selection::between(a, b);
            let after = before.moved(dx, dy, SIZE);
            prop_assert!(after.is_inside(SIZE));
            prop_assert_eq!(after.right - after.left, before.right - before.left);
            prop_assert_eq!(after.bottom - after.top, before.bottom - before.top);
            prop_assert!(before.contains(a.0, a.1) && before.contains(b.0, b.1));
        }

        /// Compared with working it out the slow, obvious way.
        #[test]
        fn a_summary_matches_its_pixels(
            a in (0..COLUMNS, 0..ROWS), b in (0..COLUMNS, 0..ROWS), seed in 1usize..10_000,
        ) {
            let value = |i: usize| (i.wrapping_mul(seed * 2 + 1) >> 3) % 7919;
            let temperatures = grid(|i| {
                (value(i) % 5 != 0).then(|| Reading::exactly(value(i) as f32 / 40.0 - 20.0))
            });
            let selection = Selection::between(a, b);
            let mut inside: Vec<f32> = selection
                .pixels()
                .filter_map(|(x, y)| temperatures.at(x, y, CELSIUS).map(|r| r.temperature))
                .collect();
            let Some(found) = temperatures.summary(selection, CELSIUS) else {
                prop_assert!(inside.is_empty());
                return Ok(());
            };
            inside.sort_by(f32::total_cmp);
            let mean = inside.iter().map(|&t| f64::from(t)).sum::<f64>() / inside.len() as f64;
            prop_assert_eq!(found.lowest.reading.temperature, inside[0]);
            prop_assert_eq!(found.highest.reading.temperature, inside[inside.len() - 1]);
            prop_assert!((f64::from(found.average.temperature) - mean).abs() < 0.001);
            prop_assert_eq!(found.covered + inside.len(), selection.pixels().count());
            for pixel in [found.highest, found.lowest] {
                prop_assert!(selection.contains(pixel.column, pixel.row));
                let reading = temperatures.at(pixel.column, pixel.row, CELSIUS);
                prop_assert_eq!(reading, Some(pixel.reading));
            }
        }

        #[test]
        fn units_round_trip(t in -50.0f32..600.0) {
            let f = Unit::Celsius.convert(t, Unit::Fahrenheit);
            prop_assert!((Unit::Fahrenheit.convert(f, Unit::Celsius) - t).abs() < 0.01);
        }
    }

    #[test]
    fn limits_carry_over_to_averages_and_gradients() {
        let temperatures = grid(|i| match i {
            0 => Some(Reading {
                temperature: 90.0,
                limit: Limit::AtLeast,
            }),
            1 => Some(Reading {
                temperature: 90.0,
                limit: Limit::AtLeast,
            }),
            2 => None,
            _ => Some(Reading::exactly(20.0)),
        });
        let row = |right| Selection {
            left: 0,
            top: 0,
            right,
            bottom: 0,
        };
        assert_eq!(
            temperatures.summary(row(9), CELSIUS).unwrap().average.limit,
            Limit::AtLeast
        );
        let gradient = temperatures.gradient((0, 0), (10, 0), CELSIUS).unwrap();
        assert!(gradient.at_least && gradient.difference == -70.0);
        assert!(
            !temperatures
                .gradient((10, 0), (20, 0), CELSIUS)
                .unwrap()
                .at_least
        );
        assert_eq!(temperatures.gradient((0, 0), (1, 0), CELSIUS), None); // Could be anything.
        assert_eq!(temperatures.gradient((2, 0), (10, 0), CELSIUS), None);
    }
}
