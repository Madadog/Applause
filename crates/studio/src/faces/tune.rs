//! **The face of the pitch corrector**: what is sung and what comes of it, two
//! lines over the notes there are to go to.
//!
//! The rows of the picture are notes, light where the voice may go; the grey
//! line is the voice as it came in, the coloured one what it was made, and the
//! blocks behind them are the notes it was drawn to. Under it is one octave of a
//! keyboard: a key pressed is a note taken out, or put back.
//!
//! There are more controls than one voice needs at once, so the last row turns
//! over: the harmonies, or the robot.

use applause_model::ids::TrackId;
use applause_model::plugin::PluginCommand;
use applause_session::tune::params::{param as p, NOTE_NAMES};
use applause_session::tune::scale::{Notes, Say, SCALES};
use applause_session::tune::tuner;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui,
};

use super::controls::{small, KNOB, NAME, VALUE};
use super::desk::{Desk, Unit};
use super::signal::{Heard, Live};
use super::{ink, plot, well, Head, GAP};
use crate::intent::Intent;
use crate::visualiser::tint;
use crate::{a11y, theme};

pub const WIDTH: f32 = 876.0;
const WIDE: f32 = WIDTH - 16.0;
const TALL: f32 = 212.0;
/// The keys up the left of the picture.
const RULER: f32 = 34.0;
/// How many seconds there are across it.
const SECONDS: f32 = 4.0;

pub const HEAD: Option<Head> = Some(head);

/// What the last row has on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Harmony,
    Robot,
}

#[derive(Default)]
pub struct State {
    /// The page somebody turned to; until then it goes with the character.
    pub page: Option<Page>,
    /// The harmony voice whose knobs are out.
    pub voice: usize,
    /// The lowest note in the picture and the highest.
    span: Option<(f32, f32)>,
}

/// The one choice above all the others, and how soon it is to answer.
fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, _: &mut super::State) {
    ui.add_space(8.0);
    desk.pills(ui, p::LATENCY, &["Mixing", "Playing live"]);
    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        desk.pills(ui, p::CHARACTER, &["Early", "Modern", "Robot"]);
        let says = match desk.value(p::CHARACTER) as u32 {
            0 => "Cycles of the voice, cut and set closer or further apart",
            1 => "The voice taken apart and sung again, its throat kept",
            _ => "The voice's mouth on another sound",
        };
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(says)
                .size(NAME)
                .color(theme::text_dim()),
        );
    });
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let state = &mut state.tune;
    let every = tuner::readings(heard.rate(), desk.is_on(p::LATENCY));
    live.settles = (SECONDS * every) as usize;
    let says = std::array::from_fn(|k| Say::from(desk.value(p::NOTE + k as u32)));
    let key = desk.value(p::KEY) as u8;
    let notes = Notes::new(key, desk.value(p::SCALE) as usize, &says);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        ui.set_width(WIDE);
        roll(desk, ui, live, state, &notes, key, every);
        ui.horizontal_top(|ui| {
            desk.section(ui, "Retune", retune);
            desk.section(ui, "Vibrato", vibrato);
            desk.section(ui, "Throat", throat);
        });
        let now = live.told.last().filter(|r| r.len() == tuner::WIDTH);
        let now = now.map_or([0.0; 2], |r| [r[1], r[3]]);
        desk.section(ui, "Notes to go to", |desk, ui| {
            fill(ui);
            choose(desk, ui, &notes, now);
        });
        ui.horizontal_top(|ui| {
            let robot = desk.value(p::CHARACTER) >= 1.5;
            let page = state.page.unwrap_or(match robot {
                true => Page::Robot,
                false => Page::Harmony,
            });
            let title = match page {
                Page::Harmony => "Harmony",
                Page::Robot => "Robot",
            };
            desk.section(ui, title, |desk, ui| {
                ui.set_width(WIDE - 2.0 * GAP - 156.0);
                turn_over(desk, ui, state, page);
                match page {
                    Page::Harmony => harmony(desk, ui, state),
                    Page::Robot => machine(desk, ui, robot),
                }
            });
            desk.section(ui, "Output", |desk, ui| {
                fill(ui);
                desk.knob(ui, p::MIX, "mix", Unit::Percent);
                desk.knob(ui, p::OUTPUT, "output", Unit::Db);
            });
        });
    });
}

