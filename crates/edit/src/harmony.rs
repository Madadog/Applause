//! **The harmony of the song** — which chord and which key, where, kept up to
//! date as it is edited.
//!
//! The working out is `applause_music::detect`'s, which knows nothing about a
//! document. This module is the two things between: [`input`], which says what
//! of a document the analysis gets to hear, and [`Reader`], which holds the
//! last answer and decides when to ask again.
//!
//! Anything that wants to know what the song is doing (the chord lane, the
//! piano roll's shading, a bass line to be written) reads the one answer:
//! `reader.read().at(tick)`.
//!
//! # What is heard
//!
//! The notes that would sound if every track were unmuted. A muted *clip* is a
//! clip left out of the song, so it is left out here; a muted or unsoloed
//! *track* still counts, because a chord does not change when somebody listens
//! to the drums alone. A track that should not count can say so itself, with
//! [`Use::Never`].
//!
//! # When it is asked again
//!
//! Never while a gesture is under way: a note dragged up an octave passes
//! through eleven harmonies nobody meant. Nor while edits keep coming, as they
//! do from a fader on a control surface: finding out whether a note moved means
//! reading every note there is, which in a long song is most of a frame. So an
//! edit is looked at on the first frame that brings no other.
//!
//! Then at once if the song is short, and on a thread of its own if it is long,
//! with the old answer standing until the new one arrives. An edit that moves no
//! note (a fader, a colour) is noticed, and nothing is worked out again.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

use applause_model::clip::Clip;
use applause_model::document::Document;
use applause_model::ids::{ClipId, NoteId};
use applause_model::note::Note;
use applause_model::track::Track;
use applause_model::tuning::Tuning;
use applause_music::detect::{analyse, TrackNotes};
use applause_music::Pattern;
use applause_time::MusicalTime;
pub use applause_music::PatternNote;

pub use applause_music::detect::{
    notes, Analysis, ChordPin, Figure, Harmony, Input, NoteLabel, Tone, TrackVerdict, Use, Why,
};
pub use applause_music::theory::{Chord, ChordSpan, Key, KeySpan, Mode, PitchClass, Quality};

/// A song this short is worked out on the spot, in a millisecond or so: some
/// seven microseconds a beat. Any longer and the frame it happened in would be
/// a late one.
const SHORT_NOTES: usize = 3000;
const SHORT_BEATS: i64 = 128;

/// What the analysis gets to hear of a document.
pub fn input(doc: &Document) -> Input {
    Input {
        tracks: doc.tracks.iter().map(|t| heard(t, doc.tuning_of(t.id))).collect(),
        tempo: doc.tempo.clone(),
        chord_pins: doc.harmony.chords.clone(),
        key_pins: doc.harmony.keys.clone(),
        said: said(doc),
    }
}

/// The chords that loops in the song were made over, if they were given some and are as they
/// were written: what a bass line goes over is not to be guessed from the bass line.
fn said(doc: &Document) -> Vec<ChordSpan> {
    let mut out: Vec<ChordSpan> = Vec::new();
    for c in (doc.tracks.iter().filter(|t| !is_kit(t))).flat_map(|t| &t.clips) {
        let Some(made) = c.made.as_ref().filter(|m| !c.muted && m.is_as_written(c)) else { continue };
        let Some(changes) = &made.recipe.changes else { continue };
        let here = doc.tempo.segments().iter().rev().find(|s| MusicalTime::from_beats(s.start_beat) <= c.start);
        let Some(meter) = here.map(|s| (s.numer, s.denom)) else { continue };
        let bar = Pattern::bar(meter).0.max(1);
        let (first, over) = (made.from.0.div_euclid(bar), made.from.0.rem_euclid(bar));
        let bars = (c.len.0 + over).div_euclid(bar) + 1;
        for s in changes.over(meter, first, bars as u32) {
            let from = s.at.0 - over;
            let (at, end) = (from.max(0), (from + s.len.0).min(c.len.0));
            let span = ChordSpan { at: c.start + MusicalTime(at), len: MusicalTime(end - at), ..s };
            // Of a band, each player's part says the same.
            if end > at && !out.contains(&span) {
                out.push(span);
            }
        }
    }
    out
}

fn heard(t: &Track, tuning: Option<&Tuning>) -> TrackNotes {
    TrackNotes {
        name: t.name.clone(),
        drums: is_kit(t),
        usage: t.harmony,
        notes: song_notes(t, tuning),
    }
}

