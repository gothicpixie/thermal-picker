//! An open photo: its spots and boxes, and what can be read from them.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, CursorIcon, EventFilter, Key, PointerButton, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType, vec2,
};
use image::RgbImage;

use crate::camera;
use crate::canvas;
use crate::photo::{COLUMNS, HEIGHT, Photo, ROWS, WIDTH};
use crate::temperatures::{Gradient, Limit, Pixel, Reading, Selection, Temperatures, Unit};
use crate::thermal::{End, ThermalPhoto, Trust};
use crate::view::{self, View};
use crate::work::{self, NamedBox, Printed, Spot, Work};

const GREEN: Color32 = Color32::from_rgb(40, 180, 80);
const RED: Color32 = Color32::from_rgb(230, 60, 60);
const MEASURED: &str = "The camera measured the temperature of every pixel.";
const ESTIMATED: &str = "Temperatures are estimated from the photo's brightness.";

pub struct OpenPhoto {
    pub name: String,
    /// Where it was opened from or saved to.
    pub path: Option<PathBuf>,
    /// Stays the same when the file is renamed.
    pub id: String,
    texture: egui::TextureHandle,
    picture: Arc<ColorImage>,
    source: Source,
    /// `None` while the printed numbers make no sense.
    temperatures: Option<Temperatures>,
    pub spots: Vec<Spot>,
    /// Numbers of the selected spots, the last one clicked at the end.
    selected: Vec<usize>,
    pub boxes: Vec<NamedBox>,
    drag: Option<Drag>,
}

/// Where the temperatures come from.
enum Source {
    /// From the phone's app: worked out from the numbers printed on the photo.
    Estimated {
        photo: Box<ThermalPhoto>,
        as_read: Printed,
        /// The same, unless someone corrected them.
        printed: Printed,
        trust: Option<Trust>,
    },
    /// From the camera itself.
    Measured,
}

#[derive(Clone, Copy)]
enum Drag {
    /// Drawing or resizing: this pixel's corner stays where it is.
    Draw { id: usize, from: (usize, usize) },
    Move {
        id: usize,
        from: (usize, usize),
        original: Selection,
    },
    /// The box is the spot's own pixel.
    MoveSpot {
        number: usize,
        from: (usize, usize),
        original: Selection,
    },
}

impl OpenPhoto {
    /// A photo from the phone's app.
    pub fn from_phone(
        ctx: &egui::Context,
        name: String,
        photo: &Photo,
        read: ThermalPhoto,
    ) -> Self {
        let text = |printed: Option<f32>| printed.map(|t| format!("{t:.1}")).unwrap_or_default();
        let printed = Printed {
            coldest: text(read.coldest.printed),
            centre: text(read.centre.and_then(|centre| centre.printed)),
            hottest: text(read.hottest.printed),
            unit: read.unit,
        };
        let source = Source::Estimated {
            photo: Box::new(read),
            as_read: printed.clone(),
            printed,
            trust: None,
        };
        Self::new(ctx, name, photo.pixels().as_flattened(), source)
    }

    /// A photo taken with this app.
    pub fn from_camera(ctx: &egui::Context, name: String, picture: &RgbImage, raw: &[u16]) -> Self {
        let mut photo = Self::new(ctx, name, picture.as_raw(), Source::Measured);
        photo.temperatures = Some(camera::measured(raw));
        photo
    }

    fn new(ctx: &egui::Context, name: String, pixels: &[u8], source: Source) -> Self {
        let picture = Arc::new(ColorImage::from_rgb([WIDTH, HEIGHT], pixels));
        let show = egui::TextureOptions::LINEAR;
        Self {
            name,
            path: None,
            id: work::name_for(pixels),
            texture: ctx.load_texture("photo", picture.clone(), show),
            picture,
            source,
            temperatures: None,
            spots: Vec::new(),
            selected: Vec::new(),
            boxes: Vec::new(),
            drag: None,
        }
    }

    /// What is worth keeping for the next time.
    pub fn work(&self) -> Work {
        let printed = match &self.source {
            Source::Estimated {
                printed, as_read, ..
            } if printed != as_read => Some(printed.clone()),
            _ => None,
        };
        Work {
            printed,
            spots: self.spots.clone(),
            boxes: self.boxes.clone(),
        }
    }

