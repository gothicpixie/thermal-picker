//! The pieces the window is made of.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, Response,
    RichText, Sense, Stroke, StrokeKind, TextWrapMode, Ui, Vec2, WidgetInfo, WidgetText,
    WidgetType, pos2, vec2,
};

use crate::temperatures::Unit;
use crate::theme;

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// The one thing to do next.
    Main,
    Normal,
    /// Only an icon. The text shows when the pointer rests on it.
    Icon,
}

/// `text` is also what screen readers say.
pub fn button(ui: &mut Ui, icon: &str, text: &str, look: Look, enabled: bool) -> Response {
    const HEIGHT: f32 = 32.0;
    let colour = match look {
        _ if !enabled => theme::FAINT.gamma_multiply(0.7),
        Look::Main => theme::ON_ACCENT,
        Look::Normal | Look::Icon => theme::TEXT,
    };
    let painter = ui.painter();
    let icon = painter.layout_no_wrap(icon.into(), theme::body(17.0), colour);
    let font = if look == Look::Main {
        theme::bold(13.5)
    } else {
        theme::body(13.5)
    };
    let label = (look != Look::Icon).then(|| painter.layout_no_wrap(text.into(), font, colour));
    let width = match &label {
        Some(label) => 11.0 + icon.size().x + 7.0 + label.size().x + 13.0,
        None => HEIGHT,
    };

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (area, response) = ui.allocate_exact_size(vec2(width, HEIGHT), sense);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    let warmth = ui
        .ctx()
        .animate_bool(response.id, response.hovered() && enabled);
    let (rest, hover) = match look {
        Look::Main if enabled => (
            theme::ACCENT,
            theme::ACCENT.lerp_to_gamma(Color32::WHITE, 0.18),
        ),
        Look::Icon => (Color32::TRANSPARENT, theme::RAISED),
        _ => (theme::CARD, theme::RAISED),
    };
    let mut fill = rest.lerp_to_gamma(hover, warmth);
    if response.is_pointer_button_down_on() {
        fill = fill.lerp_to_gamma(Color32::BLACK, 0.18);
    }
    let round = CornerRadius::same(8);
    let painter = ui.painter();
    painter.rect_filled(area, round, fill);
    if look == Look::Normal {
        let line = Stroke::new(1.0, theme::LINE);
        painter.rect_stroke(area, round, line, StrokeKind::Inside);
    }
    draw_focus(ui, &response, area, 8.0);

    let middle = |height: f32| area.center().y - height / 2.0;
    let left = if label.is_some() {
        area.left() + 11.0
    } else {
        area.center().x - icon.size().x / 2.0
    };
    let after = left + icon.size().x + 7.0;
    painter.galley(pos2(left, middle(icon.size().y)), icon, colour);
    match label {
        Some(label) => {
            painter.galley(pos2(after, middle(label.size().y)), label, colour);
            response
        }
        None => response.on_hover_text(text),
    }
}

/// A ring around whatever the keyboard controls now.
fn draw_focus(ui: &Ui, response: &Response, area: Rect, round: f32) {
    if response.has_focus() {
        let ring = Stroke::new(2.0, theme::TEXT.gamma_multiply(0.75));
        let painter = ui.painter();
        painter.rect_stroke(area.expand(2.0), round + 2.0, ring, StrokeKind::Middle);
    }
}

