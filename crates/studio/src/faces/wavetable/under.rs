//! **What is under the oscillators**: the filters, the envelopes, the LFOs, the
//! sub and the noise, and how it is played, a page each; and beside them,
//! whatever the page, what comes out and the four macros.

use applause_session::wavetable::filters::{response, Kind};
use applause_session::wavetable::lfo::{shapes, Wave};
use applause_session::wavetable::own::Own;
use applause_session::wavetable::params::{self, envelope, filter, hiss, lfo, side, sub, turns};
use applause_session::wavetable::params::{ENVS, FILTERS, LFOS, MACROS};
use applause_session::wavetable::{dest, told};
use egui::{pos2, vec2, Align, Align2, Pos2, Rect, Sense, Stroke, Ui};

use super::super::controls::small;
use super::super::desk::{hz, Desk, Unit};
use super::super::plot::{self, Levels, Pitches};
use super::super::signal::{Heard, Live};
use super::super::wires::Wires;
use super::super::{envelopes, spectra};
use super::drawing::{self, Edit, Look, GRIDS};
use super::places::*;
use super::State;
use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::{a11y, intent, theme};

pub const PAGES: [&str; 5] = ["Filters", "Envelopes", "LFOs", "Sub and noise", "Playing"];

/// What comes out has this much of the row.
const OUTPUT: f32 = 232.0;

#[allow(clippy::too_many_arguments)]
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &Live,
    now: Option<&[f32]>,
    own: &Own,
    state: &mut State,
    heard: &Heard,
    wires: &Wires<'_>,
) {
    let [pages, output] = split(rect, [rect.width() - OUTPUT - GAP, 0.0]);
    let inner = panel(ui, pages, "");
    title(ui, pages, Align::Min, |ui| {
        tabs(desk, ui, "", &PAGES, &mut state.under)
    });
    match state.under {
        0 => filters(desk, ui, inner, live, now, state, heard, wires),
        1 => envelopes_page(desk, ui, pages, inner, now, state, wires),
        2 => lfos(desk, ui, pages, inner, now, own, state, wires),
        3 => low_ones(desk, ui, inner, wires),
        _ => playing(desk, ui, pages, inner, own, now, state, wires),
    }
    out(desk, ui, output, live, now, state, heard, wires);
}

// -- the filters --

#[allow(clippy::too_many_arguments)]
fn filters(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &Live,
    now: Option<&[f32]>,
    state: &State,
    heard: &Heard,
    wires: &Wires<'_>,
) {
    let wide = (rect.width() - CELL.x - 2.0 * GAP) * 0.5;
    let [first, between, second] = split(rect, [wide, CELL.x, 0.0]);
    for (n, rect) in [first, second].into_iter().enumerate() {
        let on = desk.value(filter(n, side::KIND)) >= 0.5;
        let kind = Kind::at(desk.value(filter(n, side::KIND)));
        let line = Rect::from_min_size(rect.min, vec2(rect.width(), 19.0));
        row(ui, line, Align::Min, |ui| {
            list(
                desk,
                ui,
                filter(n, side::KIND),
                &format!("Filter {}", n + 1),
                150.0,
            );
        });
        let was = desk.dim;
        desk.dim = !on;
        let picture = Rect::from_min_max(pos2(rect.min.x, line.max.y + 3.0), over(rect).max);
        curve(desk, ui, picture, n, kind, live, now, state, heard, wires);
        filter_knobs(desk, ui, rect, n, kind, wires);
        desk.dim = was;
    }
    let both = (0..FILTERS).all(|n| desk.value(filter(n, side::KIND)) >= 0.5);
    let was = desk.dim;
    desk.dim = !both;
    way_through(desk, ui, over(between));
    let series = (
        params::SERIES,
        "1 into 2",
        Unit::Percent,
        "How much of the first filter goes through the second, and not past it",
    );
    knob(desk, ui, cell(between, 0, 1), &series, wires);
    desk.dim = was;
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
    let sharp = kind.resonance().to_lowercase().replace("resonance", "reso");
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
    knobs(desk, ui, rect, &all, wires);
}

