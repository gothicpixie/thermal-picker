//! Draws with egui into a picture instead of a window.

use std::collections::HashMap;

use eframe::egui::epaint::{ClippedPrimitive, ImageData, ImageDelta, Mesh, Primitive, Vertex};
use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, TextureId, Ui, Vec2};
use image::RgbImage;

use crate::theme;

/// Coordinates are whole numbers of 1/256 of a pixel. That is what graphics
/// cards do too, and it leaves no gaps or overlaps between triangles.
const STEPS: i64 = 256;

/// `size` in points, each `scale` pixels wide.
pub fn draw(size: Vec2, scale: f32, mut content: impl FnMut(&mut Ui)) -> RgbImage {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        viewports: std::iter::once((
            egui::ViewportId::ROOT,
            egui::ViewportInfo {
                native_pixels_per_point: Some(scale),
                ..Default::default()
            },
        ))
        .collect(),
        ..Default::default()
    };
    let output = ctx.run_ui(input, &mut content);
    let mut textures = HashMap::new();
    for (id, change) in output.textures_delta.set {
        update(textures.entry(id).or_default(), change);
    }

    let [width, height] = [size.x, size.y].map(|side| (side * scale).round() as usize);
    let mut canvas = ColorImage::filled([width, height], Color32::BLACK);
    for ClippedPrimitive {
        clip_rect,
        primitive,
    } in ctx.tessellate(output.shapes, scale)
    {
        if let Primitive::Mesh(mesh) = primitive {
            draw_mesh(&mut canvas, clip_rect, &mesh, &textures, scale);
        }
    }
    let bytes = canvas.pixels.iter().flat_map(|c| [c.r(), c.g(), c.b()]);
    RgbImage::from_raw(width as u32, height as u32, bytes.collect())
        .expect("the canvas has this size")
}

fn update(texture: &mut ColorImage, change: ImageDelta) {
    let ImageData::Color(new) = change.image;
    let Some([left, top]) = change.pos else {
        *texture = new.as_ref().clone();
        return;
    };
    for (y, row) in new.pixels.chunks(new.width()).enumerate() {
        let start = (top + y) * texture.width() + left;
        texture.pixels[start..start + row.len()].copy_from_slice(row);
    }
}

fn draw_mesh(
    canvas: &mut ColorImage,
    clip: Rect,
    mesh: &Mesh,
    textures: &HashMap<TextureId, ColorImage>,
    scale: f32,
) {
    let Some(texture) = textures.get(&mesh.texture_id) else {
        return;
    };
    let limit = |at: f32, size: usize| (at * scale).round().clamp(0.0, size as f32) as i64;
    let [width, height] = canvas.size;
    let clip = [
        limit(clip.left(), width),
        limit(clip.top(), height),
        limit(clip.right(), width),
        limit(clip.bottom(), height),
    ];
    for corners in mesh.indices.as_chunks::<3>().0 {
        let corners = corners.map(|i| mesh.vertices[i as usize]);
        draw_triangle(canvas, clip, corners, texture, scale);
    }
}

