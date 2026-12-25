//! Uses the window the way a person would: drops photos, clicks and types.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::epaint::MarginF32;
use eframe::egui::{
    DroppedFile, Event, Key, Modifiers, OutputCommand, PointerButton, Pos2, Rect, SafeAreaInsets,
    TouchDeviceId, TouchId, TouchPhase, Vec2, vec2,
};
use egui_kittest::{Harness, kittest::NodeT, kittest::Queryable};
use thermal_picker::app::{App, Outside};
use thermal_picker::camera::{CameraError, Driver, Offer};
use thermal_picker::temperatures::Size;
use thermal_picker::update::{self, UpdateError};

fn photo(name: &str) -> PathBuf {
    let path = format!("{}/tests/photos/{name}.jpg", env!("CARGO_MANIFEST_DIR"));
    PathBuf::from(path)
}

/// An empty folder for the running test.
fn folder() -> PathBuf {
    let test = std::thread::current().name().unwrap().replace("::", "-");
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn window() -> Harness<'static, App> {
    window_in(&folder(), Arc::new(|_| Err(CameraError::NotFound)))
}

fn window_in(folder: &Path, camera: Driver) -> Harness<'static, App> {
    window_with(folder, camera, Arc::new(|| Err(UpdateError::Offline)))
}

fn window_with(folder: &Path, camera: Driver, updates: update::Fetch) -> Harness<'static, App> {
    let outside = Outside {
        is_phone: false,
        camera: Some(camera),
        photos: folder.join("photos"),
        work: folder.join("work"),
        updates: Some(updates),
    };
    Harness::builder()
        .with_size(vec2(1240.0, 780.0))
        .build_eframe(|cc| App::new(&cc.egui_ctx, outside))
}

/// The app on a phone whose screen is `covered` at the edges.
fn phone(size: Vec2, covered: MarginF32) -> Harness<'static, App> {
    phone_in(&folder(), size, covered, None)
}

fn phone_in(
    folder: &Path,
    size: Vec2,
    covered: MarginF32,
    camera: Option<Driver>,
) -> Harness<'static, App> {
    let outside = Outside {
        is_phone: true,
        camera,
        photos: folder.join("photos"),
        work: folder.join("work"),
        updates: None,
    };
    let mut phone = Harness::builder()
        .with_size(size)
        .build_eframe(|cc| App::new(&cc.egui_ctx, outside));
    cover(&mut phone, covered);
    phone
}

fn cover(phone: &mut Harness<App>, covered: MarginF32) {
    phone.input_mut().safe_area_insets = Some(SafeAreaInsets(covered));
    phone.run();
}

/// A finger touches the middle of this for a moment.
fn tap(phone: &mut Harness<App>, at: Pos2) {
    for phase in [TouchPhase::Start, TouchPhase::End] {
        phone.event(Event::Touch {
            device_id: TouchDeviceId(1),
            id: TouchId(1),
            phase,
            pos: at,
            force: None,
        });
        let pressed = phase == TouchPhase::Start;
        if pressed {
            phone.event(Event::PointerMoved(at));
        }
        phone.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        if !pressed {
            phone.event(Event::PointerGone);
        }
        phone.step();
    }
    phone.run();
}

fn width_of(window: &Harness<App>, name: &str) -> f32 {
    window.get_by_label(name).rect().width()
}

fn click_button(window: &mut Harness<App>, name: &str) {
    window.get_by_role_and_label(Role::Button, name).click();
    window.step();
    window.step();
}

/// While the camera is on, the window never stops redrawing.
fn wait_for(window: &mut Harness<App>, text: &str) {
    let start = Instant::now();
    while window.query_by_label_contains(text).is_none() {
        assert!(start.elapsed() < Duration::from_secs(20), "no {text}");
        std::thread::sleep(Duration::from_millis(2));
        window.step();
    }
}

fn drop_file(window: &mut Harness<App>, path: &Path) {
    window.input_mut().dropped_files.push(DroppedFile {
        path: Some(path.into()),
        ..Default::default()
    });
    window.run();
}

fn click_cell(window: &mut Harness<App>, column: f32, row: f32) {
    click_cell_with(window, column, row, Modifiers::NONE);
}

fn click_cell_with(window: &mut Harness<App>, column: f32, row: f32, modifiers: Modifiers) {
    click_share(
        window,
        (column + 0.5) / 256.0,
        (row + 0.5) / 192.0,
        modifiers,
    );
}

/// Clicks this far across and down a photo of any shape.
fn click_share(window: &mut Harness<App>, across: f32, down: f32, modifiers: Modifiers) {
    let area = window.get_by_label("Photo").rect();
    let at = area.min + vec2(across, down) * area.size();
    window.event_modifiers(Event::PointerMoved(at), modifiers);
    for pressed in [true, false] {
        let button = Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        window.event_modifiers(button, modifiers);
    }
    window.run();
}

fn drag(window: &mut Harness<App>, from: (f32, f32), to: (f32, f32)) {
    let area = window.get_by_label("Photo").rect();
    let at = |(column, row): (f32, f32)| {
        area.min + vec2(column + 0.5, row + 0.5) * (area.width() / 256.0)
    };
    window.hover_at(at(from));
    window.drag_at(at(from));
    window.run();
    for step in 1..=4 {
        let along = step as f32 / 4.0;
        window.hover_at(at(from).lerp(at(to), along));
        window.run();
    }
    window.drop_at(at(to));
    window.run();
}

#[test]
fn clicking_a_photo_reads_its_temperature() {
    let mut window = window();
    window.get_by_role_and_label(Role::Button, "Open a photo");
    drop_file(&mut window, &photo("room"));
    window.get_by_label_contains("Check passed.");

    // From truth.json: 79.085 °F at 149, 53.
    click_cell(&mut window, 149.0, 53.0);
    window.get_by_label("79.1 °F");
    window.get_by_label("Show in °C").click();
    window.run();
    window.get_by_label("26.2 °C");
}

#[test]
fn spots_can_be_added_moved_and_removed() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    click_cell(&mut window, 20.0, 20.0);
    click_cell(&mut window, 149.0, 53.0);
    window.get_by_label("Spot 2: 79.1 °F");
    // 37 pixels up, to where truth.json says 76.335 °F.
    for _ in 0..3 {
        window.key_press_modifiers(Modifiers::SHIFT, Key::ArrowUp);
        window.run();
    }
    for _ in 0..7 {
        window.key_press(Key::ArrowUp);
        window.run();
    }
    window.get_by_label("Spot 2: 76.3 °F");

    // Clicking next to a spot selects it instead of adding another.
    click_cell(&mut window, 21.0, 19.0);
    window.get_by_label("Spot 1");
    assert!(window.query_by_label_contains("Spot 3:").is_none());

    window.key_press(Key::Delete);
    window.run();
    assert!(window.query_by_label("Spot 1").is_none());
    window.get_by_label("Remove spot 2").click();
    window.run();
    window.get_by_label_contains("Click the photo to read");
}

#[test]
fn a_click_may_take_its_time() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    // Held for a while on one pixel, outside and then inside a box.
    let area = window.get_by_label("Photo").rect();
    let at = area.min + vec2(149.5, 53.5) * (area.width() / 256.0);
    window.drag_at(at);
    window.run_steps(1);
    // Without any movement, the window is not even redrawn.
    window.input_mut().time = Some(100.0);
    window.drop_at(at);
    window.run();
    window.get_by_label("79.1 °F");
    drag(&mut window, (190.0, 100.0), (250.0, 180.0));
    drag(&mut window, (220.0, 140.0), (220.0, 140.0));
    window.get_by_label_contains("Spot 2: ");
    window.get_by_label("61 × 81 px");
    // Away and back again is a drag, not a click.
    let area = window.get_by_label("Photo").rect();
    let at = |column: f32| area.min + vec2(column, 20.0) * (area.width() / 256.0);
    window.hover_at(at(30.5));
    window.drag_at(at(30.5));
    for column in [50.5, 30.5] {
        window.hover_at(at(column));
        window.run();
    }
    window.drop_at(at(30.5));
    window.run();
    assert!(window.query_by_label_contains("Spot 3: ").is_none());
}