/// How the two stand to one another.
fn way_through(desk: &Desk<'_, '_>, ui: &Ui, rect: Rect) {
    let series = desk.value(params::SERIES);
    let p = ui.painter();
    let ink = |much: f32| {
        let ink = theme::text_dim().lerp_to_gamma(desk.accent, much);
        faded(ink.gamma_multiply(0.25 + 0.75 * much), desk.dim)
    };
    let middle = rect.center();
    let one = Rect::from_center_size(middle - vec2(0.0, 22.0), vec2(18.0, 15.0));
    let two = Rect::from_center_size(middle + vec2(0.0, 22.0), vec2(18.0, 15.0));
    let line = |much: f32| Stroke::new(1.5, ink(much));
    p.line_segment([one.center_bottom(), two.center_top()], line(series));
    p.line_segment(
        [one.right_center(), pos2(rect.max.x - 2.0, one.center().y)],
        line(1.0 - series),
    );
    p.line_segment(
        [two.right_center(), pos2(rect.max.x - 2.0, two.center().y)],
        line(1.0),
    );
    for (box_, name) in [(one, "1"), (two, "2")] {
        p.rect_filled(box_, 3.0, theme::slot());
        let ink = faded(theme::text(), desk.dim);
        small(p, box_.center(), Align2::CENTER_CENTER, name, ink);
    }
}

/// What a filter lets through, over what is coming out; the ring on it is
/// dragged along for the cutoff and up for the resonance.
#[allow(clippy::too_many_arguments)]
fn curve(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    n: usize,
    kind: Kind,
    live: &Live,
    now: Option<&[f32]>,
    state: &State,
    heard: &Heard,
    wires: &Wires<'_>,
) {
    let _ = heard;
    let at = |what: u32| filter(n, what);
    let [tuned, sharp, lean] =
        [side::CUTOFF, side::RESONANCE, side::CHARACTER].map(|k| desk.value(at(k)));
    let resp = ui.interact(rect, desk.id_of(("response", n)), Sense::hover());
    a11y::button(&resp, format!("Filter {} response", n + 1));
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    let across = Pitches { rect };
    let up = Levels {
        rect,
        top: 27.0,
        bottom: -48.0,
    };
    well.hline(rect.x_range(), up.y(0.0), plot::rule());
    for hz in [100.0, 1_000.0, 10_000.0] {
        well.vline(across.x(hz), rect.y_range(), plot::rule());
    }
    if kind == Kind::Off {
        let ink = theme::text_dim();
        small(
            &well,
            rect.center(),
            Align2::CENTER_CENTER,
            "Off: pick a kind above",
            ink,
        );
        plot::rim(&well, rect);
        return;
    }
    spectra::draw(&well, live, &across, &state.top.levels(&across));
    let mix = desk.value(at(side::MIX));
    let level = desk.value(at(side::LEVEL));
    // What is mixed in at the side is added as a level: the two are not always
    // in step, but they are where the filter lets everything through.
    let heard_of = |db: f32| {
        let wet = 10f32.powf(db / 20.0);
        20.0 * (1.0 - mix + mix * wet).max(1e-4).log10() + level
    };
    let fine = if kind.delays() { 1.0 } else { 2.0 };
    let draw = |tuned: f32, sharp: f32, lean: f32| -> Vec<Pos2> {
        let xs = (0..=(rect.width() / fine) as usize).map(|k| rect.min.x + k as f32 * fine);
        xs.map(|x| {
            let db = response(kind, tuned, sharp, lean, across.hz(x));
            pos2(x, up.y(heard_of(db)))
        })
        .collect()
    };
    let is = now.map(|r| [0, 1, 2].map(|k| r[told::FILTER + 3 * n + k]));
    let is = is.filter(|[c, s, l]| {
        (c / tuned - 1.0).abs() > 0.01 || (s - sharp).abs() > 0.01 || (l - lean).abs() > 0.01
    });
    let accent = desk.accent;
    let faint = Stroke::new(1.0, accent.gamma_multiply(0.45));
    let spread = desk.value(at(side::SPREAD));
    let line = match is {
        Some([c, s, l]) => {
            plot::fine_line(&well, draw(tuned, sharp, lean), faint);
            draw(c, s, l)
        }
        None if spread.abs() > 0.01 => {
            plot::fine_line(
                &well,
                draw(tuned * (0.5 * spread).exp2(), sharp, lean),
                faint,
            );
            draw(tuned * (-0.5 * spread).exp2(), sharp, lean)
        }
        None => draw(tuned, sharp, lean),
    };
    plot::area(&well, &line, rect.max.y, accent.gamma_multiply(0.09));
    plot::fine_line(&well, line, Stroke::new(1.8, accent));
    plot::rim(&well, rect);

    // The ring is as high as the resonance's knob is far round.
    let (low, high) = (rect.max.y - 9.0, rect.min.y + 9.0);
    let spot = pos2(
        across.x(tuned).clamp(rect.min.x + 6.0, rect.max.x - 6.0),
        low + (high - low) * sharp,
    );
    let id = desk.id(at(side::CUTOFF)).with("node");
    let (resp, to) = desk.handle(ui, &well, &format!("Filter {} node", n + 1), spot, id);
    if let Some(to) = to {
        let pitch = desk.info(at(side::CUTOFF));
        let tuned = across.hz(to.x).clamp(pitch.min, pitch.max);
        let mut values = vec![(at(side::CUTOFF), tuned)];
        // Along only, until it is clearly moved up or down.
        if (to.y - spot.y).abs() > 0.25 {
            values.push((
                at(side::RESONANCE),
                ((to.y - low) / (high - low)).clamp(0.0, 1.0),
            ));
        }
        desk.drag(ui, &resp, id, &values);
        let (align, aside) = match spot.x > rect.max.x - 70.0 {
            true => (Align2::RIGHT_CENTER, -11.0),
            false => (Align2::LEFT_CENTER, 11.0),
        };
        small(
            &well,
            spot + vec2(aside, 0.0),
            align,
            &hz(tuned),
            theme::text(),
        );
    }
    if resp.twice() {
        let rest = [at(side::CUTOFF), at(side::RESONANCE)];
        desk.set(&rest.map(|k| (k, desk.info(k).default)));
        intent::end_drag(ui, id);
    }
    wires.catch(
        desk,
        ui,
        &resp,
        Some((spot, 9.0)),
        dest::filter(n, dest::CUTOFF),
    );
    resp.on_hover_text("Drag it along for the cutoff, up for how sharp it is");
}

