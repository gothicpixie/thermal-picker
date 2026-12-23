//! Where things go on the photo, and how they are drawn there.

use eframe::egui::epaint::RectShape;
use eframe::egui::{
    Align2, Color32, CursorIcon, Galley, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextureId,
    Vec2, vec2,
};

use crate::temperatures::{Selection, Size};
use crate::theme;

/// How close to a spot or a box's corner, in points, a mouse grabs it.
const REACH: f32 = 10.0;
/// The same for a finger.
const FINGER_REACH: f32 = 20.0;
/// Between a tag's text and its edge.
const PADDING: Vec2 = vec2(8.0, 4.0);
/// Behind tags and around marks, to set them off from any photo.
const SHADE: Color32 = Color32::from_rgba_premultiplied(10, 11, 13, 215);

/// Where the photo is on screen.
#[derive(Clone, Copy)]
pub struct View {
    pub area: Rect,
    /// Of the photo, in sensor pixels.
    size: Size,
    /// How close to something it can be grabbed.
    pub reach: f32,
}

impl View {
    pub fn new(area: Rect, size: Size, by_finger: bool) -> Self {
        let reach = if by_finger { FINGER_REACH } else { REACH };
        Self { area, size, reach }
    }

    /// Size of a sensor pixel on screen.
    fn cell(self) -> f32 {
        self.area.width() / self.size.columns as f32
    }

    /// The nearest sensor pixel, also for places outside the photo.
    pub fn cell_at(self, at: Pos2) -> (usize, usize) {
        let offset = (at - self.area.min) / self.cell();
        (
            (offset.x.max(0.0) as usize).min(self.size.columns - 1),
            (offset.y.max(0.0) as usize).min(self.size.rows - 1),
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
        let area = self.selection_area(selection);
        // Leave some of a small box to move it by.
        let reach = self.reach.min((area.size().min_elem() / 3.0).max(REACH));
        corners(area)
            .into_iter()
            .zip(cursors.into_iter().zip(opposites))
            .find(|(corner, _)| corner.distance(at) <= reach)
            .map(|(_, found)| found)
    }
}

/// The largest place for a photo of this size in this room.
pub fn fit(room: Rect, size: Size) -> Rect {
    let photo = vec2(size.columns as f32, size.rows as f32);
    let scale = (room.size() / photo).min_elem();
    Rect::from_center_size(room.center(), photo * scale)
}

pub fn draw_photo(painter: &Painter, area: Rect, texture: TextureId, round: f32) {
    let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    draw_part(painter, area, texture, whole, round);
}

/// `part` goes from 0 to 1 across the whole photo.
pub fn draw_part(painter: &Painter, area: Rect, texture: TextureId, part: Rect, round: f32) {
    let photo = RectShape::filled(area, round, Color32::WHITE);
    painter.add(photo.with_texture(texture, part));
}

/// Marks the highest or lowest pixel of a box.
pub fn draw_point(painter: &Painter, at: Pos2, colour: Color32) {
    painter.circle_filled(at, 6.0, SHADE);
    painter.circle_filled(at, 4.0, colour);
}

/// Marks a spot.
pub fn draw_ring(painter: &Painter, at: Pos2, colour: Color32) {
    painter.circle_stroke(at, 7.5, Stroke::new(4.5, SHADE));
    painter.circle_stroke(at, 7.5, Stroke::new(2.0, colour));
    painter.circle_filled(at, 1.5, colour);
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
    for (width, colour) in [(4.0, Color32::from_black_alpha(110)), (1.75, theme::BOX)] {
        let line = Stroke::new(width, colour);
        painter.rect_stroke(outline, 2.0, line, StrokeKind::Middle);
    }
    for corner in corners(outline) {
        painter.circle_filled(corner, 5.5, SHADE);
        painter.circle_filled(corner, 4.25, theme::BOX);
        painter.circle_filled(corner, 2.25, Color32::WHITE);
    }
    // Above the top left corner, or inside it at the top of the photo.
    let size = vec2(20.0, 20.0);
    let mut badge = Rect::from_min_size(outline.min - vec2(1.0, size.y + 8.0), size);
    if badge.top() < painter.clip_rect().top() {
        badge = Rect::from_min_size(outline.min + vec2(8.0, 8.0), size);
    }
    painter.rect_filled(badge.expand(1.0), 6.0, SHADE);
    painter.rect_filled(badge, 5.0, theme::BOX);
    let (middle, font) = (Align2::CENTER_CENTER, theme::bold(12.5));
    painter.text(badge.center(), middle, name, font, Color32::BLACK);
}

/// A dotted line between two spots, leaving their circles free.
pub fn draw_dots(painter: &Painter, a: Pos2, b: Pos2) {
    let gap = (b - a).normalized() * 12.0;
    if a.distance(b) < 2.0 * 12.0 {
        return;
    }
    for (radius, colour) in [(2.9, SHADE), (1.8, theme::SPOT)] {
        painter.extend(Shape::dotted_line(&[a + gap, b - gap], colour, 8.0, radius));
    }
}

/// A tag on or near the line from `a` to `b`, where it covers no other tag.
pub fn draw_line_tag(painter: &Painter, a: Pos2, b: Pos2, text: &str, taken: &mut Vec<Rect>) {
    let on_line = [0.5, 0.4, 0.6, 0.3, 0.7].map(|along| a.lerp(b, along));
    let (x, top, bottom) = (a.lerp(b, 0.5).x, a.y.min(b.y), a.y.max(b.y));
    let beside = [27.0, 54.0].map(|away| [bottom + away, top - away]);
    let beside = beside.into_iter().flatten().map(|y| Pos2::new(x, y));
    let ends = [a, b].map(|end| Rect::from_center_size(end, Vec2::splat(20.0)));

    let area = text_box(painter, text, theme::SPOT, |size| {
        let photo = painter.clip_rect();
        let places = on_line.into_iter().chain(beside);
        let corner = |middle: Pos2| inside(middle - size / 2.0, size, photo);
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
    let text = painter.layout_no_wrap(text.into(), theme::bold(13.0), theme::BOX);
    let size = text.size() + PADDING * 2.0;
    let middle = Pos2::new(outline.center().x - size.x / 2.0, photo.top());
    let left = inside(middle, size, photo).x;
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
        inside(corner, size, photo)
    })
}

/// The nearest place to `corner` where all of it is on the photo. A photo may be
/// smaller than that, and then it starts at the photo's edge.
fn inside(corner: Pos2, size: Vec2, photo: Rect) -> Pos2 {
    corner.min(photo.max - size).max(photo.min)
}

/// Text with its middle here.
pub fn draw_centred_tag(painter: &Painter, middle: Pos2, text: &str, colour: Color32) {
    text_box(painter, text, colour, |size| middle - size / 2.0);
}

/// Text on a dark box. `place` gets the size and returns the top left corner.
fn text_box(
    painter: &Painter,
    text: &str,
    colour: Color32,
    place: impl FnOnce(Vec2) -> Pos2,
) -> Rect {
    let text = painter.layout_no_wrap(text.into(), theme::bold(13.0), colour);
    let size = text.size() + PADDING * 2.0;
    let area = Rect::from_min_size(place(size), size);
    draw_text(painter, area, text);
    area
}

fn draw_text(painter: &Painter, area: Rect, text: std::sync::Arc<Galley>) {
    painter.rect_filled(area, 6.0, SHADE);
    painter.galley(area.min + PADDING, text, Color32::WHITE);
}