/// A track's notes where they sound in the song: muted clips left out, and what
/// hangs over the end of a clip cut off.
pub fn song_notes(t: &Track, tuning: Option<&Tuning>) -> Vec<PatternNote> {
    let mut out = Vec::new();
    for c in t.clips.iter().filter(|c| !c.muted) {
        for n in c.notes.iter().filter(|n| n.start < c.len) {
            out.push(PatternNote {
                at: c.start + n.start,
                len: n.len.min(c.len - n.start),
                pitch: heard_key(tuning, n),
                velocity: n.velocity,
            });
        }
    }
    out.sort_by_key(|n| (n.at, n.pitch));
    out
}

/// The note of the ordinary keyboard nearest to what one sounds: chords and keys
/// have their names from there, whatever the song is tuned to.
fn heard_key(tuning: Option<&Tuning>, n: &Note) -> u8 {
    let sounds = applause_model::tuning::pitch(tuning, n);
    sounds.map_or(n.pitch, |p| p.round().clamp(0.0, 127.0) as u8)
}

/// What each note of a track is, in the harmony it sounds in.
pub type Labels = HashMap<(ClipId, NoteId), NoteLabel>;

/// Label a track's notes. The clips that sound are read as the one line they
/// are, so a passing note at the end of a clip resolves into the next; a muted
/// clip is another version of the same bars, and is read by itself.
pub fn labels(heard: &Analysis, t: &Track, tuning: Option<&Tuning>) -> Labels {
    let mut out = Labels::new();
    let mut read = |clips: &[&Clip]| {
        let mut notes: Vec<_> = (clips.iter())
            .flat_map(|c| {
                c.notes.iter().map(|n| {
                    let note = PatternNote {
                        at: c.start + n.start,
                        len: n.len,
                        pitch: heard_key(tuning, n),
                        velocity: n.velocity,
                    };
                    ((c.id, n.id), note)
                })
            })
            .collect();
        notes.sort_by_key(|(_, n)| (n.at, n.pitch));
        let (ids, notes): (Vec<_>, Vec<_>) = notes.into_iter().unzip();
        out.extend(ids.into_iter().zip(heard.label(&notes)));
    };
    let (muted, sounding): (Vec<_>, Vec<_>) = t.clips.iter().partition(|c| c.muted);
    read(&sounding);
    for c in muted {
        read(&[c]);
    }
    out
}

/// Whether a track is known to be a drum kit, whatever it plays: somebody said
/// so, or its instrument is one.
pub fn is_kit(t: &Track) -> bool {
    t.is_kit()
}

/// The harmony of a document, worked out there and then.
pub fn of(doc: &Document) -> Analysis {
    analyse(&input(doc))
}

/// The last answer, and the means of getting the next.
///
/// One per open project: it belongs to a document the way an undo history does.
#[derive(Default)]
pub struct Reader {
    latest: Arc<Analysis>,
    /// What `latest` was worked out from, or is being.
    heard: Option<Arc<Input>>,
    /// The document as last read: which one, and its revision.
    seen: Option<(u64, u64)>,
    /// The document as of the last look, which is read once it stands still.
    passing: Option<(u64, u64)>,
    changes: u64,
    working: Option<Receiver<Analysis>>,
}

impl Reader {
    /// The harmony as last worked out. Cheap to hold on to.
    pub fn read(&self) -> &Arc<Analysis> {
        &self.latest
    }

    /// Whether an answer is still being worked out.
    pub fn is_working(&self) -> bool {
        self.working.is_some()
    }

    /// How many times the notes have turned out to be different. What was made
    /// from them (a track's labels) is good for as long as this and
    /// [`read`](Self::read) are the same.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// Look at the document, once a frame. `version` is which document it is
    /// and its revision; `busy` is whether a gesture is under way, in which
    /// case the old answer stands until it ends.
    ///
    /// `wake` asks for another frame. It is called at once when there is an
    /// edit to be read in the next one, and from another thread when an answer
    /// that took a while is ready to be collected.
    pub fn look(
        &mut self,
        doc: &Document,
        version: (u64, u64),
        busy: bool,
        wake: impl FnOnce() + Send + 'static,
    ) {
        self.collect();
        // One question at a time. The next look after an answer asks about
        // whatever the document has become by then.
        if busy || self.working.is_some() || self.seen == Some(version) {
            return;
        }
        if self.passing.replace(version) != Some(version) {
            wake();
            return;
        }
        self.ask(doc, version, wake);
    }

    /// Read the document and, if its notes are not the ones last heard, work
    /// out what they say.
    fn ask(&mut self, doc: &Document, version: (u64, u64), wake: impl FnOnce() + Send + 'static) {
        self.seen = Some(version);
        let input = input(doc);
        if self.heard.as_deref() == Some(&input) {
            return;
        }
        self.changes += 1;
        let input = Arc::new(input);
        let notes: usize = input.tracks.iter().map(|t| t.notes.len()).sum();
        let end = (input.tracks.iter())
            .filter_map(|t| t.notes.last())
            .map(|n| n.at.0)
            .max()
            .unwrap_or(0);
        if notes <= SHORT_NOTES && end <= SHORT_BEATS * applause_time::MusicalTime::BEAT.0 {
            self.latest = Arc::new(analyse(&input));
        } else {
            let (tx, rx) = channel();
            let question = input.clone();
            std::thread::spawn(move || {
                let _ = tx.send(analyse(&question));
                wake();
            });
            self.working = Some(rx);
        }
        self.heard = Some(input);
    }