fn retune(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let speed = desk.knob(ui, p::SPEED, "retune speed", Unit::Ms);
    speed.on_hover_text("How soon a note is where it belongs: at nothing it is there at once");
    let loose = desk.knob(ui, p::HUMANISE, "humanise", Unit::Share);
    loose.on_hover_text("How much a note that is held may drift, as it was sung");
    let flex = plain(desk, ui, p::FLEX, "flex", |v| format!("{v:.0} ct"));
    flex.on_hover_text("As far from a note as this is near enough, and left alone");
    let glide = desk.knob(ui, p::GLIDE, "note glide", Unit::Ms);
    glide.on_hover_text("How long it takes from one note to the next");
}

fn vibrato(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let own = desk.knob(ui, p::VIBRATO, "the voice's", Unit::Share);
    own.on_hover_text("Less or more of the vibrato that was sung");
    let more = plain(desk, ui, p::DEPTH, "add", |v| format!("{v:.0} ct"));
    more.on_hover_text("A vibrato on top of it, once a note has been held");
    desk.dim = desk.value(p::DEPTH) < 0.5;
    plain(desk, ui, p::RATE, "rate", |v| format!("{v:.1} Hz"));
    desk.knob(ui, p::ONSET, "after", Unit::Ms);
    desk.dim = false;
}

fn throat(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    fill(ui);
    desk.knob(ui, p::FORMANT, "formant", Unit::Tune)
        .on_hover_text("Bigger or smaller, in semitones, and still on the same note");
    column(ui, |ui| {
        desk.dim = desk.value(p::CHARACTER) >= 1.5;
        desk.choice(ui, p::FORMANTS, "formants", 114.0);
        desk.dim = false;
    });
    desk.knob(ui, p::THROAT, "throat", Unit::Share)
        .on_hover_text("Its lower end by itself: longer to the right");
    desk.knob(ui, p::BREATH, "breath", Unit::Share);
}

/// A knob whose number is said in a way of its own.
fn plain(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    param: u32,
    name: &str,
    say: impl Fn(f32) -> String,
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(KNOB, Sense::hover());
    desk.knob_saying(ui, rect, param, name, Unit::Plain, &say)
}

/// Let a box go on to the end of its row.
pub(super) fn fill(ui: &mut Ui) {
    ui.set_min_width(ui.available_width());
}

/// Controls under one another.
pub(super) fn column(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        add(ui);
    });
}

// The picture.