    pub fn restore(&mut self, work: Work) {
        if let (Source::Estimated { printed, .. }, Some(corrected)) =
            (&mut self.source, work.printed)
        {
            *printed = corrected;
        }
        self.spots = work.spots;
        self.boxes = work.boxes;
        self.selected = self.spots.last().map(|s| s.number).into_iter().collect();
    }

    pub fn is_being_dragged(&self) -> bool {
        self.drag.is_some()
    }

    /// The unit to start showing readings in.
    pub fn usual_unit(&self) -> Option<Unit> {
        match &self.source {
            Source::Estimated { printed, .. } => Some(printed.unit),
            Source::Measured => None,
        }
    }

    /// Call after any of the printed numbers may have changed.
    pub fn update_temperatures(&mut self) {
        let Source::Estimated {
            photo,
            printed,
            trust,
            ..
        } = &mut self.source
        else {
            return;
        };
        let numbers = number(&printed.coldest).zip(number(&printed.hottest));
        let found = numbers.and_then(|(coldest, hottest)| {
            let centre = number(&printed.centre);
            photo.temperatures(printed.unit, coldest, hottest, centre)
        });
        (self.temperatures, *trust) = found.unzip();
    }

    pub fn temperatures(&self) -> Option<&Temperatures> {
        self.temperatures.as_ref()
    }

