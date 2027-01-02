//! **The standard action set** — the verbs that come with the edit layer.
//!
//! One module per namespace, each with an `install(&mut Registry)`, and
//! [`install`] calls them in the order a palette lists them. Adding a verb is
//! adding a line to one of them; a frontend's own verbs go through
//! [`Registry::add`](crate::action::Registry::add) instead and never appear
//! here.
//!
//! # Conventions
//!
//! * **No `view.*` here.** Panel toggles, zoom and dialogs are a frontend's
//!   business and this crate has no window. A frontend registers them itself
//!   and gets them in the same palette;
//!   [`Request::App`](crate::action::Request::App) carries them back to it.
//! * **Verbs act on the selection.** A click selects and a key press acts, so
//!   there are no separate "the thing under the cursor" variants. Where there
//!   is no selection to operate on (mixer scenes have no id) the target is a
//!   parameter.
//! * **Generic verbs dispatch on focus.** [`edit`] has one `edit.copy` that
//!   dispatches on [`Focus`](crate::Focus), so a keymap binds Ctrl+C once.
//! * **Namespaces name the domain, not the window**: `note.*`, not `piano.*`.
//!
//! # Where the compound text parameters are
//!
//! [`ActionParam`](crate::action::ActionParam) is a number or a line of text —
//! see the note on parameters in [`crate::action`]. A handful of verbs here take
//! a *comma-separated* line anyway, because they name two things and the only
//! surface that can name two things is a dialog nobody has built yet:
//! `track.set-send-level`, `track.assign-vca`, `clip.set-warp`,
//! `note.velocity-ramp`, `note.humanize`, `scene.rename`, `plugin.set-sidechain`
//! and `midi.bind-cc`. Each is marked `**compound**` in its title's doc. They
//! are a stopgap and not the pattern.

use applause_model::clip::StretchAlgo;
use applause_model::document::Document;
use applause_model::ids::{MarkerId, TrackId};
use applause_model::plugin::PluginSlot;
use applause_model::routing::{PanLaw, Route, SoloMode};
use applause_time::MusicalTime;

use crate::action::{Ctx, Registry};
use crate::ops;

pub mod automation;
pub mod chords;
pub mod clip;
mod crossfade;
pub mod drums;
pub mod edit;
pub mod harmony;
pub mod looper;
pub mod loops;
pub mod marker;
pub mod marks;
pub mod mixer;
pub mod movers;
pub mod note;
pub mod project;
pub mod outputs;
pub mod reference;
mod resampling;
pub mod sampler;
pub mod score;
pub mod section;
pub mod snippet;
pub mod spectral;
pub mod stretch;
pub mod tempo;
pub mod track;
pub mod transport;
pub mod tuning;
pub mod version;

/// Register the whole standard set, in palette order.
pub fn install(r: &mut Registry) {
    transport::install(r);
    tempo::install(r);
    track::install(r);
    version::install(r);
    mixer::install(r);
    spectral::install(r);
    sampler::install(r);
    clip::install(r);
    outputs::install(r);
    reference::install(r);
    resampling::install(r);
    stretch::install(r);
    loops::install(r);
    looper::install(r);
    snippet::install(r);
    note::install(r);
    chords::install(r);
    marks::install(r);
    automation::install(r);
    movers::install(r);
    marker::install(r);
    section::install(r);
    harmony::install(r);
    tuning::install(r);
    drums::install(r);
    score::install(r);
    edit::install(r);
    project::install(r);
}

// ---------------------------------------------------------------------------
// Predicates
//
// `enabled` is a `fn` pointer, so these are named functions rather than
// closures — and naming them means the same test is written once. A palette
// greys the entry out; the registry refuses it. See `Registry::resolve`.
// ---------------------------------------------------------------------------

pub(crate) fn has_track(c: &Ctx) -> bool {
    c.track().is_some()
}

pub(crate) fn has_clip(c: &Ctx) -> bool {
    !c.edit.selection.clips().is_empty()
}

pub(crate) fn has_notes(c: &Ctx) -> bool {
    c.edit.selection.note_count() > 0
}

pub(crate) fn has_points(c: &Ctx) -> bool {
    c.edit.selection.point_count() > 0
}

pub(crate) fn has_tracks_at_all(c: &Ctx) -> bool {
    !c.doc.tracks.is_empty()
}

// ---------------------------------------------------------------------------
// Resolving the selection
// ---------------------------------------------------------------------------

/// Every selected track that still exists, in selection order.
pub(crate) fn tracks(c: &Ctx) -> Vec<TrackId> {
    c.edit
        .selection
        .tracks()
        .iter()
        .filter(|id| c.doc.track(*id).is_some())
        .collect()
}

pub(crate) fn clips(c: &Ctx) -> Vec<ops::clips::Ref> {
    ops::clips::of(c.doc, &c.edit.selection)
}

pub(crate) fn notes(c: &Ctx) -> Vec<ops::notes::Group> {
    ops::notes::of(c.doc, &c.edit.selection)
}