/// A small cross that removes something.
pub fn remove_button(ui: &mut Ui, name: &str) -> bool {
    let (area, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    let colour = if response.hovered() {
        ui.painter().rect_filled(area, 6.0, theme::RAISED);
        theme::TEXT
    } else {
        theme::FAINT
    };
    let (middle, icon) = (Align2::CENTER_CENTER, egui_phosphor::regular::X);
    ui.painter()
        .text(area.center(), middle, icon, theme::body(13.0), colour);
    draw_focus(ui, &response, area, 6.0);
    response.on_hover_text(name).clicked()
}

/// °F or °C.
pub fn unit_switch(ui: &mut Ui, unit: &mut Unit, what_for: &str) {
    let units = [Unit::Fahrenheit, Unit::Celsius];
    let names = units.map(|unit| format!("{what_for} {}", unit.symbol()));
    let choices = [0, 1].map(|i| (units[i].symbol(), names[i].as_str()));
    let mut chosen = usize::from(*unit == Unit::Celsius);
    segments(ui, what_for, &mut chosen, &choices);
    *unit = units[chosen];
}

/// A few choices side by side. Each has a text to show and one for screen readers.
pub fn segments(ui: &mut Ui, id: &str, chosen: &mut usize, choices: &[(&str, &str)]) {
    const HEIGHT: f32 = 22.0;
    let painter = ui.painter().clone();
    let text = |text: &str, colour| painter.layout_no_wrap(text.into(), theme::bold(13.0), colour);
    let mut places = Vec::new();
    let mut width = 3.0;
    for (shown, _) in choices {
        let wide = (text(shown, theme::TEXT).size().x + 18.0).max(34.0);
        places.push(Rect::from_min_size(pos2(width, 3.0), vec2(wide, HEIGHT)));
        width += wide;
    }
    let (area, _) = ui.allocate_exact_size(vec2(width + 3.0, HEIGHT + 6.0), Sense::hover());
    painter.rect_filled(area, 8.0, theme::CANVAS);
    let line = Stroke::new(1.0, theme::LINE);
    painter.rect_stroke(area, 8.0, line, StrokeKind::Inside);
    // The highlight slides from one to the other.
    let id = ui.id().with(("segments", id));
    let slide = |side: &str, to: f32| {
        let time = ui.style().animation_time;
        ui.ctx().animate_value_with_time(id.with(side), to, time)
    };
    let highlight = places[*chosen];
    let sides = slide("left", highlight.left())..=slide("right", highlight.right());
    let highlight = Rect::from_x_y_ranges(sides, highlight.y_range());
    let corner = area.min.to_vec2();
    painter.rect_filled(highlight.translate(corner), 6.0, theme::RAISED);
    for (i, ((shown, name), place)) in choices.iter().zip(places).enumerate() {
        let area = place.translate(corner);
        let response = ui.interact(area, id.with(i), Sense::click());
        let is_chosen = *chosen == i;
        response
            .widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, is_chosen, *name));
        if response.clicked() {
            *chosen = i;
        }
        let colour = if is_chosen {
            theme::TEXT
        } else if response.hovered() {
            theme::SOFT
        } else {
            theme::FAINT
        };
        let text = text(shown, colour);
        painter.galley(area.center() - text.size() / 2.0, text, colour);
        draw_focus(ui, &response, area, 6.0);
    }
}

/// Turns something on or off.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str) {
    let (area, response) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
    if response.clicked() {
        *on = !*on;
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *on, name));
    let slide = ui.ctx().animate_bool(response.id, *on);
    let painter = ui.painter();
    let round = area.height() / 2.0;
    let off = if response.hovered() {
        theme::FAINT
    } else {
        theme::LINE
    };
    painter.rect_filled(area, round, off.lerp_to_gamma(theme::ACCENT, slide));
    let across = area.left() + round + slide * (area.width() - 2.0 * round);
    let knob = theme::SOFT.lerp_to_gamma(theme::ON_ACCENT, slide);
    painter.circle_filled(pos2(across, area.center().y), round - 4.0, knob);
    draw_focus(ui, &response, area, round);
}

/// A titled group. `corner` goes to the right of the title.
pub fn card(ui: &mut Ui, title: &str, corner: impl FnOnce(&mut Ui), content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(theme::CARD)
        .corner_radius(theme::ROUND)
        .inner_margin(Margin {
            left: 14,
            right: 14,
            top: 9,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(28.0);
                ui.label(
                    RichText::new(title)
                        .font(theme::bold(13.5))
                        .color(theme::TEXT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), corner);
            });
            ui.add_space(2.0);
            content(ui);
        });
}

/// What to do when a card has nothing to show yet.
pub fn invitation(ui: &mut Ui, icon: &str, text: &str) {
    ui.horizontal(|ui| {
        let (area, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(area, 8.0, theme::RAISED);
        let middle = Align2::CENTER_CENTER;
        painter.text(area.center(), middle, icon, theme::body(18.0), theme::SOFT);
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(text).color(theme::SOFT)).wrap());
    });
    ui.add_space(2.0);
}

