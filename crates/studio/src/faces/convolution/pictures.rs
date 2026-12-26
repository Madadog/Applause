//! **The two pictures**: a click dying away, and how long each pitch of it
//! lasts.
//!
//! They are of the response that is played, which the reverb works out on a
//! thread of its own ([`Shown`]), so what is seen is what is heard. The lines
//! that are dragged are where the knobs are, and so are there at once.

use std::sync::Arc;

use applause_session::effects::convolution::params::{param as p, wait, Bands, ALL_OF_IT};
use applause_session::effects::convolution::shape::{between, row_hz, Picture, ROWS};
use applause_session::effects::convolution::Shown;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, Align2, Color32, Pos2, Rect, Sense, Stroke, Ui};

use super::super::controls::small;
use super::super::desk::Desk;
use super::super::plot::{self, Levels, Pitches};
use super::super::signal::Live;
use super::{corner, empty};
use crate::a11y;
use crate::clicks::Twice as _;
use crate::theme;

/// The quietest there is in the picture, in dB under the loudest.
const BOTTOM: f32 = -72.0;

/// How many seconds the picture is wide: one of a few, so that it does not
/// stretch under a hand.
const SPANS: [f32; 13] = [
    0.03, 0.06, 0.12, 0.25, 0.5, 1.0, 1.5, 2.0, 3.0, 5.0, 8.0, 12.0, 21.0,
];

#[derive(Default)]
pub struct State {
    span: f32,
    held: bool,
    /// How much was left out of the beginning when somebody took hold of it.
    start: f32,
    heat: Option<Heat>,
}

/// The colours, kept until something about them is another.
struct Heat {
    of: Key,
    mesh: Arc<Mesh>,
}

struct Key {
    /// Held, so that no other can come to be where it is.
    picture: Arc<Picture>,
    rect: Rect,
    left: f32,
    second: f32,
    colours: [Color32; 3],
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        let numbers = |k: &Self| (k.rect, k.left, k.second, k.colours);
        Arc::ptr_eq(&self.picture, &other.picture) && numbers(self) == numbers(other)
    }
}

/// One thing to take hold of: what it is called, what it is for, where it is,
/// and the parameter it goes back to where it rests with.
struct Grip<'a> {
    name: &'a str,
    what: &'a str,
    at: Pos2,
    param: u32,
}

impl Grip<'_> {
    /// Draw it, and set what `to` says of where it has been dragged to. Whether
    /// it is held.
    fn show(
        self,
        desk: &mut Desk<'_, '_>,
        ui: &Ui,
        p: &egui::Painter,
        to: impl FnOnce(Pos2) -> Vec<(u32, f32)>,
    ) -> egui::Response {
        let id = desk.id(self.param).with(self.name);
        let edge = p.clip_rect().shrink(7.0);
        let at = match edge.is_positive() {
            true => edge.clamp(self.at),
            false => self.at,
        };
        let (resp, dragged) = desk.handle(ui, p, self.name, at, id);
        if let Some(dragged) = dragged {
            let values: Vec<(u32, f32)> = to(dragged)
                .into_iter()
                .map(|(id, v)| (id, v.clamp(desk.info(id).min, desk.info(id).max)))
                .collect();
            desk.drag(ui, &resp, id, &values);
        }
        if resp.twice() {
            desk.reset(ui, self.param);
        }
        resp.on_hover_text(self.what)
    }
}

