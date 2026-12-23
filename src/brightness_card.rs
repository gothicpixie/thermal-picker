//! The card that sets how bright each temperature is in the picture.

use std::ops::RangeInclusive;

use eframe::egui::{
    Color32, CursorIcon, Id, Key, Mesh, PointerButton, Pos2, Rect, RichText, Sense, Shape, Stroke,
    Ui, WidgetInfo, pos2, remap, remap_clamp, vec2,
};

use crate::brightness::{Curve, Range};
use crate::open_photo::number;
use crate::panel::{field, quiet_button};
use crate::temperatures::{POSSIBLE, Unit};
use crate::theme;
use crate::widgets::{self, Tone};

/// Of the picture's darkest and brightest temperature.
const NAMES: [&str; 2] = ["Black", "White"];
/// In °C. Dragging stops when the two are this close.
const CLOSEST: f32 = 0.1;

/// How a photo with measured temperatures is drawn.
#[derive(Default)]
pub struct Brightness {
    /// `None` while nobody knows how warm anything is.
    scene: Option<Scene>,
    /// `None` for the automatic picture.
    pub chosen: Option<Range>,
    /// Until `take_change` is called.
    is_changed: bool,
    drag: Option<Drag>,
    /// Black, then white, in `unit`.
    typed: [String; 2],
    unit: Option<Unit>,
    /// Whether what was typed makes no sense.
    is_wrong: bool,
}

/// What is in the photo. All temperatures are in °C.
struct Scene {
    /// NaN where nothing was measured.
    celsius: Vec<f32>,
    /// From the coldest to the warmest.
    all: RangeInclusive<f32>,
    /// Without the few most extreme pixels.
    usual: Range,
    /// How many pixels have each temperature, in parts of `all` that are equally
    /// wide. The most is 1.
    bars: Vec<f32>,
}

#[derive(Clone)]
struct Drag {
    /// Black is 0.
    which: usize,
    /// Where it was pressed, to the right of the middle.
    offset: f32,
    /// This must not change below the pointer.
    axis: RangeInclusive<f32>,
}

impl Scene {
    /// `None` if there is nothing to choose from.
    fn new(celsius: Vec<f32>) -> Option<Self> {
        let known = || celsius.iter().copied().filter(|t| t.is_finite());
        let (coldest, warmest) = (known().reduce(f32::min)?, known().reduce(f32::max)?);
        let space = (1.0 - (warmest - coldest)).max(0.0) / 2.0;
        let coldest = (coldest - space).max(POSSIBLE.start);
        let warmest = (warmest + space).min(POSSIBLE.end - 1.0);
        let all = Range::new(coldest, warmest)?;
        let usual = Curve::new(&celsius)?.ends();
        let usual = Range::new(usual.0, usual.1).filter(|usual| usual.width() >= CLOSEST);

        const COUNT: usize = 96;
        let mut bars = vec![0.0f32; COUNT];
        for t in known() {
            let bar = (t - coldest) / all.width() * COUNT as f32;
            bars[(bar as usize).min(COUNT - 1)] += 1.0;
        }
        // The root keeps small things visible beside a large wall.
        let most = bars.iter().copied().fold(1.0, f32::max);
        bars.iter_mut().for_each(|bar| *bar = (*bar / most).sqrt());
        Some(Self {
            celsius,
            all: coldest..=warmest,
            usual: usual.unwrap_or(all),
            bars,
        })
    }
}

impl Brightness {
    /// Call when the temperatures of the photo are known, or have changed.
    pub fn measured(&mut self, celsius: Option<Vec<f32>>) {
        self.scene = celsius.and_then(Scene::new);
        self.drag = None;
        self.is_changed = true;
    }

    pub fn restore(&mut self, chosen: Option<Range>) {
        self.chosen = chosen;
        self.is_changed = true;
    }

    pub fn is_being_dragged(&self) -> bool {
        self.drag.is_some()
    }

    /// Whether `draw` would give a different answer than before.
    pub fn take_change(&mut self) -> bool {
        std::mem::take(&mut self.is_changed)
    }

    /// How bright each pixel is. `None` for the automatic picture.
    pub fn draw(&self) -> Option<Vec<u8>> {
        Some(self.chosen?.draw(&self.scene.as_ref()?.celsius))
    }

    /// What someone who only has the picture should know.
    pub fn note(&self, unit: Unit) -> Option<String> {
        let chosen = self.chosen.filter(|_| self.scene.is_some())?;
        let [black, white] = texts(chosen, unit);
        let symbol = unit.symbol();
        Some(format!(
            "In the picture, {black} {symbol} and colder is black, and {white} {symbol} and \
             warmer is white."
        ))
    }

    fn choose(&mut self, chosen: Option<Range>) {
        self.is_changed |= chosen != self.chosen;
        self.chosen = chosen;
        self.is_wrong = false;
    }

