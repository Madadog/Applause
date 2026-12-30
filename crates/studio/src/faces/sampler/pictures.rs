//! **The filter and an envelope**, to be dragged: the ring for the cutoff and
//! the resonance, the corners for the times and the level.

use applause_session::sampler::filter::Kind;
use applause_session::sampler::params::param as p;
use applause_session::sampler::synth::watch as told;
use egui::{pos2, vec2, Align2, Pos2, Rect, Sense, Stroke, Ui};

use crate::clicks::Twice as _;
use crate::faces::controls::small;
use crate::faces::desk::{hz, Desk};
use crate::faces::plot::{self, Levels, Pitches};
use crate::faces::signal::Live;
use crate::faces::spectra;
use crate::faces::wires::Wires;
use crate::{a11y, intent, theme};

/// How far up and down the filter's picture goes, in dB.
const SPAN: (f32, f32) = (30.0, -42.0);

/// The filter over what comes out, and where the newest note has it.
pub fn filter(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    whole: Rect,
    live: &Live,
    top: &spectra::Top,
    now: Option<&[f32]>,
    wires: &Wires<'_>,
) {
    let resp = ui.interact(whole, desk.id_of("filter"), Sense::hover());
    a11y::button(&resp, "The filter");
    wires.catch_for(desk, ui, &resp, p::CUTOFF);
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    let rect = Rect::from_min_max(whole.min, whole.max - vec2(0.0, plot::GUTTER.y));
    let painter = ui.painter_at(rect);
    let across = Pitches { rect };
    across.grid(&painter);
    across.names(&well);
    spectra::draw(&painter, live, &across, &top.levels(&across));
    let kind = Kind::ALL[(desk.value(p::FILTER) as usize).min(Kind::ALL.len() - 1)];
    let up = Levels {
        rect,
        top: SPAN.0,
        bottom: SPAN.1,
    };
    painter.hline(rect.x_range(), up.y(0.0), plot::rule());
    if kind == Kind::Off {
        let said = "No filter. What comes out";
        let at = whole.min + vec2(6.0, 4.0);
        small(&well, at, Align2::LEFT_TOP, said, theme::text_dim());
        plot::rim(&well, whole);
        return;
    }
    let (cutoff, resonance) = (desk.value(p::CUTOFF), desk.value(p::RESONANCE));
    let db = |hz: f32, cutoff: f32| 20.0 * kind.gain(hz, cutoff, resonance).max(1e-6).log10();
    let curve = |cutoff: f32| -> Vec<Pos2> {
        let xs = (0..=(rect.width() / 2.0) as usize).map(|k| rect.min.x + k as f32 * 2.0);
        xs.map(|x| pos2(x, up.y(db(across.hz(x), cutoff))))
            .collect()
    };
    let set = curve(cutoff);
    let moved = now
        .map(|r| r[told::CUTOFF])
        .filter(|c| *c > 0.0 && (c / cutoff - 1.0).abs() > 0.01);
    let shown = match moved {
        Some(now) => {
            let faint = Stroke::new(1.0, desk.accent.gamma_multiply(0.45));
            plot::fine_line(&painter, set, faint);
            curve(now)
        }
        None => set,
    };
    let wash = desk.accent.gamma_multiply(0.09);
    plot::area(&painter, &shown, rect.max.y, wash);
    plot::fine_line(&painter, shown, Stroke::new(2.0, desk.accent));
    plot::rim(&well, whole);
    // The ring stands as high as the resonance is, whatever the curve does.
    let at = pos2(
        across.x(cutoff).clamp(rect.min.x + 6.0, rect.max.x - 6.0),
        up.y(resonance).clamp(rect.min.y + 7.0, rect.max.y - 7.0),
    );
    let id = desk.id(p::CUTOFF).with("ring");
    let (resp, to) = desk.handle(ui, &painter, "Cutoff and resonance", at, id);
    if let Some(to) = to {
        let (f, q) = (desk.info(p::CUTOFF), desk.info(p::RESONANCE));
        let cutoff = across.hz(to.x).clamp(f.min, f.max);
        let mut values = vec![(p::CUTOFF, cutoff)];
        if (to.y - at.y).abs() > 0.25 {
            values.push((p::RESONANCE, up.db(to.y).clamp(q.min, q.max)));
        }
        desk.drag(ui, &resp, id, &values);
        let (align, off) = match at.x > rect.max.x - 90.0 {
            true => (Align2::RIGHT_CENTER, -11.0),
            false => (Align2::LEFT_CENTER, 11.0),
        };
        let beside = at + vec2(off, 0.0);
        small(&painter, beside, align, &hz(cutoff), theme::text());
    }
    if resp.twice() {
        let rest = [p::CUTOFF, p::RESONANCE].map(|k| (k, desk.info(k).default));
        desk.set(&rest);
        intent::end_drag(ui, id);
    }
}

