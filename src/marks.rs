//! Finds the marks the app draws: a cross inside four corner brackets, green
//! on the coldest pixel, red on the hottest and white in the centre.

use crate::photo::{COLUMNS, Photo, ROWS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Coldest,
    Hottest,
    Centre,
}

impl Kind {
    /// How strongly a pixel belongs to this kind of mark, 0 to 255.
    pub fn ink(self, [r, g, b]: [u8; 3]) -> u8 {
        match self {
            Kind::Coldest => g.saturating_sub(r.max(b)),
            Kind::Hottest => r.saturating_sub(g.max(b)),
            Kind::Centre => r.min(g).min(b),
        }
    }

    fn is_ink(self, pixel: [u8; 3]) -> bool {
        self.ink(pixel) > if self == Kind::Centre { 240 } else { 60 }
    }
}

/// Brackets reach this far left and right of the middle, in photo pixels.
pub const HALF_WIDTH: i32 = 40;
/// Phone screens show the picture taller than it is saved, so the brackets'
/// height depends on the phone.
const HALF_HEIGHTS: std::ops::RangeInclusive<i32> = 34..=80;
/// Share of a mark's lines that must be there: other marks may hide some.
const ENOUGH: f32 = 0.6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub kind: Kind,
    /// The marked sensor pixel.
    pub column: usize,
    pub row: usize,
    /// Middle of the mark in the photo.
    pub x: i32,
    pub y: i32,
    pub half_height: i32,
}

/// Points along the mark's lines, relative to its middle.
fn lines(half_height: i32) -> impl Iterator<Item = (i32, i32)> {
    let (w, h) = (HALF_WIDTH, half_height);
    let cross = (-w / 3..=w / 3)
        .map(|x| (x, 0))
        .chain((-h / 3..=h / 3).map(|y| (0, y)));
    let brackets = [-1, 1].into_iter().flat_map(move |side| {
        let across = (w / 3 + 2..=w).flat_map(move |x| [(x, side * h), (-x, side * h)]);
        let down = (h / 3 + 2..=h).flat_map(move |y| [(side * w, y), (side * w, -y)]);
        across.chain(down)
    });
    cross.chain(brackets)
}

pub fn find(photo: &Photo, kind: Kind) -> Option<Mark> {
    let is_ink = |x, y| photo.get(x, y).is_some_and(|p| kind.is_ink(p));
    let mut best: Option<(f32, Mark)> = None;
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let (x, y) = ((column * 5) as i32, (row * 5) as i32);
            // Cheap test first: is there a cross here?
            let arms = [(8, 0), (-8, 0), (0, 8), (0, -8)];
            let seen = arms.iter().filter(|(dx, dy)| is_ink(x + dx, y + dy));
            if seen.count() < 3 {
                continue;
            }
            for half_height in HALF_HEIGHTS {
                let (mut hits, mut total) = (0, 0);
                for (dx, dy) in lines(half_height) {
                    if let Some(pixel) = photo.get(x + dx, y + dy) {
                        total += 1;
                        hits += i32::from(kind.is_ink(pixel));
                    }
                }
                let score = hits as f32 / total as f32;
                if score > best.map_or(ENOUGH, |(score, _)| score) {
                    let mark = Mark {
                        kind,
                        column,
                        row,
                        x,
                        y,
                        half_height,
                    };
                    best = Some((score, mark));
                }
            }
        }
    }
    best.map(|(_, mark)| mark)
}

/// The centre mark never moves, so there is nothing to search for.
pub fn centre(half_height: i32) -> Mark {
    Mark {
        kind: Kind::Centre,
        column: COLUMNS / 2,
        row: ROWS / 2,
        x: (COLUMNS / 2 * 5) as i32,
        y: (ROWS / 2 * 5) as i32,
        half_height,
    }
}

impl Mark {
    /// Photo pixels along the mark's lines that are drawn on.
    pub fn drawn<'a>(&'a self, photo: &'a Photo) -> impl Iterator<Item = (i32, i32)> + 'a {
        self.points()
            .filter(|(x, y)| photo.get(*x, *y).is_some_and(|p| self.kind.is_ink(p)))
    }

    pub fn is_visible(&self, photo: &Photo) -> bool {
        self.drawn(photo).count() as f32 > ENOUGH * self.points().count() as f32
    }

    /// Photo pixels along the mark's lines.
    pub fn points(&self) -> impl Iterator<Item = (i32, i32)> {
        let (x, y) = (self.x, self.y);
        lines(self.half_height).map(move |(dx, dy)| (x + dx, y + dy))
    }
}
