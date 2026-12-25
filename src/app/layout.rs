//! The window: bars, photo, readings and messages.

use std::time::Duration;

use eframe::egui::output::IMEOutput;
use eframe::egui::{
    self, Align, Align2, ColorImage, Layout, Rect, RichText, Sense, Stroke, TextureFilter,
    TextureHandle, TextureOptions, Ui, UiBuilder, ViewportCommand, vec2,
};
use egui_phosphor::regular as icons;

use super::{About, App};
use crate::aim::Choice;
use crate::settings_page;
use crate::system;
use crate::theme;
use crate::update::Updates;
use crate::widgets::{self, Look, Tone};

/// Narrower than this, the window is laid out as on a phone.
const NARROW: f32 = 760.0;
/// The least a phone held sideways needs for the readings beside the photo.
const SIDEWAYS: f32 = 600.0;
/// Height of the top bar. macOS puts its window buttons in the middle of it.
const BAR: f32 = 52.0;
/// Width of the readings beside the photo.
const PANEL: f32 = 356.0;

impl eframe::App for App {
    /// Keeps clear of a phone's clock, rounded corners and keyboard.
    #[cfg(phone)]
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        input.safe_area_insets = Some(egui::SafeAreaInsets(system::covered()));
    }

    /// Shows behind a phone's clock and at its rounded corners.
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        theme::SURFACE.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.update_title_bar(&ctx);
        self.handle_input(&ctx);
        self.open_chosen(&ctx);
        self.update_camera(&ctx);
        self.update_updates();
        if let Some(photo) = &mut self.photo {
            photo.update_temperatures();
        }
        let room = ctx.content_rect();
        // On a phone held sideways, the photo needs the height more than anything.
        // The keyboard leaves less height, but does not turn the phone.
        let screen = ctx.viewport_rect();
        let is_sideways =
            self.is_phone && screen.width() > screen.height() && room.width() >= SIDEWAYS;
        let is_narrow = room.width() < NARROW && !is_sideways;
        let uncovered = UiBuilder::new().max_rect(room);
        ui.scope_builder(uncovered, |ui| {
            if is_narrow {
                self.phone_bars(ui);
            } else {
                egui::Panel::top("bar").frame(bar_frame(0)).show(ui, |ui| {
                    ui.set_height(BAR);
                    self.toolbar(ui);
                });
            }
            self.content(ui, is_narrow);
        });
        if self.is_typing(&ctx) {
            // egui closes the keyboard when the field is out of sight, as it is
            // for a moment when the keyboard comes up.
            ctx.output_mut(|output| {
                output.ime.get_or_insert(IMEOutput {
                    rect: Rect::ZERO,
                    cursor_rect: Rect::ZERO,
                    should_interrupt_composition: false,
                });
            });
        }
        self.learn();
        self.keep_work();
        self.message(&ctx, is_narrow);
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            draw_drop_target(&ctx);
        }
    }
}

impl App {
    fn update_title_bar(&mut self, ctx: &egui::Context) {
        let is_full_screen = ctx.input(|i| i.viewport().fullscreen);
        if self.was_full_screen != is_full_screen {
            self.was_full_screen = is_full_screen;
            #[cfg(target_os = "macos")]
            crate::title_bar::set_tall(is_full_screen != Some(true));
        }
    }

