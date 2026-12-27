//! **Many upright lines as one shape.**
//!
//! A waveform is a line at every point across, and a screenful of audio is ten
//! or twenty thousand of them. One by one, each is a shape for egui to keep, to
//! round to the pixels and to make soft edges for, and together they cost more
//! than everything else in the window.
//!
//! A line that stands straight and has been put on the pixels has no soft
//! edges, though: it is a rectangle of whole pixels, one or two across, each as
//! strong as the one above it. So the rectangles are worked out here and are one
//! mesh, and what is seen is what egui would have drawn.

use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, Color32, Painter, Shape, Stroke};

/// A line a point wide at each `(x, top, bottom)`, all in one colour.
pub fn lines(p: &Painter, at: impl Iterator<Item = (f32, f32, f32)>, colour: Color32) {
    let scale = p.pixels_per_point();
    // Narrower than a pixel is drawn fainter, by rules of its own.
    if scale < 1.0 {
        let stroke = Stroke::new(1.0, colour);
        for (x, a, b) in at {
            p.line_segment([pos2(x, a), pos2(x, b)], stroke);
        }
        return;
    }
    let (middled, bands) = bands(scale, colour);
    let pixel = 1.0 / scale;
    let between = |v: f32| nearest(v * scale) * pixel;
    let middle = |v: f32| (nearest(v * scale - 0.5) + 0.5) * pixel;
    let mut mesh = Mesh::default();
    let columns = at.size_hint().0 * bands.len();
    mesh.reserve_vertices(4 * columns);
    mesh.reserve_triangles(2 * columns);
    for (x, a, b) in at {
        let (a, b) = if a > b { (b, a) } else { (a, b) };
        // In by a quarter of a pixel at either end before it is rounded, so
        // that one which fills its pixels does not reach into the next; and out
        // by as much if there is no length to it.
        let by = if a < b { 0.25 * pixel } else { -0.25 * pixel };
        let (top, bottom) = (middle(a + by), middle(b - by));
        let x = if middled { middle(x) } else { between(x) };
        if top != bottom {
            // The ends of one shorter than half a pixel have gone past each other.
            let (top, bottom) = (top.min(bottom) - 0.5 * pixel, top.max(bottom) + 0.5 * pixel);
            for (from, to, ink) in &bands {
                rectangle(&mut mesh, (x + from, x + to), (top, bottom), *ink);
            }
        } else if !middled {
            // No longer than a pixel, which to egui is a line lying down: one
            // that ends in the pixels either side of `x`. If that is the middle
            // of one, it has no length and is nothing.
            let y = between(top);
            for (from, to, ink) in &bands {
                rectangle(&mut mesh, (x - pixel, x + pixel), (y + from, y + to), *ink);
            }
        }
    }
    if !mesh.is_empty() {
        p.add(Shape::mesh(mesh));
    }
}

fn rectangle(mesh: &mut Mesh, (left, right): (f32, f32), (top, bottom): (f32, f32), ink: Color32) {
    let k = mesh.vertices.len() as u32;
    let corner = |x: f32, y: f32| Vertex {
        pos: pos2(x, y),
        uv: WHITE_UV,
        color: ink,
    };
    mesh.vertices.extend([
        corner(left, top),
        corner(right, top),
        corner(left, bottom),
        corner(right, bottom),
    ]);
    mesh.indices.extend([k, k + 1, k + 2, k + 2, k + 1, k + 3]);
}

/// `v` as [`f32::round`] has it. There are four of them to a line, and without
/// an instruction for it that is a call to a function each time.
fn nearest(v: f32) -> f32 {
    let whole = v as i32 as f32;
    let over = v - whole;
    whole + f32::from(over >= 0.5) - f32::from(over <= -0.5)
}

