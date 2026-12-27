//! **egui drawn by the processor** into a plain buffer, for a window that has
//! no graphics card behind it: the strip over a plugin's own editor
//! ([`crate::over`]).
//!
//! egui hands over shapes, makes them triangles with a colour at each corner,
//! and has one texture, its letters. This fills the triangles.
//!
//! # Only what has changed
//!
//! A meter moving is a few hundred pixels of a strip that has a hundred
//! thousand, so each frame's shapes are held against the last one's and only
//! where they differ is drawn again ([`Canvas::show`]). What was redrawn is
//! also all that has to be sent.
//!
//! Colours are blended as egui's own painter does it: premultiplied, in gamma
//! space.

use egui::epaint::{ClippedPrimitive, ClippedShape, Mesh, Primitive};
use egui::{Color32, ColorImage, ImageData, Rect, TextureId, TexturesDelta};

/// More places than this are drawn as one that holds them all.
const PLACES: usize = 12;

/// A rectangle of pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Area {
    pub fn width(&self) -> usize {
        self.x1.saturating_sub(self.x0)
    }

    pub fn height(&self) -> usize {
        self.y1.saturating_sub(self.y0)
    }

    fn is_empty(&self) -> bool {
        self.width() == 0 || self.height() == 0
    }

    fn meets(&self, o: &Area) -> bool {
        self.x0 <= o.x1 && o.x0 <= self.x1 && self.y0 <= o.y1 && o.y0 <= self.y1
    }

    fn with(&self, o: &Area) -> Area {
        Area {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }

    fn within(&self, o: &Area) -> Area {
        Area {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1),
            y1: self.y1.min(o.y1),
        }
    }
}

/// A picture being drawn, and the letters it is drawn with.
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    /// Rows from the top, opaque.
    pub pixels: Vec<Color32>,
    letters: ColorImage,
    /// What is drawn, and with what: until either is another, it stands.
    shown: Vec<ClippedShape>,
    on: Option<(f32, Color32)>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            pixels: Vec::new(),
            letters: ColorImage::filled([1, 1], Color32::WHITE),
            shown: Vec::new(),
            on: None,
        }
    }
}

impl Canvas {
    /// Be this big. What was drawn is gone if that is a change.
    pub fn resize(&mut self, width: usize, height: usize) {
        if (self.width, self.height) != (width, height) {
            (self.width, self.height) = (width, height);
            self.pixels = vec![Color32::BLACK; width * height];
            self.on = None;
        }
    }

    /// Draw all of it next time.
    pub fn forget(&mut self) {
        self.on = None;
    }