    fn act(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Open => self.choose_file(ctx),
            Action::Paste => self.paste(ctx),
            Action::TakePhoto => self.aim(ctx),
            Action::Share => self.share_original(),
            Action::Export => self.choose_export(),
        }
    }

    fn can(&self, action: Action) -> bool {
        match action {
            Action::Open | Action::Paste => true,
            Action::TakePhoto => !self.is_aiming(),
            Action::Share => self.shows_photo() && self.original().is_some(),
            Action::Export => self.shows_photo(),
        }
    }

    /// Whether there is such a thing here at all.
    fn has(&self, action: Action) -> bool {
        match action {
            Action::Open | Action::Export => true,
            Action::Paste => !self.is_phone,
            // Computers have the file itself.
            Action::Share => self.is_phone,
            Action::TakePhoto => self.camera.is_some(),
        }
    }

    /// The bar at the top of a wide window.
    fn toolbar(&mut self, ui: &mut Ui) {
        let bar = ui.max_rect();
        let left = title_bar(ui, bar);

        let is_phone = self.is_phone;
        let mut action = None;
        let mut button = |ui: &mut Ui, wanted: Action, look: Look, enabled: bool| {
            let (icon, text) = wanted.label();
            // A phone held sideways has less room than a computer.
            let text = if is_phone { wanted.caption() } else { text };
            let hint = wanted.hint(is_phone);
            let button = widgets::button(ui, icon, text, look, enabled);
            if button.on_hover_text(hint).clicked() {
                action = Some(wanted);
            }
        };
        let can = [
            Action::Open,
            Action::Paste,
            Action::TakePhoto,
            Action::Share,
            Action::Export,
        ]
        .map(|action| self.can(action));
        let mut unit = self.unit;
        let bar = bar
            .with_min_x(bar.left() + left)
            .with_max_x(bar.right() - 14.0);
        let content = UiBuilder::new().max_rect(bar);
        let mut open_settings = false;
        ui.scope_builder(content.layout(Layout::left_to_right(Align::Center)), |ui| {
            button(ui, Action::Open, Look::Normal, can[0]);
            if self.has(Action::Paste) {
                button(ui, Action::Paste, Look::Normal, can[1]);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                open_settings = self.settings_button(ui);
                if self.has(Action::TakePhoto) {
                    button(ui, Action::TakePhoto, Look::Main, can[2]);
                }
                button(ui, Action::Export, Look::Normal, can[4]);
                if self.has(Action::Share) {
                    button(ui, Action::Share, Look::Normal, can[3]);
                }
                ui.add_space(4.0);
                widgets::unit_switch(ui, &mut unit, "Show in");
                ui.add_space(8.0);
                let Some(title) = self.title() else { return };
                // In the middle of the room that is left.
                ui.centered_and_justified(|ui| {
                    let title = RichText::new(title).font(theme::bold(13.5));
                    let title = egui::Label::new(title.color(theme::TEXT));
                    ui.add(title.truncate().selectable(false));
                });
            });
        });
        self.unit = unit;
        if open_settings {
            self.open_settings(ui.ctx());
        }
        if let Some(action) = action {
            self.act(ui.ctx(), action);
        }
    }

    /// Has a dot if there is an update.
    fn settings_button(&self, ui: &mut Ui) -> bool {
        let has_update = self.updates.as_ref().and_then(Updates::newer).is_some();
        let button = widgets::button(ui, icons::GEAR, "Settings", Look::Icon, true);
        if has_update {
            let corner = button.rect.right_top() + vec2(-7.0, 7.0);
            ui.painter().circle_filled(corner, 4.0, theme::ACCENT);
        }
        button.clicked()
    }

    fn title(&self) -> Option<&str> {
        match &self.photo {
            _ if self.shows_settings => None,
            _ if self.is_aiming() => Some("Take a photo"),
            Some(photo) => Some(&photo.name),
            None => None,
        }
    }

    /// The bars above and below everything on a phone, or in a narrow window.
    fn phone_bars(&mut self, ui: &mut Ui) {
        egui::Panel::top("title")
            .frame(bar_frame(0))
            .show(ui, |ui| {
                ui.set_height(BAR);
                let bar = ui.max_rect();
                let left = title_bar(ui, bar);
                let bar = bar
                    .with_min_x(bar.left() + left)
                    .with_max_x(bar.right() - 14.0);
                let content = UiBuilder::new().max_rect(bar);
                ui.scope_builder(content.layout(Layout::right_to_left(Align::Center)), |ui| {
                    if self.settings_button(ui) {
                        self.open_settings(ui.ctx());
                    }
                    let mut unit = self.unit;
                    widgets::unit_switch(ui, &mut unit, "Show in");
                    self.unit = unit;
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let name = RichText::new(self.title().unwrap_or("Thermal Picker"));
                        let name = name.font(theme::bold(15.0)).color(theme::TEXT);
                        ui.add(egui::Label::new(name).truncate().selectable(false));
                    });
                });
            });
        if self.is_aiming() || self.is_typing(ui.ctx()) {
            return;
        }
        let mut chosen = None;
        egui::Panel::bottom("actions")
            .frame(bar_frame(8))
            .show(ui, |ui| {
                let mut actions = vec![
                    Action::Open,
                    Action::TakePhoto,
                    Action::Share,
                    Action::Export,
                ];
                actions.retain(|action| self.has(*action));
                ui.columns(actions.len(), |columns| {
                    for (ui, action) in columns.iter_mut().zip(actions) {
                        let (icon, name) = action.label();
                        let caption = action.caption();
                        if widgets::tab(ui, icon, name, caption, self.can(action)).clicked() {
                            chosen = Some(action);
                        }
                    }
                });
            });
        if let Some(action) = chosen {
            self.act(ui.ctx(), action);
        }
    }

    /// Whether a phone's keyboard takes up half of the screen.
    fn is_typing(&self, ctx: &egui::Context) -> bool {
        self.is_phone && ctx.text_edit_focused()
    }

    fn content(&mut self, ui: &mut Ui, is_narrow: bool) {
        let is_typing = self.is_typing(ui.ctx());
        let margin = if is_narrow { 12.0 } else { 16.0 };
        let canvas = egui::Frame::new().fill(theme::CANVAS).inner_margin(margin);
        let canvas = egui::CentralPanel::default().frame(canvas);
        if self.shows_settings {
            let mut settings = self.settings;
            let updates = self.updates.as_mut();
            let page = |ui: &mut Ui| settings_page::show(ui, &mut settings, updates);
            self.shows_settings = !canvas.show(ui, page).inner;
            self.change_settings(settings);
            return;
        }
        let aim = self.aim.as_mut().filter(|aim| aim.is_shown());
        if let Some(aim) = aim {
            let choice = canvas.show(ui, |ui| aim.ui(ui, self.unit)).inner;
            match choice {
                Some(Choice::Take(frame)) => self.take_photo(ui.ctx(), &frame),
                Some(Choice::Cancel) => aim.hide(ui.ctx()),
                None => {}
            }
            return;
        }
        let Some(photo) = &mut self.photo else {
            let icon = self.icon.get_or_insert_with(|| load_icon(ui.ctx()));
            let (has_camera, is_phone) = (self.camera.is_some(), self.is_phone);
            let start = |ui: &mut Ui| start_screen(ui, icon, has_camera, is_phone);
            let action = canvas.show(ui, start).inner;
            if let Some(action) = action {
                self.act(ui.ctx(), action);
            }
            return;
        };
        if is_narrow {
            canvas.show(ui, |ui| {
                // The photo stays in sight while the readings scroll below it.
                let width = ui.available_width();
                let share = if is_typing { 0.4 } else { 0.6 };
                let shape = photo.size.rows as f32 / photo.size.columns as f32;
                let height = (width * shape).min(ui.available_height() * share);
                ui.allocate_ui(vec2(width, height), |ui| {
                    photo.picture(ui, self.unit, false);
                });
                ui.add_space(4.0);
                let scroll = egui::ScrollArea::vertical().auto_shrink(false);
                scroll.show(ui, |ui| photo.panel(ui, self.unit));
            });
            return;
        }
        egui::Panel::right("readings")
            .exact_size(PANEL)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::SURFACE).inner_margin(12.0))
            .show(ui, |ui| {
                let scroll = egui::ScrollArea::vertical().auto_shrink(false);
                scroll.show(ui, |ui| photo.panel(ui, self.unit));
            });
        canvas.show(ui, |ui| photo.picture(ui, self.unit, true));
    }

    /// A message over the bottom of the window. Problems stay until they are
    /// closed, good news leaves by itself.
    fn message(&mut self, ctx: &egui::Context, is_narrow: bool) {
        const STAYS: f64 = 12.0;
        let now = ctx.input(|i| i.time);
        if let Some(news) = &mut self.news {
            let since = *news.since.get_or_insert(now);
            if now - since > STAYS {
                self.news = None;
            } else {
                let left = Duration::from_secs_f64(STAYS - (now - since) + 0.1);
                ctx.request_repaint_after(left);
            }
        }
        let (tone, text, about) = match (&self.problem, &self.news) {
            (Some(problem), _) => (Tone::Error, problem, None),
            (None, Some(news)) => (Tone::Good, &news.message, Some(&news.about)),
            (None, None) => return,
        };
        let has_button = match about {
            Some(About::File(_) | About::Update) => true,
            Some(About::Nothing) | None => false,
        };
        let (mut close, mut open_settings) = (false, false);
        let width = (ctx.content_rect().width() - 24.0).min(560.0);
        // In the middle of the photo's part of the window, above the line of
        // hints or the bar at the bottom.
        let offset = if is_narrow {
            vec2(0.0, -76.0)
        } else if self.shows_photo() {
            vec2(-PANEL / 2.0, -60.0)
        } else {
            vec2(0.0, -24.0)
        };
        egui::Area::new("message".into())
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, offset)
            .show(ctx, |ui| {
                let shadow = ui.visuals().popup_shadow;
                egui::Frame::new()
                    .fill(theme::CARD)
                    .stroke(Stroke::new(
                        1.0,
                        theme::LINE.lerp_to_gamma(tone.colour(), 0.35),
                    ))
                    .corner_radius(theme::ROUND)
                    .inner_margin(egui::Margin::symmetric(14, 9))
                    .shadow(shadow)
                    .show(ui, |ui| {
                        // Icon, gaps, cross and the button.
                        let others = if has_button { 190.0 } else { 66.0 };
                        let (room, font) = (width - 28.0 - others, theme::body(13.5));
                        let text = ui.painter().layout(text.clone(), font, theme::TEXT, room);
                        ui.horizontal(|ui| {
                            ui.set_min_height(text.size().y.max(28.0));
                            let icon = RichText::new(tone.icon()).font(theme::body(19.0));
                            ui.label(icon.color(tone.colour()));
                            ui.label(text);
                            ui.add_space(4.0);
                            match about {
                                #[cfg_attr(phone, expect(unused_variables))]
                                Some(About::File(file)) => {
                                    let show = if cfg!(target_os = "macos") {
                                        "Show in Finder"
                                    } else {
                                        "Show in folder"
                                    };
                                    if ui.button(show).clicked() {
                                        #[cfg(not(phone))]
                                        system::show_in_folder(file);
                                    }
                                }
                                Some(About::Update) => {
                                    open_settings = ui.button("See what's new").clicked();
                                }
                                Some(About::Nothing) | None => {}
                            }
                            close = widgets::remove_button(ui, "Close message");
                        });
                    });
            });
        if close {
            self.problem = None;
            self.news = None;
        }
        if open_settings {
            self.open_settings(ctx);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Open,
    Paste,
    TakePhoto,
    /// The file as it is.
    Share,
    Export,
}

