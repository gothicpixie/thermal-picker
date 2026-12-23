//! What the camera sees, to aim it before taking a photo.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, ColorImage, FontId, Key, Stroke, Ui, WidgetInfo, WidgetType, vec2,
};

use crate::camera::{Camera, CameraError, Driver, Frame, Sight};
use crate::photo::{COLUMNS, ROWS};
use crate::temperatures::{Selection, Unit};
use crate::view::{self, View};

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
    pub fn start(ctx: &egui::Context, driver: Driver) -> Self {
        let is_shown = Arc::new(AtomicBool::new(true));
        let (ctx, wanted) = (ctx.clone(), is_shown.clone());
        let wake = move || {
            if wanted.load(Ordering::Relaxed) {
                ctx.request_repaint();
            }
        };
        Self {
            camera: Camera::start(driver, wake),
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
            let picture = ColorImage::from_gray([COLUMNS, ROWS], &sight.frame.brightness);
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
        let mut choice = None;
        let ready = self.sight.as_ref().filter(|sight| sight.warm_up >= 1.0);
        let is_ready = ready.is_some();
        egui::Panel::bottom("aim").show(ui, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let take = ui.add_enabled(is_ready, egui::Button::new("Take photo"));
                if is_ready && !self.was_ready {
                    // So that the space bar and Enter take the photo.
                    take.request_focus();
                }
                if take.clicked() {
                    choice = ready.map(|sight| Choice::Take(sight.frame.clone()));
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    choice = Some(Choice::Cancel);
                }
                if is_ready {
                    ui.label("Aim the camera, then take the photo.");
                } else {
                    let progress = self.sight.as_ref().map_or(0.0, |sight| sight.warm_up);
                    ui.add(egui::ProgressBar::new(progress).desired_width(120.0));
                    ui.label("The camera is calibrating itself. This takes about 20 seconds.");
                }
            });
        });
        egui::CentralPanel::default().show(ui, |ui| {
            let area = view::fit(ui.available_rect_before_wrap());
            let response = ui.allocate_rect(area, egui::Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, "Camera"));
            let painter = ui.painter_at(area);
            let (Some(texture), Some(sight)) = (&self.texture, &self.sight) else {
                painter.text(
                    area.center(),
                    Align2::CENTER_CENTER,
                    "Starting the camera…",
                    FontId::proportional(20.0),
                    ui.visuals().weak_text_color(),
                );
                return;
            };
            view::draw_photo(&painter, area, texture.id());
            if sight.warm_up >= 1.0 {
                draw_temperatures(&painter, View { area }, &sight.frame, unit);
            }
        });
        self.was_ready = is_ready;
        choice
    }
}

/// The highest, lowest and middle temperature.
fn draw_temperatures(painter: &egui::Painter, view: View, frame: &Frame, unit: Unit) {
    let temperatures = frame.temperatures();
    let everything = Selection::between((0, 0), (COLUMNS - 1, ROWS - 1));
    let Some(found) = temperatures.summary(everything, unit) else {
        return;
    };
    for (pixel, colour) in [
        (found.highest, view::LIGHT_RED),
        (found.lowest, view::LIGHT_GREEN),
    ] {
        let at = view.cell_area(pixel.column, pixel.row).center();
        painter.circle_filled(at, 5.5, Color32::BLACK);
        painter.circle_filled(at, 4.0, colour);
        let text = crate::open_photo::show(pixel.reading, unit);
        view::draw_tag(painter, at, 0.0, &text, colour);
    }
    let (column, row) = (COLUMNS / 2, ROWS / 2);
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
