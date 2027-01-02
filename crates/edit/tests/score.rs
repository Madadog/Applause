//! Notes edited as a score: what each verb on a staff does to the document,
//! and what it leaves alone.

use applause_edit_shared as _;

use std::sync::Arc;

use applause_edit::harmony::{self, Analysis};
use applause_edit::ops::score::{self, harmony_at, Length, New};
use applause_edit::score::{everything, name_of, Look, Score};
use applause_edit::{EditState, Registry, Value};
use applause_model::clip::ClipCommand;
use applause_model::document::{Command, Document};
use applause_model::harmony::{HarmonyCommand, Key};
use applause_model::ids::{ClipId, IdAlloc, NoteId, TrackId};
use applause_model::note::{Note, NoteCommand};
use applause_model::track::{TrackCommand, TrackKind};
use applause_time::MusicalTime;

const BEAT: i64 = 1920;
const T: TrackId = TrackId(1);
const C: ClipId = ClipId(2);

/// One clip of two bars with these notes in it, as `(start, length, pitch)` in
/// ticks, in D major.
fn doc(notes: &[(i64, i64, u8)]) -> (Document, IdAlloc) {
    let mut doc = Document::default();
    let mut ids = IdAlloc::new();
    let mut cmds: Vec<Command> = vec![
        TrackCommand::Add {
            id: T,
            kind: TrackKind::Midi,
            name: "Tune".into(),
        }
        .into(),
        ClipCommand::AddMidi {
            track: T,
            clip: C,
            start: MusicalTime(BEAT * 4),
            len: MusicalTime(BEAT * 8),
        }
        .into(),
        HarmonyCommand::PinKey {
            at: MusicalTime::ZERO,
            len: MusicalTime(BEAT * 400),
            key: Key::parse("D major").unwrap(),
        }
        .into(),
    ];
    for (i, (start, len, pitch)) in notes.iter().enumerate() {
        cmds.push(
            NoteCommand::Add {
                track: T,
                clip: C,
                note: NoteId(10 + i as u64),
                pitch: *pitch,
                start: MusicalTime(*start),
                len: MusicalTime(*len),
                velocity: 0.8,
            }
            .into(),
        );
    }
    for c in cmds {
        doc.apply(c);
    }
    ids.observe(&doc);
    (doc, ids)
}

/// Run one verb on the notes `select` names and give back every note.
fn run(doc: &mut Document, select: &[u64], id: &str, value: Option<&str>) -> Vec<Note> {
    let registry = Registry::standard();
    let mut edit = EditState::new();
    for n in select {
        edit.selection.add_note(C, NoteId(*n));
    }
    let mut ids = IdAlloc::new();
    ids.observe(doc);
    let cmds = {
        let mut ctx = applause_edit::Ctx::new(&edit, doc, &mut ids);
        ctx.value = value.map(|v| Value::Text(v.into()));
        registry.resolve(id, &mut ctx).expect("a verb").commands
    };
    for c in cmds {
        doc.apply(c);
    }
    doc.tracks[0].clips[0].notes.clone()
}

fn plain(notes: &[Note]) -> Vec<(i64, i64, u8)> {
    notes
        .iter()
        .map(|n| (n.start.0, n.len.0, n.pitch))
        .collect()
}

#[test]
fn a_step_up_the_staff_follows_the_key_and_leaves_the_timing_alone() {
    // E up in D major is F sharp, and B up is C sharp.
    let (mut d, _) = doc(&[(13, 1700, 64), (1950, 1800, 71)]);
    let after = run(&mut d, &[10, 11], "note.step-up", None);
    assert_eq!(plain(&after), [(13, 1700, 66), (1950, 1800, 73)]);
    let after = run(&mut d, &[10, 11], "note.step-down", None);
    assert_eq!(plain(&after), [(13, 1700, 64), (1950, 1800, 71)]);
}