impl Action {
    /// Its icon and name.
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Open => (icons::FOLDER_OPEN, "Open photo…"),
            Self::Paste => (icons::CLIPBOARD_TEXT, "Paste"),
            Self::TakePhoto => (icons::CAMERA, "Take photo…"),
            Self::Share => (icons::SHARE_NETWORK, "Share original…"),
            Self::Export => (icons::EXPORT, "Export…"),
        }
    }

    /// Where there is little room.
    fn caption(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Paste => "Paste",
            Self::TakePhoto => "Take photo",
            Self::Share => "Share original",
            Self::Export => "Export",
        }
    }

    fn hint(self, is_phone: bool) -> &'static str {
        match self {
            Self::Open => "Open a photo from the camera's phone app, or one taken here",
            Self::Paste => "Open the photo you copied",
            Self::TakePhoto if is_phone => "Use the thermal camera plugged into this device",
            Self::TakePhoto => "Use the thermal camera plugged into this computer",
            Self::Share => "Send the photo's file as it is, with any temperatures in it",
            Self::Export => "Save the marked-up photo and a table of its readings",
        }
    }
}

/// On a Mac, the top bar is also the title bar: it moves the window. Returns
/// where the bar's content can start.
fn title_bar(ui: &mut Ui, bar: Rect) -> f32 {
    const EDGE: f32 = 14.0;
    if !cfg!(target_os = "macos") {
        return EDGE;
    }
    let viewport = ui.input(|i| i.viewport().clone());
    let handle = ui.interact(bar, ui.id().with("move"), Sense::click_and_drag());
    if handle.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if handle.double_clicked() {
        let larger = !viewport.maximized.unwrap_or(false);
        let command = ViewportCommand::Maximized(larger);
        ui.ctx().send_viewport_cmd(command);
    }
    // Room for the red, yellow and green buttons.
    if viewport.fullscreen == Some(true) {
        EDGE
    } else {
        92.0
    }
}

