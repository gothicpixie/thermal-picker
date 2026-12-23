//! Draws a white hot picture from temperatures: which are black, which are white,
//! and how the brightness climbs in between.

use serde::{Deserialize, Serialize};

use crate::temperatures::POSSIBLE;

/// This much of all brightness is spread evenly, so that no difference between two
/// temperatures disappears.
const EVEN: f32 = 0.25;
/// In steps of brightness. Neighbours usually differ by noise alone, and that
/// should stay hard to see.
const NOISE: f32 = 3.0;
const STEPS: f32 = 255.0;

/// In °C. This and everything colder is black, or this and everything warmer is
/// white. In between, the brightness climbs evenly.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub black: f32,
    pub white: f32,
}

impl Range {
    /// `None` unless white is warmer, by enough to tell in a picture.
    pub fn new(black: f32, white: f32) -> Option<Self> {
        let is_possible = POSSIBLE.contains(&black) && POSSIBLE.contains(&white);
        (is_possible && white - black >= 0.05).then_some(Self { black, white })
    }

    pub fn width(self) -> f32 {
        self.white - self.black
    }

    /// Pixels without a temperature are NaN, and black.
    pub fn draw(self, celsius: &[f32]) -> Vec<u8> {
        let brightness = |t: &f32| ((t - self.black) / self.width() * STEPS).round() as u8;
        celsius.iter().map(brightness).collect()
    }
}

/// The automatic picture of these temperatures. Pixels without one are NaN, and black.
pub fn automatic(temperatures: &[f32]) -> Vec<u8> {
    let curve = Curve::new(temperatures);
    curve.map_or_else(
        || vec![0; temperatures.len()],
        |curve| curve.draw(temperatures),
    )
}

/// How bright each temperature is in the automatic picture. Something warmer is
/// never darker.
pub struct Curve {
    /// Temperatures, each with its brightness from 0 to 1.
    knots: Vec<(f32, f32)>,
}

impl Curve {
    /// Temperatures that many pixels have get more of the brightness, so that a
    /// cold sky does not leave everything else white. `None` if nothing is known.
    pub fn new(temperatures: &[f32]) -> Option<Self> {
        // This many say enough about the rest.
        let every = temperatures.len().div_ceil(1 << 16).max(1);
        let known = temperatures.iter().copied().step_by(every);
        let mut known: Vec<f32> = known.filter(|t| t.is_finite()).collect();
        known.sort_unstable_by(f32::total_cmp);
        let last = known.len().checked_sub(1)?;
        // The most extreme pixels do not count, or one hot spot would leave
        // everything else black.
        let (first, last) = (last / 200, last - last / 200);
        let (black, white) = (known[first], known[last]);
        let range = white - black;
        if range <= 0.0 {
            // Nearly everything is the same. What is not has to stand out.
            let all = || temperatures.iter().copied().filter(|t| t.is_finite());
            let (coldest, warmest) = (all().reduce(f32::min)?, all().reduce(f32::max)?);
            let mut knots = vec![(coldest, 0.0), (warmest, 1.0)];
            knots.truncate(if warmest > coldest { 2 } else { 1 });
            return Some(Self { knots });
        }

        let pairs = temperatures.windows(2).step_by(every);
        let steps = pairs.map(|pair| (pair[0] - pair[1]).abs());
        let mut steps: Vec<f32> = steps.filter(|step| step.is_finite()).collect();
        let middle = steps.len() / 2;
        let noise = steps
            .get_mut(..)
            .filter(|steps| !steps.is_empty())
            .map_or(0.0, |steps| {
                *steps.select_nth_unstable_by(middle, f32::total_cmp).1
            });
        let steepest = NOISE / STEPS / noise.max(range / STEPS / 16.0);

        // Parts of about the same width, each with its share of the pixels.
        let known = &known[first..=last];
        let mut parts = Vec::new();
        let (mut from, mut count) = (black, 0);
        for &t in known {
            count += 1;
            if t - from >= range / 256.0 || (t >= white && t > from) {
                let share = count as f32 / known.len() as f32;
                parts.push((t, t - from, share.min((t - from) * steepest)));
                (from, count) = (t, 0);
                if t >= white {
                    break;
                }
            }
        }
        let given: f32 = parts.iter().map(|part| part.2).sum();
        let own = (1.0 - EVEN) / given.max(1.0);
        let even = 1.0 - own * given;
        let mut brightness = 0.0;
        let mut knots = vec![(black, 0.0)];
        for (t, width, share) in parts {
            brightness += own * share + even * width / range;
            knots.push((t, brightness));
        }
        Some(Self { knots })
    }

    /// The warmest black and the coldest white.
    pub fn ends(&self) -> (f32, f32) {
        let end = |knot: Option<&(f32, f32)>| knot.map_or(0.0, |knot| knot.0);
        (end(self.knots.first()), end(self.knots.last()))
    }

    fn at(&self, t: f32) -> f32 {
        let after = self.knots.partition_point(|knot| knot.0 <= t);
        match (
            after.checked_sub(1).map(|i| self.knots[i]),
            self.knots.get(after),
        ) {
            (Some((t0, b0)), Some((t1, b1))) => b0 + (b1 - b0) * (t - t0) / (t1 - t0),
            (Some((_, brightest)), None) => brightest,
            (None, _) => 0.0,
        }
    }

