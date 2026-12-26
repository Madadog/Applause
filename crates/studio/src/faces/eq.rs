//! **The equalizer's face** — mixing with your eyes.
//!
//! The sound is behind the curve: filled in, what comes out; as a line, what
//! went in. The bands are on the curve and are moved there:
//!
//! * drag a node for its frequency and its gain (for a shape without a gain,
//!   its Q), slower with Shift; the wheel or a pinch is its Q;
//! * double-click where there is nothing to put a band there, on a node to
//!   take it away, or Delete for the one that is picked;
//! * hold Alt over a node to hear only what it is on;
//! * the right button has its shape, its slope and what it works on.
//!
//! # Two tracks at once
//!
//! Another track's sound can be laid over this one's. Where both are strong at
//! the same frequencies one hides the other, and the picture marks it
//! ([`collisions`]). Clicking a mark makes room: a band there that comes down
//! only while the other track sounds there, keyed from it.

use applause_model::ids::TrackId;
use applause_model::plugin::PluginCommand;
use applause_session::effects::eq::{
    param, Band, Field, Kind, Place, Response, Settings, BANDS, SLOPES,
};
use applause_session::spectrum::{self, Follow};
use applause_session::Point;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, Pos2, Rect, Sense, Stroke, Ui};
use serde::{Deserialize, Serialize};

use super::controls::{small, wheel};
use super::desk::{hz, Desk, Unit};
use super::plot::{self, Levels, Pitches};
use super::signal::{Heard, Live};
use super::{ink, spectra, GAP};
use crate::clicks::Twice as _;
use crate::intent::{self, Intent};
use crate::theme;
use crate::visualiser::analyst::COLUMNS;

pub const WIDTH: f32 = 760.0;
const PICTURE: f32 = 318.0;
/// The keyboard along the bottom, with the names of its notes.
const KEYS: f32 = 12.0;
const NOTES: f32 = 13.0;
/// How near a node the pointer must be to have it, and how big one is.
const REACH: f32 = 13.0;
const NODE: f32 = 8.0;
/// How long the spectrum is averaged, in seconds.
const TAU: f32 = 0.22;

/// How the picture is drawn, on this machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    /// How many dB of gain the picture is high, either way.
    pub span: f32,
    /// Draw how high the sound has been lately.
    pub peaks: bool,
}

impl Default for Looks {
    fn default() -> Self {
        Self {
            span: 18.0,
            peaks: false,
        }
    }
}

const SPANS: [f32; 4] = [6.0, 12.0, 18.0, 30.0];

/// What is being done with the picture.
#[derive(Default)]
pub struct State {
    /// The band whose controls are under the picture.
    pub picked: Option<usize>,
    /// The band being dragged, and where its node was when it was taken.
    held: Option<(usize, Pos2)>,
    /// The band the menu is about, or where it was opened if on none.
    menu: Option<usize>,
    /// Another track's sound, laid over this one's.
    pub beside: Option<TrackId>,
    /// The dB at the top of the sound.
    top: spectra::Top,
    /// Both tracks over a few seconds, for telling where they collide.
    slow: [Follow; 2],
    at: u64,
    curves: Curves,
}

/// Each band's curve and the sum, worked out again only for what has changed.
#[derive(Default)]
struct Curves {
    of: Vec<(Band, f32)>,
    rate: f32,
    bands: Vec<Vec<f32>>,
    sum: Vec<f32>,
}

impl Curves {
    fn settle(&mut self, set: &Settings, moved: &[f32; BANDS], rate: f32) {
        if self.bands.len() != BANDS || rate != self.rate {
            self.rate = rate;
            self.bands = vec![Vec::new(); BANDS];
            self.of.clear();
        }
        let mut new = self.sum.is_empty();
        for (n, band) in set.bands.iter().enumerate() {
            let now = (*band, moved[n]);
            if self.of.get(n) == Some(&now) {
                continue;
            }
            new = true;
            match self.of.get_mut(n) {
                Some(of) => *of = now,
                None => self.of.push(now),
            }
            let curve = &mut self.bands[n];
            curve.clear();
            if band.on {
                let response = Response::of(band, moved[n], rate);
                curve.extend((0..COLUMNS).map(|c| response.at(Pitches::column_hz(c))));
            }
        }
        if new {
            self.sum.clear();
            self.sum.resize(COLUMNS, 0.0);
            for curve in &self.bands {
                for (sum, x) in self.sum.iter_mut().zip(curve) {
                    *sum += x;
                }
            }
        }
    }
}