fn draw_triangle(
    canvas: &mut ColorImage,
    [left, top, right, bottom]: [i64; 4],
    mut corners: [Vertex; 3],
    texture: &ColorImage,
    scale: f32,
) {
    let fixed = |v: f32| (v * scale * STEPS as f32).round() as i64;
    let place = |v: Vertex| (fixed(v.pos.x), fixed(v.pos.y));
    // Twice the area of the triangle a, b, c. Positive if clockwise.
    let area = |a: (i64, i64), b: (i64, i64), c: (i64, i64)| {
        (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
    };
    let [a, b, c] = corners.map(place);
    match area(a, b, c) {
        0 => return,
        1.. => {}
        _ => corners.swap(1, 2),
    }
    let [a, b, c] = corners.map(place);
    let whole = area(a, b, c) as f32;
    // A pixel exactly on an edge belongs to only one of the two triangles there.
    let owns = |a: (i64, i64), b: (i64, i64)| i64::from(b.1 < a.1 || (b.1 == a.1 && b.0 > a.0)) - 1;
    let sides = [(b, c), (c, a), (a, b)].map(|(from, to)| (from, to, owns(from, to)));

    let range = |values: [i64; 3], low: i64, high: i64| {
        let (first, last) = (values.iter().min(), values.iter().max());
        let first = first.map_or(low, |v| v.div_euclid(STEPS).max(low));
        first..last.map_or(high, |v| (v.div_euclid(STEPS) + 1).min(high))
    };
    for y in range([a.1, b.1, c.1], top, bottom) {
        for x in range([a.0, b.0, c.0], left, right) {
            let pixel = (x * STEPS + STEPS / 2, y * STEPS + STEPS / 2);
            let shares = sides.map(|(from, to, owned)| area(from, to, pixel) + owned);
            if shares.iter().any(|share| *share < 0) {
                continue;
            }
            let shares = shares.map(|share| share as f32 / whole);
            let mix = |value: fn(&Vertex) -> f32| {
                let parts = corners.iter().zip(shares);
                parts.map(|(corner, share)| value(corner) * share).sum()
            };
            let texel = sample(texture, mix(|v| v.uv.x), mix(|v| v.uv.y));
            let colour: [f32; 4] = [
                mix(|v| v.color.r().into()),
                mix(|v| v.color.g().into()),
                mix(|v| v.color.b().into()),
                mix(|v| v.color.a().into()),
            ];
            let below = &mut canvas.pixels[y as usize * canvas.size[0] + x as usize];
            let under = 1.0 - colour[3] / 255.0 * texel[3] / 255.0;
            let blend = |i: usize| {
                let old = f32::from(below.to_array()[i]) * under;
                (colour[i] * texel[i] / 255.0 + old).round() as u8
            };
            *below = Color32::from_rgb(blend(0), blend(1), blend(2));
        }
    }
}

/// The colour at `u`, `v`, mixed from the four nearest pixels.
fn sample(texture: &ColorImage, u: f32, v: f32) -> [f32; 4] {
    let along = |at: f32, size: usize| {
        let at = (at * size as f32 - 0.5).clamp(0.0, (size - 1) as f32);
        let first = at as usize;
        (first, (first + 1).min(size - 1), at.fract())
    };
    let [width, height] = texture.size;
    let ((x0, x1, right), (y0, y1, down)) = (along(u, width), along(v, height));
    let get = |x: usize, y: usize| texture.pixels[y * width + x].to_array().map(f32::from);
    let mix = |a: [f32; 4], b: [f32; 4], share: f32| {
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * share)
    };
    let upper = mix(get(x0, y0), get(x1, y0), right);
    let lower = mix(get(x0, y1), get(x1, y1), right);
    mix(upper, lower, down)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Shape, pos2, vec2};

    #[test]
    fn see_through_shapes_have_no_seams() {
        // Many triangles that share edges, half see-through.
        let picture = draw(vec2(100.0, 80.0), 1.7, |ui| {
            let centre = pos2(50.3, 40.2);
            let points = (0..23)
                .map(|i| centre + Vec2::angled(i as f32 / 23.0 * std::f32::consts::TAU) * 30.0);
            let half = Color32::from_white_alpha(128);
            let mut fan = Mesh::default();
            fan.colored_vertex(centre, half);
            for point in points {
                fan.colored_vertex(point, half);
            }
            for i in 0..23 {
                fan.add_triangle(0, i + 1, (i + 1) % 23 + 1);
            }
            ui.painter().add(Shape::mesh(fan));
        });
        assert_eq!(picture.dimensions(), (170, 136));
        let inside = picture.enumerate_pixels().filter(|(x, y, _)| {
            (*x as f32 + 0.5 - 50.3 * 1.7).hypot(*y as f32 + 0.5 - 40.2 * 1.7) < 48.0
        });
        assert!(
            inside
                .map(|(_, _, pixel)| pixel.0)
                .all(|rgb| rgb == [128; 3])
        );
        assert_eq!(picture.get_pixel(2, 2).0, [0; 3]);
    }
}