    pub fn handle_keys(&mut self, ctx: &egui::Context) {
        let Some(&number) = self.selected.last() else {
            return;
        };
        let (dx, dy, remove) = ctx.input(|i| {
            let step = if i.modifiers.shift { 10 } else { 1 };
            let presses = |key| i.num_presses(key) as isize * step;
            (
                presses(Key::ArrowRight) - presses(Key::ArrowLeft),
                presses(Key::ArrowDown) - presses(Key::ArrowUp),
                i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace),
            )
        });
        if let Some(spot) = self.spots.iter_mut().find(|s| s.number == number) {
            spot.column = spot.column.saturating_add_signed(dx).min(COLUMNS - 1);
            spot.row = spot.row.saturating_add_signed(dy).min(ROWS - 1);
        }
        if remove {
            self.remove_spot(number);
        }
    }

    fn remove_spot(&mut self, number: usize) {
        self.spots.retain(|spot| spot.number != number);
        self.selected.retain(|&selected| selected != number);
        if self.selected.is_empty() {
            self.selected.extend(self.spots.last().map(|s| s.number));
        }
    }

    /// Selects only this spot or, with `add`, switches it on or off.
    fn select(&mut self, number: usize, add: bool) {
        let was_selected = self.selected.contains(&number);
        if !add {
            self.selected.clear();
        } else if was_selected && self.selected.len() > 1 {
            self.selected.retain(|&selected| selected != number);
            return;
        }
        if !self.selected.contains(&number) {
            self.selected.push(number);
        }
    }

    /// The spot under the pointer. The newest one is on top.
    fn spot_at(&self, view: View, at: Pos2) -> Option<Spot> {
        let near = |s: &&Spot| {
            let middle = view.cell_area(s.column, s.row).center();
            middle.distance(at) <= view::REACH
        };
        self.spots.iter().rev().find(near).copied()
    }

    /// Selects the spot here, or puts a new one.
    fn pick(&mut self, view: View, at: Pos2, add: bool) {
        let number = match self.spot_at(view, at) {
            Some(spot) => spot.number,
            None => {
                let (column, row) = view.cell_at(at);
                let number = self.spots.last().map_or(1, |last| last.number + 1);
                self.spots.push(Spot {
                    number,
                    column,
                    row,
                });
                number
            }
        };
        self.select(number, add);
    }

    /// Dragging a selected spot keeps the others selected, so that the lines
    /// between them follow. Any other spot is selected as if clicked.
    fn select_for_drag(&mut self, number: usize, add: bool) {
        if self.selected.contains(&number) {
            self.selected.retain(|&selected| selected != number);
            self.selected.push(number);
        } else {
            self.select(number, add);
        }
    }

    /// Every two selected spots, lower number first.
    pub fn selected_pairs(&self) -> Vec<(Spot, Spot)> {
        let selected = |spot: &&Spot| self.selected.contains(&spot.number);
        let spots: Vec<Spot> = self.spots.iter().filter(selected).copied().collect();
        let after = |i: usize| spots[i + 1..].iter();
        let pairs = spots.iter().enumerate();
        pairs
            .flat_map(|(i, &a)| after(i).map(move |&b| (a, b)))
            .collect()
    }

    pub fn gradient(&self, a: Spot, b: Spot, unit: Unit) -> Option<Gradient> {
        self.temperatures()?
            .gradient((a.column, a.row), (b.column, b.row), unit)
    }

    pub fn reading(&self, column: usize, row: usize, unit: Unit) -> String {
        let Some(temperatures) = self.temperatures() else {
            return "?".into();
        };
        let reading = temperatures.at(column, row, unit);
        reading.map_or("covered".into(), |reading| show(reading, unit))
    }

    fn start_drag(&self, view: View, at: Pos2) -> Drag {
        let from = view.cell_at(at);
        if let Some(spot) = self.spot_at(view, at) {
            let pixel = (spot.column, spot.row);
            return Drag::MoveSpot {
                number: spot.number,
                from,
                original: Selection::between(pixel, pixel),
            };
        }
        // The newest box is on top.
        let boxes = || self.boxes.iter().rev();
        let corner = boxes().find_map(|b| Some((b.id, view.corner_at(b.area, at)?.1)));
        if let Some((id, opposite)) = corner {
            return Drag::Draw { id, from: opposite };
        }
        match boxes().find(|b| b.area.contains(from.0, from.1)) {
            Some(found) => Drag::Move {
                id: found.id,
                from,
                original: found.area,
            },
            None => Drag::Draw {
                id: self.boxes.last().map_or(0, |last| last.id + 1),
                from,
            },
        }
    }

    fn handle_drag(&mut self, response: &egui::Response, view: View) {
        if response.drag_started_by(PointerButton::Primary) {
            // By now the pointer has moved a little from where it was pressed.
            let pressed = response.ctx.input(|i| i.pointer.press_origin());
            let at = pressed.or(response.interact_pointer_pos());
            self.drag = at.map(|at| self.start_drag(view, at));
            if let Some(Drag::MoveSpot { number, .. }) = self.drag {
                self.select_for_drag(number, adds_to_selection(&response.ctx));
                response.request_focus();
            }
        }
        if !response.dragged_by(PointerButton::Primary) {
            self.drag = None;
        }
        let (Some(drag), Some(at)) = (self.drag, response.interact_pointer_pos()) else {
            return;
        };
        let to = view.cell_at(at);
        let moved = |original: Selection, from: (usize, usize)| {
            let by = |to: usize, from: usize| to as isize - from as isize;
            original.moved(by(to.0, from.0), by(to.1, from.1))
        };
        let (id, area) = match drag {
            // A long press without moving is not a box.
            Drag::Draw { from, .. } if from == to => return,
            Drag::Draw { id, from } => (id, Selection::between(from, to)),
            Drag::Move { id, from, original } => (id, moved(original, from)),
            Drag::MoveSpot {
                number,
                from,
                original,
            } => {
                let pixel = moved(original, from);
                if let Some(spot) = self.spots.iter_mut().find(|s| s.number == number) {
                    (spot.column, spot.row) = (pixel.left, pixel.top);
                }
                return;
            }
        };
        match self.boxes.iter_mut().find(|b| b.id == id) {
            Some(found) => found.area = area,
            None => self.boxes.push(NamedBox { id, area }),
        }
    }

    /// All boxes and spots.
    fn draw_marks(&self, painter: &egui::Painter, view: View, unit: Unit) {
        let mut tags = Vec::new();
        for &shown in &self.boxes {
            tags.extend(self.draw_box(painter, view, shown, unit));
        }
        self.draw_spots(painter, view, unit, tags);
    }

    /// The photo with everything drawn on it, twice its own size.
    pub fn marked_up(&self, unit: Unit) -> RgbImage {
        // As large as in a big window, so that tags have their usual size.
        let size = vec2(960.0, 720.0);
        canvas::draw(size, 2.0 * WIDTH as f32 / size.x, |ui| {
            let area = Rect::from_min_size(Pos2::ZERO, size);
            let options = egui::TextureOptions::LINEAR;
            let texture = ui.load_texture("photo", self.picture.clone(), options);
            let painter = ui.painter_at(area);
            view::draw_photo(&painter, area, texture.id());
            self.draw_marks(&painter, View { area }, unit);
        })
    }

    /// Returns where its tags are.
    fn draw_box(
        &self,
        painter: &egui::Painter,
        view: View,
        shown: NamedBox,
        unit: Unit,
    ) -> Vec<Rect> {
        let outline = view.selection_area(shown.area);
        view::draw_outline(painter, outline, &shown.name());
        let summary = self.temperatures();
        let Some(found) = summary.and_then(|t| t.summary(shown.area, unit)) else {
            return Vec::new();
        };
        let middle = |pixel: Pixel| view.cell_area(pixel.column, pixel.row).center();
        let (highest, lowest) = (middle(found.highest), middle(found.lowest));
        // Lean the two tags apart, so close pixels do not hide each other's.
        let lean = if highest.y <= lowest.y { 14.0 } else { -14.0 };
        let tags = [
            ("lowest", found.lowest, lowest, view::LIGHT_GREEN, lean),
            ("highest", found.highest, highest, view::LIGHT_RED, -lean),
        ];
        let draw = |(what, pixel, at, colour, lean): (&str, Pixel, Pos2, Color32, f32)| {
            painter.circle_filled(at, 5.5, Color32::BLACK);
            painter.circle_filled(at, 4.0, colour);
            let text = format!("{} {what} {}", shown.name(), show(pixel.reading, unit));
            view::draw_tag(painter, at, lean, &text, colour)
        };
        let mut places: Vec<Rect> = tags.into_iter().map(draw).collect();
        let text = format!("{} average {}", shown.name(), show(found.average, unit));
        places.extend(view::draw_average_tag(painter, outline, &text, &places));
        places
    }

    /// `taken` is where other tags are.
    fn draw_spots(&self, painter: &egui::Painter, view: View, unit: Unit, mut taken: Vec<Rect>) {
        let middle = |spot: Spot| view.cell_area(spot.column, spot.row).center();
        let pairs = self.selected_pairs();
        for &(a, b) in &pairs {
            view::draw_dots(painter, middle(a), middle(b));
        }
        for &spot in &self.spots {
            let selected = self.selected.contains(&spot.number);
            let colour = if selected { view::BLUE } else { Color32::WHITE };
            painter.circle_stroke(middle(spot), 7.0, Stroke::new(4.0, Color32::BLACK));
            painter.circle_stroke(middle(spot), 7.0, Stroke::new(2.0, colour));
            let reading = self.reading(spot.column, spot.row, unit);
            let text = format!("{}: {reading}", spot.number);
            taken.push(view::draw_tag(painter, middle(spot), 0.0, &text, colour));
        }
        for (a, b) in pairs {
            let text = match self.gradient(a, b, unit) {
                Some(found) => {
                    let (symbol, least) = (unit.symbol(), at_least(found));
                    let per_pixel = found.per_pixel();
                    let per_pixel = per_pixel.map(|t| format!(" · {t:.2} {symbol}/px"));
                    let per_pixel = per_pixel.unwrap_or_default();
                    format!("Δ {least}{:.1} {symbol}{per_pixel}", found.difference.abs())
                }
                None => "no reading".into(),
            };
            view::draw_line_tag(painter, middle(a), middle(b), &text, &mut taken);
        }
    }

    pub fn picture(&mut self, ui: &mut Ui, unit: Unit) {
        let room = ui.available_rect_before_wrap();
        let area = view::fit(room);
        let response = ui.allocate_rect(area, Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, "Photo"));
        let painter = ui.painter_at(area);
        view::draw_photo(&painter, area, self.texture.id());

        let view = View { area };
        self.handle_drag(&response, view);
        if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            self.pick(view, at, adds_to_selection(ui.ctx()));
            response.request_focus();
        }
        if response.has_focus() {
            // Arrow keys move the spot, not the focus.
            let arrows = EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, arrows));
        }

        self.draw_marks(&painter, view, unit);
        let cursor = match (self.drag, response.hover_pos()) {
            (Some(Drag::Move { .. } | Drag::MoveSpot { .. }), _) => CursorIcon::Grabbing,
            (Some(Drag::Draw { .. }), _) => CursorIcon::Crosshair,
            (None, None) => return,
            (None, Some(at)) => {
                let (column, row) = view.cell_at(at);
                let square = view.cell_area(column, row).expand(1.0);
                let line = Stroke::new(1.5, view::YELLOW);
                painter.rect_stroke(square, 0.0, line, StrokeKind::Outside);
                let reading = self.reading(column, row, unit);
                view::draw_tag(&painter, at, 0.0, &reading, Color32::WHITE);

                let boxes = || self.boxes.iter().rev();
                let corner = boxes().find_map(|b| view.corner_at(b.area, at));
                let inside = boxes().any(|b| b.area.contains(column, row));
                match corner {
                    _ if self.spot_at(view, at).is_some() => CursorIcon::Grab,
                    Some((resize, _)) => resize,
                    None if inside => CursorIcon::Grab,
                    None => CursorIcon::Crosshair,
                }
            }
        };
        ui.ctx().set_cursor_icon(cursor);
    }

    pub fn readings(&mut self, ui: &mut Ui, unit: &mut Unit) {
        ui.horizontal(|ui| {
            ui.label("Show in");
            ui.selectable_value(unit, Unit::Fahrenheit, "°F");
            ui.selectable_value(unit, Unit::Celsius, "°C");
        });
        ui.add_space(6.0);
        self.spot_readings(ui, *unit);

        ui.add_space(8.0);
        ui.separator();
        self.box_readings(ui, *unit);

        ui.add_space(8.0);
        ui.separator();
        match &self.source {
            Source::Estimated { .. } => self.printed_numbers(ui),
            Source::Measured => self.whole_photo(ui, *unit),
        }
    }

    fn whole_photo(&self, ui: &mut Ui, unit: Unit) {
        ui.strong("Whole photo");
        let everything = Selection::between((0, 0), (COLUMNS - 1, ROWS - 1));
        let found = self
            .temperatures()
            .and_then(|t| t.summary(everything, unit));
        egui::Grid::new("whole").num_columns(2).show(ui, |ui| {
            let Some(found) = found else { return };
            for (name, reading) in [
                ("Highest", found.highest.reading),
                ("Lowest", found.lowest.reading),
                ("Average", found.average),
            ] {
                ui.label(name);
                ui.strong(show(reading, unit));
                ui.end_row();
            }
        });
        ui.add_space(4.0);
        ui.label(RichText::new(MEASURED).small());
    }

    fn printed_numbers(&mut self, ui: &mut Ui) {
        let Source::Estimated { printed, .. } = &mut self.source else {
            return;
        };
        ui.strong("Printed on the photo");
        egui::Grid::new("printed").num_columns(2).show(ui, |ui| {
            let mut field = |name: &str, colour: Color32, text: &mut String| {
                let label = ui.colored_label(colour, name);
                let edit = egui::TextEdit::singleline(text).desired_width(80.0);
                ui.add(edit.hint_text("not read")).labelled_by(label.id);
                ui.end_row();
            };
            field("Hottest", RED, &mut printed.hottest);
            field("Centre", Color32::GRAY, &mut printed.centre);
            field("Coldest", GREEN, &mut printed.coldest);
            ui.label("Unit");
            ui.horizontal(|ui| {
                ui.radio_value(&mut printed.unit, Unit::Fahrenheit, "°F");
                ui.radio_value(&mut printed.unit, Unit::Celsius, "°C");
            });
            ui.end_row();
        });
        match self.check() {
            Ok(text) => ui.label(text),
            Err(text) => ui.colored_label(ui.visuals().warn_fg_color, text),
        };
        ui.add_space(4.0);
        ui.label(RichText::new(ESTIMATED).small());
    }

    /// Where the temperatures come from and how far they can be trusted.
    pub fn notes(&self) -> Vec<String> {
        match &self.source {
            Source::Measured => vec![MEASURED.into()],
            Source::Estimated { .. } => {
                let (Ok(check) | Err(check)) = self.check();
                vec![ESTIMATED.into(), check]
            }
        }
    }

    fn spot_readings(&mut self, ui: &mut Ui, unit: Unit) {
        let last = self.selected.last();
        let Some(spot) = self.spots.iter().find(|s| Some(&s.number) == last) else {
            ui.label("Click anywhere on the photo to read its temperature.");
            return;
        };
        ui.label(format!("Spot {}", spot.number));
        let reading = self.reading(spot.column, spot.row, unit);
        ui.label(RichText::new(&reading).size(44.0).strong());
        if reading == "covered" {
            ui.label("A mark or number is drawn over this pixel. Try one next to it.");
        }

        ui.add_space(6.0);
        let (mut chosen, mut removed) = (None, None);
        for spot in &self.spots {
            ui.horizontal(|ui| {
                let reading = self.reading(spot.column, spot.row, unit);
                let text = format!("Spot {}:  {reading}", spot.number);
                let selected = self.selected.contains(&spot.number);
                if ui.selectable_label(selected, text).clicked() {
                    chosen = Some(spot.number);
                }
                if remove_button(ui, &format!("Remove spot {}", spot.number)) {
                    removed = Some(spot.number);
                }
            });
        }
        if let Some(number) = chosen {
            self.select(number, adds_to_selection(ui.ctx()));
        }
        if let Some(number) = removed {
            self.remove_spot(number);
        }
        if self.spots.len() > 1 && ui.button("Clear all spots").clicked() {
            self.spots.clear();
            self.selected.clear();
        }

        self.gradient_readings(ui, unit);
        let hint = if self.selected.len() < 2 {
            "Shift-click another spot, or a new place, to compare the two."
        } else {
            "Shift-click a spot to add it or take it out."
        };
        ui.label(hint);
        let hint = "Drag a spot to move it. Arrow keys move the last one you clicked by one pixel, or \
                    ten with Shift.";
        ui.label(RichText::new(hint).small());
    }

    fn gradient_readings(&self, ui: &mut Ui, unit: Unit) {
        let pairs = self.selected_pairs();
        if pairs.is_empty() {
            return;
        }
        ui.add_space(4.0);
        let table = egui::Grid::new("gradients").num_columns(4).striped(true);
        table.show(ui, |ui| {
            for title in ["Spots", "Change", "Gradient", "Distance"] {
                ui.label(title);
            }
            ui.end_row();
            for (a, b) in pairs {
                ui.strong(format!("{} to {}", a.number, b.number));
                if let Some(found) = self.gradient(a, b, unit) {
                    let (symbol, least) = (unit.symbol(), at_least(found));
                    let change = format!("{least}{:+.1} {symbol}", found.difference);
                    ui.label(RichText::new(change).size(17.0).strong());
                    let per_pixel = found.per_pixel();
                    let per_pixel = per_pixel.map(|t| format!("{least}{t:.2} {symbol}/px"));
                    ui.label(per_pixel.unwrap_or("–".into()));
                    ui.label(format!("{:.0} px", found.distance));
                } else {
                    ui.label("no reading");
                }
                ui.end_row();
            }
        });
    }

    fn box_readings(&mut self, ui: &mut Ui, unit: Unit) {
        ui.strong("Boxes");
        if self.boxes.is_empty() {
            ui.label(
                "Drag across the photo to draw a box and find its highest, lowest and average \
                 temperature. Draw more to compare them.",
            );
            return;
        }
        let (mut removed, mut hidden) = (None, false);
        let table = egui::Grid::new("boxes").num_columns(5).striped(true);
        table.spacing(vec2(7.0, 7.0)).show(ui, |ui| {
            for title in ["", "Highest", "Lowest", "Average", ""] {
                ui.label(title);
            }
            ui.end_row();
            for shown in &self.boxes {
                let (name, area) = (shown.name(), shown.area);
                let (width, height) = (area.right - area.left + 1, area.bottom - area.top + 1);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.strong(&name);
                    let size = RichText::new(format!("{width}×{height}")).small();
                    ui.add(egui::Label::new(size).extend());
                });
                let found = self.temperatures().and_then(|t| t.summary(area, unit));
                let readings = found.map(|f| [f.highest.reading, f.lowest.reading, f.average]);
                for reading in readings.map_or([None; 3], |found| found.map(Some)) {
                    let text = reading.map_or("?".into(), |reading| show(reading, unit));
                    ui.label(RichText::new(text).size(15.5).strong());
                }
                if remove_button(ui, &format!("Remove box {name}")) {
                    removed = Some(shown.id);
                }
                ui.end_row();
                hidden |= found.is_some_and(|found| found.covered > 0);
            }
        });
        if hidden {
            ui.label("Pixels hidden by a mark or number are left out.");
        }
        if let Some(id) = removed {
            self.boxes.retain(|b| b.id != id);
        }
        if self.boxes.len() > 1 && ui.button("Clear all boxes").clicked() {
            self.boxes.clear();
        }
        let hint = "Drag inside a box to move it, or a corner to resize it.";
        ui.label(RichText::new(hint).small());
    }

    /// Tells how far the readings can be trusted.
    fn check(&self) -> Result<String, String> {
        let Source::Estimated {
            photo,
            printed: text,
            trust,
            ..
        } = &self.source
        else {
            return Ok(MEASURED.into());
        };
        let unit = text.unit;
        for (name, text) in [("hottest", &text.hottest), ("coldest", &text.coldest)] {
            if number(text).is_none() {
                return Err(format!("Type the {name} temperature from the photo."));
            }
        }
        if number(&text.hottest) <= number(&text.coldest) {
            return Err("The hottest temperature must be above the coldest.".into());
        }
        // Typing the centre temperature may be all that is needed.
        let ask = photo.centre.is_some() && number(&text.centre).is_none();
        let ask = if ask {
            " Type the centre temperature from the photo to improve this."
        } else {
            ""
        };
        let (what, wrong) = match *trust {
            Some(Trust::CentreSetsScale(end) | Trust::Clipped(end)) => match end {
                End::Hottest => ("hottest", "high"),
                End::Coldest => ("coldest", "low"),
            },
            _ => ("", ""),
        };
        match *trust {
            None | Some(Trust::NoCentre) => Err(format!(
                "Without the centre temperature, the readings cannot be checked.{ask}"
            )),
            Some(Trust::CentreSetsScale(_)) => Err(format!(
                "The {what} spot is beyond what the photo's brightness can show, so the readings \
                 are based on the centre temperature instead. They cannot be checked and may be a \
                 few degrees off."
            )),
            Some(Trust::Clipped(_)) => Err(format!(
                "The {what} spot is beyond what the photo's brightness can show. Other readings \
                 may be much too {wrong}, by 10 °F (6 °C) or more.{ask}"
            )),
            Some(Trust::Centre { printed, estimate }) => {
                let [printed_text, estimate_text] =
                    [printed, estimate].map(|t| show(Reading::exactly(t), unit));
                let compared = format!(
                    "The centre is printed as {printed_text} and works out to {estimate_text}."
                );
                let allowed = if unit == Unit::Celsius { 1.1 } else { 2.0 };
                if (printed - estimate).abs() <= allowed {
                    Ok(format!("Check passed. {compared}"))
                } else {
                    Err(format!(
                        "{compared} Compare the numbers above with the photo. If they are right, \
                         expect readings to be off by about this much."
                    ))
                }
            }
        }
    }
}

fn remove_button(ui: &mut Ui, name: &str) -> bool {
    let button = ui.small_button("×");
    button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    button.on_hover_text(name).clicked()
}

/// Shift adds to the selection, as does Command on a Mac or Ctrl on Windows.
fn adds_to_selection(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.modifiers.shift || i.modifiers.command)
}

fn number(text: &str) -> Option<f32> {
    let value: f32 = text.trim().replace(',', ".").parse().ok()?;
    value.is_finite().then_some(value)
}

pub fn show(reading: Reading, unit: Unit) -> String {
    let limit = match reading.limit {
        Limit::None => "",
        Limit::AtLeast => "≥ ",
        Limit::AtMost => "≤ ",
    };
    format!("{limit}{:.1} {}", reading.temperature, unit.symbol())
}

fn at_least(gradient: Gradient) -> &'static str {
    if gradient.at_least { "≥ " } else { "" }
}
