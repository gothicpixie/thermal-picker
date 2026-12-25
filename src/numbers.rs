//! A photo whose numbers rise evenly with temperature: from a camera, or a grey
//! photo from some other app. This turns them into degrees, and keeps track of
//! how far those can be trusted.

use std::io;
use std::sync::Arc;

use crate::camera::likely_scale;
use crate::camera_photo::Measured;
use crate::grey_photo::GreyPhoto;
use crate::known::{APART, Known, Verdict, settle};
use crate::model::{Model, Remembered, Scale};
use crate::photo::PhotoError;
use crate::saved_photo::SavedPhoto;
use crate::temperatures::{Limit, Reading, Size, Temperatures, Unit};

pub const MEASURED: &str = "The camera measured the temperature of every pixel.";

/// From these on, a grey photo may only be white or black because it cannot
/// show anything hotter or colder.
const WHITE: f32 = 250.0;
const BLACK: f32 = 4.0;

/// Of numbers that are degrees already.
const CELSIUS: Scale = Scale {
    steps_per_degree: 1.0,
    celsius_at_zero: 0.0,
};

pub struct Numbers {
    source: Source,
    size: Size,
    /// Row by row. `None` where something is drawn over the picture.
    values: Vec<Option<f32>>,
    known: Vec<Known>,
    /// The temperature that is being typed.
    pub typed: String,
    scale: Option<Scale>,
    verdict: Verdict,
    /// Until `take_change` is called.
    is_changed: bool,
    news: News,
}

enum Source {
    Camera(Seen),
    /// It saved the temperatures in °C.
    Handheld {
        camera: Option<String>,
        emissivity: Option<f32>,
    },
    /// Some other app, and why this is not taken for a photo from HTi's.
    Elsewhere(PhotoError),
}

/// What is known about the camera that took the photo.
struct Seen {
    /// As the photo says.
    own: Arc<Model>,
    /// The same, or what was known about it when the photo was opened.
    now: Arc<Model>,
}

/// What `teach` has to do.
#[derive(Default)]
enum News {
    #[default]
    None,
    Places,
    Forget,
}

impl Numbers {
    pub fn from_camera(measured: Measured, cameras: &Remembered) -> Self {
        let Measured { model, raw } = measured;
        let values = raw.into_iter().map(|raw| Some(f32::from(raw))).collect();
        let camera = Seen {
            now: cameras.newest(&model),
            own: model.clone(),
        };
        Self::new(Source::Camera(camera), model.size, values)
    }

    pub fn from_handheld(photo: SavedPhoto) -> Self {
        let source = Source::Handheld {
            camera: photo.camera,
            emissivity: photo.emissivity,
        };
        Self::new(source, photo.size, photo.celsius)
    }

    pub fn from_photo(photo: &GreyPhoto) -> Self {
        let source = Source::Elsewhere(photo.why);
        Self::new(source, photo.size, photo.brightness.clone())
    }

    fn new(source: Source, size: Size, values: Vec<Option<f32>>) -> Self {
        let mut numbers = Self {
            source,
            size,
            values,
            known: Vec::new(),
            typed: String::new(),
            scale: None,
            verdict: Verdict::NoScale,
            is_changed: true,
            news: News::None,
        };
        numbers.settle();
        numbers
    }

    /// Whether there is no doubt that these are the camera's temperatures.
    pub fn are_certain(&self) -> bool {
        match &self.source {
            Source::Camera(camera) => camera.now.is_built_in(),
            Source::Handheld { .. } => true,
            Source::Elsewhere(_) => false,
        }
    }

    pub fn are_from_handheld(&self) -> bool {
        matches!(self.source, Source::Handheld { .. })
    }

    /// Whether they came from a camera, not from the brightness of a picture.
    pub fn are_measured(&self) -> bool {
        matches!(self.source, Source::Camera(_) | Source::Handheld { .. })
    }

    fn camera(&self) -> Option<&Seen> {
        match &self.source {
            Source::Camera(camera) => Some(camera),
            _ => None,
        }
    }