    /// Show a frame egui has made, over `ground`. Where that changed anything.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        frame: egui::FullOutput,
        ground: Color32,
    ) -> Vec<Area> {
        let scale = frame.pixels_per_point;
        // Said once each, so taken up whether or not anything is drawn.
        if self.learn(&frame.textures_delta) || self.on != Some((scale, ground)) {
            self.on = None;
        }
        let all = Area {
            x0: 0,
            y0: 0,
            x1: self.width,
            y1: self.height,
        };
        let places = match self.on {
            None => vec![all],
            Some(_) => self.changed(&frame.shapes, scale, &all),
        };
        for place in &places {
            for y in place.y0..place.y1 {
                self.pixels[y * self.width..][place.x0..place.x1].fill(ground);
            }
            // Not all of it has to be made triangles of, or looked through.
            let here = |s: &&ClippedShape| !self.area(reach(s), scale).within(place).is_empty();
            let some = frame.shapes.iter().filter(here).cloned().collect();
            for made in ctx.tessellate(some, scale) {
                self.draw(&made, scale, place);
            }
        }
        self.on = Some((scale, ground));
        self.shown = frame.shapes;
        places
    }

    /// Where these shapes differ from those shown.
    fn changed(&self, shapes: &[ClippedShape], scale: f32, all: &Area) -> Vec<Area> {
        let was = &self.shown;
        let mut places: Vec<Area> = Vec::new();
        let mut differ = |s: &ClippedShape| {
            let area = self.area(reach(s), scale).within(all);
            if area.is_empty() {
                return;
            }
            let mut area = area;
            // Whatever it touches is drawn with it, once.
            places.retain(|p| {
                let meets = p.meets(&area);
                if meets {
                    area = area.with(p);
                }
                !meets
            });
            places.push(area);
        };
        if was.len() == shapes.len() {
            for (a, b) in was.iter().zip(shapes).filter(|(a, b)| a != b) {
                differ(a);
                differ(b);
            }
        } else {
            let same = was.iter().zip(shapes);
            let before = same.take_while(|(a, b)| a == b).count();
            let same = was[before..]
                .iter()
                .rev()
                .zip(shapes[before..].iter().rev());
            let after = same.take_while(|(a, b)| a == b).count();
            was[before..was.len() - after].iter().for_each(&mut differ);
            shapes[before..shapes.len() - after]
                .iter()
                .for_each(&mut differ);
        }
        match places.len() > PLACES {
            true => places
                .into_iter()
                .reduce(|a, b| a.with(&b))
                .into_iter()
                .collect(),
            false => places,
        }
    }

    /// The pixels a rectangle of points is on, with one round it for the soft
    /// edges egui draws.
    fn area(&self, rect: Rect, scale: f32) -> Area {
        let down = |v: f32, most: usize| ((v * scale - 1.0).floor().max(0.0) as usize).min(most);
        let up = |v: f32, most: usize| ((v * scale + 1.0).ceil().max(0.0) as usize).min(most);
        Area {
            x0: down(rect.min.x, self.width),
            y0: down(rect.min.y, self.height),
            x1: up(rect.max.x, self.width),
            y1: up(rect.max.y, self.height),
        }
    }

    /// Take up the letters egui has added. Whether the old ones have moved.
    fn learn(&mut self, delta: &TexturesDelta) -> bool {
        let mut moved = false;
        for (id, delta) in &delta.set {
            if *id != TextureId::default() {
                continue;
            }
            let ImageData::Color(image) = &delta.image;
            match delta.pos {
                None => {
                    self.letters = (**image).clone();
                    moved = true;
                }
                Some([x, y]) => {
                    let [w, h] = image.size;
                    for row in 0..h {
                        let to = (y + row) * self.letters.size[0] + x;
                        let from = row * w;
                        if let Some(line) = self.letters.pixels.get_mut(to..to + w) {
                            line.copy_from_slice(&image.pixels[from..from + w]);
                        }
                    }
                }
            }
        }
        moved
    }

    fn draw(&mut self, made: &ClippedPrimitive, scale: f32, place: &Area) {
        let Primitive::Mesh(mesh) = &made.primitive else {
            return;
        };
        if mesh.texture_id != TextureId::default() {
            return;
        }
        let clip = made.clip_rect;
        let edge = |x: f32, most: usize| ((x * scale).round().max(0.0) as usize).min(most);
        let clip = Area {
            x0: edge(clip.min.x, self.width),
            y0: edge(clip.min.y, self.height),
            x1: edge(clip.max.x, self.width),
            y1: edge(clip.max.y, self.height),
        };
        let clip = clip.within(place);
        if !clip.is_empty() {
            self.mesh(mesh, clip, scale);
        }
    }

    fn mesh(&mut self, mesh: &Mesh, clip: Area, scale: f32) {
        let [tw, th] = self.letters.size;
        let (letters, stride) = (&self.letters.pixels, self.width);
        let texel = |u: f32, v: f32| {
            let x = ((u * tw as f32) as usize).min(tw - 1);
            let y = ((v * th as f32) as usize).min(th - 1);
            letters[y * tw + x]
        };
        for of in mesh.indices.as_chunks::<3>().0 {
            let corner = |i: usize| &mesh.vertices[of[i] as usize];
            let (mut a, mut b, c) = (corner(0), corner(1), corner(2));
            if (a.color, b.color, c.color) == (Color32::TRANSPARENT, a.color, a.color) {
                continue;
            }
            let side = |p: egui::Pos2, q: egui::Pos2, x: f32, y: f32| {
                (q.x - p.x) * (y - p.y) - (q.y - p.y) * (x - p.x)
            };
            let mut area = side(a.pos, b.pos, c.pos.x, c.pos.y);
            if area == 0.0 || !area.is_finite() {
                continue;
            }
            if area < 0.0 {
                std::mem::swap(&mut a, &mut b);
                area = -area;
            }
            let edges = [(b.pos, c.pos), (c.pos, a.pos), (a.pos, b.pos)];
            let ys = [a.pos.y, b.pos.y, c.pos.y].map(|y| y * scale);
            let top = ys.iter().fold(f32::MAX, |m, y| m.min(*y)).floor();
            let bottom = ys.iter().fold(f32::MIN, |m, y| m.max(*y)).ceil();
            let top = (top.max(0.0) as usize).max(clip.y0);
            let bottom = (bottom.max(0.0) as usize).min(clip.y1);
            let one = a.color == b.color && b.color == c.color;
            let flat = one && a.uv == b.uv && b.uv == c.uv;
            let plain = match flat {
                true => tint(a.color, texel(a.uv.x, a.uv.y)),
                false => a.color,
            };
            if flat && plain == Color32::TRANSPARENT {
                continue;
            }
            for y in top..bottom {
                let py = (y as f32 + 0.5) / scale;
                let Some((from, to)) = span(edges, py, scale, clip.x0, clip.x1) else {
                    continue;
                };
                let row = &mut self.pixels[y * stride..][from..to];
                if flat {
                    match plain.a() {
                        255 => row.fill(plain),
                        _ => row.iter_mut().for_each(|p| *p = blend(*p, plain)),
                    }
                    continue;
                }
                // What each corner has is mixed evenly along the row, so from
                // its start and a step.
                let at = |px: f32| edges.map(|(p, q)| side(p, q, px, py) / area);
                let start = at((from as f32 + 0.5) / scale);
                let next = at((from as f32 + 1.5) / scale);
                let line = |f: fn(&egui::epaint::Vertex) -> f32| {
                    let (a, b, c) = (f(a), f(b), f(c));
                    let v = |w: [f32; 3]| a * w[0] + b * w[1] + c * w[2];
                    (v(start), v(next) - v(start))
                };
                let (u, du) = line(|v| v.uv.x);
                let (v, dv) = line(|v| v.uv.y);
                if one {
                    for (i, p) in row.iter_mut().enumerate() {
                        let t = texel(u + du * i as f32, v + dv * i as f32);
                        if t != Color32::TRANSPARENT {
                            *p = blend(*p, tint(plain, t));
                        }
                    }
                    continue;
                }
                let colour: [(f32, f32); 4] = [
                    line(|v| f32::from(v.color.r())),
                    line(|v| f32::from(v.color.g())),
                    line(|v| f32::from(v.color.b())),
                    line(|v| f32::from(v.color.a())),
                ];
                for (i, p) in row.iter_mut().enumerate() {
                    let i = i as f32;
                    let [r, g, b, a] = colour.map(|(c, dc)| (c + dc * i + 0.5) as u8);
                    let mixed = Color32::from_rgba_premultiplied(r, g, b, a);
                    *p = blend(*p, tint(mixed, texel(u + du * i, v + dv * i)));
                }
            }
        }
    }
}

