//! **The synth's pictures**: the wave an oscillator makes, the filter over the
//! sound that comes out, the envelopes and the LFOs. Each is drawn with the
//! sound's own arithmetic, as it is set and, while a note sounds, as it is.

use applause_session::effects::lfo::Shape as Round;
use applause_session::synth::env::{self, Stage};
use applause_session::synth::filter::{low_cut_response, response, Kind, NO_CUT};
use applause_session::synth::matrix::{Dest, Source};
use applause_session::synth::{drawn, param as p, strewn, told};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, Painter, Pos2, Rect, Response, Sense,
    Stroke, Ui,
};

use super::super::controls::small;
use super::super::desk::{hz, Desk, Unit};
use super::super::plot::{self, Levels, Pitches};
use super::super::signal::{Heard, Live};
use super::super::{ink, spectra};
use super::cords::{self, Cords};
use super::{Osc, State, ENVS, OSCS};
use crate::clicks::Twice as _;
use crate::{a11y, intent, theme};

/// Two turns of a wave, as a line.
fn wave_line(rect: Rect, place: f32, width: f32) -> Vec<Pos2> {
    const TURNS: f32 = 2.0;
    let n = rect.width() as usize;
    let at = |k: usize| drawn(place, width, TURNS * k as f32 / n as f32);
    let heights: Vec<f32> = (0..=n).map(at).collect();
    // A thin pulse stands further from the middle than there is room for.
    let most = heights.iter().fold(1.0f32, |m, h| m.max(h.abs()));
    let up = (rect.height() * 0.5 - 4.0) / most;
    let each = heights.iter().enumerate();
    each.map(|(k, h)| pos2(rect.min.x + k as f32, rect.center().y - h * up))
        .collect()
}