// -- the envelopes --

fn envelopes_page(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    whole: Rect,
    inner: Rect,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    title(ui, whole, Align::Max, |ui| {
        tabs(desk, ui, "Envelope", &["1", "2", "3", "4"], &mut state.env);
        small_words(
            ui,
            if state.env == 0 {
                "how loud the note is"
            } else {
                "for whatever it is led to"
            },
        );
    });
    let n = state.env;
    let first = envelope(n);
    let at = now.map(|r| [0, 1, 2].map(|k| r[told::ENV + 3 * n + k]));
    let others = (0..ENVS).filter(|k| *k != n).map(envelope);
    let name = format!("Envelope {}", n + 1);
    envelopes::show(desk, ui, over(inner), (first, &name), others, at);
    nine(desk, ui, inner, first, wires);
}

/// The nine knobs of an envelope.
fn nine(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, first: u32, wires: &Wires<'_>) {
    use applause_session::parts::env::knob as env;
    let all = [
        (
            first + env::DELAY,
            "delay",
            Unit::Length,
            "How long before it begins",
        ),
        (
            first + env::ATTACK,
            "attack",
            Unit::Seconds,
            "How long it takes to the top",
        ),
        (
            first + env::DECAY,
            "decay",
            Unit::Seconds,
            "And from there to the middle",
        ),
        (
            first + env::MIDDLE,
            "middle",
            Unit::Percent,
            "Where the fast fall turns into the slow one",
        ),
        (
            first + env::FALL,
            "fall",
            Unit::Seconds,
            "How long the slow one takes",
        ),
        (
            first + env::SUSTAIN,
            "sustain",
            Unit::Percent,
            "Where it stays while the key is down",
        ),
        (
            first + env::RELEASE,
            "release",
            Unit::Seconds,
            "How long it takes to nothing, let go",
        ),
        (
            first + env::RISES,
            "rises",
            Unit::Percent,
            "How the way up is bent",
        ),
        (
            first + env::FALLS,
            "falls",
            Unit::Percent,
            "And the ways down",
        ),
    ];
    knobs(desk, ui, rect, &all, wires);
}