    /// Whether there is anything about this camera to forget.
    pub fn is_remembered(&self) -> bool {
        let is_confirmed = |camera: &Seen| camera.now.confirmed || self.has_checked();
        !self.are_certain() && self.camera().is_some_and(is_confirmed)
    }

    /// Whether the known places of this photo were enough.
    fn has_checked(&self) -> bool {
        !self.known.is_empty() && self.verdict.is_settled()
    }

    /// Whether the temperatures hold as far as anyone can tell.
    pub fn is_settled(&self) -> bool {
        self.verdict.is_settled()
    }

    pub fn known(&self) -> &[Known] {
        &self.known
    }

    pub fn restore(&mut self, known: Vec<Known>) {
        self.known = known;
        self.settle();
    }

    fn is_clipped(&self, value: f32) -> bool {
        matches!(self.source, Source::Elsewhere(_)) && !(BLACK..WHITE).contains(&value)
    }

    /// The number around this pixel, which is steadier than that of the pixel
    /// alone. `None` if it says nothing about the temperature there.
    pub fn number_at(&self, column: usize, row: usize) -> Option<f32> {
        let at = |column: usize, row: usize| {
            let value = self.values[row * self.size.columns + column]?;
            (!self.is_clipped(value)).then_some(value)
        };
        at(column, row)?;
        let near = |middle: usize, count: usize| middle.saturating_sub(1)..count.min(middle + 2);
        let columns = near(column, self.size.columns);
        let rows = near(row, self.size.rows);
        let around = rows.flat_map(|row| columns.clone().map(move |column| (column, row)));
        let values: Vec<f32> = around.filter_map(|(x, y)| at(x, y)).collect();
        Some(values.iter().sum::<f32>() / values.len() as f32)
    }

    /// What the scale makes of a known place.
    pub fn reading_of(&self, known: &Known, unit: Unit) -> Option<f32> {
        let celsius = self
            .scale?
            .celsius(self.number_at(known.column, known.row)?);
        Some(Unit::Celsius.convert(celsius, unit))
    }

    /// Someone knows how warm this pixel really is.
    pub fn add(&mut self, known: Known) {
        self.known
            .retain(|other| (other.column, other.row) != (known.column, known.row));
        self.known.push(known);
        self.typed.clear();
        self.news = News::Places;
        self.settle();
    }

    pub fn remove(&mut self, i: usize) {
        self.known.remove(i);
        self.news = News::Places;
        self.settle();
    }

    /// Starts over with this camera.
    pub fn forget(&mut self) {
        self.news = News::Forget;
    }

    /// Passes on what was found out about the camera, so that its next photos
    /// are right from the start.
    pub fn teach(&mut self, cameras: &Remembered) -> io::Result<()> {
        let news = std::mem::take(&mut self.news);
        let has_checked = self.has_checked();
        let Source::Camera(camera) = &mut self.source else {
            return Ok(());
        };
        match news {
            News::None => Ok(()),
            News::Places if has_checked => cameras.remember(Arc::new(Model {
                scale: self.scale,
                confirmed: true,
                ..(*camera.own).clone()
            })),
            // Takes back what this photo may have said before.
            News::Places if camera.now.confirmed => cameras.remember(camera.now.clone()),
            News::Places => cameras.forget(&camera.now),
            News::Forget => {
                // The photo was taken with what is to be forgotten.
                let scale = if camera.own.confirmed {
                    let raw = self.values.iter().flatten().map(|&value| value as u16);
                    likely_scale(&raw.collect::<Vec<_>>(), self.size.columns)
                } else {
                    camera.own.scale
                };
                camera.own = Arc::new(Model {
                    scale,
                    confirmed: false,
                    ..(*camera.own).clone()
                });
                camera.now = camera.own.clone();
                let result = cameras.forget(&camera.own);
                self.known.clear();
                self.settle();
                result
            }
        }
    }

