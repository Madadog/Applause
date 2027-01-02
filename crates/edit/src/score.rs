//! **The song as a score**: which notes of a document a page of music is made
//! from, and the page kept up to date as they are edited.
//!
//! The reading and the writing are `applause_music::notation`'s, which knows
//! nothing about a document. This module is the two things between, as
//! [`harmony`](crate::harmony) is for the chords: what each track gives the
//! score, and a [`Score`] that remembers the answer and knows when to ask
//! again.
//!
//! # When it is asked again
//!
//! [`Score::look`] is called every frame and does nothing until the document is
//! a new revision. Then each track on show is *fingerprinted*, which reads its
//! notes and nothing else, and only a track whose fingerprint changed is read
//! again, and that only when somebody draws it. Below that a
//! [`Part`] keeps every bar it has written out, and writes a bar again only if
//! something in it is different. So a fader costs a fingerprint, and an edited
//! note costs its track's reading and one or two bars.

use std::collections::BTreeMap;
use std::sync::Arc;

use applause_model::document::Document;
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::track::{Track, TrackKind};
use applause_music::detect::{Analysis, Why};
use applause_music::notation::dynamics::{self, Signs, Touch};
use applause_music::notation::engrave::Shaped;
use applause_music::notation::kit::general_midi;
use applause_music::notation::{bar_at, bars, feel, xml, Feel, KitMap, Options, Played};
use applause_time::{MusicalTime, TempoMap};

pub use applause_music::notation::{
    clef, dynamics as loudness, engrave, kit, metre, space, spell, tab, Bar, Clef, Neck, NoteRef, Part, Setting, Swing, Tab, Value, WHOLE,
};

/// How many empty bars there are to write in past the end of the music.
const BLANK: i64 = 32;

/// Which drum each note number of a track plays, if it is a drum track: **the
/// one place that decides it**. It is the track's own drum map, the same one
/// the drum roll names its lanes from; a track that only sounds like drums to
/// the harmony reader is read as General MIDI. One whose drums are shown on
/// piano keys has notes here too.
pub fn kit_map(t: &Track, heard: Option<Why>) -> Option<KitMap> {
    if t.drums.as_ref().is_some_and(|d| d.piano) {
        return None;
    }
    if let Some(map) = crate::drums::map_of(t) {
        let map = map.get();
        return Some(std::array::from_fn(|n| map.piece(n as u8)));
    }
    matches!(heard, Some(Why::DrumKit | Why::DrumName | Why::DrumNotes)).then(general_midi)
}

/// The same, by the track's id.
pub fn kit_of(doc: &Document, heard: &Analysis, track: TrackId) -> Option<KitMap> {
    let i = doc.tracks.iter().position(|t| t.id == track)?;
    kit_map(&doc.tracks[i], verdict(doc, heard, i))
}

/// The harmony reader's verdict on the `i`th track, if it was of this document.
fn verdict(doc: &Document, heard: &Analysis, i: usize) -> Option<Why> {
    let same = heard.tracks.len() == doc.tracks.len();
    heard.tracks.get(i).filter(|_| same).map(|v| v.why)
}

/// A note's two numbers, as the score carries them.
pub fn name_of(clip: ClipId, note: NoteId) -> NoteRef {
    NoteRef {
        clip: clip.0,
        note: note.0,
    }
}

pub fn clip_of(n: NoteRef) -> ClipId {
    ClipId(n.clip)
}

pub fn note_of(n: NoteRef) -> NoteId {
    NoteId(n.note)
}

/// How closely to read, for a whole score.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Look {
    /// The fastest note to write: 3 an eighth, 4 a sixteenth, 5 a
    /// thirty-second.
    pub finest: u8,
    /// Write swung notes straight, and say so.
    pub swing: bool,
    /// Write how loud it is: levels, hairpins and accents.
    pub dynamics: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            finest: 5,
            swing: true,
            dynamics: true,
        }
    }
}

/// One track to show, and the clef to show it in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Want {
    pub track: TrackId,
    pub setting: Setting,
    /// What it is written as tablature for, if it is.
    pub neck: Option<Neck>,
}

/// What is written on a track's notes: words to sing, or ways of playing, as
/// they are read at a glance.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Words {
    pub of: BTreeMap<NoteRef, String>,
    /// When each is sung, in order.
    pub at: Vec<(MusicalTime, NoteRef)>,
}

