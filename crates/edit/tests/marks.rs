//! Writing on notes: the verbs, and a line of words shared out among them.

use applause_edit_shared as _;

use applause_edit::ops::{marks, notes};
use applause_edit::{Ctx, EditState, Registry, Value};
use applause_model::clip::ClipCommand;
use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, IdAlloc, NoteId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_time::MusicalTime;

/// A track of one clip that begins at `at` beats, with notes a beat apart at
/// `pitches`: a tuple is a chord.
fn add(doc: &mut Document, track: u64, at: i64, pitches: &[&[u8]]) {
    let (id, clip) = (TrackId(track), ClipId(track * 100));
    let mut cmds: Vec<Command> = vec![
        TrackCommand::Add {
            id,
            kind: TrackKind::Midi,
            name: "Voice".into(),
        }
        .into(),
        ClipCommand::AddMidi {
            track: id,
            clip,
            start: MusicalTime::BEAT * at,
            len: MusicalTime::BEAT * 16,
        }
        .into(),
    ];
    let mut note = track * 100;
    for (beat, chord) in pitches.iter().enumerate() {
        for pitch in *chord {
            note += 1;
            cmds.push(
                NoteCommand::Add {
                    track: id,
                    clip,
                    note: NoteId(note),
                    pitch: *pitch,
                    start: MusicalTime::BEAT * beat as i64,
                    len: MusicalTime::BEAT,
                    velocity: 0.8,
                }
                .into(),
            );
        }
    }
    for c in cmds {
        doc.apply(c);
    }
}

fn select(notes: &[u64]) -> EditState {
    let mut edit = EditState::new();
    for n in notes {
        edit.selection.add_note(ClipId(n / 100 * 100), NoteId(*n));
    }
    edit
}

/// Run a verb, and give back what it said, if it would not.
fn run(doc: &mut Document, on: &[u64], id: &str, value: Option<&str>) -> Option<String> {
    let edit = select(on);
    let mut ids = IdAlloc::new();
    ids.observe(doc);
    let out = {
        let mut ctx = Ctx::new(&edit, doc, &mut ids);
        ctx.value = value.map(|v| Value::Text(v.into()));
        Registry::standard().resolve(id, &mut ctx).expect("a verb")
    };
    for c in out.commands {
        doc.apply(c);
    }
    out.status
}

fn written(doc: &Document) -> Vec<String> {
    let clips = doc.tracks.iter().flat_map(|t| &t.clips);
    let notes = clips.flat_map(|c| &c.notes);
    notes.map(|n| n.expression.mark.clone()).collect()
}

fn line(words: &str) -> Vec<String> {
    words.split(' ').map(str::to_string).collect()
}

#[test]
fn a_mark_goes_on_every_selected_note_and_comes_off() {
    let mut d = Document::default();
    add(&mut d, 1, 0, &[&[60], &[62], &[64]]);
    run(&mut d, &[101, 103], "note.write", Some("mute"));
    assert_eq!(written(&d), ["mute", "", "mute"]);
    run(&mut d, &[101, 102], "note.write", Some("  "));
    assert_eq!(written(&d), ["", "", "mute"]);
    run(&mut d, &[101, 102, 103], "note.unwrite", None);
    assert_eq!(written(&d), ["", "", ""]);
}

#[test]
fn a_way_of_playing_goes_beside_the_others_and_off_again() {
    let mut d = Document::default();
    add(&mut d, 1, 0, &[&[60], &[62]]);
    let both = [101, 102];
    run(&mut d, &[101], "note.way", Some("mute"));
    // One has it and one does not: both have it.
    run(&mut d, &both, "note.way", Some("mute"));
    run(&mut d, &both, "note.way", Some("bridge"));
    assert_eq!(written(&d), ["mute bridge", "mute bridge"]);
    run(&mut d, &both, "note.way", Some("mute"));
    assert_eq!(written(&d), ["bridge", "bridge"]);
    run(&mut d, &[102], "note.write", Some("mute, bridge"));
    run(&mut d, &both, "note.way", Some("mute"));
    run(&mut d, &both, "note.way", Some("mute"));
    assert_eq!(written(&d), ["bridge", "bridge"]);
    let said = run(&mut d, &both, "note.way", Some("two words"));
    assert!(said.unwrap().contains("one word"));
    // It is never cut in half to fit.
    run(&mut d, &[101], "note.write", Some(&"a".repeat(78)));
    let said = run(&mut d, &[101], "note.way", Some("mute"));
    assert!(said.unwrap().contains("no room"));
}