    /// Nothing without temperatures.
    pub fn card(&mut self, ui: &mut Ui, unit: Unit, by_finger: bool) {
        let Some(scene) = &self.scene else { return };
        let shown = self.chosen.unwrap_or(scene.usual);
        let mut start_over = false;
        let can_start_over = self.chosen.is_some() || self.is_wrong;
        let corner = |ui: &mut Ui| {
            if can_start_over {
                start_over = quiet_button(ui, "Back to automatic", "Automatic brightness");
            } else {
                ui.label(RichText::new("Automatic").small().color(theme::FAINT));
            }
        };
        widgets::card(ui, "Brightness", corner, |ui| {
            self.handles(ui, shown, unit, by_finger);
            ui.add_space(4.0);
            self.fields(ui, shown, unit, by_finger);
            ui.add_space(4.0);
            if self.is_wrong {
                widgets::banner(ui, Tone::Warning, &self.problem(unit));
            }
            let text = "Bring black and white closer together to see small differences. The \
                        readings stay the same.";
            ui.label(RichText::new(text).small().color(theme::FAINT));
        });
        if start_over {
            self.choose(None);
        }
        if self.is_changed || start_over {
            ui.ctx().request_repaint();
        }
    }

    /// How many pixels have each temperature, and a handle each for black and white.
    fn handles(&mut self, ui: &mut Ui, shown: Range, unit: Unit, by_finger: bool) {
        const BARS: f32 = 46.0;
        const KNOB: f32 = 7.0;
        let Some(scene) = &self.scene else { return };
        let size = vec2(ui.available_width(), BARS + 2.0 * KNOB + 6.0);
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        let across = area.left() + KNOB + 1.0..=area.right() - KNOB - 1.0;
        if across.start() >= across.end() {
            return;
        }
        let axis = match &self.drag {
            Some(drag) => drag.axis.clone(),
            // What was typed can be beyond the photo's own temperatures.
            None => scene.all.start().min(shown.black)..=scene.all.end().max(shown.white),
        };
        let x = |t: f32| remap(t, axis.clone(), across.clone());
        let places = [shown.black, shown.white].map(|t| x(t).clamp(*across.start(), *across.end()));

        let painter = ui.painter().clone();
        let box_area = Rect::from_min_max(area.min, pos2(area.right(), area.top() + BARS));
        painter.rect_filled(box_area, 6.0, theme::CANVAS);
        let bottom = box_area.bottom();
        let width = (scene.all.end() - scene.all.start()) / scene.bars.len() as f32;
        for (i, bar) in scene.bars.iter().enumerate().filter(|(_, bar)| **bar > 0.0) {
            let left = scene.all.start() + i as f32 * width;
            let is_between = (shown.black..=shown.white).contains(&(left + width / 2.0));
            let colour = if is_between { theme::SOFT } else { theme::LINE };
            let height = (bar * (BARS - 6.0)).max(1.5);
            let bar = Rect::from_x_y_ranges(x(left)..=x(left + width), bottom - height..=bottom);
            painter.rect_filled(bar, 0.0, colour);
        }

        let y = area.bottom() - KNOB - 1.0;
        let track = |from: f32, to: f32| Rect::from_x_y_ranges(from..=to, y - 2.5..=y + 2.5);
        painter.rect_filled(track(area.left(), area.right()), 2.5, theme::RAISED);
        if self.chosen.is_some() {
            painter.rect_filled(track(area.left(), places[0]), 2.5, Color32::BLACK);
            painter.rect_filled(track(places[1], area.right()), 2.5, Color32::WHITE);
            let between = track(places[0], places[1]);
            painter.add(gradient(between, Color32::BLACK, Color32::WHITE));
        }

        let middle = (places[0] + places[1]) / 2.0;
        let reach = if by_finger { 24.0 } else { 12.0 };
        let sides = [f32::NEG_INFINITY..=middle, middle..=f32::INFINITY];
        let mut dragged = None;
        for (i, (place, side)) in places.into_iter().zip(sides).enumerate() {
            let near = Rect::from_x_y_ranges(place - reach..=place + reach, area.y_range());
            let side = Rect::from_x_y_ranges(side, area.y_range());
            // Everywhere else, a finger scrolls.
            let near = near.intersect(side).intersect(area.expand2(vec2(8.0, 0.0)));
            let handle = ui.interact(near, ui.id().with(("handle", i)), Sense::DRAG);
            let value = Unit::Celsius.convert([shown.black, shown.white][i], unit);
            let name = format!("{} handle", NAMES[i]);
            handle.widget_info(|| WidgetInfo::slider(true, value.into(), &name));
            if handle.hovered() || handle.dragged() {
                ui.set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            if handle.drag_started_by(PointerButton::Primary)
                && let Some(at) = handle.interact_pointer_pos()
            {
                // Leaving a field uses what was typed, and dragging goes on from there.
                ui.memory_mut(|memory| NAMES.map(|name| memory.surrender_focus(field_id(name))));
                self.drag = Some(Drag {
                    which: i,
                    offset: at.x - place,
                    axis: axis.clone(),
                });
            }
            if handle.dragged_by(PointerButton::Primary) {
                dragged = handle
                    .interact_pointer_pos()
                    .zip(Some(handle.drag_delta().x));
            }

            let is_near = handle.hovered() || handle.dragged();
            let line = Stroke::new(1.5, if is_near { theme::TEXT } else { theme::SOFT });
            painter.vline(place, box_area.top()..=y, line);
            let colour = [Color32::BLACK, Color32::WHITE][i];
            painter.circle(pos2(place, y), KNOB, colour, line);
        }

        let Some((at, moved)) = dragged else {
            // The picture was only a quick one until now.
            self.is_changed |= self.drag.take().is_some();
            return;
        };
        let Some(drag) = self.drag.as_ref().filter(|_| moved != 0.0) else {
            return;
        };
        let to = remap_clamp(at.x - drag.offset, across, drag.axis.clone());
        let chosen = match drag.which {
            0 => Range::new(to.min(shown.white - CLOSEST), shown.white),
            _ => Range::new(shown.black, to.max(shown.black + CLOSEST)),
        };
        if chosen.is_some() {
            self.choose(chosen);
        }
    }

    /// For exact temperatures.
    fn fields(&mut self, ui: &mut Ui, shown: Range, unit: Unit, by_finger: bool) {
        let is_typing = ui.memory(|memory| {
            let mut ids = NAMES.map(field_id).into_iter();
            ids.any(|id| memory.has_focus(id) || memory.had_focus_last_frame(id))
        });
        let is_kept = is_typing || self.is_wrong && self.unit == Some(unit);
        if self.unit.is_none() || !is_kept {
            self.typed = texts(shown, unit);
            self.unit = Some(unit);
            self.is_wrong = false;
        }
        let (mut is_entered, mut is_given_up) = (false, false);
        ui.columns(2, |columns| {
            for (i, ui) in columns.iter_mut().enumerate() {
                let label = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (area, _) = ui.allocate_exact_size(vec2(9.0, 14.0), Sense::hover());
                    let colour = [Color32::BLACK, Color32::WHITE][i];
                    let line = Stroke::new(1.0, theme::SOFT);
                    ui.painter().circle(area.center(), 4.0, colour, line);
                    let name = format!("{} ({})", NAMES[i], unit.symbol());
                    ui.label(RichText::new(name).small().color(theme::SOFT))
                });
                let (id, text) = (field_id(NAMES[i]), &mut self.typed[i]);
                let edit = field(ui, id, text, unit.symbol(), f32::INFINITY, by_finger);
                let edit = edit.labelled_by(label.inner.id);
                is_entered |= edit.lost_focus();
                is_given_up |= edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape));
            }
        });
        if is_entered {
            // The card says something else from now on.
            ui.ctx().request_repaint();
        }
        if is_given_up {
            self.typed = texts(shown, self.unit.unwrap_or(unit));
            self.is_wrong = false;
        } else if is_entered {
            self.enter(shown);
        }
    }

    /// Uses what was typed.
    fn enter(&mut self, shown: Range) {
        let Some(unit) = self.unit else { return };
        let before = texts(shown, unit);
        if self.typed == before {
            self.is_wrong = false;
            return;
        }
        let typed = |i: usize| number(&self.typed[i]).map(|t| unit.convert(t, Unit::Celsius));
        let exactly = |i: usize, shown: f32| match self.typed[i] == before[i] {
            true => Some(shown),
            false => typed(i),
        };
        let range = |black: Option<f32>, white: Option<f32>| Range::new(black?, white?);
        let exact = range(exactly(0, shown.black), exactly(1, shown.white));
        // 68.04 is shown as 68.0, and typing 68.1 for the other has to work.
        match exact.or_else(|| range(typed(0), typed(1))) {
            Some(range) => self.choose(Some(range)),
            None => self.is_wrong = true,
        }
    }

    /// Why what was typed makes no sense.
    fn problem(&self, unit: Unit) -> String {
        let typed = self.typed.iter().map(|text| number(text));
        let Some(typed) = typed.collect::<Option<Vec<f32>>>() else {
            return "Type a number for black and for white.".into();
        };
        let is_possible = |t: &f32| POSSIBLE.contains(&unit.convert(*t, Unit::Celsius));
        if !typed.iter().all(is_possible) {
            return "Nothing can be that cold or that hot.".into();
        }
        let symbol = unit.symbol();
        format!("White has to be at least 0.1 {symbol} warmer than black.")
    }
}

fn field_id(name: &str) -> Id {
    Id::new(("brightness", name))
}

fn texts(range: Range, unit: Unit) -> [String; 2] {
    [range.black, range.white].map(|t| format!("{:.1}", Unit::Celsius.convert(t, unit)))
}

fn gradient(area: Rect, left: Color32, right: Color32) -> Shape {
    let mut mesh = Mesh::default();
    let corners: [(Pos2, Color32); 4] = [
        (area.left_top(), left),
        (area.right_top(), right),
        (area.left_bottom(), left),
        (area.right_bottom(), right),
    ];
    for (at, colour) in corners {
        mesh.colored_vertex(at, colour);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    Shape::mesh(mesh)
}