fn roll(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &Live,
    state: &mut State,
    notes: &Notes,
    key: u8,
    every: f32,
) {
    let (whole, resp) = ui.allocate_exact_size(vec2(WIDE, TALL), Sense::hover());
    a11y::button(&resp, "The voice over its notes");
    let field = Rect::from_min_max(whole.min + vec2(RULER, 0.0), whole.max);
    let shown = (SECONDS * every) as usize;
    let rows: Vec<&[f32]> = live.told.back(shown).collect();
    let rows = match rows.first() {
        Some(row) if row.len() == tuner::WIDTH => rows,
        _ => Vec::new(),
    };
    let wanted = span(&rows);
    let (low, high) = settle(state, wanted);
    let ease = |what, to| {
        let id = desk.id_of(what);
        ui.ctx().animate_value_with_time(id, to, 0.35)
    };
    let (low, high) = (ease("lowest", low), ease("highest", high));
    let tall = field.height() / (high - low).max(1.0);
    let y = |note: f32| field.max.y - (note - low) * tall;
    let step = field.width() / shown.max(1) as f32;
    let x = |k: usize| field.max.x - (rows.len() - k) as f32 * step;

    let p = ui.painter_at(whole);
    plot::sink(&p, whole);
    lanes(&p, whole, field, (low, high), tall, notes, key);

    // A second, and the next.
    let past = (live.told.counted() as f32 % every) * step;
    for k in 0..SECONDS as usize {
        let at = field.max.x - past - k as f32 * every * step;
        p.vline(at, field.y_range(), plot::rule());
    }

    // How loud it is, along the bottom, so that what has no pitch is seen too.
    let loud = rows.iter().enumerate().map(|(k, r)| {
        let up = ((r[4] + 60.0) / 60.0).clamp(0.0, 1.0);
        pos2(x(k), field.max.y - up * 26.0)
    });
    let loud: Vec<_> = loud.collect();
    plot::area(
        &p,
        &loud,
        field.max.y,
        theme::text_dim().gamma_multiply(0.22),
    );

    // The notes it went to.
    for (from, until) in runs(&rows, |a, b| a[3] == b[3], |r| r[0] > 0.5 && r[3] > 0.0) {
        let at = rows[from][3];
        let block = Rect::from_min_max(
            pos2(x(from), y(at + 0.5) + 1.0),
            pos2(x(until).max(x(from) + 2.0), y(at - 0.5) - 1.0),
        );
        let edge = Stroke::new(1.0, desk.accent.gamma_multiply(0.5));
        let fill = desk.accent.gamma_multiply(0.16);
        p.rect(block, CornerRadius::same(3), fill, edge, StrokeKind::Inside);
    }

    let line = |of: usize, stroke: Stroke| {
        let near = |a: &[f32], b: &[f32]| (a[of] - b[of]).abs() < 7.0;
        for (from, until) in runs(&rows, near, |r| r[of] > 0.0) {
            let at = |k: usize| pos2(x(k), y(rows[k][of]));
            plot::fine_line(&p, (from..until).map(at).collect(), stroke);
        }
    };
    for k in 0..p::VOICES {
        line(5 + k, Stroke::new(1.2, voice_colour(k)));
    }
    line(1, Stroke::new(1.5, theme::text_dim()));
    line(2, Stroke::new(2.0, desk.accent));

    match rows.last() {
        Some(now) if now[0] > 0.5 => readout(desk, &p, field, now),
        _ if rows.iter().all(|r| r[0] < 0.5) => {
            let says = match desk.value(p::FROM) >= 0.5 && desk.instance.sidechain.is_none() {
                true => "Choose the track whose notes are to be sung, below",
                false => "What is sung is drawn here in grey, and what comes of it in colour",
            };
            let font = FontId::proportional(12.0);
            p.text(
                field.center(),
                Align2::CENTER_CENTER,
                says,
                font,
                theme::text_dim(),
            );
        }
        _ => {}
    }
    plot::rim(&p, whole);
}

/// The rows: light where the voice may go, with a keyboard up their left.
fn lanes(
    p: &egui::Painter,
    whole: Rect,
    field: Rect,
    (low, high): (f32, f32),
    tall: f32,
    notes: &Notes,
    key: u8,
) {
    let y = |note: f32| field.max.y - (note - low) * tall;
    for note in (low.floor() as i32 - 1)..=(high.ceil() as i32 + 1) {
        let (top, bottom) = (y(note as f32 + 0.5), y(note as f32 - 0.5));
        let lane = Rect::from_min_max(pos2(field.min.x, top), pos2(field.max.x, bottom));
        if notes.has(note) {
            let root = note.rem_euclid(12) == i32::from(key);
            let by = if root { 0.26 } else { 0.13 };
            p.rect_filled(lane, 0.0, well().lerp_to_gamma(theme::text_dim(), by));
        }
        p.hline(field.x_range(), bottom, Stroke::new(1.0, well()));

        let black = matches!(note.rem_euclid(12), 1 | 3 | 6 | 8 | 10);
        let strip = Rect::from_min_max(pos2(whole.min.x, top), pos2(field.min.x, bottom));
        let ivory = match black {
            true => theme::key_black(),
            false => theme::key_white(),
        };
        p.rect_filled(strip, 0.0, ivory);
        p.hline(strip.x_range(), bottom, Stroke::new(1.0, well()));
        // Every one of them if there is room, and else the one the key is of.
        let room = if note.rem_euclid(12) == i32::from(key) {
            3.5
        } else {
            8.5
        };
        if notes.has(note) && tall > room && (0..128).contains(&note) {
            let name = applause_edit::ops::notes::pitch_name(note as u8);
            let at = pos2(strip.max.x - 4.0, strip.center().y);
            small(p, at, Align2::RIGHT_CENTER, &name, ink(ivory));
        }
    }
}