/// One track's part, and what it was made from.
#[derive(Default)]
struct Kept {
    print: u64,
    notes: Vec<Played>,
    feel: Feel,
    how: Options,
    part: Part,
    words: Words,
    /// How hard each note is struck, and the phrase it is in.
    touch: BTreeMap<NoteRef, (f32, Option<u64>)>,
    signs: Signs,
    /// Something it was read from has changed since.
    stale: bool,
}

/// A score of some of a document's tracks. One per view of one project.
#[derive(Default)]
pub struct Score {
    seen: Option<(u64, u64)>,
    heard: Arc<Analysis>,
    look: Look,
    want: Vec<Want>,
    open: Vec<ClipId>,
    tempo: Option<TempoMap>,
    bars: Vec<Bar>,
    music: usize,
    swing: Option<Swing>,
    parts: BTreeMap<TrackId, Kept>,
    /// Counts up whenever any bar may have come out different.
    stamp: u64,
    /// How many times a track has been read: what a test counts.
    pub reads: usize,
}

impl Score {
    /// Keep up with the document. `version` is which one it is and its
    /// revision. `open` are clips being edited, which are shown even if they
    /// are muted.
    pub fn look(
        &mut self,
        doc: &Document,
        version: (u64, u64),
        heard: &Arc<Analysis>,
        want: &[Want],
        open: &[ClipId],
        look: Look,
    ) {
        let same = self.seen == Some(version)
            && Arc::ptr_eq(&self.heard, heard)
            && self.look == look
            && self.want == want
            && self.open == open;
        if same {
            return;
        }
        if self.seen.is_none_or(|(which, _)| which != version.0) {
            self.parts.clear();
            self.tempo = None;
        }
        self.seen = Some(version);
        let reheard = self.heard.chords != heard.chords || self.heard.keys != heard.keys;
        self.heard = heard.clone();
        let redynamic = self.look.dynamics != look.dynamics;
        self.look = look;
        self.want = want.to_vec();
        self.open = open.to_vec();
        let was = self.music;
        let rebarred = self.rule(doc, reheard) || self.music != was;

        self.parts.retain(|t, _| want.iter().any(|w| w.track == *t));
        let mut total = Feel::default();
        let mut rewritten = false;
        for (i, t) in doc.tracks.iter().enumerate() {
            let Some(w) = want.iter().find(|w| w.track == t.id) else {
                continue;
            };
            let kept = self.parts.entry(t.id).or_default();
            let print = fingerprint(t, open);
            if kept.print != print || kept.part.clefs().is_empty() {
                kept.print = print;
                kept.notes = played(t, open);
                kept.touch = touch(t, open);
                kept.feel = feel(&kept.notes, &self.bars);
                kept.stale = true;
            }
            let words = words(t, open);
            rewritten |= kept.words != words;
            kept.words = words;
            kept.stale |= rebarred || reheard || redynamic;
            total.add(&kept.feel);
            let kit = kit_map(t, verdict(doc, heard, i));
            let how = Options {
                setting: w.setting,
                neck: w.neck,
                finest: look.finest,
                swing: kept.how.swing,
                kit: match (&kept.how.kit, kit) {
                    (Some(was), Some(now)) if **was == now => Some(was.clone()),
                    (_, now) => now.map(Arc::new),
                },
            };
            if kept.how != how {
                kept.how = how;
                kept.stale = true;
            }
        }
        self.swing = total.swing().filter(|_| look.swing);
        for kept in self.parts.values_mut() {
            if kept.how.swing != self.swing {
                kept.how.swing = self.swing;
                kept.stale = true;
            }
        }
        if rebarred || rewritten || self.parts.values().any(|k| k.stale) {
            self.stamp += 1;
        }
    }

    /// Lay out the bars again if the tempo map, the key or the end of the song
    /// has moved.
    fn rule(&mut self, doc: &Document, reheard: bool) -> bool {
        let end = (doc.tracks.iter())
            .filter(|t| t.kind == TrackKind::Midi)
            .flat_map(|t| &t.clips)
            .map(|c| c.start + c.len)
            .max()
            .unwrap_or_default();
        let last = self.bars.last().map_or(0, Bar::end);
        let room = last - end.0;
        let blank = BLANK * WHOLE;
        let fits = (blank / 2..blank * 2).contains(&room);
        let stale = reheard || !fits || self.tempo.as_ref() != Some(&doc.tempo);
        if stale {
            let to = end + MusicalTime(blank);
            let new = bars(&doc.tempo, &self.heard.keys, to);
            self.tempo = Some(doc.tempo.clone());
            self.music = bar_at(&new, (end.0 - 1).max(0)) + 1;
            let changed = new != self.bars;
            self.bars = new;
            return changed;
        }
        self.music = bar_at(&self.bars, (end.0 - 1).max(0)) + 1;
        false
    }