/// What a line a point wide is across, with `scale` pixels to the point: whether
/// its middle is put in the middle of a pixel and not between two, and each run
/// of pixels that are as strong as each other, from where to where about that
/// middle and in what colour.
fn bands(scale: f32, colour: Color32) -> (bool, Vec<(f32, f32, Color32)>) {
    // Nearest to an odd number of pixels, as egui reckons it.
    let middled = scale <= 1.0 || (scale * 0.5 + 0.25).fract() > 0.5;
    let first = if middled { 0.0 } else { 0.5 };
    // From full, half a pixel in from the edge, to nothing half a pixel out.
    let strong = |off: f32| ((scale + 1.0) * 0.5 - off.abs()).clamp(0.0, 1.0);
    let reach = (0..).take_while(|k| strong(first + *k as f32) > 1e-3);
    let reach = reach.count() as i32;
    let mut out: Vec<(f32, f32, Color32)> = Vec::new();
    for k in if middled { 1 - reach } else { -reach }..reach {
        let off = if middled { k as f32 } else { k as f32 + 0.5 };
        let (from, to) = ((off - 0.5) / scale, (off + 0.5) / scale);
        let ink = colour.gamma_multiply(strong(off));
        match out.last_mut() {
            Some(last) if last.2 == ink => last.1 = to,
            _ => out.push((from, to, ink)),
        }
    }
    (middled, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::Canvas;
    use egui::{vec2, Rect};

    const SIDE: f32 = 60.0;
    const GROUND: Color32 = Color32::from_rgb(10, 20, 30);

    fn drawn(scale: f32, paint: impl Fn(&Painter)) -> (Canvas, usize) {
        let ctx = egui::Context::default();
        let mut canvas = Canvas::default();
        let side = (SIDE * scale) as usize;
        canvas.resize(side, side);
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(SIDE, SIDE))),
            ..Default::default()
        };
        let root = input.viewports.entry(egui::ViewportId::ROOT);
        root.or_default().native_pixels_per_point = Some(scale);
        let out = ctx.run_ui(input, |ui| paint(ui.painter()));
        let shapes = out.shapes.len();
        canvas.show(&ctx, out, GROUND);
        (canvas, shapes)
    }

    /// Lines of every length from none, ending anywhere in a pixel.
    fn all() -> Vec<(f32, f32, f32)> {
        (0..50)
            .map(|k| {
                let k = k as f32;
                let middle = 30.0 + (k * 0.37).fract();
                let long = [0.0, 0.2, 0.7, 1.3, 9.1][k as usize % 5] * (1.0 + (k * 0.61).fract());
                (5.0 + k, middle - long, middle + long * 0.8)
            })
            .collect()
    }

    #[test]
    fn a_mesh_of_lines_is_the_picture_egui_makes_of_them_at_any_scale() {
        for scale in [0.8, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 3.0] {
            for ink in [
                Color32::from_rgb(200, 100, 50),
                Color32::from_rgba_unmultiplied(200, 100, 50, 130),
            ] {
                let (want, many) = drawn(scale, |p| {
                    for (x, a, b) in all() {
                        p.line_segment([pos2(x, a), pos2(x, b)], Stroke::new(1.0, ink));
                    }
                });
                let (got, few) = drawn(scale, |p| lines(p, all().into_iter(), ink));
                assert!(want.pixels.iter().any(|p| *p != GROUND));
                assert!(scale < 1.0 || few < many / 2, "{few} for {many}");
                for (k, (a, b)) in want.pixels.iter().zip(&got.pixels).enumerate() {
                    let off = |f: fn(&Color32) -> u8| f(a).abs_diff(f(b));
                    let off = off(Color32::r).max(off(Color32::g)).max(off(Color32::b));
                    let at = (k % want.width, k / want.width);
                    assert!(off <= 2, "at {at:?} of {scale}: {b:?} for {a:?}");
                }
            }
        }
    }

    #[test]
    fn whole_numbers_are_the_ones_rounding_gives() {
        for k in -4_000..4_000 {
            let v = k as f32 / 32.0;
            for v in [v, v.next_up(), v.next_down(), v * 77.7] {
                assert_eq!(nearest(v), v.round(), "{v}");
            }
        }
    }

    #[test]
    fn a_line_is_one_rectangle_where_a_point_is_a_whole_number_of_pixels() {
        for scale in [1.0, 2.0, 3.0] {
            let (_, bands) = bands(scale, Color32::RED);
            assert_eq!(bands.len(), 1, "{scale}");
            let (from, to, ink) = bands[0];
            assert!((to - from - 1.0).abs() < 1e-6 && ink == Color32::RED);
        }
    }
}
