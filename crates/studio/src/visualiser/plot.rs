//! **The spectrum, painted**: axes, curves, filled shares, the strip that says
//! who is loudest where, and the difference between two points.
//!
//! Every filled shape here is one mesh, whatever it is made of: forty tracks'
//! shares are one shape and not twelve thousand.

use applause_session::spectrum::{self, Scale};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke};

use crate::theme;

/// The frequencies with a line, and the ones with a name.
const LINES: [(f32, &str); 28] = [
    (20.0, "20"),
    (30.0, ""),
    (40.0, ""),
    (50.0, "50"),
    (60.0, ""),
    (70.0, ""),
    (80.0, ""),
    (90.0, ""),
    (100.0, "100"),
    (200.0, "200"),
    (300.0, ""),
    (400.0, ""),
    (500.0, "500"),
    (600.0, ""),
    (700.0, ""),
    (800.0, ""),
    (900.0, ""),
    (1_000.0, "1k"),
    (2_000.0, "2k"),
    (3_000.0, ""),
    (4_000.0, ""),
    (5_000.0, "5k"),
    (6_000.0, ""),
    (7_000.0, ""),
    (8_000.0, ""),
    (9_000.0, ""),
    (10_000.0, "10k"),
    (20_000.0, "20k"),
];

/// The frequency the tilt turns about.
const PIVOT: f32 = 1_000.0;

/// A picture's axes: log frequency across, dB up.
#[derive(Clone, Copy)]
pub struct Axes<'a> {
    pub rect: Rect,
    pub scale: &'a Scale,
    /// The dB at the top, and how many down to the bottom.
    pub top: f32,
    pub range: f32,
    /// dB an octave added going up, so that music, which falls away with
    /// pitch, is drawn level.
    pub tilt: f32,
}

