//! Finds out what a camera sends by looking at its first pictures.
//!
//! Temperatures are 16-bit numbers that change little from one pixel to the
//! next, once their two bytes are put together the right way around. Rooms and
//! people then only make sense in one of the few units such cameras use.

use std::ops::Range;
use std::sync::Arc;

use super::{Frame, steps};
use crate::model::{Model, Scale, built_in};
use crate::temperatures::Size;

/// Steps per kelvin that cameras are known to use.
const STEPS: [f32; 4] = [10.0, 16.0, 64.0, 100.0];

/// How many pictures in a row have to give the same answer.
const ENOUGH: u32 = 5;
/// The same if it might be a camera the app knows, aimed at something unusual.
/// Taking 200 °C for 30 °C would be dangerous.
const IN_DOUBT: u32 = 300;
/// The HT-203H sends 190 black or noisy pictures before the first real one.
pub const PATIENCE: u32 = 600;

/// How warm most things are that people look at, in °C.
const USUAL: Range<f32> = -30.0..100.0;

/// Rows below the picture in which some cameras send other numbers.
const EXTRA_ROWS: usize = 8;

pub struct Recogniser {
    device: String,
    sends: Size,
    pictures: u32,
    likely: Option<Arc<Model>>,
    /// How often in a row it was the likely one.
    times: u32,
}

#[derive(Debug, PartialEq)]
pub enum Answer {
    NotYet,
    Found(Arc<Model>),
    /// Probably not a thermal camera.
    GivenUp,
}

impl Recogniser {
    pub fn new(device: String, sends: Size) -> Self {
        Self {
            device,
            sends,
            pictures: 0,
            likely: None,
            times: 0,
        }
    }

    /// `data` has two bytes for every pixel. Its rows start `stride` bytes apart.
    pub fn look(&mut self, data: &[u8], stride: usize) -> Answer {
        self.pictures += 1;
        if let Some(found) = guess(&self.device, self.sends, data, stride) {
            let is_same = self.likely.as_ref() == Some(&found);
            self.times = if is_same { self.times + 1 } else { 1 };
            self.likely = Some(found.clone());
            let is_in_doubt = !found.is_built_in() && known_like(&found).is_some();
            if self.times >= if is_in_doubt { IN_DOUBT } else { ENOUGH } {
                return Answer::Found(found);
            }
        } else {
            self.likely = None;
            self.times = 0;
        }
        // Something that makes sense may still be confirmed.
        let patience = if self.likely.is_some() { 2 } else { 1 } * PATIENCE;
        if self.pictures >= patience {
            return Answer::GivenUp;
        }
        Answer::NotYet
    }
}

/// The camera the app knows that sends its temperatures in the same place.
fn known_like(found: &Model) -> Option<&'static Arc<Model>> {
    let place = |model: &Model| {
        let Model { sends, size, .. } = *model;
        (sends, size, model.temperature_row, model.big_endian)
    };
    built_in().iter().find(|known| place(known) == place(found))
}

fn guess(device: &str, sends: Size, data: &[u8], stride: usize) -> Option<Arc<Model>> {
    let known = built_in().iter().filter(|model| model.sends == sends);
    // Another camera may send the same picture in other units. No unit makes the
    // numbers of a usual view look usual in another one.
    let fits = |model: &&Arc<Model>| {
        let frame = Frame::read(model, data, stride);
        frame.is_some_and(|frame| {
            let numbers = Numbers::of(&frame.raw, model.size.columns);
            let is_right = |scale| numbers.may_be_in(scale) && numbers.is_usual(scale);
            !is_video(&frame) && frame.is_picture() && model.scale.is_some_and(is_right)
        })
    };
    if let Some(model) = known.into_iter().find(fits) {
        return Some(model.clone());
    }

    let mut without_scale = None;
    for (picture_row, temperature_row, size) in layouts(sends) {
        let model = |big_endian| {
            Arc::new(Model {
                name: device.into(),
                device: Some(device.into()),
                sends,
                size,
                picture_row,
                temperature_row,
                big_endian,
                scale: None,
                confirmed: false,
            })
        };
        let read = |big_endian| {
            let frame = Frame::read(&model(big_endian), data, stride)?;
            let numbers = Numbers::of(&frame.raw, size.columns);
            Some((frame, numbers))
        };
        let (little, big) = (read(false)?, read(true)?);
        if is_video(&little.0) {
            continue;
        }
        let (frame, numbers) = if little.1.change <= big.1.change {
            little
        } else {
            big
        };
        let has_picture = picture_row.is_some_and(|row| has_grey(sends, size, row, data, stride));
        let found = |scale| {
            Arc::new(Model {
                picture_row: picture_row.filter(|_| has_picture),
                scale,
                ..(*frame.model).clone()
            })
        };
        // Either a camera the app knows is aimed at something unusual, or this is
        // another one. It is the other one if nothing would be unusually cold.
        let known = known_like(&frame.model).and_then(|known| known.scale);
        let known = known.filter(|scale| numbers.may_be_in(*scale));
        let is_better = |scale: &Scale| USUAL.contains(&scale.celsius(numbers.lowest));
        let usual = numbers.scale();
        if let Some(scale) = usual.filter(is_better).or(known).or(usual) {
            return Some(found(Some(scale)));
        }
        let is_number = is_one_number(&frame, frame.model.big_endian) || !may_be_colours(&frame);
        if without_scale.is_none() && numbers.are_smooth() && is_number {
            without_scale = Some(found(None));
        }
    }
    without_scale
}