/// Values side by side, each with its name above it.
pub fn values(ui: &mut Ui, values: &[(&str, Color32, String)]) {
    ui.columns(values.len(), |columns| {
        for (ui, (name, colour, value)) in columns.iter_mut().zip(values) {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (area, _) = ui.allocate_exact_size(vec2(7.0, 14.0), Sense::hover());
                ui.painter().circle_filled(area.center(), 3.5, *colour);
                ui.label(RichText::new(*name).small().color(theme::SOFT));
            });
            let value = RichText::new(value)
                .font(theme::bold(16.0))
                .color(theme::TEXT);
            ui.add(egui::Label::new(value).extend());
        }
    });
}

/// How a message is meant.
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Good,
    Warning,
    Error,
}

impl Tone {
    pub fn colour(self) -> Color32 {
        match self {
            Self::Good => theme::COLD,
            Self::Warning => theme::WARNING,
            Self::Error => theme::ERROR,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Good => egui_phosphor::regular::CHECK_CIRCLE,
            Self::Warning => egui_phosphor::regular::WARNING,
            Self::Error => egui_phosphor::regular::WARNING_CIRCLE,
        }
    }
}

pub fn banner(ui: &mut Ui, tone: Tone, text: &str) {
    Frame::new()
        .fill(theme::tint(tone.colour()))
        .corner_radius(8.0)
        .inner_margin(Margin::symmetric(10, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let icon = RichText::new(tone.icon()).font(theme::body(17.0));
                ui.label(icon.color(tone.colour()));
                // Never a number on one line and its unit on the next.
                let text = RichText::new(text.replace(" °", "\u{a0}°"))
                    .font(theme::body(12.5))
                    .color(theme::TEXT);
                ui.add(egui::Label::new(text).wrap());
            });
        });
}

/// A large choice on the start screen.
pub fn big_choice(ui: &mut Ui, icon: &str, name: &str, detail: &str, width: f32) -> Response {
    let (area, response) = ui.allocate_exact_size(vec2(width, 76.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    let warmth = ui.ctx().animate_bool(response.id, response.hovered());
    let painter = ui.painter();
    let fill = theme::CARD.lerp_to_gamma(theme::RAISED, warmth);
    painter.rect_filled(area, 12.0, fill);
    let line = theme::LINE.lerp_to_gamma(theme::ACCENT, warmth);
    painter.rect_stroke(area, 12.0, Stroke::new(1.0, line), StrokeKind::Inside);
    let badge = Rect::from_center_size(area.left_center() + vec2(38.0, 0.0), Vec2::splat(44.0));
    painter.rect_filled(badge, 11.0, theme::tint(theme::ACCENT));
    let middle = Align2::CENTER_CENTER;
    let font = theme::body(24.0);
    painter.text(badge.center(), middle, icon, font, theme::ACCENT);
    let left = badge.right() + 16.0;
    let room = area.right() - left - 12.0;
    let line = |text: &str, font, colour, y: f32| {
        let text = WidgetText::from(RichText::new(text).font(font).color(colour));
        let text = text.into_galley(
            ui,
            Some(TextWrapMode::Truncate),
            room,
            egui::TextStyle::Body,
        );
        let top = area.center().y + y - text.size().y / 2.0;
        painter.galley(Pos2::new(left, top), text, colour);
    };
    line(name, theme::bold(15.0), theme::TEXT, -10.0);
    line(detail, theme::body(13.0), theme::SOFT, 11.0);
    draw_focus(ui, &response, area, 12.0);
    response
}

/// An icon with a caption, for the bar at the bottom of a phone.
pub fn tab(ui: &mut Ui, icon: &str, name: &str, caption: &str, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), sense);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
    let colour = match response.is_pointer_button_down_on() || response.hovered() {
        _ if !enabled => theme::FAINT.gamma_multiply(0.6),
        true => theme::ACCENT,
        false => theme::TEXT,
    };
    let (painter, middle) = (ui.painter(), Align2::CENTER_CENTER);
    let at = |y: f32| area.center() + vec2(0.0, y);
    painter.text(at(-8.0), middle, icon, theme::body(24.0), colour);
    painter.text(at(15.0), middle, caption, theme::body(11.5), colour);
    draw_focus(ui, &response, area.shrink(3.0), 8.0);
    response
}