/// A click dying away.
pub fn fading(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut State,
    shown: Option<&Shown>,
    whole: Rect,
) {
    let resp = ui.interact(whole, desk.id_of("response"), Sense::hover());
    a11y::button(&resp, "The response");
    let rect = Rect::from_min_max(whole.min, whole.max - plot::GUTTER);
    let Some(shown) = shown.filter(|_| rect.is_positive()) else {
        return empty(ui, whole);
    };
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    let p = ui.painter_at(rect);

    // How long a note is, it says itself: it knows the tempo where it is.
    let told = live.told.last().map(|r| r[4]);
    let pre = match told.filter(|_| desk.is_on(p::SYNC)) {
        Some(seconds) => seconds,
        None => wait(|id| desk.value(id), desk.doc().tempo.bpm_at(0.0)),
    };
    let power = middle(&shown.picture);
    let loudest = power.iter().fold(0.0f32, |m, x| m.max(*x));
    let db = |power: f32| 10.0 * (power / loudest.max(1e-30)).max(1e-12).log10();
    let step = shown.picture.step;
    let heard = power.iter().rposition(|x| db(*x) > BOTTOM + 8.0);
    let heard = heard.map_or(0.0, |k| (k + 1) as f32 * step);
    if !state.held || state.span == 0.0 {
        let want = pre + heard.min(shown.seconds);
        let fits = SPANS.into_iter().find(|s| *s >= want);
        state.span = fits.unwrap_or(SPANS[SPANS.len() - 1]);
    }
    let span = state.span;
    let left = rect.min.x + 14.0;
    let second = (rect.max.x - left).max(1.0) / span;
    let x = |t: f32| left + t * second;
    let time = |at: f32| (at - left) / second;
    let accent = desk.accent;

    // What is in it, by pitch.
    let of = Key {
        picture: Arc::clone(&shown.picture),
        rect,
        left: x(pre),
        second,
        colours: [super::super::well(), accent, theme::text()],
    };
    if state.heat.as_ref().is_none_or(|h| h.of != of) {
        let mesh = Arc::new(colours(&of));
        state.heat = Some(Heat { of, mesh });
    }
    if let Some(heat) = &state.heat {
        p.add(egui::Shape::Mesh(Arc::clone(&heat.mesh)));
    }
    seconds(&p, &well, rect, span, &x);
    for (hz, name) in [(100.0, "100"), (1_000.0, "1k"), (10_000.0, "10k")] {
        let y = row_y(rect, hz);
        p.hline(rect.x_range(), y, plot::rule());
        let at = pos2(rect.max.x + 4.0, y);
        small(&well, at, Align2::LEFT_CENTER, name, theme::text_dim());
    }
    let dim = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.6));
    p.vline(left, rect.y_range(), dim);

    // How loud the middle of it is.
    let up = Levels {
        rect,
        top: 6.0,
        bottom: BOTTOM,
    };
    let within = |k: usize| k as f32 * step <= span - pre + step;
    let line: Vec<Pos2> = (0..power.len())
        .take_while(|k| within(*k))
        .map(|k| pos2(x(pre + k as f32 * step), up.y(db(power[k]))))
        .collect();
    let line = if line.len() > 1 { line } else { Vec::new() };
    if !line.is_empty() {
        let shadow = Stroke::new(3.5, super::super::well().gamma_multiply(0.6));
        plot::line(&p, line.clone(), shadow);
        plot::line(&p, line, Stroke::new(1.5, theme::text()));
    }

    // And how long that would take to be gone, as the knobs are now.
    let bands = Bands::read(|id| desk.value(id));
    let was = between(&shown.was, 1_000.0);
    let lasts = was * bands.at(1_000.0);
    let backwards = desk.is_on(p::REVERSE);
    let along = |t: f32| match backwards {
        true => shown.seconds - t,
        false => t,
    };
    let falls = 60.0 / lasts.max(1e-3);
    let to = -BOTTOM / falls;
    let ends = [
        pos2(x(pre + along(0.0)), up.y(0.0)),
        pos2(x(pre + along(to)), up.y(BOTTOM)),
    ];
    p.line_segment(ends, Stroke::new(1.5, accent));

    now(live, &p, &up, |down| x(pre + along(-down / falls)));

    let mut held = false;
    let grip = Grip {
        name: "decay handle",
        what: "Drag along: how long it lasts",
        at: pos2(x(pre + along(24.0 / falls)), up.y(-24.0)),
        param: p::DECAY,
    };
    let resp = grip.show(desk, ui, &p, |to| {
        let t = along(time(to.x) - pre).max(1e-3);
        vec![(
            p::DECAY,
            t / 24.0 * 60.0 / was * bands.decay / bands.at(1_000.0),
        )]
    });
    held |= resp.dragged();

    let cut = desk.value(p::LENGTH);
    let end = cut.min(shown.seconds);
    let grip = Grip {
        name: "length handle",
        what: "Drag along: where it is cut off",
        at: pos2(x(pre + end), rect.max.y - 9.0),
        param: p::LENGTH,
    };
    // Dragged past the end of all there is, it is not cut off any more.
    let uncut = cut > shown.seconds * 1.02;
    let resp = grip.show(desk, ui, &p, |to| {
        let t = time(to.x) - pre;
        let all = uncut && t >= shown.seconds;
        vec![(p::LENGTH, if all { ALL_OF_IT } else { t })]
    });
    held |= resp.dragged();

    let start = desk.value(p::START);
    let grip = Grip {
        name: "start handle",
        what: "Drag along: how much of the beginning is left out",
        at: pos2(x(pre), rect.max.y - 9.0),
        param: p::START,
    };
    let from = state.start;
    let resp = grip.show(desk, ui, &p, |to| {
        vec![(p::START, from + 1_000.0 * (time(to.x) - pre))]
    });
    if !resp.dragged() {
        state.start = start;
    }
    held |= resp.dragged();

    if !desk.is_on(p::SYNC) {
        let grip = Grip {
            name: "pre-delay handle",
            what: "Drag along: how long before it begins",
            at: pos2(x(pre), up.y(0.0)),
            param: p::PRE_DELAY,
        };
        let resp = grip.show(desk, ui, &p, |to| {
            vec![(p::PRE_DELAY, 1_000.0 * time(to.x))]
        });
        held |= resp.dragged();
    }
    state.held = held;
    let kind = match shown.crosses {
        true => "each side heard on both",
        false => "each side on its own",
    };
    corner(&p, rect, kind);
    plot::rim(&well, whole);
}

