//! **What a picture stands on.** A well to draw in, the two axes a sound is
//! measured along (pitch across and decibels up), and the few shapes every face
//! is made of. Whatever runs across a picture is one shape, however many points
//! it has.

use applause_session::spectrum;
use egui::epaint::Mesh;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
};

use super::controls::small;
use super::well;
use crate::theme;
use crate::visualiser::analyst::{COLUMNS, HIGHEST, LOWEST};
use crate::visualiser::plot::ribbon;

/// What is kept clear for the names of the levels to the right of a picture,
/// and for those of the frequencies under it.
pub const GUTTER: Vec2 = vec2(28.0, 14.0);

/// Draw the well itself.
pub fn sink(p: &Painter, rect: Rect) {
    p.rect_filled(rect, CornerRadius::same(4), well());
}

/// Its edge, after what is in it, so that nothing spills over the corners.
pub fn rim(p: &Painter, rect: Rect) {
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, theme::grid_bar()),
        StrokeKind::Inside,
    );
}

/// A line in the grid, quieter than anything drawn over it.
pub fn rule() -> Stroke {
    Stroke::new(1.0, theme::grid().gamma_multiply(0.8))
}

/// Frequencies across a picture, as many points to an octave at the bottom as
/// at the top.
#[derive(Clone, Copy, Debug)]
pub struct Pitches {
    pub rect: Rect,
}

/// The frequencies that are named, and those that only have a line.
const NAMED: [(f32, &str); 10] = [
    (20.0, "20"),
    (50.0, "50"),
    (100.0, "100"),
    (200.0, "200"),
    (500.0, "500"),
    (1_000.0, "1k"),
    (2_000.0, "2k"),
    (5_000.0, "5k"),
    (10_000.0, "10k"),
    (20_000.0, "20k"),
];

impl Pitches {
    pub fn x(&self, hz: f32) -> f32 {
        let along = (hz.max(1.0) / LOWEST).ln() / (HIGHEST / LOWEST).ln();
        self.rect.min.x + along * self.rect.width()
    }

    /// The frequency at `x`, kept to what can be heard.
    pub fn hz(&self, x: f32) -> f32 {
        let along = (x - self.rect.min.x) / self.rect.width().max(1.0);
        LOWEST * (HIGHEST / LOWEST).powf(along.clamp(0.0, 1.0))
    }

    /// The middle of one of a spectrum's columns.
    pub fn column(&self, c: usize) -> f32 {
        self.rect.min.x + (c as f32 + 0.5) / COLUMNS as f32 * self.rect.width()
    }

    /// The frequency in the middle of a column.
    pub fn column_hz(c: usize) -> f32 {
        LOWEST * (HIGHEST / LOWEST).powf((c as f32 + 0.5) / COLUMNS as f32)
    }

    /// The lines, under everything.
    pub fn grid(&self, p: &Painter) {
        for decade in [10.0, 100.0, 1_000.0, 10_000.0] {
            for k in 1..10 {
                let hz = decade * k as f32;
                if !(LOWEST..HIGHEST).contains(&hz) || hz == LOWEST {
                    continue;
                }
                let strong = match k {
                    1 => 1.0,
                    2 | 5 => 0.7,
                    _ => 0.35,
                };
                let line = Stroke::new(1.0, theme::grid().gamma_multiply(strong));
                p.vline(self.x(hz), self.rect.y_range(), line);
            }
        }
    }

    /// The names, in the gutter under the picture.
    pub fn names(&self, p: &Painter) {
        for (hz, name) in NAMED {
            let (align, x) = match hz {
                h if h <= LOWEST => (Align2::LEFT_TOP, self.rect.min.x + 4.0),
                h if h >= HIGHEST => (Align2::RIGHT_TOP, self.rect.max.x),
                _ => (Align2::CENTER_TOP, self.x(hz)),
            };
            small(
                p,
                pos2(x, self.rect.max.y + 1.0),
                align,
                name,
                theme::text_dim(),
            );
        }
    }

