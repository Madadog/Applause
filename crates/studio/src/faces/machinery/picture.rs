//! **The machine itself**: each works as what it is, seen from the end of its
//! shaft, and as far round as it is.
//!
//! The number of teeth, blades, cylinders or contacts is the number there are,
//! so a knob that says how many is seen to. What is lit is what sounds.

use std::f32::consts::TAU;

use applause_session::keys::knobs::Values;
use applause_session::machinery::housing::HOUSINGS;
use applause_session::machinery::params::param as p;
use applause_session::machinery::works::{row, Kind, ROWS};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui,
    Vec2,
};

use super::{accent, Now};
use crate::faces::controls::small;
use crate::faces::{plot, well};
use crate::theme;

/// How big a works is drawn, from its middle.
const R: f32 = 58.0;

/// The way so many turns are, from straight up, as a clock goes.
fn way(turns: f32) -> Vec2 {
    let (sin, cos) = (turns * TAU).sin_cos();
    vec2(sin, -cos)
}

/// What one works is drawn with.
struct Pen<'a> {
    p: &'a Painter,
    c: Pos2,
    /// How far round it is, 0 to 1, and in how many steps.
    at: f32,
    steps: u32,
    knobs: [f32; 4],
    /// How much of it there is to hear, 0 to 1.
    lit: f32,
    there: f32,
}

impl Pen<'_> {
    fn metal(&self, part: f32) -> Color32 {
        well().lerp_to_gamma(theme::text_dim(), part * self.there)
    }

    fn light(&self, part: f32) -> Color32 {
        let part = part * (0.25 + 0.75 * self.lit) * self.there;
        well().lerp_to_gamma(accent(), part)
    }

    fn line(&self, part: f32) -> Stroke {
        Stroke::new(1.5, self.metal(part))
    }

    fn disc(&self, c: Pos2, r: f32, fill: f32) {
        self.p.circle(c, r, self.metal(fill), self.line(0.6));
    }

    fn axle(&self, c: Pos2) {
        self.p
            .circle(c, 5.0, self.metal(0.85), Stroke::new(1.0, well()));
    }

    fn block(&self, rect: Rect, fill: Color32) {
        let corners = CornerRadius::same(2);
        self.p
            .rect(rect, corners, fill, self.line(0.6), StrokeKind::Inside);
    }

    /// A piece of a ring, from one radius to another and from one way to another.
    fn piece(&self, c: Pos2, [r, out]: [f32; 2], [a, b]: [f32; 2], fill: Color32) {
        let quad = vec![
            c + r * way(a),
            c + out * way(a),
            c + out * way(b),
            c + r * way(b),
        ];
        self.p.add(Shape::convex_polygon(quad, fill, Stroke::NONE));
    }

    /// A wheel with `n` teeth, leaning over by `lean` of one.
    fn wheel(&self, c: Pos2, r: f32, n: u32, at: f32, lean: f32) {
        let deep = (r * 7.0 / n as f32).clamp(3.0, 10.0);
        self.disc(c, r - deep, 0.25);
        let each = 1.0 / n as f32;
        for k in 0..n {
            let a = at + k as f32 * each;
            let tip = a + lean * each;
            let quad = vec![
                c + (r - deep) * way(a - 0.27 * each),
                c + r * way(tip - 0.13 * each),
                c + r * way(tip + 0.13 * each),
                c + (r - deep) * way(a + 0.27 * each),
            ];
            let fill = if k == 0 {
                self.light(0.9)
            } else {
                self.metal(0.55)
            };
            self.p.add(Shape::convex_polygon(quad, fill, Stroke::NONE));
        }
        for k in 0..5 {
            let hole = c + 0.55 * (r - deep) * way(at + 0.2 * k as f32);
            self.p.circle_filled(hole, 0.13 * r, self.metal(0.08));
        }
    }
}