/// What the equalizer has over its picture: what is laid beside it and how it
/// is drawn.
pub fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let eq = &mut state.eq;
    let small = |s: &str| egui::RichText::new(s).size(10.5);
    let looks = desk.remembered().eq.clone();
    egui::ComboBox::from_id_salt("eq span")
        .selected_text(small(&format!("±{:.0} dB", looks.span)))
        .width(64.0)
        .show_ui(ui, |ui| {
            for span in SPANS {
                let on = looks.span == span;
                if ui.selectable_label(on, format!("±{span:.0} dB")).clicked() {
                    desk.remembered().eq.span = span;
                }
            }
        })
        .response
        .on_hover_text("How much gain the picture is high");
    if ui
        .selectable_label(looks.peaks, small("Peaks"))
        .on_hover_text("Draw how high the sound has been lately")
        .clicked()
    {
        desk.remembered().eq.peaks = !looks.peaks;
    }
    let doc = desk.doc();
    eq.beside = eq.beside.filter(|t| doc.track(*t).is_some());
    let name = eq
        .beside
        .and_then(|t| doc.track(t))
        .map_or("nothing", |t| &t.name);
    egui::ComboBox::from_id_salt("eq beside")
        .selected_text(small(&format!("over: {}", theme::elide(name, 14))))
        .width(120.0)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(eq.beside.is_none(), "nothing")
                .clicked()
            {
                eq.beside = None;
            }
            for t in doc.tracks.iter().filter(|t| t.id != desk.track) {
                if ui
                    .selectable_label(eq.beside == Some(t.id), &t.name)
                    .clicked()
                {
                    eq.beside = Some(t.id);
                    eq.slow = Default::default();
                }
            }
        })
        .response
        .on_hover_text("Lay another track's sound over this one, and mark where they collide");
}

/// Where a band's node is: on its gain, or on its Q for a shape that has none.
fn node(band: &Band, across: &Pitches, up: &Levels) -> Pos2 {
    let db = match band.kind.has_gain() {
        true => band.gain,
        false => 20.0 * (band.q / std::f32::consts::FRAC_1_SQRT_2).log10(),
    };
    let y = up.y(db).clamp(up.rect.min.y + NODE, up.rect.max.y - NODE);
    pos2(across.x(band.freq), y)
}

/// What a band is set to with its node at `at`.
fn placed(band: &Band, n: usize, at: Pos2, across: &Pitches, up: &Levels) -> Vec<(u32, f32)> {
    let mut out = vec![(param(n, Field::Freq), across.hz(at.x))];
    let db = up.db(at.y);
    if band.kind.has_gain() {
        // It takes a little to leave the line, so nothing is nearly flat.
        let db = if db.abs() < 0.15 { 0.0 } else { db };
        out.push((param(n, Field::Gain), db.clamp(-24.0, 24.0)));
    } else {
        let q = std::f32::consts::FRAC_1_SQRT_2 * 10f32.powf(db / 20.0);
        out.push((param(n, Field::Q), q.clamp(0.1, 24.0)));
    }
    out
}

/// Every setting a fresh band has, so that one taken away and put back does
/// not come back with its old habits.
fn fresh(desk: &Desk<'_, '_>, n: usize, kind: Kind, freq: f32, gain: f32) -> Vec<(u32, f32)> {
    let rest = |field| {
        let id = param(n, field);
        (id, desk.info(id).default)
    };
    let q = match kind {
        Kind::Bell | Kind::Notch | Kind::BandPass => 1.0,
        _ => 0.707,
    };
    vec![
        (param(n, Field::On), 1.0),
        (param(n, Field::Kind), kind as u8 as f32),
        (param(n, Field::Freq), freq),
        (param(n, Field::Gain), gain),
        (param(n, Field::Q), q),
        rest(Field::Slope),
        rest(Field::Place),
        rest(Field::Range),
        rest(Field::Threshold),
    ]
}

/// The first band that is not in use: the later ones first, because the first
/// three are standing ready on the line.
fn spare(set: &Settings) -> Option<usize> {
    (3..BANDS).chain(0..3).find(|n| !set.bands[*n].on)
}