#[test]
fn a_narrow_window_has_everything_too() {
    let mut window = window();
    window.set_size(vec2(390.0, 844.0));
    window.run();
    window.get_by_role_and_label(Role::Button, "Open a photo");
    drop_file(&mut window, &photo("room"));
    assert!(width_of(&window, "Photo") > 350.0);
    click_cell(&mut window, 149.0, 53.0);
    window.get_by_label("79.1 °F");
    drag(&mut window, (150.0, 100.0), (250.0, 170.0));
    window.get_by_label("101 × 71 px");
    window.get_by_role_and_label(Role::Button, "Export…");
    click_button(&mut window, "Take photo…");
    wait_for(&mut window, "The thermal camera was not found.");
}

/// An iPhone 17 held upright, below its clock and above its bottom edge.
const IPHONE: (Vec2, MarginF32) = (
    vec2(402.0, 874.0),
    MarginF32 {
        left: 0.0,
        right: 0.0,
        top: 62.0,
        bottom: 34.0,
    },
);

#[test]
fn a_phone_has_no_camera_and_nothing_to_paste() {
    let mut phone = phone(IPHONE.0, IPHONE.1);
    phone.get_by_role_and_label(Role::Button, "Open a photo");
    assert!(phone.query_by_label_contains("Paste").is_none());
    assert!(phone.query_by_label_contains("Take").is_none());
    assert!(phone.query_by_label_contains("Click").is_none());
    drop_file(&mut phone, &photo("room"));
    phone.get_by_label_contains("Tap the photo");
    assert!(phone.get_by_label("Show in °C").rect().top() > IPHONE.1.top);
    let export = phone.get_by_role_and_label(Role::Button, "Export…");
    assert!(export.rect().bottom() <= IPHONE.0.y - IPHONE.1.bottom);
}

#[test]
fn a_phone_with_a_camera_takes_photos() {
    let folder = folder();
    let (size, covered) = IPHONE;
    let mut phone = phone_in(&folder, size, covered, Some(HT_203H.driver()));
    phone.get_by_role_and_label(Role::Button, "Take photo…");
    click_button(&mut phone, "Take a photo");
    wait_for(&mut phone, KNOWN_CAMERA);
    // What the camera sees is on the screen.
    phone.get_by_label("Camera");
    click_button(&mut phone, "Take photo");
    phone.run();
    phone.get_by_label("Photo");
    phone.get_by_label_contains("Saved in");
    assert_eq!(std::fs::read_dir(folder.join("photos")).unwrap().count(), 1);
}

#[test]
fn a_phone_shares_the_original_with_its_temperatures() {
    let folder = folder();
    let (size, covered) = IPHONE;
    let mut phone = phone_in(&folder, size, covered, Some(HT_203H.driver()));
    let share = |phone: &Harness<App>| {
        let share = phone.get_by_role_and_label(Role::Button, "Share original…");
        !share.accesskit_node().is_disabled()
    };
    assert!(!share(&phone));
    click_button(&mut phone, "Take a photo");
    wait_for(&mut phone, KNOWN_CAMERA);
    click_button(&mut phone, "Take photo");
    phone.run();
    assert!(share(&phone));
    let saved = std::fs::read_dir(folder.join("photos")).unwrap().next();
    let saved = std::fs::read(saved.unwrap().unwrap().path()).unwrap();
    assert!(phone.state().original() == Some(&saved));
    click_button(&mut phone, "Share original…");
    phone.get_by_label_contains("Send it as a file.");

    // Photos from elsewhere stay as they are, too.
    let room = photo("room");
    drop_file(&mut phone, &room);
    assert!(phone.state().original() == Some(&std::fs::read(room).unwrap()));
    click_button(&mut phone, "Share original…");
    assert!(
        phone
            .query_by_label_contains("Send it as a file.")
            .is_none()
    );
}

#[test]
fn everything_fits_on_a_phone_held_sideways() {
    let covered = |left, right, top, bottom| MarginF32 {
        left,
        right,
        top,
        bottom,
    };
    for (size, covered) in [
        (vec2(640.0, 360.0), covered(0.0, 0.0, 24.0, 0.0)),
        (vec2(640.0, 360.0), covered(0.0, 40.0, 24.0, 0.0)),
        (vec2(800.0, 360.0), covered(32.0, 48.0, 24.0, 0.0)),
        (vec2(874.0, 402.0), covered(62.0, 62.0, 0.0, 21.0)),
    ] {
        let mut phone = phone_in(&folder(), size, covered, Some(HT_203H.driver()));
        let room = Rect::from_min_size(Pos2::ZERO, size) - covered;
        let check = |phone: &Harness<App>, labels: &[&str]| {
            let mut others: Vec<(&str, Rect)> = Vec::new();
            for label in labels {
                let area = phone.get_by_role_and_label(Role::Button, label).rect();
                assert!(room.contains_rect(area), "{label} at {area} on {size}");
                for (other, taken) in &others {
                    let shared = area.intersect(*taken);
                    let is_apart = shared.width() <= 0.5 || shared.height() <= 0.5;
                    assert!(is_apart, "{label} is on {other} on {size}");
                }
                others.push((label, area));
            }
        };
        let bar = ["Open", "Share original", "Export", "Take photo", "Settings"];
        check(&phone, &bar);
        check(&phone, &["Settings", "Open a photo", "Take a photo"]);
        click_button(&mut phone, "Take a photo");
        wait_for(&mut phone, KNOWN_CAMERA);
        check(&phone, &["Cancel", "Settings", "Export"]);
        let camera = phone.get_by_label("Camera").rect();
        assert!(room.contains_rect(camera) && camera.height() > room.height() * 0.6);
        let cancel = phone.get_by_role_and_label(Role::Button, "Cancel").rect();
        assert!(cancel.left() >= camera.right());
        let hint = phone.get_by_label_contains(KNOWN_CAMERA).rect();
        assert!(room.contains_rect(hint) && hint.left() >= camera.right());

        drop_file(&mut phone, &photo("room"));
        check(&phone, &bar);
        let shown = phone.get_by_label("Photo").rect();
        assert!(room.contains_rect(shown) && shown.height() > room.height() * 0.45);
        tap(&mut phone, shown.center());
        phone.get_by_label("Spot 1");
    }
}

#[test]
fn the_keyboard_does_not_turn_the_phone() {
    // A small phone and one that unfolds. With the keyboard, less than the width is
    // left of the height.
    for (size, keyboard) in [(vec2(360.0, 640.0), 290.0), (vec2(673.0, 841.0), 330.0)] {
        let covered = |bottom| MarginF32 {
            left: 0.0,
            right: 0.0,
            top: 24.0,
            bottom,
        };
        let mut phone = phone(size, covered(0.0));
        drop_file(&mut phone, &photo("room"));
        cover(&mut phone, covered(keyboard));
        phone.get_by_role_and_label(Role::Button, "Export…");
        // The readings are not beside it.
        let shown = phone.get_by_label("Photo").rect();
        assert!((shown.center().x - size.x / 2.0).abs() < 1.0, "{shown}");
    }
}

#[test]
fn the_hint_below_the_camera_fits_on_a_small_phone() {
    let size = vec2(360.0, 640.0);
    let mut phone = phone_in(&folder(), size, MarginF32::ZERO, Some(HT_203H.driver()));
    click_button(&mut phone, "Take a photo");
    wait_for(&mut phone, "is calibrating itself");
    let hint = phone.get_by_label_contains("is calibrating itself").rect();
    assert!(
        hint.height() > 20.0,
        "it takes two lines, as the longest one does"
    );
    assert!(hint.bottom() <= size.y - 4.0, "{hint}");
    let cancel = phone.get_by_role_and_label(Role::Button, "Cancel").rect();
    assert!(hint.top() >= cancel.bottom());
}

