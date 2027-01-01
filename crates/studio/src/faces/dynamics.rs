//! **The compressor's and the gate's faces**: one family, because they are two
//! answers to one question.
//!
//! On the left, what comes out for what goes in, with a dot where the sound is
//! now. On the right, the last few seconds on the same scale of levels: what
//! went in, what came out of it, and, hanging from the top, how far it was
//! turned down. The threshold is in both and is dragged in either.

use applause_model::plugin::BuiltinId;
use applause_session::effects::dynamics::{give_back, squeeze, FLOOR, READINGS, WIDTH as ROW};
use applause_session::effects::{Compressor as C, Gate as G};
use egui::epaint::Mesh;
use egui::{pos2, vec2, Align2, Rect, Sense, Shape, Stroke, Ui};

use super::controls::{small, wheel};
use super::desk::{Desk, Unit};
use super::plot::{self, Levels};
use super::signal::{Heard, Live, Told};
use super::GAP;
use crate::clicks::Twice as _;
use crate::theme;
use crate::visualiser::plot::ribbon;

pub const WIDTH: f32 = 764.0;
const HEIGHT: f32 = 226.0;
/// The quietest level drawn, in dB.
const BOTTOM: f32 = -60.0;
const STEP: f32 = 12.0;
/// How far back the picture goes, in seconds.
const BACK: f32 = 4.0;
/// How wide one moment of it is, in points.
const MOMENT: f32 = 2.0;
/// The meter at the end of it.
const METER: f32 = 8.0;

/// Which of the two, and where its knobs are.
#[derive(Clone, Copy)]
struct Kind {
    threshold: u32,
    /// What the wheel over the picture is.
    soft: u32,
    /// What the handle at the far end is.
    far: u32,
    key: [u32; 3],
    gate: bool,
}

const COMPRESSOR: Kind = Kind {
    threshold: C::THRESHOLD,
    soft: C::KNEE,
    far: C::RATIO,
    key: [C::KEY_LOW, C::KEY_HIGH, C::LISTEN],
    gate: false,
};

const GATE: Kind = Kind {
    threshold: G::THRESHOLD,
    soft: G::HYSTERESIS,
    far: G::RANGE,
    key: [G::KEY_LOW, G::KEY_HIGH, G::LISTEN],
    gate: true,
};

impl Kind {
    fn of(desk: &Desk<'_, '_>) -> Self {
        match super::builtin(&desk.instance.plugin) {
            Some(BuiltinId::Gate) => GATE,
            _ => COMPRESSOR,
        }
    }
}

/// What it does to a level, as it is set now.
struct Law {
    kind: Kind,
    threshold: f32,
    soft: f32,
    far: f32,
}

impl Law {
    /// The change at `level`, in dB, with nothing made up for.
    fn change(&self, level: f32) -> f32 {
        match self.kind.gate {
            false => squeeze(level, self.threshold, self.far, self.soft),
            true if level > self.threshold => 0.0,
            true => self.far,
        }
    }

    /// The ratio that puts a full-scale sound at `out` dB.
    fn ratio_for(&self, out: f32) -> f32 {
        let room = -self.threshold;
        (room / (out - self.threshold).max(room / 20.0)).clamp(1.0, 20.0)
    }
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    _: &mut super::State,
    _: &Heard,
) {
    let kind = Kind::of(desk);
    let law = Law {
        kind,
        threshold: desk.value(kind.threshold),
        soft: desk.value(kind.soft),
        far: desk.value(kind.far),
    };
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let p = ui.painter_at(whole);

    let side = HEIGHT - plot::GUTTER.y;
    let square = Rect::from_min_size(whole.min, vec2(side, HEIGHT));
    let strip = Rect::from_min_max(pos2(square.max.x + GAP, whole.min.y), whole.max);
    for rect in [square, strip] {
        plot::sink(&p, rect);
    }
    transfer(
        desk,
        ui,
        live,
        &law,
        Rect::from_min_size(square.min, vec2(side, side)),
    );
    history(desk, ui, live, &law, strip);
    for rect in [square, strip] {
        plot::rim(&p, rect);
    }

    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        match kind.gate {
            false => compressor(desk, ui),
            true => gate(desk, ui),
        }
    });
}