/// All of it: the housing, the shaft, and the two works.
pub fn show(ui: &mut Ui, rect: Rect, v: &Values, now: &Now) {
    crate::calm::here(ui, rect);
    if now.count > 0 {
        crate::pace::next(ui.ctx(), 60.0);
    }
    let painter = ui.painter().with_clip_rect(rect);
    plot::sink(&painter, rect);
    housing(&painter, rect, v, now);
    let y = rect.center().y - 6.0;
    let places = [0.29, 0.71].map(|x| pos2(rect.min.x + x * rect.width(), y));
    let metal = well().lerp_to_gamma(theme::text_dim(), 0.45);
    // What the shaft goes in at the side of hides none of it.
    let reach = |base: u32| match Kind::at(v.get(base + p::KIND)) {
        Kind::Press => 36.0,
        Kind::Current => 52.0,
        Kind::Relays => R,
        _ => 0.0,
    };
    let ends = [
        places[0] + vec2(reach(p::FIRST), 0.0),
        places[1] - vec2(reach(p::SECOND), 0.0),
    ];
    painter.line_segment(ends, Stroke::new(7.0, metal));
    // The coupling in the middle of the shaft goes round with the first.
    let coupling = Rect::from_center_size(places[0].lerp(places[1], 0.5), vec2(26.0, 30.0));
    painter.rect_filled(coupling, 3.0, metal);
    for k in 0..4 {
        let turn = (now.at[0] + 0.25 * k as f32).fract();
        if turn < 0.5 {
            let y = coupling.min.y + coupling.height() * (0.5 - 0.5 * (turn * TAU).cos());
            let bolt = pos2(
                coupling.center().x,
                y.clamp(coupling.min.y + 3.0, coupling.max.y - 3.0),
            );
            painter.circle_filled(bolt, 2.5, well());
        }
    }
    for (n, base) in [p::FIRST, p::SECOND].into_iter().enumerate() {
        let kind = Kind::at(v.get(base + p::KIND));
        let knobs = [0, 1, 2, 3].map(|k| v.part(base + p::KNOB + k));
        let level = v.part(base + p::LEVEL);
        let pen = Pen {
            p: &painter,
            c: places[n],
            at: now.at[n],
            steps: kind.steps(knobs[0]),
            knobs,
            lit: now.loud * now.run.min(1.0) * level.sqrt(),
            there: if kind == Kind::None { 0.3 } else { 1.0 },
        };
        works(&pen, kind);
        let turns = now.turns[n];
        let said = match (kind, now.count > 0 && now.run > 0.01) {
            (Kind::None, _) => "nothing on this end".into(),
            (_, false) => kind.name().to_string(),
            // A minute is what a motor's plate says.
            (_, true) => format!("{}, {:.0} turns a minute", kind.name(), 60.0 * turns),
        };
        let at = pos2(places[n].x, rect.max.y - 9.0);
        small(
            &painter,
            at,
            Align2::CENTER_BOTTOM,
            &said,
            theme::text_dim(),
        );
    }
    plot::rim(&painter, rect);
}

/// The box round it, which trembles as it rings.
fn housing(painter: &Painter, rect: Rect, v: &Values, now: &Now) {
    let which = v.pick(p::HOUSING).min(HOUSINGS.len() - 1);
    let name = match which {
        0 => "no housing",
        _ => HOUSINGS[which].name,
    };
    let at = rect.min + vec2(11.0, 7.0);
    small(painter, at, Align2::LEFT_TOP, name, theme::text_dim());
    if which == 0 {
        return;
    }
    let mix = v.part(p::MIX).sqrt();
    let swings = now.swings * mix;
    for k in 0..3 {
        let off = 26.0 - 6.0 * swings * k as f32;
        let part = (0.18 + 0.3 * mix) / (1.0 + k as f32);
        let colour = well()
            .lerp_to_gamma(theme::text_dim(), part)
            .lerp_to_gamma(accent(), 0.7 * swings / (1.0 + k as f32));
        let mut inside = rect.shrink2(vec2(off + 20.0, off - 6.0));
        inside.max.y -= 8.0;
        painter.rect_stroke(
            inside,
            CornerRadius::same(10),
            Stroke::new(if k == 0 { 3.0 } else { 1.0 }, colour),
            StrokeKind::Middle,
        );
        if swings <= 0.01 {
            break;
        }
    }
}