/// A few words in a title.
fn small_words(ui: &mut Ui, text: &str) {
    let text = egui::RichText::new(text).size(super::super::controls::NAME);
    ui.label(text.color(theme::text_dim()));
}

// -- the LFOs --

#[allow(clippy::too_many_arguments)]
fn lfos(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    whole: Rect,
    inner: Rect,
    now: Option<&[f32]>,
    own: &Own,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let n = state.lfo;
    let at = |what: u32| lfo(n) + what;
    let wave = Wave::at(desk.value(at(turns::WAVE)));
    title(ui, whole, Align::Max, |ui| {
        tabs(desk, ui, "LFO", &["1", "2", "3", "4"], &mut state.lfo);
    });
    let n = state.lfo.min(LFOS - 1);
    let [left, right] = split(inner, [352.0, 0.0]);
    let line = Rect::from_min_size(left.min, vec2(left.width(), 19.0));
    let mut begin = None;
    row(ui, line, Align::Min, |ui| {
        list(desk, ui, at(turns::WAVE), "wave", 76.0);
        let id = desk.id_of(("shapes", n));
        let resp = desk.press(
            ui,
            id,
            "Begin with…",
            "Begin the drawing with a shape",
            false,
        );
        egui::Popup::menu(&resp).show(|ui| {
            for (name, drawn) in shapes() {
                if ui.button(name).clicked() {
                    begin = Some(drawn);
                    ui.close();
                }
            }
        });
        grid(desk, ui, "LFO", state);
    });
    let picture = Rect::from_min_max(pos2(left.min.x, line.max.y + 3.0), left.max);
    let drawn = drawing::like(wave, &own.lfos[n]);
    let spot = now.map(|r| {
        let (x, y) = (r[told::TURN + n], r[told::LFO + n]);
        let both = desk.value(at(turns::GOES)) < 0.5;
        pos2(x, if both { 0.5 + 0.5 * y } else { y })
    });
    let look = Look {
        name: &format!("LFO {}", n + 1),
        drawn: &drawn,
        open: wave == Wave::Drawn,
        grid: GRIDS[state.grid],
        steps: state.steps,
        both_ways: desk.value(at(turns::GOES)) < 0.5,
        now: spot.filter(|_| !wave.is_chance()),
    };
    let edit = drawing::show(desk, ui, picture, &look);
    let edit = begin.map(Edit::Once).or(edit);
    put(
        desk,
        ui,
        state,
        own,
        edit,
        &[(at(turns::WAVE), 0.0)],
        |own, d| own.lfos[n] = d,
    );

    let line = |k: f32, high: f32| {
        let min = right.min + vec2(0.0, k);
        Rect::from_min_size(min, vec2(right.width(), high))
    };
    row(ui, line(0.0, 19.0), Align::Min, |ui| {
        list(desk, ui, at(turns::RUNS), "begins with", 76.0);
        list(desk, ui, at(turns::GOES), "goes", 72.0);
    });
    let synced = desk.is_on(at(turns::SYNC));
    row(ui, line(25.0, 20.0), Align::Min, |ui| {
        desk.switch(ui, at(turns::SYNC), "In time with the song");
        let was = desk.dim;
        desk.dim |= !synced;
        list(desk, ui, at(turns::DIVISION), "once in", 62.0);
        desk.dim = was;
    });
    let hint = match wave == Wave::Drawn {
        true => "Double-click for a point or to take one away; drag a ring to bend",
        false => "Double-click in it, and it is a drawing to go on from",
    };
    let place = pos2(right.min.x + 1.0, right.min.y + 62.0);
    small(
        ui.painter(),
        place,
        Align2::LEFT_CENTER,
        hint,
        theme::text_dim(),
    );
    knobs(
        desk,
        ui,
        right,
        &[
            (
                at(turns::RATE),
                if synced { "(rate)" } else { "rate" },
                Unit::Hz,
                "How often it goes round, where it is not in time with the song",
            ),
            (
                at(turns::PHASE),
                "phase",
                Unit::Percent,
                "Where in it a note begins",
            ),
            (
                at(turns::SMOOTH),
                "smooth",
                Unit::Length,
                "How long it takes over a jump",
            ),
            (
                at(turns::DELAY),
                "delay",
                Unit::Length,
                "How long before it begins",
            ),
            (
                at(turns::FADE),
                "fade in",
                Unit::Length,
                "And how long it takes to be all there",
            ),
        ],
        wires,
    );
}