    /// Call after anything about the known places or the camera has changed.
    fn settle(&mut self) {
        self.is_changed = true;
        if self.are_from_handheld() {
            (self.scale, self.verdict) = (Some(CELSIUS), Verdict::NotNeeded);
            return;
        }
        let place = |known: &Known| {
            let celsius = known.unit.convert(known.temperature, Unit::Celsius);
            Some((self.number_at(known.column, known.row)?, celsius))
        };
        let places: Vec<_> = self.known.iter().filter_map(place).collect();
        let Some(Seen { own, now }) = self.camera() else {
            (self.scale, self.verdict) = settle(None, false, &places, true);
            return;
        };
        let with = |model: &Model| settle(model.scale, model.confirmed, &places, false);
        let mut found = with(now);
        if !found.1.is_settled() {
            // An earlier mistake must not get in the way of what the camera says.
            let first = with(own);
            if first.1 == Verdict::Agrees {
                found = first;
            }
        }
        (self.scale, self.verdict) = found;
    }

    /// Whether `temperatures` would give a different answer than before.
    pub fn take_change(&mut self) -> bool {
        std::mem::take(&mut self.is_changed)
    }

    /// `None` without a scale.
    pub fn temperatures(&self) -> Option<Temperatures> {
        let scale = self.scale?;
        let falls = scale.steps_per_degree < 0.0;
        let reading = |value: f32| Reading {
            temperature: scale.celsius(value),
            limit: match self.is_clipped(value) {
                false => Limit::None,
                true if (value >= WHITE) != falls => Limit::AtLeast,
                true => Limit::AtMost,
            },
        };
        let readings = self.values.iter().map(|value| value.map(reading));
        let readings = readings.collect();
        Some(Temperatures::new(
            self.size,
            Unit::Celsius,
            readings,
            Vec::new(),
        ))
    }

    /// The temperature of every pixel in °C, and NaN where there is none. `None`
    /// without a scale, and for photos that only have a brightness.
    pub fn celsius(&self) -> Option<Vec<f32>> {
        let scale = self
            .scale
            .filter(|_| !matches!(self.source, Source::Elsewhere(_)))?;
        let celsius = |value: &Option<f32>| value.map_or(f32::NAN, |value| scale.celsius(value));
        Some(self.values.iter().map(celsius).collect())
    }

    /// How far the temperatures can be trusted.
    pub fn check(&self, unit: Unit) -> String {
        let degrees = |celsius: f32| {
            let value = Unit::Celsius.convert(celsius, unit);
            format!("{value:.1} {}", unit.symbol())
        };
        let count = self.known.len();
        let name = match self.camera() {
            Some(camera) => format!("“{}”", camera.own.name),
            None => "This photo".into(),
        };
        match self.verdict {
            Verdict::NotNeeded if self.are_certain() => self.origin(),
            Verdict::NotNeeded => {
                format!("{name} measured every pixel, and its temperatures were checked before.")
            }
            Verdict::Guess => {
                format!("{name} is new to the app, so these temperatures are only a likely guess.")
            }
            Verdict::NoScale if self.camera().is_some() => {
                format!(
                    "{name} is new to the app, and does not say what its numbers are in degrees."
                )
            }
            Verdict::NoScale => format!("{name} does not say how warm anything is."),
            Verdict::OneMore => {
                "One known temperature is not enough to work out the others.".into()
            }
            Verdict::Agrees if count == 1 => {
                "The temperatures agree with the one that is known.".into()
            }
            Verdict::Agrees => format!("The temperatures agree with the {count} that are known."),
            Verdict::Disagrees { typed, reads } => format!(
                "The camera's own numbers say {} where {} was typed.",
                degrees(reads),
                degrees(typed)
            ),
            Verdict::TooClose => {
                "The known temperatures are too close together to work out the others.".into()
            }
            Verdict::NewScale { places: 2, .. } => {
                "The temperatures are worked out from the 2 that are known.".into()
            }
            Verdict::NewScale { places, worst } => {
                let symbol = unit.symbol();
                let worst = difference(worst, unit);
                format!(
                    "The temperatures are worked out from the {places} that are known, and miss \
                     them by {worst:.1} {symbol} at most."
                )
            }
            Verdict::Contradiction => "The known temperatures do not fit together.".into(),
        }
    }

