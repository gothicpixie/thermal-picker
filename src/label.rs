//! Reads the temperature printed next to a mark, such as `68.5℉`.
//!
//! The app always prints one decimal in the phone's own font, so this only has
//! to tell twelve known shapes apart in known places. Each character cell is
//! compared with a picture of every character it could be.

use crate::marks::{HALF_WIDTH, Kind, Mark};
use crate::photo::{HEIGHT, Photo, WIDTH};
use crate::temperatures::Unit;

const CELL_W: usize = 20;
const CELL_H: usize = 40;
const CELL_SIZE: usize = CELL_W * CELL_H;
/// "0123456789.-", made by tools/make_assets.py.
static SHAPES: &[u8; 12 * CELL_SIZE] = include_bytes!("../assets/characters.bin");
const POINT: usize = 10;
const MINUS: usize = 11;

/// Roboto's proportions, in ems.
const DIGIT_WIDTH: f32 = 0.5615;
const POINT_WIDTH: f32 = 0.2632;
const MINUS_WIDTH: f32 = 0.2759;
const DIGIT_HEIGHT: f32 = 0.711;
const UNIT_WIDTH: f32 = 0.82;
const ABOVE: f32 = 1.056;

/// How well the worst character must match, from -1 to 1.
const MATCH: f32 = 0.5;
/// How much better the best digit must match than the runner-up.
const MARGIN: f32 = 0.03;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Label {
    pub value: f32,
    /// Not known for the centre label, which can blend into a bright picture.
    pub unit: Option<Unit>,
}

/// Where the label's ink is, in photo pixels. All ends are inclusive.
#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub bottom: i32,
}

/// Text size in photo pixels, before the vertical stretch.
#[derive(Clone, Copy, Debug)]
pub struct TextSize(f32);

fn stretch(mark: &Mark) -> f32 {
    mark.half_height as f32 / HALF_WIDTH as f32
}

/// Finds a coloured label from its ink alone.
pub fn locate(photo: &Photo, mark: &Mark) -> Option<(Area, TextSize)> {
    let is_ink = |x, y| photo.get(x, y).is_some_and(|p| mark.kind.ink(p) > 90);
    let stretch = stretch(mark);
    let near = mark.half_height + 4;
    let far = mark.half_height + (46.0 * stretch) as i32;
    // The label sits below its mark, or above it at the bottom of the photo.
    let sides = [(mark.y + near, mark.y + far), (mark.y - far, mark.y - near)];
    let inked = |&(top, bottom): &(i32, i32)| {
        let columns = mark.x - 130..=mark.x + 130;
        let ink: Vec<_> = (top..=bottom)
            .flat_map(|y| columns.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| is_ink(x, y))
            .collect();
        (ink.len() > 200).then(|| Area {
            left: ink.iter().map(|p| p.0).min().unwrap_or_default(),
            right: ink.iter().map(|p| p.0).max().unwrap_or_default(),
            top: ink.iter().map(|p| p.1).min().unwrap_or_default(),
            bottom: ink.iter().map(|p| p.1).max().unwrap_or_default(),
        })
    };
    let area = sides.iter().find_map(inked)?;
    // Outlines add about a pixel and a half above and below.
    let height = (area.bottom - area.top + 1) as f32 - 3.0 * stretch.max(1.0) * 0.8;
    Some((area, TextSize(height / (DIGIT_HEIGHT * stretch))))
}