#[test]
fn tapping_two_spots_compares_them() {
    let mut phone = phone(IPHONE.0, IPHONE.1);
    drop_file(&mut phone, &photo("room"));
    let area = phone.get_by_label("Photo").rect();
    let at = |column: f32, row: f32| area.min + vec2(column, row) * (area.width() / 256.0);
    tap(&mut phone, at(149.5, 53.5));
    tap(&mut phone, at(60.5, 150.5));
    assert!(phone.query_by_label("Between spots").is_none());
    tap(&mut phone, at(149.5, 53.5));
    phone.get_by_label("Between spots");
}

#[test]
fn the_field_that_is_typed_in_stays_above_the_keyboard() {
    let (size, covered) = IPHONE;
    let mut phone = phone(size, covered);
    drop_file(&mut phone, &photo("room"));
    let field = |phone: &Harness<App>| {
        let field = phone.get_by_role_and_label(Role::TextInput, "Centre");
        (field.rect(), field.is_focused())
    };
    phone.get_by_label("Centre").scroll_to_me();
    phone.run();
    let at = field(&phone).0.center();
    tap(&mut phone, at);
    assert!(field(&phone).1);
    let keyboard = 336.0;
    phone.input_mut().safe_area_insets = Some(SafeAreaInsets(MarginF32 {
        bottom: keyboard,
        ..covered
    }));
    for _ in 0..5 {
        phone.step();
        // Without this, the keyboard would close again.
        assert!(phone.output().platform_output.ime.is_some());
    }
    let (area, is_focused) = field(&phone);
    assert!(is_focused);
    assert!(area.bottom() < size.y - keyboard, "{area:?}");
    // Typing replaces the number.
    phone.event(Event::Text("79.5".into()));
    phone.run();
    let field = phone.get_by_role_and_label(Role::TextInput, "Centre");
    assert_eq!(field.value().as_deref(), Some("79.5"));
    // Tapping the photo closes the keyboard.
    let at = phone.get_by_label("Photo").rect().center();
    tap(&mut phone, at);
    assert!(phone.output().platform_output.ime.is_none());
}

#[test]
fn messages_can_be_closed_and_good_news_leaves_by_itself() {
    let folder = folder();
    let mut window = window_in(&folder, Arc::new(|_| Err(CameraError::NotFound)));
    drop_file(&mut window, &photo("room"));
    let passes = |window: &mut Harness<App>, seconds: usize| {
        window.run();
        window.run_steps(seconds * 4); // Each step counts as a quarter of a second.
    };
    window.state_mut().export_to(&folder.join("result"));
    passes(&mut window, 5);
    window.get_by_label("Exported result.png and result.csv");
    passes(&mut window, 10);
    assert!(window.query_by_label_contains("Exported").is_none());

    drop_file(&mut window, Path::new("missing.jpg"));
    passes(&mut window, 60);
    window.get_by_label("missing.jpg could not be opened: the file is not there.");
    click_button(&mut window, "Close message");
    assert!(window.query_by_label_contains("missing.jpg").is_none());
}

#[test]
fn a_box_shows_its_highest_and_lowest_temperature() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    window.get_by_label_contains("Drag across the photo");
    drag(&mut window, (150.0, 20.0), (250.0, 90.0));
    window.get_by_label("101 × 71 px");
    // From truth.json: 75.92 to 80.086 °F.
    window.get_by_label("75.9 °F");
    window.get_by_label("80.1 °F");
    window.get_by_label("77.9 °F"); // The average is 77.926.
    window.get_by_label_contains("Click the photo to read"); // No spot was added.

    // Drag it from the inside onto the red mark: same size, new highest.
    drag(&mut window, (200.0, 50.0), (55.0, 145.0));
    window.get_by_label("101 × 71 px");
    window.get_by_label("89.7 °F");
    window.get_by_label("Pixels hidden by a mark or number are left out.");

    // It now covers 5, 115 to 105, 185. Pull its top left corner in.
    drag(&mut window, (5.0, 115.0), (80.0, 150.0));
    window.get_by_label("26 × 36 px");
    assert!(window.query_by_label("89.7 °F").is_none());

    // A click inside still reads a single pixel.
    click_cell(&mut window, 90.0, 170.0);
    window.get_by_label("Spot 1");
    window.get_by_label("26 × 36 px");
}

#[test]
fn several_boxes_can_be_compared() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    drag(&mut window, (150.0, 20.0), (250.0, 90.0));
    drag(&mut window, (140.0, 120.0), (199.0, 169.0));
    drag(&mut window, (60.0, 60.0), (41.0, 51.0)); // Backwards works too.
    for (name, size) in [
        ("A", "101 × 71 px"),
        ("B", "60 × 50 px"),
        ("C", "20 × 10 px"),
    ] {
        window.get_by_label(name);
        window.get_by_label(size);
    }

    // Resizing B leaves the others alone.
    drag(&mut window, (199.0, 169.0), (250.0, 190.0));
    window.get_by_label("111 × 71 px");
    window.get_by_label("101 × 71 px");
    window.get_by_label("20 × 10 px");
    // From truth.json, A and B: up to 80.086 and 80.159, both from 75.92 °F.
    assert_eq!(window.query_all_by_label("75.9 °F").count(), 2);
    let highest = ["80.1 °F", "80.2 °F"].map(|t| window.query_all_by_label(t).count());
    assert_eq!(highest.iter().sum::<usize>(), 2);

    window.get_by_label("Remove box A").click();
    window.run();
    assert!(window.query_by_label("101 × 71 px").is_none());
    window.get_by_label("B");
    drag(&mut window, (20.0, 100.0), (30.0, 105.0));
    window.get_by_label("D");
    window.get_by_label("Clear all boxes").click();
    window.run();
    window.get_by_label_contains("Drag across the photo");
}

#[test]
fn selected_spots_show_the_gradient_between_them() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    // From truth.json: 77.186 and 81.489 °F, 111 pixels apart.
    click_cell(&mut window, 20.0, 53.0);
    assert!(window.query_by_label("Gradient").is_none());
    click_cell_with(&mut window, 20.0, 164.0, Modifiers::SHIFT);
    window.get_by_label("1 to 2");
    window.get_by_label("+4.3 °F");
    window.get_by_label("0.04 °F/px");
    window.get_by_label("111 px");

    window.get_by_label("Show in °C").click();
    window.run();
    window.get_by_label("+2.4 °C");

    // Three selected spots make three pairs.
    click_cell_with(&mut window, 30.0, 53.0, Modifiers::COMMAND);
    for pair in ["1 to 2", "1 to 3", "2 to 3"] {
        window.get_by_label(pair);
    }
    click_cell_with(&mut window, 20.0, 164.0, Modifiers::SHIFT);
    window.get_by_label("1 to 3");
    assert!(window.query_by_label("1 to 2").is_none());

    // Spots moved onto the same pixel have no distance to divide by.
    window.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
    window.run();
    window.get_by_label("+0.0 °C");
    window.get_by_label("0 px");
    window.get_by_label("–");

    // A plain click goes back to a single spot.
    click_cell(&mut window, 20.0, 164.0);
    window.get_by_label("Spot 2");
    assert!(window.query_by_label("Gradient").is_none());
}