/// The selected notes, or with none selected every note of the selected clips: what
/// is right for a whole part as for a few notes of it, such as Quantize.
pub(crate) fn notes_or_all(c: &Ctx) -> Vec<ops::notes::Group> {
    match has_notes(c) {
        true => notes(c),
        false => ops::notes::all_of(c.doc, &c.edit.selection),
    }
}

pub(crate) fn has_notes_or_clip(c: &Ctx) -> bool {
    let clips = c.edit.selection.clips();
    let full = |t: &applause_model::track::Track| {
        t.clips.iter().any(|k| clips.contains(k.id) && !k.notes.is_empty())
    };
    has_notes(c) || c.doc.tracks.iter().any(full)
}

pub(crate) fn points(c: &Ctx) -> Vec<ops::points::Ref> {
    ops::points::of(c.doc, &c.edit.selection)
}

/// The markers a marker verb acts on: the selected ones, or — when nothing is
/// selected — the one nearest the playhead. "Nearest" is what a key press with
/// no selection means, and the selection is what a click means: one verb with
/// two targets.
pub(crate) fn markers(c: &Ctx) -> Vec<MarkerId> {
    let selected: Vec<MarkerId> = c
        .edit
        .selection
        .markers()
        .iter()
        .filter(|id| exists(c.doc, *id))
        .collect();
    match selected.is_empty() {
        false => selected,
        true => nearest_marker(c.doc, c.playhead()).into_iter().collect(),
    }
}

fn exists(doc: &Document, id: MarkerId) -> bool {
    doc.markers.iter().any(|m| m.id == id)
}

pub(crate) fn nearest_marker(doc: &Document, at: MusicalTime) -> Option<MarkerId> {
    doc.markers
        .iter()
        .min_by_key(|m| (m.at - at).0.abs())
        .map(|m| m.id)
}

// ---------------------------------------------------------------------------
// Parsing what a text prompt captured
// ---------------------------------------------------------------------------

/// Resolve a track by name, case-insensitively, or by `#3`/`3` as an id.
///
/// Names are what a user has in front of them; ids are what a script has. Both
/// resolve here so neither needs its own action.
pub(crate) fn track_named(doc: &Document, s: &str) -> Option<TrackId> {
    let s = s.trim();
    if let Some(n) = s
        .strip_prefix('#')
        .unwrap_or(s)
        .parse::<u64>()
        .ok()
        .filter(|_| {
            // A bare number is an id only when no track is actually *called* that —
            // a user who named a track "2" means that track.
            !doc.tracks.iter().any(|t| t.name.trim() == s)
        })
    {
        return doc.tracks.iter().find(|t| t.id.0 == n).map(|t| t.id);
    }
    doc.tracks
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(s))
        .map(|t| t.id)
}

/// `"master"`, or a track name/id.
pub(crate) fn route_named(doc: &Document, s: &str) -> Option<Route> {
    match s.trim().eq_ignore_ascii_case("master") {
        true => Some(Route::Master),
        false => track_named(doc, s).map(Route::Track),
    }
}

/// `"instrument"` / `"inst"`, or `"fx 2"` / `"fx2"` / `"2"` (1-based, as a strip
/// shows them).
pub(crate) fn slot_named(s: &str) -> Option<PluginSlot> {
    let s = s.trim().to_ascii_lowercase();
    if s.starts_with("inst") {
        return Some(PluginSlot::Instrument);
    }
    let n: usize = s.trim_start_matches("fx").trim().parse().ok()?;
    // 1-based in, 0-based out: a user counts from the top of the chain.
    n.checked_sub(1).map(PluginSlot::Fx)
}

pub(crate) fn algo_named(s: &str) -> Option<StretchAlgo> {
    match s.trim().to_ascii_lowercase().as_str() {
        "resample" | "repitch" | "varispeed" | "tape" => Some(StretchAlgo::Resample),
        "wsola" | "stretch" | "elastic" => Some(StretchAlgo::Wsola),
        "spectral" => Some(StretchAlgo::Spectral),
        "voice" => Some(StretchAlgo::Voice),
        _ => None,
    }
}

pub(crate) fn pan_law_named(s: &str) -> Option<PanLaw> {
    match s
        .trim()
        .to_ascii_lowercase()
        .replace(['-', ' ', '_'], "")
        .as_str()
    {
        "0db" | "zerodb" | "balance" => Some(PanLaw::ZeroDb),
        "3db" | "minus3db" | "equalpower" => Some(PanLaw::Minus3dB),
        "4.5db" | "45db" | "minus4.5db" => Some(PanLaw::Minus4_5dB),
        "6db" | "minus6db" | "linear" => Some(PanLaw::Minus6dB),
        _ => None,
    }
}

pub(crate) fn solo_mode_named(s: &str) -> Option<SoloMode> {
    match s.trim().to_ascii_lowercase().as_str() {
        "sip" | "solo-in-place" | "in-place" => Some(SoloMode::Sip),
        "afl" | "after-fader" => Some(SoloMode::Afl),
        "pfl" | "pre-fader" => Some(SoloMode::Pfl),
        _ => None,
    }
}