/// What comes out for what goes in.
fn transfer(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &Live, law: &Law, rect: Rect) {
    let under = ui.painter_at(rect.expand2(vec2(0.0, plot::GUTTER.y)));
    let p = ui.painter_at(rect);
    let up = Levels {
        rect,
        top: 0.0,
        bottom: BOTTOM,
    };
    let x = |db: f32| rect.min.x + (db - BOTTOM) / -BOTTOM * rect.width();
    up.grid(&p, STEP);
    for db in up.steps(STEP) {
        p.vline(x(db), rect.y_range(), plot::rule());
        let at = pos2(x(db), rect.max.y + 1.0);
        small(
            &under,
            at,
            Align2::CENTER_TOP,
            &format!("{db:.0}"),
            theme::text_dim(),
        );
    }
    let even = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.35));
    p.line_segment([rect.left_bottom(), rect.right_top()], even);

    let soft = match law.kind.gate {
        false => law.threshold - law.soft / 2.0..=law.threshold + law.soft / 2.0,
        true => law.threshold - law.soft..=law.threshold,
    };
    if law.soft > 0.0 {
        let band = Rect::from_x_y_ranges(x(*soft.start())..=x(*soft.end()), rect.y_range());
        let band = band.intersect(rect);
        p.rect_filled(band, 0.0, desk.accent.gamma_multiply(0.10));
    }
    let out = |level: f32| level + law.change(level);
    let mut levels: Vec<f32> = (0..=120)
        .map(|k| BOTTOM * (1.0 - k as f32 / 120.0))
        .collect();
    if law.kind.gate {
        // A corner where it is, and not near it.
        let at = levels.partition_point(|db| *db <= law.threshold);
        levels.splice(at..at, [law.threshold, law.threshold + 0.01]);
    }
    let points = levels.into_iter().map(|db| pos2(x(db), up.y(out(db))));
    let curve: Vec<_> = points.collect();
    plot::area(&p, &curve, rect.max.y, desk.accent.gamma_multiply(0.07));
    if law.kind.gate && law.soft > 0.0 {
        // Once open, it stays so down to here.
        let shuts = law.threshold - law.soft;
        let line = [
            pos2(x(shuts), up.y(shuts)),
            pos2(x(law.threshold), up.y(law.threshold)),
        ];
        p.extend(Shape::dashed_line(
            &line,
            Stroke::new(2.0, desk.accent.gamma_multiply(0.7)),
            3.0,
            3.0,
        ));
    }
    plot::line(&p, curve, Stroke::new(2.0, desk.accent));

    // Where the sound is now.
    if let Some(&[level, _, _, gain]) = live.told.last() {
        if level > BOTTOM {
            let at = pos2(x(level.min(0.0)), up.y(level.min(0.0) + gain));
            let faint = Stroke::new(1.0, theme::text().gamma_multiply(0.25));
            p.vline(at.x, at.y..=rect.max.y, faint);
            p.circle_filled(at, 4.0, theme::text());
        }
    }

    // The threshold is dragged on the curve, and the far end up and down.
    let corner = match law.kind.gate {
        false => out(law.threshold),
        true => law.threshold,
    };
    let corner = pos2(x(law.threshold), up.y(corner));
    let (resp, to) = desk.handle(
        ui,
        &p,
        "threshold handle",
        corner,
        desk.id(law.kind.threshold).with("node"),
    );
    if let Some(to) = to {
        let db = BOTTOM + (to.x - rect.min.x) / rect.width() * -BOTTOM;
        desk.drag(
            ui,
            &resp,
            resp.id,
            &[(law.kind.threshold, db.clamp(BOTTOM, 0.0))],
        );
    }
    if resp.twice() {
        desk.reset(ui, law.kind.threshold);
    }
    let end = match law.kind.gate {
        false => pos2(rect.max.x - 7.0, up.y(out(0.0)).max(rect.min.y + 7.0)),
        true => {
            let foot = up.y(law.threshold + law.far);
            pos2(corner.x, foot.min(rect.max.y - 7.0))
        }
    };
    let name = match law.kind.gate {
        false => "ratio handle",
        true => "range handle",
    };
    let (resp, to) = desk.handle(ui, &p, name, end, desk.id(law.kind.far).with("node"));
    if let Some(to) = to {
        let v = match law.kind.gate {
            false => law.ratio_for(up.db(to.y)),
            true => (up.db(to.y) - law.threshold).clamp(-90.0, 0.0),
        };
        desk.drag(ui, &resp, resp.id, &[(law.kind.far, v)]);
    }
    if resp.twice() {
        desk.reset(ui, law.kind.far);
    }

    let over = ui.rect_contains_pointer(rect);
    if over {
        let (notches, fine) = wheel(ui);
        if notches != 0.0 {
            let info = desk.info(law.kind.soft);
            let by = notches * if fine { 0.2 } else { 1.0 };
            let v = (law.soft + by).clamp(info.min, info.max);
            desk.nudge(ui, desk.id(law.kind.soft), &[(law.kind.soft, v)]);
        }
    }
}