/// Where the picture and the temperatures may start, and their size.
fn layouts(sends: Size) -> Vec<(Option<usize>, usize, Size)> {
    let Size { columns, rows } = sends;
    let usual = columns * 3 / 4;
    let is_usual = |count: usize| {
        let needed = usual * count;
        (needed..=needed + EXTRA_ROWS).contains(&rows)
    };
    let size = |rows| Size::new(columns, rows);
    if is_usual(1) {
        return vec![(None, 0, size(usual))];
    }
    if rows <= columns {
        return vec![(None, 0, sends)];
    }
    let half = if is_usual(2) { usual } else { rows / 2 };
    vec![(Some(0), half, size(half)), (Some(half), 0, size(half))]
}

/// Whether an ordinary grey picture starts at this row.
fn has_grey(sends: Size, size: Size, row: usize, data: &[u8], stride: usize) -> bool {
    let model = Model {
        sends,
        size,
        picture_row: None,
        temperature_row: row,
        big_endian: false,
        ..(*Model::first()).clone()
    };
    Frame::read(&Arc::new(model), data, stride).is_some_and(|frame| is_grey(&frame))
}

/// Whether these are the pixels of an ordinary picture: a byte of brightness
/// and a byte of colour each.
fn is_video(frame: &Frame) -> bool {
    is_grey(frame) || has_colours(frame)
}

/// The second byte of every pixel.
fn second_bytes(frame: &Frame) -> Vec<u8> {
    let i = usize::from(!frame.model.big_endian);
    frame.raw.iter().map(|raw| raw.to_le_bytes()[i]).collect()
}

/// In a picture without colour, every second byte is about 128.
fn is_grey(frame: &Frame) -> bool {
    let colours = second_bytes(frame);
    let grey = colours.iter().filter(|byte| byte.abs_diff(128) <= 6);
    grey.count() * 20 > colours.len() * 19 && !is_one_number(frame, false)
}

/// The second bytes belong to two kinds of colour in turn. So each is more like
/// the one after the next than like the next.
fn has_colours(frame: &Frame) -> bool {
    let colours = second_bytes(frame);
    let difference = |apart: usize| {
        let rows = colours.chunks(frame.model.size.columns);
        let pairs = rows.flat_map(|row| row.iter().zip(&row[apart..]));
        pairs
            .map(|(a, b)| usize::from(a.abs_diff(*b)))
            .sum::<usize>()
    };
    let next = difference(1);
    let alternates = next > colours.len() * 2 && next > difference(2) * 2;
    // So may the columns of a sensor, a little.
    alternates && !is_one_number(frame, true)
}

/// Whether the two bytes of a pixel belong together. Then the one that counts
/// less starts over where the other one changes, and the whole number hardly
/// does. Always `false` if the other one never changes.
fn is_one_number(frame: &Frame, big_endian: bool) -> bool {
    let number = |raw: &u16| match frame.model.big_endian == big_endian {
        true => *raw,
        false => raw.swap_bytes(),
    };
    let columns = frame.model.size.columns;
    let rows = frame.raw.chunks(columns);
    let beside = rows.flat_map(|row| row.iter().zip(&row[1..]));
    let below = frame.raw.iter().zip(&frame.raw[columns..]);
    let (mut changes, mut small) = (0, 0);
    for (a, b) in beside.chain(below) {
        let (a, b) = (number(a), number(b));
        changes += usize::from(a >> 8 != b >> 8);
        small += usize::from(a >> 8 != b >> 8 && a.abs_diff(b) < 64);
    }
    changes * 1000 > frame.raw.len() && small * 2 > changes
}

