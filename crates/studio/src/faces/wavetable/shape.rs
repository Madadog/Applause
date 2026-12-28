//! **What shapes the sound, and what is mixed in under it**: the two filters,
//! the sub and the noise, a tab each. The filters have one picture between them,
//! since the sound goes through both: the one that is open is bright, and either
//! can be dragged by its ring. Each tab is a chip like that of an envelope, since
//! what is under it can move something as well.

use applause_session::wavetable::filters::{response, Kind};
use applause_session::wavetable::params::{self, filter, hiss, side, sub, FILTERS};
use applause_session::wavetable::{dest, source, told};
use egui::{pos2, vec2, Align, Align2, Pos2, Rect, Sense, Stroke, Ui};

use super::super::controls::small;
use super::super::desk::{hz, Desk, Unit};
use super::super::places::*;
use super::super::plot::{self, Levels, Pitches};
use super::super::signal::Live;
use super::super::spectra;
use super::super::wires::{Wires, CHIP};
use super::State;
use crate::clicks::Twice as _;
use crate::{a11y, intent, theme};

/// The tabs, by the source each is.
const MADE: [usize; 4] = [
    source::FILTER,
    source::FILTER + 1,
    source::SUB,
    source::NOISE,
];
/// How wide they are together.
const TABS: f32 = 230.0;
/// The switch of each, or what stands at nothing while it is off.
const SWITCHES: [u32; 4] = [
    filter(0, side::KIND),
    filter(1, side::KIND),
    params::SUB + sub::ON,
    params::NOISE + hiss::ON,
];
/// How many places for a knob there are in a row.
const ACROSS: usize = 9;

fn is_on(desk: &Desk<'_, '_>, tab: usize) -> bool {
    desk.value(SWITCHES[tab]) >= 0.5
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &Live,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let inner = panel(ui, rect, "");
    let tabs = Rect::from_min_size(rect.min + vec2(EDGE - 2.0, 3.0), vec2(TABS, CHIP));
    state.shape = wires.tabs(desk, ui, tabs, &MADE, state.shape);
    match state.shape {
        n if n < FILTERS => {
            title(ui, rect, Align::Max, |ui| {
                list_after(desk, ui, SWITCHES[n], "kind", 128.0);
            });
            filters(desk, ui, inner, n, live, now, state, wires);
        }
        2 => mixed_in(desk, ui, rect, inner, params::SUB, wires),
        _ => mixed_in(desk, ui, rect, inner, params::NOISE, wires),
    }
}

/// Where the knobs of `rect` would be.
fn says_off(ui: &Ui, rect: Rect, said: &str) {
    let at = cell(rect, 0, 1).center();
    let ink = theme::text_dim();
    small(ui.painter(), at, Align2::CENTER_CENTER, said, ink);
}

// -- the filters --

#[allow(clippy::too_many_arguments)]
fn filters(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    n: usize,
    live: &Live,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let picture = over(rect);
    curves(desk, ui, picture, n, live, now, state, wires);
    if !is_on(desk, n) {
        let said = format!("Filter {} is off: pick a kind to turn it on", n + 1);
        says_off(ui, rect, &said);
        return;
    }
    let kind = Kind::at(desk.value(filter(n, side::KIND)));
    filter_knobs(desk, ui, rect, n, kind, wires);
    if (0..FILTERS).all(|n| is_on(desk, n)) {
        divide(ui, rect, cell(rect, ACROSS - 1, ACROSS).min.x);
        let series = (
            params::SERIES,
            "1 into 2",
            Unit::Percent,
            "How much of the first filter goes through the second: side by side at nothing, one after the other at the top",
        );
        knob(desk, ui, cell(rect, ACROSS - 1, ACROSS), &series, wires);
    }
}

