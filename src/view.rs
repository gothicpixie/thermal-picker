//! Where things go on the photo, and how they are drawn there.

use eframe::egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Galley, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind, TextureId, Vec2, vec2,
};

use crate::photo::{COLUMNS, HEIGHT, ROWS, WIDTH};
use crate::temperatures::Selection;

pub const LIGHT_GREEN: Color32 = Color32::from_rgb(120, 235, 150);
pub const LIGHT_RED: Color32 = Color32::from_rgb(255, 135, 125);
pub const YELLOW: Color32 = Color32::from_rgb(255, 210, 60);
pub const BLUE: Color32 = Color32::from_rgb(90, 200, 255);
/// How close to a spot or a box's corner, in points, the pointer grabs it.
pub const REACH: f32 = 10.0;
/// Between a tag's text and its edge.
const PADDING: Vec2 = vec2(6.0, 3.0);

/// Where the photo is on screen.
#[derive(Clone, Copy)]
pub struct View {
    pub area: Rect,
}

impl View {
    /// Size of a sensor pixel on screen.
    fn cell(self) -> f32 {
        self.area.width() / COLUMNS as f32
    }

    /// The nearest sensor pixel, also for places outside the photo.
    pub fn cell_at(self, at: Pos2) -> (usize, usize) {
        let offset = (at - self.area.min) / self.cell();
        (
            (offset.x.max(0.0) as usize).min(COLUMNS - 1),
            (offset.y.max(0.0) as usize).min(ROWS - 1),
        )
    }

    pub fn cell_area(self, column: usize, row: usize) -> Rect {
        let corner = self.area.min + vec2(column as f32, row as f32) * self.cell();
        Rect::from_min_size(corner, Vec2::splat(self.cell()))
    }

    pub fn selection_area(self, selection: Selection) -> Rect {
        let first = self.cell_area(selection.left, selection.top);
        first.union(self.cell_area(selection.right, selection.bottom))
    }

    /// The box corner at this place: its cursor and the pixel opposite it.
    pub fn corner_at(self, selection: Selection, at: Pos2) -> Option<(CursorIcon, (usize, usize))> {
        let Selection {
            left,
            top,
            right,
            bottom,
        } = selection;
        let opposites = [(right, bottom), (left, bottom), (left, top), (right, top)];
        let falling = CursorIcon::ResizeNwSe;
        let rising = CursorIcon::ResizeNeSw;
        let cursors = [falling, rising, falling, rising];
        corners(self.selection_area(selection))
            .into_iter()
            .zip(cursors.into_iter().zip(opposites))
            .find(|(corner, _)| corner.distance(at) <= REACH)
            .map(|(_, found)| found)
    }
}

/// The largest place for a photo in this room.
pub fn fit(room: Rect) -> Rect {
    let photo = vec2(WIDTH as f32, HEIGHT as f32);
    let scale = (room.size() / photo).min_elem();
    Rect::from_center_size(room.center(), photo * scale)
}

pub fn draw_photo(painter: &Painter, area: Rect, texture: TextureId) {
    let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    painter.image(texture, area, whole, Color32::WHITE);
}

/// Clockwise from the top left.
pub fn corners(area: Rect) -> [Pos2; 4] {
    [
        area.left_top(),
        area.right_top(),
        area.right_bottom(),
        area.left_bottom(),
    ]
}

/// A box's outline, corner handles and name.
pub fn draw_outline(painter: &Painter, outline: Rect, name: &str) {
    for (width, colour) in [(4.0, Color32::from_black_alpha(160)), (2.0, YELLOW)] {
        let line = Stroke::new(width, colour);
        painter.rect_stroke(outline, 0.0, line, StrokeKind::Middle);
    }
    for corner in corners(outline) {
        let handle = Rect::from_center_size(corner, Vec2::splat(9.0));
        painter.rect_filled(handle, 1.0, Color32::BLACK);
        painter.rect_filled(handle.shrink(1.5), 1.0, YELLOW);
    }
    // Above the top left corner, or inside it at the top of the photo.
    let size = vec2(20.0, 20.0);
    let mut badge = Rect::from_min_size(outline.min - vec2(1.0, size.y + 6.0), size);
    if badge.top() < painter.clip_rect().top() {
        badge = Rect::from_min_size(outline.min + vec2(7.0, 7.0), size);
    }
    painter.rect_filled(badge, 4.0, YELLOW);
    let font = FontId::proportional(15.0);
    painter.text(
        badge.center(),
        Align2::CENTER_CENTER,
        name,
        font,
        Color32::BLACK,
    );
}

