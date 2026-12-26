//! **The last few seconds of what a processor has said**, sliding by from the
//! right: how the readings of a limiter or a transient shaper are laid along a
//! picture.

use egui::epaint::Mesh;
use egui::{pos2, vec2, Align2, Color32, Painter, Pos2, Rect, Shape};

use super::controls::small;
use super::plot;
use super::signal::Told;
use crate::theme;
use crate::visualiser::plot::ribbon;

/// How wide one moment is, in points.
const MOMENT: f32 = 2.0;

/// Where it goes, and how far back.
#[derive(Clone, Copy)]
pub struct Strip {
    pub rect: Rect,
    pub seconds: f32,
    /// Readings a second.
    pub readings: f32,
}

/// The readings as they are drawn, `N` numbers a moment, oldest first.
pub struct Moments<const N: usize> {
    rows: Vec<[f32; N]>,
    right: f32,
}

impl Strip {
    /// How many moments there is room for, and how many readings are in one.
    /// None when there is no room at all, as there is not for a frame while the
    /// window is laid out again.
    fn cut(&self) -> Option<(usize, usize)> {
        let wide = (self.rect.width() / MOMENT).floor() as usize;
        let all = (self.seconds * self.readings) as usize;
        (wide > 0).then(|| (wide, all.div_ceil(wide).max(1)))
    }

    /// How many readings it takes to be at rest.
    pub fn settles(&self) -> usize {
        self.cut().map_or(1, |(wide, each)| wide * each)
    }

    /// Lines at every second, and how long ago each is under them.
    pub fn times(&self, p: &Painter) {
        let Some((_, each)) = self.cut() else {
            return;
        };
        for s in 1..=self.seconds as usize {
            let x = self.rect.max.x - s as f32 * self.readings / each as f32 * MOMENT;
            if x < self.rect.min.x + 1.0 {
                break;
            }
            p.vline(x, self.rect.y_range(), plot::rule());
            if x > self.rect.min.x + 18.0 {
                let at = pos2(x, self.rect.max.y + 1.0);
                let ago = format!("{s} s ago");
                small(p, at, Align2::CENTER_TOP, &ago, theme::text_dim());
            }
        }
    }

    /// What has been said, each moment starting at `none` and every reading in
    /// it put to it by `add`. Moments begin at fixed readings, so that the
    /// picture slides and does not boil.
    pub fn moments<const N: usize>(
        &self,
        told: &Told,
        none: [f32; N],
        add: impl Fn(&mut [f32; N], &[f32]),
    ) -> Moments<N> {
        let right = self.rect.max.x;
        let Some((wide, each)) = self.cut() else {
            let rows = Vec::new();
            return Moments { rows, right };
        };
        let past = told.counted() as usize % each;
        let n = (wide * each + past).saturating_sub(each);
        let said = told.back(n);
        let first = n - said.len().min(n);
        let mut rows: Vec<[f32; N]> = Vec::with_capacity(wide);
        for (k, row) in said.enumerate() {
            if (k + first).is_multiple_of(each) || rows.is_empty() {
                rows.push(none);
            }
            if let Some(m) = rows.last_mut() {
                add(m, row);
            }
        }
        Moments { rows, right }
    }
}

impl<const N: usize> Moments<N> {
    pub fn rows(&self) -> &[[f32; N]] {
        &self.rows
    }

    fn across(&self, k: usize) -> f32 {
        self.right - (self.rows.len() - k) as f32 * MOMENT + MOMENT / 2.0
    }

    /// Filled between two heights.
    pub fn fill(&self, p: &Painter, colour: Color32, between: impl Fn(&[f32; N]) -> (f32, f32)) {
        let mut mesh = Mesh::default();
        let columns = self.rows.iter().enumerate().map(|(k, m)| {
            let (top, bottom) = between(m);
            (self.across(k), top, bottom)
        });
        ribbon(&mut mesh, columns, colour);
        p.add(Shape::mesh(mesh));
    }

    /// The points of a line at one height, if there are enough for one.
    pub fn line(&self, at: impl Fn(&[f32; N]) -> f32) -> Vec<Pos2> {
        if self.rows.len() < 2 {
            return Vec::new();
        }
        let each = self.rows.iter().enumerate();
        each.map(|(k, m)| pos2(self.across(k), at(m))).collect()
    }
}

/// A word on a line in a picture, on a ground of its own: what goes on under it
/// would make it hard to read.
pub fn tag(p: &Painter, at: Pos2, align: Align2, text: &str, colour: Color32) {
    let ground = p.add(Shape::Noop);
    let rect = small(p, at, align, text, colour).expand2(vec2(2.0, 0.0));
    let shade = super::well().gamma_multiply(0.75);
    p.set(ground, Shape::rect_filled(rect, 2.0, shade));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_slides_and_does_not_boil() {
        let strip = Strip {
            rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 50.0)),
            seconds: 2.0,
            readings: 100.0,
        };
        let seen = |n: usize| {
            let mut told = Told::default();
            told.pretend(1, (0..n).map(|k| (k * 7 % 23) as f32).collect());
            let add = |m: &mut [f32; 1], row: &[f32]| m[0] = m[0].max(row[0]);
            strip.moments(&told, [0.0], add).rows
        };
        // Four readings to a moment: that many later it is one moment along.
        let (a, b) = (seen(1_000), seen(1_004));
        assert_eq!(a.len(), 49);
        assert_eq!(a[1..], b[..b.len() - 1]);
        // And while one is being filled, the others stay as they were.
        let c = seen(1_002);
        assert_eq!(a[..], c[..c.len() - 1]);
        let mut none = strip;
        none.rect.max.x = none.rect.min.x;
        assert_eq!(none.settles(), 1);
        let told = Told::default();
        assert!(none.moments(&told, [0.0], |_, _| {}).rows.is_empty());
    }
}
