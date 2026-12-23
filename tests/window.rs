//! Uses the window the way a person would: drops photos, clicks and types.

use std::path::{Path, PathBuf};

use eframe::egui::accesskit::Role;
use eframe::egui::{DroppedFile, Event, Key, Modifiers, PointerButton, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use thermal_picker::app::App;

fn photo(name: &str) -> PathBuf {
    let path = format!("{}/tests/photos/{name}.jpg", env!("CARGO_MANIFEST_DIR"));
    PathBuf::from(path)
}

fn window() -> Harness<'static, App> {
    Harness::builder()
        .with_size(vec2(1240.0, 780.0))
        .build_eframe(|cc| App::new(&cc.egui_ctx))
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
    let area = window.get_by_label("Photo").rect();
    let at = area.min + vec2(column + 0.5, row + 0.5) * (area.width() / 256.0);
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
    window.get_by_label("Drop a thermal photo here, or choose Open photo.");
    drop_file(&mut window, &photo("room"));
    window.get_by_label_contains("Check passed.");

    // From truth.json: 79.085 °F at 149, 53.
    click_cell(&mut window, 149.0, 53.0);
    window.get_by_label("79.1 °F");
    let show_in_celsius = window.get_all_by_label("°C").next().unwrap();
    show_in_celsius.click();
    window.run();
    window.get_by_label("26.2 °C");
}

#[test]
fn spots_can_be_added_moved_and_removed() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    click_cell(&mut window, 20.0, 20.0);
    click_cell(&mut window, 149.0, 53.0);
    window.get_by_label("Spot 2:  79.1 °F");
    // 37 pixels up, to where truth.json says 76.335 °F.
    for _ in 0..3 {
        window.key_press_modifiers(Modifiers::SHIFT, Key::ArrowUp);
        window.run();
    }
    for _ in 0..7 {
        window.key_press(Key::ArrowUp);
        window.run();
    }
    window.get_by_label("Spot 2:  76.3 °F");

    // Clicking next to a spot selects it instead of adding another.
    click_cell(&mut window, 21.0, 19.0);
    window.get_by_label("Spot 1");
    assert!(window.query_by_label_contains("Spot 3:").is_none());

    window.key_press(Key::Delete);
    window.run();
    assert!(window.query_by_label_contains("Spot 1:").is_none());
    window.get_by_label("Remove spot 2").click();
    window.run();
    window.get_by_label_contains("Click anywhere on the photo");
}

#[test]
fn a_box_shows_its_highest_and_lowest_temperature() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    window.get_by_label_contains("Drag across the photo");
    drag(&mut window, (150.0, 20.0), (250.0, 90.0));
    window.get_by_label("101×71");
    // From truth.json: 75.92 to 80.086 °F.
    window.get_by_label("75.9 °F");
    window.get_by_label("80.1 °F");
    window.get_by_label("77.9 °F"); // The average is 77.926.
    window.get_by_label_contains("Click anywhere on the photo"); // No spot was added.

    // Drag it from the inside onto the red mark: same size, new highest.
    drag(&mut window, (200.0, 50.0), (55.0, 145.0));
    window.get_by_label("101×71");
    window.get_by_label("89.7 °F");
    window.get_by_label("Pixels hidden by a mark or number are left out.");

    // It now covers 5, 115 to 105, 185. Pull its top left corner in.
    drag(&mut window, (5.0, 115.0), (80.0, 150.0));
    window.get_by_label("26×36");
    assert!(window.query_by_label("89.7 °F").is_none());

    // A click inside still reads a single pixel.
    click_cell(&mut window, 90.0, 170.0);
    window.get_by_label("Spot 1");
    window.get_by_label("26×36");
}

#[test]
fn several_boxes_can_be_compared() {
    let mut window = window();
    drop_file(&mut window, &photo("room"));
    drag(&mut window, (150.0, 20.0), (250.0, 90.0));
    drag(&mut window, (140.0, 120.0), (199.0, 169.0));
    drag(&mut window, (60.0, 60.0), (41.0, 51.0)); // Backwards works too.
    for (name, size) in [("A", "101×71"), ("B", "60×50"), ("C", "20×10")] {
        window.get_by_label(name);
        window.get_by_label(size);
    }

    // Resizing B leaves the others alone.
    drag(&mut window, (199.0, 169.0), (250.0, 190.0));
    window.get_by_label("111×71");
    window.get_by_label("101×71");
    window.get_by_label("20×10");
    // From truth.json, A and B: up to 80.086 and 80.159, both from 75.92 °F.
    assert_eq!(window.query_all_by_label("75.9 °F").count(), 2);
    let highest = ["80.1 °F", "80.2 °F"].map(|t| window.query_all_by_label(t).count());
    assert_eq!(highest.iter().sum::<usize>(), 2);

    window.get_by_label("Remove box A").click();
    window.run();
    assert!(window.query_by_label("101×71").is_none());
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

    let show_in_celsius = window.get_all_by_label("°C").next().unwrap();
    show_in_celsius.click();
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
    window.get_by_label("Spot 2:  81.5 °F");
    window.get_by_label("+4.3 °F"); // Both stay selected, and the line follows.
    window.get_by_label("111 px");
    window.get_by_label_contains("Drag across the photo"); // No box was drawn.

    // Grabbed off its middle, it moves by as much as the pointer does.
    drag(&mut window, (21.0, 54.0), (150.0, 54.0));
    window.get_by_label("Spot 1:  79.1 °F"); // 79.085 °F at 149, 53.
    window.get_by_label("Spot 1"); // The dragged spot is the one arrow keys move.

    // Dragging a spot that is not selected selects only that one.
    click_cell(&mut window, 230.0, 30.0);
    drag(&mut window, (20.0, 164.0), (20.0, 90.0));
    window.get_by_label("Spot 2");
    window.get_by_label("Spot 2:  77.1 °F"); // 77.133 °F at 20, 90.
    assert!(window.query_by_label("Gradient").is_none());

    // Inside a box, and past the photo's edge: the spot moves, the box stays.
    drag(&mut window, (5.0, 80.0), (60.0, 100.0));
    window.get_by_label("56×21");
    let readings = |window: &Harness<App>| {
        let labels = window.query_all_by_label_contains("°F");
        labels.filter_map(|label| label.value()).collect::<Vec<_>>()
    };
    drag(&mut window, (20.0, 90.0), (-30.0, 90.0));
    drag(&mut window, (0.0, 90.0), (20.0, 90.0));
    let before = readings(&window);
    window.get_by_label("Spot 2:  77.1 °F");
    window.get_by_label("56×21");

    // The box still moves on its own, leaving the spot behind.
    drag(&mut window, (45.0, 95.0), (45.0, 150.0));
    window.get_by_label("Spot 2:  77.1 °F");
    window.get_by_label("56×21");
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
    window.get_by_label("?");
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
    window.get_by_label_contains("Spot 1:  ≥ ");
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
    let folder = std::env::temp_dir().join(format!("thermal-picker-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let screenshot = folder.join("screenshot.png");
    image::RgbImage::new(800, 900).save(&screenshot).unwrap();
    drop_file(&mut window, &screenshot);
    window.get_by_label_contains("screenshot.png: This picture is 800 x 900.");
    window.get_by_label("Photo");

    drop_file(&mut window, Path::new("missing.jpg"));
    window.get_by_label_contains("missing.jpg could not be opened");
    std::fs::remove_dir_all(folder).unwrap();
}