/// What a band put at `freq` is: at the very ends, a cut.
fn shape_at(freq: f32) -> Kind {
    match freq {
        f if f < 32.0 => Kind::HighPass,
        f if f > 14_000.0 => Kind::LowPass,
        _ => Kind::Bell,
    }
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let looks = desk.remembered().eq.clone();
    let state = &mut state.eq;
    let set = Settings::read(|id| desk.value(id));
    let rate = heard.rate();
    let moved: [f32; BANDS] = live.told.last().map_or([0.0; BANDS], |r| {
        std::array::from_fn(|n| r.get(n).copied().unwrap_or(0.0))
    });
    state.curves.settle(&set, &moved, rate);
    if state.picked.is_some_and(|n| !set.bands[n].on) {
        state.picked = None;
    }

    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), PICTURE), Sense::hover());
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    let under = plot::GUTTER + vec2(0.0, KEYS + NOTES);
    let rect = Rect::from_min_max(whole.min, whole.max - under);
    let id = desk.id_of("picture");
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    crate::a11y::button(&resp, "Equalizer curve");
    let across = Pitches { rect };
    let up = Levels::either(rect, looks.span);

    listen(desk, live, state, heard);
    gestures(desk, ui, &resp, live, state, &set, &across, &up);
    let p = ui.painter_at(rect);
    across.grid(&p);
    up.grid(&p, step(looks.span));
    let both = sound(desk, &p, live, state, &across, &looks);
    let clash = both.is_some_and(|both| clashes(desk, ui, state, &set, &across, &both));
    curves(desk, ui, &p, state, &set, &moved, &across, &up);
    across.names(&well);
    up.names(&well, step(looks.span), true);
    if set.bands.iter().all(|b| !b.on) {
        small(
            &p,
            rect.center(),
            Align2::CENTER_CENTER,
            "Double-click to put a band here",
            theme::text_dim(),
        );
    }
    readout(&p, &resp, state, &set, &across, clash);
    let strip = Rect::from_min_size(
        pos2(rect.min.x, rect.max.y + plot::GUTTER.y),
        vec2(rect.width(), KEYS),
    );
    across.keyboard(&well, strip);
    plot::rim(&well, whole);
    let keys = ui.interact(strip, desk.id_of("keys"), Sense::click());
    let keys = keys.on_hover_text("The notes. Click one to put the picked band on it");
    if let (true, Some(at), Some(n)) = (keys.clicked(), keys.interact_pointer_pos(), state.picked) {
        let pitch = (69.0 + 12.0 * (across.hz(at.x) / 440.0).log2()).round();
        let freq = 440.0 * 2f32.powf((pitch - 69.0) / 12.0);
        desk.set(&[(param(n, Field::Freq), freq)]);
    }
    ui.add_space(GAP * 0.5);
    strip_of_controls(desk, ui, state, &set, rate);
}

fn step(span: f32) -> f32 {
    match span {
        s if s <= 6.0 => 2.0,
        s if s <= 12.0 => 3.0,
        s if s <= 18.0 => 6.0,
        _ => 10.0,
    }
}

/// Read the spectra the picture needs.
fn listen(desk: &Desk<'_, '_>, live: &mut Live, state: &mut State, heard: &Heard) {
    // Compared as the mix hears them: both after their faders.
    if let Some(other) = state.beside {
        live.extra = vec![Point::Output(other), Point::Output(desk.track)];
    }
    spectra::listen(live, heard, TAU);

    let now = heard
        .trails()
        .now(&live.after.into_iter().collect::<Vec<_>>());
    let gone = now.saturating_sub(state.at) as f32 / heard.rate();
    state.at = now;
    if let [theirs, ours] = live.extra[..] {
        for (slow, point) in state.slow.iter_mut().zip([ours, theirs]) {
            if let Some((mean, _)) = live.spectrum(point) {
                if slow.mean().is_empty() {
                    // From nothing, so that the click of a sound starting does
                    // not count for seconds.
                    slow.take(&[0.0; COLUMNS], 0.0, 0.0);
                }
                if gone > 0.0 {
                    slow.take(mean, gone, 1.5);
                }
            }
        }
    }
    state.top.follow(live);
}

/// The sound: what comes out, filled; what went in, a line; another track, in
/// its own colour. Returns this track's and the other's outlines, if both are
/// there.
fn sound(
    desk: &Desk<'_, '_>,
    p: &egui::Painter,
    live: &Live,
    state: &State,
    across: &Pitches,
    looks: &Looks,
) -> Option<[Vec<Pos2>; 2]> {
    let levels = state.top.levels(across);
    let floor = across.rect.max.y;
    let ours = spectra::draw(p, live, across, &levels);
    let mut theirs = None;
    if looks.peaks {
        if let Some((_, peak)) = live.after.and_then(|at| live.spectrum(at)) {
            let line = plot::spectrum(across, &levels, peak, 0.0);
            let faint = theme::text_dim().gamma_multiply(0.4);
            plot::line(p, line, Stroke::new(1.0, faint));
        }
    }
    if let Some(other) = state.beside {
        if let Some((mean, _)) = live.spectrum(Point::Output(other)) {
            // As loud beside this one as it is in the mix, where both faders
            // have been. On the master channel it is in the mix already.
            let fader = match desk.track {
                TrackId::MASTER => 0.0,
                track => desk.doc().track(track).map_or(0.0, |t| t.gain_db),
            };
            let colour = crate::visualiser::colour_of(desk.doc(), other);
            let line = plot::spectrum(across, &levels, mean, -fader);
            plot::area(p, &line, floor, colour.gamma_multiply(0.16));
            plot::line(
                p,
                line.clone(),
                Stroke::new(1.2, colour.gamma_multiply(0.9)),
            );
            theirs = Some(line);
        }
    }
    Some([ours?, theirs?])
}

/// A stretch of the spectrum where two sounds are in each other's way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Collision {
    /// Columns, the first and one past the last.
    pub from: usize,
    pub until: usize,
    /// Where it is worst, in Hz, and how loud ours is there, in dB.
    pub hz: f32,
    pub level: f32,
}