/// What it is on now, in letters.
fn readout(desk: &Desk<'_, '_>, p: &egui::Painter, field: Rect, now: &[f32]) {
    let say = |note: f32| {
        let near = note.round();
        let name = applause_edit::ops::notes::pitch_name(near.clamp(0.0, 127.0) as u8);
        format!("{name} {:+.0}", (note - near) * 100.0)
    };
    let font = FontId::proportional(15.0);
    let at = field.min + vec2(8.0, 6.0);
    let parts = [
        (say(now[1]), theme::text_dim()),
        ("to".into(), theme::text_dim()),
        (say(now[2]), desk.accent),
    ];
    let mut x = at.x;
    let laid: Vec<_> = parts
        .into_iter()
        .map(|(text, colour)| p.layout_no_wrap(text, font.clone(), colour))
        .collect();
    let wide = laid.iter().map(|g| g.size().x + 6.0).sum::<f32>();
    let back = Rect::from_min_size(at, vec2(wide, laid[0].size().y));
    p.rect_filled(
        back.expand2(vec2(4.0, 2.0)),
        4.0,
        well().gamma_multiply(0.85),
    );
    for galley in laid {
        let w = galley.size().x;
        p.galley(pos2(x, at.y), galley, theme::text());
        x += w + 6.0;
    }
}

/// Where runs of readings begin and end that are `there`, and `alike` from one
/// to the next.
fn runs(
    rows: &[&[f32]],
    alike: impl Fn(&[f32], &[f32]) -> bool,
    there: impl Fn(&[f32]) -> bool,
) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (k, row) in rows.iter().enumerate().filter(|(_, r)| there(r)) {
        match out.last_mut() {
            Some((_, until)) if *until == k && alike(rows[k - 1], row) => *until = k + 1,
            _ => out.push((k, k + 1)),
        }
    }
    out
}

/// The notes there are to be shown, if there have been any: every line's own,
/// but for a slip now and then.
fn span(rows: &[&[f32]]) -> Option<(f32, f32)> {
    let mut ends: Option<(f32, f32)> = None;
    for of in [1, 2].into_iter().chain(5..tuner::WIDTH) {
        let mut line: Vec<f32> = rows.iter().map(|r| r[of]).filter(|n| *n > 0.0).collect();
        if line.is_empty() {
            continue;
        }
        line.sort_by(f32::total_cmp);
        let slips = line.len() / 25;
        let (low, high) = (line[slips], line[line.len() - 1 - slips]);
        ends = Some(ends.map_or((low, high), |(a, b)| (a.min(low), b.max(high))));
    }
    ends
}

/// The least there is up the picture, in semitones, so that a few cents are
/// seen, and what is kept clear over it and under.
const LEAST: f32 = 13.0;
const CLEAR: f32 = 2.0;

/// The picture stays where it is while what is sung is in it and fills it more
/// or less.
fn settle(state: &mut State, wanted: Option<(f32, f32)>) -> (f32, f32) {
    let now = state.span.unwrap_or((53.5, 53.5 + LEAST));
    let Some((low, high)) = wanted else {
        return now;
    };
    let (low, high) = ((low - CLEAR).floor() - 0.5, (high + CLEAR).ceil() + 0.5);
    let more = (LEAST - (high - low)).max(0.0) * 0.5;
    let to = (low - more.floor(), high + more.ceil());
    let fits = now.0 <= low + 1.0 && now.1 >= high - 1.0;
    let loose = now.1 - now.0 > to.1 - to.0 + 8.0;
    let span = if fits && !loose { now } else { to };
    state.span = Some(span);
    span
}

pub(super) fn voice_colour(k: usize) -> Color32 {
    tint([5, 9, 0, 6][k % 4])
}

// The notes.

fn choose(desk: &mut Desk<'_, '_>, ui: &mut Ui, notes: &Notes, now: [f32; 2]) {
    let (rect, _) = ui.allocate_exact_size(vec2(224.0, 78.0), Sense::hover());
    keyboard(desk, ui, rect, notes, now);
    ui.add_space(2.0);
    column(ui, |ui| {
        desk.choice(ui, p::KEY, "key", 62.0);
        from_the_song(desk, ui);
    });
    column(ui, |ui| {
        desk.choice(ui, p::SCALE, "scale", 132.0);
        desk.choice(ui, p::RANGE, "singer", 132.0);
    });
    let played = desk.is_on(p::FROM);
    column(ui, |ui| {
        desk.choice(ui, p::FROM, "notes from", 104.0);
        desk.dim = !played;
        source(desk, ui, "side-chain", 104.0);
    });
    column(ui, |ui| {
        desk.choice(ui, p::OCTAVES, "played notes", 104.0);
        desk.choice(ui, p::UNPLAYED, "with none played", 104.0);
    });
    desk.dim = false;
    desk.knob(ui, p::OCTAVE, "octave", Unit::Semis);
    desk.knob(ui, p::TRANSPOSE, "transpose", Unit::Tune);
    plain(desk, ui, p::REFERENCE, "reference", |v| {
        format!("{v:.1} Hz")
    });
}

