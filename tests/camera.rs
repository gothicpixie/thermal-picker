//! Needs the thermal camera plugged in, so it only runs when asked to:
//!
//!     cargo test --test camera -- --ignored --nocapture

use std::sync::Arc;
use std::time::{Duration, Instant};

use thermal_picker::camera::{Camera, Frame, driver};
use thermal_picker::model::Remembered;
use thermal_picker::temperatures::{Selection, Unit};

#[test]
#[ignore = "needs the camera"]
fn the_camera_sends_temperatures_that_hold_still() {
    let cameras = Remembered::load("/does/not/exist".into());
    let camera = Camera::start(driver().expect("no driver"), Arc::new(cameras), || ());
    let start = Instant::now();
    let average = |frame: &Frame| {
        let everything = Selection::everything(frame.model.size);
        let found = frame.temperatures().unwrap();
        let found = found.summary(everything, Unit::Fahrenheit);
        found.unwrap().average.temperature
    };
    let mut ready: Option<(Instant, f32)> = None;
    loop {
        // Over a minute if the camera was on a few seconds ago.
        assert!(start.elapsed() < Duration::from_secs(150), "never ready");
        std::thread::sleep(Duration::from_millis(5));
        let Some(sight) = camera.take_latest().unwrap() else {
            continue;
        };
        match ready {
            None if sight.warm_up >= 1.0 => {
                ready = Some((Instant::now(), average(&sight.frame)));
                println!("ready after {:.1?}", start.elapsed());
            }
            Some((since, first)) if since.elapsed() > Duration::from_secs(10) => {
                let last = average(&sight.frame);
                println!("average {first:.2} °F, ten seconds later {last:.2} °F");
                assert!((last - first).abs() < 2.0, "point it at a still scene");
                break;
            }
            _ => {}
        }
    }
}