    /// Every bar, with some empty ones after the last that has music in it.
    pub fn bars(&self) -> &[Bar] {
        &self.bars
    }

    /// How many bars the music takes.
    pub fn music(&self) -> usize {
        self.music
    }

    pub fn swing(&self) -> Option<Swing> {
        self.swing
    }

    pub fn heard(&self) -> &Arc<Analysis> {
        &self.heard
    }

    /// A track's part, read again first if it has to be.
    pub fn part(&mut self, track: TrackId) -> Option<&mut Part> {
        let kept = self.parts.get_mut(&track)?;
        if std::mem::take(&mut kept.stale) {
            self.reads += 1;
            kept.part
                .read(&kept.notes, &self.bars, &self.heard.chords, &kept.how);
            let touches: Vec<Touch> = (kept.part.notes().iter().filter(|n| !n.grace))
                .filter_map(|n| {
                    let (velocity, phrase) = *kept.touch.get(&n.id)?;
                    Some(Touch { id: n.id, at: n.at, velocity, phrase })
                })
                .collect();
            kept.signs = dynamics::read(&touches);
            // A drummer's loud and soft are the beat itself.
            if !self.look.dynamics || kept.part.is_drums() {
                kept.signs = Signs { slurs: std::mem::take(&mut kept.signs.slurs), ..Signs::default() };
            }
            kept.part.accent(&kept.signs.accents);
        }
        Some(&mut kept.part)
    }

    /// What a track is written as tablature for, if it is.
    pub fn neck(&mut self, track: TrackId) -> Option<Neck> {
        self.part(track)?.neck().copied()
    }

    /// Where a note is played on that, as it was when the track was last read.
    pub fn place(&self, track: TrackId, note: NoteRef) -> Option<tab::Place> {
        self.parts.get(&track)?.part.place(note)
    }

    /// What is written on a track's notes, if anything is.
    pub fn words(&self, track: TrackId) -> Option<&Words> {
        let words = &self.parts.get(&track)?.words;
        (!words.at.is_empty()).then_some(words)
    }

    /// How loud a track is and its slurs, as it was when it was last read.
    pub fn signs(&self, track: TrackId) -> Option<&Signs> {
        Some(&self.parts.get(&track)?.signs)
    }

    /// One bar of one of a track's staves.
    pub fn bar(&mut self, track: TrackId, staff: usize, bar: usize) -> Arc<Shaped> {
        if self.part(track).is_none() {
            return Arc::default();
        }
        let (parts, bars) = (&mut self.parts, &self.bars);
        parts
            .get_mut(&track)
            .map(|k| k.part.bar(bar, staff, bars))
            .unwrap_or_default()
    }

    /// Where things start in a bar of a track, added to `into`.
    pub fn starts(&mut self, track: TrackId, bar: usize, into: &mut Vec<i64>) {
        if self.part(track).is_some() {
            self.parts[&track].part.starts(bar, &self.bars[bar], into);
        }
    }

    /// A number that has changed if any bar of it may have: what a layout is
    /// kept against.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// When a note is written to begin, and for how long, in song time as it
    /// would be played.
    pub fn written(&mut self, track: TrackId, n: NoteRef) -> Option<(MusicalTime, MusicalTime)> {
        let swing = self.swing;
        let (at, len) = self.part(track)?.written_time(n, swing)?;
        Some((MusicalTime(at), MusicalTime(len)))
    }

