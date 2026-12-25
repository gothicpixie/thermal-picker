//! A thermal camera plugged into the computer by USB.
//!
//! To the computer it is a webcam with an unusual picture: some of its rows hold
//! a number for each pixel that rises with its temperature. The app compares the
//! first pictures with the cameras it knows, and works out the rest by itself.

use std::cmp::Reverse;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use crate::model::{LARGEST, Model, Remembered, built_in};
use crate::temperatures::{Reading, Size, Temperatures, Unit};

use recognise::{Answer, Recogniser};

#[cfg(target_os = "macos")]
#[path = "camera/mac.rs"]
mod platform;
#[cfg(windows)]
#[path = "camera/windows.rs"]
mod platform;
#[cfg(target_os = "android")]
#[path = "camera/android.rs"]
mod platform;
#[path = "camera/recognise.rs"]
mod recognise;
#[cfg(any(target_os = "android", test))]
#[path = "camera/uvc.rs"]
mod uvc;
pub(crate) use recognise::likely_scale;
#[cfg(not(any(target_os = "macos", target_os = "android", windows)))]
mod platform {
    pub fn run(_: &super::Feed) -> Result<(), super::CameraError> {
        Err(super::CameraError::NotFound)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub model: Arc<Model>,
    /// The picture, row by row. Black is 0.
    pub brightness: Vec<u8>,
    /// The temperatures as the camera sends them.
    pub raw: Vec<u16>,
}

impl Frame {
    /// Reads a picture with two bytes per pixel, whose rows start `stride` bytes
    /// apart. `None` if it is too small.
    pub fn read(model: &Arc<Model>, data: &[u8], stride: usize) -> Option<Self> {
        let (sends, size) = (model.sends, model.size);
        let width = sends.columns * 2;
        if stride < width || data.len() < stride * (sends.rows - 1) + width {
            return None;
        }
        let part = |first: usize| {
            let rows = data.chunks(stride).skip(first).take(size.rows);
            rows.flat_map(|row| row[..width].as_chunks().0)
        };
        let number = if model.big_endian {
            u16::from_be_bytes
        } else {
            u16::from_le_bytes
        };
        let raw: Vec<u16> = part(model.temperature_row).map(|&b| number(b)).collect();
        let brightness = match model.picture_row {
            Some(first) => part(first).map(|&[brightness, _]| brightness).collect(),
            None => {
                let numbers: Vec<f32> = raw.iter().map(|&raw| f32::from(raw)).collect();
                white_hot(&numbers)
            }
        };
        Some(Self {
            model: model.clone(),
            brightness,
            raw,
        })
    }

    /// Just after it starts, a camera may send a black picture or noise.
    fn is_picture(&self) -> bool {
        if self.brightness.iter().all(|b| *b == self.brightness[0]) {
            return false;
        }
        let mut steps = steps(&self.raw, self.model.size.columns);
        let middle = steps.len() / 2;
        let median = f32::from(*steps.select_nth_unstable(middle).1);
        match self.model.scale {
            Some(scale) => median < scale.steps_per_degree.abs(),
            None => {
                let (low, high) = (self.raw.iter().min(), self.raw.iter().max());
                let range = high.zip(low).map_or(0, |(high, low)| high - low);
                median * 8.0 < f32::from(range)
            }
        }
    }

