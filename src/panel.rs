//! The readings beside the photo.

use eframe::egui::style::ScrollAnimation;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{
    self, Align, Align2, Color32, Label, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    WidgetType, vec2,
};
use egui_phosphor::regular as icons;

use crate::known::Known;
use crate::numbers::Numbers;
use crate::open_photo::{NO_SCALE, OpenPhoto, Source, adds_to_selection, at_least, number, show};
use crate::temperatures::{POSSIBLE, Reading, Selection, Summary, Unit};
use crate::theme;
use crate::widgets::{self, Look, Tone};
use crate::work::Spot;

impl OpenPhoto {
    pub fn panel(&mut self, ui: &mut Ui, unit: Unit) {
        ui.spacing_mut().item_spacing.y = 10.0;
        // It comes first while the readings depend on it.
        let (needs_help, is_certain) = match &self.source {
            Source::Numbers(n) => (!n.is_settled() || !n.known().is_empty(), n.are_certain()),
            Source::Estimated { .. } => (false, true),
        };
        if needs_help {
            self.known_card(ui, unit);
        }
        self.spots_card(ui, unit);
        self.compare_card(ui, unit);
        self.boxes_card(ui, unit);
        match &self.source {
            Source::Estimated { .. } => self.printed_card(ui),
            Source::Numbers(_) => {
                self.whole_photo_card(ui, unit);
                self.brightness.card(ui, unit, self.by_finger);
                self.redraw();
            }
        }
        if !needs_help && !is_certain {
            self.known_card(ui, unit);
        }
    }

    fn spots_card(&mut self, ui: &mut Ui, unit: Unit) {
        let (mut chosen, mut removed, mut clear) = (None, None, false);
        let many = self.spots.len() > 1;
        let corner = |ui: &mut Ui| clear = many && quiet_button(ui, "Clear", "Clear all spots");
        widgets::card(ui, "Spots", corner, |ui| {
            let last = self.selected.last();
            let Some(spot) = self.spots.iter().find(|s| Some(&s.number) == last) else {
                let text = if self.by_finger {
                    "Tap the photo to read the temperature of a pixel."
                } else {
                    "Click the photo to read the temperature of a pixel."
                };
                widgets::invitation(ui, icons::CURSOR_CLICK, text);
                return;
            };
            ui.horizontal(|ui| {
                let name = RichText::new(format!("Spot {}", spot.number));
                ui.label(name.small().color(theme::SPOT));
                let right = egui::Layout::right_to_left(egui::Align::Center);
                ui.with_layout(right, |ui| {
                    let name = format!("Remove spot {}", spot.number);
                    if !many && widgets::remove_button(ui, &name) {
                        removed = Some(spot.number);
                    }
                });
            });
            let reading = self.reading(spot.column, spot.row, unit);
            let size = if reading == NO_SCALE { 28.0 } else { 42.0 };
            let large = RichText::new(&reading).font(theme::bold(size));
            ui.add(Label::new(large.color(theme::TEXT)).extend());
            if reading == NO_SCALE {
                let text = match self.source {
                    Source::Estimated { .. } => {
                        "The temperatures printed on the photo are needed first. Check them under \
                         “Printed on the photo”."
                    }
                    Source::Numbers(_) => {
                        "Nothing says how warm this is yet. Type two temperatures you know under \
                         “Known temperatures”."
                    }
                };
                ui.label(RichText::new(text).small());
            } else if reading == self.no_reading() {
                let text = if self.is_from_handheld() {
                    "The camera could not measure this pixel. Try one next to it."
                } else {
                    "A mark or number is drawn over this pixel. Try one next to it."
                };
                ui.label(RichText::new(text).small());
            }
            if many {
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                for &spot in &self.spots {
                    let selected = self.selected.contains(&spot.number);
                    let reading = self.reading(spot.column, spot.row, unit);
                    let (clicked, remove) = spot_row(ui, spot, &reading, selected);
                    chosen = clicked.then_some(spot.number).or(chosen);
                    removed = remove.then_some(spot.number).or(removed);
                }
                if self.by_finger && self.selected.len() < 2 {
                    ui.add_space(6.0);
                    let text = "Tap another spot to compare the two.";
                    ui.label(RichText::new(text).small().color(theme::FAINT));
                }
            }
        });
        if clear {
            self.spots.clear();
            self.selected.clear();
        }
        if let Some(number) = removed {
            self.remove_spot(number);
        } else if let Some(number) = chosen {
            self.select(number, self.by_finger || adds_to_selection(ui.ctx()));
        }
    }

