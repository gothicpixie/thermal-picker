//! The thermal camera itself, plugged into the computer by USB.
//!
//! To the computer it is a webcam with an unusual picture, 256 x 384. The top
//! half is what the camera shows, white hot. The bottom half holds the
//! temperature of each pixel in the top half.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::photo::{COLUMNS, ROWS};
use crate::temperatures::{Reading, Temperatures, Unit};

#[cfg(target_os = "macos")]
#[path = "camera/mac.rs"]
mod platform;
#[cfg(windows)]
#[path = "camera/windows.rs"]
mod platform;
#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    pub fn run(_: &super::Feed) -> Result<(), super::CameraError> {
        Err(super::CameraError::NotFound)
    }
}

/// Size of the picture that sets this camera apart from other webcams.
const WIDTH: usize = COLUMNS;
const HEIGHT: usize = ROWS * 2;

/// The camera sends temperatures in steps of 1/64 kelvin.
const STEPS: f32 = 64.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The picture, row by row. Black is 0.
    pub brightness: Vec<u8>,
    /// The temperatures as the camera sends them.
    pub raw: Vec<u16>,
}

impl Frame {
    /// Reads a YUYV picture whose rows start `stride` bytes apart. `None` if it
    /// is too small.
    pub fn from_yuyv(data: &[u8], stride: usize) -> Option<Self> {
        if stride < WIDTH * 2 || data.len() < stride * (HEIGHT - 1) + WIDTH * 2 {
            return None;
        }
        let rows = || {
            data.chunks(stride)
                .map(|row| row[..WIDTH * 2].as_chunks().0)
        };
        Some(Self {
            brightness: rows()
                .take(ROWS)
                .flat_map(|row| row.iter().map(|&[brightness, _]| brightness))
                .collect(),
            raw: rows()
                .skip(ROWS)
                .take(ROWS)
                .flat_map(|row| row.iter().map(|&bytes| u16::from_le_bytes(bytes)))
                .collect(),
        })
    }

    /// Just after it starts, the camera sends a black picture or noise.
    fn is_picture(&self) -> bool {
        if self.brightness.iter().all(|b| *b == self.brightness[0]) {
            return false;
        }
        let rows = self.raw.chunks(COLUMNS);
        let mut steps: Vec<u16> = rows
            .flat_map(|row| row.windows(2).map(|pair| pair[0].abs_diff(pair[1])))
            .collect();
        let middle = steps.len() / 2;
        let (_, median, _) = steps.select_nth_unstable(middle);
        f32::from(*median) < STEPS
    }

    pub fn temperatures(&self) -> Temperatures {
        measured(&self.raw)
    }
}

/// Temperatures from the numbers the camera sends. There must be one for every
/// pixel.
pub fn measured(raw: &[u16]) -> Temperatures {
    let celsius = |raw: &u16| f32::from(*raw) / STEPS - 273.15;
    let readings = raw.iter().map(|raw| Some(Reading::exactly(celsius(raw))));
    Temperatures::new(Unit::Celsius, readings.collect(), Vec::new())
}

/// Follows the camera until its temperatures can be trusted.
///
/// After it starts, the camera closes its shutter three times in 14 seconds to
/// calibrate itself. Until the third time, its temperatures are off by up to
/// 25 °F. While the shutter is closed it repeats the last frame.
#[derive(Default)]
struct WarmUp {
    last: Vec<u16>,
    /// How often in a row the same frame has come.
    repeats: u32,
    calibrations: u32,
    since_calibration: u32,
    pictures: u32,
    is_over: bool,
}

/// All in frames, of which there are 25 per second.
const SHUTTER_CLOSED: u32 = 5;
/// The first few frames after a calibration still have the old temperatures.
const AFTER_CALIBRATION: u32 = 25;
const USUAL_WARM_UP: f32 = 390.0;
/// In case a camera calibrates itself without repeating frames.
const LONGEST_WARM_UP: u32 = 1000;

impl WarmUp {
    /// Returns how far the warm-up is: 1 when it is over.
    fn follow(&mut self, frame: &Frame) -> f32 {
        if self.is_over {
            return 1.0;
        }
        if !frame.is_picture() {
            return 0.0;
        }
        self.pictures += 1;
        self.since_calibration += 1;
        if frame.raw == self.last {
            self.repeats += 1;
        } else {
            if self.repeats >= SHUTTER_CLOSED {
                self.calibrations += 1;
                self.since_calibration = 0;
            }
            self.repeats = 0;
            self.last.clone_from(&frame.raw);
        }
        let calibrated = self.calibrations >= 3 && self.since_calibration >= AFTER_CALIBRATION;
        self.is_over = calibrated || self.pictures >= LONGEST_WARM_UP;
        if self.is_over {
            return 1.0;
        }
        (self.pictures as f32 / USUAL_WARM_UP).min(0.95)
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
    Failed(String),
}

impl fmt::Display for CameraError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(
                f,
                "The thermal camera was not found. Plug it into this computer and try again."
            ),
            Self::NotAllowed if cfg!(windows) => write!(
                f,
                "Windows does not let this app use the camera. In Settings, open Privacy & \
                 security > Camera and switch on camera access for desktop apps."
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
            Self::Failed(reason) => write!(f, "The camera could not be started: {reason}"),
        }
    }
}

impl std::error::Error for CameraError {}