#[test]
fn a_length_given_to_one_note_is_clean_and_the_others_keep_theirs() {
    let sloppy = [(37, 1600, 62), (1985, 1500, 64), (3790, 1750, 66)];
    let (mut d, _) = doc(&sloppy);
    let after = plain(&run(&mut d, &[11], "note.write-as", Some("1/8")));
    assert_eq!(
        after[1],
        (BEAT, BEAT / 2, 64),
        "on its beat, an eighth long"
    );
    assert_eq!(after[0], sloppy[0]);
    assert_eq!(after[2], sloppy[2]);

    let after = plain(&run(&mut d, &[11], "note.dot", None));
    assert_eq!(after[1], (BEAT, BEAT * 3 / 4, 64));
    let after = plain(&run(&mut d, &[11], "note.dot", None));
    assert_eq!(after[1], (BEAT, BEAT / 2, 64));
    let after = plain(&run(&mut d, &[11], "note.tie", Some("1/8")));
    assert_eq!(after[1], (BEAT, BEAT, 64), "two eighths tied are a quarter");
    let after = plain(&run(&mut d, &[10, 12], "note.play-as-written", None));
    assert_eq!(after[0], (0, BEAT, 62));
    assert_eq!(after[2], (BEAT * 2, BEAT, 66));
}

#[test]
fn a_length_is_read_as_a_person_types_it() {
    let ticks = |t: &str| Length::parse(t).map(Length::ticks);
    assert_eq!(ticks("1/4"), Some(BEAT));
    assert_eq!(ticks("1/8."), Some(BEAT * 3 / 4));
    assert_eq!(ticks("1/8t"), Some(BEAT / 3));
    assert_eq!(ticks("1"), Some(BEAT * 4));
    assert_eq!(ticks("1/3"), None);
    assert_eq!(ticks("crotchet"), None);
    for t in ["1/4", "1/8.", "1/16t"] {
        assert_eq!(Length::parse(t).unwrap().name(), t);
    }
}

#[test]
fn a_note_goes_into_the_clip_that_is_there_and_makes_one_where_there_is_none() {
    let (mut d, mut ids) = doc(&[]);
    let new = |at: i64, len: i64| New {
        track: T,
        at: MusicalTime(at),
        len: MusicalTime(len),
        pitch: 62,
        velocity: 0.8,
    };
    let (cmds, (clip, _)) = score::add(&d, &[], new(BEAT * 5, BEAT), &mut ids).unwrap();
    assert_eq!(clip, C);
    assert_eq!(cmds.len(), 1);
    for c in cmds {
        d.apply(c);
    }
    assert_eq!(plain(&d.tracks[0].clips[0].notes), [(BEAT, BEAT, 62)]);

    // Before it, in bar 1: a clip of that bar, and no further than this one.
    let (cmds, (clip, _)) = score::add(&d, &[], new(BEAT * 2, BEAT * 4), &mut ids).unwrap();
    assert_ne!(clip, C);
    for c in cmds {
        d.apply(c);
    }
    let made = d.tracks[0].clips.iter().find(|c| c.id == clip).unwrap();
    assert_eq!((made.start.0, made.len.0), (0, BEAT * 4));
    assert_eq!(plain(&made.notes), [(BEAT * 2, BEAT * 4, 62)]);

    // A note over the end of a clip makes it longer, to the next bar line.
    let (cmds, _) = score::add(&d, &[], new(BEAT * 11, BEAT * 2), &mut ids).unwrap();
    for c in cmds {
        d.apply(c);
    }
    let grown = d.tracks[0].clips.iter().find(|c| c.id == C).unwrap();
    assert_eq!(grown.len.0, BEAT * 12);
}

#[test]
fn a_letter_is_the_nearest_one_the_key_has() {
    // In D major F is F sharp, and the one below G4 is nearer than the octave.
    assert_eq!(score::letter(3, 67, 2), 66);
    assert_eq!(score::letter(0, 71, 2), 73);
    assert_eq!(score::letter(5, 60, 0), 57);
    assert_eq!(score::on_step(38, 0, 2), 66);
    assert_eq!(score::on_step(38, -1, 2), 65);
}

/// The song read twice with a change in between, and how much was read again.
#[test]
fn only_what_changed_is_read_again() {
    let (mut d, mut ids) = doc(&[(0, BEAT, 62), (BEAT, BEAT, 64)]);
    let other = ids.track();
    d.apply(TrackCommand::Add {
        id: other,
        kind: TrackKind::Midi,
        name: "Other".into(),
    });
    let heard = Arc::new(harmony::of(&d));
    let mut score = Score::default();
    let want = everything(&d);
    let look = |score: &mut Score, d: &Document, n: u64, heard: &Arc<Analysis>| {
        score.look(d, (0, n), heard, &want, &[], Look::default());
        for w in &want {
            for b in 0..score.music() {
                score.bar(w.track, 0, b);
            }
        }
    };
    look(&mut score, &d, 1, &heard);
    assert_eq!(score.reads, 2);
    let written = score.part(T).unwrap().written;

    // A fader: nothing is read.
    d.apply(TrackCommand::SetGain { id: T, db: -3.0 });
    look(&mut score, &d, 2, &heard);
    assert_eq!(score.reads, 2);

    // A note: its own track, and its own bar.
    d.apply(NoteCommand::Move {
        track: T,
        clip: C,
        note: NoteId(11),
        pitch: 66,
        start: MusicalTime(BEAT),
    });
    look(&mut score, &d, 3, &heard);
    assert_eq!(score.reads, 3);
    assert!(score.part(T).unwrap().written - written <= 2);
}