    /// Where temperatures come from that need no check.
    fn origin(&self) -> String {
        let Source::Handheld { camera, emissivity } = &self.source else {
            return MEASURED.into();
        };
        let camera = camera.as_deref().unwrap_or("camera");
        let set = emissivity.map(|e| format!(", set to an emissivity of {e:.2}"));
        format!(
            "The {camera} measured the temperature of every pixel{}.",
            set.unwrap_or_default()
        )
    }

    /// What can be done to trust the temperatures more.
    pub fn advice(&self, unit: Unit) -> Option<String> {
        let apart = format!("{:.0} {}", difference(APART, unit).ceil(), unit.symbol());
        let ice = Unit::Celsius.convert(0.0, unit);
        let ice = format!("ice water at {ice:.0} {}", unit.symbol());
        let advice = match self.verdict {
            Verdict::NotNeeded => return None,
            Verdict::Guess => format!(
                "To check them, select a spot whose temperature you know, such as {ice}, and type \
                 it below."
            ),
            Verdict::NoScale => {
                let mut advice = format!(
                    "Select a spot whose temperature you know, such as {ice}, and type it below. \
                     Then add one at least {apart} warmer or colder."
                );
                advice += match self.source {
                    Source::Camera(_) | Source::Handheld { .. } => "",
                    Source::Elsewhere(PhotoError::WrongShape { .. }) => {
                        " If it is from HTi's app, open the original instead: this one is cropped \
                         or a screenshot."
                    }
                    Source::Elsewhere(_) => {
                        " If it is from HTi's app, turn on its point, line or box measuring tool \
                         before you take the next one. The coldest and hottest marks only show while \
                         one is on."
                    }
                };
                advice
            }
            Verdict::OneMore | Verdict::TooClose => {
                format!("Add a spot at least {apart} warmer or colder.")
            }
            Verdict::Disagrees { .. } => format!(
                "If yours is right, add a second spot at least {apart} warmer or colder. The app \
                 then works out the rest."
            ),
            Verdict::NewScale { places: 2, .. } => {
                "A third one would show how exact they are.".into()
            }
            Verdict::Agrees | Verdict::NewScale { .. } => {
                self.camera()?;
                "The app will remember this for the camera's next photos.".into()
            }
            Verdict::Contradiction => "Look for a mistake and remove it.".into(),
        };
        Some(advice)
    }
}

