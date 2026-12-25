//! **Pure** tracker-grid ↔ document mapping — the headless-testable heart of the
//! tracker.
//!
//! The tracker owns no sequencer. The authoritative session is
//! [`applause_session::Session`] over an [`applause_model::Document`], and what
//! stays tracker-specific is the *editing surface* — the [`Pattern`] grid the
//! user types into — and the translation between that grid and the document's
//! clips and notes. This module is exactly that translation, factored out of any
//! audio/UI coupling so every function is a plain `(grid, params) -> Vec<Command>`
//! (or the inverse) over owned data, unit-tested with no terminal and no audio
//! device.
//!
//! ## The mapping
//!
//! * Each of the [`N_CHANNELS`] tracker channels is a **MIDI track** with a
//!   built-in [`PolySynth`](applause_plugin::BuiltinId::PolySynth) instrument.
//!   [`channel_track_id`] fixes the id per channel.
//! * The whole pattern is one **MIDI clip per track**, spanning all [`N_ROWS`]
//!   rows. [`channel_clip_id`] fixes the id per channel.
//! * A filled `Note::On` cell is a note: pitch from the cell, start from its
//!   row, length running until the next `On`/`Off` in the same channel (or the
//!   clip end), velocity from a `Cxx` volume effect (else a default).
//!   `Note::Off` ends the running note and adds none of its own.
//! * Row → musical time is a fixed grid scaled by the tracker `speed`, so the
//!   classic "speed 6 = 16th notes" feel is preserved.
//!
//! ## A row is an exact number of ticks
//!
//! This was `f64` beats when the document was, and the conversion is now
//! **exact**: a row is `speed / 24` beats, and at 1920 ticks to the quarter that
//! is `speed * 80` ticks — an integer for every speed. So [`row_to_time`] and
//! [`time_to_row`] are inverses with no tolerance anywhere, and a note typed at
//! row 37 is at row 37 after a save, a load and a tempo change. The old
//! `beats_to_row` had a `floor` that a hair of float error could take the wrong
//! side of.
//!
//! ## Deliberately *not* mapped
//!
//! The legacy per-tick effect engine (portamento, vibrato, arpeggio,
//! volume-slide) modulated a bespoke sine voice per sample. Those have no clean
//! home in a note model (a note is pitch + start + length + velocity), so the
//! effect column is preserved for display and entry but only `Cxx` (channel
//! volume → note velocity) carries meaning.

use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, Document};
use applause_plugin::BuiltinId;
use applause_time::{MusicalTime, PPQN};

use crate::pattern::{Cell, Note, Pattern, N_CHANNELS, N_ROWS};

/// The musical length of one tracker row at `speed`, in ticks.
///
/// A row is `speed / 24` beats — the classic tracker `speed` (ticks per row)
/// scaled so `speed = 6` yields sixteenth notes. At [`PPQN`] that is
/// `speed * 80` ticks exactly, which is why nothing here needs a tolerance.
/// Clamped so a row is never zero-length.
pub fn row_ticks(speed: u32) -> MusicalTime {
    MusicalTime(speed.max(1) as i64 * PPQN / 24)
}

/// Where `row` begins, at `speed`.
pub fn row_to_time(row: usize, speed: u32) -> MusicalTime {
    MusicalTime(row as i64 * row_ticks(speed).0)
}

/// The row whose span contains `at` — the exact inverse of [`row_to_time`],
/// used to put the playhead back on a grid row. Clamped to `0..N_ROWS`.
pub fn time_to_row(at: MusicalTime, speed: u32) -> usize {
    if at.0 <= 0 {
        return 0;
    }
    ((at.0 / row_ticks(speed).0) as usize).min(N_ROWS - 1)
}

/// The total length of the pattern clip, at `speed`.
pub fn pattern_len(speed: u32) -> MusicalTime {
    row_to_time(N_ROWS, speed)
}

/// The stable track id for tracker channel `chan` (0-based). Ids are
/// `1..=N_CHANNELS` so they read naturally and never collide with the clip ids.
pub fn channel_track_id(chan: usize) -> TrackId {
    TrackId(chan as u64 + 1)
}

/// The stable clip id for tracker channel `chan`'s pattern clip. Offset past the
/// track ids so the two id spaces never overlap.
pub fn channel_clip_id(chan: usize) -> ClipId {
    ClipId(chan as u64 + 1 + N_CHANNELS as u64)
}

/// The dedicated **audio (recording) track** — the tracker's "5th channel". It
/// captures the input when armed and the transport is recording, and its takes
/// come back onto the timeline as clips. Sits well above the channel id space.
pub fn audio_track_id() -> TrackId {
    TrackId(100)
}

