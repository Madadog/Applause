//! **The row at the bottom of the first page**: the four knobs a hand moves
//! while it plays, how the voices are played, and what comes out.

use applause_session::wavetable::params::{self, MACROS};
use applause_session::wavetable::{source, told};
use egui::{pos2, vec2, Align, Align2, CursorIcon, Rect, Sense, Ui};

use super::super::controls::small;
use super::super::desk::{Desk, Unit};
use super::super::places::*;
use super::super::plot::{self, Pitches};
use super::super::signal::{Heard, Live};
use super::super::spectra;
use super::super::wires::Wires;
use super::State;
use crate::{a11y, theme};

#[allow(clippy::too_many_arguments)]
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &Live,
    now: Option<&[f32]>,
    state: &mut State,
    heard: &Heard,
    wires: &Wires<'_>,
) {
    let [hands, voices, result] = split(rect, [212.0, 448.0, 0.0]);
    macros(desk, ui, hands, wires);
    playing(desk, ui, voices, wires);
    out(desk, ui, result, live, now, state, heard, wires);
}

/// Four knobs that do nothing of their own: each moves whatever the chip over
/// it is connected to.
fn macros(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, wires: &Wires<'_>) {
    let inner = panel(ui, rect, "");
    let row = Rect::from_min_max(
        rect.min + vec2(EDGE, 3.0),
        pos2(rect.max.x - EDGE, rect.min.y + TITLE),
    );
    let all: [usize; MACROS] = std::array::from_fn(|n| source::MACROS + n);
    wires.chips(desk, ui, row, &all);
    for n in 0..MACROS {
        let about = "Moves whatever the chip over it is connected to";
        let one = (params::macro_at(n), "", Unit::Percent, about);
        knob(desk, ui, cell(inner, n, MACROS), &one, wires);
    }
}

fn playing(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, wires: &Wires<'_>) {
    /// The two columns of small numbers.
    const NUMBERS: f32 = 172.0;
    let inner = panel(ui, rect, "Voices");
    title(ui, rect, Align::Max, |ui| {
        desk.pills(ui, params::PLAY, &params::PLAYS);
        ui.add_space(4.0);
        list_that(
            desk,
            ui,
            params::QUALITY,
            "",
            62.0,
            "How often the sound is worked out: at the song's own rate, twice that, or four times for what is pushed or bent hard",
            "",
        );
        // From the right, what is written before it comes after.
        named(desk, ui, params::QUALITY, "quality");
    });
    let field = |k: usize| {
        let (x, y) = ((k / 2) as f32, (k % 2) as f32);
        let wide = [76.0, 88.0][k / 2];
        let top = inner.max.y - CELL.y + 12.0 + y * 22.0;
        Rect::from_min_size(pos2(inner.min.x + x * 82.0, top), vec2(wide, 17.0))
    };
    for (k, (param, name, unit, about)) in [
        (
            params::MOST_VOICES,
            "voices",
            Unit::Plain,
            "How many notes there can be at once",
        ),
        (
            params::BEND,
            "bend",
            Unit::Semis,
            "How far the wheel bends a note",
        ),
        (
            params::TRANSPOSE,
            "transpose",
            Unit::Semis,
            "All of it higher or lower, by whole semitones",
        ),
        (params::TUNE, "tune", Unit::Cents, "And by less than one"),
    ]
    .into_iter()
    .enumerate()
    {
        wires
            .field(desk, ui, field(k), param, name, unit)
            .on_hover_text(about);
    }
    let right = inner.with_min_x(inner.min.x + NUMBERS + 8.0);
    divide(ui, inner, right.min.x - 4.0);
    let mut all: Vec<(usize, Knob<'_>)> = vec![
        (
            0,
            (
                params::VELOCITY,
                "velocity",
                Unit::Percent,
                "How much softer a soft note is",
            ),
        ),
        (
            1,
            (
                params::GLIDE,
                "glide",
                Unit::Length,
                "How long it takes from one note to the next",
            ),
        ),
        (
            2,
            (
                params::DRIFT,
                "drift",
                Unit::Percent,
                "How far each note is out of tune by itself, as in an old machine",
            ),
        ),
        (
            3,
            (
                params::VIBRATO,
                "vibrato",
                Unit::Tune,
                "How far, in semitones",
            ),
        ),
    ];
    if desk.reads(params::VIBRATO).0 > 0.0 || wires.moves(params::VIBRATO) {
        let about = "How fast the vibrato is";
        all.push((4, (params::VIBRATO_RATE, "rate", Unit::Hz, about)));
    }
    for (k, one) in &all {
        knob(desk, ui, cell(right, *k, 5), one, wires);
    }
}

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
    let inner = panel(ui, rect, "Out");
    if let Some(r) = now {
        let notes = r[told::VOICES];
        let s = if notes == 1.0 { "" } else { "s" };
        let at = pos2(rect.max.x - EDGE, rect.min.y + TITLE * 0.5);
        let ink = theme::text_dim();
        let said = format!("{notes:.0} note{s}");
        small(ui.painter(), at, Align2::RIGHT_CENTER, &said, ink);
    }
    let [picture, right] = split(inner, [inner.width() - CELL.x - GAP, 0.0]);
    let resp = ui.interact(picture, desk.id_of("what comes out"), Sense::click());
    a11y::button(&resp, "What comes out");
    if resp.clicked() {
        state.spectrum = !state.spectrum;
    }
    let well = ui.painter_at(picture);
    if state.spectrum {
        plot::sink(&well, picture);
        let across = Pitches { rect: picture };
        across.grid(&well);
        spectra::draw(&well, live, &across, &state.top.levels(&across));
        plot::rim(&well, picture);
    } else {
        let pitch = now.map(|r| 440.0 * ((r[told::TONE] - 69.0) / 12.0).exp2());
        state.scope.show(&well, picture, live, heard, pitch);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(match state.spectrum {
            true => "Its spectrum: click for the wave",
            false => "Its wave: click for the spectrum",
        });
    let volume = (params::VOLUME, "volume", Unit::Db, "");
    knob(desk, ui, cell(right, 0, 1), &volume, wires);
}
