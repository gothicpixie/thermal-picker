//! Works out a scale from places whose temperature someone knows.
//!
//! One place is enough to confirm a scale the app already has. Two places that
//! are far enough apart in temperature give a scale by themselves, because the
//! numbers rise evenly with temperature.

use serde::{Deserialize, Serialize};

use crate::model::Scale;
use crate::temperatures::Unit;

/// A pixel whose temperature someone typed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Known {
    pub column: usize,
    pub row: usize,
    pub temperature: f32,
    pub unit: Unit,
}

/// Cameras like these are usually only this exact, in degrees Celsius, and so
/// is what people know about the things around them.
pub const ALLOWED: f32 = 4.0;
/// A scale from places closer than this would be far off everywhere else.
pub const APART: f32 = 10.0;

/// What the known places say about a scale. Temperatures are in °C.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    /// There are none, and the scale needs none.
    NotNeeded,
    /// There are none. The scale is only the most likely one.
    Guess,
    /// There are none, and there is no scale either.
    NoScale,
    /// One place alone gives no scale.
    OneMore,
    /// The scale the app had is right.
    Agrees,
    /// It is not right at this place, and there are not enough for a new one.
    Disagrees { typed: f32, reads: f32 },
    /// The places are too close in temperature to give a scale.
    TooClose,
    /// They gave a new scale. It misses the worst of them by this much.
    NewScale { places: usize, worst: f32 },
    /// No scale fits all of them.
    Contradiction,
}

impl Verdict {
    /// Whether temperatures can be trusted as far as anyone can tell.
    pub fn is_settled(self) -> bool {
        matches!(self, Self::NotNeeded | Self::Agrees | Self::NewScale { .. })
    }
}

/// Each place is a number from the camera or photo, and its temperature in °C.
/// `may_fall` if larger numbers can mean colder, as in a black hot photo.
/// Returns the scale to use for now, if there is any.
pub fn settle(
    scale: Option<Scale>,
    is_confirmed: bool,
    places: &[(f32, f32)],
    may_fall: bool,
) -> (Option<Scale>, Verdict) {
    if places.is_empty() {
        let verdict = match scale {
            Some(_) if is_confirmed => Verdict::NotNeeded,
            Some(_) => Verdict::Guess,
            None => Verdict::NoScale,
        };
        return (scale, verdict);
    }
    let off = |scale: Scale, &(number, typed): &(f32, f32)| (scale.celsius(number) - typed).abs();
    let worst = |scale: Scale| places.iter().map(|p| off(scale, p)).fold(0.0, f32::max);
    if let Some(scale) = scale
        && worst(scale) <= ALLOWED
    {
        return (Some(scale), Verdict::Agrees);
    }
    let lowest = places.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
    let highest = places.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
    // Converting 18 °F gives a little less than 10 °C.
    if highest - lowest < APART - 0.01 {
        let verdict = match (scale, places) {
            (Some(scale), &[(number, typed)]) => Verdict::Disagrees {
                typed,
                reads: scale.celsius(number),
            },
            (None, [_]) => Verdict::OneMore,
            _ => Verdict::TooClose,
        };
        return (scale, verdict);
    }
    match line(places) {
        Some(new) if (may_fall || new.steps_per_degree > 0.0) && worst(new) <= ALLOWED => {
            let verdict = Verdict::NewScale {
                places: places.len(),
                worst: worst(new),
            };
            (Some(new), verdict)
        }
        _ => (scale, Verdict::Contradiction),
    }
}

