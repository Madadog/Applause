//! The music font, and drawing with it.
//!
//! The font is a small part of a SMuFL one, kept in `assets` with its licence.
//! In such a font a staff is one em tall, so a staff space is a quarter of the
//! font size, and every sign's origin is a place on the staff.
//!
//! [`Pen`] turns the notation's ink, which is in staff spaces, into egui
//! shapes. It keeps each sign's galley for as long as it lives, which is one
//! frame: a galley points into the font atlas, which can be made again between
//! frames, and looking it up costs a hash of its text each time.

use std::collections::HashMap;
use std::sync::Arc;

use applause_edit::score::engrave::{Ink, Mark};
use egui::epaint::{CubicBezierShape, Mesh, TextShape};
use egui::{pos2, vec2, Color32, FontFamily, FontId, Galley, Painter, Pos2, Shape, Stroke, Vec2};

const NAME: &str = "notation";
const BYTES: &[u8] = include_bytes!("../../assets/notation.otf");

/// Add the music font to egui's.
pub fn install(fonts: &mut egui::FontDefinitions) {
    let mut data = egui::FontData::from_static(BYTES);
    // Hinting moves outlines to suit small text, and a notehead must stay
    // where the staff line is.
    data.tweak.hinting = Some(false);
    fonts.font_data.insert(NAME.into(), Arc::new(data));
    (fonts.families).insert(FontFamily::Name(NAME.into()), vec![NAME.into()]);
}

/// Draws signs, lines and curves at one staff size.
pub struct Pen {
    painter: Painter,
    family: Option<FontFamily>,
    signs: HashMap<(char, u32), (Arc<Galley>, Vec2)>,
    /// How many points a staff space is.
    pub sp: f32,
    /// It draws for a printer: in lines, where the screen takes triangles.
    pub paper: bool,
    shapes: Vec<Shape>,
}

impl Pen {
    pub fn new(painter: Painter, sp: f32) -> Self {
        let family = FontFamily::Name(NAME.into());
        // A bare egui context, as some tests have, does not know the font, and
        // asking it for one it does not know is a panic.
        let known = (painter.ctx()).fonts(|f| f.definitions().families.contains_key(&family));
        Self {
            painter,
            family: known.then_some(family),
            signs: HashMap::new(),
            sp,
            paper: false,
            shapes: Vec::new(),
        }
    }

    pub fn painter(&self) -> &Painter {
        &self.painter
    }

    /// Draw one sign with its origin at `at`.
    pub fn sign(&mut self, code: char, at: Pos2, size: f32, colour: Color32) {
        let Some(family) = &self.family else {
            return;
        };
        let em = self.sp * 4.0 * size;
        let (galley, origin) = (self.signs).entry((code, em.to_bits())).or_insert_with(|| {
            let font = FontId::new(em, family.clone());
            let g = (self.painter).layout_no_wrap(code.into(), font, Color32::PLACEHOLDER);
            let origin = g.rows.first().map_or(Vec2::ZERO, |row| {
                let glyph = row.glyphs.first().map_or(Pos2::ZERO, |g| g.pos);
                row.pos.to_vec2() + glyph.to_vec2()
            });
            (g, origin)
        });
        let text =
            TextShape::new(at - *origin, galley.clone(), colour).with_override_text_color(colour);
        self.shapes.push(text.into());
    }

    pub fn line(&mut self, a: Pos2, b: Pos2, w: f32, colour: Color32) {
        (self.shapes).push(Shape::line_segment([a, b], Stroke::new(w, colour)));
    }

    pub fn shape(&mut self, shape: impl Into<Shape>) {
        self.shapes.push(shape.into());
    }

    /// Draw a mark of the notation, its origin at `at`.
    pub fn mark(&mut self, m: &Ink, at: Pos2, colour: Color32) {
        let sp = self.sp;
        let to = |p: [f32; 2]| pos2(at.x + p[0] * sp, at.y + p[1] * sp);
        match *m {
            Ink::Glyph { code, x, y, size } => self.sign(code, to([x, y]), size, colour),
            Ink::Line { a, b, w } => {
                // Never so thin that it is grey.
                let least = 1.0 / self.painter.pixels_per_point();
                self.line(to(a), to(b), (w * sp).max(least), colour);
            }
            Ink::Beam { a, b, h } => {
                let down = vec2(0.0, h * sp);
                let (a, b) = (to(a), to(b));
                let points = vec![a, b, b + down, a + down];
                (self.shapes).push(Shape::convex_polygon(points, colour, Stroke::NONE));
            }
            Ink::Tie { a, b, bow } => self.tie(to(a), to(b), bow * sp, colour),
        }
    }

    /// A crescent: two curves with the same ends, filled between. As a mesh
    /// because it is not convex, with its edges drawn over to smooth them.
    fn tie(&mut self, a: Pos2, b: Pos2, bow: f32, colour: Color32) {
        let wide = (b.x - a.x) * 0.25;
        let curve = |bow: f32| {
            let points = [a, a + vec2(wide, bow), b + vec2(-wide, bow), b];
            CubicBezierShape::from_points_stroke(
                points,
                false,
                Color32::TRANSPARENT,
                Stroke::new(0.8, colour),
            )
        };
        let thick = self.sp * 0.22 * bow.signum();
        let (inner, outer) = (curve(bow - thick), curve(bow));
        const STEPS: u32 = 12;
        if self.paper {
            let on = |c: &CubicBezierShape, i: u32| c.sample(i as f32 / STEPS as f32);
            let points = (0..=STEPS).map(|i| on(&outer, i));
            let back = (0..=STEPS).rev().map(|i| on(&inner, i));
            let points = points.chain(back).collect();
            (self.shapes).push(Shape::convex_polygon(points, colour, Stroke::NONE));
            return;
        }
        let mut mesh = Mesh::default();
        for i in 0..=STEPS {
            let t = i as f32 / STEPS as f32;
            mesh.colored_vertex(inner.sample(t), colour);
            mesh.colored_vertex(outer.sample(t), colour);
        }
        for i in 0..STEPS {
            let k = i * 2;
            mesh.add_triangle(k, k + 1, k + 2);
            mesh.add_triangle(k + 1, k + 3, k + 2);
        }
        self.shapes.push(mesh.into());
        self.shapes.push(inner.into());
        self.shapes.push(outer.into());
    }

    pub fn marks<'a>(
        &mut self,
        marks: impl IntoIterator<Item = &'a Mark>,
        at: Pos2,
        colour: impl Fn(&Mark) -> Color32,
    ) {
        for m in marks {
            self.mark(&m.ink, at, colour(m));
        }
    }

    /// Put down everything drawn so far.
    pub fn flush(&mut self) {
        self.painter.extend(std::mem::take(&mut self.shapes));
    }
}

impl Drop for Pen {
    fn drop(&mut self) {
        self.flush();
    }
}