    /// Written out as MusicXML, every track named, in the order they were
    /// asked for.
    pub fn musicxml(&mut self, doc: &Document, title: &str) -> String {
        for w in self.want.clone() {
            self.part(w.track);
        }
        let lyrics = self
            .parts
            .values()
            .flat_map(|k| k.words.of.clone())
            .collect();
        let signs: Vec<Signs> = (self.want.iter())
            .filter_map(|w| self.signs(w.track).cloned())
            .collect();
        let words: Vec<(i64, String)> = (doc.markers.iter())
            .map(|m| (m.at.0, m.name.clone()))
            .collect();
        let parts = (self.parts.iter_mut())
            .map(|(id, k)| {
                let name = doc.track(*id).map_or(String::new(), |t| t.name.clone());
                (id, (name, &mut k.part))
            })
            .collect::<BTreeMap<_, _>>();
        let mut parts = parts;
        let parts = (self.want.iter())
            .filter_map(|w| parts.remove(&w.track))
            .collect();
        xml::write(xml::Score {
            title,
            bars: &self.bars[..self.music.max(1)],
            parts,
            chords: &self.heard.chords,
            words: &words,
            swing: self.swing.is_some(),
            lyrics: &lyrics,
            signs: &signs,
        })
    }
}

/// Every MIDI track, each in whatever clef suits it.
pub fn everything(doc: &Document) -> Vec<Want> {
    (doc.tracks.iter())
        .filter(|t| t.kind == TrackKind::Midi)
        .map(|t| Want {
            track: t.id,
            setting: Setting::Auto,
            neck: None,
        })
        .collect()
}

/// A document's whole score, read there and then.
pub fn of(doc: &Document, heard: &Arc<Analysis>) -> Score {
    let mut score = Score::default();
    score.look(doc, (0, 0), heard, &everything(doc), &[], Look::default());
    score
}

/// A track's notes where they sound: what hangs over the end of a clip cut
/// off, and muted clips left out but for the ones being edited.
fn played(t: &Track, open: &[ClipId]) -> Vec<Played> {
    let mut out = Vec::new();
    for c in shown(t, open) {
        for n in c.notes.iter().filter(|n| n.start < c.len) {
            out.push(Played {
                id: name_of(c.id, n.id),
                at: c.start + n.start,
                len: n.len.min(c.len - n.start),
                pitch: n.pitch,
                string: n.expression.string,
            });
        }
    }
    out.sort_by_key(|n| (n.at, n.pitch));
    out
}

fn touch(t: &Track, open: &[ClipId]) -> BTreeMap<NoteRef, (f32, Option<u64>)> {
    let of = |c: &applause_model::clip::Clip, n: &applause_model::note::Note| {
        (name_of(c.id, n.id), (n.velocity, n.expression.phrase.map(|p| p.0)))
    };
    shown(t, open).flat_map(|c| c.notes.iter().map(move |n| of(c, n))).collect()
}

fn words(t: &Track, open: &[ClipId]) -> Words {
    let mut out = Words::default();
    for c in shown(t, open) {
        let marked = c.notes.iter().filter(|n| !n.expression.mark.is_empty());
        for n in marked.filter(|n| n.start < c.len) {
            // How a syllable is sung is not a word under the notes.
            let sung = applause_speech::ways::split(&n.expression.mark).0;
            let word = crate::ops::marks::glance(sung);
            if word.is_empty() {
                continue;
            }
            let id = name_of(c.id, n.id);
            out.of.insert(id, word.to_string());
            out.at.push((c.start + n.start, id));
        }
    }
    out.at.sort_unstable();
    out
}

fn shown<'a>(
    t: &'a Track,
    open: &'a [ClipId],
) -> impl Iterator<Item = &'a applause_model::clip::Clip> {
    t.clips.iter().filter(|c| !c.muted || open.contains(&c.id))
}

/// A number that changes when any note of the track does. Not a proof, as no
/// hash is, but the odds are one in 2^64 and the cost of being wrong a bar
/// drawn late.
fn fingerprint(t: &Track, open: &[ClipId]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ t.id.0;
    let mut mix = |v: u64| {
        h = (h.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    };
    for c in shown(t, open) {
        mix(c.id.0);
        mix(c.start.0 as u64);
        mix(c.len.0 as u64);
        for n in &c.notes {
            mix(n.id.0 ^ ((n.pitch as u64) << 56));
            mix((n.start.0 as u64) ^ ((n.len.0 as u64) << 32));
            mix(n.velocity.to_bits() as u64);
            mix(n.expression.phrase.map_or(0, |p| p.0 + 1));
            if let Some(s) = n.expression.string {
                mix(s as u64 + 1);
            }
        }
    }
    h
}