/// An oscillator's wave, and the line of five under it that it is somewhere
/// along. Drag anywhere to go along the line; click a name to be there.
pub fn wave(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    osc: usize,
    now: Option<&[f32]>,
    cords: &Cords,
) {
    const NAMES: [(&str, f32); 5] = [
        ("sine", 0.0),
        ("tri", 1.0),
        ("saw", 2.0),
        ("square", 3.0),
        ("pulse", 4.0),
    ];
    const LINE: f32 = 15.0;
    let Osc {
        wave, morph, width, ..
    } = OSCS[osc];
    let place = p::place(desk.value(wave), desk.value(morph));
    let wide = desk.value(width);
    let ways = [
        (p::OSC_LEVEL_2, Dest::Level2),
        (p::CROSS, Dest::Cross),
        (p::RING, Dest::Ring),
        (p::FILTER_FM, Dest::FilterFm),
    ];
    let heard = osc == 0
        || cords.used(Source::Osc2)
        || (ways.iter()).any(|&(k, to)| desk.value(k) != 0.0 || cords.on(to).next().is_some());

    let id = desk.id(morph);
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    a11y::slider(&resp, format!("osc {} wave", osc + 1), place.into());
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    let picture = Rect::from_min_max(rect.min, rect.max - vec2(0.0, LINE));
    well.hline(picture.x_range(), picture.center().y, plot::rule());
    let colour = match heard {
        true => desk.accent,
        false => theme::text_dim().gamma_multiply(0.6),
    };
    let now = now.map(|r| (r[told::PLACE + osc], r[told::WIDTH + osc]));
    let now = now.filter(|(a, w)| (a - place).abs() > 0.01 || (w - wide).abs() > 0.005);
    let set = wave_line(picture, place, wide);
    match now.filter(|_| heard) {
        Some((place, wide)) => {
            let faint = Stroke::new(1.0, colour.gamma_multiply(0.4));
            plot::fine_line(&well, set, faint);
            let line = wave_line(picture, place, wide);
            plot::fine_line(&well, line, Stroke::new(1.8, colour));
        }
        None => plot::fine_line(&well, set, Stroke::new(1.8, colour)),
    }

    // The five names stand where their waves are, the first and the last at
    // the edges.
    let line = Rect::from_min_max(pos2(rect.min.x, picture.max.y), rect.max);
    let inset = 20.0;
    let x = |place: f32| line.min.x + inset + place / 4.0 * (line.width() - 2.0 * inset);
    let each = (line.width() - 2.0 * inset) / 4.0;
    for (name, at) in NAMES {
        let cell = Rect::from_center_size(pos2(x(at), line.center().y), vec2(each, LINE));
        let on = (place - at).abs() < 0.01;
        let resp = ui.interact(cell.intersect(line), id.with(name), Sense::click());
        a11y::toggle(&resp, format!("osc {}: {name}", osc + 1), on);
        named(&well, &resp, cell, name, on, colour);
        desk.menu(&resp, wave, Unit::Plain);
        if resp.clicked() {
            let (w, m) = p::wave_at(at);
            desk.set(&[(wave, w), (morph, m)]);
        }
    }
    let marker = |place: f32, tint: Color32| {
        let top = pos2(x(place), picture.max.y);
        well.circle_filled(top, 2.5, tint);
    };
    marker(place, colour);
    if let Some((place, _)) = now {
        marker(place, theme::text());
    }
    plot::rim(&well, rect);
    desk.menu(&resp, morph, Unit::Percent);

    if resp.twice() {
        let rest = (desk.info(wave).default, desk.info(morph).default);
        desk.set(&[(wave, rest.0), (morph, rest.1)]);
        intent::end_drag(ui, id);
    } else if resp.dragged() {
        let held = id.with("place");
        let was = match resp.drag_started() {
            true => place,
            false => ui.data(|d| d.get_temp(held)).unwrap_or(place),
        };
        let fine = ui.input(|i| i.modifiers.shift);
        let by = resp.drag_delta().x / (line.width() - 2.0 * inset) * 4.0;
        let to = (was + by * if fine { 0.15 } else { 1.0 }).clamp(0.0, 4.0);
        ui.data_mut(|d| d.insert_temp(held, to));
        let (w, m) = p::wave_at(to);
        desk.drag(ui, &resp, id, &[(wave, w), (morph, m)]);
    } else if resp.drag_stopped() {
        intent::end_drag(ui, id);
    }
    let to = [Dest::Wave, Dest::Wave2][osc];
    for (k, c) in cords.on(to).enumerate() {
        let y = picture.max.y - 4.0 - 3.0 * k as f32;
        let end = |by: f32| x((place + by).clamp(0.0, 4.0));
        let from = if c.from.both_ways() { -c.by } else { 0.0 };
        let (a, b) = (end(from), end(c.by));
        let line = Stroke::new(2.0, cords::colour(c.from));
        well.hline(a.min(b)..=a.max(b), y, line);
    }
    // What pushes it has no knob to be drawn round.
    let phase = [Dest::Phase, Dest::Phase2][osc];
    if cords.on(phase).next().is_some() {
        let name = Rect::from_min_size(
            pos2(picture.max.x - 38.0, picture.min.y + 2.0),
            vec2(32.0, 11.0),
        );
        small(
            &well,
            name.center(),
            Align2::CENTER_CENTER,
            "phase",
            theme::text_dim(),
        );
        cords::lines(ui, name, phase, cords);
    }
    let both = [(to, "wave"), (phase, "phase")];
    cords::places(desk, ui, rect, both, cords);
    resp.on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag it from one wave to the next");
}

/// Where the copies of a note are: across for left and right, up for the pitch.
pub fn copies(ui: &Ui, rect: Rect, copies: usize, detune: f32, spread: f32, colour: Color32) {
    let p = ui.painter();
    plot::sink(p, rect);
    p.hline(rect.x_range().shrink(2.0), rect.center().y, plot::rule());
    p.vline(rect.center().x, rect.y_range().shrink(2.0), plot::rule());
    for (c, along) in strewn(copies).into_iter().enumerate().take(copies) {
        let side = if c % 2 == 0 { along } else { -along };
        let at = rect.center()
            + vec2(
                side * spread * (rect.width() * 0.5 - 5.0),
                -along * (detune / 100.0).sqrt() * (rect.height() * 0.5 - 5.0),
            );
        p.circle_filled(at, 2.2, colour);
    }
    plot::rim(p, rect);
}