/// The last few seconds.
fn history(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &mut Live, law: &Law, strip: Rect) {
    let p = ui.painter_at(strip);
    let rect = Rect::from_min_max(
        strip.min,
        strip.max - vec2(plot::GUTTER.x + METER + 6.0, plot::GUTTER.y),
    );
    let up = Levels {
        rect,
        top: 0.0,
        bottom: BOTTOM,
    };
    up.grid(&p, STEP);
    up.names(&p, STEP, false);
    let wide = (rect.width() / MOMENT).floor() as usize;
    // Too narrow for a single moment, as it is for a frame while the window
    // is laid out again: nothing to draw.
    if wide == 0 {
        return;
    }
    let each = ((BACK * READINGS) as usize / wide).max(1);
    for s in 1..BACK as usize {
        let x = rect.max.x - s as f32 * READINGS / each as f32 * MOMENT;
        p.vline(x, rect.y_range(), plot::rule());
        let at = pos2(x, rect.max.y + 1.0);
        small(
            &p,
            at,
            Align2::CENTER_TOP,
            &format!("{s} s ago"),
            theme::text_dim(),
        );
    }
    live.settles = wide * each;

    let moments = moments(&live.told, wide, each);
    let grey = theme::text_dim();
    let across = |k: usize| rect.max.x - (moments.len() - k) as f32 * MOMENT + MOMENT / 2.0;
    let shape = |line: &dyn Fn(&[f32; ROW]) -> (f32, f32), colour| {
        let mut mesh = Mesh::default();
        let columns = moments.iter().enumerate().map(|(k, m)| {
            let (top, bottom) = line(m);
            (across(k), top, bottom)
        });
        ribbon(&mut mesh, columns, colour);
        p.add(Shape::mesh(mesh));
    };
    let floor = rect.max.y;
    shape(
        &|m| (up.y(m[1]).min(floor), floor),
        grey.gamma_multiply(0.22),
    );
    shape(
        &|m| (up.y(m[2]).min(floor), floor),
        grey.gamma_multiply(0.42),
    );
    // What was taken away, from the top.
    let top = rect.min.y;
    shape(&|m| (top, up.y(m[3])), desk.accent.gamma_multiply(0.28));
    if moments.len() > 1 {
        let line = |of: usize| -> Vec<_> {
            let each = moments.iter().enumerate();
            each.map(|(k, m)| pos2(across(k), up.y(m[of]).min(floor)))
                .collect()
        };
        plot::line(&p, line(3), Stroke::new(1.5, desk.accent));
        // What it goes by, when that is not the sound itself.
        if let Some(track) = desk.instance.sidechain {
            let colour = crate::visualiser::colour_of(desk.doc(), track);
            plot::line(&p, line(0), Stroke::new(1.2, colour));
            let name = desk.doc().track(track).map_or("", |t| t.name.as_str());
            let at = pos2(rect.min.x + 5.0, rect.max.y + 1.0);
            small(&p, at, Align2::LEFT_TOP, &format!("side-chain: {name}"), colour);
        }
    }

    // The threshold, across the levels it is compared with.
    let y = up.y(law.threshold);
    p.extend(Shape::dashed_line(
        &[pos2(rect.min.x, y), pos2(rect.max.x, y)],
        Stroke::new(1.0, desk.accent.gamma_multiply(0.8)),
        4.0,
        4.0,
    ));
    let at = pos2(rect.min.x + 12.0, y);
    let (resp, to) = desk.handle(
        ui,
        &p,
        "threshold line",
        at,
        desk.id(law.kind.threshold).with("line"),
    );
    if let Some(to) = to {
        let db = up.db(to.y).clamp(BOTTOM, 0.0);
        desk.drag(ui, &resp, resp.id, &[(law.kind.threshold, db)]);
    }
    if resp.twice() {
        desk.reset(ui, law.kind.threshold);
    }

    // How far down it is now, and the most it has been in what is drawn.
    let meter = Rect::from_min_max(
        pos2(strip.max.x - METER - 5.0, rect.min.y + 5.0),
        pos2(strip.max.x - 5.0, rect.max.y),
    );
    let now = live.told.last().map_or(0.0, |r| r[3]);
    let most = moments.iter().fold(0.0f32, |m, r| m.min(r[3]));
    let down = |db: f32| db / BOTTOM;
    p.rect_filled(meter, 2.0, theme::slot());
    plot::fill_down(&p, meter, down(now), desk.accent);
    if most < -0.05 {
        let y = meter.min.y + down(most).min(1.0) * meter.height();
        p.hline(meter.x_range(), y, Stroke::new(1.5, theme::text()));
        let at = pos2(strip.max.x - 4.0, rect.max.y + 1.0);
        small(
            &p,
            at,
            Align2::RIGHT_TOP,
            &format!("{most:.1}"),
            theme::text(),
        );
    }
}