/// What of the window a shape can be on.
fn reach(s: &ClippedShape) -> Rect {
    s.shape.visual_bounding_rect().intersect(s.clip_rect)
}

/// The pixels of one row, between `x0` and `x1`, whose middles are inside these
/// three edges. One on an edge two triangles share belongs to one of them.
fn span(
    edges: [(egui::Pos2, egui::Pos2); 3],
    py: f32,
    scale: f32,
    x0: usize,
    x1: usize,
) -> Option<(usize, usize)> {
    let inside = |x: usize| {
        let px = (x as f32 + 0.5) / scale;
        edges.iter().all(|(p, q)| {
            let (dx, dy) = (q.x - p.x, q.y - p.y);
            // From the same end whichever of the two triangles asks, so that
            // what is rounded off is the same for both.
            let from = if (p.x, p.y) < (q.x, q.y) { p } else { q };
            let w = dx * (py - from.y) - dy * (px - from.x);
            w > 0.0 || (w == 0.0 && (dy < 0.0 || (dy == 0.0 && dx > 0.0)))
        })
    };
    let (mut lo, mut hi) = (x0 as f32, x1 as f32);
    for (p, q) in edges {
        let (dx, dy) = (q.x - p.x, q.y - p.y);
        if dy == 0.0 {
            if dx * (py - p.y) < 0.0 {
                return None;
            }
            continue;
        }
        // Where this edge crosses the row, in pixels.
        let x = (p.x + dx * (py - p.y) / dy) * scale - 0.5;
        match dy < 0.0 {
            true => lo = lo.max(x),
            false => hi = hi.min(x + 1.0),
        }
    }
    // Near enough: settled by asking, so that what meets here agrees.
    let mut from = (lo.floor().max(0.0) as usize).saturating_sub(1).max(x0);
    let mut to = ((hi.ceil().max(0.0) as usize) + 1).min(x1);
    while from < to && !inside(from) {
        from += 1;
    }
    while to > from && !inside(to - 1) {
        to -= 1;
    }
    (from < to).then_some((from, to))
}