#[test]
fn a_line_is_sung_a_syllable_to_a_moment_by_every_track() {
    let mut d = Document::default();
    // A tune, a chord in the middle of it, and a second voice further on.
    add(&mut d, 1, 0, &[&[60], &[62, 65, 69], &[64]]);
    add(&mut d, 2, 8, &[&[48], &[50], &[52]]);
    let all = [101, 102, 103, 104, 105, 201, 202, 203];
    let groups = notes::of(&d, &select(&all).selection);
    let (cmds, left) = marks::share(&d, &groups, &line("dai- sy dai- sy"));
    assert_eq!(left, 1, "for want of a note");
    for c in cmds {
        d.apply(c);
    }
    assert_eq!(
        written(&d),
        ["dai-", "sy", "sy", "sy", "dai-", "dai-", "sy", "dai-"]
    );
    let groups = notes::of(&d, &select(&all).selection);
    assert_eq!(marks::line(&d, &groups), "dai- sy dai-");
}

#[test]
fn a_line_put_on_one_note_goes_on_along_its_clip() {
    let mut d = Document::default();
    add(&mut d, 1, 0, &[&[60], &[62], &[64], &[65]]);
    let one = notes::of(&d, &select(&[102]).selection);
    let on = marks::singing(&d, &one);
    let (cmds, left) = marks::share(&d, &on, &line("give me"));
    assert_eq!((cmds.len(), left), (2, 0));
    for c in cmds {
        d.apply(c);
    }
    assert_eq!(written(&d), ["", "give", "me", ""]);
    // Two that were picked are the two that were meant.
    let two = notes::of(&d, &select(&[101, 104]).selection);
    assert_eq!(marks::singing(&d, &two), two);
}

#[test]
fn words_are_typed_as_they_are_spoken_and_can_be_typed_again() {
    let mut d = Document::default();
    add(&mut d, 1, 0, &[&[60], &[62], &[64], &[65], &[67], &[69]]);
    // From one note on, to the end of its clip.
    let said = run(&mut d, &[102], "note.lyrics", Some("Hello little star"));
    assert_eq!(said, None);
    let first = written(&d);
    assert_eq!(first[0], "");
    let read: Vec<&str> = first[1..].iter().map(|m| marks::glance(m)).collect();
    assert_eq!(read, ["Hel-", "lo", "lit-", "tle", "star"]);
    // What the prompt would begin with changes nothing.
    let all = [102, 103, 104, 105, 106];
    let line = marks::line(&d, &notes::of(&d, &select(&all).selection));
    let said = run(&mut d, &[102], "note.lyrics", Some(&line));
    assert!(said.unwrap().contains("already"));
    assert_eq!(written(&d), first);
    let said = run(&mut d, &[105], "note.lyrics", Some("one two three four"));
    assert!(said.unwrap().contains("2 syllables"));
}

/// Whoever has just written a tune has its last note selected.
#[test]
fn a_line_for_a_whole_tune_goes_on_it_from_its_first_note() {
    let mut d = Document::default();
    add(&mut d, 1, 0, &[&[60], &[62], &[64], &[65]]);
    let said = run(&mut d, &[104], "note.lyrics", Some("give me your an- swer"));
    assert!(said.unwrap().contains("one syllable"));
    assert_eq!(written(&d), ["give", "me", "your", "an-"]);
    // With words there, one put on the last note is for that note.
    let said = run(&mut d, &[104], "note.lyrics", Some("new ones"));
    assert!(said.unwrap().contains("one syllable"));
    assert_eq!(written(&d), ["give", "me", "your", "new"]);
}

#[test]
fn how_a_note_is_sung_stays_with_it_when_the_words_change() {
    let mut d = Document::default();
    add(&mut d, 1, 0, &[&[60], &[62]]);
    let both = [101, 102];
    run(&mut d, &both, "note.write", Some("la"));
    run(&mut d, &[101], "note.way", Some("/soft"));
    run(&mut d, &[101], "note.way", Some("/scoop"));
    assert_eq!(written(&d), ["la /soft /scoop", "la"]);
    // One with a number is the same way.
    run(&mut d, &[102], "note.write", Some("la /scoop5"));
    run(&mut d, &both, "note.way", Some("/scoop"));
    assert_eq!(written(&d), ["la /soft", "la"]);
    // What is asked for begins with the words alone.
    let groups = notes::of(&d, &select(&both).selection);
    assert_eq!(marks::line(&d, &groups), "la la");
    run(&mut d, &both, "note.lyrics", Some("dai- sy /fall"));
    assert_eq!(written(&d), ["dai- /soft", "sy /fall"]);
    assert_eq!(marks::joined("dai- /soft", "sy /fall"), "daisy /soft");
    assert_eq!(marks::joined("la /soft", "-"), "la /soft");
    assert_eq!(marks::joined("/soft", "la"), "la /soft");
}

#[test]
fn a_syllable_is_read_without_its_sounds() {
    assert_eq!(marks::glance("car-[K AE1]"), "car-");
    assert_eq!(marks::glance("[HH AH0]"), "[HH AH0]", "all there is");
    assert_eq!(marks::glance("mute bridge"), "mute bridge");
    assert_eq!(marks::glance("la /soft"), "la");
    assert_eq!(marks::glance("/soft"), "/soft", "all there is");
    assert_eq!(marks::glance(""), "");
}