#[test]
fn spots_can_be_dragged_to_a_new_place() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    click_cell(&mut window, 20.0, 53.0);
    click_cell_with(&mut window, 200.0, 100.0, Modifiers::SHIFT);

    // From truth.json: 77.186 °F at 20, 53 and 81.489 °F at 20, 164.
    drag(&mut window, (200.0, 100.0), (20.0, 164.0));
    window.get_by_label("Spot 2: 81.5 °F");
    window.get_by_label("+4.3 °F"); // Both stay selected, and the line follows.
    window.get_by_label("111 px");
    window.get_by_label_contains("Drag across the photo"); // No box was drawn.

    // Grabbed off its middle, it moves by as much as the pointer does.
    drag(&mut window, (21.0, 54.0), (150.0, 54.0));
    window.get_by_label("Spot 1: 79.1 °F"); // 79.085 °F at 149, 53.
    window.get_by_label("Spot 1"); // The dragged spot is the one arrow keys move.

    // Dragging a spot that is not selected selects only that one.
    click_cell(&mut window, 230.0, 30.0);
    drag(&mut window, (20.0, 164.0), (20.0, 90.0));
    window.get_by_label("Spot 2");
    window.get_by_label("Spot 2: 77.1 °F"); // 77.133 °F at 20, 90.
    assert!(window.query_by_label("Gradient").is_none());

    // Inside a box, and past the photo's edge: the spot moves, the box stays.
    drag(&mut window, (5.0, 80.0), (60.0, 100.0));
    window.get_by_label("56 × 21 px");
    let readings = |window: &Harness<App>| {
        let labels = window.query_all_by_label_contains("°F");
        labels.filter_map(|label| label.value()).collect::<Vec<_>>()
    };
    drag(&mut window, (20.0, 90.0), (-30.0, 90.0));
    drag(&mut window, (0.0, 90.0), (20.0, 90.0));
    let before = readings(&window);
    window.get_by_label("Spot 2: 77.1 °F");
    window.get_by_label("56 × 21 px");

    // The box still moves on its own, leaving the spot behind.
    drag(&mut window, (45.0, 95.0), (45.0, 150.0));
    window.get_by_label("Spot 2: 77.1 °F");
    window.get_by_label("56 × 21 px");
    assert_ne!(readings(&window), before);
}

#[test]
fn printed_numbers_can_be_corrected() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    click_cell(&mut window, 149.0, 53.0);

    let retype = |window: &mut Harness<App>, text: &str| {
        window
            .get_by_role_and_label(Role::TextInput, "Hottest")
            .focus();
        window.run();
        window.key_press_modifiers(Modifiers::COMMAND, Key::A);
        window.key_press(Key::Backspace);
        window.run();
        if !text.is_empty() {
            window.event(Event::Text(text.into()));
            window.run();
        }
    };
    retype(&mut window, "");
    window.get_by_label("Type the hottest temperature from the photo.");
    window.get_by_label("no scale yet");
    window.get_by_label("Spot 1"); // Backspace in the field left the spot alone.
    retype(&mut window, "60");
    window.get_by_label("The hottest temperature must be above the coldest.");
    // 79.085 is 49.9 % of the way up from 68.5 to 89.7. The same share of the
    // way up to 100 is 84.23.
    retype(&mut window, "100,0");
    window.get_by_label("84.2 °F");
    window.get_by_label_contains("Compare the numbers above with the photo.");
}

#[test]
fn a_covered_pixel_gives_no_temperature_unless_it_is_printed() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    // On the green mark's left bracket, and then on the marked pixel itself.
    click_cell(&mut window, 102.0, 34.0);
    window.get_by_label("covered");
    click_cell(&mut window, 110.0, 42.0);
    window.get_by_label("68.5 °F");
}

#[test]
fn a_spot_too_hot_for_the_photo_is_explained() {
    let mut window = window();
    drop_file(&mut window, &photo("hotter_than_white"));
    window.get_by_label_contains("based on the centre temperature instead");
    assert!(window.query_by_label_contains("Check passed").is_none());
    // Beside the red mark, on the white spot around it.
    click_cell(&mut window, 194.0, 126.0);
    window.get_by_label_contains("≥ ");
    click_cell_with(&mut window, 20.0, 164.0, Modifiers::SHIFT);
    window.get_by_label_contains("≥ -");

    drop_file(&mut window, &photo("hotter_than_white_cold_centre"));
    window.get_by_label_contains("Other readings may be much too high");
    assert!(window.query_by_label_contains("Check passed").is_none());
}

#[test]
fn an_unusable_picture_is_explained_and_keeps_the_open_photo() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    let screenshot = Path::new(env!("CARGO_TARGET_TMPDIR")).join("screenshot.png");
    image::RgbImage::new(800, 900).save(&screenshot).unwrap();
    drop_file(&mut window, &screenshot);
    window.get_by_label_contains("screenshot.png: This picture is 800 x 900.");
    window.get_by_label("Photo");

    drop_file(&mut window, Path::new("missing.jpg"));
    window.get_by_label_contains("missing.jpg could not be opened");
}

#[test]
fn spots_boxes_and_corrections_are_there_the_next_time() {
    let folder = folder();
    let no_camera: Driver = Arc::new(|_| Err(CameraError::NotFound));
    let mut window = window_in(&folder, no_camera.clone());
    drop_file(&mut window, &photo("room"));
    click_cell(&mut window, 149.0, 53.0);
    drag(&mut window, (150.0, 20.0), (250.0, 90.0));
    let centre = window.get_by_role_and_label(Role::TextInput, "Centre");
    centre.focus();
    window.run();
    window.event(Event::Text("1".into()));
    window.run();
    let has_everything = |window: &Harness<App>| {
        window.get_by_label("Spot 1");
        window.get_by_label("79.1 °F");
        window.get_by_label("101 × 71 px");
        let centre = window.get_by_role_and_label(Role::TextInput, "Centre");
        centre.value().unwrap().contains('1') && centre.value().unwrap().len() == 5
    };
    assert!(has_everything(&window));

    // Another photo starts empty.
    drop_file(&mut window, &photo("black_hot"));
    assert!(window.query_by_label("Spot 1").is_none());
    drop(window);

    // The same photo under another name, after restarting the app.
    let renamed = folder.join("renamed.jpg");
    std::fs::copy(photo("room"), &renamed).unwrap();
    let mut window = window_in(&folder, no_camera.clone());
    drop_file(&mut window, &renamed);
    assert!(has_everything(&window));
    window.get_by_label("Remove spot 1").click();
    window.run();
    drop(window);

    let mut window = window_in(&folder, no_camera);
    drop_file(&mut window, &photo("room"));
    window.get_by_label("101 × 71 px");
    assert!(window.query_by_label("Spot 1").is_none());
}

/// A camera that sees 20 °C on the left, 0.25 °C more with every pixel to the
/// right.
#[derive(Clone, Copy)]
struct Pretend {
    name: &'static str,
    /// The picture, and as many rows with temperatures below it.
    size: Size,
    /// The number it sends for 0 °C, and for each degree.
    zero: f32,
    steps: f32,
}

const HT_203H: Pretend = Pretend {
    name: "USB Camera",
    size: Size::new(256, 192),
    zero: 273.15 * 64.0,
    steps: 64.0,
};

impl Pretend {
    /// Every `start` of the camera gives a slightly different picture.
    fn frame(self, start: usize, i: usize) -> Vec<u8> {
        let Size { columns, rows } = self.size;
        let pixels = (0..rows).flat_map(|_| 0..columns);
        let picture = pixels.clone().enumerate();
        let picture = picture.map(|(at, x)| if at == 0 { start * 20 } else { x });
        let picture = picture.flat_map(|brightness| [brightness as u8, 128]);
        let number = |x: usize| (self.zero + self.steps * (20.0 + 0.25 * x as f32)) as u16;
        let numbers = pixels.enumerate().map(|(at, x)| {
            // So that no two frames in a row are the same.
            let change = if at == 0 { i % 8 } else { 0 };
            number(x) + change as u16
        });
        picture.chain(numbers.flat_map(u16::to_le_bytes)).collect()
    }