/// Where `ours` and `theirs` hide one another: both within reach of their own
/// loudest, and near enough to each other that neither clearly wins. Spectra as
/// power in columns, each an average over a few seconds. The worst few, in
/// order of pitch.
pub fn collisions(ours: &[f32], theirs: &[f32]) -> Vec<Collision> {
    /// How far under its own loudest a sound still matters, in dB.
    const MATTERS: f32 = 16.0;
    /// How near in level is in the way.
    const NEAR: f32 = 9.0;
    /// The narrowest stretch worth marking, in columns: a fifth of an octave.
    const LEAST: usize = 6;
    const MOST: usize = 4;

    if ours.len() != COLUMNS || theirs.len() != COLUMNS {
        return Vec::new();
    }
    // As the ear groups them, in about a third of an octave, and leaned as the
    // picture is.
    let heard = |x: &[f32]| -> Vec<f32> {
        const REACH: usize = 5;
        (0..COLUMNS)
            .map(|c| {
                let near = &x[c.saturating_sub(REACH)..(c + REACH + 1).min(COLUMNS)];
                let mean = near.iter().sum::<f32>() / near.len() as f32;
                let lean = plot::LEAN * (Pitches::column_hz(c) / 1_000.0).log2();
                spectrum::db(mean) + lean
            })
            .collect()
    };
    let (ours, theirs) = (heard(ours), heard(theirs));
    let loudest = |x: &[f32]| x.iter().copied().fold(-120.0f32, f32::max);
    let floors = (loudest(&ours) - MATTERS, loudest(&theirs) - MATTERS);
    if floors.0 < -90.0 || floors.1 < -90.0 {
        return Vec::new();
    }
    // How badly, in each column.
    let clash: Vec<f32> = ours
        .iter()
        .zip(&theirs)
        .map(|(a, b)| {
            let over = (a - floors.0).min(b - floors.1);
            over.clamp(0.0, MATTERS) * (1.0 - (a - b).abs() / NEAR).max(0.0)
        })
        .collect();
    let mut out: Vec<(f32, Collision)> = Vec::new();
    let mut c = 0;
    while c < COLUMNS {
        let run = clash[c..].iter().take_while(|x| **x > 2.0).count();
        if run >= LEAST {
            let worst = (c..c + run)
                .max_by(|a, b| clash[*a].total_cmp(&clash[*b]))
                .unwrap_or(c);
            let sum = clash[c..c + run].iter().sum();
            let found = Collision {
                from: c,
                until: c + run,
                hz: Pitches::column_hz(worst),
                level: ours[worst] - plot::LEAN * (Pitches::column_hz(worst) / 1_000.0).log2(),
            };
            out.push((sum, found));
        }
        c += run.max(1);
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.truncate(MOST);
    let mut out: Vec<Collision> = out.into_iter().map(|(_, c)| c).collect();
    out.sort_by_key(|c| c.from);
    out
}

/// Mark the collisions, what is common to both sounds in a hot colour and a
/// tab over it, and make room where a tab is clicked. Whether the pointer is
/// on one.
fn clashes(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    state: &mut State,
    set: &Settings,
    across: &Pitches,
    both: &[Vec<Pos2>; 2],
) -> bool {
    let Some(other) = state.beside else {
        return false;
    };
    let p = ui.painter_at(across.rect);
    let mut on = false;
    let found = collisions(state.slow[0].mean(), state.slow[1].mean());
    for (k, c) in found.into_iter().enumerate() {
        let x = |c: usize| across.column(c) - 0.5 * across.rect.width() / COLUMNS as f32;
        let (from, until) = (x(c.from), x(c.until));
        let hot = theme::meter_hot();
        let [ours, theirs] = both;
        let common: Vec<Pos2> = ours[c.from..c.until]
            .iter()
            .zip(&theirs[c.from..c.until])
            .map(|(a, b)| pos2(a.x, a.y.max(b.y)))
            .collect();
        plot::area(&p, &common, across.rect.max.y, hot.gamma_multiply(0.45));
        let tab = Rect::from_min_max(
            pos2(from, across.rect.min.y),
            pos2(until, across.rect.min.y + 14.0),
        )
        .shrink2(vec2(1.0, 1.0));
        let resp = ui.interact(tab, desk.id_of("collision").with(k), Sense::click());
        crate::a11y::button(&resp, format!("Make room at {}", hz(c.hz)));
        let lit = if resp.hovered() { 0.9 } else { 0.55 };
        p.rect_filled(tab, CornerRadius::same(3), hot.gamma_multiply(lit));
        if tab.width() > 54.0 {
            let centre = tab.center();
            small(&p, centre, Align2::CENTER_CENTER, "make room", ink(hot));
        }
        on |= resp.hovered();
        let name = desk.doc().track(other).map_or("", |t| t.name.as_str());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(format!(
            "Both are strong about {}.\nClick to make room: a band here that comes down only while {name} sounds",
            hz(c.hz)
        ));
        if resp.clicked() {
            if let Some(n) = spare(set) {
                let mut band = fresh(desk, n, Kind::Bell, c.hz, 0.0);
                let octaves = (c.until - c.from) as f32 * (1_000f32).log2() / COLUMNS as f32;
                let q = (1.4 / octaves.max(0.2)).clamp(0.6, 4.0);
                // Under where the other one usually is there, so that it is
                // heard coming.
                let at = plot_level(state.slow[1].mean(), c.hz);
                for (id, v) in &mut band {
                    if *id == param(n, Field::Q) {
                        *v = q;
                    }
                    if *id == param(n, Field::Range) {
                        *v = -6.0;
                    }
                    if *id == param(n, Field::Threshold) {
                        *v = (at - 8.0).clamp(-80.0, 0.0).round();
                    }
                }
                desk.set(&band);
                if let Some(Intent::Command(commands)) = desk.out.last_mut() {
                    let (track, slot) = (desk.track, desk.slot);
                    let source = other;
                    commands.push(
                        PluginCommand::SetSidechain {
                            track,
                            slot,
                            source,
                        }
                        .into(),
                    );
                }
                state.picked = Some(n);
            }
        }
    }
    on
}

/// How loud a band at `hz` hears a sound with this spectrum, in dB: what is in
/// about an octave there, added up.
fn plot_level(power: &[f32], hz: f32) -> f32 {
    let octave = COLUMNS as f32 / 1_000f32.log2();
    let at = (hz / 20.0).log2() * octave;
    let (from, until) = (
        (at - octave / 2.0).max(0.0) as usize,
        (at + octave / 2.0) as usize,
    );
    let most = power[from.min(power.len())..until.min(power.len())]
        .iter()
        .copied()
        .fold(0.0, f32::max);
    // The strongest partial, and something for the rest.
    spectrum::db(most) + 2.0
}

/// The bands, faintly each, and what they come to, boldly.
#[allow(clippy::too_many_arguments)]
fn curves(
    desk: &Desk<'_, '_>,
    ui: &Ui,
    p: &egui::Painter,
    state: &State,
    set: &Settings,
    moved: &[f32; BANDS],
    across: &Pitches,
    up: &Levels,
) {
    let accent = desk.accent;
    let zero = up.y(0.0);
    p.hline(
        across.rect.x_range(),
        zero,
        Stroke::new(1.0, theme::grid_bar()),
    );
    let points = |curve: &[f32]| -> Vec<Pos2> {
        let at = |(c, db): (usize, &f32)| pos2(across.column(c), up.y(*db));
        curve.iter().enumerate().map(at).collect()
    };
    for (n, curve) in state.curves.bands.iter().enumerate() {
        let band = &set.bands[n];
        // One that lies on the line has nothing to show.
        if !band.on || (band.kind.has_gain() && band.gain + moved[n] == 0.0) {
            continue;
        }
        let picked = state.picked == Some(n);
        let line = points(curve);
        let fill = if picked { 0.22 } else { 0.08 };
        plot::area(p, &line, zero, accent.gamma_multiply(fill));
        if picked {
            plot::line(p, line, Stroke::new(1.0, accent.gamma_multiply(0.7)));
        }
    }
    let out = desk.value(applause_session::effects::eq::Equalizer::OUTPUT);
    let sum: Vec<f32> = state.curves.sum.iter().map(|x| x + out).collect();
    plot::line(p, points(&sum), Stroke::new(2.0, accent));

    for (n, band) in set.bands.iter().enumerate().filter(|(_, b)| b.on) {
        let at = node(band, across, up);
        let picked = state.picked == Some(n);
        if band.moves() {
            // How far it may go, and where it is.
            let to = up.y(band.gain + band.range);
            let line = Stroke::new(1.5, accent.gamma_multiply(0.7));
            p.vline(at.x, at.y.min(to)..=at.y.max(to), line);
            p.hline(at.x - 4.0..=at.x + 4.0, to, line);
            let now = pos2(at.x, up.y(band.gain + moved[n]));
            p.circle_filled(now, 3.5, theme::text());
        }
        let fill = match picked {
            true => accent,
            false => super::well().lerp_to_gamma(accent, 0.35),
        };
        let ring = Stroke::new(1.5, if picked { theme::text() } else { accent });
        p.circle(at, NODE, fill, ring);
        p.text(
            at,
            Align2::CENTER_CENTER,
            (n + 1).to_string(),
            egui::FontId::proportional(10.0),
            match picked {
                true => ink(accent),
                false => theme::text(),
            },
        );
        // A node is drawn, and the picture has the pointer; this gives it a
        // name for whoever cannot see it.
        let there = Rect::from_center_size(at, vec2(NODE, NODE) * 2.0);
        let resp = ui.interact(there, desk.id_of("node").with(n), Sense::hover());
        crate::a11y::button(&resp, format!("Band {}", n + 1));
    }
}

/// What the pointer does on the picture.
#[allow(clippy::too_many_arguments)]
fn gestures(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    resp: &egui::Response,
    live: &mut Live,
    state: &mut State,
    set: &Settings,
    across: &Pitches,
    up: &Levels,
) {
    let id = resp.id;
    live.keyboard = Some(id);
    if live.deleted() {
        if let Some(n) = state.picked.take() {
            desk.set(&[(param(n, Field::On), 0.0)]);
        }
    }
    let near = |at: Pos2| {
        let on = set.bands.iter().enumerate().filter(|(_, b)| b.on);
        on.map(|(n, b)| (n, node(b, across, up).distance(at)))
            .filter(|(_, d)| *d <= REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(n, _)| n)
    };
    let hover = resp.hover_pos().and_then(near);
    if hover.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }

    if resp.clicked() || resp.drag_started() {
        resp.request_focus();
    }
    // Picked on the press, before it is known whether this is a click.
    let pressed = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.press_origin()));
    if let Some(at) = pressed
        .flatten()
        .filter(|_| resp.is_pointer_button_down_on())
    {
        match near(at) {
            Some(n) => {
                state.picked = Some(n);
                state.held = Some((n, node(&set.bands[n], across, up)));
            }
            None => state.held = None,
        }
    }

    if resp.twice() {
        intent::end_drag(ui, id);
        let at = resp.interact_pointer_pos().unwrap_or(resp.rect.center());
        match near(at) {
            Some(n) => {
                desk.set(&[(param(n, Field::On), 0.0)]);
                state.picked = None;
            }
            None => {
                if let Some(n) = spare(set) {
                    let freq = across.hz(at.x);
                    let kind = shape_at(freq);
                    let gain = match kind.has_gain() {
                        true => up.db(at.y).clamp(-24.0, 24.0),
                        false => 0.0,
                    };
                    desk.set(&fresh(desk, n, kind, freq, gain));
                    state.picked = Some(n);
                }
            }
        }
        state.held = None;
    } else if let Some((n, at)) = state.held {
        if resp.dragged() {
            let fine = ui.input(|i| i.modifiers.shift);
            let by = resp.drag_delta() * if fine { 0.15 } else { 1.0 };
            let at = (at + by).clamp(across.rect.min, across.rect.max);
            state.held = Some((n, at));
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            desk.drag(ui, resp, id, &placed(&set.bands[n], n, at, across, up));
        } else if resp.drag_stopped() {
            intent::end_drag(ui, id);
            state.held = None;
        }
    }

    if resp.hovered() {
        let (notches, fine) = wheel(ui);
        let pinch = ui.input(|i| i.zoom_delta());
        let by = notches * if fine { 0.03 } else { 0.15 } + pinch.ln();
        if let Some(n) = hover.or(state.picked).filter(|_| by.abs() > 1e-4) {
            let q = (set.bands[n].q * by.exp()).clamp(0.1, 24.0);
            state.picked = Some(n);
            desk.nudge(ui, id.with(n), &[(param(n, Field::Q), q)]);
        }
    }

    // Held, not pressed: it is heard for as long as the key is down.
    let alt = ui.input(|i| i.modifiers.alt);
    let alone = state.held.map(|(n, _)| n).or(hover).filter(|_| alt);
    live.ask = alone.map_or(0, |n| n as u32 + 1);

    if resp.secondary_clicked() {
        state.menu = resp.interact_pointer_pos().and_then(near);
        state.picked = state.menu.or(state.picked);
    }
    resp.context_menu(|ui| band_menu(desk, ui, state, set, across, up));
}