/// The key the song is in where it is now, or in most of it.
pub(super) fn song_key(desk: &Desk<'_, '_>) -> Option<(u8, usize)> {
    use applause_edit::harmony::{of, Mode};
    let heard = of(desk.doc());
    let most = || (heard.keys.iter().max_by_key(|k| k.len)).map(|k| k.key);
    let key = heard.at(desk.ins.now).key.or_else(most)?;
    let mode = Mode::ALL.iter().position(|m| *m == key.mode)?;
    Some((key.tonic.0, 1 + mode))
}

fn from_the_song(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let (_, _) = ui.allocate_exact_size(vec2(62.0, 13.0), Sense::hover());
    let id = desk.id_of("from the song");
    let resp = desk.lamp(ui, id, "From song", false);
    a11y::button(&resp, "Key and scale from the song");
    if resp.clicked() {
        match song_key(desk) {
            Some((key, scale)) => {
                let mut sets = vec![(p::KEY, f32::from(key)), (p::SCALE, scale as f32)];
                // What was left out of another key was left out of that one.
                sets.extend((p::NOTE..p::NOTE + 12).map(|id| (id, 0.0)));
                desk.set(&sets);
            }
            None => {
                let now = ui.input(|i| i.time);
                ui.data_mut(|d| d.insert_temp(id, now));
            }
        }
    }
    let none: Option<f64> = ui.data(|d| d.get_temp(id));
    let lately = none.is_some_and(|t| ui.input(|i| i.time) - t < 4.0);
    resp.on_hover_text(match lately {
        true => "The song has no notes to tell its key from",
        false => "The key and the scale the song is in here, as its notes say",
    });
}

/// One octave, to press the notes out of it and in again.
fn keyboard(desk: &mut Desk<'_, '_>, ui: &Ui, rect: Rect, notes: &Notes, now: [f32; 2]) {
    const WHITE: [usize; 7] = [0, 2, 4, 5, 7, 9, 11];
    const BLACK: [(usize, f32); 5] = [(1, 1.0), (3, 2.0), (6, 4.0), (8, 5.0), (10, 6.0)];
    let wide = rect.width() / 7.0;
    let whites = WHITE.iter().enumerate().map(|(k, note)| {
        let at = rect.min + vec2(k as f32 * wide, 0.0);
        (
            *note,
            Rect::from_min_size(at, vec2(wide - 1.0, rect.height())),
            false,
        )
    });
    let blacks = BLACK.iter().map(|(note, edge)| {
        let size = vec2(wide * 0.62, rect.height() * 0.58);
        let at = pos2(rect.min.x + edge * wide - size.x * 0.5 - 0.5, rect.min.y);
        (*note, Rect::from_min_size(at, size), true)
    });
    // The black ones lie over the white, and are asked first by being last.
    for (note, key, black) in whites.chain(blacks) {
        press(desk, ui, note, key, black, notes, now);
    }
}

