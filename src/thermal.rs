//! Turns a photo from the phone app into a temperature for every sensor pixel.
//!
//! In a white hot photo, brightness rises evenly with temperature. The coldest
//! and hottest marks each give a brightness and its printed temperature, which
//! fixes the scale. Comparing the centre mark with it shows how well it worked.
//!
//! A small, very hot object breaks this: the camera shows it as pure white, no
//! matter how much hotter it is. The centre mark then has to fix the scale.

use crate::label::{self, Area};
use crate::marks::{self, Kind, Mark};
use crate::photo::{CELL, COLUMNS, HEIGHT, Photo, PhotoError, ROWS, SIZE, WIDTH, colourfulness};
use crate::temperatures::{Limit, Reading, Temperatures, Unit};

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

    /// Works out every pixel from the temperatures printed on the photo.
    /// `None` unless `hottest` is above `coldest`.
    pub fn temperatures(
        &self,
        unit: Unit,
        coldest: f32,
        hottest: f32,
        centre: Option<f32>,
    ) -> Option<(Temperatures, Trust)> {
        if hottest <= coldest {
            return None;
        }
        let cold = (self.coldest.brightness, coldest);
        let hot = (self.hottest.brightness, hottest);
        // A centre outside the range must have been misread or mistyped.
        let centre = self.centre.zip(centre);
        let centre = centre.filter(|(_, t)| (coldest..=hottest).contains(t));
        let middle = centre.map(|(anchor, t)| (anchor.brightness, t));

        let whole = Line::through(cold, hot);
        let (line, trust) = self.choose_line(whole, cold, hot, middle);
        let clipped = match trust {
            Trust::CentreSetsScale(end) => Some(end),
            _ => None,
        };
        let reading = |brightness: f32| {
            let limit = match clipped {
                Some(End::Hottest) if self.is_clipped(End::Hottest, brightness) => Limit::AtLeast,
                Some(End::Coldest) if self.is_clipped(End::Coldest, brightness) => Limit::AtMost,
                _ => Limit::None,
            };
            // The camera found nothing colder or hotter than its two marks.
            let temperature = line.temperature(brightness).clamp(coldest, hottest);
            Reading { temperature, limit }
        };
        let mut readings: Vec<_> = self.brightness.iter().map(|b| b.map(reading)).collect();
        // The marked pixels are covered, but their temperature is printed.
        let mut print = |anchor: Anchor, temperature: f32| {
            readings[anchor.row * COLUMNS + anchor.column] = Some(Reading::exactly(temperature));
            (anchor.column, anchor.row)
        };
        if let Some((anchor, temperature)) = centre {
            print(anchor, temperature);
        }
        let marked = vec![print(self.coldest, coldest), print(self.hottest, hottest)];
        Some((Temperatures::new(SIZE, unit, readings, marked), trust))
    }

    fn choose_line(
        &self,
        whole: Line,
        cold: Point,
        hot: Point,
        centre: Option<Point>,
    ) -> (Line, Trust) {
        for (end, clipped, other) in [(End::Hottest, hot, cold), (End::Coldest, cold, hot)] {
            if !self.end_is_clipped(end) {
                continue;
            }
            let Some(centre) = centre else {
                return (whole, Trust::Clipped(end));
            };
            // The dark end is always a little squashed. That only matters if
            // it shows at the centre.
            let off = (whole.temperature(centre.0) - centre.1).abs();
            if end == End::Coldest && off < SQUASHED * (hot.1 - cold.1) {
                continue;
            }
            if (centre.0 - other.0).abs() < FAR_ENOUGH {
                return (whole, Trust::Clipped(end));
            }
            let line = Line::through(other, centre);
            // Only a temperature the picture has no brightness for is clipped.
            if self.is_clipped(end, line.brightness(clipped.1)) {
                return (line, Trust::CentreSetsScale(end));
            }
        }
        let trust = centre.map_or(Trust::NoCentre, |(brightness, printed)| Trust::Centre {
            printed,
            estimate: whole.temperature(brightness),
        });
        (whole, trust)
    }

    pub fn is_black_hot(&self) -> bool {
        self.hottest.brightness < self.coldest.brightness
    }

    /// Whether this brightness is as far as the picture goes at this end.
    fn is_clipped(&self, end: End, brightness: f32) -> bool {
        if (end == End::Hottest) == self.is_black_hot() {
            brightness <= BLACK
        } else {
            brightness >= WHITE
        }
    }

    /// Looks around the mark, which covers the middle of the hot or cold spot.
    fn end_is_clipped(&self, end: End) -> bool {
        let anchor = match end {
            End::Hottest => self.hottest,
            End::Coldest => self.coldest,
        };
        if self.is_clipped(end, anchor.brightness) {
            return true;
        }
        let near = |middle: usize, size: usize| {
            middle.saturating_sub(AROUND)..=(middle + AROUND).min(size - 1)
        };
        let columns = near(anchor.column, COLUMNS);
        near(anchor.row, ROWS)
            .flat_map(|row| columns.clone().map(move |column| row * COLUMNS + column))
            .filter_map(|i| self.brightness[i])
            .any(|brightness| self.is_clipped(end, brightness))
    }
}

