//! What the camera sees, to aim it before taking a photo.

use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, Key, Layout, Pos2, Rect, Response, RichText, Sense,
    Shape, Stroke, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, vec2,
};
use egui_phosphor::regular as icons;

use crate::camera::{Camera, CameraError, Driver, Frame, SLOW_WARM_UP, Sight};
use crate::model::Remembered;
use crate::photo::SIZE;
use crate::temperatures::{Selection, Unit};
use crate::theme;
use crate::view::{self, View};
use crate::widgets::{self, Look};

/// Starting the camera takes 20 seconds, so it stays on for the next photo.
const STAYS_ON: Duration = Duration::from_secs(300);

pub struct Aim {
    camera: Camera,
    /// Whether to redraw the window for every frame.
    is_shown: Arc<AtomicBool>,
    last_shown: Instant,
    sight: Option<Sight>,
    texture: Option<egui::TextureHandle>,
    was_ready: bool,
}

pub enum Choice {
    Take(Frame),
    Cancel,
}

impl Aim {
    pub fn start(ctx: &egui::Context, driver: Driver, cameras: Arc<Remembered>) -> Self {
        let is_shown = Arc::new(AtomicBool::new(true));
        let (ctx, wanted) = (ctx.clone(), is_shown.clone());
        let wake = move || {
            if wanted.load(Ordering::Relaxed) {
                ctx.request_repaint();
            }
        };
        Self {
            camera: Camera::start(driver, cameras, wake),
            is_shown,
            last_shown: Instant::now(),
            sight: None,
            texture: None,
            was_ready: false,
        }
    }

    pub fn is_shown(&self) -> bool {
        self.is_shown.load(Ordering::Relaxed)
    }

    pub fn show(&mut self) {
        self.is_shown.store(true, Ordering::Relaxed);
        self.was_ready = false;
    }

    pub fn hide(&mut self, ctx: &egui::Context) {
        self.is_shown.store(false, Ordering::Relaxed);
        self.last_shown = Instant::now();
        self.sight = None;
        ctx.request_repaint_after(STAYS_ON + Duration::from_secs(1));
    }

    /// Whether the camera has been on for long enough without being used.
    pub fn is_idle(&self) -> bool {
        !self.is_shown() && self.last_shown.elapsed() > STAYS_ON
    }

    /// Looks at the newest frame.
    pub fn update(&mut self, ctx: &egui::Context) -> Result<(), CameraError> {
        let Some(sight) = self.camera.take_latest()? else {
            return Ok(());
        };
        if self.is_shown() {
            let size = sight.frame.model.size;
            let brightness = &sight.frame.brightness;
            let picture = ColorImage::from_gray([size.columns, size.rows], brightness);
            let options = egui::TextureOptions::LINEAR;
            match &mut self.texture {
                Some(texture) => texture.set(picture, options),
                None => self.texture = Some(ctx.load_texture("camera", picture, options)),
            }
            self.sight = Some(sight);
        }
        Ok(())
    }

    pub fn ui(&mut self, ui: &mut Ui, unit: Unit) -> Option<Choice> {
        const CONTROLS: f32 = 116.0;
        /// With room for a second line of text.
        const CONTROLS_NARROW: f32 = 134.0;
        const CONTROLS_BESIDE: f32 = 190.0;
        let progress = self.sight.as_ref().map_or(0.0, |sight| sight.warm_up);
        let is_ready = progress >= 1.0;
        let whole = ui.available_rect_before_wrap();
        // On a phone held sideways, the picture needs the height.
        let is_sideways = whole.height() < 420.0 && whole.width() > whole.height() * 1.4;
        let (above, below) = if is_sideways {
            whole.split_left_right_at_x(whole.right() - CONTROLS_BESIDE)
        } else {
            let is_narrow = whole.width() < 520.0;
            let height = if is_narrow { CONTROLS_NARROW } else { CONTROLS };
            whole.split_top_bottom_at_y(whole.bottom() - height)
        };

        let model = self.sight.as_ref().map(|sight| &sight.frame.model);
        let is_confirmed = model.is_none_or(|model| model.confirmed);
        let size = model.map_or(SIZE, |model| model.size);
        let area = view::fit(above, size);
        let response = ui.allocate_rect(area, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, "Camera"));
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 8.0, theme::SURFACE);
        if let (Some(texture), Some(sight)) = (&self.texture, &self.sight) {
            view::draw_photo(&painter, area, texture.id(), 8.0);
            if is_ready {
                draw_temperatures(&painter, View::new(area, size, false), &sight.frame, unit);
            }
        } else {
            let place = Rect::from_center_size(area.center(), Vec2::splat(28.0));
            egui::Spinner::new().color(theme::SOFT).paint_at(ui, place);
        }
        let (state, colour) = match (is_ready, is_confirmed) {
            (false, _) => ("Calibrating", theme::WARNING),
            (true, false) => ("Ready · new camera", theme::WARNING),
            (true, true) => ("Ready", theme::COLD),
        };
        draw_state(&painter, area.left_top() + vec2(12.0, 12.0), state, colour);

        let mut choice = None;
        let middle = if is_sideways {
            below.center() - vec2(0.0, 40.0)
        } else {
            Pos2::new(below.center().x, below.top() + 50.0)
        };
        let shutter = shutter(ui, middle, progress);
        if is_ready && !self.was_ready {
            // So that the space bar and Enter take the photo.
            shutter.request_focus();
        }
        self.was_ready = is_ready;
        if shutter.clicked() && is_ready {
            choice = self.sight.as_ref().map(|s| Choice::Take(s.frame.clone()));
        }
        let beside = if is_sideways {
            vec2(0.0, 62.0)
        } else {
            vec2(-104.0, 0.0)
        };
        let place = Rect::from_center_size(middle + beside, vec2(90.0, 32.0));
        let cancel = ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
            widgets::button(ui, icons::X, "Cancel", Look::Normal, true).clicked()
        });
        if cancel.inner || ui.input(|i| i.key_pressed(Key::Escape)) {
            choice = Some(Choice::Cancel);
        }
        let hint = match (is_ready, is_confirmed) {
            (false, _) if progress >= SLOW_WARM_UP => {
                "Still calibrating. This can take over a minute if the camera was just off."
            }
            (false, _) => "The camera is calibrating itself. This takes about 20 seconds.",
            (true, false) => "Take a photo of something whose temperature you know.",
            (true, true) => "Aim the camera, then take the photo.",
        };
        let (offset, height) = if is_sideways {
            (118.0, 72.0)
        } else {
            (52.0, 18.0)
        };
        let room = vec2(below.width() - 12.0, height);
        let place = Rect::from_center_size(middle + vec2(0.0, offset), room);
        let hint = RichText::new(hint).color(theme::SOFT);
        let text = UiBuilder::new().max_rect(place);
        ui.scope_builder(text.layout(Layout::top_down(Align::Center)), |ui| {
            ui.label(hint)
        });
        choice
    }
}