    fn driver(self) -> Driver {
        self.counted(Arc::default(), Arc::default())
    }

    /// Counts how often it was switched on, and how often off.
    fn counted(self, on: Arc<AtomicUsize>, off: Arc<AtomicUsize>) -> Driver {
        Arc::new(move |feed| {
            let Size { columns, rows } = self.size;
            let offer = |device: &str, sizes: &[Size]| Offer {
                device: device.into(),
                sizes: sizes.to_vec(),
            };
            let offers = [
                offer("Webcam", &[Size::new(640, 480), Size::new(1280, 720)]),
                offer(self.name, &[Size::new(columns, rows * 2)]),
            ];
            assert_eq!(feed.choose(&offers), Some((1, offers[1].sizes[0])));
            on.fetch_add(1, Ordering::Relaxed);
            static STARTS: AtomicUsize = AtomicUsize::new(0);
            let start = STARTS.fetch_add(1, Ordering::Relaxed);
            let send = |i: usize| feed.receive(&self.frame(start, i), columns * 2);
            for _calibration in 0..3 {
                (0..30).for_each(send);
                (0..11).for_each(|_| send(29));
                std::thread::sleep(Duration::from_millis(30));
            }
            let mut i = 0;
            while feed.is_wanted() {
                send(i);
                i += 1;
                std::thread::sleep(Duration::from_millis(4));
            }
            off.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })
    }
}

#[test]
fn a_photo_taken_with_the_camera_keeps_its_temperatures() {
    let folder = folder();
    let (on, off) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let mut window = window_in(&folder, HT_203H.counted(on.clone(), off.clone()));
    click_button(&mut window, "Take photo…");
    wait_for(&mut window, "calibrating");
    // Not yet: the temperatures are still wrong.
    window
        .get_by_role_and_label(Role::Button, "Take photo")
        .click();
    window.step();
    window.get_by_label("Camera");
    wait_for(&mut window, "Aim the camera, then take the photo.");
    click_button(&mut window, "Take photo");
    window.run();
    window.get_by_label_contains("Saved in ");
    window.get_by_label("The camera measured the temperature of every pixel.");
    assert!(window.query_by_label("Printed on the photo").is_none());

    // 18762 / 64 - 273.15 is 20.01 °C. 100 pixels to the right it is 45.01 °C,
    // or 113.01 °F.
    click_cell(&mut window, 100.0, 50.0);
    window.get_by_label("113.0 °F");

    // The camera is still on, so the next photo needs no new start.
    click_button(&mut window, "Take photo…");
    wait_for(&mut window, "Aim the camera, then take the photo.");
    window.key_press(Key::Escape);
    window.step();
    window.run();
    window.get_by_label("113.0 °F");
    assert_eq!(
        (on.load(Ordering::Relaxed), off.load(Ordering::Relaxed)),
        (1, 0)
    );
    drop(window);
    let start = Instant::now();
    while off.load(Ordering::Relaxed) == 0 {
        assert!(start.elapsed() < Duration::from_secs(5), "still on");
        std::thread::sleep(Duration::from_millis(2));
    }

    // The file has it all, and so do the spots.
    let files = std::fs::read_dir(folder.join("photos")).unwrap();
    let files: Vec<PathBuf> = files.map(|file| file.unwrap().path()).collect();
    assert_eq!(files.len(), 1);
    let mut window = window_in(&folder, Arc::new(|_| Err(CameraError::NotFound)));
    drop_file(&mut window, &files[0]);
    window.get_by_label("113.0 °F");
    window.get_by_label("The camera measured the temperature of every pixel.");
}

#[test]
fn camera_problems_are_explained() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    click_button(&mut window, "Take photo…");
    wait_for(&mut window, "The thermal camera was not found.");
    window.get_by_label("Photo"); // Back to the photo.

    let unplugged: Driver = Arc::new(|_| Err(CameraError::Lost));
    let mut window = window_in(&folder(), unplugged);
    click_button(&mut window, "Take photo…");
    wait_for(&mut window, "The camera stopped sending.");
}

#[test]
fn an_export_has_the_picture_and_a_table() {
    let folder = folder();
    let mut window = window_in(&folder, Arc::new(|_| Err(CameraError::NotFound)));
    let original = folder.join("room, kitchen.png");
    image::open(photo("room")).unwrap().save(&original).unwrap();
    drop_file(&mut window, &original);
    click_cell(&mut window, 149.0, 53.0);
    click_cell_with(&mut window, 20.0, 164.0, Modifiers::SHIFT);
    drag(&mut window, (150.0, 20.0), (250.0, 90.0));

    window.state_mut().export_to(&folder.join("result"));
    window.run();
    window.get_by_label("Exported result.png and result.csv");
    let table = std::fs::read_to_string(folder.join("result.csv")).unwrap();
    let lines: Vec<&str> = table.split("\r\n").collect();
    // From truth.json: 79.085 and 81.489 °F, 170.2 pixels apart. The box has
    // 75.92 to 80.086 °F, 77.926 °F on average.
    for line in [
        "\u{feff}Photo,\"room, kitchen.png\"",
        "Note,Temperatures are estimated from the photo's brightness.",
        "Spot,Temperature (°F),Column,Row",
        "1,79.1,149,53",
        "2,81.5,20,164",
        "1 to 2,2.4,0.014,170.2",
        "Box,Highest (°F),Lowest (°F),Average (°F),Left,Top,Width,Height",
        "A,80.1,75.9,77.9,150,20,101,71",
    ] {
        assert!(lines.contains(&line), "no {line} in {table}");
    }
    let picture = image::open(folder.join("result.png")).unwrap().to_rgb8();
    assert_eq!(picture.dimensions(), (2560, 1920));
    // The box's yellow left side, halfway down.
    assert_eq!(picture.get_pixel(1500, 1100 / 2).0, [255, 210, 74]);

    // Never over the photo itself, or over a table nobody was asked about.
    let before = std::fs::read(&original).unwrap();
    window.state_mut().export_to(&original);
    window.run();
    window.get_by_label_contains("this is the original photo");
    assert_eq!(std::fs::read(&original).unwrap(), before);
    std::fs::write(folder.join("other.csv"), "mine").unwrap();
    window.state_mut().export_to(&folder.join("other.png"));
    window.run();
    window.get_by_label_contains("other.csv already exists");
    assert_eq!(std::fs::read(folder.join("other.csv")).unwrap(), b"mine");
}

fn take_photo(window: &mut Harness<App>, hint: &str) {
    click_button(window, "Take photo…");
    wait_for(window, hint);
    click_button(window, "Take photo");
    window.run();
}

/// The selected spot really is this warm.
fn type_real_temperature(window: &mut Harness<App>, text: &str) {
    let names = [1, 2, 3].map(|number| format!("Real temperature of spot {number}"));
    let mut names = names.iter();
    let field = names.find_map(|name| window.query_by_role_and_label(Role::TextInput, name));
    field.unwrap().focus();
    window.run();
    window.event(Event::Text(text.into()));
    window.run();
    click_button(window, "Use");
    window.run();
}

const NEW_CAMERA: &str = "Take a photo of something whose temperature you know.";
const KNOWN_CAMERA: &str = "Aim the camera, then take the photo.";