    /// `None` if nobody knows what the numbers mean.
    pub fn temperatures(&self) -> Option<Temperatures> {
        let scale = self.model.scale?;
        let numbers = self.raw.iter().map(|&raw| Some(f32::from(raw)));
        let celsius = numbers.map(|number| number.map(|n| Reading::exactly(scale.celsius(n))));
        let size = self.model.size;
        Some(Temperatures::new(
            size,
            Unit::Celsius,
            celsius.collect(),
            Vec::new(),
        ))
    }
}

/// The differences between pixels beside each other.
fn steps(raw: &[u16], columns: usize) -> Vec<u16> {
    let rows = raw.chunks(columns);
    rows.flat_map(|row| row.windows(2).map(|pair| pair[0].abs_diff(pair[1])))
        .collect()
}

/// A white hot picture from the temperatures alone. The most extreme pixels do
/// not count, or one hot spot would leave everything else black. Pixels without
/// a temperature are NaN, and black.
pub(crate) fn white_hot(temperatures: &[f32]) -> Vec<u8> {
    let known = temperatures.iter().copied().filter(|t| t.is_finite());
    let mut known: Vec<f32> = known.collect();
    let Some(last) = known.len().checked_sub(1) else {
        return vec![0; temperatures.len()];
    };
    let mut at = |share: usize| {
        *known
            .select_nth_unstable_by(last * share / 200, f32::total_cmp)
            .1
    };
    let (black, white) = (at(1), at(199));
    let range = (white - black).max(f32::MIN_POSITIVE);
    let brightness = |&t: &f32| ((t - black) / range * 255.0) as u8;
    temperatures.iter().map(brightness).collect()
}

/// Follows the camera until its temperatures can be trusted.
///
/// After it starts, the HT-203H closes its shutter three times in 14 seconds to
/// calibrate itself. Until the third time, its temperatures are off by up to
/// 25 °F. While the shutter is closed it repeats the last frame. If it was off for only
/// a few seconds, the third time comes after 40 to 80 seconds, and until then it is
/// about 6 °F off. Other cameras have a shutter too, so they get the same time.
#[derive(Default)]
struct WarmUp {
    last: Vec<u16>,
    last_came: Option<Instant>,
    /// How often in a row the same frame has come.
    repeats: u32,
    /// For how long that was.
    held: u32,
    calibrations: u32,
    since_calibration: u32,
    pictures: u32,
    is_over: bool,
}

/// All times are in frames, of which there are 25 per second.
const SHUTTER_CLOSED: u32 = 5;
/// The first few frames after a calibration still have the old temperatures.
const AFTER_CALIBRATION: u32 = 25;
const USUAL_WARM_UP: f32 = 390.0;
/// How far the warm-up seems to be once it takes longer than usual.
pub const SLOW_WARM_UP: f32 = 0.95;
/// In case a camera calibrates itself without repeating frames.
const LONGEST_WARM_UP: u32 = 1000;
/// For one that has started to calibrate itself.
const LONGEST_CALIBRATION: u32 = 3000;

impl WarmUp {
    /// Returns how far the warm-up is: 1 when it is over. A slow device does not get
    /// every frame, so the time counts too.
    fn follow(&mut self, frame: &Frame) -> f32 {
        let now = Instant::now();
        let since = self.last_came.replace(now).map(|last| now - last);
        let frames = since.unwrap_or_default().as_secs_f32() * 25.0;
        self.follow_after(frame, (frames.round() as u32).clamp(1, 25))
    }

    /// `frames` is how many there should have been since the last one, with this one.
    fn follow_after(&mut self, frame: &Frame, frames: u32) -> f32 {
        if self.is_over {
            return 1.0;
        }
        if !frame.is_picture() {
            return 0.0;
        }
        self.pictures += frames;
        self.since_calibration += frames;
        if frame.raw == self.last {
            self.repeats += 1;
            self.held += frames;
        } else {
            if self.repeats >= 2 && self.held >= SHUTTER_CLOSED {
                self.calibrations += 1;
                self.since_calibration = 0;
            }
            self.repeats = 0;
            self.held = 0;
            self.last.clone_from(&frame.raw);
        }
        let calibrated = self.calibrations >= 3 && self.since_calibration >= AFTER_CALIBRATION;
        let longest = match self.calibrations {
            0 => LONGEST_WARM_UP,
            _ => LONGEST_CALIBRATION,
        };
        self.is_over = calibrated || self.pictures >= longest;
        if self.is_over {
            return 1.0;
        }
        (self.pictures as f32 / USUAL_WARM_UP).min(SLOW_WARM_UP)
    }
}

/// What the camera sees now.
#[derive(Clone, Debug, PartialEq)]
pub struct Sight {
    pub frame: Frame,
    /// 1 once the temperatures can be trusted, and less before that.
    pub warm_up: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CameraError {
    NotFound,
    NotAllowed,
    Lost,
    /// The app switched it off because another app was in front for too long.
    Rested,
    /// It is there, but the app cannot tell what it sends.
    Unreadable(String),
    Failed(String),
}

impl fmt::Display for CameraError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(
                f,
                "The thermal camera was not found. Plug it into this {} and try again.",
                if cfg!(phone) { "device" } else { "computer" }
            ),
            Self::NotAllowed if cfg!(windows) => write!(
                f,
                "Windows does not let this app use the camera. In Settings, open Privacy & \
                 security > Camera and switch on camera access for desktop apps."
            ),
            Self::NotAllowed if cfg!(target_os = "android") => write!(
                f,
                "The app was not allowed to use the camera. Try again and allow it. If Android \
                 no longer asks, open Settings > Apps > Thermal Picker > Permissions and allow \
                 Camera."
            ),
            Self::NotAllowed => write!(
                f,
                "This app is not allowed to use the camera. In System Settings, open Privacy & \
                 Security > Camera and switch on Thermal Picker."
            ),
            Self::Lost => write!(
                f,
                "The camera stopped sending. Check the plug and try again."
            ),
            Self::Rested => write!(
                f,
                "The camera was switched off to save battery while the app was in the background. \
                 Tap Take photo to start it again."
            ),
            Self::Unreadable(name) => write!(
                f,
                "“{name}” is plugged in, but it does not send temperatures in a way this app can \
                 read. If it is a thermal camera, ask for it on the app's page on GitHub."
            ),
            Self::Failed(reason) => write!(f, "The camera could not be started: {reason}"),
        }
    }
}