fn band_menu(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    state: &mut State,
    set: &Settings,
    across: &Pitches,
    up: &Levels,
) {
    let Some(n) = state.menu else {
        let at = ui.min_rect().min;
        ui.add_enabled_ui(spare(set).is_some(), |ui| {
            ui.menu_button("Add a Band", |ui| {
                for (kind, name) in Kind::ALL.into_iter().zip(Kind::NAMES) {
                    if ui.button(name).clicked() {
                        if let Some(n) = spare(set) {
                            let freq = across.hz(at.x);
                            let gain = match kind {
                                Kind::Bell | Kind::LowShelf | Kind::HighShelf => {
                                    up.db(at.y).clamp(-24.0, 24.0)
                                }
                                _ => 0.0,
                            };
                            desk.set(&fresh(desk, n, kind, freq, gain));
                            state.picked = Some(n);
                        }
                        ui.close();
                    }
                }
            });
        });
        return;
    };
    let band = &set.bands[n];
    for (kind, name) in Kind::ALL.into_iter().zip(Kind::NAMES) {
        if ui.selectable_label(band.kind == kind, name).clicked() {
            desk.set(&[(param(n, Field::Kind), kind as u8 as f32)]);
            ui.close();
        }
    }
    ui.separator();
    ui.add_enabled_ui(band.kind.has_slope(), |ui| {
        ui.menu_button("Slope", |ui| {
            for (k, name) in SLOPES.iter().enumerate() {
                let on = band.slope == k as u32;
                if ui
                    .selectable_label(on, format!("{name} an octave"))
                    .clicked()
                {
                    desk.set(&[(param(n, Field::Slope), k as f32)]);
                    ui.close();
                }
            }
        });
    });
    ui.menu_button("Works On", |ui| {
        for (place, name) in Place::ALL.into_iter().zip(Place::NAMES) {
            if ui.selectable_label(band.place == place, name).clicked() {
                desk.set(&[(param(n, Field::Place), place as u8 as f32)]);
                ui.close();
            }
        }
    });
    ui.separator();
    if ui.button("Flat").clicked() {
        desk.set(&[(param(n, Field::Gain), 0.0), (param(n, Field::Range), 0.0)]);
        ui.close();
    }
    if ui.button("Remove Band").clicked() {
        desk.set(&[(param(n, Field::On), 0.0)]);
        state.picked = None;
        ui.close();
    }
}