/// How loud a response is about 1 kHz from column to column, which is what its
/// decay is said of. A little smoothed, being noise.
fn middle(picture: &Picture) -> Vec<f32> {
    let rows = (0..ROWS).filter(|r| (400.0..2_600.0).contains(&row_hz(*r as f32)));
    let rows: Vec<usize> = rows.collect();
    let of = |k: usize| rows.iter().map(|r| picture.columns[k][*r]).sum::<f32>();
    let last = picture.columns.len().saturating_sub(1);
    let smooth = |k: usize| 0.25 * (of(k.saturating_sub(1)) + of((k + 1).min(last))) + 0.5 * of(k);
    (0..picture.columns.len()).map(smooth).collect()
}

/// Where a pitch is in the first picture.
fn row_y(rect: Rect, hz: f32) -> f32 {
    let (low, high) = (row_hz(0.0), row_hz((ROWS - 1) as f32));
    let up = (hz / low).ln() / (high / low).ln();
    rect.max.y - up * rect.height()
}

/// The response in colours: a point for every band of every column, and what is
/// between them between those.
fn colours(of: &Key) -> Mesh {
    let columns = &of.picture.columns;
    let most = columns.iter().flatten().fold(0.0f32, |m, x| m.max(*x));
    let mut mesh = Mesh::default();
    if most <= 0.0 {
        return mesh;
    }
    let shades = shades(of.colours);
    let wide = of.second * of.picture.step;
    let fits = ((of.rect.max.x - of.left) / wide.max(1e-3)).max(0.0) as usize + 2;
    // One before the first, so that it does not begin half way up.
    let shown = columns.iter().take(fits).enumerate();
    for (k, column) in shown {
        let x = of.left + k as f32 * wide;
        for (r, power) in column.iter().enumerate() {
            let db = 10.0 * (power / most).max(1e-12).log10();
            let level = (1.0 - db / (BOTTOM + 6.0)).clamp(0.0, 1.0);
            let y = row_y(of.rect, row_hz(r as f32));
            mesh.vertices.push(Vertex {
                pos: pos2(x, y),
                uv: WHITE_UV,
                color: shades[(level * 255.0) as usize],
            });
        }
    }
    let count = mesh.vertices.len() / ROWS;
    for k in 1..count as u32 {
        for r in 1..ROWS as u32 {
            let (a, b) = ((k - 1) * ROWS as u32 + r, k * ROWS as u32 + r);
            mesh.add_triangle(a - 1, a, b);
            mesh.add_triangle(a - 1, b, b - 1);
        }
    }
    mesh
}