/// So many degrees Celsius more or less, in this unit.
fn difference(celsius: f32, unit: Unit) -> f32 {
    Unit::Celsius.convert(celsius, unit) - Unit::Celsius.convert(0.0, unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: (usize, usize) = (3, 3);
    const HOT: (usize, usize) = (30, 20);

    fn new_camera(scale: Option<Scale>) -> Measured {
        with_steps(50.0, scale)
    }

    /// 20 °C, and 80 °C on the right.
    fn with_steps(steps: f32, scale: Option<Scale>) -> Measured {
        let model = Arc::new(Model {
            name: "New".into(),
            device: Some("New".into()),
            sends: Size::new(40, 60),
            size: Size::new(40, 30),
            picture_row: None,
            temperature_row: 30,
            big_endian: false,
            scale,
            confirmed: false,
        });
        let celsius = |i: usize| if i % 40 < 20 { 20.0 } else { 80.0 };
        let number = |i| ((celsius(i) + 273.15) * steps) as u16;
        let raw = (0..model.size.pixels()).map(number).collect();
        Measured { model, raw }
    }

    fn known((column, row): (usize, usize), temperature: f32) -> Known {
        Known {
            column,
            row,
            temperature,
            unit: Unit::Celsius,
        }
    }

    fn cameras(name: &str) -> (std::path::PathBuf, Remembered) {
        let name = format!("thermal-numbers-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        (folder.clone(), Remembered::load(folder))
    }

    fn at(numbers: &Numbers, (column, row): (usize, usize)) -> f32 {
        let found = numbers.temperatures().unwrap();
        found.at(column, row, Unit::Celsius).unwrap().temperature
    }

    #[test]
    fn a_camera_is_learned_once() {
        let (folder, cameras) = cameras("learned");
        let mut first = Numbers::from_camera(new_camera(None), &cameras);
        assert!(first.temperatures().is_none() && !first.are_certain());
        first.add(known(ROOM, 20.0));
        first.teach(&cameras).unwrap();
        assert!(!folder.exists(), "one place says nothing");
        first.add(known(HOT, 80.0));
        first.teach(&cameras).unwrap();
        assert!((at(&first, HOT) - 80.0).abs() < 0.1);

        // The next photo is right from the start, also after a restart.
        let again = Remembered::load(folder.clone());
        let mut next = Numbers::from_camera(new_camera(None), &again);
        assert!(next.is_settled() && next.is_remembered());
        assert!((at(&next, ROOM) - 20.0).abs() < 0.1);

        next.forget();
        next.teach(&again).unwrap();
        assert!(next.temperatures().is_none() && !next.is_remembered());
        let third = Numbers::from_camera(new_camera(None), &again);
        assert!(third.temperatures().is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_photo_taken_with_a_wrong_scale_can_forget_it() {
        let (_, cameras) = cameras("wrong");
        let wrong = Scale {
            steps_per_degree: 30.0,
            celsius_at_zero: -500.0,
        };
        for (steps, likely) in [(50.0, None), (64.0, Some(Scale::kelvin(64.0)))] {
            let mut photo = with_steps(steps, Some(wrong));
            Arc::make_mut(&mut photo.model).confirmed = true;
            let mut numbers = Numbers::from_camera(photo, &cameras);
            assert!(numbers.is_settled() && numbers.scale == Some(wrong));
            numbers.forget();
            numbers.teach(&cameras).unwrap();
            assert_eq!(numbers.scale, likely);
            assert!(!numbers.is_settled() && !numbers.is_remembered());
        }
    }

    #[test]
    fn a_mistake_can_be_taken_back() {
        let (folder, cameras) = cameras("mistake");
        let guess = Some(Scale::kelvin(50.0));
        let mut numbers = Numbers::from_camera(new_camera(guess), &cameras);
        numbers.add(known(ROOM, 20.0));
        numbers.teach(&cameras).unwrap();
        numbers.add(known(HOT, 800.0));
        numbers.teach(&cameras).unwrap();
        assert!((at(&numbers, HOT) - 800.0).abs() < 1.0);
        // The first place still says that the camera was right.
        numbers.remove(1);
        numbers.teach(&cameras).unwrap();
        assert!(numbers.is_settled());
        assert!((at(&numbers, HOT) - 80.0).abs() < 0.1);
        let next = Numbers::from_camera(new_camera(guess), &cameras);
        assert!((at(&next, HOT) - 80.0).abs() < 0.1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn grey_photos_get_a_scale_that_may_fall() {
        let brightness = |i: usize| match i % 40 {
            0..10 => Some(200.0),
            10 => Some(255.0),
            11 => None,
            12 => Some(0.0),
            _ => Some(100.0),
        };
        for (left, right, white) in [(20.0, 80.0, Limit::AtMost), (80.0, 20.0, Limit::AtLeast)] {
            let mut numbers = Numbers::from_photo(&GreyPhoto {
                why: PhotoError::NoMarks,
                size: Size::new(40, 30),
                picture: image::RgbImage::new(1, 1),
                brightness: (0..1200).map(brightness).collect(),
            });
            assert!(numbers.temperatures().is_none());
            // White, covered and black say nothing about the temperature.
            assert!((10..13).all(|column| numbers.number_at(column, 5).is_none()));
            assert_eq!(numbers.number_at(9, 5), Some(200.0));
            numbers.add(known(ROOM, left));
            numbers.add(known(HOT, right));
            assert!((at(&numbers, (20, 7)) - right).abs() < 0.1);
            let found = numbers.temperatures().unwrap();
            let limit = |column| found.at(column, 5, Unit::Celsius).map(|r| r.limit);
            assert_eq!((limit(10), limit(11)), (Some(white), None));
            assert_ne!(limit(12), limit(10));
            assert_eq!(limit(13), Some(Limit::None));
        }
    }
}