fn works(d: &Pen<'_>, kind: Kind) {
    match kind {
        Kind::None => d.disc(d.c, 14.0, 0.1),
        Kind::Motor => motor(d),
        Kind::Engine => engine(d),
        Kind::Gears => gears(d),
        Kind::Turbine => turbine(d),
        Kind::Steam => steam(d),
        Kind::Press => press(d),
        Kind::Ratchet => ratchet(d),
        Kind::Squeal => squeal(d),
        Kind::Saw => saw(d),
        Kind::Current => current(d),
        Kind::Siren => siren(d),
        Kind::Relays => relays(d),
        Kind::Pump => pump(d),
    }
}

fn motor(d: &Pen<'_>) {
    d.disc(d.c, R, 0.18);
    d.p.circle_filled(d.c, R - 9.0, d.metal(0.05));
    // The magnets either side, and the coils between them.
    for side in [0.25, 0.75] {
        let magnet = d.metal(0.45);
        for k in 0..6 {
            let a = side + 0.028 * (k as f32 - 3.0);
            d.piece(d.c, [R - 12.0, R - 3.0], [a, a + 0.03], magnet);
        }
    }
    let off = 4.0 * d.knobs[3] * way(d.at);
    let c = d.c + off;
    let each = 1.0 / d.steps as f32;
    for k in 0..d.steps {
        let a = d.at + k as f32 * each;
        let fill = if k % 2 == 0 {
            d.light(0.85)
        } else {
            d.metal(0.5)
        };
        d.piece(c, [12.0, R - 15.0], [a - 0.3 * each, a + 0.3 * each], fill);
    }
    d.disc(c, 13.0, 0.4);
    let sparks = d.knobs[1] * d.lit;
    for side in [0.0, 0.5] {
        let at = c + 13.0 * way(side);
        d.block(Rect::from_center_size(at, vec2(7.0, 9.0)), d.metal(0.7));
        if sparks > 0.02 {
            d.p.circle_filled(at, 3.0 + 9.0 * sparks, d.light(0.35));
        }
    }
    d.axle(c);
}

fn engine(d: &Pen<'_>) {
    let n = d.steps;
    let wide = (190.0 / n as f32).clamp(11.0, 24.0);
    let crank = d.c + 7.0 * way(d.at);
    for k in 0..n {
        let place = k as f32 / n as f32;
        let (out, side) = (way(place), way(place + 0.25));
        // It fires as the crank goes by it.
        let since = (d.at - place).rem_euclid(1.0);
        let fires = (1.0 - since * n as f32 * 0.7).max(0.0) * d.lit;
        let walls = [-0.5, 0.5].map(|s| d.c + s * wide * side);
        for w in walls {
            d.p.line_segment([w + 24.0 * out, w + R * out], d.line(0.6));
        }
        let head = [walls[0] + R * out, walls[1] + R * out];
        d.p.line_segment(head, Stroke::new(3.0, d.metal(0.7)));
        let up = 38.0 + 7.0 * ((d.at - place) * TAU).cos();
        let quad = |from: f32, to: f32| {
            let s = 0.42 * wide * side;
            vec![
                d.c + from * out - s,
                d.c + to * out - s,
                d.c + to * out + s,
                d.c + from * out + s,
            ]
        };
        if fires > 0.02 {
            let flame = d.light(fires);
            d.p.add(Shape::convex_polygon(
                quad(up + 5.0, R - 1.0),
                flame,
                Stroke::NONE,
            ));
        }
        d.p.line_segment([crank, d.c + up * out], d.line(0.45));
        d.p.add(Shape::convex_polygon(
            quad(up - 5.0, up + 5.0),
            d.metal(0.6),
            Stroke::NONE,
        ));
    }
    d.disc(d.c, 17.0, 0.25);
    d.axle(crank);
}