fn filter_knobs(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    n: usize,
    kind: Kind,
    wires: &Wires<'_>,
) {
    let at = |what: u32| filter(n, what);
    // There is no room for the whole of the longest.
    let sharp = kind.resonance().to_lowercase().replace("resonance", "peak");
    let character = kind.character().map(str::to_lowercase);
    let share = Unit::Percent;
    let mut all = vec![
        (at(side::CUTOFF), "cutoff", Unit::Hz, ""),
        (
            at(side::RESONANCE),
            sharp.as_str(),
            share,
            "How sharp it is where it begins",
        ),
        (at(side::DRIVE), "drive", share, "How hard it is pushed"),
    ];
    if let Some(name) = &character {
        all.push((
            at(side::CHARACTER),
            name.as_str(),
            share,
            "What this filter has of its own",
        ));
    }
    let own = all.len();
    all.extend([
        (
            at(side::KEY_TRACK),
            "key",
            share,
            "How far it goes up with the key",
        ),
        (
            at(side::SPREAD),
            "spread",
            Unit::Octaves,
            "How far apart the two sides are tuned",
        ),
        (
            at(side::MIX),
            "mix",
            share,
            "How much of what goes in comes out as it was",
        ),
        (at(side::LEVEL), "level", Unit::Db, ""),
    ]);
    // What every filter has stands in the same places whatever this one is.
    for (k, one) in all.iter().enumerate() {
        let k = if k < own { k } else { k + 4 - own };
        knob(desk, ui, cell(rect, k, ACROSS), one, wires);
    }
}

/// How one of them is set: its kind, its cutoff, its resonance and what it has
/// of its own.
struct Set {
    kind: Kind,
    tuned: f32,
    sharp: f32,
    lean: f32,
}

impl Set {
    fn of(desk: &Desk<'_, '_>, n: usize) -> Self {
        let at = |what: u32| desk.value(filter(n, what));
        Self {
            kind: Kind::at(at(side::KIND)),
            tuned: at(side::CUTOFF),
            sharp: at(side::RESONANCE),
            lean: at(side::CHARACTER),
        }
    }
}

/// The picture they have between them.
struct Field {
    rect: Rect,
    across: Pitches,
    up: Levels,
}

impl Field {
    /// Where the ring of a filter is: as high as the resonance's knob is far
    /// round.
    fn spot(&self, set: &Set) -> Pos2 {
        let (low, high) = self.ends();
        let x = self.across.x(set.tuned);
        pos2(
            x.clamp(self.rect.min.x + 6.0, self.rect.max.x - 6.0),
            low + (high - low) * set.sharp,
        )
    }

    fn ends(&self) -> (f32, f32) {
        (self.rect.max.y - 9.0, self.rect.min.y + 9.0)
    }

    /// What filter `n` lets through of each pitch, set like this.
    fn line(&self, desk: &Desk<'_, '_>, n: usize, set: &Set) -> Vec<Pos2> {
        let mix = desk.value(filter(n, side::MIX));
        let level = desk.value(filter(n, side::LEVEL));
        // What is mixed in at the side is added as a level: the two are not
        // always in step, but they are where the filter lets everything through.
        let heard = |db: f32| {
            let wet = 10f32.powf(db / 20.0);
            20.0 * (1.0 - mix + mix * wet).max(1e-4).log10() + level
        };
        let fine = if set.kind.delays() { 1.0 } else { 2.0 };
        let xs = (0..=(self.rect.width() / fine) as usize).map(|k| k as f32 * fine);
        xs.map(|x| {
            let x = self.rect.min.x + x;
            let hz = self.across.hz(x);
            let db = response(set.kind, set.tuned, set.sharp, set.lean, hz);
            pos2(x, self.up.y(heard(db)))
        })
        .collect()
    }
}

/// What the filters let through, over what is coming out: `open` is the one
/// whose knobs are under it.
#[allow(clippy::too_many_arguments)]
fn curves(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    open: usize,
    live: &Live,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let resp = ui.interact(rect, desk.id_of("responses"), Sense::hover());
    a11y::button(&resp, format!("Filter {} response", open + 1));
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    let field = Field {
        rect,
        across: Pitches { rect },
        up: Levels {
            rect,
            top: 27.0,
            bottom: -48.0,
        },
    };
    let (across, up) = (&field.across, &field.up);
    well.hline(rect.x_range(), up.y(0.0), plot::rule());
    for hz in [100.0, 1_000.0, 10_000.0] {
        well.vline(across.x(hz), rect.y_range(), plot::rule());
    }
    spectra::draw(&well, live, across, &state.top.levels(across));
    let other = (0..FILTERS).find(|n| *n != open && is_on(desk, *n));
    if let Some(n) = other {
        let line = field.line(desk, n, &Set::of(desk, n));
        let ink = theme::text_dim().gamma_multiply(0.7);
        plot::fine_line(&well, line, Stroke::new(1.3, ink));
    }
    if is_on(desk, open) {
        opened(desk, &well, &field, open, now);
    }
    plot::rim(&well, rect);
    let cutoff = dest::filter(open, dest::CUTOFF);
    wires.places(desk, ui, rect, &[(cutoff, "cutoff")]);
    // The one that is open last, to be on top where they are at one place.
    for n in other.into_iter().chain(is_on(desk, open).then_some(open)) {
        if ring(desk, ui, &well, &field, n) {
            state.shape = n;
        }
    }
}