/// The note id for a note starting at `row` on channel `chan`. A note's identity
/// is its starting cell, so a rebuild of a channel reuses stable ids — which
/// keeps a saved file deterministic across an edit that changed nothing.
fn note_id(chan: usize, row: usize) -> NoteId {
    NoteId(1000 + (chan as u64) * (N_ROWS as u64) + row as u64)
}

/// The velocity a cell carries: a `Cxx` volume effect (`param/64`, clamped to
/// `[0,1]`) sets it, otherwise the default. Mirrors the legacy `0xC` "set
/// volume" command, which scaled a 0..64 value.
fn cell_velocity(cell: &Cell) -> f32 {
    const DEFAULT_VELOCITY: f32 = 0.8;
    if cell.effect.cmd == 0xC {
        (cell.effect.param as f32 / 64.0).clamp(0.0, 1.0)
    } else {
        DEFAULT_VELOCITY
    }
}

/// One note resolved from a channel column, positioned **relative to the clip**
/// (which starts at zero).
#[derive(Clone, Copy, Debug, PartialEq)]
struct ResolvedNote {
    id: NoteId,
    pitch: u8,
    start: MusicalTime,
    len: MusicalTime,
    velocity: f32,
}

/// Resolve channel `chan` of `pattern` into its notes, applying the running-
/// length rule: a `Note::On` opens a note that runs until the next `On`/`Off` in
/// the column (or the clip end); a `Note::Off` closes the open note; empty cells
/// extend it.
fn channel_notes(pattern: &Pattern, chan: usize, speed: u32) -> Vec<ResolvedNote> {
    let row = row_ticks(speed);
    let mut notes = Vec::new();
    // The currently-open note: (start_row, pitch, velocity).
    let mut open: Option<(usize, u8, f32)> = None;

    let close =
        |open: &mut Option<(usize, u8, f32)>, end_row: usize, notes: &mut Vec<ResolvedNote>| {
            if let Some((start_row, pitch, velocity)) = open.take() {
                let start = row_to_time(start_row, speed);
                let len = MusicalTime((end_row - start_row).max(1) as i64 * row.0);
                notes.push(ResolvedNote {
                    id: note_id(chan, start_row),
                    pitch,
                    start,
                    len,
                    velocity,
                });
            }
        };

    for (row, cells) in pattern.iter().enumerate() {
        let cell = cells[chan];
        match cell.note {
            Note::On(pitch) => {
                close(&mut open, row, &mut notes);
                open = Some((row, pitch, cell_velocity(&cell)));
            }
            Note::Off => close(&mut open, row, &mut notes),
            Note::Empty => {}
        }
    }
    // Anything still open runs to the end of the pattern.
    close(&mut open, N_ROWS, &mut notes);
    notes
}

/// The commands that (re)build channel `chan`'s pattern clip from scratch:
/// remove any existing clip, add a fresh full-pattern clip, then add one note
/// per resolved cell.
///
/// Issued as **one batch** (one undo step) by the caller — a per-edit wholesale
/// rebuild of the edited channel, which keeps the mapping pure and total (no
/// per-note diffing) at the cost of resending the channel's small note set on
/// each keystroke. The leading remove is harmless when the clip doesn't exist
/// yet: the model rejects it and records a no-op.
pub fn channel_clip_commands(pattern: &Pattern, chan: usize, speed: u32) -> Vec<Command> {
    let (track, clip) = (channel_track_id(chan), channel_clip_id(chan));
    let mut cmds: Vec<Command> = vec![
        ClipCommand::Remove { track, clip }.into(),
        ClipCommand::AddMidi {
            track,
            clip,
            start: MusicalTime::ZERO,
            len: pattern_len(speed),
        }
        .into(),
    ];
    for n in channel_notes(pattern, chan, speed) {
        cmds.push(
            NoteCommand::Add {
                track,
                clip,
                note: n.id,
                pitch: n.pitch,
                start: n.start,
                len: n.len,
                velocity: n.velocity,
            }
            .into(),
        );
    }
    cmds
}