/// Brightness from which a pixel counts as pure white or black.
const WHITE: f32 = 250.0;
const BLACK: f32 = 4.0;
/// How far around a mark, in sensor pixels, to look for pure white or black.
const AROUND: usize = 4;
/// Two marks closer in brightness than this cannot fix a scale.
const FAR_ENOUGH: f32 = 60.0;
/// Error at the centre, as a share of the range, that a squashed end explains.
const SQUASHED: f32 = 0.04;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Coldest,
    Hottest,
}

/// How far the readings can be trusted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trust {
    /// The coldest and hottest marks fixed the scale. This is what it gives
    /// for the centre, to compare with what is printed there.
    Centre { printed: f32, estimate: f32 },
    /// This end is pure white or black, so the centre fixed the scale and
    /// nothing is left to check it with.
    CentreSetsScale(End),
    /// This end is pure white or black, and the centre cannot stand in.
    Clipped(End),
    /// There is no centre temperature to check with.
    NoCentre,
}

/// Brightness and temperature.
type Point = (f32, f32);

#[derive(Clone, Copy, Debug)]
struct Line {
    from: Point,
    /// Degrees per step of brightness.
    slope: f32,
}

impl Line {
    fn through(a: Point, b: Point) -> Self {
        Self {
            from: a,
            slope: (b.1 - a.1) / (b.0 - a.0),
        }
    }

    fn temperature(self, brightness: f32) -> f32 {
        self.from.1 + self.slope * (brightness - self.from.0)
    }

    fn brightness(self, temperature: f32) -> f32 {
        self.from.0 + (temperature - self.from.1) / self.slope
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

    /// A photo whose brightness climbs from left to right.
    fn ramp(from: f32, to: f32) -> ThermalPhoto {
        let level = |i: usize| (i % COLUMNS) as f32 / (COLUMNS - 1) as f32;
        let anchor = |column: usize| Anchor {
            column,
            row: 96,
            brightness: from + (to - from) * level(column),
            printed: None,
        };
        ThermalPhoto {
            coldest: anchor(0),
            hottest: anchor(COLUMNS - 1),
            centre: None,
            unit: Unit::Celsius,
            brightness: (0..COLUMNS * ROWS)
                .map(|i| Some(from + (to - from) * level(i)))
                .collect(),
        }
    }

    proptest! {
        /// White hot or black hot, a reading always lies between the two
        /// printed temperatures and climbs from the cold mark to the hot one.
        #[test]
        fn readings_stay_in_range_and_in_order(
            cold in -40.0f32..500.0, span in 0.5f32..500.0,
            from in 0.0f32..=255.0, to in 0.0f32..=255.0,
        ) {
            prop_assume!((from - to).abs() >= 10.0);
            let (found, _) = ramp(from, to).temperatures(Unit::Celsius, cold, cold + span, None).unwrap();
            let row: Vec<f32> = (0..COLUMNS).map(|x| found.at(x, 5, Unit::Celsius).unwrap().temperature).collect();
            prop_assert!(row.iter().all(|t| (cold..=cold + span).contains(t)));
            prop_assert!(row.windows(2).all(|pair| pair[1] >= pair[0]));
            let close = |a: f32, b: f32| (a - b).abs() < 0.01 + span * 0.001;
            prop_assert!(close(row[0], cold) && close(row[COLUMNS - 1], cold + span));
        }
    }
}
