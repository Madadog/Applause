//! **An envelope drawn, and dragged by its corners**: the nine knobs of
//! [`applause_session::parts::env`], for any synthesiser that has them.
//!
//! A stretch is as wide as its knob is far round and not as long as it takes, so
//! that a millisecond can be taken hold of beside ten seconds. Between two corners
//! there is a smaller ring on the line, which bends it.

use applause_session::parts::env::{bend, knob, Stage};
use egui::{pos2, vec2, Color32, Pos2, Rect, Sense, Stroke, Ui};

use super::desk::{Desk, Unit};
use super::plot;
use crate::clicks::Twice as _;
use crate::{a11y, intent, theme};

/// Where a note is on it: which stretch, how much of that is over, and how high.
pub type At = [f32; 3];

/// The share of the picture each stretch can have: the wait, the attack, the
/// two decays and the release.
const SHARES: [f32; 5] = [0.09, 0.21, 0.21, 0.24, 0.25];
/// And the least of that it has, so that there is something to take hold of. The
/// release's keeps its corner clear of the one before it.
const LEAST: [f32; 5] = [0.0, 0.05, 0.05, 0.05, 0.25];

/// Where the corners are.
#[derive(Clone, Copy)]
struct Corners {
    rect: Rect,
    /// Where each of the five stretches ends. The release begins where the
    /// second decay ends: how long a note is held is not a thing it knows.
    x: [f32; 5],
    middle: f32,
    sustain: f32,
    rises: f32,
    falls: f32,
}

impl Corners {
    fn read(desk: &Desk<'_, '_>, rect: Rect, first: u32) -> Self {
        let rect = Rect::from_min_max(rect.min + vec2(7.0, 8.0), rect.max - vec2(8.0, 7.0));
        let at = |what: u32| desk.value(first + what);
        let part = |what: u32| desk.info(first + what).travel(at(what));
        let parts = [
            part(knob::DELAY),
            part(knob::ATTACK),
            part(knob::DECAY),
            part(knob::FALL),
            part(knob::RELEASE),
        ];
        let mut x = rect.min.x;
        let mut k = 0;
        Self {
            rect,
            x: parts.map(|part| {
                x += SHARES[k] * (LEAST[k] + (1.0 - LEAST[k]) * part) * rect.width();
                k += 1;
                x
            }),
            middle: at(knob::MIDDLE),
            sustain: at(knob::SUSTAIN),
            rises: at(knob::RISES),
            falls: at(knob::FALLS),
        }
    }

    fn y(&self, level: f32) -> f32 {
        self.rect.max.y - level * self.rect.height()
    }

    /// The stretches that go anywhere: from where to where, and how bent.
    fn stretches(&self) -> [[(f32, f32); 2]; 4] {
        let [d, a, m, s, r] = self.x;
        [
            [(d, 0.0), (a, 1.0)],
            [(a, 1.0), (m, self.middle)],
            [(m, self.middle), (s, self.sustain)],
            [(s, self.sustain), (r, 0.0)],
        ]
    }

    fn curve(&self, stretch: usize) -> f32 {
        if stretch == 0 {
            self.rises
        } else {
            self.falls
        }
    }

    /// A place on a stretch, `t` of the way along.
    fn along(&self, stretch: usize, t: f32) -> Pos2 {
        let [a, b] = self.stretches()[stretch];
        let level = a.1 + (b.1 - a.1) * bend(t, self.curve(stretch));
        pos2(a.0 + t * (b.0 - a.0), self.y(level))
    }

    fn line(&self) -> Vec<Pos2> {
        const STEPS: usize = 14;
        let mut out = Vec::with_capacity(4 * STEPS + 6);
        out.push(pos2(self.rect.min.x, self.y(0.0)));
        for stretch in 0..4 {
            out.extend((0..=STEPS).map(|k| self.along(stretch, k as f32 / STEPS as f32)));
        }
        out
    }

    fn at(&self, [stage, t, level]: At) -> Option<Pos2> {
        let t = t.clamp(0.0, 1.0);
        let is = |s: Stage| stage == s as u8 as f32;
        let across = |a: f32, b: f32| a + (b - a) * t;
        let [d, a, m, s, r] = self.x;
        let x = match () {
            () if is(Stage::Delay) => across(self.rect.min.x, d),
            () if is(Stage::Attack) => across(d, a),
            () if is(Stage::Decay) => across(a, m),
            () if is(Stage::Fall) => across(m, s),
            () if is(Stage::Sustain) => s,
            () if is(Stage::Release) => across(s, r),
            () => return None,
        };
        Some(pos2(x, self.y(level.clamp(0.0, 1.0))))
    }
}