/// The filter: its curve over the sound that comes out, dragged by the ring.
pub fn filter(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    whole: Rect,
    live: &mut Live,
    state: &mut State,
    heard: &Heard,
) {
    const SPAN: f32 = 30.0;
    let kind = Kind::at(desk.value(p::FILTER));
    let (tuned, q) = (desk.value(p::CUTOFF), desk.value(p::RESONANCE));
    let resp = ui.interact(whole, desk.id_of("response"), Sense::hover());
    a11y::button(&resp, "The filter");
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    let rect = Rect::from_min_max(whole.min, whole.max - vec2(0.0, plot::GUTTER.y));
    let painter = ui.painter_at(rect);
    let across = Pitches { rect };
    let up = Levels {
        rect,
        top: SPAN,
        bottom: -SPAN * 1.6,
    };
    across.grid(&painter);
    across.names(&well);
    painter.hline(rect.x_range(), up.y(0.0), plot::rule());
    spectra::draw(&painter, live, &across, &state.top.levels(&across));

    let rate = heard.rate();
    let cut = desk.value(p::LOW_CUT);
    let level = |tuned: f32, q: f32, hz: f32| {
        let under = match cut > NO_CUT {
            true => low_cut_response(cut, rate, hz),
            false => 0.0,
        };
        response(kind, tuned, q, rate, hz) + under
    };
    let curve = |tuned: f32, q: f32| -> Vec<Pos2> {
        let xs = (0..=(rect.width() / 2.0) as usize).map(|k| rect.min.x + k as f32 * 2.0);
        xs.map(|x| pos2(x, up.y(level(tuned, q, across.hz(x)))))
            .collect()
    };
    let now = live.told.last().filter(|r| r[told::VOICES] > 0.0);
    let now = now.map(|r| (r[told::CUTOFF], r[told::Q]));
    let now = now.filter(|(c, r)| (c / tuned - 1.0).abs() > 0.01 || (r / q - 1.0).abs() > 0.01);
    let set = curve(tuned, q);
    match now {
        Some((c, r)) => {
            let faint = Stroke::new(1.0, desk.accent.gamma_multiply(0.45));
            plot::fine_line(&painter, set, faint);
            let line = curve(c, r);
            plot::area(
                &painter,
                &line,
                rect.max.y,
                desk.accent.gamma_multiply(0.09),
            );
            plot::fine_line(&painter, line, Stroke::new(2.0, desk.accent));
            let at = pos2(across.x(c), up.y(level(c, r, c)));
            painter.circle_filled(at, 3.0, theme::text());
        }
        None => {
            plot::area(&painter, &set, rect.max.y, desk.accent.gamma_multiply(0.09));
            plot::fine_line(&painter, set, Stroke::new(2.0, desk.accent));
        }
    }
    plot::rim(&well, whole);

    // The low cut is taken hold of where the line begins to go down for it.
    let foot = |hz: f32| {
        let at = up
            .y(level(tuned, q, hz))
            .clamp(rect.min.y + 6.0, rect.max.y - 6.0);
        pos2(across.x(hz).max(rect.min.x + 6.0), at)
    };
    let id = desk.id(p::LOW_CUT).with("node");
    let (resp, to) = desk.handle(ui, &painter, "low cut node", foot(cut), id);
    if let Some(to) = to {
        let info = desk.info(p::LOW_CUT);
        let hz = across.hz(to.x).clamp(info.min, info.max);
        desk.drag(ui, &resp, id, &[(p::LOW_CUT, hz)]);
    }
    if resp.twice() {
        desk.reset(ui, p::LOW_CUT);
        intent::end_drag(ui, id);
    }
    let bare = Cords::read(desk, None, None);
    let ring = Some((foot(cut), 9.0));
    cords::catch(desk, ui, &resp, ring, Dest::LowCut, &bare);
    resp.on_hover_text("What is under this is taken out");

    // The ring stands as high as the resonance is, whatever the curve does
    // there: a notch has nothing to hold on to.
    let sharp = |q: f32| 20.0 * q.log10();
    let at = pos2(
        across.x(tuned).clamp(rect.min.x + 6.0, rect.max.x - 6.0),
        up.y(sharp(q)).clamp(rect.min.y + 7.0, rect.max.y - 7.0),
    );
    let id = desk.id(p::CUTOFF).with("node");
    let (resp, to) = desk.handle(ui, &painter, "filter node", at, id);
    if let Some(to) = to {
        let (pitch, steep) = (desk.info(p::CUTOFF), desk.info(p::RESONANCE));
        let tuned = across.hz(to.x).clamp(pitch.min, pitch.max);
        // Along only, until it is clearly moved up or down.
        let mut values = vec![(p::CUTOFF, tuned)];
        if (to.y - at.y).abs() > 0.25 {
            let q = 10f32.powf(up.db(to.y) / 20.0);
            values.push((p::RESONANCE, q.clamp(steep.min, steep.max)));
        }
        desk.drag(ui, &resp, id, &values);
        let side = match at.x > rect.max.x - 90.0 {
            true => (Align2::RIGHT_CENTER, -11.0),
            false => (Align2::LEFT_CENTER, 11.0),
        };
        let said = hz(tuned);
        small(
            &painter,
            at + vec2(side.1, 0.0),
            side.0,
            &said,
            theme::text(),
        );
    }
    if resp.twice() {
        let rest = [p::CUTOFF, p::RESONANCE].map(|k| (k, desk.info(k).default));
        desk.set(&rest);
        intent::end_drag(ui, id);
    }
    cords::catch(
        desk,
        ui,
        &resp,
        Some((at, 9.0)),
        Dest::Cutoff,
        &Cords::read(desk, None, None),
    );
    resp.on_hover_text("Drag along for the cutoff, up for how sharp it is");
}

