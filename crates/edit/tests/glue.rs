//! **Glue is not heard**: what was several is one, and plays what the several
//! did together.

use applause_edit_shared as _;

use applause_edit::keymap::{KeyChord, Keymap};
use applause_edit::{Driver, Focus, PianoTarget, Selection};
use applause_model::clip::{AudioClip, AudioSource, Care, ClipCommand};
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::{Expr, ExprPoint, NoteCommand};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_model::Command;
use applause_session::compile;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

fn at(beats: f64) -> MusicalTime {
    MusicalTime::from_beats(beats)
}

/// Tracks 1 to `tracks`, of notes.
fn session(tracks: u64) -> (Session, Driver) {
    let mut s = Session::new(Config::default());
    for id in 1..=tracks {
        s.edit(TrackCommand::Add {
            id: TrackId(id),
            kind: TrackKind::Midi,
            name: format!("Track {id}"),
        });
    }
    (s, Driver::new())
}

/// A clip of `track` from beat `start` for `len`, and its notes: which, the
/// key, the beat of the clip it begins on and how long it is.
fn clip(
    s: &mut Session,
    (track, clip): (u64, u64),
    start: f64,
    len: f64,
    notes: &[(u64, u8, f64, f64)],
) {
    let (track, clip) = (TrackId(track), ClipId(clip));
    s.edit(ClipCommand::AddMidi {
        track,
        clip,
        start: at(start),
        len: at(len),
    });
    s.edit_all(notes.iter().map(|&(note, pitch, start, len)| {
        Command::from(NoteCommand::Add {
            track,
            clip,
            note: NoteId(note),
            pitch,
            start: at(start),
            len: at(len),
            velocity: 0.8,
        })
    }));
}

fn select(d: &mut Driver, clips: &[(u64, u64)]) {
    d.edit.selection = Selection::new();
    for (track, clip) in clips {
        d.edit.selection.add_clip(TrackId(*track), ClipId(*clip));
    }
}

/// What the sequencer plays of a track: the key, and from which beat to which.
fn heard(s: &Session, track: u64) -> Vec<(u8, f64, f64)> {
    let t = s.document().track(TrackId(track)).unwrap();
    let mut out: Vec<_> = (compile::heard(&t.clips).iter())
        .map(|h| (h.pitch, h.start.beats(), h.end.beats()))
        .collect();
    out.sort_by(|a, b| a.partial_cmp(b).unwrap());
    out
}

#[test]
fn notes_hidden_under_another_clip_stay_hidden_when_the_two_are_glued() {
    let (mut s, mut d) = session(1);
    clip(
        &mut s,
        (1, 10),
        0.0,
        8.0,
        &[(1, 60, 0.0, 2.0), (2, 62, 3.0, 4.5), (3, 64, 4.0, 1.0)],
    );
    clip(&mut s, (1, 11), 4.0, 2.0, &[(4, 70, 0.0, 1.0)]);
    let before = heard(&s, 1);
    assert_eq!(
        before.len(),
        4,
        "one is under the second clip, and one goes on after it"
    );
    select(&mut d, &[(1, 10), (1, 11)]);
    d.run(&mut s, "clip.merge-selected", None);
    assert_eq!(s.document().track(TrackId(1)).unwrap().clips.len(), 1);
    assert_eq!(heard(&s, 1), before);
}

#[test]
fn a_clip_that_was_not_selected_is_heard_as_it_was() {
    // One lies between the two, and another over the end of the second.
    let (mut s, mut d) = session(1);
    clip(&mut s, (1, 10), 0.0, 2.0, &[(1, 60, 0.0, 1.0)]);
    clip(&mut s, (1, 11), 2.0, 2.0, &[(2, 61, 0.0, 1.0)]);
    clip(&mut s, (1, 12), 4.0, 4.0, &[(3, 62, 0.0, 4.0)]);
    clip(&mut s, (1, 13), 6.0, 4.0, &[(4, 63, 0.0, 4.0)]);
    let before = heard(&s, 1);
    select(&mut d, &[(1, 10), (1, 12)]);
    d.run(&mut s, "clip.merge-selected", None);
    assert_eq!(heard(&s, 1), before);
}