/// The commands that build the **whole document** from a pattern at
/// `bpm`/`speed`: set the tempo, add the [`N_CHANNELS`] MIDI tracks each with a
/// PolySynth, add the audio track, then build every channel's clip. The
/// from-scratch seed used at startup, issued as one batch so it is one undo
/// step. Assumes a fresh document — it removes nothing.
pub fn setup_commands(pattern: &Pattern, bpm: f32, speed: u32) -> Vec<Command> {
    let mut cmds: Vec<Command> = vec![TempoCommand::Set { bpm: bpm as f64 }.into()];
    for chan in 0..N_CHANNELS {
        let track = channel_track_id(chan);
        cmds.push(
            TrackCommand::Add {
                id: track,
                kind: TrackKind::Midi,
                name: format!("ch{}", chan + 1),
            }
            .into(),
        );
        cmds.push(
            PluginCommand::Insert {
                track,
                slot: PluginSlot::Instrument,
                // The tracker has no automation, so any stable id works; the
                // track id doubles as the id of its sole instrument.
                id: ProcessorId(track.0),
                plugin: PluginRef::Builtin(BuiltinId::PolySynth),
            }
            .into(),
        );
    }
    cmds.push(
        TrackCommand::Add {
            id: audio_track_id(),
            kind: TrackKind::Audio,
            name: "audio".into(),
        }
        .into(),
    );
    for chan in 0..N_CHANNELS {
        cmds.extend(channel_clip_commands(pattern, chan, speed));
    }
    cmds
}

/// Reconstruct the editing [`Pattern`] from a [`Document`] — the inverse of
/// [`setup_commands`], used after loading (or undoing) so the grid shows the
/// music the document holds.
///
/// Each channel's clip notes are placed back on their rows; a velocity that
/// isn't the default is rendered back as a `Cxx` effect, and a `Note::Off` is
/// placed at a note's end row when nothing else starts there, so the grid
/// round-trips the note's extent. Notes on tracks that aren't the tracker's are
/// ignored — a project made elsewhere opens, showing what the grid can show.
pub fn document_to_pattern(document: &Document, speed: u32) -> Pattern {
    let mut pattern = crate::pattern::empty_pattern();
    // `chan` is a channel *index* threaded through the id helpers and used as
    // the column into the row-major `pattern`; there is nothing to iterate by
    // value here.
    #[allow(clippy::needless_range_loop)]
    for chan in 0..N_CHANNELS {
        let Some(track) = document.track(channel_track_id(chan)) else {
            continue;
        };
        let Some(clip) = track.clips.iter().find(|c| c.id == channel_clip_id(chan)) else {
            continue;
        };
        for note in &clip.notes {
            let start_row = time_to_row(note.start, speed);
            let cell = &mut pattern[start_row][chan];
            cell.note = Note::On(note.pitch);
            let vel64 = (note.velocity.clamp(0.0, 1.0) * 64.0).round() as u8;
            if (note.velocity - 0.8).abs() > 1e-3 {
                cell.effect = crate::pattern::Effect {
                    cmd: 0xC,
                    param: vel64.min(64),
                };
            }
            let end_row = time_to_row(note.start + note.len, speed);
            if end_row < N_ROWS
                && end_row != start_row
                && pattern[end_row][chan].note == Note::Empty
            {
                pattern[end_row][chan].note = Note::Off;
            }
        }
    }
    pattern
}