/// The one whose knobs are under it: as it is set, and as something has moved
/// it.
fn opened(desk: &Desk<'_, '_>, well: &egui::Painter, field: &Field, n: usize, now: Option<&[f32]>) {
    let set = Set::of(desk, n);
    let is = now.map(|r| {
        let [tuned, sharp, lean] = [0, 1, 2].map(|k| r[told::FILTER + 3 * n + k]);
        Set {
            kind: set.kind,
            tuned,
            sharp,
            lean,
        }
    });
    let is = is.filter(|is| {
        (is.tuned / set.tuned - 1.0).abs() > 0.01
            || (is.sharp - set.sharp).abs() > 0.01
            || (is.lean - set.lean).abs() > 0.01
    });
    let accent = desk.accent;
    let faint = Stroke::new(1.0, accent.gamma_multiply(0.45));
    let spread = desk.value(filter(n, side::SPREAD));
    let side = |by: f32| Set {
        tuned: set.tuned * (by * spread).exp2(),
        ..set
    };
    let line = match is {
        Some(is) => {
            plot::fine_line(well, field.line(desk, n, &set), faint);
            field.line(desk, n, &is)
        }
        None if spread.abs() > 0.01 => {
            plot::fine_line(well, field.line(desk, n, &side(0.5)), faint);
            field.line(desk, n, &side(-0.5))
        }
        None => field.line(desk, n, &set),
    };
    plot::area(well, &line, field.rect.max.y, accent.gamma_multiply(0.09));
    plot::fine_line(well, line, Stroke::new(1.8, accent));
}

/// What a filter is taken hold of by: along for the cutoff and up for the
/// resonance. Whether it was.
fn ring(desk: &mut Desk<'_, '_>, ui: &Ui, well: &egui::Painter, field: &Field, n: usize) -> bool {
    let at = |what: u32| filter(n, what);
    let rect = field.rect;
    let spot = field.spot(&Set::of(desk, n));
    let id = desk.id(at(side::CUTOFF)).with("node");
    let (resp, to) = desk.handle(ui, well, &format!("Filter {} node", n + 1), spot, id);
    if let Some(to) = to {
        let pitch = desk.info(at(side::CUTOFF));
        let tuned = field.across.hz(to.x).clamp(pitch.min, pitch.max);
        let mut values = vec![(at(side::CUTOFF), tuned)];
        // Along only, until it is clearly moved up or down.
        if (to.y - spot.y).abs() > 0.25 {
            let (low, high) = field.ends();
            let sharp = ((to.y - low) / (high - low)).clamp(0.0, 1.0);
            values.push((at(side::RESONANCE), sharp));
        }
        desk.drag(ui, &resp, id, &values);
        let (align, aside) = match spot.x > rect.max.x - 70.0 {
            true => (Align2::RIGHT_CENTER, -11.0),
            false => (Align2::LEFT_CENTER, 11.0),
        };
        let beside = spot + vec2(aside, 0.0);
        small(well, beside, align, &hz(tuned), theme::text());
    }
    if resp.twice() {
        let rest = [at(side::CUTOFF), at(side::RESONANCE)];
        desk.set(&rest.map(|k| (k, desk.info(k).default)));
        intent::end_drag(ui, id);
    }
    let taken = resp.clicked() || resp.dragged();
    resp.on_hover_text(format!(
        "Filter {}: drag it along for the cutoff, up for how sharp it is",
        n + 1
    ));
    taken
}

// -- the sub and the noise --