#[test]
fn clips_glued_on_several_tracks_are_each_selected_on_their_own() {
    let (mut s, mut d) = session(2);
    for t in [1, 2] {
        clip(&mut s, (t, t * 10), 0.0, 4.0, &[(t * 100, 60, 0.0, 1.0)]);
        clip(
            &mut s,
            (t, t * 10 + 1),
            4.0,
            4.0,
            &[(t * 100 + 1, 60, 0.0, 1.0)],
        );
    }
    select(&mut d, &[(1, 10), (1, 11), (2, 20), (2, 21)]);
    d.run(&mut s, "clip.merge-selected", None);
    let clips = [1, 2].map(|t| &s.document().track(TrackId(t)).unwrap().clips);
    assert!(clips.iter().all(|c| c.len() == 1), "each track has its own");
    let held: Vec<_> = d.edit.selection.clips().sorted().collect();
    assert_eq!(held, clips.map(|c| c[0].id));
    let (track, clip) = (d.edit.selection.track(), d.edit.selection.clip());
    let its = clip
        .and_then(|c| applause_edit::ops::clips::find(s.document(), c))
        .map(|r| r.track);
    assert_eq!(track, its, "the clip that leads is on the track that does");
}

#[test]
fn a_paste_over_a_clip_says_that_only_the_top_one_is_heard() {
    let (mut s, mut d) = session(1);
    clip(&mut s, (1, 10), 0.0, 4.0, &[(1, 60, 0.0, 4.0)]);
    select(&mut d, &[(1, 10)]);
    d.run(&mut s, "edit.copy", None);
    s.transport(TransientCommand::Locate { at: at(2.0) });
    let done = d.run(&mut s, "edit.paste", None);
    let said = done.and_then(|d| d.status).unwrap_or_default();
    assert_eq!(heard(&s, 1), [(60, 0.0, 2.0), (60, 2.0, 6.0)]);
    assert!(!said.contains("both are heard"), "{said}");
    assert!(said.contains("over 1"), "{said}");
}

#[test]
fn the_loop_is_the_bar_the_playhead_is_in_after_a_change_of_meter() {
    let (mut s, mut d) = session(1);
    s.edit(TempoCommand::SetTimeSignature {
        at: at(4.0),
        numer: 3,
        denom: 4,
    });
    // Bar 1 is beats 0 to 4, bar 2 beats 4 to 7, bar 3 beats 7 to 10.
    s.transport(TransientCommand::Locate { at: at(8.0) });
    d.run(&mut s, "transport.toggle-loop", None);
    assert_eq!(s.document().loop_region, Some((at(7.0), at(10.0))));
}

#[test]
fn a_glued_note_bends_where_each_of_them_did() {
    let (mut s, mut d) = session(1);
    clip(
        &mut s,
        (1, 10),
        0.0,
        8.0,
        &[(1, 60, 0.0, 1.0), (2, 60, 1.0, 1.0), (3, 60, 2.0, 1.0)],
    );
    let (track, clip) = (TrackId(1), ClipId(10));
    let point = |beats: f64, value: f32| ExprPoint {
        at: at(beats),
        value,
    };
    s.edit(NoteCommand::SetExpression {
        track,
        clip,
        note: NoteId(2),
        which: Expr::Pitch,
        points: vec![point(0.0, 1.0), point(1.0, 2.0)],
    });
    d.edit.focus = Focus::Piano(applause_edit::PianoTarget { track, clip });
    for n in 1..=3 {
        d.edit.selection.add_note(clip, NoteId(n));
    }
    d.run(&mut s, "note.glue", None);
    let notes = &s.document().track(track).unwrap().clips[0].notes;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].len, at(3.0));
    let bend = |beats: f64| notes[0].expression.value(Expr::Pitch, at(beats));
    assert_eq!((bend(0.0), bend(0.9)), (0.0, 0.0), "the first did not bend");
    assert_eq!((bend(1.0), bend(1.5)), (1.0, 1.5), "the second as it did");
    assert_eq!((bend(2.0), bend(2.9)), (0.0, 0.0), "nor did the third");
}

#[test]
fn what_is_written_on_glued_notes_is_said_once() {
    use applause_edit::ops::marks::joined;
    assert_eq!(joined("mute", "mute"), "mute");
    assert_eq!(joined("hel-", "lo"), "hello");
    assert_eq!(joined("lo", "-"), "lo", "the vowel is carried on by itself");
    assert_eq!(joined("", "tap"), "tap");
    assert_eq!(joined("mute", "slide"), "mute slide");
    let long = "a".repeat(70);
    assert_eq!(joined(&long, "and too much to fit"), long);
}