/// Colours are mostly close to grey.
fn may_be_colours(frame: &Frame) -> bool {
    let colours = second_bytes(frame);
    let close = colours.iter().filter(|byte| byte.abs_diff(128) <= 40);
    close.count() * 10 > colours.len() * 6
}

/// What the numbers of a photo most likely mean, if nothing else is known.
pub fn likely_scale(raw: &[u16], columns: usize) -> Option<Scale> {
    Numbers::of(raw, columns).scale()
}

/// What the numbers of one picture are like.
struct Numbers {
    /// All but the most extreme are between these.
    lowest: f32,
    highest: f32,
    median: f32,
    /// The usual difference between neighbours.
    step: f32,
    /// The average difference between neighbours.
    change: f32,
}

impl Numbers {
    fn of(raw: &[u16], columns: usize) -> Self {
        let mut steps = steps(raw, columns);
        let mut raw = raw.to_vec();
        raw.sort_unstable();
        let at = |share: usize| f32::from(raw[(raw.len() - 1) * share / 100]);
        let sum: f64 = steps.iter().map(|&step| f64::from(step)).sum();
        let change = (sum / steps.len() as f64) as f32;
        let middle = steps.len() / 2;
        Self {
            lowest: at(1),
            highest: at(99),
            median: at(50),
            step: f32::from(*steps.select_nth_unstable(middle).1),
            change,
        }
    }

    /// Whether anything a camera can see has such temperatures.
    fn is_possible(&self, scale: Scale) -> bool {
        scale.celsius(self.lowest) > -70.0 && scale.celsius(self.highest) < 1000.0
    }

    /// Whether this can be a picture in this unit.
    fn may_be_in(&self, scale: Scale) -> bool {
        let is_clean = self.step < scale.steps_per_degree;
        self.highest > self.lowest && is_clean && self.is_possible(scale)
    }

    /// Whether most of the picture is as warm as things usually are.
    fn is_usual(&self, scale: Scale) -> bool {
        USUAL.contains(&scale.celsius(self.median))
    }

    /// The unit in which that is the case.
    fn scale(&self) -> Option<Scale> {
        let from_room = |scale: Scale| (scale.celsius(self.median) - 25.0).abs();
        STEPS
            .map(Scale::kelvin)
            .into_iter()
            .filter(|scale| self.may_be_in(*scale) && self.is_usual(*scale))
            .min_by(|a, b| from_room(*a).total_cmp(&from_room(*b)))
    }

