//! Where someone chooses how the whole app behaves.

use eframe::egui::{self, Align, Layout, OpenUrl, RichText, Ui, UiBuilder, vec2};
use egui_phosphor::regular as icons;

use crate::settings::Settings;
use crate::temperatures::Unit;
use crate::theme;
use crate::update::{self, State, Updates, Version};
use crate::widgets::{self, Look, Tone};

/// Returns whether someone is done with it. `updates` is `None` where the app
/// cannot be downloaded.
pub fn show(ui: &mut Ui, settings: &mut Settings, updates: Option<&mut Updates>) -> bool {
    const WIDEST: f32 = 520.0;
    let mut is_done = false;
    let scroll = egui::ScrollArea::vertical().auto_shrink(false);
    scroll.show(ui, |ui| {
        let room = ui.available_rect_before_wrap();
        let sides = ((room.width() - WIDEST) / 2.0).max(0.0);
        let column = UiBuilder::new().max_rect(room.shrink2(vec2(sides, 0.0)));
        ui.scope_builder(column, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.horizontal(|ui| {
                ui.set_min_height(32.0);
                ui.label(
                    RichText::new("Settings")
                        .font(theme::bold(20.0))
                        .color(theme::TEXT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    is_done =
                        widgets::button(ui, icons::CHECK, "Done", Look::Normal, true).clicked();
                });
            });
            temperatures(ui, &mut settings.unit);
            if let Some(updates) = updates {
                look_for_updates(ui, &mut settings.check_for_updates, updates);
            }
            ui.vertical_centered(|ui| {
                let text = format!("Thermal Picker {}", Version::current());
                ui.label(RichText::new(text).small().color(theme::FAINT));
            });
        });
    });
    is_done
}

fn temperatures(ui: &mut Ui, unit: &mut Option<Unit>) {
    let choices = [None, Some(Unit::Fahrenheit), Some(Unit::Celsius)];
    let mut chosen = choices.iter().position(|c| c == unit).unwrap_or_default();
    let choice = |ui: &mut Ui| {
        let names = [
            ("Automatic", "Automatic unit"),
            ("°F", "Always use °F"),
            ("°C", "Always use °C"),
        ];
        widgets::segments(ui, "unit", &mut chosen, &names);
    };
    widgets::card(ui, "Temperatures", choice, |ui| {
        explain(ui, "Automatic goes by the unit printed on the photo.");
    });
    *unit = choices[chosen];
}

fn look_for_updates(ui: &mut Ui, at_start: &mut bool, updates: &mut Updates) {
    let is_asking = *updates.state() == State::Asking;
    let mut ask = false;
    let button = |ui: &mut Ui| {
        let (icon, name) = (icons::ARROWS_CLOCKWISE, "Check for updates");
        ask = widgets::button(ui, icon, name, Look::Normal, !is_asking).clicked();
    };
    widgets::card(ui, "Updates", button, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        match updates.state() {
            State::NotAsked => {}
            State::Asking => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0).color(theme::SOFT));
                    ui.label("Asking GitHub…");
                });
            }
            State::Latest => widgets::banner(ui, Tone::Good, "You have the latest version."),
            State::Failed(error) => widgets::banner(ui, Tone::Warning, &error.to_string()),
            State::Newer(release) => {
                let text = format!("Version {} is available.", release.version);
                widgets::banner(ui, Tone::Good, &text);
                for change in &release.changes {
                    ui.horizontal_top(|ui| {
                        ui.label("•");
                        let change = RichText::new(change).color(theme::TEXT);
                        ui.add(egui::Label::new(change).wrap());
                    });
                }
                let (icon, name) = (icons::ARROW_SQUARE_OUT, "Open download page");
                if widgets::button(ui, icon, name, Look::Main, true).clicked() {
                    ui.ctx().open_url(OpenUrl::new_tab(update::PAGE));
                }
                ui.add_space(8.0);
            }
        }
        ui.horizontal(|ui| {
            let name = "Check each time the app opens";
            ui.label(RichText::new(name).color(theme::TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                widgets::switch(ui, at_start, name);
            });
        });
        explain(
            ui,
            "This asks GitHub which version is the latest. Your photos and readings stay on this \
             computer.",
        );
    });
    if ask {
        updates.ask(ui.ctx());
    }
}

fn explain(ui: &mut Ui, text: &str) {
    let text = RichText::new(text).size(12.5).color(theme::SOFT);
    ui.add(egui::Label::new(text).wrap());
}