    /// A piano keyboard along the axis: which note each frequency is. Every C
    /// is named. Quiet, because it is a ruler and not something to play.
    pub fn keyboard(&self, p: &Painter, strip: Rect) {
        let mut keys = Mesh::default();
        let key = |pitch: i32| 440.0 * 2f32.powf((pitch - 69) as f32 / 12.0);
        let edge = |pitch: i32| self.x(key(pitch) * 2f32.powf(-0.5 / 12.0));
        let white = well().lerp_to_gamma(theme::text_dim(), 0.45);
        p.rect_filled(strip, 0.0, white);
        let black = strip.min.y + strip.height() * 0.55;
        // From the E under the axis to the top of it.
        for pitch in 15..136 {
            let a = edge(pitch).max(strip.min.x);
            let b = edge(pitch + 1).min(strip.max.x);
            if b <= a {
                continue;
            }
            let line = |x: f32, from: f32| {
                Rect::from_min_max(pos2(x - 0.4, from), pos2(x + 0.4, strip.max.y))
            };
            match pitch % 12 {
                1 | 3 | 6 | 8 | 10 => {
                    let top = Rect::from_min_max(pos2(a, strip.min.y), pos2(b, black));
                    keys.add_colored_rect(top, well());
                    keys.add_colored_rect(line((a + b) / 2.0, black), well());
                }
                // Two white keys with no black one between them.
                0 | 5 => keys.add_colored_rect(line(a, strip.min.y), well()),
                _ => {}
            }
        }
        p.add(Shape::mesh(keys));
        for octave in 1..10 {
            let x = edge(12 * (octave + 1));
            small(
                p,
                pos2(x + 1.0, strip.max.y),
                Align2::LEFT_TOP,
                &format!("C{octave}"),
                theme::text_dim(),
            );
        }
    }
}

/// The note nearest a frequency, and how many hundredths of a semitone off it
/// is.
pub fn note(hz: f32) -> (String, f32) {
    let pitch = 69.0 + 12.0 * (hz / 440.0).log2();
    let near = pitch.round();
    let name = applause_edit::ops::notes::pitch_name(near.clamp(0.0, 127.0) as u8);
    (name, (pitch - near) * 100.0)
}

/// Decibels up a picture.
#[derive(Clone, Copy, Debug)]
pub struct Levels {
    pub rect: Rect,
    pub top: f32,
    pub bottom: f32,
}

impl Levels {
    /// As far up as down about nothing.
    pub fn either(rect: Rect, span: f32) -> Self {
        Self {
            rect,
            top: span,
            bottom: -span,
        }
    }

    pub fn y(&self, db: f32) -> f32 {
        let down = (self.top - db) / (self.top - self.bottom);
        self.rect.min.y + down.clamp(-0.02, 1.02) * self.rect.height()
    }

    pub fn db(&self, y: f32) -> f32 {
        let down = (y - self.rect.min.y) / self.rect.height().max(1.0);
        self.top - down * (self.top - self.bottom)
    }

    /// The round levels, `step` apart, clear of both ends.
    pub fn steps(&self, step: f32) -> impl Iterator<Item = f32> + '_ {
        let first = (self.top / step).ceil() * step;
        (0..)
            .map(move |k| first - k as f32 * step)
            .take_while(|db| *db > self.bottom + 0.01)
            .filter(|db| *db < self.top - 0.01)
    }

    pub fn grid(&self, p: &Painter, step: f32) {
        for db in self.steps(step) {
            p.hline(self.rect.x_range(), self.y(db), rule());
        }
    }

    /// The names of the levels, in the gutter to the right.
    pub fn names(&self, p: &Painter, step: f32, sign: bool) {
        for db in self.steps(step) {
            let y = self.y(db);
            let name = match sign && db > 0.0 {
                true => format!("+{db:.0}"),
                false => format!("{db:.0}"),
            };
            let at = pos2(self.rect.max.x + GUTTER.x - 5.0, y);
            small(p, at, Align2::RIGHT_CENTER, &name, theme::text_dim());
        }
    }
}

/// How a spectrum is leaned so that music is drawn level: dB an octave, about
/// 1 kHz.
pub const LEAN: f32 = 4.5;

/// What that adds in the middle of a column.
pub fn lean(c: usize) -> f32 {
    let octave = (HIGHEST / LOWEST).log2() / COLUMNS as f32;
    LEAN * ((c as f32 + 0.5) * octave - (1_000.0 / LOWEST).log2())
}

/// A spectrum as heights: each column's level, leaned, between `levels`.
/// Smoothed over about an eighth of an octave, so that it is the shape of the
/// sound that is seen and not every partial in it.
pub fn spectrum(across: &Pitches, levels: &Levels, power: &[f32], gain: f32) -> Vec<Pos2> {
    const NEAR: [f32; 7] = [1.0, 2.0, 3.0, 4.0, 3.0, 2.0, 1.0];
    let last = power.len().saturating_sub(1);
    (0..power.len())
        .map(|c| {
            let near = NEAR.iter().enumerate();
            let sum: f32 = near
                .map(|(k, w)| w * power[(c + k).saturating_sub(3).min(last)])
                .sum();
            let db = spectrum::db(sum / 16.0);
            // Silence lies on the floor, whatever the lean.
            let up = ((db + 120.0) / 20.0).min(1.0);
            pos2(across.column(c), levels.y(db + gain + lean(c) * up))
        })
        .collect()
}