/// A dotted line between two spots, leaving their circles free.
pub fn draw_dots(painter: &Painter, a: Pos2, b: Pos2) {
    let gap = (b - a).normalized() * 12.0;
    if a.distance(b) < 2.0 * 12.0 {
        return;
    }
    for (radius, colour) in [(3.2, Color32::from_black_alpha(200)), (2.1, BLUE)] {
        painter.extend(Shape::dotted_line(
            &[a + gap, b - gap],
            colour,
            10.0,
            radius,
        ));
    }
}

/// A tag on or near the line from `a` to `b`, where it covers no other tag.
pub fn draw_line_tag(painter: &Painter, a: Pos2, b: Pos2, text: &str, taken: &mut Vec<Rect>) {
    let on_line = [0.5, 0.4, 0.6, 0.3, 0.7].map(|along| a.lerp(b, along));
    let (x, top, bottom) = (a.lerp(b, 0.5).x, a.y.min(b.y), a.y.max(b.y));
    let beside = [27.0, 54.0].map(|away| [bottom + away, top - away]);
    let beside = beside.into_iter().flatten().map(|y| Pos2::new(x, y));
    let ends = [a, b].map(|end| Rect::from_center_size(end, Vec2::splat(20.0)));

    let area = text_box(painter, text, BLUE, |size| {
        let photo = painter.clip_rect();
        let places = on_line.into_iter().chain(beside);
        let corner = |middle: Pos2| (middle - size / 2.0).clamp(photo.min, photo.max - size);
        let is_free = |corner: &Pos2| {
            let area = Rect::from_min_size(*corner, size).expand(2.0);
            !taken
                .iter()
                .chain(&ends)
                .any(|other| other.intersects(area))
        };
        let free = places.map(corner).find(is_free);
        free.unwrap_or_else(|| corner(on_line[0]))
    });
    taken.push(area);
}

/// A tag just below a box, or at its bottom if there is no room. Left out if it
/// would cover another tag.
pub fn draw_average_tag(
    painter: &Painter,
    outline: Rect,
    text: &str,
    taken: &[Rect],
) -> Option<Rect> {
    let photo = painter.clip_rect();
    let text = painter.layout_no_wrap(text.into(), FontId::proportional(15.0), YELLOW);
    let size = text.size() + PADDING * 2.0;
    let left = (outline.center().x - size.x / 2.0).clamp(photo.left(), photo.right() - size.x);
    let below = outline.bottom() + 7.0;
    let places = [below, outline.bottom() - 7.0 - size.y].map(|top| Pos2::new(left, top));
    let areas = places.map(|corner| Rect::from_min_size(corner, size));
    let is_free = |area: &Rect| {
        photo.contains_rect(*area) && !taken.iter().any(|other| other.intersects(*area))
    };
    let area = areas.into_iter().find(is_free)?;
    draw_text(painter, area, text);
    Some(area)
}

/// Text beside `at`, `lean` lower, kept inside the photo. Returns its place.
pub fn draw_tag(painter: &Painter, at: Pos2, lean: f32, text: &str, colour: Color32) -> Rect {
    text_box(painter, text, colour, |size| {
        let photo = painter.clip_rect();
        let mut corner = at + vec2(13.0, lean - size.y / 2.0);
        if corner.x + size.x > photo.right() {
            corner.x = at.x - 13.0 - size.x;
        }
        corner.y = corner.y.clamp(photo.top(), photo.bottom() - size.y);
        corner
    })
}

/// Text on a dark box. `place` gets the size and returns the top left corner.
fn text_box(
    painter: &Painter,
    text: &str,
    colour: Color32,
    place: impl FnOnce(Vec2) -> Pos2,
) -> Rect {
    let text = painter.layout_no_wrap(text.into(), FontId::proportional(15.0), colour);
    let size = text.size() + PADDING * 2.0;
    let area = Rect::from_min_size(place(size), size);
    draw_text(painter, area, text);
    area
}

fn draw_text(painter: &Painter, area: Rect, text: std::sync::Arc<Galley>) {
    let shade = Color32::from_black_alpha(200);
    painter.rect_filled(area, CornerRadius::same(4), shade);
    painter.galley(area.min + PADDING, text, Color32::WHITE);
}