fn gears(d: &Pen<'_>) {
    // The other one has half as many teeth again, and one more.
    let (n, other) = (d.steps, d.steps + d.steps / 2 + 1);
    let whole = 1.3 * R;
    let one = whole * n as f32 / (n + other) as f32 + 2.0;
    let two = whole * other as f32 / (n + other) as f32 + 2.0;
    let small = d.c - vec2(two - 6.0, 0.0);
    let large = small + vec2(one + two - 5.0, 0.0);
    d.wheel(small, one, n, d.at, 0.0);
    let at = -d.at * n as f32 / other as f32 + 0.5 / other as f32;
    d.wheel(large, two, other, at, 0.0);
    d.axle(small);
    d.axle(large);
}

fn turbine(d: &Pen<'_>) {
    d.disc(d.c, R, 0.08);
    let each = 1.0 / d.steps as f32;
    let lean = 0.06 + 0.05 * d.knobs[2];
    let half = (0.24 * each).min(0.03);
    for k in 0..d.steps {
        let a = d.at + k as f32 * each;
        let blade = vec![
            d.c + 13.0 * way(a - half),
            d.c + (R - 4.0) * way(a + lean - half),
            d.c + (R - 4.0) * way(a + lean + 1.6 * half),
            d.c + 13.0 * way(a + half),
        ];
        let fill = if k == 0 { d.light(0.9) } else { d.metal(0.5) };
        d.p.add(Shape::convex_polygon(blade, fill, Stroke::NONE));
    }
    d.disc(d.c, 14.0, 0.45);
    d.axle(d.c);
}

fn steam(d: &Pen<'_>) {
    let wheel = d.c + vec2(24.0, 10.0);
    d.disc(wheel, 32.0, 0.12);
    for k in 0..8 {
        let spoke = way(d.at + k as f32 / 8.0);
        d.p.line_segment([wheel, wheel + 31.0 * spoke], d.line(0.35));
    }
    let pin = wheel + 18.0 * way(d.at);
    let slide = pos2(wheel.x - 52.0 + 0.9 * (pin.x - wheel.x), wheel.y);
    let cylinder = Rect::from_center_size(wheel - vec2(66.0, 0.0), vec2(48.0, 24.0));
    d.block(cylinder, d.metal(0.15));
    let piston = Rect::from_center_size(
        pos2(
            slide.x.clamp(cylinder.min.x + 5.0, cylinder.max.x - 5.0),
            wheel.y,
        ),
        vec2(6.0, 20.0),
    );
    d.block(piston, d.metal(0.7));
    d.p.line_segment([slide, pin], Stroke::new(4.0, d.metal(0.6)));
    d.axle(wheel);
    d.p.circle_filled(pin, 3.5, d.metal(0.9));
    // Four puffs a turn, each going up out of the valve.
    let valve = cylinder.center_top();
    d.p.line_segment(
        [valve, valve - vec2(0.0, 12.0)],
        Stroke::new(6.0, d.metal(0.5)),
    );
    let puff = (4.0 * d.at).fract();
    for k in 0..4 {
        let up = (puff + k as f32) / 4.0;
        let much = (1.0 - up) * d.lit * (0.4 + 0.6 * d.knobs[0]);
        if much > 0.02 {
            let at = valve - vec2(5.0 * (up * 9.0).sin(), 14.0 + 40.0 * up);
            d.p.circle_filled(at, 4.0 + 11.0 * up, d.light(0.55 * much));
        }
    }
}