/// The round button that takes the photo. Its ring fills up until it is ready.
fn shutter(ui: &mut Ui, middle: Pos2, progress: f32) -> Response {
    const RADIUS: f32 = 31.0;
    let is_ready = progress >= 1.0;
    let area = Rect::from_center_size(middle, Vec2::splat(RADIUS * 2.0 + 4.0));
    let sense = if is_ready {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(area, ui.id().with("shutter"), sense);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, is_ready, "Take photo"));

    let painter = ui.painter();
    let ring = |share: f32, colour: Color32| {
        let steps = (share * 90.0).ceil() as usize;
        let point = |i: usize| {
            let turn = (i as f32 / steps as f32 * share - 0.25) * TAU;
            middle + Vec2::angled(turn) * RADIUS
        };
        if steps > 0 {
            let points = (0..=steps).map(point).collect();
            painter.add(Shape::line(points, Stroke::new(3.5, colour)));
        }
    };
    let (core, icon) = if is_ready {
        (theme::ACCENT, theme::ON_ACCENT)
    } else {
        (theme::CARD, theme::FAINT)
    };
    if is_ready {
        let colour = if response.has_focus() || response.hovered() {
            Color32::WHITE
        } else {
            theme::SOFT
        };
        painter.circle_stroke(middle, RADIUS, Stroke::new(3.5, colour));
    } else {
        painter.circle_stroke(middle, RADIUS, Stroke::new(3.5, theme::LINE));
        // Frames come 25 times a second, but the ring should not jump.
        let id = response.id.with("progress");
        ring(
            ui.ctx().animate_value_with_time(id, progress, 0.4),
            theme::ACCENT,
        );
    }
    let pressed = ui
        .ctx()
        .animate_bool(response.id, response.is_pointer_button_down_on());
    painter.circle_filled(middle, RADIUS - 6.0 - 2.0 * pressed, core);
    let (centre, font) = (Align2::CENTER_CENTER, theme::body(24.0));
    painter.text(middle, centre, icons::CAMERA, font, icon);
    response
}

/// A small tag with a coloured dot in the corner of the picture.
fn draw_state(painter: &egui::Painter, at: Pos2, text: &str, colour: Color32) {
    let text = painter.layout_no_wrap(text.into(), theme::bold(12.5), Color32::WHITE);
    let size = text.size() + vec2(32.0, 10.0);
    let area = Rect::from_min_size(at, size);
    painter.rect_filled(area, size.y / 2.0, Color32::from_black_alpha(190));
    painter.circle_filled(area.left_center() + vec2(14.0, 0.0), 4.0, colour);
    painter.galley(area.min + vec2(23.0, 5.0), text, Color32::WHITE);
}

/// The highest, lowest and middle temperature.
fn draw_temperatures(painter: &egui::Painter, view: View, frame: &Frame, unit: Unit) {
    let Some(temperatures) = frame.temperatures() else {
        return;
    };
    let size = frame.model.size;
    let Some(found) = temperatures.summary(Selection::everything(size), unit) else {
        return;
    };
    for (pixel, colour) in [(found.highest, theme::HOT), (found.lowest, theme::COLD)] {
        let at = view.cell_area(pixel.column, pixel.row).center();
        view::draw_point(painter, at, colour);
        let text = crate::open_photo::show(pixel.reading, unit);
        view::draw_tag(painter, at, 0.0, &text, colour);
    }
    let (column, row) = (size.columns / 2, size.rows / 2);
    let middle = view.cell_area(column, row).center();
    for (width, colour) in [(4.0, Color32::BLACK), (2.0, Color32::WHITE)] {
        for arm in [vec2(12.0, 0.0), vec2(0.0, 12.0)] {
            painter.line_segment([middle - arm, middle + arm], Stroke::new(width, colour));
        }
    }
    if let Some(reading) = temperatures.at(column, row, unit) {
        let text = crate::open_photo::show(reading, unit);
        view::draw_tag(painter, middle, 20.0, &text, Color32::WHITE);
    }
}