impl std::error::Error for CameraError {}

/// Runs a camera until it fails or the feed is no longer wanted.
pub type Driver = Arc<dyn Fn(&Feed) -> Result<(), CameraError> + Send + Sync>;

/// The real camera. `None` on systems the app cannot use it on.
pub fn driver() -> Option<Driver> {
    let is_supported = cfg!(any(target_os = "macos", target_os = "android", windows));
    is_supported.then(|| Arc::new(platform::run) as Driver)
}

/// A camera that is plugged in, and the pictures it can send.
pub struct Offer {
    pub device: String,
    pub sizes: Vec<Size>,
}

/// Tells a driver which camera to use, and takes its pictures.
#[derive(Clone)]
pub struct Feed {
    shared: Arc<Shared>,
    cameras: Arc<Remembered>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

struct Shared {
    latest: Mutex<Result<Option<Sight>, CameraError>>,
    source: Mutex<Source>,
    unwanted: AtomicBool,
}

/// The camera that was chosen.
#[derive(Default)]
struct Source {
    /// Everything that was chosen so far.
    tried: Vec<(String, Size)>,
    /// Cameras that did not start.
    broken: Vec<String>,
    recogniser: Option<Recogniser>,
    model: Option<Arc<Model>>,
    warm_up: WarmUp,
    /// It sends no temperatures, so another one should be tried.
    is_wrong: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Feed {
    /// Which of these cameras to use, and which of its pictures. Each is only
    /// chosen once, until none is left that might be a thermal camera.
    pub fn choose(&self, offers: &[Offer]) -> Option<(usize, Size)> {
        let mut source = lock(&self.shared.source);
        let is_new = |device: &str, size: Size| {
            let tried = source.tried.iter();
            let is_broken = source.broken.iter().any(|broken| broken == device);
            !is_broken && !tried.into_iter().any(|t| t.0 == device && t.1 == size)
        };
        let rank = |offer: &Offer, size: Size| {
            if self.cameras.has(&offer.device, size) {
                Some(0)
            } else if built_in().iter().any(|model| model.sends == size) {
                Some(1)
            } else {
                is_unusual(offer, size).then_some(2)
            }
        };
        let all = offers.iter().enumerate();
        let all = all.flat_map(|(i, offer)| offer.sizes.iter().map(move |&size| (i, offer, size)));
        let (_, _, i, size) = all
            .filter(|(_, offer, size)| is_new(&offer.device, *size))
            .filter_map(|(i, offer, size)| Some((rank(offer, size)?, Reverse(size.rows), i, size)))
            .min_by_key(|&(rank, rows, _, _)| (rank, rows))?;
        let device = offers[i].device.clone();
        let mut tried = std::mem::take(&mut source.tried);
        tried.push((device.clone(), size));
        *source = Source {
            tried,
            broken: std::mem::take(&mut source.broken),
            recogniser: Some(Recogniser::new(device, size)),
            ..Source::default()
        };
        Some((i, size))
    }

    /// Takes a picture of the chosen size, with two bytes per pixel and rows
    /// that start `stride` bytes apart.
    pub fn receive(&self, data: &[u8], stride: usize) {
        if let Some(sight) = self.look(data, stride) {
            self.put(Ok(Some(sight)));
        }
    }

    /// `None` until it is clear what the camera sends.
    fn look(&self, data: &[u8], stride: usize) -> Option<Sight> {
        let source = &mut *lock(&self.shared.source);
        if source.model.is_none() {
            match source.recogniser.as_mut()?.look(data, stride) {
                Answer::Found(model) => source.model = Some(model),
                Answer::GivenUp => {
                    // More pictures may come before the driver stops.
                    source.recogniser = None;
                    source.is_wrong = true;
                }
                Answer::NotYet => {}
            }
        }
        // Someone may have confirmed its temperatures since the last picture.
        let model = self.cameras.newest(source.model.as_ref()?);
        let frame = Frame::read(&model, data, stride)?;
        let warm_up = source.warm_up.follow(&frame);
        Some(Sight { frame, warm_up })
    }

    pub fn is_wanted(&self) -> bool {
        !self.is_dropped() && !lock(&self.shared.source).is_wrong
    }

    fn is_dropped(&self) -> bool {
        self.shared.unwanted.load(Ordering::Relaxed)
    }

    fn put(&self, news: Result<Option<Sight>, CameraError>) {
        *lock(&self.shared.latest) = news;
        (self.wake)();
    }

    /// Runs the driver for one camera after another, until one is right.
    fn run(&self, driver: &Driver) -> Result<(), CameraError> {
        // What was wrong with the likeliest camera.
        let mut problem = None;
        loop {
            let tried = lock(&self.shared.source).tried.len();
            let result = driver(self);
            if self.is_dropped() {
                return Ok(());
            }
            let mut source = lock(&self.shared.source);
            let is_wrong = std::mem::take(&mut source.is_wrong);
            let chosen = source.tried.get(tried).map(|(device, _)| device.clone());
            let error = match (result, chosen) {
                (Ok(()), Some(device)) if is_wrong => CameraError::Unreadable(device),
                (Err(CameraError::NotFound), None) => {
                    return Err(problem.unwrap_or(CameraError::NotFound));
                }
                // No other camera would fare better.
                (Err(error @ (CameraError::NotAllowed | CameraError::Rested)), _) => {
                    return Err(error);
                }
                // Another one may still work.
                (Err(error), Some(device)) if source.model.is_none() => {
                    source.broken.push(device);
                    error
                }
                (result, _) => return result,
            };
            problem.get_or_insert(error);
        }
    }
}

/// Whether this might hold temperatures. Ordinary webcams send wide pictures and
/// also offer large ones. So do phones, along with tall ones.
fn is_unusual(offer: &Offer, size: Size) -> bool {
    let widest = offer.sizes.iter().map(|size| size.columns).max();
    let widest = widest.unwrap_or_default();
    let is_tall = size.rows > size.columns;
    let is_possible = size.columns >= 32 && (24..=LARGEST).contains(&size.rows);
    is_possible && (widest <= 400 || is_tall && widest <= 640)
}

/// A running camera. Dropping it switches the camera off.
pub struct Camera {
    shared: Arc<Shared>,
}

impl Camera {
    /// `wake` is called whenever there is news.
    pub fn start(
        driver: Driver,
        cameras: Arc<Remembered>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            latest: Mutex::new(Ok(None)),
            source: Mutex::default(),
            unwanted: AtomicBool::new(false),
        });
        let feed = Feed {
            shared: shared.clone(),
            cameras,
            wake: Arc::new(wake),
        };
        std::thread::spawn(move || {
            if let Err(error) = feed.run(&driver) {
                feed.put(Err(error));
            }
        });
        Self { shared }
    }