fn press(d: &Pen<'_>) {
    let base = d.c.y + 50.0;
    for x in [-36.0, 36.0] {
        let at = d.c.x + x;
        d.p.line_segment(
            [pos2(at, d.c.y - 56.0), pos2(at, base)],
            Stroke::new(6.0, d.metal(0.4)),
        );
    }
    let head = Rect::from_min_max(
        pos2(d.c.x - 44.0, d.c.y - 60.0),
        pos2(d.c.x + 44.0, d.c.y - 46.0),
    );
    d.block(head, d.metal(0.35));
    d.block(
        Rect::from_min_max(pos2(d.c.x - 44.0, base - 12.0), pos2(d.c.x + 44.0, base)),
        d.metal(0.45),
    );
    // Down at once, up slowly, and it hangs there a little.
    let up = match d.at {
        t if t < 0.25 => 0.0,
        t if t < 0.75 => {
            let u = (t - 0.25) * 2.0;
            u * u * (3.0 - 2.0 * u)
        }
        t if t < 0.93 => 1.0,
        t => 1.0 - ((t - 0.93) / 0.07).powi(2),
    };
    let half = 14.0 + 14.0 * d.knobs[0];
    let under = base - 12.0 - 46.0 * up;
    let ram = Rect::from_min_max(pos2(d.c.x - half, under - 28.0), pos2(d.c.x + half, under));
    d.p.line_segment(
        [pos2(d.c.x, head.max.y), pos2(d.c.x, ram.min.y)],
        Stroke::new(9.0, d.metal(0.6)),
    );
    let hits = (1.0 - 6.0 * d.at).max(0.0);
    d.block(ram, d.light(0.35 + 0.6 * hits));
    if hits * d.lit > 0.02 {
        for (k, x) in [-1.0f32, 1.0].into_iter().enumerate() {
            for up in [0.0, 0.35] {
                let from = pos2(d.c.x + x * (half + 5.0), base - 14.0);
                let to = from + 15.0 * vec2(x, -up - 0.05 * k as f32);
                d.p.line_segment([from, to], Stroke::new(2.0, d.light(hits)));
            }
        }
    }
}

fn ratchet(d: &Pen<'_>) {
    let c = d.c + vec2(0.0, 8.0);
    let r = 44.0;
    d.wheel(c, r, d.steps, d.at, 0.45);
    d.axle(c);
    // The pawl rides up each tooth and drops.
    let up = (d.at * d.steps as f32).fract();
    let tip = c + vec2(0.0, -r + 8.0 - 8.0 * up);
    let pivot = c + vec2(38.0, -r - 10.0);
    d.p.line_segment([pivot, tip], Stroke::new(6.0, d.light(0.8)));
    d.p.circle_filled(pivot, 5.0, d.metal(0.8));
    let links = (d.knobs[3] * 6.0).round() as usize;
    for k in 0..links {
        let sways = 2.0 * d.lit * (TAU * (d.at * 3.0 + 0.2 * k as f32)).sin();
        let at = c + vec2(-r + sways, 6.0 + 8.0 * k as f32);
        d.p.circle_stroke(at, 4.0, d.line(0.7));
    }
}

fn squeal(d: &Pen<'_>) {
    let c = d.c + vec2(0.0, 10.0);
    d.disc(c, 46.0, 0.22);
    d.p.circle_stroke(c, 36.0, d.line(0.3));
    for k in 0..3 {
        let bolt = c + 20.0 * way(d.at + k as f32 / 3.0);
        d.p.circle_filled(bolt, 4.0, d.metal(0.6));
    }
    d.axle(c);
    // The shoe on it, down as far as it grips.
    let down = 5.0 * d.knobs[0];
    let shoe = Rect::from_center_size(c - vec2(0.0, 55.0 - down), vec2(34.0, 13.0));
    d.block(shoe, d.light(0.85));
    for k in 0..3 {
        let r = 8.0 + 9.0 * k as f32;
        let much = d.lit * (1.0 - 0.3 * k as f32);
        if much > 0.02 {
            let line = Stroke::new(1.5, d.light(0.8 * much));
            for side in [0.25f32, -0.25] {
                let from = shoe.center() + vec2(20.0 * side.signum(), 0.0);
                let arc = (-4..=4).map(|i| from + r * way(side + 0.03 * i as f32));
                d.p.add(Shape::line(arc.collect(), line));
            }
        }
    }
}