/// Also returns the exact text size, which is the same for every label.
pub fn read(photo: &Photo, mark: &Mark, area: Area, size: TextSize) -> (Option<Label>, TextSize) {
    let (left, top) = (area.left as f32, area.top as f32 + 1.5);
    let mut best: Option<(Found, TextSize)> = None;
    // The height of the ink is only good to a pixel or two.
    for change in [-2.4, -1.6, -0.8, 0.0, 0.8] {
        let size = TextSize(size.0 + change);
        for (dx, dy) in (-4..=2).flat_map(|dx| (-2..=2).map(move |dy| (dx, dy))) {
            let start = (left + dx as f32, top + dy as f32);
            for layout in &Layout::ALL {
                if let Some(found) = layout.read(photo, mark, start, size)
                    && best.as_ref().is_none_or(|(b, _)| found.score > b.score)
                {
                    best = Some((found, size));
                }
            }
        }
    }
    let Some((found, size)) = best else {
        return (None, size);
    };
    let label = found.value().map(|value| Label {
        value,
        unit: read_unit(photo, mark.kind, area, found.end),
    });
    (label, size)
}

/// The centre label is always centred under its mark. Its colour cannot be
/// told from a hot part of the picture, so it is found by position alone.
pub fn read_centre(photo: &Photo, mark: &Mark, size: TextSize) -> (Area, Option<Label>) {
    let stretch = stretch(mark);
    let baseline = mark.y as f32 + (HALF_WIDTH as f32 + ABOVE * size.0) * stretch;
    let top = baseline - DIGIT_HEIGHT * size.0 * stretch;
    let found = Layout::ALL
        .iter()
        .flat_map(|layout| {
            let left = mark.x as f32 - layout.width() * size.0 / 2.0;
            (-6..=6)
                .flat_map(move |dx| (-3..=3).map(move |dy| (left + dx as f32, top + dy as f32)))
                .filter_map(move |start| layout.read(photo, mark, start, size))
        })
        .max_by(|a, b| a.score.total_cmp(&b.score));

    let half = found
        .as_ref()
        .map_or(2.9 * size.0 / 2.0, |f| mark.x as f32 - f.left)
        + 3.0;
    let area = Area {
        left: (mark.x as f32 - half).floor() as i32,
        right: (mark.x as f32 + half).ceil() as i32,
        top: (top - 4.0).floor() as i32,
        bottom: (baseline + 4.0).ceil() as i32,
    };
    let value = found.and_then(|f| f.value());
    (area, value.map(|value| Label { value, unit: None }))
}

struct Layout {
    minus: bool,
    whole_digits: usize,
}

struct Found {
    score: f32,
    worst: f32,
    margin: f32,
    tenths: i32,
    left: f32,
    end: f32,
}

impl Found {
    fn value(&self) -> Option<f32> {
        (self.worst > MATCH && self.margin > MARGIN).then_some(self.tenths as f32 / 10.0)
    }
}

impl Layout {
    const fn new(minus: bool, whole_digits: usize) -> Self {
        Self {
            minus,
            whole_digits,
        }
    }

    const ALL: [Layout; 5] = [
        Self::new(false, 1),
        Self::new(false, 2),
        Self::new(false, 3),
        Self::new(true, 1),
        Self::new(true, 2),
    ];

    /// Full width with the unit, in ems.
    fn width(&self) -> f32 {
        let minus = if self.minus { MINUS_WIDTH } else { 0.0 };
        minus + (self.whole_digits + 1) as f32 * DIGIT_WIDTH + POINT_WIDTH + UNIT_WIDTH
    }

    fn read(&self, photo: &Photo, mark: &Mark, start: (f32, f32), size: TextSize) -> Option<Found> {
        let height = DIGIT_HEIGHT * size.0 * stretch(mark);
        let (mut x, y) = start;
        let mut cell = |width: f32| {
            let sample = sample(photo, mark.kind, (x, y), (width * size.0, height));
            x += width * size.0;
            sample
        };
        let mut scores = Vec::with_capacity(6);
        let mut margin = f32::INFINITY;
        let mut tenths = 0;

        if self.minus {
            scores.push(similarity(&cell(MINUS_WIDTH)?, MINUS));
        }
        for position in 0..=self.whole_digits {
            if position == self.whole_digits {
                scores.push(similarity(&cell(POINT_WIDTH)?, POINT));
            }
            let sample = cell(DIGIT_WIDTH)?;
            let mut ranked: Vec<_> = (0..10).map(|d| (similarity(&sample, d), d)).collect();
            ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
            scores.push(ranked[0].0);
            margin = margin.min(ranked[0].0 - ranked[1].0);
            tenths = tenths * 10 + ranked[0].1 as i32;
        }
        Some(Found {
            score: scores.iter().sum::<f32>() / scores.len() as f32,
            worst: scores.iter().copied().fold(f32::INFINITY, f32::min),
            margin,
            tenths: if self.minus { -tenths } else { tenths },
            left: start.0,
            end: x,
        })
    }
}