fn tint(a: Color32, b: Color32) -> Color32 {
    let by = |a: u8, b: u8| ((u16::from(a) * u16::from(b) + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(
        by(a.r(), b.r()),
        by(a.g(), b.g()),
        by(a.b(), b.b()),
        by(a.a(), b.a()),
    )
}

fn blend(under: Color32, over: Color32) -> Color32 {
    match over.a() {
        255 => over,
        a => {
            let rest = 255 - u16::from(a);
            let through =
                |u: u8, o: u8| (u16::from(o) + (u16::from(u) * rest + 127) / 255).min(255) as u8;
            Color32::from_rgb(
                through(under.r(), over.r()),
                through(under.g(), over.g()),
                through(under.b(), over.b()),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Rect};

    fn drawn(scale: f32, paint: impl Fn(&egui::Painter)) -> Canvas {
        let ctx = egui::Context::default();
        let mut canvas = Canvas::default();
        let side = (40.0 * scale) as usize;
        canvas.resize(side, side);
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(40.0, 40.0))),
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale);
        let out = ctx.run_ui(input, |ui| paint(ui.painter()));
        canvas.show(&ctx, out, Color32::from_rgb(10, 20, 30));
        canvas
    }

    fn at(c: &Canvas, x: usize, y: usize) -> [u8; 3] {
        let p = c.pixels[y * c.width + x];
        [p.r(), p.g(), p.b()]
    }

    #[test]
    fn a_box_is_where_it_was_put_at_any_scale() {
        for scale in [1.0, 1.5, 2.0] {
            let c = drawn(scale, |p| {
                let rect = Rect::from_min_max(pos2(10.0, 10.0), pos2(20.0, 30.0));
                p.rect_filled(rect, 0.0, Color32::from_rgb(200, 100, 50));
            });
            let px = |v: f32| (v * scale) as usize;
            assert_eq!(at(&c, px(15.0), px(20.0)), [200, 100, 50], "{scale}");
            assert_eq!(at(&c, px(5.0), px(20.0)), [10, 20, 30]);
            assert_eq!(at(&c, px(25.0), px(20.0)), [10, 20, 30]);
        }
    }

    #[test]
    fn half_a_colour_is_laid_on_once_with_no_seam_where_triangles_meet() {
        let c = drawn(1.0, |p| {
            let rect = Rect::from_min_max(pos2(4.0, 4.0), pos2(36.0, 36.0));
            p.rect_filled(rect, 0.0, Color32::from_black_alpha(128));
        });
        let want = at(&c, 8, 20);
        assert!(want[2] < 20 && want[2] > 10, "{want:?}");
        for x in 6..34 {
            for y in 6..34 {
                assert_eq!(at(&c, x, y), want, "{x} {y}");
            }
        }
    }

    #[test]
    fn a_narrow_box_has_no_hole_and_no_pixel_twice_at_any_scale() {
        for scale in [1.0, 1.1, 1.25, 1.5, 2.25, 2.5, 3.0] {
            let pixel = 1.0 / scale;
            // One pixel wide and an odd number of them tall: where its two
            // triangles meet goes through the middle of the one in the middle.
            let boxes = |k: usize| {
                let at = pos2(k as f32 * 2.0 * pixel, (k % 9) as f32 * pixel);
                let tall = (5 + k % 3 * 8) as f32;
                Rect::from_min_size(at, vec2(pixel, tall * pixel))
            };
            let c = drawn(scale, |p| {
                let mut mesh = egui::Mesh::default();
                (0..18)
                    .for_each(|k| mesh.add_colored_rect(boxes(k), Color32::from_black_alpha(128)));
                p.add(mesh);
            });
            let want = at(&c, 0, 1);
            for k in 0..18 {
                let from = k % 9;
                for y in from..from + 5 + k % 3 * 8 {
                    assert_eq!(at(&c, k * 2, y), want, "{k} {y} at {scale}");
                }
            }
        }
    }

    #[test]
    fn letters_are_letters() {
        let c = drawn(1.0, |p| {
            p.text(
                pos2(2.0, 2.0),
                egui::Align2::LEFT_TOP,
                "L",
                egui::FontId::proportional(30.0),
                Color32::WHITE,
            );
        });
        // Tall on the left, and along the bottom.
        let bright = |x: usize, y: usize| at(&c, x, y)[0] > 128;
        let rows = (0..40).filter(|y| (0..12).any(|x| bright(x, *y))).count();
        let columns = (0..40).filter(|x| (0..40).any(|y| bright(*x, y))).count();
        assert!((15..30).contains(&rows), "{rows}");
        assert!((8..20).contains(&columns), "{columns}");
        assert!(bright(5, 12) || bright(4, 12) || bright(6, 12));
        assert!(!bright(13, 12));
    }

    #[test]
    fn drawing_where_it_changed_is_the_same_as_drawing_it_all() {
        let ctx = egui::Context::default();
        let mut canvas = Canvas::default();
        canvas.resize(200, 60);
        let frame = |n: usize| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 60.0))),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                let p = ui.painter();
                for k in 0..10 {
                    let at = pos2(4.0 + 19.0 * k as f32, 20.0);
                    let grey = Color32::from_gray(if k == n { 250 } else { 90 });
                    p.rect_filled(Rect::from_min_size(at, vec2(15.0, 30.0)), 3.0, grey);
                    p.circle_filled(at + vec2(8.0, 20.0), 5.0, Color32::from_black_alpha(90));
                }
                let word = format!("no. {n}");
                let font = egui::FontId::proportional(12.0);
                let ink = Color32::WHITE;
                p.text(pos2(2.0, 2.0), egui::Align2::LEFT_TOP, word, font, ink);
                if n == 3 {
                    p.rect_filled(
                        Rect::from_min_max(pos2(150.0, 2.0), pos2(190.0, 12.0)),
                        0.0,
                        ink,
                    );
                }
            })
        };
        let ground = Color32::from_rgb(10, 20, 30);
        assert_eq!(canvas.show(&ctx, frame(0), ground).len(), 1);
        for n in [1, 2, 3, 4, 4, 9] {
            let mut small = canvas.show(&ctx, frame(n), ground);
            let some: usize = small.iter().map(|a| a.width() * a.height()).sum();
            assert!(some < 200 * 60 * 2 / 3, "{n}: {some}");
            let bit = canvas.pixels.clone();
            canvas.forget();
            small = canvas.show(&ctx, frame(n), ground);
            assert_eq!(small[0].width(), 200);
            assert!(bit == canvas.pixels, "{n}");
        }
        assert!(canvas.show(&ctx, frame(9), ground).is_empty());
    }
}