/// The area between a line and a height.
pub fn area(p: &Painter, line: &[Pos2], floor: f32, colour: Color32) {
    let mut mesh = Mesh::default();
    ribbon(
        &mut mesh,
        line.iter()
            .map(|at| (at.x, at.y.min(floor), at.y.max(floor))),
        colour,
    );
    p.add(Shape::mesh(mesh));
}

pub fn line(p: &Painter, points: Vec<Pos2>, stroke: Stroke) {
    p.add(Shape::line(points, stroke));
}

/// The same with as few points as will do, for a face with a dozen of them.
pub fn fine_line(p: &Painter, points: Vec<Pos2>, stroke: Stroke) {
    p.add(Shape::line(thinned(points), stroke));
}

/// A line from left to right without the points that say nothing: what is left
/// is never further than a twentieth of a point from what was there. A line
/// with a point to every pixel is mostly straight.
fn thinned(mut points: Vec<Pos2>) -> Vec<Pos2> {
    const NEAR: f32 = 0.05;
    let Some(&first) = points.first() else {
        return points;
    };
    // From the last point kept, the slopes that pass near enough to every one
    // since.
    let (mut from, mut last, mut kept) = (first, first, 1);
    let mut reach = (f32::MIN, f32::MAX);
    for k in 1..points.len() {
        let at = points[k];
        let slopes = |from: Pos2| {
            let along = at.x - from.x;
            let up = at.y - from.y;
            match along > 1e-3 {
                true => ((up - NEAR) / along, (up + NEAR) / along, up / along),
                // Straight up, or back: nothing can be left out before it.
                false => (f32::MAX, f32::MIN, 0.0),
            }
        };
        let (low, high, slope) = slopes(from);
        if k > 1 && !(reach.0..=reach.1).contains(&slope) {
            points[kept] = last;
            kept += 1;
            from = last;
            let (low, high, _) = slopes(from);
            reach = (low, high);
        } else {
            reach = (reach.0.max(low), reach.1.min(high));
        }
        last = at;
    }
    if points.len() > 1 {
        points[kept] = last;
        kept += 1;
    }
    points.truncate(kept);
    points
}

/// A bar hanging from the top of `rect`, `part` of the way down.
pub fn fill_down(p: &Painter, rect: Rect, part: f32, colour: Color32) {
    let down = rect.height() * part.clamp(0.0, 1.0);
    let lit = Rect::from_min_size(rect.min, vec2(rect.width(), down));
    p.rect_filled(lit, CornerRadius::same(2), colour);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn away(line: &[Pos2], at: Pos2) -> f32 {
        let each = line.windows(2).map(|w| {
            let along = w[1] - w[0];
            let t = (at - w[0]).dot(along) / along.length_sq().max(1e-9);
            (w[0] + along * t.clamp(0.0, 1.0) - at).length()
        });
        each.fold(f32::MAX, f32::min)
    }

    #[test]
    fn a_thinned_line_is_where_it_was() {
        // A height for each place, and the most points it should need.
        type Case = (fn(f32) -> f32, usize);
        let shapes: [Case; 4] = [
            (|_| 7.0, 2),
            (
                |x| {
                    if x < 100.0 {
                        0.3 * x
                    } else {
                        30.0 - 50.0 * (x - 100.0).min(1.0)
                    }
                },
                4,
            ),
            (|x| 40.0 * (x / 30.0).sin(), 120),
            (|x| (x * 12.9898).sin() * 30.0, 201),
        ];
        for (n, (f, most)) in shapes.into_iter().enumerate() {
            let all: Vec<Pos2> = (0..=200).map(|k| pos2(k as f32, f(k as f32))).collect();
            let few = thinned(all.clone());
            assert!(few.len() <= most, "{n}: {}", few.len());
            assert_eq!((few[0], few[few.len() - 1]), (all[0], all[200]));
            for at in all {
                let off = away(&few, at);
                assert!(off < 0.051, "{n}: {off} at {at:?}");
            }
        }
        // One that goes back on itself is left alone.
        let square = [(0.0, 0.0), (9.0, 0.0), (9.0, 9.0), (0.0, 9.0), (0.0, 0.0)];
        let square: Vec<Pos2> = square.into_iter().map(|(x, y)| pos2(x, y)).collect();
        assert_eq!(thinned(square.clone()), square);
        assert_eq!(thinned(Vec::new()), []);
        assert_eq!(thinned(vec![pos2(1.0, 2.0)]), [pos2(1.0, 2.0)]);
    }
}