/// Which rows the audio track has recorded material on, as a bitmask.
///
/// A take reaches the timeline as an ordinary clip on the audio track (the
/// session absorbs it), so this reads the *document*, not the engine.
///
/// Presence only, with no peak envelope: the lane says where the audio is and
/// not what it looks like. The session does keep a waveform summary per source
/// ([`applause_session::Peaks`]) that it could draw.
pub fn audio_rows(document: &Document, speed: u32) -> u64 {
    let mut mask = 0u64;
    let Some(track) = document.track(audio_track_id()) else {
        return mask;
    };
    for clip in &track.audio_clips {
        let first = time_to_row(clip.start, speed);
        let last = time_to_row(clip.start + clip.len, speed);
        for row in first..=last.min(N_ROWS - 1) {
            mask |= 1u64 << row;
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pattern::{empty_pattern, Effect};
    use applause_model::History;

    fn on(pitch: u8) -> Cell {
        Cell {
            note: Note::On(pitch),
            effect: Effect::default(),
        }
    }

    fn beats(t: MusicalTime) -> f64 {
        t.beats()
    }

    /// The point of the tick conversion: every row lands on an exact tick, at
    /// every speed, so the grid can never drift against the document.
    #[test]
    fn a_row_is_a_whole_number_of_ticks_at_every_speed() {
        for speed in 1..=32 {
            let row = row_ticks(speed);
            assert!(row.0 > 0, "speed {speed} must not give a zero-length row");
            // Exactly `speed / 24` beats, with nothing lost: this is the claim
            // the rest of the module rests on, and the one a conversion through
            // f64 beats or a different divisor would quietly break.
            assert_eq!(
                row.0 * 24,
                speed as i64 * PPQN,
                "a row at speed {speed} is not exactly {speed}/24 of a beat"
            );
            for r in [0usize, 1, 7, N_ROWS - 1] {
                assert_eq!(
                    time_to_row(row_to_time(r, speed), speed),
                    r,
                    "speed {speed} row {r}"
                );
            }
        }
    }

    #[test]
    fn row_beat_mapping_honours_speed() {
        // speed 6 -> 0.25 beats/row (16th notes)
        assert!((beats(row_ticks(6)) - 0.25).abs() < 1e-12);
        assert!(
            (beats(row_to_time(4, 6)) - 1.0).abs() < 1e-12,
            "4 rows = 1 beat at speed 6"
        );
        assert_eq!(time_to_row(MusicalTime::from_beats(1.0), 6), 4);
        assert_eq!(time_to_row(MusicalTime::ZERO, 6), 0);
        // speed 0 is clamped to 1 (never a zero-length row)
        assert!(row_ticks(0).0 > 0);
        // out-of-range positions clamp into the grid
        assert_eq!(time_to_row(MusicalTime(-5000), 6), 0);
        assert_eq!(time_to_row(MusicalTime(i64::MAX / 2), 6), N_ROWS - 1);
    }

    #[test]
    fn ids_are_disjoint_across_tracks_clips_and_notes() {
        let mut seen = std::collections::HashSet::new();
        for ch in 0..N_CHANNELS {
            assert!(seen.insert(channel_track_id(ch).0), "track id collision");
            assert!(seen.insert(channel_clip_id(ch).0), "clip id collision");
        }
        assert!(seen.insert(audio_track_id().0), "the audio track collides");
        for ch in 0..N_CHANNELS {
            for r in 0..N_ROWS {
                assert!(
                    seen.insert(note_id(ch, r).0),
                    "note id collision at ch{ch} r{r}"
                );
            }
        }
    }

    #[test]
    fn a_single_note_runs_until_the_next_event() {
        let mut p = empty_pattern();
        p[0][0] = on(60);
        p[8][0] = on(62); // the next note ends the first
        let notes = channel_notes(&p, 0, 6);
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].pitch, 60);
        assert_eq!(notes[0].start, MusicalTime::ZERO);
        assert!((beats(notes[0].len) - 2.0).abs() < 1e-12);
        // the second runs to the pattern end (row 64): 64-8 = 56 rows = 14 beats
        assert_eq!(notes[1].pitch, 62);
        assert!((beats(notes[1].start) - 2.0).abs() < 1e-12);
        assert!((beats(notes[1].len) - 14.0).abs() < 1e-12);
    }

    #[test]
    fn note_off_ends_a_note_and_adds_none() {
        let mut p = empty_pattern();
        p[0][0] = on(60);
        p[4][0] = Cell {
            note: Note::Off,
            effect: Effect::default(),
        };
        let notes = channel_notes(&p, 0, 6);
        assert_eq!(
            notes.len(),
            1,
            "Note::Off closes the open note but is not itself a note"
        );
        assert!(
            (beats(notes[0].len) - 1.0).abs() < 1e-12,
            "row 0..4 = 1 beat at speed 6"
        );
    }

    #[test]
    fn cxx_effect_sets_velocity() {
        let mut p = empty_pattern();
        p[0][0] = Cell {
            note: Note::On(60),
            effect: Effect {
                cmd: 0xC,
                param: 32,
            },
        };
        assert!(
            (channel_notes(&p, 0, 6)[0].velocity - 0.5).abs() < 1e-6,
            "Cxx 32/64 = 0.5"
        );
        let mut q = empty_pattern();
        q[0][0] = on(60);
        assert!((channel_notes(&q, 0, 6)[0].velocity - 0.8).abs() < 1e-6);
    }

    #[test]
    fn channel_clip_commands_remove_then_add_then_notes() {
        let mut p = empty_pattern();
        p[0][1] = on(64);
        let cmds = channel_clip_commands(&p, 1, 6);
        assert!(matches!(
            cmds[0],
            Command::Clip(ClipCommand::Remove { track, clip })
                if track == channel_track_id(1) && clip == channel_clip_id(1)
        ));
        assert!(matches!(
            cmds[1],
            Command::Clip(ClipCommand::AddMidi { track, clip, start, .. })
                if track == channel_track_id(1)
                    && clip == channel_clip_id(1)
                    && start == MusicalTime::ZERO
        ));
        assert!(matches!(
            cmds[2],
            Command::Note(NoteCommand::Add { pitch: 64, .. })
        ));
        assert_eq!(cmds.len(), 3);
    }

    #[test]
    fn setup_then_apply_builds_tracks_clips_and_notes() {
        let mut p = empty_pattern();
        p[0][0] = on(60);
        p[16][0] = on(67);
        p[0][2] = on(72);

        let mut doc = Document::default();
        for c in setup_commands(&p, 125.0, 6) {
            let events = doc.apply(c.clone());
            // The only legitimately-rejected command is the leading clip remove
            // each channel rebuild emits (no clip exists yet on the first
            // setup); that is the documented harmless no-op.
            if events.is_empty() {
                assert!(
                    matches!(c, Command::Clip(ClipCommand::Remove { .. })),
                    "unexpectedly rejected: {c:?}"
                );
            }
        }

        assert!((doc.tempo.bpm_at(0.0) - 125.0).abs() < 1e-9);
        assert_eq!(doc.tracks.len(), N_CHANNELS + 1);
        assert_eq!(doc.track(audio_track_id()).unwrap().kind, TrackKind::Audio);
        for ch in 0..N_CHANNELS {
            let t = doc.track(channel_track_id(ch)).unwrap();
            assert_eq!(t.kind, TrackKind::Midi);
            assert!(matches!(
                t.instrument.as_ref().map(|i| &i.plugin),
                Some(PluginRef::Builtin(BuiltinId::PolySynth))
            ));
            assert_eq!(t.clips.len(), 1, "one full-pattern clip per channel");
        }
        assert_eq!(
            doc.track(channel_track_id(0)).unwrap().clips[0].notes.len(),
            2
        );
        assert_eq!(
            doc.track(channel_track_id(2)).unwrap().clips[0].notes.len(),
            1
        );
    }

    #[test]
    fn a_pattern_round_trips_through_the_document() {
        let mut p = empty_pattern();
        p[0][0] = on(60);
        p[16][0] = on(67);
        p[8][3] = Cell {
            note: Note::On(48),
            effect: Effect {
                cmd: 0xC,
                param: 32,
            },
        };
        let mut doc = Document::default();
        for c in setup_commands(&p, 120.0, 6) {
            doc.apply(c);
        }
        let back = document_to_pattern(&doc, 6);
        assert_eq!(back[0][0].note, Note::On(60));
        assert_eq!(back[16][0].note, Note::On(67));
        assert_eq!(back[8][3].note, Note::On(48));
        // the non-default velocity returns as a Cxx effect (32/64 = 0.5)
        assert_eq!(back[8][3].effect.cmd, 0xC);
        assert_eq!(back[8][3].effect.param, 32);
    }

    #[test]
    fn one_channel_edit_is_one_undo_step() {
        let mut h = History::new(Document::default());
        let empty = empty_pattern();
        h.edit_all(setup_commands(&empty, 120.0, 6));
        let after_setup = h.document().clone();

        let mut p = empty;
        p[0][0] = on(60);
        let events = h.edit_all(channel_clip_commands(&p, 0, 6));
        assert!(!events.is_empty());
        assert_eq!(
            h.document().track(channel_track_id(0)).unwrap().clips[0]
                .notes
                .len(),
            1,
            "the note landed"
        );

        assert!(h.can_undo());
        h.undo();
        assert_eq!(
            h.document(),
            &after_setup,
            "one undo reverts the whole channel rebuild"
        );
    }

    /// The lane the UI draws under the grid, now read off the document rather
    /// than out of a structural mirror the audio thread maintained.
    #[test]
    fn a_recorded_clip_lights_the_rows_it_covers() {
        use applause_model::clip::{AudioClip, AudioSource};
        let mut doc = Document::default();
        for c in setup_commands(&empty_pattern(), 120.0, 6) {
            doc.apply(c);
        }
        let track = doc.track_mut(audio_track_id()).unwrap();
        track.audio_clips.push(AudioClip::new(
            ClipId(9000),
            AudioSource::Take(1),
            row_to_time(4, 6),
            MusicalTime(row_ticks(6).0 * 3),
            0,
        ));
        let mask = audio_rows(&doc, 6);
        for row in 0..N_ROWS {
            let lit = mask & (1 << row) != 0;
            assert_eq!(lit, (4..=7).contains(&row), "row {row}");
        }
    }

    #[test]
    fn an_empty_audio_track_lights_nothing() {
        assert_eq!(audio_rows(&Document::default(), 6), 0);
    }
}
