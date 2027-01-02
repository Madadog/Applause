//! **A song of a loop** — some good bars, played again and again from the intro
//! to the end with this left out here and that come in there.
//!
//! A song is a row of [`Part`]s, each so many bars long and with a say for every
//! track: whether it plays, or comes in half way. There are [`FORMS`] to begin
//! from, which know tracks by what they do ([`Role`]) and not by name. The bars
//! are copied as the sections of a song are ([`super::sections`]), so their
//! automation, chords set by hand and tempo go along, and the stretch they came
//! from is taken out at the end: the song begins where the loop did, and what
//! was after the loop is after the song.

use applause_model::clip::ClipCommand;
use applause_model::document::{Command, Document};
use applause_model::ids::{IdAlloc, TrackId};
use applause_model::marker::MarkerCommand;
use applause_model::track::{Track, TrackKind};
use applause_music::detect::Why;
use applause_time::MusicalTime;

use super::time::{self, Batch};

/// What a track does for a song.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Role {
    Drums,
    Bass,
    /// The first that plays chords.
    Chords,
    /// Any more of those, and what nothing is known of: another layer.
    More,
    Lead,
    Voice,
}

/// What a track does in a part.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Plays {
    #[default]
    No,
    Yes,
    /// From the middle of it on.
    Late,
}

impl Plays {
    /// The next one, for a button that goes round them.
    pub fn next(self) -> Self {
        match self {
            Plays::No => Plays::Yes,
            Plays::Yes => Plays::Late,
            Plays::Late => Plays::No,
        }
    }
}

/// What the drums do at the end of a part, to lead into the next one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum End {
    #[default]
    On,
    /// They stop for the last half bar, so that the next one lands.
    Stop,
    /// A fill in the last bar. Where the drums are not one kit that it can be
    /// played on, they stop.
    Fill,
}

/// One part of the song.
#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    pub name: String,
    pub bars: u32,
    pub end: End,
    /// A say for each track, in the order of [`tracks`].
    pub plays: Vec<Plays>,
}