#[test]
fn a_new_camera_is_confirmed_with_one_temperature_and_remembered() {
    let folder = folder();
    let camera = Pretend {
        name: "Other camera",
        size: Size::new(160, 120),
        zero: 27_315.0,
        steps: 100.0,
    };
    let mut window = window_in(&folder, camera.driver());
    take_photo(&mut window, NEW_CAMERA);
    window.get_by_label_contains("“Other camera” is new to the app");
    window.get_by_label_contains("such as ice water at 32\u{a0}°F");
    // 40 pixels from the left it is 30 °C, or 86 °F.
    click_share(&mut window, 40.5 / 160.0, 0.5, Modifiers::NONE);
    window.get_by_label("86.0 °F");
    type_real_temperature(&mut window, "140");
    window.get_by_label_contains("say 86.0\u{a0}°F where 140.0\u{a0}°F was typed.");
    window.get_by_label("reads 86.0 °F");
    type_real_temperature(&mut window, "84,5");
    assert!(window.query_by_label("Remove known 140.0 °F").is_none());
    window.get_by_label_contains("The temperatures agree with the one that is known.");
    let export = folder.join("result");
    window.state_mut().export_to(&export);
    let table = std::fs::read_to_string(export.with_extension("csv")).unwrap();
    assert!(table.contains("Note,The temperatures agree with the one that is known.\r\n"));
    drop(window);

    let mut window = window_in(&folder, camera.driver());
    take_photo(&mut window, KNOWN_CAMERA);
    window.get_by_label_contains("its temperatures were checked before.");
    click_button(&mut window, "Forget this camera");
    window.get_by_label_contains("“Other camera” is new to the app");
    click_button(&mut window, "Take photo…");
    wait_for(&mut window, NEW_CAMERA);
}

#[test]
fn a_new_camera_without_degrees_learns_them_from_two_temperatures() {
    let folder = folder();
    let camera = Pretend {
        name: "Sensor",
        size: Size::new(200, 150),
        zero: 7000.0,
        steps: 31.0,
    };
    let mut window = window_in(&folder, camera.driver());
    take_photo(&mut window, NEW_CAMERA);
    window.get_by_label_contains("does not say what its numbers are in degrees");
    assert!(window.query_by_label("Whole photo").is_none());
    assert!(window.query_by_label("Brightness").is_none());
    window.get_by_label("Show in °C").click();
    window.run();
    let click = |window: &mut Harness<App>, column: f32| {
        click_share(window, (column + 0.5) / 200.0, 0.3, Modifiers::NONE);
    };
    click(&mut window, 20.0); // 25 °C.
    window.get_by_label("no scale yet");
    type_real_temperature(&mut window, "25");
    window.get_by_label_contains("One known temperature is not enough");
    window.get_by_label_contains("Add a spot at least 10\u{a0}°C warmer or colder.");
    click(&mut window, 180.0); // 65 °C.
    type_real_temperature(&mut window, "65");
    window.get_by_label_contains("The temperatures are worked out from the 2 that are known.");
    click(&mut window, 100.0);
    window.get_by_label("45.0 °C");
    window.get_by_label("Whole photo");
    window.get_by_label("Brightness");
    drop(window);

    let mut window = window_in(&folder, camera.driver());
    take_photo(&mut window, KNOWN_CAMERA);
    window.get_by_label("Show in °C").click();
    window.run();
    click(&mut window, 100.0);
    window.get_by_label("45.0 °C");
}

#[test]
fn a_grey_photo_from_another_app_is_read_with_two_temperatures() {
    let folder = folder();
    // Taller than wide, and darker where it is warmer: 0 °C at the top and 100 °C
    // at the bottom.
    let other = folder.join("other.png");
    let grey = |_, y: u32| image::Luma([(240 - y * 200 / 639) as u8]);
    image::GrayImage::from_fn(480, 640, grey)
        .save(&other)
        .unwrap();
    let no_camera: Driver = Arc::new(|_| Err(CameraError::NotFound));
    let mut window = window_in(&folder, no_camera.clone());
    drop_file(&mut window, &other);
    window.get_by_label_contains("This photo does not say how warm anything is.");
    window.get_by_label("Show in °C").click();
    window.run();
    let area = window.get_by_label("Photo").rect();
    assert!((area.height() / area.width() - 4.0 / 3.0).abs() < 0.02);
    for (down, text) in [(0.1, "10"), (0.8, "80")] {
        click_share(&mut window, 0.5, down, Modifiers::NONE);
        type_real_temperature(&mut window, text);
    }
    click_share(&mut window, 0.2, 0.5, Modifiers::NONE);
    let reads_50 = |window: &Harness<App>| {
        let near = (490..=510).map(|tenths| format!("Spot 3: {}.{} °C", tenths / 10, tenths % 10));
        near.into_iter()
            .any(|text| window.query_by_label(&text).is_some())
    };
    assert!(reads_50(&window));
    // Its brightness is all there is to go by.
    assert!(window.query_by_label("Brightness").is_none());
    window.state_mut().export_to(&folder.join("result"));
    let picture = image::open(folder.join("result.png")).unwrap();
    assert!(picture.height() == 2560 && picture.width().abs_diff(1920) < 3);
    drop(window);

    let mut window = window_in(&folder, no_camera);
    drop_file(&mut window, &other);
    window.get_by_label("Show in °C").click();
    window.run();
    assert!(reads_50(&window));
    click_button(&mut window, "Remove known 80.0 °C");
    window.get_by_label_contains("One known temperature is not enough");
}

#[test]
fn a_photo_from_a_handheld_camera_needs_no_help() {
    let folder = folder();
    let mut window = window_in(&folder, Arc::new(|_| Err(CameraError::NotFound)));
    let photo = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved/flir.jpg");
    drop_file(&mut window, &photo);
    // Close to the hottest place, at 81.56 °C.
    click_share(&mut window, 25.5 / 96.0, 31.5 / 72.0, Modifiers::NONE);
    window.run();
    window.get_by_label("178.8 °F");
    window.get_by_label_contains(
        "The FLIR E5 measured the temperature of every pixel, set to an emissivity of 0.95.",
    );
    assert!(window.query_by_label("Known temperatures").is_none());

    // The spot is still there the next time.
    drop(window);
    let mut window = window_in(&folder, Arc::new(|_| Err(CameraError::NotFound)));
    drop_file(&mut window, &photo);
    window.get_by_label("178.8 °F");

    // The camera could not measure the last ten rows.
    let mut file = std::fs::read(photo.with_file_name("infiray.irg")).unwrap();
    let start = 128 + 96 * 72;
    file[start + 96 * 62 * 2..start + 96 * 72 * 2].fill(0);
    let other = folder.join("photo.irg");
    std::fs::write(&other, file).unwrap();
    drop_file(&mut window, &other);
    click_share(&mut window, 0.5, 67.5 / 72.0, Modifiers::NONE);
    window.run();
    window.get_by_label("no reading");
    window.get_by_label_contains("The camera could not measure this pixel.");

    std::fs::write(&other, b"\xca\xac and nothing else").unwrap();
    drop_file(&mut window, &other);
    window.get_by_label_contains("photo.irg is not a photo this app can read, or it is damaged.");
}

/// What the fields for the brightness say, black first.
fn black_and_white(window: &Harness<App>, unit: &str) -> [String; 2] {
    ["Black", "White"].map(|name| {
        let name = format!("{name} ({unit})");
        let field = window.get_by_role_and_label(Role::TextInput, &name);
        field.value().unwrap()
    })
}

fn type_brightness(window: &mut Harness<App>, name: &str, text: &str) {
    window.get_by_role_and_label(Role::TextInput, name).focus();
    window.run();
    window.key_press_modifiers(Modifiers::COMMAND, Key::A);
    window.event(Event::Text(text.into()));
    window.run();
}

/// How bright a place in the exported picture is.
fn brightness(window: &mut Harness<App>, folder: &Path, across: f32, down: f32) -> u8 {
    window.state_mut().export_to(&folder.join("result.png"));
    let picture = image::open(folder.join("result.png")).unwrap().to_luma8();
    let at = |share: f32, size: u32| (share * size as f32) as u32;
    let pixel = picture.get_pixel(at(across, picture.width()), at(down, picture.height()));
    pixel.0[0]
}

