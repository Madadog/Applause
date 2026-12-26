//! **The last bars as slices.** The picture stands still and the playhead goes
//! over it: behind it is this time round, before it what was there the last
//! time. Every slice has the colour of what was done to it, over the sound as
//! it was, in grey.

use applause_session::effects::glitch::params::param as p;
use applause_session::effects::glitch::told;
use applause_session::effects::glitch::treat::Kind;
use egui::epaint::Mesh;
use egui::{
    pos2, vec2, Align2, Color32, FontId, Painter, Rect, Response, Sense, Shape, Stroke, Ui,
};

use super::super::desk::Desk;
use super::super::plot;
use super::super::signal::Live;
use crate::visualiser::plot::ribbon;
use crate::visualiser::tint;
use crate::{a11y, theme};

const HEIGHT: f32 = 132.0;
/// The band over a slice that says what was done to it.
const BAND: f32 = 14.0;
/// More readings than there can be in what is shown.
const READINGS: usize = 1_600;
/// Two bars are shown, unless that would be longer than this: then one. In
/// seconds.
const LONGEST: f64 = 7.0;

/// Which hue each treatment has: neighbours in the list, and the ones that are
/// alike, told apart.
const HUES: [usize; 16] = [0, 1, 0, 6, 18, 10, 2, 14, 5, 8, 4, 3, 7, 9, 13, 11];

pub fn colour(kind: Kind) -> Color32 {
    match kind {
        Kind::Nothing => theme::text_dim(),
        _ => tint(HUES[kind as usize]),
    }
}

/// The stretch of the song that is drawn, in quarter notes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    from: f64,
    long: f64,
    bar: f64,
}

impl Shown {
    /// The bars that go together with the one at `bar`.
    fn round(bar: f64, bar_long: f64, bars: i64) -> Self {
        let into = ((bar / bar_long).round() as i64).rem_euclid(bars);
        Self {
            from: bar - into as f64 * bar_long,
            long: bars as f64 * bar_long,
            bar: bar_long,
        }
    }

    /// How far across `beat` is, from 0 to 1, whichever time round it was.
    fn across(&self, beat: f64) -> f64 {
        ((beat - self.from) / self.long).rem_euclid(1.0)
    }
}

/// What one column of it has been told.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Column {
    went_in: f32,
    came_out: f32,
    kind: Kind,
    amount: f32,
    /// When its slice began, to tell one from the next.
    from: f32,
    flags: u32,
}

/// The newest there is for each of `n` columns.
fn columns(shown: &Shown, rows: &[&[f32]], n: usize) -> Vec<Option<Column>> {
    let mut out = vec![None; n];
    let mut newer: Option<f64> = None;
    let mut gone = 0.0;
    for r in rows.iter().rev() {
        let beat = f64::from(r[told::BEAT]);
        let column = Column {
            went_in: r[told::IN],
            came_out: r[told::OUT],
            kind: Kind::at(r[told::KIND] as usize),
            amount: r[told::AMOUNT],
            from: r[told::FROM],
            flags: r[told::FLAGS] as u32,
        };
        let at = |beat: f64| ((shown.across(beat) * n as f64) as usize).min(n - 1);
        let first = at(beat);
        // On to where the next one is, unless the song went somewhere else.
        let step = newer.map_or(0.0, |b| b - beat);
        let last = match (0.0..0.5).contains(&step) {
            true => at(beat + step * 0.999),
            false => first,
        };
        if step.abs() < 0.5 {
            gone += step.abs();
        }
        if gone > shown.long {
            break;
        }
        let many = (last + n - first) % n;
        for k in (0..=many.min(n / 4)).map(|k| (first + k) % n) {
            out[k].get_or_insert(column);
        }
        newer = Some(beat);
    }
    out
}

/// How high a level stands: by its decibels, so that a tail can be seen.
fn height(level: f32) -> f32 {
    const LEAST: f32 = -42.0;
    (1.0 - 20.0 * level.max(1e-6).log10() / LEAST).clamp(0.0, 1.0)
}