fn press(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    note: usize,
    key: Rect,
    black: bool,
    notes: &Notes,
    now: [f32; 2],
) {
    let param = p::NOTE + note as u32;
    let (on, leave) = (notes.has(note as i32), notes.leaves(note as i32));
    let resp = ui.interact(key, desk.id(param), Sense::click());
    a11y::toggle(&resp, NOTE_NAMES[note], on);
    desk.menu(&resp, param, Unit::Plain);

    let ivory = match black {
        true => theme::key_black(),
        false => theme::key_white(),
    };
    let fill = match on {
        true => desk
            .accent
            .lerp_to_gamma(ivory, if black { 0.25 } else { 0.35 }),
        false => ivory.lerp_to_gamma(theme::row_alt(), if black { 0.0 } else { 0.55 }),
    };
    let fill = match resp.hovered() {
        true => fill.lerp_to_gamma(theme::text(), 0.12),
        false => fill,
    };
    let p = ui.painter();
    let round = CornerRadius {
        nw: 0,
        ne: 0,
        sw: 3,
        se: 3,
    };
    p.rect(
        key,
        round,
        fill,
        Stroke::new(1.0, well()),
        StrokeKind::Inside,
    );
    let class = |n: f32| n > 0.0 && (n.round() as i32).rem_euclid(12) == note as i32;
    let foot = pos2(key.center().x, key.max.y);
    if class(now[1]) {
        let lit = Rect::from_min_max(
            pos2(key.min.x + 1.0, key.max.y - 6.0),
            key.max - vec2(1.0, 1.0),
        );
        p.rect_filled(lit, CornerRadius::same(2), theme::playhead());
    } else if class(now[0]) {
        p.circle_filled(foot - vec2(0.0, 5.0), 2.5, theme::text_dim());
    }
    if leave {
        small(
            p,
            foot - vec2(0.0, 22.0),
            Align2::CENTER_BOTTOM,
            "~",
            ink(fill),
        );
    }
    if !black {
        small(
            p,
            foot - vec2(0.0, 9.0),
            Align2::CENTER_BOTTOM,
            NOTE_NAMES[note],
            ink(fill),
        );
    }
    if resp.clicked() {
        // Alt leaves what is sung there as it is; and what the scale says
        // anyway need not be said again.
        let alt = ui.input(|i| i.modifiers.alt);
        let (key, scale) = (desk.value(p::KEY) as usize, desk.value(p::SCALE) as usize);
        let of_scale = SCALES[scale].1.contains(&(((note + 12 - key) % 12) as u8));
        let to = match (alt, on) {
            (true, _) if leave => 0.0,
            (true, _) => 3.0,
            (_, true) if of_scale || leave => 2.0,
            (_, false) if !of_scale => 1.0,
            _ => 0.0,
        };
        desk.set(&[(param, to)]);
    }
    resp.on_hover_text(
        "Click to take it out or put it in. With Alt, what is sung near it is left alone",
    );
}

/// Which track the processor hears besides its own: the choice that is in the
/// row over the window too, here where it is wanted.
pub(super) fn source(desk: &mut Desk<'_, '_>, ui: &mut Ui, name: &str, width: f32) {
    let named = |id: Option<TrackId>| {
        let track = id.and_then(|id| desk.doc().track(id));
        track.map_or("none", |t| t.name.as_str())
    };
    let now = desk.instance.sidechain;
    let (track, slot) = (desk.track, desk.slot);
    let mut to = None;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
        let dim = |c: Color32| if desk.dim { c.gamma_multiply(0.4) } else { c };
        let at = rect.left_center() - vec2(0.0, 2.0);
        small(
            ui.painter(),
            at,
            Align2::LEFT_CENTER,
            name,
            dim(theme::text_dim()),
        );
        ui.add_enabled_ui(!desk.dim, |ui| {
            let list = egui::ComboBox::from_id_salt(desk.id_of("side-chain"))
                .selected_text(egui::RichText::new(named(now)).size(VALUE))
                .width(width)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(now.is_none(), "none").clicked() {
                        to = Some(PluginCommand::ClearSidechain { track, slot });
                    }
                    for t in desk.doc().tracks.iter().filter(|t| t.id != track) {
                        if ui.selectable_label(now == Some(t.id), &t.name).clicked() {
                            let source = t.id;
                            to = Some(PluginCommand::SetSidechain {
                                track,
                                slot,
                                source,
                            });
                        }
                    }
                });
            super::retro::named(&list.response, name, named(now));
        });
    });
    if let Some(command) = to {
        desk.out.push(Intent::Command(vec![command.into()]));
    }
}

// The last row.

fn turn_over(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State, page: Page) {
    column(ui, |ui| {
        ui.set_width(66.0);
        for (to, name) in [(Page::Harmony, "Harmony"), (Page::Robot, "Robot")] {
            let id = desk.id_of(("page", name));
            let resp = desk.press(ui, id, name, &format!("{name} page"), page == to);
            if resp.clicked() {
                state.page = Some(to);
            }
        }
    });
}