fn bar_frame(sides: i8) -> egui::Frame {
    let frame = egui::Frame::new().fill(theme::SURFACE);
    frame.inner_margin(egui::Margin::symmetric(sides, 0))
}

fn load_icon(ctx: &egui::Context) -> TextureHandle {
    let icon = image::load_from_memory(include_bytes!("../../assets/icon.png"));
    let icon = icon.expect("assets/icon.png is a valid picture").to_rgba8();
    let size = [icon.width() as usize, icon.height() as usize];
    let icon = ColorImage::from_rgba_unmultiplied(size, icon.as_raw());
    // It is shown much smaller than it is.
    let smooth = TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear));
    ctx.load_texture("icon", icon, smooth)
}

fn start_screen(
    ui: &mut Ui,
    icon: &TextureHandle,
    has_camera: bool,
    is_phone: bool,
) -> Option<Action> {
    let room = ui.available_rect_before_wrap();
    let width = room.width().min(430.0);
    let height = if has_camera { 392.0 } else { 306.0 };
    // On a phone held sideways.
    let is_low = room.height() < height;
    let height = if is_low { height - 116.0 } else { height };
    let place = Rect::from_center_size(room.center(), vec2(width, height));
    let mut chosen = None;
    ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if !is_low {
                ui.image((icon.id(), vec2(84.0, 84.0)));
                ui.add_space(16.0);
            }
            let title = RichText::new("Thermal Picker").font(theme::bold(26.0));
            ui.label(title.color(theme::TEXT));
            ui.add_space(6.0);
            let text = "Read the temperature of any pixel in a thermal photo.";
            ui.label(RichText::new(text).size(14.5).color(theme::SOFT));
            ui.add_space(if is_low { 12.0 } else { 28.0 });
            for (action, name, detail) in [
                (
                    Action::Open,
                    "Open a photo",
                    "Saved by the camera's phone app",
                ),
                (
                    Action::TakePhoto,
                    "Take a photo",
                    if is_phone {
                        "With the camera plugged into this device"
                    } else {
                        "With the camera plugged into this computer"
                    },
                ),
            ] {
                if action == Action::TakePhoto && !has_camera {
                    continue;
                }
                let icon = action.label().0;
                if widgets::big_choice(ui, icon, name, detail, width).clicked() {
                    chosen = Some(action);
                }
                ui.add_space(10.0);
            }
            if is_phone {
                return;
            }
            ui.add_space(10.0);
            let text = "You can also drop a photo here, or paste one.";
            ui.label(RichText::new(text).color(theme::FAINT));
        });
    });
    chosen
}

/// While a file is held over the window.
fn draw_drop_target(ctx: &egui::Context) {
    let layer = egui::LayerId::new(egui::Order::Foreground, "drop".into());
    let (area, painter) = (ctx.content_rect(), ctx.layer_painter(layer));
    painter.rect_filled(area, 0.0, theme::CANVAS.gamma_multiply(0.96));
    let frame = area.shrink(20.0);
    painter.rect_filled(frame, 16.0, theme::tint(theme::ACCENT));
    let line = Stroke::new(2.0, theme::ACCENT);
    painter.rect_stroke(frame, 16.0, line, egui::StrokeKind::Inside);
    let (middle, centre) = (area.center(), Align2::CENTER_CENTER);
    let icon = theme::body(52.0);
    painter.text(
        middle - vec2(0.0, 30.0),
        centre,
        icons::IMAGE,
        icon,
        theme::ACCENT,
    );
    let font = theme::bold(20.0);
    painter.text(
        middle + vec2(0.0, 26.0),
        centre,
        "Drop to open",
        font,
        theme::TEXT,
    );
}
