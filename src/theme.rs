//! Colours, fonts and spacing.

use std::sync::Arc;

use eframe::egui::epaint::text::VariationCoords;
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId,
    FontTweak, Margin, Shadow, Stroke, SystemTheme, TextStyle, Theme, ViewportCommand, vec2,
};

/// Around the photo: darker than everything else, so the photo stands out.
pub const CANVAS: Color32 = Color32::from_rgb(13, 14, 17);
/// Bars and the side panel.
pub const SURFACE: Color32 = Color32::from_rgb(21, 23, 27);
pub const CARD: Color32 = Color32::from_rgb(28, 31, 37);
pub const RAISED: Color32 = Color32::from_rgb(40, 44, 52);
pub const LINE: Color32 = Color32::from_rgb(43, 47, 56);

pub const TEXT: Color32 = Color32::from_rgb(237, 239, 243);
pub const SOFT: Color32 = Color32::from_rgb(166, 173, 186);
pub const FAINT: Color32 = Color32::from_rgb(123, 131, 146);

/// For the one thing to do next.
pub const ACCENT: Color32 = Color32::from_rgb(255, 138, 76);
pub const ON_ACCENT: Color32 = Color32::from_rgb(33, 14, 4);

/// The phone app marks the hottest spot red and the coldest one green.
pub const HOT: Color32 = Color32::from_rgb(255, 125, 115);
pub const COLD: Color32 = Color32::from_rgb(108, 224, 158);
pub const SPOT: Color32 = Color32::from_rgb(92, 190, 255);
pub const BOX: Color32 = Color32::from_rgb(255, 210, 74);
/// Where someone knows the real temperature.
pub const KNOWN: Color32 = Color32::from_rgb(201, 162, 255);
pub const WARNING: Color32 = Color32::from_rgb(250, 187, 84);
pub const ERROR: Color32 = Color32::from_rgb(255, 118, 108);

pub const ROUND: f32 = 10.0;

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// The colour as a tint, to lay under text of the same colour.
pub fn tint(colour: Color32) -> Color32 {
    colour.gamma_multiply(0.13)
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    // Photo tools are dark: a bright window makes a dark photo hard to judge.
    ctx.set_theme(Theme::Dark);
    // The same for what the system draws, such as the title bar on Windows.
    ctx.send_viewport_cmd(ViewportCommand::SetTheme(SystemTheme::Dark));
    ctx.all_styles_mut(style);
}

/// The system's own font, or the one that comes with egui.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), fallback);

    // Regular, then bold. Both can be the same file if it holds every weight.
    let files = [
        ["/System/Library/Fonts/SFNS.ttf"; 2],
        ["/System/Library/Fonts/CoreUI/SFUI.ttf"; 2],
        [
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\seguisb.ttf",
        ],
        ["/system/fonts/Roboto-Regular.ttf"; 2],
    ];
    let read = |[regular, bold]: [&str; 2]| {
        let regular = std::fs::read(regular).ok()?;
        Some((regular, std::fs::read(bold).ok()?))
    };
    if let Some((regular, bold)) = files.into_iter().find_map(read) {
        let families = [
            (FontFamily::Proportional, "system", regular, 400.0),
            (FontFamily::Name("bold".into()), "system-bold", bold, 600.0),
        ];
        for (family, name, file, weight) in families {
            let data = FontData::from_owned(file).tweak(FontTweak {
                coords: VariationCoords::new([(b"wght", weight)]),
                ..Default::default()
            });
            fonts.font_data.insert(name.into(), Arc::new(data));
            let family = fonts.families.entry(family).or_default();
            family.insert(0, name.into());
        }
    }
    fonts
}

fn style(style: &mut egui::Style) {
    style.text_styles = [
        (TextStyle::Small, body(12.0)),
        (TextStyle::Body, body(13.5)),
        (TextStyle::Button, body(13.5)),
        (TextStyle::Heading, bold(17.0)),
        (TextStyle::Monospace, FontId::monospace(13.0)),
    ]
    .into();
    let spacing = &mut style.spacing;
    spacing.item_spacing = vec2(8.0, 6.0);
    spacing.button_padding = vec2(10.0, 6.0);
    spacing.menu_margin = Margin::symmetric(10, 7);
    spacing.scroll = egui::style::ScrollStyle::floating();
    style.interaction.tooltip_delay = 0.35;

    let visuals = &mut style.visuals;
    visuals.panel_fill = SURFACE;
    visuals.window_fill = RAISED;
    visuals.window_stroke = Stroke::new(1.0, LINE);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.extreme_bg_color = CANVAS;
    visuals.weak_text_color = Some(FAINT);
    visuals.warn_fg_color = WARNING;
    visuals.error_fg_color = ERROR;
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.interact_cursor = Some(CursorIcon::PointingHand);
    visuals.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    let widgets = &mut visuals.widgets;
    for (state, fill, line, text) in [
        (&mut widgets.noninteractive, SURFACE, LINE, SOFT),
        (&mut widgets.inactive, RAISED, LINE, TEXT),
        (&mut widgets.hovered, RAISED, FAINT, TEXT),
        (&mut widgets.active, RAISED, ACCENT, TEXT),
        (&mut widgets.open, RAISED, LINE, TEXT),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, line);
        state.fg_stroke = Stroke::new(1.0, text);
        state.corner_radius = CornerRadius::same(7);
        state.expansion = 0.0;
    }
}