fn saw(d: &Pen<'_>) {
    let c = d.c - vec2(0.0, 8.0);
    let r = 50.0;
    d.wheel(c, r, d.steps, d.at, 0.5);
    d.axle(c);
    let top = c.y + r - 6.0 - 6.0 * d.knobs[1];
    let work = Rect::from_min_max(pos2(d.c.x - 62.0, top), pos2(d.c.x + 62.0, top + 11.0));
    d.block(work, d.metal(0.5));
    let sparks = (d.knobs[2] * 12.0).ceil() as usize;
    for k in 0..sparks {
        let along = (d.at * 5.0 + 0.37 * k as f32).fract();
        let much = (1.0 - along) * d.lit;
        if much > 0.05 {
            let rise = 0.15 + 0.5 * (0.618 * k as f32).fract();
            let to = vec2(-1.0, -rise);
            let from = pos2(c.x - 6.0, top) + (6.0 + 52.0 * along) * to;
            d.p.line_segment(
                [from, from + 6.0 * to],
                Stroke::new(1.5, d.light(1.4 * much)),
            );
        }
    }
}

fn current(d: &Pen<'_>) {
    let core = Rect::from_center_size(d.c + vec2(0.0, 12.0), vec2(92.0, 72.0));
    d.p.rect_stroke(
        core.shrink(6.0),
        CornerRadius::same(2),
        Stroke::new(11.0, d.metal(0.35)),
        StrokeKind::Middle,
    );
    for x in [core.min.x + 6.0, core.max.x - 6.0] {
        for k in 0..7 {
            let y = core.min.y + 18.0 + 6.0 * k as f32;
            let turn = [pos2(x - 11.0, y + 1.5), pos2(x + 11.0, y - 1.5)];
            d.p.line_segment(turn, Stroke::new(3.5, d.light(0.75)));
        }
    }
    let horns = [d.c + vec2(-16.0, -28.0), d.c + vec2(16.0, -28.0)];
    for (x, h) in [-1.0, 1.0].into_iter().zip(horns) {
        d.p.line_segment(
            [h, h + vec2(9.0 * x, -30.0)],
            Stroke::new(3.0, d.metal(0.7)),
        );
    }
    let arc = d.knobs[1] * d.lit;
    if arc > 0.02 {
        // It climbs, and is somewhere else every time it is looked at.
        let up = (d.at * 2.0).fract() * 26.0;
        let points = (0..=8).map(|k| {
            let t = k as f32 / 8.0;
            let ends = 4.0 * t * (1.0 - t);
            let jag = (43.7 * (k as f32 + 9.0 * d.at)).sin();
            let half = 16.0 + 0.3 * up;
            pos2(
                d.c.x + half * (2.0 * t - 1.0),
                d.c.y - 28.0 - up + 7.0 * ends * jag,
            )
        });
        let line = Stroke::new(1.0 + 2.0 * arc, d.light(1.3));
        d.p.add(Shape::line(points.collect(), line));
    }
}

fn siren(d: &Pen<'_>) {
    d.disc(d.c, R - 2.0, 0.3);
    let hole = 3.0 + 5.0 * d.knobs[0];
    let holes = |r: f32, n: u32, size: f32| {
        for k in 0..n {
            let at = d.c + r * way(d.at + k as f32 / n as f32);
            let fill = if k == 0 { d.light(0.9) } else { d.metal(0.03) };
            d.p.circle_filled(at, size, fill);
        }
    };
    holes(R - 14.0, 8, hole);
    let ratio = ROWS[row(d.knobs[1])].1;
    if ratio > 0.0 {
        holes(R - 33.0, (8.0 * ratio).round() as u32, 0.55 * hole);
    }
    d.axle(d.c);
    // The pipe that blows at it.
    let mouth = d.c + vec2(R + 4.0, -30.0);
    let pipe = Rect::from_min_max(mouth, mouth + vec2(34.0, 18.0));
    d.block(pipe, d.metal(0.4));
    for k in 0..3 {
        let much = d.lit * (1.0 - 0.25 * k as f32);
        if much > 0.02 {
            let y = pipe.min.y + 4.0 + 5.0 * k as f32;
            let from = pos2(pipe.min.x - 4.0, y);
            d.p.line_segment(
                [from, from - vec2(22.0, 0.0)],
                Stroke::new(1.5, d.light(much)),
            );
        }
    }
}