/// What is under the pointer, in words.
fn readout(
    p: &egui::Painter,
    resp: &egui::Response,
    state: &State,
    set: &Settings,
    across: &Pitches,
    clash: bool,
) {
    let held = state.held.filter(|_| resp.dragged());
    let text = if let Some((n, _)) = held {
        let b = &set.bands[n];
        let (note, _) = plot::note(b.freq);
        match b.kind.has_gain() {
            true => format!("{}  {note}   {:+.1} dB   Q {:.2}", hz(b.freq), b.gain, b.q),
            false => format!("{}  {note}   Q {:.2}", hz(b.freq), b.q),
        }
    } else if let Some(at) = resp.hover_pos().filter(|_| !clash) {
        let freq = across.hz(at.x);
        let (note, cents) = plot::note(freq);
        let c = ((at.x - across.rect.min.x) / across.rect.width() * COLUMNS as f32) as usize;
        let sum = state.curves.sum.get(c).copied().unwrap_or(0.0);
        p.vline(
            at.x,
            across.rect.y_range(),
            Stroke::new(1.0, theme::text_dim().gamma_multiply(0.3)),
        );
        format!("{}  {note} {cents:+.0}   {sum:+.1} dB", hz(freq))
    } else {
        return;
    };
    let at = across.rect.left_top() + vec2(8.0, 6.0);
    let galley = p.layout_no_wrap(text, egui::FontId::proportional(11.0), theme::text());
    let back = Rect::from_min_size(at, galley.size()).expand2(vec2(5.0, 2.0));
    p.rect_filled(back, 3.0, super::well().gamma_multiply(0.85));
    p.galley(at, galley, theme::text());
}