    fn compare_card(&self, ui: &mut Ui, unit: Unit) {
        let pairs = self.selected_pairs();
        if pairs.is_empty() {
            return;
        }
        widgets::card(
            ui,
            "Between spots",
            |_| {},
            |ui| {
                let small = |text: String| RichText::new(text).size(12.5).color(theme::SOFT);
                let table = egui::Grid::new("gradients").num_columns(4);
                table.spacing(vec2(16.0, 6.0)).show(ui, |ui| {
                    for title in ["Spots", "Change", "Gradient", "Distance"] {
                        ui.label(RichText::new(title).small().color(theme::FAINT));
                    }
                    ui.end_row();
                    for (a, b) in pairs {
                        ui.label(small(format!("{} to {}", a.number, b.number)));
                        if let Some(found) = self.gradient(a, b, unit) {
                            let (symbol, least) = (unit.symbol(), at_least(found));
                            let change = format!("{least}{:+.1} {symbol}", found.difference);
                            let change = RichText::new(change).font(theme::bold(15.0));
                            ui.label(change.color(theme::TEXT));
                            let gradient = found.per_pixel();
                            let gradient = gradient.map(|t| format!("{least}{t:.2} {symbol}/px"));
                            ui.label(small(gradient.unwrap_or("–".into())));
                            ui.label(small(format!("{:.0} px", found.distance)));
                        } else {
                            ui.label("no reading");
                        }
                        ui.end_row();
                    }
                });
            },
        );
    }

    fn boxes_card(&mut self, ui: &mut Ui, unit: Unit) {
        let (mut removed, mut clear, mut covered) = (None, false, false);
        let many = self.boxes.len() > 1;
        let corner = |ui: &mut Ui| clear = many && quiet_button(ui, "Clear", "Clear all boxes");
        widgets::card(ui, "Boxes", corner, |ui| {
            if self.boxes.is_empty() {
                let text = "Drag across the photo to find the highest, lowest and average \
                            temperature of an area.";
                widgets::invitation(ui, icons::BOUNDING_BOX, text);
            }
            for (i, shown) in self.boxes.iter().enumerate() {
                if i > 0 {
                    ui.add_space(3.0);
                    ui.separator();
                }
                let (name, area) = (shown.name(), shown.area);
                ui.horizontal(|ui| {
                    let (badge, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    ui.painter().rect_filled(badge, 5.0, theme::BOX);
                    let label = RichText::new(&name).font(theme::bold(12.0));
                    let label = Label::new(label.color(Color32::BLACK)).selectable(false);
                    ui.put(badge, label);
                    let (width, height) = (area.right - area.left + 1, area.bottom - area.top + 1);
                    let size = format!("{width} × {height} px");
                    ui.label(RichText::new(size).small().color(theme::FAINT));
                    let right = egui::Layout::right_to_left(egui::Align::Center);
                    ui.with_layout(right, |ui| {
                        if widgets::remove_button(ui, &format!("Remove box {name}")) {
                            removed = Some(shown.id);
                        }
                    });
                });
                let found = self.temperatures().and_then(|t| t.summary(area, unit));
                // Everything in a box can be covered, which is not the same.
                let missing = match self.temperatures() {
                    Some(_) => self.no_reading(),
                    None => NO_SCALE,
                };
                let text = |reading: fn(Summary) -> Reading| {
                    found.map_or(missing.into(), |found| show(reading(found), unit))
                };
                let values = [
                    ("Highest", theme::HOT, text(|f| f.highest.reading)),
                    ("Lowest", theme::COLD, text(|f| f.lowest.reading)),
                    ("Average", theme::BOX, text(|f| f.average)),
                ];
                widgets::values(ui, &values);
                covered |= found.is_some_and(|found| found.covered > 0);
            }
            if covered {
                ui.add_space(2.0);
                let text = if self.is_from_handheld() {
                    "Pixels that the camera could not measure are left out."
                } else {
                    "Pixels hidden by a mark or number are left out."
                };
                ui.label(RichText::new(text).small().color(theme::FAINT));
            }
        });
        if clear {
            self.boxes.clear();
        }
        if let Some(id) = removed {
            self.boxes.retain(|b| b.id != id);
        }
    }

    /// Nothing without temperatures.
    fn whole_photo_card(&self, ui: &mut Ui, unit: Unit) {
        let everything = Selection::everything(self.size);
        let found = self.temperatures();
        let Some(found) = found.and_then(|t| t.summary(everything, unit)) else {
            return;
        };
        widgets::card(
            ui,
            "Whole photo",
            |_| {},
            |ui| {
                let values = [
                    ("Highest", theme::HOT, show(found.highest.reading, unit)),
                    ("Lowest", theme::COLD, show(found.lowest.reading, unit)),
                    ("Average", theme::SOFT, show(found.average, unit)),
                ];
                widgets::values(ui, &values);
                if let Source::Numbers(numbers) = &self.source
                    && numbers.are_certain()
                {
                    ui.add_space(6.0);
                    widgets::banner(ui, Tone::Good, &numbers.check(unit));
                }
            },
        );
    }

    /// Where someone says how warm things really are, for a camera or photo that
    /// does not.
    fn known_card(&mut self, ui: &mut Ui, unit: Unit) {
        let last = self.selected.last();
        let spot = self.spots.iter().find(|spot| Some(&spot.number) == last);
        let (spot, by_finger) = (spot.copied(), self.by_finger);
        let Source::Numbers(numbers) = &mut self.source else {
            return;
        };
        let mut forget = false;
        let is_remembered = numbers.is_remembered();
        let corner = |ui: &mut Ui| {
            forget = is_remembered && quiet_button(ui, "Forget", "Forget this camera");
        };
        widgets::card(ui, "Known temperatures", corner, |ui| {
            let tone = if numbers.is_settled() {
                Tone::Good
            } else {
                Tone::Warning
            };
            let mut text = numbers.check(unit);
            if let Some(advice) = numbers.advice(unit) {
                text = format!("{text} {advice}");
            }
            widgets::banner(ui, tone, &text);
            let mut removed = None;
            for (i, known) in numbers.known().iter().enumerate() {
                if known_row(ui, known, numbers.reading_of(known, unit), unit) {
                    removed = Some(i);
                }
            }
            if let Some(i) = removed {
                numbers.remove(i);
            }
            if let Some(spot) = spot {
                ui.add_space(4.0);
                known_field(ui, numbers, spot, unit, by_finger);
            }
        });
        if forget {
            numbers.forget();
        }
    }

    fn printed_card(&mut self, ui: &mut Ui) {
        let (check, by_finger) = (self.check(), self.by_finger);
        let Source::Estimated { printed, .. } = &mut self.source else {
            return;
        };
        let corner = |ui: &mut Ui| widgets::unit_switch(ui, &mut printed.unit, "Printed in");
        let fields = [
            ("Hottest", theme::HOT, &mut printed.hottest),
            ("Centre", theme::TEXT, &mut printed.centre),
            ("Coldest", theme::COLD, &mut printed.coldest),
        ];
        widgets::card(ui, "Printed on the photo", corner, |ui| {
            ui.columns(fields.len(), |columns| {
                for (ui, (name, colour, text)) in columns.iter_mut().zip(fields) {
                    let label = ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (area, _) = ui.allocate_exact_size(vec2(7.0, 14.0), Sense::hover());
                        ui.painter().circle_filled(area.center(), 3.5, colour);
                        ui.label(RichText::new(name).small().color(theme::SOFT))
                    });
                    let id = egui::Id::new(("printed", name));
                    field(ui, id, text, "Not read", f32::INFINITY, by_finger)
                        .labelled_by(label.inner.id);
                }
            });
            ui.add_space(6.0);
            match check {
                Ok(text) => widgets::banner(ui, Tone::Good, &text),
                Err(text) => widgets::banner(ui, Tone::Warning, &text),
            }
        });
    }
}