/// The straight line closest to all places. `None` if it would be level or
/// upright.
fn line(places: &[(f32, f32)]) -> Option<Scale> {
    let count = places.len() as f64;
    let mean = |value: fn(&(f32, f32)) -> f32| {
        places.iter().map(|p| f64::from(value(p))).sum::<f64>() / count
    };
    let (number, celsius) = (mean(|p| p.0), mean(|p| p.1));
    let (mut across, mut up) = (0.0, 0.0);
    for &(n, t) in places {
        let away = f64::from(n) - number;
        across += away * away;
        up += away * (f64::from(t) - celsius);
    }
    let scale = Scale {
        steps_per_degree: (across / up) as f32,
        celsius_at_zero: (celsius - number * up / across) as f32,
    };
    (scale.steps_per_degree.is_normal() && scale.celsius_at_zero.is_finite()).then_some(scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const GUESS: Option<Scale> = Some(Scale::kelvin(64.0));

    fn number(celsius: f32) -> f32 {
        (celsius + 273.15) * 64.0
    }

    #[test]
    fn one_place_confirms_a_scale_but_gives_none() {
        let settle = |scale, places: &[_]| settle(scale, false, places, false);
        assert_eq!(settle(GUESS, &[]), (GUESS, Verdict::Guess));
        assert_eq!(settle(None, &[]), (None, Verdict::NoScale));
        assert_eq!(settle(GUESS, &[(number(35.0), 33.0)]).1, Verdict::Agrees);
        assert_eq!(settle(None, &[(number(35.0), 33.0)]).1, Verdict::OneMore);
        let (scale, verdict) = settle(GUESS, &[(number(60.0), 33.0)]);
        let Verdict::Disagrees { typed, reads } = verdict else {
            panic!("{verdict:?}");
        };
        assert!(scale == GUESS && typed == 33.0 && (reads - 60.0).abs() < 0.01);
        // A second one says more, but not if it is as warm as the first.
        let close = [(number(60.0), 33.0), (number(60.0), 34.0)];
        assert_eq!(settle(GUESS, &close), (GUESS, Verdict::TooClose));
    }

    #[test]
    fn places_exactly_far_enough_apart_give_a_scale() {
        for (low, unit, apart) in [(79.0, Unit::Fahrenheit, 18.0), (22.1, Unit::Celsius, 10.0)] {
            let celsius = |t: f32| unit.convert(t, Unit::Celsius);
            let places = [low, low + apart].map(|t| (celsius(t) * 31.0 + 7000.0, celsius(t)));
            let verdict = settle(None, false, &places, false).1;
            assert!(matches!(verdict, Verdict::NewScale { .. }), "{verdict:?}");
        }
    }

    #[test]
    fn places_that_cannot_be_right_give_no_scale() {
        let settle = |places: &[_]| settle(None, false, places, false).1;
        assert_eq!(settle(&[(500.0, 20.0), (900.0, 25.0)]), Verdict::TooClose);
        // The same number for two temperatures, or colder where it is larger.
        assert_eq!(
            settle(&[(500.0, 0.0), (500.0, 80.0)]),
            Verdict::Contradiction
        );
        assert_eq!(
            settle(&[(500.0, 80.0), (900.0, 0.0)]),
            Verdict::Contradiction
        );
        let bent = [(500.0, 0.0), (600.0, 90.0), (700.0, 20.0)];
        assert_eq!(settle(&bent), Verdict::Contradiction);
    }

    proptest! {
        /// Whatever a camera's steps are, known places bring back its scale.
        #[test]
        fn known_places_bring_back_the_scale(
            steps in 0.5f32..200.0, zero in -300.0f32..0.0, falls: bool,
            cold in -20.0f32..30.0, apart in 10.5f32..200.0, between in 0.0f32..=1.0,
        ) {
            let steps = if falls { -steps } else { steps };
            let number = |celsius: f32| (celsius - zero) * steps;
            let temperatures = [cold, cold + apart, cold + apart * between];
            let places = temperatures.map(|t| (number(t), t));
            let (scale, verdict) = settle(None, false, &places, true);
            let Verdict::NewScale { places: 3, worst } = verdict else {
                return Err(TestCaseError::fail(format!("{verdict:?}")));
            };
            prop_assert!(worst < 0.1);
            for t in [-20.0, 25.0, 150.0] {
                prop_assert!((scale.unwrap().celsius(number(t)) - t).abs() < 0.2);
            }
        }
    }
}