    /// The harmony of the document as it is now, waited for if need be: for
    /// something about to be written from it, rather than drawn.
    pub fn settle(&mut self, doc: &Document, version: (u64, u64)) -> &Arc<Analysis> {
        loop {
            if let Some(rx) = self.working.take() {
                match rx.recv() {
                    Ok(a) => self.latest = Arc::new(a),
                    Err(_) => self.heard = None,
                }
            }
            if self.seen != Some(version) {
                self.ask(doc, version, || {});
            }
            if self.working.is_none() {
                return &self.latest;
            }
        }
    }

    fn collect(&mut self) {
        let Some(rx) = &self.working else { return };
        match rx.try_recv() {
            Ok(a) => {
                self.latest = Arc::new(a);
                self.working = None;
            }
            Err(TryRecvError::Empty) => {}
            // The thread died. Forget the question, so it can be asked again
            // after the next edit.
            Err(TryRecvError::Disconnected) => {
                self.working = None;
                self.heard = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::clip::ClipCommand;
    use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
    use applause_model::note::NoteCommand;
    use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
    use applause_model::track::{TrackCommand, TrackKind};
    use applause_time::MusicalTime;

    const B: MusicalTime = MusicalTime::BEAT;

    fn doc() -> Document {
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Midi,
            name: "keys".into(),
        });
        d
    }

    /// A clip of `bars` bars at `bar`, the chord held through each.
    fn clip(d: &mut Document, id: u64, bar: i64, bars: i64, pitches: &[u8]) {
        let (track, clip) = (TrackId(1), ClipId(id));
        d.apply(ClipCommand::AddMidi {
            track,
            clip,
            start: B * 4 * bar,
            len: B * 4 * bars,
        });
        for b in 0..bars {
            for (i, p) in pitches.iter().enumerate() {
                d.apply(NoteCommand::Add {
                    track,
                    clip,
                    note: NoteId(id * 10_000 + (b * 10) as u64 + i as u64),
                    pitch: *p,
                    start: B * 4 * b,
                    len: B * 4,
                    velocity: 0.8,
                });
            }
        }
    }

    const C: [u8; 3] = [60, 64, 67];
    const G: [u8; 3] = [55, 59, 62];

    fn chord(a: &Analysis, bar: i64) -> String {
        let at = a.at(B * (4 * bar + 1));
        at.chord.map_or("-".into(), |c| c.name(at.key))
    }

    #[test]
    fn a_document_is_heard_where_its_clips_put_it() {
        let mut d = doc();
        clip(&mut d, 10, 2, 1, &C);
        clip(&mut d, 11, 3, 1, &G);
        // A clip cut short is heard short; a muted one is not heard.
        d.apply(ClipCommand::Resize {
            track: TrackId(1),
            clip: ClipId(11),
            len: B * 2,
        });
        clip(&mut d, 12, 4, 1, &C);
        d.apply(ClipCommand::SetMuted {
            track: TrackId(1),
            clip: ClipId(12),
            muted: true,
        });
        let heard = input(&d);
        let end = heard.tracks[0].notes.iter().map(|n| n.at + n.len).max();
        assert_eq!(end, Some(B * 14));
        let a = of(&d);
        assert_eq!([chord(&a, 2), chord(&a, 3), chord(&a, 4)], ["C", "G", "-"]);
    }

    #[test]
    fn a_line_is_labelled_across_the_clips_it_is_cut_into() {
        let mut d = doc();
        clip(&mut d, 10, 0, 2, &C);
        d.apply(TrackCommand::Add {
            id: TrackId(2),
            kind: TrackKind::Midi,
            name: "lead".into(),
        });
        // E, then an F a beat before the bar line, then G in the next clip.
        for (id, start, notes) in [
            (20, 0, vec![(64u8, 0, 7), (65, 7, 1)]),
            (21, 4, vec![(67, 0, 8)]),
        ] {
            let (track, clip) = (TrackId(2), ClipId(id));
            d.apply(ClipCommand::AddMidi {
                track,
                clip,
                start: B * start,
                len: B * 4,
            });
            for (i, (pitch, at, len)) in notes.into_iter().enumerate() {
                d.apply(NoteCommand::Add {
                    track,
                    clip,
                    note: NoteId(id * 100 + i as u64),
                    pitch,
                    start: B * at / 2,
                    len: B * len / 2,
                    velocity: 0.8,
                });
            }
        }
        let heard = of(&d);
        let l = labels(&heard, &d.tracks[1], None);
        assert_eq!(l[&(ClipId(20), NoteId(2000))].tone, Tone::Chord(4));
        let f = l[&(ClipId(20), NoteId(2001))];
        assert_eq!((f.tone, f.figure), (Tone::Scale, Some(Figure::Passing)));
        assert_eq!(l[&(ClipId(21), NoteId(2100))].tone, Tone::Chord(7));
    }

    #[test]
    fn a_soundfonts_percussion_bank_is_a_kit() {
        let mut d = doc();
        d.apply(PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            id: ProcessorId(1),
            plugin: PluginRef::soundfont("/banks/gm.sf2"),
        });
        assert!(!is_kit(&d.tracks[0]));
        for (preset, kit) in [(0.0, false), (128.0 * 128.0 + 8.0, true)] {
            d.apply(PluginCommand::SetParam {
                track: TrackId(1),
                slot: PluginSlot::Instrument,
                param: 0,
                value: preset,
            });
            assert_eq!(is_kit(&d.tracks[0]), kit, "{preset}");
        }
    }