#[test]
fn the_brightness_can_be_set() {
    let folder = folder();
    let mut window = window_in(&folder, Arc::new(|_| Err(CameraError::NotFound)));
    let photo = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved/flir.jpg");
    drop_file(&mut window, &photo);
    window.get_by_label("Show in °C").click();
    window.run();
    // The hottest place has 81.56 °C.
    let hottest = (25.5 / 96.0, 31.5 / 72.0);
    let look = |window: &mut Harness<App>| brightness(window, &folder, hottest.0, hottest.1);
    let automatic = black_and_white(&window, "°C");
    assert!(look(&mut window) > 250);
    let table = |folder: &Path| std::fs::read_to_string(folder.join("result.csv")).unwrap();
    assert!(!table(&folder).contains("In the picture"));
    assert!(window.query_by_label("Automatic brightness").is_none());

    // Black is above white until both are typed.
    type_brightness(&mut window, "Black (°C)", "100");
    window.key_press(Key::Enter);
    window.run();
    window.get_by_label("White has to be at least 0.1\u{a0}°C warmer than black.");
    assert!(look(&mut window) > 250);
    type_brightness(&mut window, "White (°C)", "200,0");
    // Leaving the field is enough.
    window.get_by_label("Show in °F").click();
    window.run();
    assert!(window.query_by_label_contains("White has to").is_none());
    assert_eq!(black_and_white(&window, "°F"), ["212.0", "392.0"]);
    assert_eq!(look(&mut window), 0);
    window.get_by_label("Show in °C").click();
    window.run();
    for (name, text) in [("Black (°C)", "0"), ("White (°C)", "100")] {
        type_brightness(&mut window, name, text);
        window.key_press(Key::Enter);
        window.run();
    }
    assert!(look(&mut window).abs_diff(208) < 3);
    let note = "Note,\"In the picture, 0.0 °C and colder is black, and 100.0 °C and warmer is \
                white.\"\r\n";
    assert!(table(&folder).contains(note));

    // 20.025 °C is 68.045 °F, and shown as 68.0.
    for (name, text) in [("Black (°C)", "20.025"), ("White (°C)", "30")] {
        type_brightness(&mut window, name, text);
        window.key_press(Key::Enter);
        window.run();
    }
    window.get_by_label("Show in °F").click();
    window.run();
    type_brightness(&mut window, "White (°F)", "68.1");
    window.key_press(Key::Enter);
    window.run();
    assert!(window.query_by_label_contains("White has to").is_none());
    assert_eq!(black_and_white(&window, "°F"), ["68.0", "68.1"]);
    for (name, text) in [("White (°F)", "212"), ("Black (°F)", "32")] {
        type_brightness(&mut window, name, text);
        window.key_press(Key::Enter);
        window.run();
    }
    window.get_by_label("Show in °C").click();
    window.run();

    // Nonsense changes nothing, and Escape takes it back.
    for (text, problem) in [
        ("warm", "Type a number for black and for white."),
        ("9999", "Nothing can be that cold or that hot."),
    ] {
        type_brightness(&mut window, "White (°C)", text);
        window.key_press(Key::Enter);
        window.run();
        window.get_by_label(problem);
        type_brightness(&mut window, "White (°C)", "7");
        window.key_press(Key::Escape);
        window.run();
        assert!(window.query_by_label(problem).is_none());
        assert_eq!(black_and_white(&window, "°C"), ["0.0", "100.0"]);
    }

    // It is there the next time.
    drop(window);
    let mut window = window_in(&folder, Arc::new(|_| Err(CameraError::NotFound)));
    drop_file(&mut window, &photo);
    assert_eq!(black_and_white(&window, "°F"), ["32.0", "212.0"]);
    assert!(look(&mut window).abs_diff(208) < 3);
    click_button(&mut window, "Automatic brightness");
    window.run();
    window.get_by_label("Show in °C").click();
    window.run();
    assert_eq!(black_and_white(&window, "°C"), automatic);
    assert!(look(&mut window) > 250);
}

#[test]
fn the_brightness_can_be_dragged() {
    let folder = folder();
    let mut window = window_in(&folder, HT_203H.driver());
    take_photo(&mut window, KNOWN_CAMERA);
    window.get_by_label("Show in °C").click();
    window.run();
    // From 20 °C on the left to 83.75 °C on the right.
    let numbers = |window: &Harness<App>| {
        black_and_white(window, "°C").map(|text| text.parse::<f32>().unwrap())
    };
    let before = numbers(&window);
    assert!(before[0] < 21.0 && before[1] > 83.0);
    let place = |window: &Harness<App>, name: &str| window.get_by_label(name).rect().center();
    let pull = |window: &mut Harness<App>, name: &str, by: f32| {
        let from = place(window, name);
        window.hover_at(from);
        window.drag_at(from);
        window.run();
        for step in 1..=5 {
            window.hover_at(from + vec2(by * step as f32 / 5.0, 0.0));
            window.run();
        }
        window.drop_at(from + vec2(by, 0.0));
        window.run();
    };
    // Pressing alone changes nothing.
    pull(&mut window, "Black handle", 0.0);
    assert!(window.query_by_label("Automatic brightness").is_none());

    let width = place(&window, "White handle").x - place(&window, "Black handle").x;
    pull(&mut window, "Black handle", width / 2.0);
    let [black, white] = numbers(&window);
    assert!((black - 52.0).abs() < 2.0 && white == before[1], "{black}");
    // Left of the middle is black, and the right side still climbs to white.
    assert_eq!(brightness(&mut window, &folder, 0.4, 0.3), 0);
    let bright = brightness(&mut window, &folder, 0.75, 0.3);
    assert!((100..160).contains(&bright), "{bright}");

    // An export with the keyboard does not wait for the end of a drag.
    let from = place(&window, "White handle");
    window.hover_at(from);
    window.drag_at(from);
    window.run();
    window.hover_at(from - vec2(20.0, 0.0));
    window.run();
    let export = |window: &mut Harness<App>| {
        window.state_mut().export_to(&folder.join("drag.png"));
        image::open(folder.join("drag.png")).unwrap()
    };
    let during = export(&mut window);
    window.drop_at(from - vec2(20.0, 0.0));
    window.run();
    assert!(during == export(&mut window));
    pull(&mut window, "White handle", 20.0);

    // They never pass each other, and can be pulled apart again.
    pull(&mut window, "White handle", -width * 2.0);
    let [black, white] = numbers(&window);
    assert!((white - black - 0.1).abs() < 0.06, "{black} to {white}");
    pull(&mut window, "White handle", width * 2.0);
    pull(&mut window, "Black handle", -width * 2.0);
    let [black, white] = numbers(&window);
    assert!((black - 20.0).abs() < 0.1 && (white - 83.75).abs() < 0.1);

    // Dragging one uses what was just typed for the other.
    type_brightness(&mut window, "Black (°C)", "30");
    pull(&mut window, "White handle", -width / 4.0);
    let [black, white] = numbers(&window);
    assert!(
        black == 30.0 && (white - 68.0).abs() < 2.0,
        "{black} to {white}"
    );
    assert_eq!(brightness(&mut window, &folder, 0.12, 0.3), 0);

    // One that was typed far outside is as easy to bring back.
    type_brightness(&mut window, "White (°C)", "500");
    window.key_press(Key::Enter);
    window.run();
    pull(&mut window, "White handle", -width / 2.0);
    let white = numbers(&window)[1];
    assert!((240.0..290.0).contains(&white), "{white}");
    drop(window);

    // Not of a photo that only has a brightness.
    let mut window = window_in(&folder, HT_203H.driver());
    drop_file(&mut window, &photo("room"));
    assert!(window.query_by_label("Brightness").is_none());
}