/// Where the corners of an envelope are in a picture. A stretch is as wide as
/// its knob is far round, so that a short one can be taken hold of.
#[derive(Clone, Copy)]
struct Corners {
    rect: Rect,
    /// Where the attack, the decay and the release end. It is let go of where
    /// the decay ends: how long it is held is not a thing it knows.
    x: [f32; 3],
    sustain: f32,
    curve: f32,
}

/// The share of the picture each stretch can have: attack, decay and release.
const SHARES: [f32; 3] = [0.31, 0.31, 0.38];
/// And the least of that it has. The release's keeps its corner clear of the
/// one before it.
const LEAST: [f32; 3] = [0.04, 0.04, 0.15];

impl Corners {
    fn read(desk: &Desk<'_, '_>, rect: Rect, which: usize) -> Self {
        let [a, d, s, r, c] = ENVS[which];
        let rect = Rect::from_min_max(rect.min + vec2(6.0, 8.0), rect.max - vec2(8.0, 8.0));
        let mut x = rect.min.x;
        let mut along = |k: usize, id: u32| {
            let part = desk.info(id).travel(desk.value(id));
            x += SHARES[k] * (LEAST[k] + (1.0 - LEAST[k]) * part) * rect.width();
            x
        };
        Self {
            rect,
            x: [along(0, a), along(1, d), along(2, r)],
            sustain: desk.value(s),
            curve: desk.value(c),
        }
    }

    fn y(&self, level: f32) -> f32 {
        self.rect.max.y - level * self.rect.height()
    }

    fn line(&self) -> Vec<Pos2> {
        let mut out = Vec::with_capacity(64);
        let [a, d, r] = self.x;
        let mut go = |from: (f32, f32), to: (f32, f32)| {
            const STEPS: usize = 16;
            for k in 0..=STEPS {
                let t = k as f32 / STEPS as f32;
                let level = from.1 + (to.1 - from.1) * env::bend(t, self.curve);
                out.push(pos2(from.0 + t * (to.0 - from.0), self.y(level)));
            }
        };
        go((self.rect.min.x, 0.0), (a, 1.0));
        go((a, 1.0), (d, self.sustain));
        go((d, self.sustain), (r, 0.0));
        out
    }

