//! An open photo: its spots and boxes, and what can be read from them.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, ColorImage, CursorIcon, EventFilter, Key, PointerButton, Pos2, Rect,
    Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType, vec2,
};
use image::RgbImage;

use crate::brightness::automatic;
use crate::brightness_card::Brightness;
use crate::camera_photo::{Measured, enlarged};
use crate::canvas;
use crate::grey_photo::GreyPhoto;
use crate::known::Known;
use crate::model::{Model, Remembered};
use crate::numbers::Numbers;
use crate::photo::{HEIGHT, Photo, SIZE, WIDTH};
use crate::saved_photo::SavedPhoto;
use crate::temperatures::{Gradient, Limit, Pixel, Reading, Selection, Size, Temperatures, Unit};
use crate::theme;
use crate::thermal::{End, ThermalPhoto, Trust};
use crate::view::{self, View};
use crate::work::{self, NamedBox, Printed, Spot, Work};

const ESTIMATED: &str = "Temperatures are estimated from the photo's brightness.";

/// On a photo narrower than this, tags say less.
const ROOMY: f32 = 500.0;
/// Height of the line below the photo.
const HINTS: f32 = 28.0;

pub struct OpenPhoto {
    pub name: String,
    /// Where it was opened from or saved to.
    pub path: Option<PathBuf>,
    /// The whole file, on phones: they share it from here.
    pub original: Option<Vec<u8>>,
    /// Stays the same when the file is renamed.
    pub id: String,
    texture: egui::TextureHandle,
    /// As it is shown now.
    picture: Arc<ColorImage>,
    /// As it is shown unless someone sets the brightness.
    automatic: Arc<ColorImage>,
    pub brightness: Brightness,
    /// In pixels that can be picked, which are larger than those of the picture.
    pub size: Size,
    pub source: Source,
    /// `None` while nobody knows how warm anything is.
    temperatures: Option<Temperatures>,
    pub spots: Vec<Spot>,
    /// Numbers of the selected spots, the last one clicked at the end.
    pub selected: Vec<usize>,
    pub boxes: Vec<NamedBox>,
    /// On a phone: there is no Shift key, and a finger hides what is below it.
    pub by_finger: bool,
    drag: Option<Drag>,
    /// The pixel that was pressed, until the pointer leaves it.
    pressed: Option<(usize, usize)>,
}

/// Shown instead of a temperature while nothing says how warm anything is.
pub const NO_SCALE: &str = "no scale yet";