/// The sub or the noise, whichever has its knobs from `first` on.
fn mixed_in(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    whole: Rect,
    rect: Rect,
    first: u32,
    wires: &Wires<'_>,
) {
    let on = desk.is_on(first + sub::ON);
    let is_sub = first == params::SUB;
    let from = if is_sub { source::SUB } else { source::NOISE };
    let there = on || wires.uses(from);
    title(ui, whole, Align::Max, |ui| {
        desk.switch(ui, first + sub::ON, "On");
        if is_sub && there {
            ui.add_space(4.0);
            list_after(desk, ui, first + sub::OCTAVE, "octave", 44.0);
            list_after(desk, ui, first + sub::WAVE, "wave", 74.0);
        }
    });
    let was = desk.dim;
    desk.dim = !there;
    under_picture(desk, ui, over(rect), first);
    desk.dim = was;
    if !on {
        let said = match (is_sub, there) {
            (_, true) => "It only moves others: turn it on to hear it as well",
            (true, _) => "The sub is off: one plain wave, up to three octaves under the note",
            (false, _) => "The noise is off",
        };
        says_off(ui, rect, said);
        if there && !is_sub {
            let about = "Dark to the left, bright to the right, all alike in the middle";
            let colour = (first + hiss::COLOUR, "colour", Unit::Percent, about);
            knob(desk, ui, cell(rect, 0, ACROSS), &colour, wires);
        }
        return;
    }
    let share = Unit::Percent;
    let mut all: Vec<Knob<'_>> = vec![
        (first + sub::LEVEL, "level", share, ""),
        (
            first + sub::PAN,
            "pan",
            share,
            "Where it is heard, from left to right",
        ),
    ];
    if !is_sub {
        all.push((
            first + hiss::COLOUR,
            "colour",
            share,
            "Dark to the left, bright to the right, all alike in the middle",
        ));
        all.push((
            first + hiss::WIDTH,
            "width",
            share,
            "The same on both sides, or two of them",
        ));
    }
    if is_on(desk, 1) {
        all.push((
            first + sub::TO,
            "to filter 2",
            share,
            "All of it to the first filter, or all of it to the second",
        ));
    }
    if (0..FILTERS).any(|n| is_on(desk, n)) {
        all.push((
            first + sub::PAST,
            "unfiltered",
            share,
            "How much of it goes past the filters",
        ));
    }
    for (k, one) in all.iter().enumerate() {
        knob(desk, ui, cell(rect, k, ACROSS), one, wires);
    }
}

/// Two turns of the sub, or what the noise has of each pitch.
fn under_picture(desk: &Desk<'_, '_>, ui: &Ui, rect: Rect, first: u32) {
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    let ink = faded(desk.accent, desk.dim);
    let line: Vec<Pos2> = if first == params::SUB {
        well.hline(rect.x_range(), rect.center().y, plot::rule());
        let wave = desk.value(first + sub::WAVE) as usize;
        let at = |x: f32| {
            let x = x - x.floor();
            match wave {
                0 => (std::f32::consts::TAU * x).sin(),
                1 => 1.0 - 4.0 * ((x + 0.25).fract() - 0.5).abs(),
                2 => 1.0 - 2.0 * x,
                3 => 1.0 - 2.0 * f32::from(u8::from(x >= 0.5)),
                _ => 1.0 - 2.0 * f32::from(u8::from(x >= 0.25)),
            }
        };
        let many = rect.width() as usize;
        let point = |k: usize| {
            let x = k as f32 / many as f32;
            let y = rect.center().y - 0.36 * rect.height() * at(2.0 * x + 0.02);
            pos2(rect.min.x + x * rect.width(), y)
        };
        (0..=many).map(point).collect()
    } else {
        // Up or down by so much for each octave from a thousand.
        let lean = 6.0 * desk.value(first + hiss::COLOUR);
        let across = Pitches { rect };
        let up = Levels::either(rect, 40.0);
        let point = |k: usize| {
            let x = rect.min.x + k as f32 * 4.0;
            let octaves = (across.hz(x) / 1_000.0).log2();
            pos2(
                x,
                up.y(lean * octaves)
                    .clamp(rect.min.y + 3.0, rect.max.y - 2.0),
            )
        };
        (0..=(rect.width() / 4.0) as usize).map(point).collect()
    };
    plot::fine_line(&well, line, Stroke::new(1.6, ink));
    plot::rim(&well, rect);
}