/// A part of a form: its name, its bars, who plays, who comes in half way, and
/// what the drums do at its end.
type Plan = (&'static str, u32, &'static [Role], &'static [Role], End);

/// A way to lay a song out.
pub struct Form {
    pub name: &'static str,
    pub says: &'static str,
    parts: &'static [Plan],
}

use End::{Fill, On, Stop};
use Role::{Bass, Chords, Drums, Lead, More, Voice};
const ALL: &[Role] = &[Drums, Bass, Chords, More, Lead, Voice];

pub static FORMS: &[Form] = &[
    Form {
        name: "Pop Song",
        says: "Verses and choruses, a bridge before the last chorus",
        parts: &[
            ("Intro", 4, &[Chords], &[Drums], Fill),
            ("Verse 1", 8, &[Drums, Bass, Chords, Voice], &[], Fill),
            ("Chorus 1", 8, ALL, &[], Fill),
            ("Verse 2", 8, &[Drums, Bass, Chords, Voice], &[Lead], Fill),
            ("Chorus 2", 8, ALL, &[], On),
            ("Bridge", 8, &[Chords, More, Voice], &[Bass], Fill),
            ("Chorus 3", 16, ALL, &[], On),
            ("Outro", 4, &[Chords, Lead], &[], On),
        ],
    },
    Form {
        name: "Verse and Hook",
        says: "Long verses over drums and bass, with the whole beat in the hooks",
        parts: &[
            ("Intro", 4, &[Chords, Lead], &[], Stop),
            ("Hook 1", 8, ALL, &[], Fill),
            ("Verse 1", 16, &[Drums, Bass, Voice], &[Chords], Stop),
            ("Hook 2", 8, ALL, &[], Fill),
            ("Verse 2", 16, &[Drums, Bass, Voice], &[Chords], Stop),
            ("Hook 3", 8, ALL, &[], On),
            ("Outro", 4, &[Chords], &[], On),
        ],
    },
    Form {
        name: "Club Track",
        says: "Drums alone to mix in and out of, and two drops after breaks",
        parts: &[
            ("Intro", 16, &[Drums], &[More], On),
            ("Build", 16, &[Drums, Bass], &[Chords], Stop),
            ("Break 1", 16, &[Chords, Voice], &[Lead], On),
            ("Drop 1", 16, ALL, &[], On),
            ("Groove", 16, &[Drums, Bass, More], &[Chords], Fill),
            ("Break 2", 8, &[Chords, Lead, Voice], &[], On),
            ("Drop 2", 16, ALL, &[], On),
            ("Outro", 16, &[Drums], &[], On),
        ],
    },
    Form {
        name: "Slow Build",
        says: "One thing after another comes in, all of it at once, and away again",
        parts: &[
            ("Alone", 8, &[Chords], &[], On),
            ("Joined", 8, &[Chords, Lead], &[More], On),
            ("Deeper", 8, &[Chords, Lead, More, Bass], &[], On),
            ("Moving", 8, &[Drums, Bass, Chords, More], &[Voice], Fill),
            ("Everything", 16, ALL, &[], On),
            ("Gone", 8, &[Chords, Lead], &[], On),
        ],
    },
    Form {
        name: "AABA",
        says: "A tune twice, something else, and the tune again, as the old songs go",
        parts: &[
            ("Intro", 4, &[Chords], &[Bass], On),
            ("A 1", 8, &[Drums, Bass, Chords, Voice], &[], Fill),
            ("A 2", 8, &[Drums, Bass, Chords, Voice, Lead], &[], Fill),
            ("B", 8, &[Bass, Chords, More, Voice], &[], Fill),
            ("A 3", 8, ALL, &[], On),
            ("Ending", 4, &[Chords, Lead], &[], On),
        ],
    },
];

/// The bars a song is made of: from where the loop, or the whole of the song if
/// there is none, begins to where it ends, out to whole bars.
pub fn stretch(doc: &Document, chosen: Option<(MusicalTime, MusicalTime)>) -> Option<(MusicalTime, MusicalTime)> {
    let all = || {
        let of_it = || doc.tracks.iter().filter(|t| t.in_song());
        let notes = of_it().flat_map(|t| t.clips.iter().map(|c| (c.start, c.start + c.len)));
        let sound = of_it().flat_map(|t| t.audio_clips.iter().map(|c| (c.start, c.start + c.len)));
        let spans: Vec<_> = notes.chain(sound).collect();
        Some((spans.iter().map(|s| s.0).min()?, spans.iter().map(|s| s.1).max()?))
    };
    let (from, to) = chosen.or(doc.loop_region).or_else(all)?;
    // The bar line at or before, and the one at or after.
    let from = doc.tempo.start_of_bar(doc.tempo.bar_beat_at(from).bar);
    let to = doc.tempo.next_bar(to - MusicalTime(1));
    (to > from && !tracks(doc, (from, to)).is_empty()).then_some((from, to))
}

/// The tracks that play in a stretch of the song.
pub fn tracks(doc: &Document, (from, to): (MusicalTime, MusicalTime)) -> Vec<TrackId> {
    let over = |start: MusicalTime, len: MusicalTime| start < to && start + len > from;
    let plays = |t: &&Track| {
        t.in_song()
            && (t.clips.iter().any(|c| over(c.start, c.len))
                || t.audio_clips.iter().any(|c| over(c.start, c.len)))
    };
    doc.tracks.iter().filter(plays).map(|t| t.id).collect()
}

/// What each track does, by its name first and then by its notes, one of them the chords
/// that everything else can rest on.
pub fn roles(doc: &Document, tracks: &[TrackId]) -> Vec<Role> {
    let mut all = known(doc, tracks);
    // Something has to hold the quiet parts up.
    if !all.contains(&Chords) {
        let next = [More, Lead].iter().find_map(|r| all.iter().position(|a| a == r));
        if let Some(i) = next {
            all[i] = Chords;
        }
    }
    all
}

/// The same, with no more said than is known.
pub fn known(doc: &Document, tracks: &[TrackId]) -> Vec<Role> {
    let heard = crate::harmony::of(doc);
    let mut chords = false;
    let all = tracks.iter().map(|id| {
        let i = doc.tracks.iter().position(|t| t.id == *id)?;
        let t = &doc.tracks[i];
        named(&t.name).or_else(|| {
            if t.kind != TrackKind::Midi {
                return None;
            }
            Some(match heard.tracks.get(i)?.why {
                Why::DrumKit | Why::DrumName | Why::DrumNotes => Drums,
                Why::Bass => Bass,
                Why::Chords | Why::Broken | Why::HeldAgrees => Chords,
                Why::Line | Why::Chromatic => Lead,
                _ => return None,
            })
        })
    });
    (all.map(|r| r.unwrap_or(More)))
        .map(|r| match r {
            Chords if std::mem::replace(&mut chords, true) => More,
            r => r,
        })
        .collect()
}

/// What a track's name says it does. Words, so that a *Basson* is no bass.
pub fn named(name: &str) -> Option<Role> {
    const WORDS: &[(Role, &[&str])] = &[
        (Bass, &["bass", "sub", "808"]),
        (
            Drums,
            &[
                "drum", "drums", "kick", "snare", "hat", "hats", "hihat", "clap", "claps", "perc",
                "percussion", "beat", "break", "kit", "toms", "cymbals", "ride", "shaker", "conga",
                "congas", "overheads", "oh", "hh", "cymbal", "crash", "tom",
            ],
        ),
        (Voice, &["vocal", "vocals", "vox", "voice", "singer", "choir", "rap", "bv", "bvs", "bgv", "bgvs"]),
        (Lead, &["lead", "solo", "melody", "tune", "hook", "riff"]),
        (Chords, &["chords", "pad", "pads", "keys", "piano", "rhodes", "organ"]),
    ];
    let name = name.to_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).collect();
    // "Bass Drum" is a drum.
    let has = |all: &[&str]| all.iter().any(|w| words.contains(w));
    if has(WORDS[0].1) && !has(&["drum", "drums"]) {
        return Some(Bass);
    }
    WORDS[1..].iter().find(|(_, all)| has(all)).map(|(r, _)| *r)
}