    /// Where a note is on it.
    fn at(&self, stage: f32, t: f32, level: f32) -> Option<Pos2> {
        let between = |a: f32, b: f32| a + (b - a) * t.clamp(0.0, 1.0);
        let [a, d, r] = self.x;
        let x = match stage {
            x if x == Stage::Attack as u8 as f32 => between(self.rect.min.x, a),
            x if x == Stage::Decay as u8 as f32 => between(a, d),
            x if x == Stage::Sustain as u8 as f32 => d,
            x if x == Stage::Release as u8 as f32 => between(d, r),
            _ => return None,
        };
        Some(pos2(x, self.y(level.clamp(0.0, 1.0))))
    }
}

/// The three envelopes, the one that is picked to be dragged by its corners.
pub fn envelopes(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    picked: usize,
    now: Option<&[f32]>,
) {
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    let each = [0, 1, 2].map(|n| Corners::read(desk, rect, n));
    for part in [0.0, 0.5, 1.0] {
        well.hline(rect.x_range(), each[0].y(part), plot::rule());
    }
    for (n, c) in each.iter().enumerate() {
        if n != picked {
            let faint = theme::text_dim().gamma_multiply(0.4);
            plot::fine_line(&well, c.line(), Stroke::new(1.0, faint));
        }
    }
    let c = each[picked];
    let line = c.line();
    plot::area(&well, &line, c.rect.max.y, desk.accent.gamma_multiply(0.12));
    plot::fine_line(&well, line, Stroke::new(2.0, desk.accent));
    for (n, c) in each.iter().enumerate() {
        let told = now.map(|r| &r[told::ENV + 3 * n..][..3]);
        if let Some(at) = told.and_then(|r| c.at(r[0], r[1], r[2])) {
            let (size, tint) = match n == picked {
                true => (3.5, theme::text()),
                false => (2.0, theme::text_dim()),
            };
            well.circle_filled(at, size, tint);
        }
    }
    plot::rim(&well, rect);

    let [a, d, s, r, _] = ENVS[picked];
    let name = |what: &str| format!("{} {what}", ["amp", "filter", "env 3"][picked]);
    // What a knob is at when its corner is at `x`, the stretch having begun at
    // `from`.
    let infos = [a, d, r].map(|id| desk.info(id));
    let time = |k: usize, from: f32, x: f32| {
        let part = (x - from) / (SHARES[k] * c.rect.width());
        infos[k].at(((part - LEAST[k]) / (1.0 - LEAST[k])).clamp(0.0, 1.0))
    };
    let level = |y: f32| ((c.rect.max.y - y) / c.rect.height()).clamp(0.0, 1.0);
    let corners = [
        (name("peak"), pos2(c.x[0], c.y(1.0)), a),
        (name("sustain corner"), pos2(c.x[1], c.y(c.sustain)), d),
        (name("end"), pos2(c.x[2], c.y(0.0)), r),
    ];
    for (k, (name, at, param)) in corners.into_iter().enumerate() {
        let id = desk.id(param).with("corner");
        let mut values = Vec::new();
        let (resp, to) = desk.handle(ui, &well, &name, at, id);
        if let Some(to) = to {
            values = match k {
                0 => vec![(a, time(0, c.rect.min.x, to.x))],
                1 => vec![(d, time(1, c.x[0], to.x)), (s, level(to.y))],
                _ => vec![(r, time(2, c.x[1], to.x))],
            };
        }
        if !values.is_empty() {
            desk.drag(ui, &resp, id, &values);
        }
        if resp.twice() {
            desk.reset(ui, param);
            intent::end_drag(ui, id);
        }
    }
}

/// One of the names along the foot of a picture, lit in `colour` if it is `on`.
fn named(p: &Painter, resp: &Response, cell: Rect, name: &str, on: bool, colour: Color32) {
    if on {
        let lit = Rect::from_center_size(cell.center(), vec2(38.0, 12.0));
        p.rect_filled(lit, CornerRadius::same(3), colour);
    }
    let text = match (on, resp.hovered()) {
        (true, _) => ink(colour),
        (_, true) => theme::text(),
        _ => theme::text_dim(),
    };
    small(p, cell.center(), Align2::CENTER_CENTER, name, text);
}