/// Ink in one character cell, resampled to the shapes' size. `None` if the
/// cell is well outside the photo.
fn sample(photo: &Photo, kind: Kind, from: (f32, f32), size: (f32, f32)) -> Option<Vec<f32>> {
    let inside = from.0 > -4.0
        && from.1 > -4.0
        && from.0 + size.0 < WIDTH as f32 + 4.0
        && from.1 + size.1 < HEIGHT as f32 + 4.0;
    if !inside {
        return None;
    }
    let ink = |x: i32, y: i32| {
        let x = x.clamp(0, WIDTH as i32 - 1);
        let y = y.clamp(0, HEIGHT as i32 - 1);
        photo.get(x, y).map_or(0.0, |p| f32::from(kind.ink(p)))
    };
    let mut cell = Vec::with_capacity(CELL_SIZE);
    for row in 0..CELL_H {
        for column in 0..CELL_W {
            let x = from.0 + (column as f32 + 0.5) / CELL_W as f32 * size.0 - 0.5;
            let y = from.1 + (row as f32 + 0.5) / CELL_H as f32 * size.1 - 0.5;
            let (x0, y0) = (x.floor(), y.floor());
            let (fx, fy) = (x - x0, y - y0);
            let (x0, y0) = (x0 as i32, y0 as i32);
            let upper = ink(x0, y0) * (1.0 - fx) + ink(x0 + 1, y0) * fx;
            let lower = ink(x0, y0 + 1) * (1.0 - fx) + ink(x0 + 1, y0 + 1) * fx;
            cell.push(upper * (1.0 - fy) + lower * fy);
        }
    }
    Some(cell)
}

/// Correlation between a sample and a character: 1 is a perfect match, and
/// overall brightness and contrast make no difference.
fn similarity(sample: &[f32], character: usize) -> f32 {
    let shape = &SHAPES[character * CELL_SIZE..][..CELL_SIZE];
    let n = CELL_SIZE as f32;
    let mean_a = sample.iter().sum::<f32>() / n;
    let mean_b = shape.iter().map(|&b| f32::from(b)).sum::<f32>() / n;
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (&a, &b) in sample.iter().zip(shape) {
        let (a, b) = (a - mean_a, f32::from(b) - mean_b);
        ab += a * b;
        aa += a * a;
        bb += b * b;
    }
    // The constant keeps an almost blank cell from matching by chance.
    ab / ((aa + 400.0 * n) * bb).sqrt()
}

/// `F` has nothing in its bottom right corner and `C` does.
fn read_unit(photo: &Photo, kind: Kind, area: Area, digits_end: f32) -> Option<Unit> {
    let left = digits_end as i32;
    let (width, height) = (area.right - left, area.bottom - area.top);
    if width < 10 {
        return None;
    }
    let columns = area.right - width * 3 / 10..=area.right;
    let rows = area.bottom - height * 3 / 10..=area.bottom;
    let total = columns.clone().count() * rows.clone().count();
    let ink = rows
        .flat_map(|y| columns.clone().map(move |x| (x, y)))
        .filter(|&(x, y)| photo.get(x, y).is_some_and(|p| kind.ink(p) > 90))
        .count();
    Some(if ink * 8 > total {
        Unit::Celsius
    } else {
        Unit::Fahrenheit
    })
}