/// Draw it. What a click on a slice picked out: what was done to it.
pub fn show(desk: &Desk<'_, '_>, ui: &mut Ui, live: &Live) -> Option<Kind> {
    let size = vec2(ui.available_width(), HEIGHT);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    a11y::button(&resp, "The slices");
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);

    let last = live.told.last().filter(|r| r.len() == told::WIDTH);
    let tempo = match desk.is_on(p::CLOCK) {
        true => f64::from(desk.value(p::TEMPO)),
        false => desk.doc().tempo.bpm_at(0.0),
    };
    let shown = match last {
        Some(r) => {
            let long = f64::from(r[told::BAR_LONG]).max(0.25);
            let bars = if 2.0 * long * 60.0 / tempo > LONGEST {
                1
            } else {
                2
            };
            Shown::round(f64::from(r[told::BAR]), long, bars)
        }
        None => Shown::round(0.0, 4.0, 2),
    };
    let x = |part: f64| rect.min.x + part as f32 * rect.width();
    lines(&well, rect, &shown);
    let n = (rect.width() / 2.0) as usize;
    let all = match last {
        Some(_) if n > 0 => {
            let rows: Vec<&[f32]> = live.told.back(READINGS).collect();
            columns(&shown, &rows, n)
        }
        _ => Vec::new(),
    };
    let now = last.map(|r| shown.across(f64::from(r[told::BEAT])));
    slices(&well, rect, &all, now.unwrap_or(1.0));
    if let Some(now) = now {
        let line = Stroke::new(1.5, theme::playhead());
        well.vline(x(now), rect.y_range(), line);
    } else {
        let text = "Play something, and what is done to it is drawn here";
        let middle = Align2::CENTER_CENTER;
        let font = FontId::proportional(11.0);
        well.text(rect.center(), middle, text, font, theme::text_dim());
    }
    plot::rim(&well, rect);
    pick(&resp, rect, &all)
}

fn pick(resp: &Response, rect: Rect, all: &[Option<Column>]) -> Option<Kind> {
    let at = |at: egui::Pos2| {
        let part = (at.x - rect.min.x) / rect.width() * all.len() as f32;
        *all.get(part.max(0.0) as usize)?
    };
    let over = resp.hover_pos().and_then(at);
    if let Some(c) = over {
        let held = if c.flags & 1 != 0 { ", held" } else { "" };
        let text = match c.kind {
            Kind::Nothing => format!("Let by{held}"),
            kind => format!("{}, {:.0} %{held}", kind.name(), c.amount * 100.0),
        };
        resp.clone().on_hover_text(text);
    }
    over.filter(|_| resp.clicked()).map(|c| c.kind)
}

/// Bars and beats.
fn lines(p: &Painter, rect: Rect, shown: &Shown) {
    let beats = shown.long.round() as usize;
    for k in 1..beats.min(64) {
        let x = rect.min.x + rect.width() * (k as f64 / shown.long) as f32;
        let on_bar = (k as f64 / shown.bar).fract().abs() < 1e-6;
        let colour = match on_bar {
            true => theme::grid_bar(),
            false => theme::grid(),
        };
        p.vline(x, rect.y_range(), Stroke::new(1.0, colour));
    }
}