/// Runs a camera until it fails or the feed is no longer wanted.
pub type Driver = Arc<dyn Fn(&Feed) -> Result<(), CameraError> + Send + Sync>;

/// The real camera. `None` on systems the app cannot use it on.
pub fn driver() -> Option<Driver> {
    let is_supported = cfg!(any(target_os = "macos", windows));
    is_supported.then(|| Arc::new(platform::run) as Driver)
}

/// Where a driver delivers its frames.
#[derive(Clone)]
pub struct Feed {
    shared: Arc<Shared>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

struct Shared {
    latest: Mutex<Result<Option<Sight>, CameraError>>,
    warm_up: Mutex<WarmUp>,
    unwanted: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Feed {
    pub fn send(&self, frame: Frame) {
        let warm_up = lock(&self.shared.warm_up).follow(&frame);
        self.put(Ok(Some(Sight { frame, warm_up })));
    }

    pub fn is_wanted(&self) -> bool {
        !self.shared.unwanted.load(Ordering::Relaxed)
    }

    fn put(&self, news: Result<Option<Sight>, CameraError>) {
        *lock(&self.shared.latest) = news;
        (self.wake)();
    }
}

/// A running camera. Dropping it switches the camera off.
pub struct Camera {
    shared: Arc<Shared>,
}

impl Camera {
    /// `wake` is called whenever there is news.
    pub fn start(driver: Driver, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            latest: Mutex::new(Ok(None)),
            warm_up: Mutex::default(),
            unwanted: AtomicBool::new(false),
        });
        let feed = Feed {
            shared: shared.clone(),
            wake: Arc::new(wake),
        };
        std::thread::spawn(move || {
            if let Err(error) = driver(&feed) {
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
    use super::*;

    /// A YUYV picture with padded rows: brightness climbs from left to right,
    /// and so does the temperature, `step` at a time.
    fn yuyv(stride: usize, step: u16) -> Vec<u8> {
        let mut data = vec![0xEE; stride * HEIGHT];
        for (y, row) in data.chunks_mut(stride).enumerate() {
            for x in 0..WIDTH {
                let raw = 19_000 + (x % 2) as u16 * step + y as u16;
                let pair = if y < ROWS {
                    [x as u8, 128]
                } else {
                    raw.to_le_bytes()
                };
                row[x * 2..x * 2 + 2].copy_from_slice(&pair);
            }
        }
        data
    }

    #[test]
    fn frames_are_read_from_either_half() {
        for stride in [512, 576] {
            let data = yuyv(stride, 10);
            let frame = Frame::from_yuyv(&data, stride).unwrap();
            assert_eq!(frame.brightness.len(), COLUMNS * ROWS);
            assert_eq!(frame.brightness[COLUMNS + 7], 7);
            assert_eq!(frame.raw[0], 19_000 + ROWS as u16);
            assert_eq!(frame.raw[COLUMNS * 2 + 1], 19_010 + ROWS as u16 + 2);
            let reading = frame.temperatures().at(1, 2, Unit::Celsius).unwrap();
            assert!((reading.temperature - (19_204.0 / 64.0 - 273.15)).abs() < 0.001);
            assert_eq!(Frame::from_yuyv(&data[..data.len() - stride], stride), None);
        }
        assert_eq!(Frame::from_yuyv(&[0; 400_000], 256), None);
    }

    #[test]
    fn black_and_noisy_frames_are_not_pictures() {
        let frame = |step| Frame::from_yuyv(&yuyv(512, step), 512).unwrap();
        assert!(frame(10).is_picture());
        assert!(!frame(400).is_picture());
        let black = Frame {
            brightness: vec![0; COLUMNS * ROWS],
            ..frame(10)
        };
        assert!(!black.is_picture());
    }

    #[test]
    fn the_warm_up_ends_after_the_third_calibration() {
        let frame = |i: u16| {
            let mut frame = Frame::from_yuyv(&yuyv(512, 10), 512).unwrap();
            frame.raw[0] = i;
            frame
        };
        let mut warm_up = WarmUp::default();
        let mut follow = |first: u16, frames: u16, repeats: u16| {
            let moving = (first..first + frames).map(&frame);
            let closed = (0..repeats).map(|_| frame(first + frames - 1));
            let progress = moving.chain(closed).map(|frame| warm_up.follow(&frame));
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
        assert!((0..999).all(|i| warm_up.follow(&frame(i)) < 1.0));
        assert_eq!(warm_up.follow(&frame(1000)), 1.0);
    }

    #[test]
    fn dropping_the_camera_ends_its_driver() {
        let (done, is_done) = std::sync::mpsc::channel();
        let driver: Driver = Arc::new(move |feed| {
            while feed.is_wanted() {
                std::thread::yield_now();
            }
            done.send(()).unwrap();
            Ok(())
        });
        let camera = Camera::start(driver, || ());
        assert_eq!(camera.take_latest(), Ok(None));
        drop(camera);
        is_done
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
    }

    #[test]
    fn errors_reach_the_window() {
        let (wake, woken) = std::sync::mpsc::channel();
        let driver: Driver = Arc::new(|_| Err(CameraError::NotFound));
        let camera = Camera::start(driver, move || wake.send(()).unwrap());
        woken
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert_eq!(camera.take_latest(), Err(CameraError::NotFound));
    }
}