#[test]
fn a_finger_sets_the_brightness_and_still_scrolls() {
    let mut phone = phone(IPHONE.0, IPHONE.1);
    let photo = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved/flir.jpg");
    drop_file(&mut phone, &photo);
    phone.get_by_label("Black handle").scroll_to_me();
    phone.run();
    let swipe = |phone: &mut Harness<App>, from: Pos2, by: Vec2| {
        for step in 0..=6 {
            let at = from + by * (step.min(5) as f32 / 5.0);
            let phase = match step {
                0 => TouchPhase::Start,
                6 => TouchPhase::End,
                _ => TouchPhase::Move,
            };
            phone.event(Event::Touch {
                device_id: TouchDeviceId(1),
                id: TouchId(1),
                phase,
                pos: at,
                force: None,
            });
            phone.event(Event::PointerMoved(at));
            if phase != TouchPhase::Move {
                phone.event(Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed: phase == TouchPhase::Start,
                    modifiers: Modifiers::NONE,
                });
            }
            phone.step();
        }
        phone.event(Event::PointerGone);
        phone.run();
    };
    let before = black_and_white(&phone, "°F");
    let (black, white) = (
        phone.get_by_label("Black handle"),
        phone.get_by_label("White handle"),
    );
    let (black, white) = (black.rect().center(), white.rect().center());
    // Between the two there is nothing to drag.
    swipe(&mut phone, black.lerp(white, 0.5), vec2(0.0, 60.0));
    assert_eq!(black_and_white(&phone, "°F"), before);
    let moved = phone.get_by_label("Black handle").rect().center().y - black.y;
    assert!(moved > 30.0, "{moved}");
    // A finger is not exact.
    let near = phone.get_by_label("Black handle").rect().center() + vec2(14.0, 0.0);
    swipe(&mut phone, near, vec2(100.0, 3.0));
    let after = black_and_white(&phone, "°F");
    assert!(after[0] != before[0] && after[1] == before[1]);
}

#[test]
fn the_unit_can_be_the_same_for_every_photo() {
    let folder = folder();
    let no_camera = || -> Driver { Arc::new(|_| Err(CameraError::NotFound)) };
    let mut window = window_in(&folder, no_camera());
    drop_file(&mut window, &photo("room"));
    click_cell(&mut window, 149.0, 53.0);
    window.get_by_label("79.1 °F");

    click_button(&mut window, "Settings");
    assert!(window.query_by_label("Photo").is_none());
    // Keys do nothing to a photo that is out of sight.
    window.key_press(Key::Delete);
    window.run();
    window.get_by_label("Always use °C").click();
    window.run();
    click_button(&mut window, "Done");
    window.run();
    window.get_by_label("26.2 °C");

    // For this photo only.
    window.get_by_label("Show in °F").click();
    window.run();
    window.get_by_label("79.1 °F");
    drop_file(&mut window, &photo("room"));
    window.get_by_label("26.2 °C");

    let mut window = window_in(&folder, no_camera());
    drop_file(&mut window, &photo("room"));
    window.get_by_label("26.2 °C");
    window.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    window.run();
    window.get_by_label("Automatic unit").click();
    window.run();
    window.key_press(Key::Escape);
    window.run();
    window.get_by_label("79.1 °F");
    // Opening a photo closes the settings too.
    click_button(&mut window, "Settings");
    drop_file(&mut window, &photo("room"));
    window.get_by_label("79.1 °F");
}

type Answer = Result<Vec<u8>, UpdateError>;

/// Stands in for GitHub. It answers once per message sent to it, and counts how often
/// it was asked.
fn github() -> (update::Fetch, mpsc::Sender<Answer>, Arc<AtomicUsize>) {
    let (send, answers) = mpsc::channel();
    let (answers, asked) = (
        std::sync::Mutex::new(answers),
        Arc::new(AtomicUsize::new(0)),
    );
    let count = asked.clone();
    let fetch = Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
        answers.lock().unwrap().recv().unwrap()
    });
    (fetch, send, asked)
}

fn release(version: &str) -> Answer {
    let text = format!(
        r#"{{ "tag_name": "v{version}", "body": "New.\n\n- Reads **minds**.\n\nGet the file." }}"#
    );
    Ok(text.into())
}

#[test]
fn updates_are_looked_for_when_someone_asks() {
    let camera: Driver = Arc::new(|_| Err(CameraError::NotFound));
    let (fetch, github, asked) = github();
    let mut window = window_with(&folder(), camera, fetch);
    drop_file(&mut window, &photo("room"));
    click_button(&mut window, "Settings");
    window.run();
    assert_eq!(asked.load(Ordering::Relaxed), 0);

    click_button(&mut window, "Check for updates");
    window.get_by_label_contains("Asking GitHub");
    // Asking again before the answer is there changes nothing.
    click_button(&mut window, "Check for updates");
    github.send(release(env!("CARGO_PKG_VERSION"))).unwrap();
    wait_for(&mut window, "You have the latest version.");
    assert_eq!(asked.load(Ordering::Relaxed), 1);

    for (answer, text) in [
        (Err(UpdateError::Offline), "Check your internet connection"),
        (Ok(b"<html>".to_vec()), "did not say which version"),
        (release("0.0.1"), "You have the latest version."),
        (release("99.0.0"), "Version 99.0.0 is available."),
    ] {
        click_button(&mut window, "Check for updates");
        github.send(answer).unwrap();
        wait_for(&mut window, text);
        window.get_by_role_and_label(Role::Button, "Check for updates");
    }
    window.get_by_label("Reads minds.");
    assert!(window.query_by_label_contains("Get the file").is_none());

    window
        .get_by_role_and_label(Role::Button, "Open download page")
        .click();
    window.step();
    let opened = |command: &OutputCommand| match command {
        OutputCommand::OpenUrl(open) => open.url == update::PAGE,
        _ => false,
    };
    let commands = &window.output().platform_output.commands;
    assert!(commands.iter().any(opened), "{commands:?}");
}

#[test]
fn updates_are_looked_for_at_the_start_only_if_that_is_switched_on() {
    let folder = folder();
    let open = || {
        let camera: Driver = Arc::new(|_| Err(CameraError::NotFound));
        let (fetch, github, asked) = github();
        (window_with(&folder, camera, fetch), github, asked)
    };
    let name = "Check each time the app opens";
    let flip = |window: &mut Harness<App>| {
        click_button(window, "Settings");
        window.get_by_role_and_label(Role::CheckBox, name).click();
        window.run();
        click_button(window, "Done");
    };
    let (mut window, _github, asked) = open();
    flip(&mut window);
    assert_eq!(asked.load(Ordering::Relaxed), 0);

    let (mut window, github, _) = open();
    github.send(release("99.0.0")).unwrap();
    wait_for(&mut window, "Version 99.0.0 is available.");
    window.run();
    click_button(&mut window, "See what's new");
    window.get_by_label("Reads minds.");
    // The message is gone: the page says the same.
    let says = window.query_all_by_label_contains("Version 99.0.0 is available.");
    assert_eq!(says.count(), 1);

    // Nobody asked for this, so nobody hears that it did not work.
    let (mut window, github, asked) = open();
    github.send(Err(UpdateError::Offline)).unwrap();
    let start = Instant::now();
    while asked.load(Ordering::Relaxed) == 0 {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(50));
    window.run();
    assert!(window.query_by_label("Close message").is_none());
    click_button(&mut window, "Settings");
    wait_for(&mut window, "Check your internet connection");
    click_button(&mut window, "Done");

    flip(&mut window);
    let (mut window, _github, asked) = open();
    window.run();
    assert_eq!(asked.load(Ordering::Relaxed), 0);
}

#[test]
fn a_phone_has_settings_but_no_updates() {
    let mut phone = phone(vec2(393.0, 852.0), MarginF32::ZERO);
    click_button(&mut phone, "Settings");
    phone.run();
    phone.get_by_label("Always use °C");
    phone.get_by_label(&format!("Thermal Picker {}", env!("CARGO_PKG_VERSION")));
    assert!(phone.query_by_label_contains("update").is_none());
    assert!(phone.query_by_label_contains("GitHub").is_none());
}