#[test]
fn muted_notes_are_still_there_and_muted_when_their_clips_are_glued() {
    let (mut s, mut d) = session(1);
    clip(
        &mut s,
        (1, 10),
        0.0,
        4.0,
        &[(1, 60, 0.0, 1.0), (2, 61, 1.0, 1.0)],
    );
    clip(&mut s, (1, 11), 4.0, 4.0, &[(3, 62, 0.0, 1.0)]);
    clip(&mut s, (1, 12), 2.0, 4.0, &[(4, 63, 0.0, 1.0)]);
    let (track, clip) = (TrackId(1), ClipId(10));
    s.edit(NoteCommand::SetMuted {
        track,
        clip,
        note: NoteId(2),
        muted: true,
    });
    s.edit(ClipCommand::SetMuted {
        track,
        clip: ClipId(12),
        muted: true,
    });
    let before = heard(&s, 1);
    select(&mut d, &[(1, 10), (1, 11), (1, 12)]);
    d.run(&mut s, "clip.merge-selected", None);
    assert_eq!(heard(&s, 1), before, "a muted clip hides nothing");
    let c = &s.document().track(track).unwrap().clips[0];
    let mut muted: Vec<u8> = c
        .notes
        .iter()
        .filter(|n| n.expression.muted)
        .map(|n| n.pitch)
        .collect();
    muted.sort();
    assert_eq!((c.notes.len(), muted), (4, vec![61, 63]));
    s.undo();
    assert_eq!(
        s.document().track(track).unwrap().clips.len(),
        3,
        "one step back"
    );
}

/// An audio track, 9, with a tone of eight beats at 120 for a clip of it.
fn recorded() -> (Session, Driver) {
    let (mut s, d) = session(0);
    let rate = s.config().sample_rate;
    let tone = |i: usize| (i as f32 * 0.03).sin() * (0.2 + 0.1 * (i as f32 * 0.0001).sin());
    s.adopt_take(1, vec![(0..(4.0 * rate) as usize).map(tone).collect()]);
    s.edit(TrackCommand::Add {
        id: TrackId(9),
        kind: TrackKind::Audio,
        name: "Tape".into(),
    });
    audio(&mut s, 90, 1.0, 6.0, 4000);
    (s, d)
}

fn audio(s: &mut Session, clip: u64, start: f64, len: f64, offset_samples: i64) {
    s.edit(ClipCommand::AddAudio {
        track: TrackId(9),
        clip: ClipId(clip),
        source: AudioSource::Take(1),
        start: at(start),
        len: at(len),
        offset_samples,
    });
}

fn tape(s: &Session) -> Vec<AudioClip> {
    let t = s.document().track(TrackId(9)).unwrap();
    t.audio_clips.iter().cloned().collect()
}

/// The most the song sounds other than `before`, from beat 0 to 12.
fn change(s: &mut Session, before: &[f32]) -> f32 {
    let (now, _) = s.bounce(at(0.0), at(12.0));
    assert_eq!(now.len(), before.len());
    let apart = now.iter().zip(before).map(|(a, b)| (a - b).abs());
    apart.fold(0.0, f32::max)
}

#[test]
fn pieces_of_a_recording_are_made_whole_again() {
    let (track, clip) = (TrackId(9), ClipId(90));
    let played: [&[Command]; 5] = [
        &[],
        &[
            ClipCommand::SetAudioWarp {
                track,
                clip,
                stretch: 0.87,
                pitch_semitones: 0.0,
            }
            .into(),
            ClipCommand::SetAudioResampling {
                track,
                clip,
                care: Some(Care::Vintage),
            }
            .into(),
        ],
        &[ClipCommand::SetAudioReverse {
            track,
            clip,
            reversed: true,
        }
        .into()],
        &[ClipCommand::SetAudioWarp {
            track,
            clip,
            stretch: 1.31,
            pitch_semitones: 0.0,
        }
        .into()],
        &[ClipCommand::SetAudioMix {
            track,
            clip,
            gain_db: -4.0,
            fade_in: at(0.5),
            fade_out: at(0.25),
        }
        .into()],
    ];
    for how in played {
        let (mut s, mut d) = recorded();
        s.edit_all(how.to_vec());
        let was = tape(&s);
        for beat in [2.7, 5.01, 3.3] {
            s.transport(TransientCommand::Locate { at: at(beat) });
            let on = tape(&s).iter().map(|c| (9, c.id.0)).collect::<Vec<_>>();
            select(&mut d, &on);
            d.run(&mut s, "clip.split-at-playhead", None);
        }
        assert_eq!(tape(&s).len(), 4);
        let all = tape(&s).iter().map(|c| (9, c.id.0)).collect::<Vec<_>>();
        select(&mut d, &all);
        d.run(&mut s, "clip.merge-selected", None);
        let now = tape(&s);
        assert_eq!(now.len(), 1, "{how:?}");
        let far = now[0].offset_samples - was[0].offset_samples;
        assert!(far.abs() <= 1, "{far} samples out: {how:?}");
        let offset_samples = was[0].offset_samples;
        let is = AudioClip {
            offset_samples,
            ..now[0].clone()
        };
        assert_eq!(is, was[0], "it is the clip it was");
        assert!(d.edit.selection.clips().contains(clip));
        s.undo();
        assert_eq!(tape(&s).len(), 4, "one step back");
    }
}