/// The share of the picture each stretch can have: attack, hold, decay and
/// release.
const SHARES: [f32; 4] = [0.27, 0.16, 0.28, 0.29];
/// And the least of that it has. The release's keeps its corner clear of the
/// one before it.
const LEAST: [f32; 4] = [0.03, 0.03, 0.03, 0.2];

/// An envelope whose five begin at `first`. A stretch is as wide as its knob is
/// far round, so that a short one can be taken hold of.
pub fn envelope(desk: &mut Desk<'_, '_>, ui: &Ui, whole: Rect, first: u32, name: &str) {
    let [a, h, d, s, r] = [0, 1, 2, 3, 4].map(|k| first + k);
    let well = ui.painter_at(whole);
    let resp = ui.interact(whole, desk.id_of(name), Sense::hover());
    a11y::button(&resp, name);
    plot::sink(&well, whole);
    let rect = Rect::from_min_max(whole.min + vec2(7.0, 9.0), whole.max - vec2(8.0, 7.0));
    let wide = rect.width();
    let mut x = rect.min.x;
    let mut along = |k: usize, id: u32| {
        let part = desk.info(id).travel(desk.value(id));
        x += SHARES[k] * (LEAST[k] + (1.0 - LEAST[k]) * part) * wide;
        x
    };
    let peak = along(0, a);
    let held = along(1, h);
    let down = along(2, d);
    let end = along(3, r);
    let y = |level: f32| rect.max.y - level * rect.height();
    let level = desk.value(s);
    let mut line = vec![
        pos2(rect.min.x, y(0.0)),
        pos2(peak, y(1.0)),
        pos2(held, y(1.0)),
    ];
    // Both ways down are the decay of something let ring.
    let mut fall = |from: (f32, f32), to: (f32, f32)| {
        const STEPS: i32 = 14;
        for k in 0..=STEPS {
            let t = k as f32 / STEPS as f32;
            let left = ((-5.0 * t).exp() - (-5.0f32).exp()) / (1.0 - (-5.0f32).exp());
            let x = from.0 + t * (to.0 - from.0);
            line.push(pos2(x, y(to.1 + (from.1 - to.1) * left)));
        }
    };
    fall((held, 1.0), (down, level));
    fall((down, level), (end, 0.0));
    let wash = desk.accent.gamma_multiply(0.12);
    plot::area(&well, &line, rect.max.y, wash);
    plot::fine_line(&well, line, Stroke::new(2.0, desk.accent));
    plot::rim(&well, whole);
    let corners = [
        ("peak", pos2(peak, y(1.0)), a, rect.min.x),
        ("end of the hold", pos2(held, y(1.0)), h, peak),
        ("sustain corner", pos2(down, y(level)), d, held),
        ("end", pos2(end, y(0.0)), r, down),
    ];
    for (k, (what, at, param, from)) in corners.into_iter().enumerate() {
        let id = desk.id(param).with("corner");
        let said = format!("{name}: {what}");
        let (resp, to) = desk.handle(ui, &well, &said, at, id);
        if let Some(to) = to {
            let part = ((to.x - from) / (SHARES[k] * wide) - LEAST[k]) / (1.0 - LEAST[k]);
            let mut values = vec![(param, desk.info(param).at(part.clamp(0.0, 1.0)))];
            if param == d {
                let level = (rect.max.y - to.y) / rect.height();
                values.push((s, level.clamp(0.0, 1.0)));
            }
            desk.drag(ui, &resp, id, &values);
        }
        if resp.twice() {
            desk.reset(ui, param);
            intent::end_drag(ui, id);
        }
    }
}