/// From nothing, through the colour of the controls, to nearly that of text.
fn shades([none, middle, full]: [Color32; 3]) -> Vec<Color32> {
    let shade = |k: usize| {
        let t = k as f32 / 255.0;
        match t < 0.75 {
            true => none.lerp_to_gamma(middle, 0.75 * (t / 0.75).powf(1.4)),
            false => middle
                .lerp_to_gamma(full, (t - 0.75) * 1.6)
                .lerp_to_gamma(none, 0.25),
        }
    };
    (0..256).map(shade).collect()
}

/// Where what is heard now is on its way down.
fn now(live: &mut Live, p: &egui::Painter, up: &Levels, x: impl Fn(f32) -> f32) {
    /// How long something stays the loudest there has been, in readings.
    const LATELY: usize = 900;
    live.settles = 90;
    let level = |r: &[f32]| r[1].max(r[2]);
    let most = live.told.back(LATELY).fold(0.0f32, |m, r| m.max(level(r)));
    let Some(level) = live.told.last().map(level).filter(|_| most > 1e-4) else {
        return;
    };
    let down = 20.0 * (level / most).max(1e-6).log10();
    if down <= BOTTOM {
        return;
    }
    let at = pos2(x(down), up.y(down));
    p.circle_filled(at, 8.0, theme::text().gamma_multiply(0.25));
    p.circle_filled(at, 3.5, theme::text());
}

/// Seconds along the bottom.
fn seconds(
    p: &egui::Painter,
    well: &egui::Painter,
    rect: Rect,
    span: f32,
    x: &impl Fn(f32) -> f32,
) {
    let steps = [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0];
    let step = steps.into_iter().find(|s| span / s <= 7.0).unwrap_or(5.0);
    let y = rect.max.y + 1.0;
    let dim = theme::text_dim();
    small(well, pos2(x(0.0), y), Align2::CENTER_TOP, "0", dim);
    for k in 1..=(span / step + 0.01) as usize {
        let at = k as f32 * step;
        p.vline(x(at), rect.y_range(), plot::rule());
        let name = match step < 0.5 && at < 0.995 {
            true => format!("{:.0} ms", at * 1_000.0),
            false => format!("{} s", (at * 10.0).round() / 10.0),
        };
        small(well, pos2(x(at), y), Align2::CENTER_TOP, &name, dim);
    }
}