    fn are_smooth(&self) -> bool {
        self.step * 8.0 < self.highest - self.lowest
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A camera that does not exist.
    #[derive(Clone, Copy, Debug)]
    pub struct Made {
        pub sends: Size,
        pub size: Size,
        /// Where its grey picture starts.
        pub picture: Option<usize>,
        pub temperatures: usize,
        pub big_endian: bool,
        /// The number it sends for 0 °C, and for each degree.
        pub zero: f32,
        pub steps: f32,
    }

    impl Made {
        /// A room at 21 °C with a person and a cold window, and some noise.
        pub fn celsius(self, x: usize, y: usize, i: usize) -> f32 {
            let (x, y) = (x as f32, y as f32);
            let (width, height) = (self.size.columns as f32, self.size.rows as f32);
            let bump = |cx: f32, cy: f32, r: f32| {
                let away = ((x / width - cx) / r).hypot((y / height - cy) / r);
                1.0 / (1.0 + away.powi(6))
            };
            let noise = ((x * 12.9898 + y * 78.233 + i as f32 * 37.7).sin() * 43758.547).fract();
            let slope = 3.0 * y / height;
            21.0 + slope + 13.0 * bump(0.4, 0.6, 0.2) - 12.0 * bump(0.85, 0.2, 0.12) + noise * 0.1
        }

        pub fn frame(self, i: usize) -> Vec<u8> {
            let columns = self.sends.columns;
            let mut data = vec![0; self.sends.pixels() * 2];
            for y in 0..self.size.rows {
                for x in 0..columns {
                    let celsius = self.celsius(x, y, i);
                    let mut put = |row: usize, pair: [u8; 2]| {
                        let start = ((row + y) * columns + x) * 2;
                        data[start..start + 2].copy_from_slice(&pair);
                    };
                    if let Some(row) = self.picture {
                        put(row, [((celsius - 5.0) * 7.0) as u8, 128]);
                    }
                    let number = (self.zero + celsius * self.steps).round() as u16;
                    let pair = number.to_le_bytes();
                    let swapped = [pair[1], pair[0]];
                    put(
                        self.temperatures,
                        if self.big_endian { swapped } else { pair },
                    );
                }
            }
            data
        }

        fn recognised(self) -> Answer {
            let mut recogniser = Recogniser::new("New".into(), self.sends);
            // Making them takes longer than looking at them.
            let frames = [0, 1, 2].map(|i| self.frame(i));
            let frames = frames.iter().cycle().take(PATIENCE as usize);
            let answers = frames.map(|frame| recogniser.look(frame, self.sends.columns * 2));
            let mut answers = answers.skip_while(|answer| *answer == Answer::NotYet);
            answers.next().unwrap()
        }
    }

    pub const fn kelvin(steps: f32) -> (f32, f32) {
        (273.15 * steps, steps)
    }

    #[test]
    fn made_up_cameras_are_recognised() {
        let shapes = [
            // Columns, rows it sends, rows of the picture.
            (256, 384, 192),
            (160, 240, 120),
            (384, 584, 288),
            (640, 1024, 512),
        ];
        for (columns, sends, rows) in shapes {
            for (picture, temperatures) in [(0, rows), (rows, 0)] {
                for steps in STEPS {
                    for big_endian in [false, true] {
                        // Only one of each kind, or this takes too long.
                        if columns > 256 && big_endian == (steps == 64.0) {
                            continue;
                        }
                        let (zero, steps) = kelvin(steps);
                        let made = Made {
                            sends: Size::new(columns, sends),
                            size: Size::new(columns, rows),
                            picture: Some(picture),
                            temperatures,
                            big_endian,
                            zero,
                            steps,
                        };
                        let Answer::Found(found) = made.recognised() else {
                            panic!("{made:?}");
                        };
                        if *found == *Model::first() {
                            assert!(columns == 256 && steps == 64.0 && !big_endian);
                            assert_eq!(temperatures, rows);
                            continue;
                        }
                        assert_eq!(found.size, made.size, "{made:?}");
                        assert_eq!(found.picture_row, Some(picture), "{made:?}");
                        assert_eq!(found.temperature_row, temperatures, "{made:?}");
                        assert_eq!(found.big_endian, big_endian, "{made:?}");
                        assert_eq!(found.scale, Some(Scale::kelvin(steps)), "{made:?}");
                        assert!(found.is_sound() && !found.confirmed);
                    }
                }
            }
        }
    }

    #[test]
    fn cameras_without_a_picture_or_degrees_are_recognised_too() {
        // Only temperatures, with four more rows of something else.
        let (zero, steps) = kelvin(100.0);
        let made = Made {
            sends: Size::new(384, 292),
            size: Size::new(384, 288),
            picture: None,
            temperatures: 0,
            big_endian: false,
            zero,
            steps,
        };
        let Answer::Found(found) = made.recognised() else {
            panic!();
        };
        assert_eq!((found.size, found.picture_row), (made.size, None));
        assert_eq!(found.scale, Some(Scale::kelvin(100.0)));

        // Numbers straight from the sensor.
        let made = Made {
            zero: 7000.0,
            steps: 31.0,
            ..made
        };
        let Answer::Found(found) = made.recognised() else {
            panic!();
        };
        assert_eq!((found.size, found.scale), (made.size, None));
        // Most of the second bytes are close to 128 here, like colours.
        let made = Made {
            zero: 7040.0 - 22.5 * 20.0,
            steps: 20.0,
            big_endian: true,
            ..made
        };
        assert!(matches!(made.recognised(), Answer::Found(_)));
    }

    #[test]
    fn a_wall_is_enough_to_recognise_a_sensor() {
        // It is so even that one byte of the numbers is always the same.
        let sends = Size::new(160, 120);
        for (lowest, big_endian) in [(7000, false), (7180, true)] {
            let number = |i: usize| (lowest + i / sends.columns / 2 + i % 3) as u16;
            let bytes = |i| match big_endian {
                true => number(i).to_be_bytes(),
                false => number(i).to_le_bytes(),
            };
            let data: Vec<u8> = (0..sends.pixels()).flat_map(bytes).collect();
            let found = guess("New", sends, &data, 320).unwrap();
            assert_eq!((found.big_endian, found.scale), (big_endian, None));
        }
    }

    #[test]
    fn ordinary_webcams_are_not_thermal() {
        let sends = [
            Size::new(320, 240),
            Size::new(256, 384),
            Size::new(480, 640),
        ];
        for sends in sends {
            // Without noise, the brightness of most neighbours is the same.
            for (has_colour, noise) in [(false, 5), (true, 5), (true, 1)] {
                for i in (0..300).step_by(25) {
                    let pixel = |p: usize| {
                        let (x, y) = (p % sends.columns, p / sends.columns);
                        let wave = ((x + i) as f32 / 40.0).sin() + (y as f32 / 60.0).cos();
                        let colour = if has_colour { wave * 30.0 } else { 0.0 };
                        let side = if x % 2 == 0 { colour } else { -colour * 0.6 };
                        let noise = (p * 7919 + i * 31) % noise;
                        let brightness = (125.0 + wave * 50.0) as u8 + noise as u8;
                        [brightness, (128.0 + side) as u8]
                    };
                    let data: Vec<u8> = (0..sends.pixels()).flat_map(pixel).collect();
                    let found = guess("Webcam", sends, &data, sends.columns * 2);
                    assert_eq!(found, None, "{sends:?} {has_colour} {i}");
                }
            }
        }
    }

    #[test]
    fn smooth_colours_are_not_temperatures() {
        // Together, the bytes would be 35 °C in steps of 1/100 K.
        let sends = Size::new(480, 640);
        let pixel = |p: usize| {
            let x = p % sends.columns;
            [
                90 + (x / 8) as u8,
                if x.is_multiple_of(2) { 140 } else { 116 },
            ]
        };
        let data: Vec<u8> = (0..sends.pixels()).flat_map(pixel).collect();
        assert_eq!(guess("Webcam", sends, &data, sends.columns * 2), None);

        // A picture that is all in one colour could be part of any number.
        let plain = |p: usize| [20 + (p % sends.columns / 12) as u8, 160];
        let data: Vec<u8> = (0..sends.pixels()).flat_map(plain).collect();
        assert_eq!(guess("Webcam", sends, &data, sends.columns * 2), None);
    }

    /// A camera like the first one, whose view is warmer by this much.
    fn warmer(steps: f32, by: f32) -> Made {
        let (zero, steps) = kelvin(steps);
        Made {
            sends: Size::new(256, 384),
            size: Size::new(256, 192),
            picture: Some(0),
            temperatures: 192,
            big_endian: false,
            zero: zero + by * steps,
            steps,
        }
    }

    #[test]
    fn unusual_views_are_recognised() {
        // The second bytes of these temperatures are like those of a grey picture.
        let Answer::Found(found) = warmer(100.0, 30.0).recognised() else {
            panic!();
        };
        assert_eq!(found.scale, Some(Scale::kelvin(100.0)));
        // The night sky, and something hot that fills most of the view. The last
        // one is a cold view from another camera, which looks the same.
        for (steps, by) in [(64.0, -65.0), (64.0, 95.0), (100.0, -45.0)] {
            let Answer::Found(found) = warmer(steps, by).recognised() else {
                panic!("{by}");
            };
            assert_eq!(found.scale, Model::first().scale, "{by}");
            // So nobody is told that these are the right temperatures.
            assert!(!found.confirmed && !found.is_built_in(), "{by}");
        }
        // Rows across which the second byte changes only once.
        let made = Made {
            sends: Size::new(640, 512),
            size: Size::new(640, 512),
            picture: None,
            temperatures: 0,
            ..warmer(100.0, 0.0)
        };
        let row = |y: usize| (32_700 + y as u16 / 4).to_le_bytes().repeat(640);
        let data: Vec<u8> = (0..512).flat_map(row).collect();
        let found = guess("New", made.sends, &data, 1280).unwrap();
        assert_eq!(found.scale, Some(Scale::kelvin(100.0)));
    }

    #[test]
    fn columns_may_differ_a_little() {
        // About 22 °C, with every second column 0.08 °C too warm.
        let sends = Size::new(160, 120);
        let number = |i: usize| {
            let (x, y) = (i % sends.columns, i / sends.columns);
            29_400 + x / 4 + y * 2 + x % 2 * 8
        };
        let numbers = (0..sends.pixels()).map(|i| number(i) as u16);
        let data: Vec<u8> = numbers.flat_map(u16::to_be_bytes).collect();
        let found = guess("New", sends, &data, 320).unwrap();
        assert!(found.big_endian && found.scale == Some(Scale::kelvin(100.0)));
    }

    #[test]
    fn a_known_camera_aimed_at_something_hot_is_not_taken_for_another() {
        let mut recogniser = Recogniser::new("New".into(), Size::new(256, 384));
        // It would be 27 °C in steps of 1/100 K.
        let hot = warmer(64.0, 175.0).frame(0);
        for _ in 1..IN_DOUBT {
            assert_eq!(recogniser.look(&hot, 512), Answer::NotYet);
        }
        let answers = (0..5).map(|i| recogniser.look(&warmer(64.0, 0.0).frame(i), 512));
        assert_eq!(answers.last(), Some(Answer::Found(Model::first())));
    }

    #[test]
    fn a_camera_in_doubt_is_not_given_up() {
        let mut recogniser = Recogniser::new("New".into(), Size::new(256, 384));
        for _ in 0..PATIENCE - 100 {
            assert_eq!(recogniser.look(&[0; 196_608], 512), Answer::NotYet);
        }
        let hot = warmer(64.0, 175.0).frame(0);
        for _ in 1..IN_DOUBT {
            assert_eq!(recogniser.look(&hot, 512), Answer::NotYet);
        }
        assert!(matches!(recogniser.look(&hot, 512), Answer::Found(_)));

        // Nor when it is aimed at something else.
        let late = || {
            let mut recogniser = Recogniser::new("New".into(), Size::new(256, 384));
            recogniser.pictures = PATIENCE;
            assert_eq!(recogniser.look(&hot, 512), Answer::NotYet);
            recogniser
        };
        let mut recogniser = late();
        let answers = (0..5).map(|i| recogniser.look(&warmer(64.0, 0.0).frame(i), 512));
        assert_eq!(answers.last(), Some(Answer::Found(Model::first())));

        // Unless it stops making sense, or never stays the same.
        assert_eq!(late().look(&[0; 196_608], 512), Answer::GivenUp);
        let mut recogniser = late();
        recogniser.pictures = PATIENCE * 2 - 1;
        assert_eq!(recogniser.look(&hot, 512), Answer::GivenUp);
    }

    #[test]
    fn only_answers_in_a_row_count() {
        let made = warmer(64.0, 0.0);
        let mut recogniser = Recogniser::new("New".into(), made.sends);
        let mut look = |data: &[u8]| recogniser.look(data, 512);
        let black = vec![0; made.sends.pixels() * 2];
        for i in 0..20 {
            let data = if i % 5 == 4 { &black } else { &made.frame(i) };
            assert_eq!(look(data), Answer::NotYet);
        }
        for i in 0..4 {
            assert_eq!(look(&made.frame(i)), Answer::NotYet);
        }
        assert_eq!(look(&made.frame(4)), Answer::Found(Model::first()));
    }

    #[test]
    fn a_camera_that_stays_black_is_given_up() {
        let sends = Size::new(40, 60);
        let mut recogniser = Recogniser::new("New".into(), sends);
        for _ in 1..PATIENCE {
            assert_eq!(recogniser.look(&[0; 4800], 80), Answer::NotYet);
        }
        assert_eq!(recogniser.look(&[0; 4800], 80), Answer::GivenUp);
    }

    #[test]
    fn black_and_noisy_pictures_say_nothing() {
        let sends = Size::new(256, 384);
        let mut recogniser = Recogniser::new("New".into(), sends);
        let mut state = 1u32;
        for i in 0..40 {
            let byte = |_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if i % 2 == 0 { 0 } else { (state >> 24) as u8 }
            };
            let data: Vec<u8> = (0..sends.pixels() * 2).map(byte).collect();
            assert_eq!(recogniser.look(&data, 512), Answer::NotYet);
        }
        assert_eq!(recogniser.times, 0);
    }
}