/// An LFO's shape, with the names of the others under it, and how high it is
/// now at the right.
pub fn lfo(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, shape: u32, now: Option<f32>) {
    let round = Round::at(desk.value(shape));
    let info = desk.info(shape);
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    let inner = Rect::from_min_max(rect.min + vec2(3.0, 5.0), rect.max - vec2(12.0, 16.0));
    let y = |v: f32| inner.center().y - v * inner.height() * 0.5;
    well.hline(inner.x_range(), y(0.0), plot::rule());
    // By chance there is nothing to see in one turn.
    let turns = if round == Round::Chance { 14.0 } else { 3.0 };
    let n = inner.width() as usize;
    let line = (0..=n).map(|k| {
        let t = turns * k as f64 / n as f64;
        pos2(inner.min.x + k as f32, y(round.after(t)))
    });
    plot::fine_line(&well, line.collect(), Stroke::new(1.5, desk.accent));
    let gauge = rect.max.x - 6.0;
    well.vline(gauge, inner.y_range(), plot::rule());
    if let Some(v) = now {
        well.circle_filled(pos2(gauge, y(v.clamp(-1.0, 1.0))), 2.8, theme::text());
    }
    let foot = Rect::from_min_max(pos2(rect.min.x, inner.max.y), rect.max);
    let each = foot.width() / info.choices.len() as f32;
    for (k, (v, name)) in info.choices.iter().enumerate() {
        let left = pos2(foot.min.x + k as f32 * each, foot.min.y);
        let cell = Rect::from_min_size(left, vec2(each, foot.height()));
        let resp = ui.interact(cell, desk.id(shape).with(k), Sense::click());
        let on = round as u8 as f32 == *v;
        a11y::toggle(&resp, format!("{}: {name}", info.name), on);
        named(&well, &resp, cell, &name.to_lowercase(), on, desk.accent);
        desk.menu(&resp, shape, Unit::Plain);
        if resp.clicked() {
            desk.set(&[(shape, *v)]);
        }
        resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    plot::rim(&well, rect);
}

/// The last moment of what came out, standing still if it can.
pub fn scope(painter: &Painter, rect: Rect, live: &Live, state: &mut State, heard: &Heard) {
    plot::sink(painter, rect);
    painter.hline(rect.x_range(), rect.center().y, plot::rule());
    let seconds = 0.016;
    let n = (seconds * heard.rate()) as usize;
    let trail = live.after.and_then(|at| heard.get(at));
    if let Some(trail) = trail.filter(|t| t.there()) {
        trail.window(trail.end(), 2 * n, &mut state.l, &mut state.r);
        let mono = |k: usize| (state.l[k] + state.r[k]) * 0.5;
        // From where it crosses the middle going up into the highest there is:
        // the same place every time round for a note that stands still.
        let mut best = (0, f32::MIN);
        let mut from = 0;
        for k in 1..n {
            if mono(k - 1) <= 0.0 && mono(k) > 0.0 {
                from = k;
            }
            if from > 0 && mono(k) > best.1 * 1.02 {
                best = (from, mono(k));
            }
        }
        let most = (0..2 * n).fold(0.0f32, |m, k| m.max(mono(k).abs()));
        if most > 1e-4 {
            // As tall as there is room for, so that a quiet note is seen too.
            let up = (rect.height() * 0.5 - 4.0) / most.max(0.05);
            let wide = rect.width() - 4.0;
            let line = (0..wide as usize * 2).map(|k| {
                let x = k as f32 * 0.5;
                let at = best.0 + (x / wide * (n - 1) as f32) as usize;
                pos2(rect.min.x + 2.0 + x, rect.center().y - mono(at) * up)
            });
            let tint = theme::text_dim();
            plot::fine_line(painter, line.collect(), Stroke::new(1.2, tint));
        }
    }
    plot::rim(painter, rect);
}