/// How long each pitch lasts, and what is cut off below and above.
pub fn lasting(desk: &mut Desk<'_, '_>, ui: &mut Ui, shown: Option<&Shown>, whole: Rect) {
    let resp = ui.interact(whole, desk.id_of("lasting"), Sense::hover());
    a11y::button(&resp, "How long each pitch lasts");
    let rect = Rect::from_min_max(whole.min, whole.max - plot::GUTTER);
    let Some(shown) = shown.filter(|_| rect.is_positive()) else {
        return empty(ui, whole);
    };
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    let p = ui.painter_at(rect);
    let across = Pitches { rect };
    across.grid(&p);
    let dim = theme::text_dim();
    for (hz, name) in [(100.0, "100"), (1_000.0, "1k"), (10_000.0, "10k")] {
        let at = pos2(across.x(hz), rect.max.y + 1.0);
        small(&well, at, Align2::CENTER_TOP, name, dim);
    }

    // A second is as far from a tenth as ten are from one.
    let (least, most) = (0.03f32, 20.0f32);
    let y = |t: f32| {
        let up = (t.max(1e-3) / least).ln() / (most / least).ln();
        rect.max.y - up * rect.height()
    };
    let lasts = |at: f32| least * (most / least).powf((rect.max.y - at) / rect.height());
    for (t, name) in [(0.1, "0.1 s"), (1.0, "1 s"), (10.0, "10 s")] {
        p.hline(rect.x_range(), y(t), plot::rule());
        let at = pos2(rect.max.x + 3.0, y(t));
        small(&well, at, Align2::LEFT_CENTER, name, dim);
    }

    let bands = Bands::read(|id| desk.value(id));
    let accent = desk.accent;
    let line = |of: &dyn Fn(f32) -> f32| -> Vec<Pos2> {
        let at = |k: usize| {
            let x = rect.min.x + rect.width() * k as f32 / 60.0;
            pos2(x, y(of(across.hz(x))))
        };
        (0..=60).map(at).collect()
    };
    let was = |hz: f32| between(&shown.was, hz);
    let is = |hz: f32| was(hz) * bands.at(hz);
    if !bands.is_flat() {
        let grey = Stroke::new(1.0, dim.gamma_multiply(0.7));
        plot::line(&p, line(&was), grey);
    }
    let now = line(&is);
    plot::area(&p, &now, rect.max.y, accent.gamma_multiply(0.18));
    plot::line(&p, now, Stroke::new(2.0, accent));

    // What is cut off is behind a shade.
    let cuts = [desk.value(p::LOW_CUT), desk.value(p::HIGH_CUT)];
    let [low, high] = cuts.map(|hz| across.x(hz));
    let shade = super::super::well().gamma_multiply(0.75);
    let edge = Stroke::new(1.0, dim);
    for (from, to, at) in [(rect.min.x, low, low), (high, rect.max.x, high)] {
        if to - from > 0.5 {
            let gone = Rect::from_x_y_ranges(from..=to, rect.y_range());
            p.rect_filled(gone, 0.0, shade);
            p.vline(at, rect.y_range(), edge);
        }
    }

    let top = rect.min.y + 9.0;
    for (name, what, param, at) in [
        (
            "low cut handle",
            "Drag along: what is cut off below",
            p::LOW_CUT,
            low,
        ),
        (
            "high cut handle",
            "Drag along: what is cut off above",
            p::HIGH_CUT,
            high,
        ),
    ] {
        let grip = Grip {
            name,
            what,
            at: pos2(at, top),
            param,
        };
        grip.show(desk, ui, &p, |to| vec![(param, across.hz(to.x))]);
    }
    // Where each of them says how far, it is half of the way there.
    let half = |hz: f32, times: f32, now: f32| {
        let rest = was(hz) * bands.at(hz) / now.sqrt();
        (times / rest).powi(2)
    };
    let grip = Grip {
        name: "low handle",
        what: "Drag up: the bottom lasts longer. Drag along: what the bottom is",
        at: pos2(across.x(bands.low_at), y(is(bands.low_at))),
        param: p::LOW,
    };
    grip.show(desk, ui, &p, |to| {
        let low = half(bands.low_at, lasts(to.y), bands.low);
        vec![(p::LOW, low), (p::LOW_AT, across.hz(to.x))]
    });
    let grip = Grip {
        name: "high handle",
        what: "Drag up: the top lasts longer. Drag along: what the top is",
        at: pos2(across.x(bands.high_at), y(is(bands.high_at))),
        param: p::HIGH,
    };
    grip.show(desk, ui, &p, |to| {
        let high = half(bands.high_at, lasts(to.y), bands.high);
        vec![(p::HIGH, high), (p::HIGH_AT, across.hz(to.x))]
    });
    let at = pos2(rect.min.x + 6.0, rect.max.y - 4.0);
    small(
        &p,
        at,
        Align2::LEFT_BOTTOM,
        "how long each pitch lasts",
        dim,
    );
    plot::rim(&well, whole);
}