fn harmony(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State) {
    let of = |voice: usize, what: u32| p::HARMONY + 10 * voice as u32 + what;
    for pair in [[0, 1], [2, 3]] {
        column(ui, |ui| {
            for voice in pair {
                let name = format!("voice {}", voice + 1);
                desk.choice(ui, of(voice, p::PART), &name, 116.0);
            }
        });
    }
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(vec2(180.0, 78.0), Sense::hover());
    stage(desk, ui, rect, state);
    ui.add_space(4.0);
    let voice = state.voice;
    desk.dim = desk.value(of(voice, p::PART)) < 0.5;
    let name = |what: &str| format!("{what} {}", voice + 1);
    desk.knob(ui, of(voice, p::COLOUR), &name("formant"), Unit::Tune);
    desk.knob(ui, of(voice, p::LOOSE), &name("humanise"), Unit::Share);
    desk.dim = false;
    desk.knob(ui, p::LEAD, "lead", Unit::Db);
}

/// The four of them as they stand: from left to right, and the louder the
/// higher. Each is dragged to where it should be.
fn stage(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, state: &mut State) {
    let painter = ui.painter_at(rect);
    plot::sink(&painter, rect);
    painter.vline(rect.center().x, rect.y_range(), plot::rule());
    let inner = rect.shrink2(vec2(10.0, 9.0));
    let (low, high) = (-40.0, 6.0);
    let zero = inner.max.y - (0.0 - low) / (high - low) * inner.height();
    painter.hline(rect.x_range(), zero, plot::rule());
    let mut any = false;
    for voice in 0..p::VOICES {
        let at = p::HARMONY + 10 * voice as u32;
        if desk.value(at + p::PART) < 0.5 {
            continue;
        }
        any = true;
        let (pan, level) = (desk.value(at + p::PAN), desk.value(at + p::LEVEL));
        let here = pos2(
            inner.center().x + pan * inner.width() * 0.5,
            inner.max.y - (level - low) / (high - low) * inner.height(),
        );
        let id = desk.id_of(("harmony", voice));
        let accent = std::mem::replace(&mut desk.accent, voice_colour(voice));
        let name = format!("Harmony voice {}", voice + 1);
        let (resp, to) = desk.handle(ui, &painter, &name, here, id);
        desk.accent = accent;
        let number = format!("{}", voice + 1);
        let beside = here + vec2(9.0, -1.0);
        let colour = match state.voice == voice {
            true => theme::text(),
            false => theme::text_dim(),
        };
        small(&painter, beside, Align2::LEFT_CENTER, &number, colour);
        if resp.clicked() || resp.drag_started() {
            state.voice = voice;
        }
        if let Some(to) = to {
            let pan = (to.x - inner.center().x) / (inner.width() * 0.5);
            // The middle is easy to find again.
            let pan = if pan.abs() < 0.05 {
                0.0
            } else {
                pan.clamp(-1.0, 1.0)
            };
            let level = low + (inner.max.y - to.y) / inner.height() * (high - low);
            let level = level.clamp(low, high);
            desk.drag(ui, &resp, id, &[(at + p::PAN, pan), (at + p::LEVEL, level)]);
        }
    }
    if !any {
        let says = "No harmony yet: choose what a voice sings".to_string();
        let font = FontId::proportional(NAME);
        let says = painter.layout(says, font, theme::text_dim(), rect.width() - 12.0);
        let at = rect.center() - says.size() * 0.5;
        painter.galley(at, says, theme::text_dim());
    }
    plot::rim(&painter, rect);
}

fn machine(desk: &mut Desk<'_, '_>, ui: &mut Ui, robot: bool) {
    desk.dim = !robot;
    column(ui, |ui| {
        desk.choice(ui, p::CARRIER, "carrier", 110.0);
    });
    desk.knob(ui, p::UNISON, "unison", Unit::Plain);
    plain(desk, ui, p::DETUNE, "detune", |v| format!("{v:.0} ct"));
    desk.knob(ui, p::WIDTH, "width", Unit::Share);
    desk.knob(ui, p::HISS, "hiss", Unit::Share)
        .on_hover_text("How much noise the consonants have");
    desk.dim = false;
}