    /// Pixels without a temperature are NaN, and black.
    pub fn draw(&self, temperatures: &[f32]) -> Vec<u8> {
        let brightness = |&t: &f32| match t.is_nan() {
            true => 0,
            false => (self.at(t) * STEPS).round() as u8,
        };
        temperatures.iter().map(brightness).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// From -0.5 to 0.5, and different for neighbours.
    fn noise(i: usize) -> f32 {
        let mixed = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        ((mixed ^ (mixed >> 31)) % 1000) as f32 / 1000.0 - 0.5
    }

    /// How it would look if the brightness climbed evenly.
    fn evenly(temperatures: &[f32]) -> Vec<u8> {
        let (black, white) = Curve::new(temperatures).unwrap().ends();
        Range::new(black, white).unwrap().draw(temperatures)
    }

    proptest! {
        #[test]
        fn warmer_is_never_darker_and_nothing_disappears(
            seed in 1usize..10_000, count in 2usize..5000, gap in 0.0f32..500.0,
        ) {
            // Two groups with a gap between them, and pixels without a temperature.
            let temperature = |i: usize| match i.wrapping_mul(seed * 2 + 1) % 7919 {
                random if random % 11 == 0 => f32::NAN,
                random if random % 3 == 0 => random as f32 / 1000.0 + gap,
                random => random as f32 / 1000.0,
            };
            let temperatures: Vec<f32> = (0..count).map(temperature).collect();
            let picture = automatic(&temperatures);
            let even = temperatures.iter().any(|t| t.is_finite()).then(|| {
                let (black, white) = Curve::new(&temperatures).unwrap().ends();
                move |t: f32| ((t - black) / (white - black).max(0.001)).clamp(0.0, 1.0) * STEPS
            });
            let both = temperatures.iter().copied().zip(picture.iter().copied());
            let (unknown, mut known): (Vec<_>, Vec<_>) = both.partition(|(t, _)| t.is_nan());
            prop_assert!(unknown.iter().all(|(_, brightness)| *brightness == 0));
            known.sort_by(|a, b| a.0.total_cmp(&b.0));
            for pair in known.windows(2) {
                prop_assert!(pair[0].1 <= pair[1].1);
            }
            if let (Some(even), Some(first), Some(last)) = (even, known.first(), known.last()) {
                for &(t, brightness) in &known {
                    let least = EVEN * even(t) - 1.0;
                    let most = STEPS - EVEN * (STEPS - even(t)) + 1.0;
                    let is_right = (least..=most).contains(&f32::from(brightness));
                    prop_assert!(is_right, "{t} has {brightness}, not {least} to {most}");
                }
                if last.0 > first.0 && count < 200 {
                    prop_assert_eq!((first.1, last.1), (0, 255));
                }
            }
        }
    }

    #[test]
    fn a_cold_sky_does_not_hide_the_house() {
        // The sky from -50 to -40 °C, and a house from 0 to 6 °C.
        let sky = (0..30_000).map(|i| -50.0 + i as f32 / 3000.0);
        let house = (0..40_000).map(|i| i as f32 / 40_000.0 * 6.0);
        let temperatures: Vec<f32> = sky.chain(house).collect();
        let contrast = |picture: Vec<u8>| picture[69_000] - picture[31_000];
        assert!(contrast(evenly(&temperatures)) < 30);
        assert!(contrast(automatic(&temperatures)) > 90);
    }

    #[test]
    fn noise_on_a_plain_wall_stays_hard_to_see() {
        // A wall that is all the same but for one warm pipe.
        let temperature = |i: usize| match i % 320 {
            100..110 => 40.0 + 0.1 * noise(i),
            _ => 20.0 + 0.1 * noise(i),
        };
        let temperatures: Vec<f32> = (0..320 * 240).map(temperature).collect();
        let picture = automatic(&temperatures);
        let wall: Vec<u8> = picture
            .chunks(320)
            .flat_map(|row| &row[200..])
            .copied()
            .collect();
        let (darkest, brightest) = (wall.iter().min().unwrap(), wall.iter().max().unwrap());
        assert!(brightest - darkest < 16, "{darkest} to {brightest}");
        assert!(picture[105] > 200);
    }

    #[test]
    fn one_spot_on_a_plain_background_stands_out() {
        for (spot, expected) in [(90.0, (255, 0)), (-10.0, (0, 255))] {
            let mut temperatures = vec![20.0; 640 * 480];
            temperatures[1001..1004].fill(spot);
            let picture = automatic(&temperatures);
            assert_eq!((picture[1002], picture[5]), expected);
        }
    }

    #[test]
    fn a_photo_without_differences_is_black() {
        for temperatures in [vec![], vec![f32::NAN; 9], vec![20.0; 9], vec![20.0]] {
            assert_eq!(automatic(&temperatures), vec![0; temperatures.len()]);
        }
    }

    #[test]
    fn a_range_that_was_set_is_even() {
        let range = Range::new(10.0, 20.0).unwrap();
        let temperatures = [-40.0, 10.0, 12.0, 15.0, 20.0, 300.0, f32::NAN];
        assert_eq!(range.draw(&temperatures), [0, 0, 51, 128, 255, 255, 0]);
        let nothing = [
            (20.0, 10.0),
            (5.0, 5.0),
            (-300.0, 5.0),
            (5.0, 1e9),
            (f32::NAN, 5.0),
        ];
        for (black, white) in nothing {
            assert_eq!(Range::new(black, white), None);
        }
        // 0.1 °F apart.
        assert!(Range::new(20.0, 20.0556).is_some());
    }
}