impl Axes<'_> {
    pub fn x(&self, column: f32) -> f32 {
        let columns = self.scale.columns() as f32;
        self.rect.min.x + (column + 0.5) / columns * self.rect.width()
    }

    /// The column under `x`, between 0 and the last.
    pub fn column(&self, x: f32) -> usize {
        let columns = self.scale.columns();
        let at = (x - self.rect.min.x) / self.rect.width().max(1.0) * columns as f32;
        (at.max(0.0) as usize).min(columns - 1)
    }

    fn y_of(&self, db: f32) -> f32 {
        let down = (self.top - db) / self.range;
        self.rect.min.y + down.clamp(0.0, 1.0) * self.rect.height()
    }

    /// Where `power` in `column` is drawn.
    pub fn y(&self, column: usize, power: f32) -> f32 {
        // Silence is at the bottom whatever the tilt, which comes in over the
        // first 20 dB above it.
        let db = spectrum::db(power);
        let over = ((db - spectrum::db(0.0)) / 20.0).min(1.0);
        self.y_of(db + self.lean(column) * over)
    }

    /// What the tilt adds in `column`.
    pub fn lean(&self, column: usize) -> f32 {
        match self.tilt == 0.0 {
            true => 0.0,
            false => self.tilt * (self.scale.hz(column as f32) / PIVOT).log2(),
        }
    }

    /// The dB at height `y` in `column`, with the tilt taken back out.
    pub fn db_at(&self, column: usize, y: f32) -> f32 {
        let down = (y - self.rect.min.y) / self.rect.height().max(1.0);
        self.top - down * self.range - self.lean(column)
    }

    /// The background and its lines.
    pub fn paint(&self, p: &Painter) {
        let r = self.rect;
        p.rect_filled(r, 0.0, theme::row());
        for (hz, name) in LINES {
            let x = self.x(self.scale.column(hz));
            let colour = match name.is_empty() {
                true => theme::grid(),
                false => theme::grid_bar(),
            };
            p.vline(x, r.y_range(), Stroke::new(1.0, colour.gamma_multiply(0.7)));
        }
        for db in self.levels() {
            p.hline(r.x_range(), self.y_of(db), Stroke::new(1.0, theme::grid()));
        }
    }

    /// What the lines are: frequencies along the bottom edge, dB down the
    /// left. Apart from the lines, because it goes over the curves, which
    /// would hide it, where the lines go under.
    pub fn paint_names(&self, p: &Painter) {
        let r = self.rect;
        for (hz, name) in LINES {
            if name.is_empty() {
                continue;
            }
            let align = match hz {
                h if h <= 20.0 => Align2::LEFT_BOTTOM,
                h if h >= 20_000.0 => Align2::RIGHT_BOTTOM,
                _ => Align2::CENTER_BOTTOM,
            };
            let x = self
                .x(self.scale.column(hz))
                .clamp(r.min.x + 2.0, r.max.x - 2.0);
            label(p, pos2(x, r.max.y - 1.0), align, name);
        }
        for db in self.levels() {
            let y = self.y_of(db);
            // Clear of the top edge and of the frequencies.
            if y > r.min.y + 6.0 && y < r.max.y - 20.0 {
                label(
                    p,
                    pos2(r.min.x + 3.0, y),
                    Align2::LEFT_CENTER,
                    &format!("{db:.0}"),
                );
            }
        }
    }

    /// The same frequencies up the left edge, for a picture with pitch going
    /// up it.
    pub fn paint_pitch_names(&self, p: &Painter) {
        let r = self.rect;
        for (hz, name) in LINES {
            if name.is_empty() || hz <= 20.0 || hz >= 20_000.0 {
                continue;
            }
            let up = (self.scale.column(hz) + 0.5) / self.scale.columns() as f32;
            label(
                p,
                pos2(r.min.x + 3.0, r.max.y - up * r.height()),
                Align2::LEFT_CENTER,
                name,
            );
        }
    }

    /// The column at height `y` of such a picture.
    pub fn row(&self, y: f32) -> usize {
        let columns = self.scale.columns();
        let up = (self.rect.max.y - y) / self.rect.height().max(1.0);
        ((up.max(0.0) * columns as f32) as usize).min(columns - 1)
    }

    /// The round levels in the picture.
    fn levels(&self) -> impl Iterator<Item = f32> + '_ {
        let step = match self.rect.height() / self.range * 12.0 < 24.0 {
            true => 24.0,
            false => 12.0,
        };
        let first = (self.top / step).floor() * step;
        (0..)
            .map(move |k| first - k as f32 * step)
            .take_while(|db| *db > self.top - self.range)
    }

    fn points(&self, power: &[f32]) -> Vec<Pos2> {
        let at = |(c, &x): (usize, &f32)| pos2(self.x(c as f32), self.y(c, x));
        power.iter().enumerate().map(at).collect()
    }

    pub fn line(&self, p: &Painter, power: &[f32], stroke: Stroke) {
        p.add(Shape::line(self.points(power), stroke));
    }

    /// The area under a curve.
    pub fn fill(&self, p: &Painter, power: &[f32], colour: Color32) {
        let mut mesh = Mesh::default();
        let floor = self.rect.max.y;
        let edge = self.points(power);
        ribbon(&mut mesh, edge.iter().map(|at| (at.x, at.y, floor)), colour);
        p.add(Shape::mesh(mesh));
    }

    /// `sum`'s curve with the area under it divided among `parts` in
    /// proportion to their power in each column, the first at the bottom. How
    /// thick a band is says how much of the sound there is that part's.
    pub fn shares(&self, p: &Painter, sum: &[f32], parts: &[(Color32, &[f32])]) {
        let columns = sum.len();
        let floor = self.rect.max.y;
        let mut whole = vec![0.0f32; columns];
        for (_, part) in parts {
            for (w, x) in whole.iter_mut().zip(*part) {
                *w += x;
            }
        }
        let height: Vec<f32> = (0..columns).map(|c| floor - self.y(c, sum[c])).collect();
        let mut under = vec![floor; columns];
        let mut mesh = Mesh::default();
        for (colour, part) in parts {
            let band = part.iter().enumerate().map(|(c, x)| {
                let share = x / whole[c].max(spectrum::FLOOR);
                let low = under[c];
                under[c] = low - height[c] * share;
                (self.x(c as f32), under[c], low)
            });
            ribbon(&mut mesh, band, *colour);
        }
        p.add(Shape::mesh(mesh));
    }
}

/// A small name on a patch of background, so it reads over whatever is there.
fn label(p: &Painter, at: Pos2, align: Align2, text: &str) {
    let galley = p.layout_no_wrap(text.into(), FontId::proportional(9.0), theme::text_dim());
    let rect = align.anchor_size(at, galley.size());
    p.rect_filled(
        rect.expand2(egui::vec2(2.0, 0.0)),
        2.0,
        theme::row().gamma_multiply(0.72),
    );
    p.galley(rect.min, galley, theme::text_dim());
}