    #[test]
    fn the_drum_machine_is_a_kit_whatever_it_plays() {
        let mut d = doc();
        d.apply(PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            id: ProcessorId(1),
            plugin: PluginRef::Builtin(BuiltinId::DrumMachine),
        });
        assert!(is_kit(&d.tracks[0]));
    }

    #[test]
    fn the_answer_waits_for_a_gesture_to_end() {
        let mut d = doc();
        let mut r = Reader::default();
        clip(&mut d, 10, 0, 1, &C);
        for _ in 0..3 {
            r.look(&d, (0, 1), true, || {});
        }
        assert_eq!(chord(r.read(), 0), "-");
        look(&mut r, &d, (0, 1));
        assert_eq!(chord(r.read(), 0), "C");
    }

    /// Two frames with nothing going on, which is what it takes.
    fn look(r: &mut Reader, d: &Document, version: (u64, u64)) {
        for _ in 0..2 {
            r.look(d, version, false, || {});
        }
    }

    #[test]
    fn edits_that_keep_coming_are_read_when_they_stop() {
        // A fader on a control surface, an edit a frame: reading the document
        // each time would be most of the frame.
        let mut d = doc();
        let mut r = Reader::default();
        clip(&mut d, 10, 0, 1, &C);
        let woken = std::sync::atomic::AtomicU32::new(0);
        let woken = Arc::new(woken);
        for revision in 1..50 {
            let w = woken.clone();
            r.look(&d, (0, revision), false, move || {
                w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            });
            assert_eq!(r.changes(), 0, "read at revision {revision}");
        }
        // Each asked for the frame that would have read it.
        assert_eq!(woken.load(std::sync::atomic::Ordering::Relaxed), 49);
        r.look(&d, (0, 49), false, || {});
        assert_eq!((r.changes(), chord(r.read(), 0)), (1, "C".into()));
    }

    #[test]
    fn an_edit_that_moves_no_note_keeps_the_same_answer() {
        let mut d = doc();
        let mut r = Reader::default();
        clip(&mut d, 10, 0, 1, &C);
        look(&mut r, &d, (0, 1));
        let first = r.read().clone();
        d.apply(TrackCommand::SetGain {
            id: TrackId(1),
            db: -3.0,
        });
        look(&mut r, &d, (0, 2));
        assert!(Arc::ptr_eq(&first, r.read()));
        // Another project may well be at the same revision.
        look(&mut r, &Document::default(), (1, 2));
        assert!(r.read().chords.is_empty());
    }

    #[test]
    fn a_long_song_is_worked_out_elsewhere_and_collected() {
        let mut d = doc();
        for i in 0..60 {
            clip(
                &mut d,
                10 + i,
                i as i64 * 2,
                2,
                if i % 2 == 0 { &C } else { &G },
            );
        }
        let mut r = Reader::default();
        let (tx, rx) = channel();
        r.look(&d, (0, 1), false, || {});
        r.look(&d, (0, 1), false, move || tx.send(()).unwrap());
        assert!(r.is_working());
        assert_eq!(chord(r.read(), 0), "-", "the old answer until then");
        rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        r.look(&d, (0, 1), false, || {});
        assert!(!r.is_working());
        assert_eq!([chord(r.read(), 0), chord(r.read(), 2)], ["C", "G"]);

        // And waited for, by something that needs it now.
        clip(&mut d, 900, 120, 1, &C);
        assert_eq!(chord(r.settle(&d, (0, 2)), 120), "C");
    }
}