/// What tracks of these names are together, if they are all of one kind: "Drums" of a kick and
/// a snare.
pub fn named_together<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<&'static str> {
    let guitar = |name: &str| {
        let name = name.to_lowercase();
        let mut words = name.split(|c: char| !c.is_alphanumeric());
        words.any(|w| ["guitar", "guitars", "gtr", "gtrs", "gt", "gits"].contains(&w))
    };
    let kind = |name: &str| match named(name) {
        Some(Drums) => Some("Drums"),
        Some(Bass) => Some("Bass"),
        Some(Voice) => Some("Vocals"),
        _ if guitar(name) => Some("Guitars"),
        Some(Chords) => Some("Keys"),
        Some(Lead | More) | None => None,
    };
    let mut kinds = names.into_iter().map(kind);
    let first = kinds.next()??;
    kinds.all(|k| k == Some(first)).then_some(first)
}

impl Form {
    /// This form for tracks that do these things.
    pub fn parts(&self, roles: &[Role]) -> Vec<Part> {
        let there = |set: &[Role]| roles.iter().any(|r| set.contains(r));
        (self.parts.iter())
            .map(|(name, bars, on, late, end)| {
                let mut on = on.to_vec();
                if !there(&on) {
                    // Whoever there is, the quieter first.
                    let first = [Chords, Lead, More, Voice, Bass, Drums];
                    on.extend(first.into_iter().find(|r| roles.contains(r)));
                }
                let mut plays: Vec<Plays> = (roles.iter())
                    .map(|r| match (on.contains(r), late.contains(r)) {
                        (true, _) => Plays::Yes,
                        (_, true) => Plays::Late,
                        _ => Plays::No,
                    })
                    .collect();
                // With few tracks a verse would be the chorus: something waits.
                let everybody = on.len() < ALL.len() && plays.iter().all(|p| *p == Plays::Yes);
                if everybody && roles.len() > 1 {
                    let waits = [Lead, More, Chords, Voice, Bass];
                    let last = |r: &Role| roles.iter().rposition(|x| x == r);
                    if let Some(i) = waits.iter().find_map(last) {
                        plays[i] = Plays::No;
                    }
                }
                Part { name: name.to_string(), bars: *bars, end: *end, plays }
            })
            .collect()
    }
}