fn slices(p: &Painter, rect: Rect, all: &[Option<Column>], now: f64) {
    let wide = rect.width() / all.len().max(1) as f32;
    let x = |k: usize| rect.min.x + k as f32 * wide;
    let head = (now * all.len() as f64) as usize;
    let body = Rect::from_min_max(rect.min + vec2(0.0, BAND), rect.max);
    let (middle, half) = (body.center().y, body.height() * 0.5 - 4.0);
    let (mut backs, mut waves) = (Mesh::default(), Mesh::default());
    let mut names = Vec::new();
    let mut first = 0;
    while first < all.len() {
        let Some(c) = all[first] else {
            first += 1;
            continue;
        };
        // The playhead cuts what is under it in two: now, and the last time.
        let same = |k: usize| {
            let other = all[k].is_some_and(|o| (o.from, o.kind) == (c.from, c.kind));
            other && (k <= head) == (first <= head)
        };
        let end = (first + 1..all.len())
            .find(|k| !same(*k))
            .unwrap_or(all.len());
        let faint = if first <= head { 1.0 } else { 0.45 };
        let colour = colour(c.kind);
        let (a, b) = (x(first), x(end));
        let whole = Rect::from_min_max(pos2(a + 0.5, rect.min.y), pos2(b - 0.5, rect.max.y));
        if c.kind != Kind::Nothing {
            let band = Rect::from_min_max(whole.min, pos2(whole.max.x, body.min.y));
            backs.add_colored_rect(whole, colour.gamma_multiply(0.14 * faint));
            backs.add_colored_rect(band, colour.gamma_multiply(0.75 * faint));
            if b - a > 18.0 {
                names.push((band, c.kind, faint));
            }
        } else {
            let edge = Rect::from_min_max(whole.min, pos2(a + 1.5, body.min.y));
            backs.add_colored_rect(edge, theme::grid_bar().gamma_multiply(faint));
        }
        let wave = |level: fn(&Column) -> f32| {
            // On to the first of the next, so that there is no gap.
            (first..(end + 1).min(all.len())).filter_map(move |k| {
                let tall = height(level(&all[k]?)) * half;
                Some((x(k), middle - tall, middle + tall))
            })
        };
        let grey = theme::text_dim().gamma_multiply(0.25 * faint);
        ribbon(&mut waves, wave(|c| c.went_in), grey);
        let lit = match c.kind {
            Kind::Nothing => 0.5,
            _ => 0.8,
        };
        ribbon(
            &mut waves,
            wave(|c| c.came_out),
            colour.gamma_multiply(lit * faint),
        );
        first = end;
    }
    p.add(Shape::mesh(backs));
    p.add(Shape::mesh(waves));
    for (band, kind, faint) in names {
        let font = FontId::proportional(9.5);
        let ink = super::super::ink(colour(kind)).gamma_multiply(faint.max(0.7));
        let lay = |name: &str| p.layout_no_wrap(name.into(), font.clone(), ink);
        let fits = [kind.name(), kind.short()].map(lay);
        let fits = fits.into_iter().find(|g| g.size().x + 6.0 < band.width());
        if let Some(name) = fits {
            let at = band.left_center() + vec2(4.0, -0.5 * name.size().y);
            p.galley(at, name, ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(beat: f32, kind: Kind) -> Vec<f32> {
        let mut r = vec![0.0; told::WIDTH];
        (r[told::BEAT], r[told::KIND]) = (beat, f32::from(kind as u8));
        (r[told::FROM], r[told::OUT]) = (beat.floor(), 0.5);
        r
    }

    #[test]
    fn the_newest_time_round_is_over_the_one_before() {
        let shown = Shown::round(8.0, 4.0, 2);
        assert_eq!((shown.from, shown.long), (8.0, 8.0));
        // Once round with one thing, and half round again with another.
        let rows: Vec<Vec<f32>> = (0..120)
            .map(|k| {
                let beat = 0.1 * k as f32;
                row(
                    beat,
                    if beat < 8.0 {
                        Kind::Reverse
                    } else {
                        Kind::Gate
                    },
                )
            })
            .collect();
        let all = columns(&shown, &rows.iter().map(|r| &r[..]).collect::<Vec<_>>(), 80);
        let kinds: Vec<Kind> = all
            .iter()
            .map(|c| c.expect("it was all told").kind)
            .collect();
        assert!(kinds[1..39].iter().all(|k| *k == Kind::Gate));
        assert!(kinds[41..].iter().all(|k| *k == Kind::Reverse));
    }

    #[test]
    fn a_bar_is_drawn_where_it_belongs() {
        assert_eq!(Shown::round(12.0, 4.0, 2).from, 8.0);
        assert_eq!(Shown::round(9.0, 3.0, 2).from, 6.0);
        assert_eq!(Shown::round(9.0, 3.0, 1).from, 9.0);
    }
}