#[test]
fn the_score_and_the_edit_agree_about_the_key() {
    let (d, _) = doc(&[(0, BEAT, 62)]);
    let heard = harmony::of(&d);
    assert_eq!(harmony_at(&heard, MusicalTime::ZERO).0, 2);
    assert_eq!(harmony_at(&heard, MusicalTime(BEAT * 1000)).0, 2);
    let score = applause_edit::score::of(&d, &Arc::new(heard));
    assert!(score.bars().iter().all(|b| b.fifths == 2));
}

#[test]
fn the_written_time_of_a_note_is_its_own_in_song_time() {
    let (d, _) = doc(&[(40, 1700, 62), (1900, 1800, 64)]);
    let mut score = applause_edit::score::of(&d, &Arc::new(harmony::of(&d)));
    let at = score.written(T, name_of(C, NoteId(11)));
    assert_eq!(at, Some((MusicalTime(BEAT * 5), MusicalTime(BEAT))));
}

#[test]
fn the_musicxml_is_well_formed_and_every_bar_in_it_adds_up() {
    let (d, _) = doc(&[
        (0, BEAT, 62),
        (0, BEAT * 4, 50),
        (BEAT, BEAT / 3, 64),
        (BEAT + BEAT / 3, BEAT / 3, 65),
        (BEAT + BEAT * 2 / 3, BEAT / 3, 66),
        (BEAT * 2, BEAT * 3, 69),
        (BEAT * 5, BEAT * 3 / 4, 71),
        (BEAT * 5 + BEAT * 3 / 4, BEAT / 4, 73),
    ]);
    let text = applause_edit::score::of(&d, &Arc::new(harmony::of(&d))).musicxml(&d, "A & B");
    assert!(text.contains("<work-title>A &amp; B</work-title>"));
    assert!(text.contains("<fifths>2</fifths>"));
    assert!(text.contains("<actual-notes>3</actual-notes>"));
    assert!(text.contains("<tie type=\"start\"/>"));

    // Tags open and close in order.
    let mut open: Vec<&str> = Vec::new();
    for tag in text.split('<').skip(1) {
        let tag = tag.split('>').next().unwrap();
        if tag.starts_with(['?', '!']) || tag.ends_with('/') {
            continue;
        }
        match tag.strip_prefix('/') {
            Some(name) => assert_eq!(open.pop(), Some(name), "in {text}"),
            None => open.push(tag.split(' ').next().unwrap()),
        }
    }
    assert!(open.is_empty());
    every_bar_adds_up(&text);
}

/// Forward by notes and back by backups, every bar comes to its length.
fn every_bar_adds_up(text: &str) {
    for bar in text.split("<measure").skip(1) {
        let mut at = 0i64;
        for n in bar.split("<duration>").skip(1) {
            let ticks: i64 = n.split('<').next().unwrap().parse().unwrap();
            let before = &bar[..bar.len() - bar.split_at(bar.find(n).unwrap()).1.len()];
            let start = before.rfind("<note").unwrap_or(0);
            if before[start..].contains("<backup>") {
                at -= ticks;
                assert_eq!(at, 0);
            } else if !before[start..].contains("<chord/>") {
                at += ticks;
            }
        }
        assert_eq!(at, BEAT * 4, "{bar}");
    }
}