/// The bands by number, and the picked one's controls.
fn strip_of_controls(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    state: &mut State,
    set: &Settings,
    rate: f32,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (n, band) in set.bands.iter().enumerate() {
            let picked = state.picked == Some(n);
            let id = desk.id_of("chip").with(n);
            let resp = chip(desk, ui, id, n, band.on, picked);
            let resp = resp.on_hover_text(match band.on {
                true => format!("{} at {}", Kind::NAMES[band.kind as usize], hz(band.freq)),
                false => "Not in use. Click to add it".into(),
            });
            if resp.clicked() {
                if !band.on {
                    let freq = desk.info(param(n, Field::Freq)).default;
                    let kind = match n {
                        0 => Kind::LowShelf,
                        2 => Kind::HighShelf,
                        _ => Kind::Bell,
                    };
                    desk.set(&fresh(desk, n, kind, freq, 0.0));
                }
                state.picked = Some(n);
            }
        }
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                "Double-click to add or remove · wheel for Q · Alt to hear one alone",
            )
            .size(10.0)
            .color(theme::text_dim()),
        );
    });
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        // With nothing picked the first band that is on, so that there is
        // always something to turn and nothing jumps when one is picked.
        let first = || set.bands.iter().position(|b| b.on);
        let n = state.picked.or_else(first);
        let b = n.map(|n| &set.bands[n]);
        let title = n.map_or("No band".into(), |n| format!("Band {}", n + 1));
        let n = n.unwrap_or(0);
        desk.section(ui, &title, |desk, ui| {
            let on = b.is_some();
            let has = |f: fn(&Band) -> bool| b.is_some_and(f);
            ui.vertical(|ui| {
                desk.dim = !on;
                desk.choice(ui, param(n, Field::Kind), "shape", 92.0);
                desk.dim = !has(|b| b.kind.has_slope());
                desk.choice(ui, param(n, Field::Slope), "slope", 92.0);
            });
            desk.dim = !on;
            desk.knob(ui, param(n, Field::Freq), "freq", Unit::Hz);
            desk.dim = !has(|b| b.kind.has_gain());
            desk.knob(ui, param(n, Field::Gain), "gain", Unit::Db);
            desk.dim = !has(|b| b.kind != Kind::Tilt);
            desk.knob(ui, param(n, Field::Q), "Q", Unit::Plain);
            desk.dim = !on;
            desk.choice(ui, param(n, Field::Place), "works on", 74.0);
            desk.dim = false;
        });
        desk.section(ui, "Moves with the sound", |desk, ui| {
            let can = b.is_some_and(|b| b.kind.has_gain());
            desk.dim = !can;
            desk.knob(ui, param(n, Field::Range), "by up to", Unit::Db)
                .on_hover_text("How far this band moves while the sound there, or the key, is loud. 0 dB and it stays where it is");
            desk.dim = !b.is_some_and(Band::moves);
            desk.knob(ui, param(n, Field::Threshold), "over", Unit::Db);
            desk.dim = false;
        });
        desk.section(ui, "Output", |desk, ui| {
            use applause_session::effects::eq::Equalizer;
            ui.set_min_width(ui.available_width());
            desk.knob(ui, Equalizer::OUTPUT, "gain", Unit::Db);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.switch(ui, Equalizer::AUTO_GAIN, "Auto").on_hover_text(
                    "Make up for what the bands do to the loudness, so louder is not mistaken for better",
                );
                let make_up = set.make_up(rate);
                if set.auto_gain {
                    ui.label(
                        egui::RichText::new(format!("{make_up:+.1} dB"))
                            .size(10.0)
                            .color(theme::text_dim()),
                    );
                }
            });
        });
    });
}