/// The envelope whose knobs begin at `first`, called `name`, over the `others`
/// drawn faintly, with a dot where the note now sounding is.
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    (first, name): (u32, &str),
    others: impl Iterator<Item = u32>,
    now: Option<At>,
) {
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    ui.interact(rect, desk.id_of(("envelope", first)), Sense::hover());
    let c = Corners::read(desk, rect, first);
    for part in [0.0, 0.5, 1.0] {
        well.hline(rect.x_range(), c.y(part), plot::rule());
    }
    let faint = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.3));
    for other in others {
        plot::fine_line(&well, Corners::read(desk, rect, other).line(), faint);
    }
    let accent = match desk.dim {
        true => desk.accent.gamma_multiply(0.4),
        false => desk.accent,
    };
    let line = c.line();
    plot::area(&well, &line, c.rect.max.y, accent.gamma_multiply(0.12));
    plot::fine_line(&well, line, Stroke::new(2.0, accent));
    if let Some(at) = now.and_then(|now| c.at(now)) {
        well.circle_filled(at, 3.5, theme::text());
    }
    plot::rim(&well, rect);
    if !desk.dim {
        bends(desk, ui, &well, &c, (first, name));
        corners(desk, ui, &well, &c, (first, name));
    }
}

/// What is taken hold of at the corners.
fn corners(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    well: &egui::Painter,
    c: &Corners,
    (first, name): (u32, &str),
) {
    let level = |y: f32| ((c.rect.max.y - y) / c.rect.height()).clamp(0.0, 1.0);
    // What a time's knob is at when its corner is at `x`, the stretch having
    // begun at `from`.
    let infos = [
        knob::DELAY,
        knob::ATTACK,
        knob::DECAY,
        knob::FALL,
        knob::RELEASE,
    ]
    .map(|what| desk.info(first + what));
    let time = |k: usize, from: f32, x: f32| {
        let part = (x - from) / (SHARES[k] * c.rect.width());
        infos[k].at(((part - LEAST[k]) / (1.0 - LEAST[k])).clamp(0.0, 1.0))
    };
    let [d, a, m, s, r] = c.x;
    type Corner<'a> = (&'a str, Pos2, u32, Option<u32>);
    let all: [Corner<'_>; 5] = [
        ("start", pos2(d, c.y(0.0)), knob::DELAY, None),
        ("peak", pos2(a, c.y(1.0)), knob::ATTACK, None),
        (
            "middle",
            pos2(m, c.y(c.middle)),
            knob::DECAY,
            Some(knob::MIDDLE),
        ),
        (
            "sustain corner",
            pos2(s, c.y(c.sustain)),
            knob::FALL,
            Some(knob::SUSTAIN),
        ),
        ("end", pos2(r, c.y(0.0)), knob::RELEASE, None),
    ];
    let begins = [c.rect.min.x, d, a, m, s];
    for (k, (what, at, long, high)) in all.into_iter().enumerate() {
        let id = desk.id(first + long).with("corner");
        let (resp, to) = desk.handle(ui, well, &format!("{name} {what}"), at, id);
        if let Some(to) = to {
            let mut values = vec![(first + long, time(k, begins[k], to.x))];
            if let Some(high) = high {
                values.push((first + high, level(to.y)));
            }
            desk.drag(ui, &resp, id, &values);
        }
        if resp.twice() {
            desk.reset(ui, first + long);
            intent::end_drag(ui, id);
        }
        desk.menu(&resp, first + long, Unit::Seconds);
    }
}

/// And between them: how bent what rises is, and what falls.
fn bends(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    well: &egui::Painter,
    c: &Corners,
    (first, name): (u32, &str),
) {
    let flat = (c.middle - 1.0).abs() < 0.08;
    let fall = if flat { 2 } else { 1 };
    for (stretch, what) in [(0, knob::RISES), (fall, knob::FALLS)] {
        let [a, b] = c.stretches()[stretch];
        let (wide, high) = (b.0 - a.0, (c.y(b.1) - c.y(a.1)).abs());
        // Where there is no line to take hold of there is a knob.
        if wide < 12.0 || high < 12.0 {
            continue;
        }
        let at = c.along(stretch, 0.4);
        let id = desk.id(first + what).with("bend");
        let reach = Rect::from_center_size(at, vec2(13.0, 13.0));
        let resp = ui.interact(reach, id, Sense::click_and_drag());
        let info = desk.info(first + what);
        a11y::slider(
            &resp,
            format!("{name} {}", ["rise", "fall"][stretch.min(1)]),
            desk.value(first + what).into(),
        );
        let lit = resp.hovered() || resp.dragged();
        let fill = match lit {
            true => desk.accent,
            false => Color32::TRANSPARENT,
        };
        well.circle(at, 3.0, fill, Stroke::new(1.2, desk.accent));
        if resp.dragged() {
            // The line goes the way the hand does.
            let up = if stretch == 0 { -1.0 } else { 1.0 };
            let fine = ui.input(|i| i.modifiers.shift);
            let by = up * resp.drag_delta().y / 60.0 * if fine { 0.15 } else { 1.0 };
            let to = (desk.value(first + what) + by).clamp(info.min, info.max);
            desk.drag(ui, &resp, id, &[(first + what, to)]);
        } else if resp.drag_stopped() {
            intent::end_drag(ui, id);
        }
        if resp.twice() {
            desk.reset(ui, first + what);
            intent::end_drag(ui, id);
        }
        desk.menu(&resp, first + what, Unit::Percent);
        resp.on_hover_text("Drag it up or down to bend the line");
    }
}