#[test]
fn drums_are_written_by_the_tracks_own_map() {
    use applause_edit::score::kit_map;
    use applause_model::drums::{Drums, MapRef};
    use applause_model::ids::KitId;
    use applause_music::drums::{map, Piece};

    // A map that puts a snare somewhere General MIDI has another drum, or none.
    let moved = map::builtins().iter().find_map(|b| {
        let note = b.map.note_for(Piece::Snare)?;
        (Piece::from_gm(note) != Some(Piece::Snare)).then_some((b.id, note))
    });
    let (id, snare) = moved.expect("not every kit is General MIDI");

    let (mut d, _) = doc(&[(0, 1, snare)]);
    let track = d.tracks[0].id;
    assert!(kit_map(&d.tracks[0], None).is_none(), "a tune is a tune");
    let set = |d: &mut Document, piano: bool| {
        let mut drums = Drums::new(KitId(1), MapRef::builtin(id));
        drums.piano = piano;
        d.apply(Command::from(TrackCommand::SetDrums {
            id: track,
            drums: Some(Box::new(drums)),
        }));
    };
    set(&mut d, false);
    let kit = kit_map(&d.tracks[0], None).expect("drums");
    assert_eq!(kit[snare as usize], Some(Piece::Snare), "{id}");
    // Shown on piano keys, it is written as notes.
    set(&mut d, true);
    assert!(kit_map(&d.tracks[0], None).is_none());
}

#[test]
fn the_words_are_in_the_musicxml_once_to_a_moment() {
    // A tune over a held bass note, and the third note tied over a bar line.
    let (mut d, _) = doc(&[
        (0, BEAT, 62),
        (0, BEAT * 4, 50),
        (BEAT, BEAT, 64),
        (BEAT * 2, BEAT * 4, 66),
        (BEAT * 6, BEAT, 64),
        (BEAT * 7, BEAT, 62),
    ]);
    let words = ["la-", "la-", "ti-", "<do>", "_", "da [D AA]"];
    for (i, word) in words.iter().enumerate() {
        d.apply(Command::from(NoteCommand::SetMark {
            track: T,
            clip: C,
            note: NoteId(10 + i as u64),
            mark: word.to_string(),
        }));
    }
    let text = applause_edit::score::of(&d, &Arc::new(harmony::of(&d))).musicxml(&d, "Sung");
    let sung: Vec<&str> = (text.split("<lyric>").skip(1))
        .map(|l| l.split("</lyric>").next().unwrap())
        .collect();
    let part = |how: &str, word: &str| format!("<syllabic>{how}</syllabic><text>{word}</text>");
    assert_eq!(
        sung,
        [
            part("begin", "la"),
            part("middle", "ti"),
            part("end", "&lt;do&gt;"),
            "<extend/>".into(),
            part("single", "da"),
        ]
    );
    // A lyric is the last thing in its note.
    assert_eq!(text.matches("</lyric></note>").count(), sung.len());
}

#[test]
fn a_run_too_fast_to_write_is_all_in_the_score_and_makes_no_bar_longer() {
    let step = MusicalTime::note(128).0;
    let run: Vec<_> = (0..16).map(|i| (BEAT + i * step, step, 60 + i as u8)).collect();
    let (d, _) = doc(&run);
    let mut score = applause_edit::score::of(&d, &Arc::new(harmony::of(&d)));
    for i in 0..16 {
        let (at, len) = score.written(T, name_of(C, NoteId(10 + i))).expect("it is written");
        let was = MusicalTime(BEAT * 5 + i as i64 * step);
        assert!((at - was).0.abs() <= MusicalTime::note(32).0, "note {i} at {at:?}");
        assert!(len > MusicalTime::ZERO);
    }
    let text = score.musicxml(&d, "Fast");
    assert_eq!(text.matches("<pitch>").count(), 16);
    every_bar_adds_up(&text);
}

#[test]
fn the_musicxml_says_which_string_and_fret_a_track_with_tablature_has() {
    use applause_edit::score::{Look, Score, Tab};
    use applause_model::prefs::Staff;
    let (d, _) = doc(&[(0, BEAT, 48), (0, BEAT, 52), (BEAT, BEAT, 67)]);
    let tab = Some(Tab::of(&[40, 45, 50, 55, 59, 64], 0));
    let written = |tab| {
        let want = applause_edit::neck::everyone(&d, |_| Staff { tab, ..Staff::default() });
        let mut score = Score::default();
        score.look(&d, (0, 0), &Arc::new(harmony::of(&d)), &want, &[], Look::default());
        score.musicxml(&d, "Tab")
    };
    let text = written(tab);
    // The C and the E of an open chord, and the G on the first string.
    for (string, fret) in [(5, 3), (4, 2), (1, 3)] {
        let says = format!("<technical><string>{string}</string><fret>{fret}</fret></technical>");
        assert!(text.contains(&says), "{says} in {text}");
    }
    assert!(!written(None).contains("<technical>"));
}