/// A band between two edges, given as `(x, upper, lower)` from left to right.
pub fn ribbon(mesh: &mut Mesh, at: impl Iterator<Item = (f32, f32, f32)>, colour: Color32) {
    let mut first = true;
    for (x, hi, lo) in at {
        let k = mesh.vertices.len() as u32;
        for y in [hi, lo] {
            mesh.vertices.push(Vertex {
                pos: pos2(x, y),
                uv: WHITE_UV,
                color: colour,
            });
        }
        if !first {
            mesh.indices.extend([k - 2, k - 1, k, k - 1, k + 1, k]);
        }
        first = false;
    }
}

/// `power` averaged over about a sixth of an octave: what is told apart when
/// the question is who is where, and not which partial.
pub fn smooth(power: &[f32]) -> Vec<f32> {
    const REACH: usize = 2;
    let n = power.len();
    (0..n)
        .map(|c| {
            let near = &power[c.saturating_sub(REACH)..(c + REACH + 1).min(n)];
            near.iter().sum::<f32>() / near.len() as f32
        })
        .collect()
}

/// Which of `parts` is strongest in each column, or nobody where the sum is
/// as good as silent.
pub fn loudest(sum: &[f32], parts: &[&[f32]]) -> Vec<Option<usize>> {
    (0..sum.len())
        .map(|c| {
            let (k, x) = parts
                .iter()
                .enumerate()
                .map(|(k, part)| (k, part.get(c).copied().unwrap_or(0.0)))
                .max_by(|a, b| a.1.total_cmp(&b.1))?;
            (x > 1e-9).then_some(k)
        })
        .collect()
}

/// The strip that says so.
pub fn strip(p: &Painter, axes: &Axes<'_>, rect: Rect, who: &[Option<usize>], of: &[Color32]) {
    p.rect_filled(rect, 0.0, theme::void());
    let mut mesh = Mesh::default();
    let mut c = 0;
    while c < who.len() {
        let same = who[c..].iter().take_while(|w| **w == who[c]).count();
        if let Some(k) = who[c] {
            let x = |c: usize| axes.x(c as f32 - 0.5);
            let run = Rect::from_x_y_ranges(x(c)..=x(c + same), rect.y_range());
            mesh.add_colored_rect(run, of[k]);
        }
        c += same;
    }
    p.add(Shape::mesh(mesh));
}

/// What lies between two curves, in dB: how much `after` is over `before`
/// about each column, or nothing where there was too little to say.
///
/// Of the two [smoothed](smooth), so it is how much of the *sound* was kept.
/// Between two partials there is only the skirt of the window, and a plugin
/// that moves them a hair has a difference there of 30 dB that nobody hears.
pub fn difference(before: &[f32], after: &[f32]) -> Vec<Option<f32>> {
    let (before, after) = (smooth(before), smooth(after));
    // 80 dB under the loudest is the tail of a window, not a sound.
    let loudest = before.iter().copied().fold(0.0f32, f32::max);
    let floor = (loudest * 1e-8).max(1e-11);
    before
        .iter()
        .zip(&after)
        .map(|(b, a)| (*b > floor).then(|| spectrum::db(*a) - spectrum::db(*b)))
        .collect()
}

/// The background of a difference under a spectrum.
pub fn paint_under(p: &Painter, axes: &Axes<'_>, rect: Rect) {
    p.rect_filled(rect, 0.0, theme::row());
    for (hz, name) in LINES {
        if !name.is_empty() {
            let x = axes.x(axes.scale.column(hz));
            p.vline(x, rect.y_range(), Stroke::new(1.0, theme::grid()));
        }
    }
}