/// How long the song of these parts is, for a loop from `from`.
pub fn length(doc: &Document, from: MusicalTime, parts: &[Part]) -> MusicalTime {
    bar(doc, from) * parts.iter().map(|p| i64::from(p.bars)).sum::<i64>()
}

/// A bar of the loop.
fn bar(doc: &Document, from: MusicalTime) -> MusicalTime {
    doc.tempo.next_bar(from) - from
}

/// Put a song of these parts where the loop is. `drums` are the tracks that do
/// what a part has at its [`End`].
pub fn build(
    doc: &Document,
    (from, to): (MusicalTime, MusicalTime),
    parts: &[Part],
    drums: &[TrackId],
    ids: &mut IdAlloc,
    source_samples: impl Fn(MusicalTime) -> u64,
) -> Vec<Command> {
    let len = to - from;
    let (tracks, bar) = (tracks(doc, (from, to)), bar(doc, from));
    if len <= MusicalTime::ZERO || bar <= MusicalTime::ZERO || parts.iter().all(|p| p.bars == 0) {
        return Vec::new();
    }
    let mut b = Batch::new(doc);
    let mut at = to;
    let (kit, mut nth) = (fills::Kit::of(doc, (from, to), drums), 0);
    for part in parts.iter().filter(|p| p.bars > 0) {
        let (start, long) = (at, bar * i64::from(part.bars));
        // As often as it takes, and the last time as much of it as is left.
        while at < start + long {
            let much = len.min(start + long - at);
            let over = (from, from + much);
            let (cmds, _) = super::sections::copy(&b.scratch, over, at, ids, &source_samples);
            b.extend(cmds);
            at += much;
        }
        let inside = |x: MusicalTime| x >= start && x < at;
        let marks: Vec<_> = (b.scratch.markers.iter())
            .filter(|m| inside(m.at))
            .map(|m| m.id)
            .collect();
        for id in marks {
            b.push(MarkerCommand::Remove { id });
        }
        let name = part.name.clone();
        b.push(MarkerCommand::Add { id: ids.marker(), at: start, name });

        for (i, track) in tracks.iter().enumerate() {
            let quiet = match part.plays.get(i).copied().unwrap_or_default() {
                Plays::No => Some((start, at)),
                // A part of one bar has no middle worth waiting for.
                Plays::Late => Some((start, start + bar * i64::from(part.bars / 2))),
                Plays::Yes => None,
            };
            let stops = drums.contains(track)
                && (part.end == Stop || (part.end == Fill && kit.is_none()));
            let breath = stops.then(|| (at - MusicalTime(bar.0 / 2), at));
            for over in quiet.into_iter().chain(breath) {
                silence(&mut b, *track, over, ids, &source_samples);
            }
        }
        if let Some(kit) = kit.as_ref().filter(|_| part.end == Fill) {
            let over = (at - bar, at);
            silence(&mut b, kit.track, over, ids, &source_samples);
            let cmds = kit.fill(&b.scratch, over, nth, ids);
            b.extend(cmds);
            nth += 1;
        }
    }
    let cmds = time::delete(&b.scratch, from, len, ids, &source_samples);
    b.extend(cmds);
    b.cmds
}

/// Take what a track plays in a stretch out.
fn silence(
    b: &mut Batch,
    track: TrackId,
    (from, to): (MusicalTime, MusicalTime),
    ids: &mut IdAlloc,
    source_samples: &impl Fn(MusicalTime) -> u64,
) {
    if to <= from {
        return;
    }
    let (cmds, inside) = time::split_span(&b.scratch, &[track], (from, to), ids, source_samples);
    b.extend(cmds);
    for (track, clip) in inside {
        b.push(ClipCommand::Remove { track, clip });
    }
}