#[test]
fn other_audio_clips_become_one_recording_of_what_was_heard() {
    let (mut s, mut d) = recorded();
    // One over the end of the first, louder and faded, and one after a gap,
    // played at another speed. One is muted, and one is another track's.
    audio(&mut s, 91, 5.0, 3.0, 30_000);
    audio(&mut s, 92, 9.0, 2.0, 100);
    audio(&mut s, 93, 2.0, 1.0, 100);
    let track = TrackId(9);
    s.edit_all([
        ClipCommand::SetAudioMix {
            track,
            clip: ClipId(91),
            gain_db: 5.0,
            fade_in: at(1.0),
            fade_out: at(0.5),
        }
        .into(),
        ClipCommand::SetAudioWarp {
            track,
            clip: ClipId(92),
            stretch: 0.8,
            pitch_semitones: 3.0,
        }
        .into(),
        ClipCommand::SetMuted {
            track,
            clip: ClipId(93),
            muted: true,
        }
        .into(),
        ClipCommand::SetName {
            track,
            clip: ClipId(90),
            name: Some("Bass".into()),
        }
        .into(),
    ]);
    let (before, _) = s.bounce(at(0.0), at(12.0));
    assert!(before.iter().any(|x| x.abs() > 0.1));

    // The one in the middle is not selected, and is heard as it was.
    select(&mut d, &[(9, 90), (9, 92), (9, 93)]);
    let done = d.run(&mut s, "clip.merge-selected", None).unwrap();
    assert_eq!(
        done.status.as_deref(),
        Some("Glued 3 clips into one new recording")
    );
    let now = tape(&s);
    let muted: Vec<bool> = now.iter().map(|c| c.muted).collect();
    assert_eq!(muted, [true, false], "the muted one is as it was");
    let c = &now[1];
    assert_eq!((c.start, c.len, c.gain_db), (at(1.0), at(10.0), 0.0));
    assert_eq!(c.name.as_deref(), Some("Bass"));
    assert!(
        d.edit.selection.clips().contains(c.id),
        "it is what is held"
    );
    let far = change(&mut s, &before);
    assert!(far < 2e-3, "it sounds as it did: {far}");

    s.undo();
    assert_eq!(tape(&s).len(), 4, "one step back");
    assert_eq!(change(&mut s, &before), 0.0);
}

#[test]
fn a_clip_whose_recording_is_lost_is_not_glued() {
    let (mut s, mut d) = recorded();
    s.edit(ClipCommand::AddAudio {
        track: TrackId(9),
        clip: ClipId(91),
        source: AudioSource::File("/nowhere/at/all.wav".into()),
        start: at(8.0),
        len: at(1.0),
        offset_samples: 0,
    });
    let before = tape(&s);
    select(&mut d, &[(9, 90), (9, 91)]);
    let done = d.run(&mut s, "clip.merge-selected", None).unwrap();
    assert_eq!(done.unavailable.len(), 1, "it says why");
    assert_eq!(tape(&s), before);
}

#[test]
fn notes_are_glued_over_a_small_gap_and_chosen_ones_over_any() {
    let (mut s, mut d) = session(1);
    let notes = [
        (1, 60, 0.0, 0.9),
        (2, 60, 1.0, 1.0),
        (3, 60, 5.0, 1.0),
        (4, 64, 0.0, 1.0),
    ];
    clip(&mut s, (1, 10), 0.0, 8.0, &notes);
    let of = (TrackId(1), ClipId(10));
    d.edit.focus = Focus::Piano(PianoTarget {
        track: of.0,
        clip: of.1,
    });
    let keys = Keymap::standard();
    let ctrl_j = |focus| {
        keys.resolve(KeyChord::ctrl('j'), focus, false)
            .map(str::to_string)
    };
    assert_eq!(ctrl_j(d.edit.focus).as_deref(), Some("note.glue"));
    assert_eq!(
        ctrl_j(Focus::Arrange).as_deref(),
        Some("clip.merge-selected")
    );

    let step = d.edit.snap.step();
    assert!(at(0.1) <= step && step < at(3.0));
    let pick = |d: &mut Driver, notes: &[u64]| {
        d.edit.selection = Selection::new();
        notes
            .iter()
            .for_each(|n| d.edit.selection.add_note(of.1, NoteId(*n)));
    };
    pick(&mut d, &[1, 2, 3, 4]);
    d.run(&mut s, "note.glue", None);
    assert_eq!(
        heard(&s, 1),
        [(60, 0.0, 2.0), (60, 5.0, 6.0), (64, 0.0, 1.0)]
    );

    pick(&mut d, &[1, 3]);
    d.run(&mut s, "note.glue", None);
    assert_eq!(
        heard(&s, 1),
        [(60, 0.0, 6.0), (64, 0.0, 1.0)],
        "only those, so those"
    );
    s.undo();
    s.undo();
    assert_eq!(heard(&s, 1).len(), 4);
}