/// By what a drawing is ruled, and whether it is drawn in steps.
fn grid(desk: &Desk<'_, '_>, ui: &mut Ui, whose: &str, state: &mut State) {
    let named = |k: usize| match GRIDS[k] {
        0 => "free".to_owned(),
        n => format!("in {n}"),
    };
    let mut to = state.grid;
    let said = named(to);
    let list = egui::ComboBox::from_id_salt(desk.id_of(("grid", whose.to_owned())))
        .selected_text(egui::RichText::new(&said).size(super::super::controls::VALUE))
        .width(48.0)
        .show_ui(ui, |ui| {
            for k in 0..GRIDS.len() {
                ui.selectable_value(&mut to, k, named(k));
            }
        });
    super::super::retro::named(&list.response, &format!("{whose} grid"), &said);
    state.grid = to;
    let id = desk.id_of(("steps", whose.to_owned()));
    let said = format!("Draw the {whose} in steps");
    if desk.press(ui, id, "Steps", &said, state.steps).clicked() {
        state.steps = !state.steps;
    }
}

/// Make what was drawn part of the sound, as one thing to undo.
fn put(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    state: &mut State,
    own: &Own,
    edit: Option<Edit>,
    turned: &[(u32, f32)],
    set: impl FnOnce(&mut Own, applause_session::wavetable::lfo::Drawn),
) {
    let Some(edit) = edit else { return };
    let mut new = own.clone();
    match edit {
        Edit::Stroke(resp, id, drawn) => {
            set(&mut new, drawn);
            let command = state.kept.put(desk, new, turned);
            desk.out.extend(intent::drag(ui, &resp, id, |_| command));
        }
        Edit::Once(drawn) => {
            set(&mut new, drawn);
            let command = state.kept.put(desk, new, turned);
            desk.out.push(Intent::Command(vec![command]));
        }
    }
}

// -- the sub and the noise --