/// Where the temperatures come from.
pub enum Source {
    /// From the phone's app: worked out from the numbers printed on the photo.
    Estimated {
        photo: Box<ThermalPhoto>,
        as_read: Printed,
        /// The same, unless someone corrected them.
        printed: Printed,
        trust: Option<Trust>,
    },
    /// From a camera, or from someone who knows how warm things in it are.
    Numbers(Box<Numbers>),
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
        let picture = ColorImage::from_rgb([WIDTH, HEIGHT], photo.pixels().as_flattened());
        let id = work::name_for(photo.pixels().as_flattened());
        Self::new(ctx, name, id, picture, SIZE, source)
    }

    /// A photo taken with this app.
    pub fn from_camera(
        ctx: &egui::Context,
        name: String,
        picture: &RgbImage,
        measured: Measured,
        cameras: &Remembered,
    ) -> Self {
        let size = measured.model.size;
        let mut content = picture.as_raw().clone();
        // Two pictures made from the temperatures can look the same although one
        // is warmer. Version 0.5.0 only used the picture.
        if *measured.model != *Model::first() {
            content.extend(measured.raw.iter().flat_map(|raw| raw.to_le_bytes()));
        }
        let id = work::name_for(&content);
        // Without a picture from the camera, the one in the file was made for other
        // programs. Its brightness rises evenly, which can hide a lot.
        let own = measured.model.picture_row.is_none().then(|| {
            let numbers: Vec<f32> = measured.raw.iter().map(|&raw| raw.into()).collect();
            enlarged(automatic(&numbers), size).to_rgb8()
        });
        let numbers = Numbers::from_camera(measured, cameras);
        let picture = own.as_ref().unwrap_or(picture);
        Self::with_numbers(ctx, name, id, picture, size, numbers)
    }

    /// A photo that a handheld camera saved. `file` is all of it.
    pub fn from_handheld(
        ctx: &egui::Context,
        name: String,
        photo: SavedPhoto,
        file: &[u8],
    ) -> Self {
        let (picture, size) = (photo.picture(), photo.size);
        let numbers = Numbers::from_handheld(photo);
        Self::with_numbers(ctx, name, work::name_for(file), &picture, size, numbers)
    }

    /// A white hot or black hot photo from anywhere else.
    pub fn from_elsewhere(ctx: &egui::Context, name: String, photo: &GreyPhoto) -> Self {
        let numbers = Numbers::from_photo(photo);
        let id = work::name_for(photo.picture.as_raw());
        Self::with_numbers(ctx, name, id, &photo.picture, photo.size, numbers)
    }

    fn with_numbers(
        ctx: &egui::Context,
        name: String,
        id: String,
        picture: &RgbImage,
        size: Size,
        numbers: Numbers,
    ) -> Self {
        let sides = [picture.width() as usize, picture.height() as usize];
        let shown = ColorImage::from_rgb(sides, picture.as_raw());
        let source = Source::Numbers(Box::new(numbers));
        Self::new(ctx, name, id, shown, size, source)
    }

    fn new(
        ctx: &egui::Context,
        name: String,
        id: String,
        picture: ColorImage,
        size: Size,
        source: Source,
    ) -> Self {
        let picture = Arc::new(picture);
        let show = egui::TextureOptions::LINEAR;
        Self {
            name,
            path: None,
            original: None,
            id,
            texture: ctx.load_texture("photo", picture.clone(), show),
            automatic: picture.clone(),
            picture,
            brightness: Brightness::default(),
            size,
            source,
            temperatures: None,
            spots: Vec::new(),
            selected: Vec::new(),
            boxes: Vec::new(),
            by_finger: false,
            drag: None,
            pressed: None,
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
            known: match &self.source {
                Source::Numbers(numbers) => numbers.known().to_vec(),
                Source::Estimated { .. } => Vec::new(),
            },
            brightness: self.brightness.chosen,
        }
    }

    pub fn restore(&mut self, work: Work) {
        match (&mut self.source, work.printed) {
            (Source::Estimated { printed, .. }, Some(corrected)) => *printed = corrected,
            (Source::Numbers(numbers), _) => numbers.restore(work.known),
            _ => {}
        }
        self.brightness.restore(work.brightness);
        self.spots = work.spots;
        self.boxes = work.boxes;
        self.selected = self.spots.last().map(|s| s.number).into_iter().collect();
    }

    pub fn is_being_dragged(&self) -> bool {
        self.drag.is_some() || self.brightness.is_being_dragged()
    }

    /// The unit to start showing readings in.
    pub fn usual_unit(&self) -> Option<Unit> {
        match &self.source {
            Source::Estimated { printed, .. } => Some(printed.unit),
            Source::Numbers(_) => None,
        }
    }

    /// Call after anything that was typed may have changed.
    pub fn update_temperatures(&mut self) {
        let (photo, printed, trust) = match &mut self.source {
            Source::Estimated {
                photo,
                printed,
                trust,
                ..
            } => (photo, printed, trust),
            Source::Numbers(numbers) => {
                if numbers.take_change() {
                    self.temperatures = numbers.temperatures();
                    self.brightness.measured(numbers.celsius());
                }
                self.redraw();
                return;
            }
        };
        let numbers = number(&printed.coldest).zip(number(&printed.hottest));
        let found = numbers.and_then(|(coldest, hottest)| {
            let centre = number(&printed.centre);
            photo.temperatures(printed.unit, coldest, hottest, centre)
        });
        (self.temperatures, *trust) = found.unzip();
    }

    /// Call after the brightness may have changed.
    pub fn redraw(&mut self) {
        if !self.brightness.take_change() {
            return;
        }
        let picture = self.draw(self.brightness.is_being_dragged());
        if !Arc::ptr_eq(&picture, &self.picture) {
            self.picture = picture;
            let show = egui::TextureOptions::LINEAR;
            self.texture.set(self.picture.clone(), show);
        }
    }

    /// The picture with the brightness as it is set now. A quick one is small. That
    /// hardly shows while it changes.
    fn draw(&self, quick: bool) -> Arc<ColorImage> {
        let Some(brightness) = self.brightness.draw() else {
            return self.automatic.clone();
        };
        if quick {
            let sides = [self.size.columns, self.size.rows];
            return Arc::new(ColorImage::from_gray(sides, &brightness));
        }
        let picture = enlarged(brightness, self.size).into_luma8();
        let sides = [picture.width() as usize, picture.height() as usize];
        Arc::new(ColorImage::from_gray(sides, picture.as_raw()))
    }

    /// Passes on what was found out about the camera that took this photo.
    pub fn teach(&mut self, cameras: &Remembered) -> io::Result<()> {
        match &mut self.source {
            Source::Numbers(numbers) => numbers.teach(cameras),
            Source::Estimated { .. } => Ok(()),
        }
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
            let last = |count: usize| count - 1;
            spot.column = spot.column.saturating_add_signed(dx);
            spot.column = spot.column.min(last(self.size.columns));
            spot.row = spot.row.saturating_add_signed(dy);
            spot.row = spot.row.min(last(self.size.rows));
        }
        if remove {
            self.remove_spot(number);
        }
    }

    pub fn remove_spot(&mut self, number: usize) {
        self.spots.retain(|spot| spot.number != number);
        self.selected.retain(|&selected| selected != number);
        if self.selected.is_empty() {
            self.selected.extend(self.spots.last().map(|s| s.number));
        }
    }

    /// Selects only this spot or, with `add`, switches it on or off.
    pub fn select(&mut self, number: usize, add: bool) {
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
            middle.distance(at) <= view.reach
        };
        self.spots.iter().rev().find(near).copied()
    }

    /// Selects the spot here, or puts a new one.
    fn pick(&mut self, view: View, at: Pos2, add: bool) {
        let mut add = add;
        let number = match self.spot_at(view, at) {
            Some(spot) => {
                add |= self.by_finger;
                spot.number
            }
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
            return NO_SCALE.into();
        };
        let reading = temperatures.at(column, row, unit);
        reading.map_or(self.no_reading().into(), |reading| show(reading, unit))
    }

    /// Shown for a pixel without a temperature.
    pub fn no_reading(&self) -> &'static str {
        if self.is_from_handheld() {
            "no reading"
        } else {
            "covered"
        }
    }

    pub fn is_from_handheld(&self) -> bool {
        matches!(&self.source, Source::Numbers(numbers) if numbers.are_from_handheld())
    }

    /// Whether the file itself holds temperatures.
    pub fn has_measured_temperatures(&self) -> bool {
        matches!(&self.source, Source::Numbers(numbers) if numbers.are_measured())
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

    /// Returns whether a click ended that egui took for a drag or for nothing,
    /// because the button was held for long.
    fn follow_press(&mut self, response: &egui::Response, view: View) -> bool {
        let (is_pressed, is_released, at) = response.ctx.input(|i| {
            let pointer = &i.pointer;
            let at = pointer.interact_pos().map(|at| view.cell_at(at));
            (pointer.primary_pressed(), pointer.primary_released(), at)
        });
        if is_pressed && response.is_pointer_button_down_on() {
            self.pressed = at;
        } else if self.pressed != at {
            self.pressed = None;
        }
        // Starting to drag a spot has selected it already.
        let is_on_spot = matches!(self.drag, Some(Drag::MoveSpot { .. }));
        is_released && self.pressed.take().is_some() && !response.clicked() && !is_on_spot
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
        if self.pressed.is_some() {
            return;
        }
        let to = view.cell_at(at);
        let size = self.size;
        let moved = |original: Selection, from: (usize, usize)| {
            let by = |to: usize, from: usize| to as isize - from as isize;
            original.moved(by(to.0, from.0), by(to.1, from.1), size)
        };
        let (id, area) = match drag {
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
        for known in self.known() {
            let at = view.cell_area(known.column, known.row).center();
            view::draw_point(painter, at, theme::KNOWN);
        }
        self.draw_spots(painter, view, unit, tags);
    }

    fn known(&self) -> &[Known] {
        match &self.source {
            Source::Numbers(numbers) => numbers.known(),
            Source::Estimated { .. } => &[],
        }
    }

    /// The photo with everything drawn on it, large enough to print.
    pub fn marked_up(&self, unit: Unit) -> RgbImage {
        // As large as in a big window, so that tags have their usual size.
        const LONGEST: f32 = 960.0;
        const PIXELS: f32 = 2560.0;
        let room = Rect::from_min_size(Pos2::ZERO, vec2(LONGEST, LONGEST));
        let size = view::fit(room, self.size).size();
        let picture = match self.brightness.is_being_dragged() {
            true => self.draw(false),
            false => self.picture.clone(),
        };
        canvas::draw(size, PIXELS / LONGEST, |ui| {
            let area = Rect::from_min_size(Pos2::ZERO, size);
            let options = egui::TextureOptions::LINEAR;
            let texture = ui.load_texture("photo", picture.clone(), options);
            let painter = ui.painter_at(area);
            view::draw_photo(&painter, area, texture.id(), 0.0);
            self.draw_marks(&painter, View::new(area, self.size, false), unit);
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
        // On a small photo, the colours alone tell what the tags are.
        let has_room = view.area.width() > ROOMY;
        // Lean the two tags apart, so close pixels do not hide each other's.
        let lean = if highest.y <= lowest.y { 14.0 } else { -14.0 };
        let tags = [
            ("low", found.lowest, lowest, theme::COLD, lean),
            ("high", found.highest, highest, theme::HOT, -lean),
        ];
        let draw = |(what, pixel, at, colour, lean): (&str, Pixel, Pos2, Color32, f32)| {
            view::draw_point(painter, at, colour);
            let mut text = show(pixel.reading, unit);
            if has_room {
                text = format!("{} {what} {text}", shown.name());
            }
            view::draw_tag(painter, at, lean, &text, colour)
        };
        let mut places: Vec<Rect> = tags.into_iter().map(draw).collect();
        let mut text = format!("avg {}", show(found.average, unit));
        if has_room {
            text = format!("{} {text}", shown.name());
        }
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
            let colour = if selected {
                theme::SPOT
            } else {
                Color32::WHITE
            };
            view::draw_ring(painter, middle(spot), colour);
            let reading = self.reading(spot.column, spot.row, unit);
            let text = format!("{}   {reading}", spot.number);
            taken.push(view::draw_tag(painter, middle(spot), 0.0, &text, colour));
        }
        let has_room = view.area.width() > ROOMY;
        for (a, b) in pairs {
            let text = match self.gradient(a, b, unit) {
                Some(found) => {
                    let (symbol, least) = (unit.symbol(), at_least(found));
                    let per_pixel = found.per_pixel().filter(|_| has_room);
                    let per_pixel = per_pixel.map(|t| format!(" · {t:.2} {symbol}/px"));
                    let per_pixel = per_pixel.unwrap_or_default();
                    format!("Δ {least}{:.1} {symbol}{per_pixel}", found.difference.abs())
                }
                None => "no reading".into(),
            };
            view::draw_line_tag(painter, middle(a), middle(b), &text, &mut taken);
        }
    }

    /// With `hints`, a line below the photo tells what can be done.
    pub fn picture(&mut self, ui: &mut Ui, unit: Unit, hints: bool) {
        let mut room = ui.available_rect_before_wrap();
        if hints {
            room.max.y -= HINTS;
        }
        let area = view::fit(room, self.size);
        let response = ui.allocate_rect(area, Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, "Photo"));
        let painter = ui.painter_at(area);
        view::draw_photo(&painter, area, self.texture.id(), 8.0);

        let by_finger = self.by_finger || ui.input(|i| i.any_touches());
        let view = View::new(area, self.size, by_finger);
        let is_slow_click = self.follow_press(&response, view);
        self.handle_drag(&response, view);
        if (response.clicked() || is_slow_click)
            && let Some(at) = ui.input(|i| i.pointer.interact_pos())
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
        if self.by_finger {
            self.draw_magnifier(ui, &painter, view, unit);
            return;
        }
        let (cursor, hint) = match (self.drag, response.hover_pos()) {
            (Some(Drag::MoveSpot { .. }), _) => (Some(CursorIcon::Grabbing), "Moving the spot"),
            (Some(Drag::Move { .. }), _) => (Some(CursorIcon::Grabbing), "Moving the box"),
            (Some(Drag::Draw { .. }), _) => (Some(CursorIcon::Crosshair), "Release to finish"),
            (None, None) => (None, self.general_hint()),
            (None, Some(at)) => {
                let (cursor, hint) = self.hover(&painter, view, at, unit);
                (Some(cursor), hint)
            }
        };
        if let Some(cursor) = cursor {
            ui.ctx().set_cursor_icon(cursor);
        }
        if !hints {
            return;
        }
        let below = Rect::from_min_max(area.left_bottom(), area.right_bottom() + vec2(0.0, HINTS));
        let pointer = response.hover_pos().map(|at| view.cell_at(at));
        self.draw_hints(ui, below, hint, pointer);
    }

    /// Shows the pixels under the finger in a corner of the photo.
    fn draw_magnifier(&self, ui: &Ui, painter: &egui::Painter, view: View, unit: Unit) {
        const SIDE: f32 = 116.0;
        const PIXELS: f32 = 21.0;
        let Some(finger) = ui.input(|i| i.pointer.interact_pos()) else {
            return;
        };
        let (column, row) = match self.drag {
            // A spot moves along with the finger, not under it.
            Some(Drag::MoveSpot { number, .. }) => {
                let spot = self.spots.iter().find(|spot| spot.number == number);
                let Some(spot) = spot else { return };
                (spot.column, spot.row)
            }
            Some(Drag::Draw { .. }) if self.pressed.is_none() => view.cell_at(finger),
            _ => return,
        };
        let left = view.area.left_top() + vec2(8.0, 8.0);
        let right = view.area.right_top() + vec2(-8.0 - SIDE, 8.0);
        let corner = if finger.x < view.area.center().x {
            right
        } else {
            left
        };
        let area = Rect::from_min_size(corner, vec2(SIDE, SIDE));
        let whole = vec2(self.size.columns as f32, self.size.rows as f32);
        let middle = Pos2::new(column as f32 + 0.5, row as f32 + 0.5);
        let shown = Rect::from_center_size(middle, vec2(PIXELS, PIXELS));
        let part = Rect::from_min_max(
            (shown.min.to_vec2() / whole).to_pos2(),
            (shown.max.to_vec2() / whole).to_pos2(),
        );
        painter.rect_filled(area.expand(2.0), 12.0, Color32::WHITE);
        view::draw_part(painter, area, self.texture.id(), part, 10.0);
        let pixel = Rect::from_center_size(area.center(), vec2(SIDE, SIDE) / PIXELS);
        for (width, colour) in [(3.0, Color32::BLACK), (1.5, Color32::WHITE)] {
            let line = Stroke::new(width, colour);
            painter.rect_stroke(pixel, 0.0, line, StrokeKind::Outside);
        }
        let reading = self.reading(column, row, unit);
        let below = area.center_bottom() - vec2(0.0, 16.0);
        view::draw_centred_tag(painter, below, &reading, Color32::WHITE);
    }

    fn general_hint(&self) -> &'static str {
        match self.selected.len() {
            0 => "Click to read a pixel. Drag to draw a box.",
            1 => "Arrow keys nudge the spot. Shift-click another one to compare.",
            _ => "Shift-click a spot to add it or take it out.",
        }
    }

    /// Shows the reading under the pointer, and what a click or drag would do.
    fn hover(
        &self,
        painter: &egui::Painter,
        view: View,
        at: Pos2,
        unit: Unit,
    ) -> (CursorIcon, &'static str) {
        let (column, row) = view.cell_at(at);
        let boxes = || self.boxes.iter().rev();
        if self.spot_at(view, at).is_some() {
            return (
                CursorIcon::Grab,
                "Drag to move the spot. Shift-click to compare.",
            );
        }
        let square = view.cell_area(column, row).expand(1.0);
        let line = Stroke::new(1.5, Color32::WHITE);
        painter.rect_stroke(square, 1.0, line, StrokeKind::Outside);
        let reading = self.reading(column, row, unit);
        view::draw_tag(painter, at, 0.0, &reading, Color32::WHITE);
        if let Some((resize, _)) = boxes().find_map(|b| view.corner_at(b.area, at)) {
            return (resize, "Drag to resize the box.");
        }
        if boxes().any(|b| b.area.contains(column, row)) {
            return (
                CursorIcon::Grab,
                "Drag to move the box. Click to read a pixel.",
            );
        }
        (CursorIcon::Crosshair, self.general_hint())
    }

    fn draw_hints(&self, ui: &Ui, area: Rect, hint: &str, pointer: Option<(usize, usize)>) {
        let (painter, font) = (ui.painter(), theme::body(12.0));
        let y = area.top() + HINTS / 2.0 + 4.0;
        let left = Pos2::new(area.left() + 2.0, y);
        let font_right = font.clone();
        painter.text(left, Align2::LEFT_CENTER, hint, font, theme::FAINT);
        if let Some((column, row)) = pointer {
            let right = Pos2::new(area.right() - 2.0, y);
            let text = format!("Pixel {column}, {row}");
            painter.text(right, Align2::RIGHT_CENTER, text, font_right, theme::FAINT);
        }
    }

    /// Where the temperatures come from and how far they can be trusted.
    pub fn notes(&self, unit: Unit) -> Vec<String> {
        match &self.source {
            Source::Numbers(numbers) => {
                let picture = self.brightness.note(unit);
                [numbers.check(unit)].into_iter().chain(picture).collect()
            }
            Source::Estimated { .. } => {
                let (Ok(check) | Err(check)) = self.check();
                vec![ESTIMATED.into(), check]
            }
        }
    }

    /// Tells how far readings can be trusted that come from printed numbers.
    pub fn check(&self) -> Result<String, String> {
        let Source::Estimated {
            photo,
            printed: text,
            trust,
            ..
        } = &self.source
        else {
            return Ok(String::new());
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

/// Shift adds to the selection, as does Command on a Mac or Ctrl on Windows.
pub fn adds_to_selection(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.modifiers.shift || i.modifiers.command)
}

pub fn number(text: &str) -> Option<f32> {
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

pub fn at_least(gradient: Gradient) -> &'static str {
    if gradient.at_least { "≥ " } else { "" }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What someone typed for one photo must not turn up in another.
    #[test]
    fn photos_that_look_the_same_are_told_apart_by_their_temperatures() {
        let folder = std::env::temp_dir().join("thermal-no-cameras");
        let cameras = Remembered::load(folder);
        let id = |model: &Arc<Model>, number: u16| {
            let raw = vec![number; model.size.pixels()];
            let model = model.clone();
            let measured = Measured { model, raw };
            let picture = RgbImage::new(4, 3);
            let ctx = egui::Context::default();
            OpenPhoto::from_camera(&ctx, String::new(), &picture, measured, &cameras).id
        };
        let first = Model::first();
        let other = Arc::new(Model {
            device: Some("Other".into()),
            ..(*first).clone()
        });
        assert_ne!(id(&other, 19_000), id(&other, 20_000));
        // Work saved by version 0.5.0 is found by the picture alone.
        assert_eq!(id(&first, 19_000), work::name_for(&[0; 36]));
    }

    #[test]
    fn a_camera_without_a_picture_of_its_own_gets_the_automatic_one() {
        let cameras = Remembered::load(std::env::temp_dir().join("thermal-no-cameras"));
        let open = |picture_row| {
            let model = Arc::new(Model {
                device: Some("Other".into()),
                picture_row,
                ..(*Model::first()).clone()
            });
            // A cold sky above a wall.
            let columns = model.size.columns;
            let number = |i: usize| match (i / columns, (i % columns) as u16) {
                (0..90, column) => 14_000 + column,
                (_, column) => 18_000 + column,
            };
            let raw = (0..model.size.pixels()).map(number).collect();
            let picture = RgbImage::from_pixel(1280, 960, image::Rgb([7, 7, 7]));
            let ctx = egui::Context::default();
            let measured = Measured { model, raw };
            OpenPhoto::from_camera(&ctx, String::new(), &picture, measured, &cameras)
        };
        let (own, automatic) = (open(Some(0)), open(None));
        assert!(own.picture.pixels.iter().all(|pixel| pixel.r() == 7));
        assert_eq!(automatic.picture.size, [1280, 960]);
        let at = |column: usize| automatic.picture.pixels[800 * 1280 + column * 5 + 2].r();
        assert!(at(240) - at(10) > 60, "{} to {}", at(10), at(240));
        // The work on it is found by what is in the file.
        assert_eq!(own.id, automatic.id);
    }
}