/// The readings as they are drawn: the loudest levels and the lowest gain in
/// each stretch of `each`. Stretches begin at fixed readings, so that the
/// picture slides and does not boil.
fn moments(told: &Told, wide: usize, each: usize) -> Vec<[f32; ROW]> {
    let past = told.counted() as usize % each;
    let n = (wide * each + past).saturating_sub(each);
    let rows = told.back(n);
    let first = n - rows.len().min(n);
    let mut out: Vec<[f32; ROW]> = Vec::with_capacity(wide);
    for (k, row) in rows.enumerate() {
        if (k + first).is_multiple_of(each) || out.is_empty() {
            out.push([FLOOR, FLOOR, FLOOR, 0.0]);
        }
        if let (Some(m), &[level, i, o, gain]) = (out.last_mut(), row) {
            *m = [m[0].max(level), m[1].max(i), m[2].max(o), m[3].min(gain)];
        }
    }
    out
}

fn key(desk: &mut Desk<'_, '_>, ui: &mut Ui, kind: Kind) {
    desk.section(ui, "What it hears", |desk, ui| {
        let [low, high, listen] = kind.key;
        desk.knob(ui, low, "low cut", Unit::Hz);
        desk.knob(ui, high, "high cut", Unit::Hz);
        ui.vertical(|ui| {
            ui.add_space(14.0);
            desk.switch(ui, listen, "Listen")
                .on_hover_text("Hear what the level is read from, instead of the result");
        });
    });
}