fn low_ones(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, wires: &Wires<'_>) {
    let [left, right] = split(rect, [(rect.width() - GAP) * 0.5, 0.0]);
    for (first, rect, name) in [(params::SUB, left, "Sub"), (params::NOISE, right, "Noise")] {
        let line = Rect::from_min_size(rect.min, vec2(rect.width(), 22.0));
        let was = desk.dim;
        let on = desk.is_on(first + sub::ON);
        row(ui, line, Align::Min, |ui| {
            desk.switch(ui, first + sub::ON, name);
            desk.dim = !on;
            if first == params::SUB {
                list(desk, ui, first + sub::WAVE, "wave", 74.0);
                list(desk, ui, first + sub::OCTAVE, "octave", 44.0);
            }
        });
        desk.dim = !on;
        let picture = Rect::from_min_max(pos2(rect.min.x, line.max.y + 3.0), over(rect).max);
        under_picture(desk, ui, picture, first);
        let share = Unit::Percent;
        let mut all: Vec<Knob<'_>> = Vec::new();
        if first == params::NOISE {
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
        all.extend([
            (first + sub::LEVEL, "level", share, ""),
            (
                first + sub::PAN,
                "pan",
                share,
                "Where it is heard, from left to right",
            ),
            (
                first + sub::TO,
                "to filter 2",
                share,
                "All of it to the first filter, or all of it to the second",
            ),
            (
                first + sub::PAST,
                "past both",
                share,
                "How much of it goes past the filters",
            ),
        ]);
        knobs(desk, ui, rect, &all, wires);
        desk.dim = was;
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

// -- how it is played --

#[allow(clippy::too_many_arguments)]
fn playing(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    whole: Rect,
    rect: Rect,
    own: &Own,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let [left, right] = split(rect, [rect.width() - 216.0, 0.0]);
    title(ui, whole, Align::Max, |ui| {
        small_words(ui, "Key curve: how far up each key is")
    });
    let line = Rect::from_min_size(left.min, vec2(left.width(), 22.0));
    row(ui, line, Align::Min, |ui| {
        desk.pills(ui, params::PLAY, &params::PLAYS);
        ui.add_space(8.0);
        named(desk, ui, params::QUALITY, "quality");
        desk.pills(ui, params::QUALITY, &params::QUALITIES);
    });
    let rate = match desk.value(params::QUALITY) as usize {
        0 => "Worked out at the song's own rate: the least work, and the most whistling from what is bent hard",
        1 => "Worked out at twice the song's rate",
        _ => "Worked out at four times the song's rate: for what is pushed or bent hard",
    };
    let at = pos2(left.min.x + 2.0, line.max.y + 13.0);
    small(
        ui.painter(),
        at,
        Align2::LEFT_CENTER,
        rate,
        theme::text_dim(),
    );
    let all = [
        (
            params::MOST_VOICES,
            "voices",
            Unit::Plain,
            "How many notes there can be at once",
        ),
        (
            params::GLIDE,
            "glide",
            Unit::Length,
            "How long it takes from one note to the next",
        ),
        (
            params::BEND,
            "bend",
            Unit::Semis,
            "How far the wheel bends a note",
        ),
        (params::TRANSPOSE, "transpose", Unit::Semis, ""),
        (params::TUNE, "tune", Unit::Cents, ""),
        (
            params::VIBRATO,
            "vibrato",
            Unit::Tune,
            "How far, in semitones",
        ),
        (
            params::VIBRATO_RATE,
            "how fast",
            Unit::Hz,
            "How fast the vibrato is",
        ),
        (
            params::DRIFT,
            "drift",
            Unit::Percent,
            "How far each note is out of tune by itself, as in an old machine",
        ),
        (
            params::VELOCITY,
            "velocity",
            Unit::Percent,
            "How much softer a soft note is",
        ),
    ];
    knobs(desk, ui, left, &all, wires);
    let key = now.map(|r| {
        let x = (r[told::TONE] / 127.0).clamp(0.0, 1.0);
        pos2(x, own.key.at(x))
    });
    let look = Look {
        name: "Key curve",
        drawn: &own.key,
        open: true,
        grid: GRIDS[state.grid],
        steps: state.steps,
        both_ways: false,
        now: key,
    };
    let edit = drawing::show(desk, ui, right, &look);
    put(desk, ui, state, own, edit, &[], |own, d| own.key = d);
}

// -- what comes out --

#[allow(clippy::too_many_arguments)]
fn out(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &Live,
    now: Option<&[f32]>,
    state: &mut State,
    heard: &Heard,
    wires: &Wires<'_>,
) {
    let inner = panel(ui, rect, "Output");
    title(ui, rect, Align::Max, |ui| {
        let mut open = usize::from(!state.wave);
        tabs(desk, ui, "Output as a", &["Wave", "Spectrum"], &mut open);
        state.wave = open == 0;
        if let Some(r) = now {
            let notes = r[told::VOICES];
            let s = if notes == 1.0 { "" } else { "s" };
            small_words(ui, &format!("{notes:.0} note{s}"));
        }
    });
    let picture = over(inner);
    let resp = ui.interact(picture, desk.id_of("what comes out"), Sense::hover());
    a11y::button(&resp, "What comes out");
    let well = ui.painter_at(picture);
    match state.wave {
        true => {
            let pitch = now.map(|r| 440.0 * ((r[told::TONE] - 69.0) / 12.0).exp2());
            state.scope.show(&well, picture, live, heard, pitch);
        }
        false => {
            plot::sink(&well, picture);
            let across = Pitches { rect: picture };
            across.grid(&well);
            spectra::draw(&well, live, &across, &state.top.levels(&across));
            plot::rim(&well, picture);
        }
    }
    let mut all: Vec<Knob<'_>> = Vec::new();
    let names = ["macro 1", "macro 2", "macro 3", "macro 4"];
    for (n, name) in names.into_iter().enumerate().take(MACROS) {
        all.push((
            params::macro_at(n),
            name,
            Unit::Percent,
            "Moves whatever its chip is led to",
        ));
    }
    all.push((params::VOLUME, "volume", Unit::Db, ""));
    knobs(desk, ui, inner, &all, wires);
}