fn relays(d: &Pen<'_>) {
    let n = d.steps as usize;
    let rows = if n > 4 { 2 } else { 1 };
    let across = n.div_ceil(rows);
    let size = vec2((108.0 / across as f32).min(22.0), 44.0);
    d.block(
        Rect::from_center_size(d.c, vec2(2.0 * R, 100.0)),
        d.metal(0.06),
    );
    let now = ((d.at * n as f32) as usize).min(n - 1);
    let part = (d.at * n as f32).fract();
    let from = d.c - 0.5 * vec2(size.x * across as f32, size.y * rows as f32);
    for k in 0..n {
        let at = from + vec2(size.x * (k % across) as f32, size.y * (k / across) as f32);
        let cell = Rect::from_min_size(at + vec2(2.0, 3.0), size - vec2(4.0, 6.0));
        let here = k == now && d.lit > 0.0;
        let coil = cell.with_min_y(cell.center().y + 1.0);
        d.block(coil, if here { d.light(0.95) } else { d.metal(0.25) });
        // Its arm is down while it is held.
        let shut = here && part < 0.7;
        let lift = if shut { 2.0 } else { 9.0 };
        let hinge = pos2(cell.min.x, coil.min.y - 3.0);
        let tip = pos2(cell.max.x, coil.min.y - lift);
        d.p.line_segment([hinge, tip], Stroke::new(2.5, d.metal(0.8)));
    }
}

fn pump(d: &Pen<'_>) {
    let body = Rect::from_center_size(d.c + vec2(0.0, 8.0), vec2(54.0, 80.0));
    d.block(body, d.metal(0.1));
    let split = 0.2 + 0.6 * d.knobs[0];
    let inwards = d.at < split;
    let u = match inwards {
        true => d.at / split,
        false => 1.0 - (d.at - split) / (1.0 - split),
    };
    let up = 0.5 - 0.5 * (0.5 * TAU * u).cos();
    let y = body.max.y - 16.0 - 44.0 * up;
    // What it has drawn in.
    let water = Rect::from_min_max(pos2(body.min.x + 2.0, y), body.max - vec2(2.0, 2.0));
    d.p.rect_filled(water, 2.0, d.light(0.35 + 0.2 * d.knobs[3]));
    d.p.line_segment(
        [pos2(d.c.x, body.min.y - 16.0), pos2(d.c.x, y)],
        Stroke::new(5.0, d.metal(0.6)),
    );
    let piston = Rect::from_center_size(pos2(d.c.x, y - 5.0), vec2(50.0, 10.0));
    d.block(piston, d.metal(0.7));
    for (x, open) in [(-1.0, inwards), (1.0, !inwards)] {
        let at = pos2(d.c.x + x * 27.0, body.max.y - 11.0);
        let pipe = [at, at + vec2(28.0 * x, 0.0)];
        d.p.line_segment(pipe, Stroke::new(12.0, d.metal(0.35)));
        let flap = if open { 0.1 } else { 0.0 };
        let from = at + vec2(5.0 * x, -7.0);
        let fill = if open { d.light(1.0) } else { d.metal(0.8) };
        d.p.line_segment(
            [from, from + 14.0 * way(0.5 - x * flap)],
            Stroke::new(3.0, fill),
        );
    }
}