#[test]
fn a_guitar_is_fingered_on_the_strings_its_own_instrument_has() {
    use applause_model::ids::ProcessorId;
    use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
    use applause_session::strings::params::param as p;
    let (mut d, _) = doc(&[(0, BEAT, 48)]);
    let track = d.tracks[0].id;
    assert!(applause_edit::neck::own(&d.tracks[0]).is_none());
    let (slot, plugin) = (PluginSlot::Instrument, PluginRef::Builtin(BuiltinId::Strings));
    d.apply(Command::from(PluginCommand::Insert { track, slot, id: ProcessorId(99), plugin }));
    let was = applause_edit::neck::own(&d.tracks[0]).expect("it has a neck");
    let params = &mut d.tracks[0].instrument.as_mut().unwrap().params;
    params.retain(|(id, _)| ![p::CAPO, p::STRING].contains(id));
    params.extend([(p::CAPO, 2.0), (p::STRING, 38.0)]);
    let now = applause_edit::neck::own(&d.tracks[0]).unwrap();
    assert_eq!((was.capo, now.capo), (0, 2));
    assert_eq!((was.strings(), now.strings()), (6, 6));
    assert_eq!((was.name(0), now.name(0)), ("E", "D"));
}

#[test]
fn dynamics_written_on_notes_are_what_the_score_says() {
    use applause_music::notation::dynamics::Level;
    let eighths: Vec<_> = (0..16).map(|i| (BEAT / 2 * i, BEAT / 2, 62 + (i % 5) as u8)).collect();
    let (mut d, _) = doc(&eighths);
    // Written out once, which is when it is read.
    let score = |d: &Document| {
        let mut score = applause_edit::score::of(d, &Arc::new(harmony::of(d)));
        score.musicxml(d, "Loud");
        score
    };
    assert_eq!(score(&d).signs(T), Some(&Default::default()), "notes nobody gave a loudness say nothing");

    run(&mut d, &[10, 11, 12, 13, 14, 15, 16, 17], "note.level-p", None);
    run(&mut d, &[18, 19, 20, 21, 22, 23, 24, 25], "note.crescendo", None);
    run(&mut d, &[12], "note.accent", None);
    run(&mut d, &[18, 19, 20, 21], "note.phrase", None);
    let mut now = score(&d);
    let signs = now.signs(T).unwrap().clone();
    assert_eq!(signs.levels.first().map(|l| l.1), Some(Level::P));
    assert_eq!(signs.hairpins.len(), 1, "{signs:?}");
    assert!(signs.hairpins[0].louder);
    assert!(signs.accents.iter().eq([&name_of(C, NoteId(12))]));
    assert_eq!(signs.slurs.len(), 1);

    let text = now.musicxml(&d, "Loud");
    for (what, times) in [
        ("<p/>", 1),
        ("<wedge type=\"crescendo\"/>", 1),
        ("<wedge type=\"stop\"/>", 1),
        ("<accent/>", 1),
        ("<slur type=\"start\"", 1),
        ("<slur type=\"stop\"", 1),
    ] {
        assert_eq!(text.matches(what).count(), times, "{what}");
    }
    every_bar_adds_up(&text);

    // The same again takes an accent off, and leaves the note as loud as it was.
    let after = run(&mut d, &[12], "note.accent", None);
    assert!((after[2].velocity - Level::P.velocity()).abs() < 1e-4);
    assert!(score(&d).signs(T).unwrap().accents.is_empty());
}

#[test]
fn writing_past_the_end_of_a_clip_goes_on_in_it() {
    let (mut d, mut ids) = doc(&[(0, BEAT, 62)]);
    for bar in 3..6 {
        let new = New {
            track: T,
            at: MusicalTime(BEAT * 4 * bar),
            len: MusicalTime(BEAT),
            pitch: 64,
            velocity: 0.8,
        };
        let (cmds, _) = score::add(&d, &[], new, &mut ids).unwrap();
        cmds.into_iter().for_each(|c| drop(d.apply(c)));
    }
    let clips = &d.tracks[0].clips;
    assert_eq!(clips.len(), 1);
    assert_eq!((clips[0].start.0, clips[0].len.0), (BEAT * 4, BEAT * 20));
    assert_eq!(clips[0].notes.len(), 4);
}