fn chip(
    desk: &Desk<'_, '_>,
    ui: &mut Ui,
    id: egui::Id,
    n: usize,
    on: bool,
    picked: bool,
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(vec2(22.0, 18.0), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click());
    crate::a11y::toggle(&resp, format!("Pick band {}", n + 1), picked);
    let (fill, text): (Color32, Color32) = match (picked, on) {
        (true, _) => (desk.accent, ink(desk.accent)),
        (_, true) => (theme::row_focus(), theme::text()),
        _ => (theme::slot(), theme::text_dim().gamma_multiply(0.6)),
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), fill);
    if resp.hovered() && !picked {
        p.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0, desk.accent),
            egui::StrokeKind::Inside,
        );
    }
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        (n + 1).to_string(),
        egui::FontId::proportional(10.5),
        text,
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A spectrum with these, each `(hz, dB)` with skirts, over silence.
    fn sound(bumps: &[(f32, f32)]) -> Vec<f32> {
        (0..COLUMNS)
            .map(|c| {
                let at = Pitches::column_hz(c);
                let each = bumps.iter().map(|(hz, db)| {
                    let octaves = (at / hz).log2().abs();
                    10f32.powf((db - 24.0 * octaves * octaves) / 10.0)
                });
                each.sum::<f32>() + 1e-12
            })
            .collect()
    }

    #[test]
    fn two_sounds_collide_where_both_are_strong_and_nowhere_else() {
        let bass = sound(&[(80.0, -20.0), (2_500.0, -44.0)]);
        let voice = sound(&[(300.0, -24.0), (2_500.0, -42.0)]);
        let found = collisions(&bass, &voice);
        assert!(!found.is_empty());
        assert!(
            found.iter().any(|c| (c.hz / 2_500.0).log2().abs() < 0.5),
            "{found:?}"
        );
        assert!(
            found.iter().all(|c| !(60.0..100.0).contains(&c.hz)),
            "only one of them is there: {found:?}"
        );
        let wide = |c: &Collision| c.until - c.from;
        assert!(found.iter().all(|c| wide(c) < 70), "{found:?}");
        assert!(collisions(&bass, &sound(&[])).is_empty());
        assert!(collisions(&[], &voice).is_empty());
    }

    #[test]
    fn a_node_is_put_where_it_is_dropped() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(700.0, 280.0));
        let (across, up) = (Pitches { rect }, Levels::either(rect, 18.0));
        let set = Settings::default();
        let mut bell = set.bands[4];
        bell.on = true;
        let at = pos2(across.x(1_000.0), up.y(6.0));
        let placed = placed(&bell, 4, at, &across, &up);
        assert!((placed[0].1 - 1_000.0).abs() < 1.0);
        assert!((placed[1].1 - 6.0).abs() < 0.01);
        (bell.freq, bell.gain) = (placed[0].1, placed[1].1);
        assert!(node(&bell, &across, &up).distance(at) < 0.1);
        // A cut has no gain: up is sharper.
        bell.kind = Kind::HighPass;
        let cut = super::placed(&bell, 4, at, &across, &up);
        assert_eq!(cut[1].0, param(4, Field::Q));
        assert!(cut[1].1 > 1.0);
    }
}