pub mod fills;

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::NoteId;
    use applause_model::note::NoteCommand;
    use applause_model::track::TrackCommand;
    use applause_model::transport::TransportCommand;

    const BAR: MusicalTime = MusicalTime(4 * applause_time::PPQN);

    /// Four bars of a band, a note to a bar, and something after them.
    fn band(names: &[&str]) -> (Document, IdAlloc) {
        let (mut d, mut ids) = (Document::default(), IdAlloc::new());
        for name in names {
            let id = ids.track();
            d.apply(TrackCommand::Add { id, kind: TrackKind::Midi, name: (*name).into() });
            for (start, len) in [(0, 4), (6, 1)] {
                let clip = ids.clip();
                d.apply(ClipCommand::AddMidi { track: id, clip, start: BAR * start, len: BAR * len });
                for i in 0..len {
                    let note: NoteId = ids.note();
                    d.apply(NoteCommand::Add {
                        track: id,
                        clip,
                        note,
                        pitch: 60,
                        start: BAR * i,
                        len: BAR,
                        velocity: 0.8,
                    });
                }
            }
        }
        d.apply(TransportCommand::SetLoop { start: MusicalTime::ZERO, end: BAR * 4 });
        (d, ids)
    }

    /// Which bars a track plays in, counted from 0.
    fn bars(d: &Document, track: usize) -> Vec<i64> {
        let clips = &d.tracks[track].clips;
        let notes = clips.iter().flat_map(|c| {
            let inside = c.notes.iter().filter(|n| n.start >= MusicalTime::ZERO && n.start < c.len);
            inside.map(move |n| (c.start + n.start).0 / BAR.0)
        });
        let mut out: Vec<i64> = notes.collect();
        out.sort_unstable();
        out
    }

    fn make(d: &mut Document, ids: &mut IdAlloc, parts: &[Part]) -> Vec<(String, i64)> {
        let span = stretch(d, None).expect("there is a loop");
        let on = tracks(d, span);
        let drums: Vec<TrackId> = (on.iter().zip(roles(d, &on)))
            .filter(|(_, r)| *r == Drums)
            .map(|(t, _)| *t)
            .collect();
        for c in build(d, span, parts, &drums, ids, |_| 0) {
            d.apply(c);
        }
        d.markers.iter().map(|m| (m.name.to_string(), m.at.0 / BAR.0)).collect()
    }

    #[test]
    fn tracks_of_one_kind_have_a_name_together() {
        let is = |names: &[&str], what| assert_eq!(named_together(names.iter().copied()), what, "{names:?}");
        is(&["01_Kick", "02_Snare", "03_OH"], Some("Drums"));
        is(&["05_Gtr L", "Guitar 2"], Some("Guitars"));
        is(&["Lead Vox", "08_BVs"], Some("Vocals"));
        is(&["Kick", "Bass"], None);
        is(&["a"], None);
        is(&[], None);
    }

    #[test]
    fn a_song_has_its_parts_one_after_the_other_and_each_track_where_it_plays() {
        let (mut d, mut ids) = band(&["Drums", "Bass"]);
        let part = |name: &str, bars, plays: [Plays; 2]| Part {
            name: name.into(),
            bars,
            end: End::On,
            plays: plays.to_vec(),
        };
        let parts = [
            part("One", 2, [Plays::Yes, Plays::No]),
            part("Two", 6, [Plays::Late, Plays::Yes]),
        ];
        assert_eq!(make(&mut d, &mut ids, &parts), [("One".into(), 0), ("Two".into(), 2)]);
        // What was after the loop is as far after the song: in bar 7 of 4, and so
        // in bar 11 of 8.
        assert_eq!(bars(&d, 0), [0, 1, 5, 6, 7, 10]);
        assert_eq!(bars(&d, 1), [2, 3, 4, 5, 6, 7, 10]);
        assert!(d.loop_region.is_none(), "the loop is what the song was made of");
    }

    #[test]
    fn a_breath_stops_the_drums_and_nobody_else() {
        let (mut d, mut ids) = band(&["Drums", "Bass"]);
        let plays = vec![Plays::Yes; 2];
        let parts = [Part { name: "A".into(), bars: 4, end: End::Stop, plays }];
        make(&mut d, &mut ids, &parts);
        let end = |t: usize| {
            let clips = d.tracks[t].clips.iter().filter(|c| c.start < BAR * 4);
            clips.map(|c| c.start + c.len).max().unwrap()
        };
        assert_eq!((end(0), end(1)), (MusicalTime(BAR.0 * 7 / 2), BAR * 4));
    }

    /// A kit that plays a plain beat in `d`'s first track, and four bars of it
    /// to a clip.
    fn beat(d: &mut Document, ids: &mut IdAlloc) {
        let t = &d.tracks[0];
        let (track, clip) = (t.id, t.clips[0].id);
        for bar in 0..4 {
            for eighth in 0..8 {
                let mut hit = |pitch, velocity| {
                    let start = BAR * bar + MusicalTime(eighth * applause_time::PPQN / 2);
                    let (note, len) = (ids.note(), MusicalTime(applause_time::PPQN / 4));
                    d.apply(NoteCommand::Add { track, clip, note, pitch, start, len, velocity });
                };
                hit(42, 0.5);
                match eighth {
                    0 | 4 | 5 => hit(36, 0.6),
                    2 | 6 => hit(38, 0.6),
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn a_fill_is_played_on_the_kit_in_the_last_bar_and_the_next_is_another() {
        let (mut d, mut ids) = band(&["Drums", "Bass"]);
        beat(&mut d, &mut ids);
        let part = |name: &str, end| Part {
            name: name.into(),
            bars: 4,
            end,
            plays: vec![Plays::Yes; 2],
        };
        let parts = [part("A", End::Fill), part("B", End::Fill), part("C", End::On)];
        make(&mut d, &mut ids, &parts);
        let fills: Vec<_> = (d.tracks[0].clips.iter())
            .filter(|c| c.name.as_deref() == Some("Fill"))
            .collect();
        assert_eq!(fills.iter().map(|c| c.start.0 / BAR.0).collect::<Vec<_>>(), [3, 7]);
        for c in &fills {
            assert_eq!(c.len, BAR);
            assert!(c.notes.len() >= 4, "{:?}", c.notes);
            assert!(c.notes.iter().all(|n| n.start >= MusicalTime::ZERO && n.start < BAR));
            let loud = c.notes.iter().map(|n| n.velocity).sum::<f32>() / c.notes.len() as f32;
            assert!((0.3..0.95).contains(&loud), "{loud}");
        }
        let notes = |c: &applause_model::clip::Clip| {
            c.notes.iter().map(|n| (n.start, n.pitch)).collect::<Vec<_>>()
        };
        assert_ne!(notes(fills[0]), notes(fills[1]));
        assert_eq!(d.tracks[1].clips.iter().filter(|c| c.name.as_deref() == Some("Fill")).count(), 0);
    }

    #[test]
    fn a_drummer_from_the_library_plays_fills_of_their_own() {
        let (mut d, mut ids) = band(&["Drums"]);
        beat(&mut d, &mut ids);
        let (track, clip) = (d.tracks[0].id, d.tracks[0].clips[0].id);
        let own = applause_music::grooves::library().iter().rfind(|g| {
            g.meter == (4, 4) && g.parts_of(applause_music::grooves::PartKind::Fill).count() > 0
        });
        let recipe = crate::loops::Recipe::new(&own.unwrap().id);
        let made = applause_model::recipe::Made::new(recipe, MusicalTime::ZERO, &[]);
        d.apply(ClipCommand::SetRecipe { track, clip, made: Some(Box::new(made)) });
        let plays = vec![Plays::Yes];
        make(&mut d, &mut ids, &[Part { name: "A".into(), bars: 8, end: End::Fill, plays }]);
        let fill = d.tracks[0].clips.iter().find(|c| c.name.as_deref() == Some("Fill"));
        let made = fill.and_then(|c| c.made.as_ref()).expect("it says what it is of");
        assert_eq!(made.recipe.id, own.unwrap().id);
    }

    #[test]
    fn a_loop_of_three_bars_of_seven_that_slows_down_does_so_every_time() {
        use applause_model::tempo::TempoCommand;
        let (mut d, mut ids) = band(&["Drums", "Bass"]);
        d.apply(TempoCommand::SetTimeSignature { at: MusicalTime::ZERO, numer: 7, denom: 8 });
        let bar = d.tempo.next_bar(MusicalTime::ZERO);
        let slow = bar * 4;
        d.apply(TempoCommand::SetSegment { at: slow, bpm: 90.0 });
        d.apply(TempoCommand::SetSegment { at: bar * 5, bpm: 120.0 });
        d.apply(TransportCommand::SetLoop { start: bar * 2, end: bar * 5 });
        let plays = vec![Plays::Yes; 2];
        let part = |bars| Part { name: "A".into(), bars, end: End::Fill, plays: plays.clone() };
        let parts = [part(8), part(3)];
        let (drums, before) = (d.tracks[0].id, d.clone());
        let span = stretch(&d, None).unwrap();
        assert_eq!(span, (bar * 2, bar * 5));
        for c in build(&before, span, &parts, &[drums], &mut ids, |_| 0) {
            d.apply(c);
        }
        let starts: Vec<_> = d.markers.iter().map(|m| m.at.0 / bar.0).collect();
        assert_eq!(starts, [2, 10]);
        // The third bar of each round is the slow one; the last round of the first
        // part has only two bars.
        for (i, slow) in [false, false, true, false, false, true, false, false, false, false, true]
            .into_iter()
            .enumerate()
        {
            let bpm = d.tempo.bpm_at_tick(bar * (2 + i as i64));
            assert_eq!(bpm, if slow { 90.0 } else { 120.0 }, "bar {i}");
        }
        assert_eq!(d.tempo.time_sig_at_tick(bar * 12), (7, 8));
    }

    #[test]
    fn without_a_whole_kit_they_stop_in_place_of_a_fill() {
        let (mut d, mut ids) = band(&["Kick", "Bass"]);
        let plays = vec![Plays::Yes; 2];
        make(&mut d, &mut ids, &[Part { name: "A".into(), bars: 4, end: End::Fill, plays }]);
        let clips = d.tracks[0].clips.iter().filter(|c| c.start < BAR * 4);
        assert_eq!(clips.map(|c| c.start + c.len).max(), Some(MusicalTime(BAR.0 * 7 / 2)));
    }

    #[test]
    fn every_form_has_a_quiet_part_and_a_full_one_for_any_band() {
        for names in [
            &["Drums", "Bass", "Keys"][..],
            &["Drums", "Bass"],
            &["Drums", "Bass", "Piano", "Strings", "Lead", "Vox"],
            &["Something", "Something else"],
            &["Kick", "Snare", "Hat", "Sub"],
            &["Piano"],
        ] {
            let (d, mut ids) = band(names);
            let on = tracks(&d, (MusicalTime::ZERO, BAR * 4));
            let roles = roles(&d, &on);
            for form in FORMS {
                let parts = form.parts(&roles);
                let plays = |p: &Part| p.plays.iter().filter(|x| **x != Plays::No).count();
                assert!(parts.iter().all(|p| plays(p) > 0), "{} {names:?}: {parts:?}", form.name);
                assert!(parts.iter().any(|p| plays(p) == names.len()), "{} {names:?}", form.name);
                if names.len() > 1 {
                    assert!(parts.iter().any(|p| plays(p) < names.len()), "{} {names:?}", form.name);
                }
                let mut d = d.clone();
                let made = make(&mut d, &mut ids, &parts);
                assert_eq!(made.len(), parts.len());
                assert_eq!(length(&d, MusicalTime::ZERO, &parts).0 / BAR.0, {
                    let last = parts.last().unwrap();
                    made.last().unwrap().1 + i64::from(last.bars)
                });
            }
        }
    }

    #[test]
    fn tracks_are_known_by_their_names() {
        for (name, role) in [
            ("Bass Drum", Some(Drums)),
            ("808 Sub", Some(Bass)),
            ("Lead Vox", Some(Voice)),
            ("Hi-Hat", Some(Drums)),
            ("Bassoon", None),
            ("Grand Piano", Some(Chords)),
        ] {
            assert_eq!(named(name), role, "{name}");
        }
    }
}