/// A grid written the way a menu writes it: `"1 bar"`, `"1/8"`, `"1/8t"` for
/// triplets, `"1/8."` for a dotted one, or a raw tick count.
pub(crate) fn grid_named(s: &str) -> Option<MusicalTime> {
    let s = s.trim().to_ascii_lowercase();
    let beat = applause_time::PPQN;
    if let Some(bars) = s.strip_suffix("bars").or_else(|| s.strip_suffix("bar")) {
        let n: i64 = bars.trim().parse().unwrap_or(1);
        return (n > 0).then(|| MusicalTime(n * beat * 4));
    }
    if let Some(div) = s.strip_prefix("1/") {
        // Parts of the note's own length: two thirds of it, or three halves.
        let (div, of) = match (div.strip_suffix('t'), div.strip_suffix('.')) {
            (Some(d), _) => (d, (2, 3)),
            (_, Some(d)) => (d, (3, 2)),
            _ => (div, (1, 1)),
        };
        let d: i64 = div.trim().parse().ok()?;
        if d <= 0 {
            return None;
        }
        // A 1/8 note is half a beat: the denominator counts *whole* notes.
        let ticks = beat * 4 * of.0 / (d * of.1);
        return (ticks > 0).then_some(MusicalTime(ticks));
    }
    s.parse::<i64>().ok().filter(|t| *t > 0).map(MusicalTime)
}

/// Where the last thing in the project ends — what "bounce the song" means by
/// "the song". [`applause_session::Session::end`] answers the same question; it
/// is repeated here because an action must not need a session.
pub(crate) fn song_end(doc: &Document) -> MusicalTime {
    let mut end = MusicalTime::ZERO;
    for t in doc.strips().filter(|t| t.in_song()) {
        for c in &t.clips {
            end = end.max(c.start + c.len);
        }
        for c in &t.audio_clips {
            end = end.max(c.start + c.len);
        }
        for l in &t.lanes {
            for c in &l.clips {
                end = end.max(c.start + c.len);
            }
        }
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_time::PPQN;

    #[test]
    fn a_track_called_2_beats_the_track_with_id_2() {
        // The ambiguity a name/id parser has to decide, decided in the user's
        // favour: if you named a track "2", typing 2 means that track.
        let mut doc = Document::default();
        for (id, name) in [(1u64, "2"), (2, "Drums")] {
            doc.apply(applause_model::track::TrackCommand::Add {
                id: TrackId(id),
                kind: applause_model::track::TrackKind::Audio,
                name: name.into(),
            });
        }
        assert_eq!(
            track_named(&doc, "2"),
            Some(TrackId(1)),
            "the one called \"2\""
        );
        assert_eq!(track_named(&doc, "#2"), Some(TrackId(2)), "# forces the id");
        assert_eq!(
            track_named(&doc, "drums"),
            Some(TrackId(2)),
            "and names are loose about case"
        );
        assert_eq!(track_named(&doc, "bass"), None);
    }

    #[test]
    fn a_grid_is_written_the_way_a_menu_writes_it() {
        assert_eq!(grid_named("1 bar"), Some(MusicalTime(PPQN * 4)));
        assert_eq!(grid_named("2 bars"), Some(MusicalTime(PPQN * 8)));
        assert_eq!(grid_named("1/4"), Some(MusicalTime(PPQN)));
        assert_eq!(grid_named("1/16"), Some(MusicalTime(PPQN / 4)));
        assert_eq!(
            grid_named("1/8t"),
            Some(MusicalTime(PPQN / 3)),
            "a triplet eighth"
        );
        assert_eq!(grid_named("1/8."), Some(MusicalTime(PPQN * 3 / 4)));
        for size in crate::snap::SIZES {
            for feel in crate::snap::Feel::ALL {
                let grid = feel.of_straight(*size);
                assert_eq!(grid_named(&crate::snap::label(grid)), Some(grid));
            }
        }
        assert_eq!(grid_named("480"), Some(MusicalTime(480)), "or just ticks");
        assert_eq!(grid_named("1/0"), None);
        assert_eq!(grid_named("soon"), None);
    }

    #[test]
    fn a_plugin_slot_counts_from_one_because_a_strip_does() {
        assert_eq!(slot_named("instrument"), Some(PluginSlot::Instrument));
        assert_eq!(slot_named("Inst"), Some(PluginSlot::Instrument));
        assert_eq!(slot_named("fx 1"), Some(PluginSlot::Fx(0)));
        assert_eq!(slot_named("2"), Some(PluginSlot::Fx(1)));
        assert_eq!(slot_named("fx 0"), None, "there is no zeroth insert");
    }

    #[test]
    fn a_slot_printed_and_read_back_is_the_same_slot() {
        // The law a surface relies on when it points at a row and asks the
        // registry about it by name — which is how `plugin.open-gui` is reached
        // from a click: `Display` and this parser must count from the same
        // number.
        for slot in [
            PluginSlot::Instrument,
            PluginSlot::Fx(0),
            PluginSlot::Fx(1),
            PluginSlot::Fx(9),
        ] {
            assert_eq!(
                slot_named(&slot.to_string()),
                Some(slot),
                "{slot} did not round-trip"
            );
        }
    }
}