/// Returns whether it is to be removed. `reads` is what the photo says there.
fn known_row(ui: &mut Ui, known: &Known, reads: Option<f32>, unit: Unit) -> bool {
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (area, _) = ui.allocate_exact_size(vec2(8.0, 24.0), Sense::hover());
        ui.painter().circle_filled(area.center(), 4.0, theme::KNOWN);
        let typed = known.unit.convert(known.temperature, unit);
        let typed = show(Reading::exactly(typed), unit);
        let text = RichText::new(&typed).font(theme::bold(14.0));
        ui.label(text.color(theme::TEXT));
        if let Some(reads) = reads {
            let text = format!("reads {}", show(Reading::exactly(reads), unit));
            ui.label(RichText::new(text).small().color(theme::FAINT));
        }
        let right = egui::Layout::right_to_left(Align::Center);
        let name = format!("Remove known {typed}");
        ui.with_layout(right, |ui| widgets::remove_button(ui, &name))
            .inner
    });
    row.inner
}

/// Takes the real temperature of the selected spot.
fn known_field(ui: &mut Ui, numbers: &mut Numbers, spot: Spot, unit: Unit, by_finger: bool) {
    let name = format!("Real temperature of spot {}", spot.number);
    if numbers.number_at(spot.column, spot.row).is_none() {
        let text = format!(
            "Spot {} cannot be used here: it is covered, or pure white or black.",
            spot.number
        );
        ui.label(RichText::new(text).small());
        return;
    }
    let label = ui.label(RichText::new(name).small().color(theme::SOFT));
    // As high as the button, so that both are in the middle of it.
    ui.spacing_mut().interact_size.y = 32.0;
    ui.horizontal(|ui| {
        let (id, text) = (egui::Id::new("known"), &mut numbers.typed);
        let edit = field(ui, id, text, unit.symbol(), 110.0, by_finger).labelled_by(label.id);
        let is_possible = |t: &f32| POSSIBLE.contains(&unit.convert(*t, Unit::Celsius));
        let typed = number(&numbers.typed).filter(is_possible);
        let button = widgets::button(ui, icons::CHECK, "Use", Look::Normal, typed.is_some());
        let entered = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if let (Some(temperature), true) = (typed, button.clicked() || entered) {
            numbers.add(Known {
                column: spot.column,
                row: spot.row,
                temperature,
                unit,
            });
        }
    });
}