fn compressor(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    desk.section(ui, "Level", |desk, ui| {
        desk.knob(ui, C::THRESHOLD, "threshold", Unit::Db);
        desk.knob(ui, C::RATIO, "ratio", Unit::Ratio);
        desk.knob(ui, C::KNEE, "knee", Unit::Span);
    });
    desk.section(ui, "Time", |desk, ui| {
        desk.knob(ui, C::ATTACK, "attack", Unit::Ms);
        desk.knob(ui, C::RELEASE, "release", Unit::Ms);
    });
    key(desk, ui, COMPRESSOR);
    desk.section(ui, "Output", |desk, ui| {
        ui.set_min_width(ui.available_width());
        desk.knob(ui, C::MAKEUP, "make-up", Unit::Db);
        desk.knob(ui, C::MIX, "mix", Unit::Percent);
        ui.vertical(|ui| {
            ui.add_space(14.0);
            let given = give_back(
                desk.value(C::THRESHOLD),
                desk.value(C::RATIO),
                desk.value(C::KNEE),
            );
            desk.switch(ui, C::AUTO_MAKEUP, "Auto")
                .on_hover_text(format!(
                    "Make up for what it takes: {given:+.1} dB as it is set"
                ));
            desk.switch(ui, C::DETECTOR, "Average")
                .on_hover_text("Go by the average level, as the ear does, and not by the peaks");
        });
    });
}

fn gate(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    desk.section(ui, "Level", |desk, ui| {
        desk.knob(ui, G::THRESHOLD, "threshold", Unit::Db);
        desk.knob(ui, G::HYSTERESIS, "hysteresis", Unit::Span)
            .on_hover_text(
                "How far under the threshold the sound must fall before the gate closes",
            );
        desk.knob(ui, G::RANGE, "range", Unit::Db);
    });
    desk.section(ui, "Time", |desk, ui| {
        desk.knob(ui, G::ATTACK, "attack", Unit::Ms);
        desk.knob(ui, G::HOLD, "hold", Unit::Ms);
        desk.knob(ui, G::RELEASE, "release", Unit::Ms);
    });
    desk.section(ui, "What it hears", |desk, ui| {
        ui.set_min_width(ui.available_width());
        let [low, high, listen] = GATE.key;
        desk.knob(ui, low, "low cut", Unit::Hz);
        desk.knob(ui, high, "high cut", Unit::Hz);
        ui.vertical(|ui| {
            ui.add_space(14.0);
            desk.switch(ui, listen, "Listen")
                .on_hover_text("Hear what the level is read from, instead of the result");
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_far_handle_is_the_ratio_that_puts_the_line_there() {
        let law = |far| Law {
            kind: COMPRESSOR,
            threshold: -24.0,
            soft: 0.0,
            far,
        };
        for ratio in [1.0, 2.0, 4.0, 20.0] {
            let out = law(ratio).change(0.0);
            assert!((law(1.0).ratio_for(out) - ratio).abs() < 0.01, "{ratio}");
        }
    }

    #[test]
    fn the_picture_slides_and_does_not_boil() {
        let rows = |n: usize| -> Vec<f32> {
            (0..n)
                .flat_map(|k| [-20.0, -((k * 7 % 23) as f32), -30.0, -((k * 5 % 11) as f32)])
                .collect()
        };
        let seen = |n: usize| {
            let mut told = Told::default();
            told.pretend(ROW, rows(n));
            moments(&told, 50, 4)
        };
        // Four readings later it is the same picture, one moment along.
        let (a, b) = (seen(1_000), seen(1_004));
        assert_eq!(a.len(), 49);
        assert_eq!(a[1..], b[..b.len() - 1]);
        // And while one is being filled, the others stay as they were.
        let c = seen(1_002);
        assert_eq!(a[..], c[..c.len() - 1]);
    }
}