/// A difference, up and down from a line of no change in the middle of
/// `rect`, up to `span` dB either way. `x` is where each entry goes.
pub fn paint_difference(
    p: &Painter,
    rect: Rect,
    db: &[Option<f32>],
    x: impl Fn(usize) -> f32,
    span: f32,
    colour: Color32,
) {
    let y = |db: f32| rect.center().y - (db / span).clamp(-1.0, 1.0) * (rect.height() * 0.5 - 4.0);
    let small = FontId::proportional(9.0);
    for part in [-1.0, -0.5, 0.5, 1.0] {
        let at = y(part * span);
        p.hline(rect.x_range(), at, Stroke::new(1.0, theme::grid()));
        if part.abs() == 1.0 || rect.height() > 80.0 {
            let name = format!("{:+.0}", part * span);
            let align = match part == 1.0 {
                true => Align2::LEFT_TOP,
                false if part == -1.0 => Align2::LEFT_BOTTOM,
                false => Align2::LEFT_CENTER,
            };
            p.text(
                pos2(rect.min.x + 3.0, at),
                align,
                name,
                small.clone(),
                theme::text_dim(),
            );
        }
    }
    p.hline(rect.x_range(), y(0.0), Stroke::new(1.0, theme::grid_bar()));
    // Each stretch that says something, as a filled curve of its own.
    let mut mesh = Mesh::default();
    let mut c = 0;
    while c < db.len() {
        let run = db[c..].iter().take_while(|d| d.is_some()).count();
        if run > 1 {
            let at = |k: usize| (x(k), y(db[k].unwrap_or(0.0)));
            ribbon(
                &mut mesh,
                (c..c + run).map(|k| (at(k).0, at(k).1, y(0.0))),
                colour.gamma_multiply(0.28),
            );
            let line = (c..c + run).map(|k| pos2(at(k).0, at(k).1)).collect();
            p.add(Shape::line(line, Stroke::new(1.5, colour)));
        }
        c += run.max(1);
    }
    p.add(Shape::mesh(mesh));
}

/// The least of a few round ranges a difference fits in, going by all but its
/// most extreme columns. `last` is the one it was drawn in: a difference at
/// the edge of one must not have the picture jump between two.
pub fn reach(db: &[Option<f32>], last: f32) -> f32 {
    let mut most: Vec<f32> = db.iter().flatten().map(|d| d.abs()).collect();
    most.sort_unstable_by(f32::total_cmp);
    let most = most.get(most.len() * 49 / 50).copied().unwrap_or(0.0);
    let fits = |room: f32| [6.0, 12.0, 24.0].into_iter().find(|r| most <= r * room);
    match fits(1.0).unwrap_or(48.0) {
        less if less < last => fits(0.75).unwrap_or(48.0).min(last),
        more => more,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loudest_is_found_column_by_column_and_silence_is_nobodys() {
        let (a, b) = ([1.0, 0.1, 0.0], [0.5, 0.2, 0.0]);
        assert_eq!(
            loudest(&[1.5, 0.3, 0.0], &[&a, &b]),
            [Some(0), Some(1), None]
        );
    }

    #[test]
    fn a_difference_is_in_db_and_says_nothing_about_silence() {
        let sound = |low: f32, high: f32| -> Vec<f32> {
            (0..30)
                .map(|c| match c {
                    0..10 => low,
                    10..20 => high,
                    _ => 0.0,
                })
                .collect()
        };
        let d = difference(&sound(1.0, 0.1), &sound(0.1, 0.1));
        assert!((d[4].unwrap() + 10.0).abs() < 1e-3);
        assert!(d[15].unwrap().abs() < 1e-3);
        assert_eq!(d[25], None);
    }

    #[test]
    fn the_range_of_a_difference_does_not_flicker() {
        let at = |db: f32, last| reach(&[Some(db); 50], last);
        assert_eq!(at(5.0, 0.0), 6.0);
        assert_eq!(at(12.5, 12.0), 24.0, "up at once");
        assert_eq!(at(11.5, 24.0), 24.0, "not down while it is near the edge");
        assert_eq!(at(8.0, 24.0), 12.0);
        assert_eq!(at(-70.0, 6.0), 48.0);
    }

    #[test]
    fn shares_fill_the_sum_and_no_more() {
        let scale = Scale::new(4, 20.0, 20_000.0, 1024, 48_000.0);
        let axes = Axes {
            rect: Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(40.0, 100.0)),
            scale: &scale,
            top: 0.0,
            range: 100.0,
            tilt: 0.0,
        };
        // Out of phase with each other: the parts are louder than the sum.
        let sum = [1e-2; 4];
        let ctx = egui::Context::default();
        let mut seen = Vec::new();
        let _ = ctx.run_ui(Default::default(), |ui| {
            let part = [1e-1; 4];
            let both: [(Color32, &[f32]); 2] = [(Color32::RED, &part), (Color32::BLUE, &part)];
            axes.shares(ui.painter(), &sum, &both);
            ui.painter().for_each_shape(|s| {
                if let Shape::Mesh(m) = &s.shape {
                    seen = m.vertices.iter().map(|v| v.pos.y).collect();
                }
            });
        });
        let top = seen.iter().copied().fold(f32::MAX, f32::min);
        assert!(
            (top - 20.0).abs() < 0.1,
            "the top is the sum's −20 dB: {top}"
        );
        assert!(seen.iter().any(|y| (y - 60.0).abs() < 0.1), "split in half");
    }
}