/// Takes a temperature. Without a fixed `id`, it would lose the focus when the bar
/// at the bottom hides for a phone's keyboard.
pub fn field(
    ui: &mut Ui,
    id: egui::Id,
    text: &mut String,
    hint: &str,
    width: f32,
    by_finger: bool,
) -> egui::Response {
    let edit = egui::TextEdit::singleline(text)
        .id(id)
        .font(theme::bold(14.0))
        .hint_text(RichText::new(hint).font(theme::body(13.0)))
        .margin(vec2(9.0, 6.0))
        .desired_width(width);
    let edit = ui.add(edit);
    keep_in_sight(ui, &edit);
    if by_finger && edit.gained_focus() {
        select_all(ui, &edit, text);
    }
    edit
}

/// Scrolls to a field that is typed in, also when a phone's keyboard comes up.
fn keep_in_sight(ui: &Ui, field: &egui::Response) {
    let id = field.id.with("room");
    if !field.has_focus() {
        ui.data_mut(|data| data.remove::<f32>(id));
        return;
    }
    let room = ui.clip_rect().height();
    if ui.data(|data| data.get_temp(id)) != Some(room) {
        ui.data_mut(|data| data.insert_temp(id, room));
        field.scroll_to_me_animation(Some(Align::Center), ScrollAnimation::none());
    }
}

/// On a phone it is hard to hit the right place in a short number, so typing
/// replaces all of it. Another tap puts the cursor where the finger is.
fn select_all(ui: &Ui, field: &egui::Response, text: &str) {
    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), field.id) {
        let everything = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
        state.cursor.set_char_range(Some(everything));
        state.store(ui.ctx(), field.id);
    }
}

/// Returns whether it was clicked, and whether it is to be removed.
fn spot_row(ui: &mut Ui, spot: Spot, reading: &str, selected: bool) -> (bool, bool) {
    let size = vec2(ui.available_width(), 32.0);
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        let name = format!("Spot {}: {reading}", spot.number);
        WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, name)
    });
    let painter = ui.painter();
    if selected {
        painter.rect_filled(area, 7.0, theme::tint(theme::SPOT));
    } else if response.hovered() {
        painter.rect_filled(area, 7.0, theme::RAISED);
    }
    if response.has_focus() {
        let ring = Stroke::new(1.5, theme::SOFT);
        painter.rect_stroke(area, 7.0, ring, StrokeKind::Inside);
    }
    let chip = area.left_center() + vec2(18.0, 0.0);
    let colour = if selected { theme::SPOT } else { theme::SOFT };
    painter.circle_stroke(chip, 9.0, Stroke::new(1.5, colour));
    let (middle, font) = (Align2::CENTER_CENTER, theme::bold(11.0));
    painter.text(chip, middle, spot.number, font, colour);
    let left = area.left_center() + vec2(36.0, 0.0);
    let name = format!("Spot {}", spot.number);
    painter.text(
        left,
        Align2::LEFT_CENTER,
        name,
        theme::body(13.5),
        theme::SOFT,
    );
    let right = area.right_center() - vec2(36.0, 0.0);
    let font = theme::bold(14.0);
    painter.text(right, Align2::RIGHT_CENTER, reading, font, theme::TEXT);

    let place =
        egui::Rect::from_center_size(area.right_center() - vec2(17.0, 0.0), Vec2::splat(24.0));
    let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(place));
    let removed = widgets::remove_button(&mut corner, &format!("Remove spot {}", spot.number));
    (response.clicked(), removed)
}

pub fn quiet_button(ui: &mut Ui, text: &str, name: &str) -> bool {
    let button = Label::new(RichText::new(text).small().color(theme::SOFT));
    let response = ui.add(button.selectable(false).sense(Sense::click()));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    response.on_hover_text(name).clicked()
}