    /// The newest frame, if there is one that was not taken yet.
    pub fn take_latest(&self) -> Result<Option<Sight>, CameraError> {
        match &mut *lock(&self.shared.latest) {
            Ok(sight) => Ok(sight.take()),
            Err(error) => Err(error.clone()),
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.shared.unwanted.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use super::*;
    use crate::model::Scale;
    use recognise::tests::{Made, kelvin};

    /// A picture with padded rows: brightness climbs from left to right, and so
    /// does the temperature, `step` at a time.
    fn yuyv(stride: usize, step: u16) -> Vec<u8> {
        let mut data = vec![0xEE; stride * 384];
        for (y, row) in data.chunks_mut(stride).enumerate() {
            for x in 0..256 {
                let raw = 19_000 + (x % 2) as u16 * step + y as u16;
                let pair = if y < 192 {
                    [x as u8, 128]
                } else {
                    raw.to_le_bytes()
                };
                row[x * 2..x * 2 + 2].copy_from_slice(&pair);
            }
        }
        data
    }

    fn read(data: &[u8], stride: usize) -> Option<Frame> {
        Frame::read(&Model::first(), data, stride)
    }

    #[test]
    fn frames_are_read_from_either_half() {
        for stride in [512, 576] {
            let data = yuyv(stride, 10);
            let frame = read(&data, stride).unwrap();
            assert_eq!(frame.brightness.len(), 256 * 192);
            assert_eq!(frame.brightness[256 + 7], 7);
            assert_eq!(frame.raw[0], 19_192);
            assert_eq!(frame.raw[256 * 2 + 1], 19_204);
            let temperatures = frame.temperatures().unwrap();
            let reading = temperatures.at(1, 2, Unit::Celsius).unwrap();
            assert!((reading.temperature - (19_204.0 / 64.0 - 273.15)).abs() < 0.001);
            assert_eq!(read(&data[..data.len() - stride], stride), None);
        }
        assert_eq!(read(&[0; 400_000], 256), None);
    }

    #[test]
    fn numbers_become_a_picture_if_there_is_no_other() {
        let model = Arc::new(Model {
            picture_row: None,
            big_endian: true,
            scale: None,
            ..(*Model::first()).clone()
        });
        let mut data = yuyv(512, 0);
        data.as_chunks_mut::<2>()
            .0
            .iter_mut()
            .for_each(|pair| pair.reverse());
        let frame = Frame::read(&model, &data, 512).unwrap();
        assert!(frame.raw[0] == 19_192 && frame.temperatures().is_none());
        // One row is warmer than the one above it.
        let left: Vec<u8> = frame.brightness.iter().step_by(256).copied().collect();
        assert!(left.is_sorted() && left[0] == 0 && left[191] == 255);
    }

    #[test]
    fn black_and_noisy_frames_are_not_pictures() {
        let frame = |step| read(&yuyv(512, step), 512).unwrap();
        assert!(frame(10).is_picture());
        assert!(!frame(400).is_picture());
        let black = Frame {
            brightness: vec![0; 256 * 192],
            ..frame(10)
        };
        assert!(!black.is_picture());
    }

    #[test]
    fn the_warm_up_ends_after_the_third_calibration() {
        let first = read(&yuyv(512, 10), 512).unwrap();
        let frame = |i: u16| {
            let mut frame = first.clone();
            frame.raw[0] = i;
            frame
        };
        let mut warm_up = WarmUp::default();
        let mut follow = |first: u16, frames: u16, repeats: u16| {
            let moving = (first..first + frames).map(&frame);
            let closed = (0..repeats).map(|_| frame(first + frames - 1));
            let progress = moving
                .chain(closed)
                .map(|frame| warm_up.follow_after(&frame, 1));
            progress.last().unwrap()
        };
        assert!(follow(0, 100, 11) < 1.0);
        assert!(follow(100, 100, 11) < 1.0);
        assert!(follow(200, 100, 3) < 1.0); // Too short to be the shutter.
        assert!(follow(300, 100, 11) < 1.0);
        assert!(follow(400, 20, 0) < 1.0); // Not right after the third one.
        assert_eq!(follow(420, 10, 0), 1.0);
        assert_eq!(follow(430, 10, 11), 1.0); // Later ones change nothing.

        // A camera that never repeats a frame.
        let mut warm_up = WarmUp::default();
        assert!((0..999).all(|i| warm_up.follow_after(&frame(i), 1) < 1.0));
        assert_eq!(warm_up.follow_after(&frame(1000), 1), 1.0);

        // An HT-203H that was off for two seconds: 6 °F too cold until frame 1946. The
        // same on devices that only get every second or third frame.
        for every in 1..=3 {
            let mut warm_up = WarmUp::default();
            let mut shown = 0;
            let ready = (0..3000).step_by(every).find(|i| {
                let closed = [180..190, 280..291, 1935..1946];
                if !closed.iter().any(|time| time.contains(i)) {
                    shown = *i;
                }
                warm_up.follow_after(&frame(shown), every as u32) >= 1.0
            });
            assert!((1946..2000).contains(&ready.unwrap()), "{every}: {ready:?}");
        }

        // One that stops calibrating itself is not waited for forever.
        let mut warm_up = WarmUp::default();
        let mut progress = (0..3000).map(|i| warm_up.follow_after(&frame(i.max(10)), 1));
        assert!(progress.by_ref().take(2999).all(|progress| progress < 1.0));
        assert_eq!(progress.next(), Some(1.0));
    }

    /// Nothing was found out about any camera yet.
    fn nothing() -> Arc<Remembered> {
        Arc::new(Remembered::load("/does/not/exist".into()))
    }

    const WAIT: Duration = Duration::from_secs(20);

    #[test]
    fn dropping_the_camera_ends_its_driver() {
        let (done, is_done) = channel();
        let driver: Driver = Arc::new(move |feed| {
            while feed.is_wanted() {
                std::thread::yield_now();
            }
            done.send(()).unwrap();
            Ok(())
        });
        let camera = Camera::start(driver, nothing(), || ());
        assert_eq!(camera.take_latest(), Ok(None));
        drop(camera);
        is_done.recv_timeout(WAIT).unwrap();
    }

    #[test]
    fn errors_reach_the_window() {
        let (wake, woken) = channel();
        let driver: Driver = Arc::new(|_| Err(CameraError::NotFound));
        let camera = Camera::start(driver, nothing(), move || wake.send(()).unwrap());
        woken.recv_timeout(WAIT).unwrap();
        assert_eq!(camera.take_latest(), Err(CameraError::NotFound));
    }

    fn feed(cameras: Arc<Remembered>) -> Feed {
        Feed {
            shared: Arc::new(Shared {
                latest: Mutex::new(Ok(None)),
                source: Mutex::default(),
                unwanted: AtomicBool::new(false),
            }),
            cameras,
            wake: Arc::new(|| ()),
        }
    }

    fn offer(device: &str, sizes: &[(usize, usize)]) -> Offer {
        let sizes = sizes
            .iter()
            .map(|&(columns, rows)| Size::new(columns, rows));
        Offer {
            device: device.into(),
            sizes: sizes.collect(),
        }
    }

    #[test]
    fn likely_cameras_are_tried_first_and_webcams_never() {
        let folder = std::env::temp_dir().join(format!("thermal-choose-{}", std::process::id()));
        let cameras = Remembered::load(folder.clone());
        let known = Model {
            device: Some("Known".into()),
            sends: Size::new(160, 240),
            size: Size::new(160, 120),
            temperature_row: 120,
            scale: Some(Scale::kelvin(10.0)),
            ..(*Model::first()).clone()
        };
        assert!(known.is_sound());
        cameras.remember(Arc::new(known)).unwrap();
        let feed = feed(Arc::new(cameras));
        let offers = [
            offer("Webcam", &[(1280, 720), (640, 480), (320, 240), (160, 120)]),
            offer("Phone", &[(1080, 1920), (720, 1280), (480, 640)]),
            offer("Endless", &[(64, 5000)]),
            offer("New", &[(384, 288), (384, 584)]),
            offer("USB Camera", &[(256, 192), (256, 384)]),
            offer("Known", &[(160, 240)]),
        ];
        let mut chosen = Vec::new();
        while let Some((i, size)) = feed.choose(&offers) {
            chosen.push((offers[i].device.as_str(), size.columns, size.rows));
        }
        let expected = [
            ("Known", 160, 240),
            ("USB Camera", 256, 384),
            ("New", 384, 584),
        ];
        assert_eq!(chosen[..3], expected);
        // What is left are the same cameras' pictures without extra rows.
        let mut rest = chosen[3..].to_vec();
        rest.sort();
        assert_eq!(rest, [("New", 384, 288), ("USB Camera", 256, 192)]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// It sends 40 x 60 pixels.
    fn small_camera() -> Made {
        let (zero, steps) = kelvin(10.0);
        Made {
            sends: Size::new(40, 60),
            size: Size::new(40, 30),
            picture: Some(0),
            temperatures: 30,
            big_endian: false,
            zero,
            steps,
        }
    }

    #[test]
    fn a_camera_that_was_given_up_stays_so() {
        let made = small_camera();
        let feed = feed(nothing());
        feed.choose(&[offer("New", &[(40, 60)])]).unwrap();
        let black = vec![0; 4800];
        let mut count = 0;
        while feed.is_wanted() {
            assert!(count < recognise::PATIENCE);
            feed.receive(&black, 80);
            count += 1;
        }
        // Some more were on their way.
        for i in 0..5 {
            feed.receive(&made.frame(i), 80);
        }
        assert_eq!(*lock(&feed.shared.latest), Ok(None));
    }

    /// Two cameras are plugged in, and the first is no use.
    #[test]
    fn the_next_camera_is_tried_if_one_is_no_use() {
        let made = small_camera();
        let busy = CameraError::Failed("in use".into());
        let not_thermal = CameraError::Unreadable("First".into());
        for (is_busy, has_other) in [(true, true), (true, false), (false, true), (false, false)] {
            let tried = Arc::new(Mutex::new(Vec::new()));
            let (seen, error) = (tried.clone(), busy.clone());
            let driver: Driver = Arc::new(move |feed| {
                // The system may ask for permission before anything is chosen.
                assert!(feed.is_wanted());
                let mut offers = vec![offer("First", &[(48, 64), (48, 66)])];
                if has_other {
                    offers.push(offer("Other", &[(40, 60)]));
                }
                let (i, size) = feed.choose(&offers).ok_or(CameraError::NotFound)?;
                lock(&seen).push(i);
                if i == 0 && is_busy {
                    return Err(error.clone());
                }
                let mut count = 0;
                while feed.is_wanted() {
                    match i {
                        0 => feed.receive(&vec![128; size.pixels() * 2], size.columns * 2),
                        _ => feed.receive(&made.frame(count), size.columns * 2),
                    }
                    count += 1;
                }
                Ok(())
            });
            let (wake, woken) = channel();
            let camera = Camera::start(driver, nothing(), move || {
                let _ = wake.send(());
            });
            woken.recv_timeout(WAIT).unwrap();
            let news = camera.take_latest();
            // A camera that does not start is not tried with its other pictures.
            let mut expected = vec![0; if is_busy { 1 } else { 2 }];
            expected.extend(has_other.then_some(1));
            assert_eq!(*lock(&tried), expected);
            if !has_other {
                let error = if is_busy { &busy } else { &not_thermal };
                assert_eq!(news.as_ref(), Err(error));
                continue;
            }
            let model = news.unwrap().unwrap().frame.model;
            assert_eq!((model.name.as_str(), model.confirmed), ("Other", false));
            assert_eq!(model.scale, Some(Scale::kelvin(10.0)));
        }
    }

    #[test]
    fn a_system_that_refuses_ends_the_search() {
        let failed = CameraError::Failed("no".into());
        for (error, chooses) in [
            (CameraError::NotAllowed, true),
            (CameraError::Rested, true),
            (failed, false),
        ] {
            let count = Arc::new(Mutex::new(0));
            let (answer, runs) = (error.clone(), count.clone());
            let driver: Driver = Arc::new(move |feed| {
                *lock(&runs) += 1;
                if chooses {
                    feed.choose(&[offer("New", &[(40, 60)]), offer("Other", &[(40, 60)])]);
                }
                Err(answer.clone())
            });
            assert_eq!(feed(nothing()).run(&driver), Err(error));
            assert_eq!(*lock(&count), 1);
        }
    }
}
