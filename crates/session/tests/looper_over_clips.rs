//! A performance captured onto tracks that had clips of their own: what was
//! quiet while it was played is quiet afterwards, and nothing else is changed.

use applause_session_shared as _;

use std::path::PathBuf;

use applause_model::clip::{AudioClip, AudioSource, Clip, ClipCommand, StretchAlgo};
use applause_model::ids::{ClipId, CompId, NoteId, TrackId};
use applause_model::note::{Expr, ExprPoint, NoteCommand};
use applause_model::takes::TakeCommand;
use applause_model::{Command, TransientCommand};
use applause_session::{LoopAsk, Phrase, PhraseNote, RawMidi};
use applause_time::MusicalTime;

mod loop_rig;
use loop_rig::*;

const BEAT: usize = BAR / 4;

/// A steady tone, so that any sample of it that is missing is missed.
fn tone(hz: f32, loud: f32) -> impl Fn(usize) -> f32 {
    move |i| (i as f32 / 48_000.0 * hz * std::f32::consts::TAU).sin() * loud
}

/// The rig with a recording to make clips of, and a loop of a bar in slot 0.
fn with_audio() -> (Rig, AudioSource, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path: PathBuf = dir.path().join("own.wav");
    wav(&path, (0..BAR * 12).map(tone(330.0, 0.2)).collect());
    let mut rig = Rig::new();
    rig.press(VOX, 0);
    rig.run(BAR * 2, hum);
    rig.ask(LoopAsk::Stop(None));
    rig.quiet(BAR);
    (rig, AudioSource::File(path), dir)
}

fn audio(rig: &mut Rig, id: u64, source: &AudioSource, start: f64, until: f64) {
    rig.s.edit(ClipCommand::AddAudio {
        track: VOX,
        clip: ClipId(id),
        source: source.clone(),
        start: beats(start),
        len: beats(until - start),
        offset_samples: (start * BEAT as f64) as u64,
    });
}

fn notes(rig: &mut Rig, id: u64, start: f64, until: f64, notes: &[(f64, f64, u8)]) {
    let (track, clip) = (KEYS, ClipId(id));
    let add = ClipCommand::AddMidi {
        track,
        clip,
        start: beats(start),
        len: beats(until - start),
    };
    let mut cmds = vec![Command::from(add)];
    cmds.extend(notes.iter().enumerate().map(|(i, &(at, long, pitch))| {
        let note = NoteCommand::Add {
            track,
            clip,
            note: NoteId(id * 100 + i as u64),
            pitch,
            start: beats(at - start),
            len: beats(long),
            velocity: 0.8,
        };
        Command::from(note)
    }));
    rig.s.edit_all(cmds);
}

/// The performance: in at beat 4, muted from 8 to 12, out at 16, back at 20 and
/// out for good at 24. Returns what was heard, to beat 28.
fn perform(rig: &mut Rig, track: TrackId) -> Vec<f32> {
    rig.rewind();
    // What was edited is in place before the song is played.
    rig.quiet(BAR);
    rig.play();
    let mut live = rig.quiet(BAR / 2);
    rig.launch(track, 0);
    live.extend(rig.quiet(BAR / 2 * 3));
    rig.ask(LoopAsk::Mute(track));
    live.extend(rig.quiet(BAR));
    rig.ask(LoopAsk::Mute(track));
    live.extend(rig.quiet(BAR / 2));
    rig.ask(LoopAsk::Stop(Some(track)));
    live.extend(rig.quiet(BAR));
    rig.launch(track, 0);
    live.extend(rig.quiet(BAR));
    rig.ask(LoopAsk::Stop(Some(track)));
    live.extend(rig.quiet(BAR * 3 / 2));
    rig.s.transport(TransientCommand::Stop);
    rig.quiet(BLOCK);
    assert!(live.len() >= BAR * 7);
    live
}

/// Where the two differ, in beats, leaving out `seam` samples after each beat
/// something began or ended on: the engine lets go over a few milliseconds.
fn differs(live: &[f32], again: &[f32], seams: &[f64], by: f32) -> Vec<(f64, f64)> {
    let near = |i: usize| {
        let at = |b: &f64| (*b * BEAT as f64) as usize;
        seams.iter().any(|b| (at(b)..at(b) + 300).contains(&i))
    };
    let mut out: Vec<(f64, f64)> = Vec::new();
    for i in (0..live.len()).filter(|&i| !near(i) && (live[i] - again[i]).abs() > by) {
        let beat = i as f64 / BEAT as f64;
        match out.last_mut() {
            Some((_, to)) if beat - *to < 0.25 => *to = beat,
            _ => out.push((beat, beat)),
        }
    }
    out
}

#[test]
fn clips_that_were_quiet_under_a_loop_are_quiet_when_it_is_captured() {
    let (mut rig, own, _dir) = with_audio();
    // Before and into it; under the mute; from the gap into the second time;
    // from inside the second time to after it.
    for (id, from, until) in [
        (901, 1.0, 6.0),
        (902, 7.0, 13.0),
        (903, 17.0, 21.0),
        (904, 23.0, 27.0),
    ] {
        audio(&mut rig, id, &own, from, until);
    }
    let live = perform(&mut rig, VOX);
    rig.ask(LoopAsk::Capture);
    let again = rig.played_back(live.len());
    let seams = [4.0, 8.0, 12.0, 16.0, 20.0, 24.0];
    assert_eq!(differs(&live, &again, &seams, 2e-3), []);
}

/// The rig with a loop of one note in slot 0 of the keys.
fn with_notes() -> Rig {
    let mut rig = Rig::new();
    with_a_phrase(&mut rig);
    rig
}

fn with_a_phrase(rig: &mut Rig) {
    let phrase = Phrase::new(vec![PhraseNote {
        pitch: 48,
        velocity: 0.8,
        start: beats(1.0),
        len: beats(1.0),
    }]);
    let (track, slot, name) = (KEYS, 0, None);
    rig.ask(LoopAsk::SendPhrase {
        track,
        slot,
        phrase,
        name,
    });
}

/// Which sixteenths of it something is heard in.
fn loud(out: &[f32]) -> Vec<bool> {
    let power = |b: &[f32]| b.iter().map(|s| s * s).sum::<f32>() / b.len() as f32;
    out.chunks(BEAT / 4).map(|b| power(b) > 1e-5).collect()
}

#[test]
fn notes_that_were_quiet_under_a_loop_are_quiet_when_it_is_captured() {
    let mut rig = with_notes();
    // One held over the start, one begun and ended under the loop, one under
    // the mute, and one that begins there and is held past the end.
    notes(
        &mut rig,
        901,
        1.0,
        14.0,
        &[(2.0, 4.0, 60), (6.0, 1.0, 62), (9.0, 1.0, 64)],
    );
    notes(
        &mut rig,
        902,
        14.0,
        28.0,
        &[(15.0, 2.0, 65), (18.0, 1.0, 67), (23.0, 3.0, 69)],
    );
    let live = perform(&mut rig, KEYS);
    rig.ask(LoopAsk::Capture);
    let again = rig.played_back(live.len());
    assert_eq!(loud(&live), loud(&again));
}

// --- what is left of a clip ------------------------------------------------

fn own_audio(rig: &Rig) -> Vec<AudioClip> {
    let t = rig.s.document().track(VOX).unwrap();
    let own = |c: &&AudioClip| c.name.as_deref() != Some("Loop 1");
    t.audio_clips.iter().filter(own).cloned().collect()
}

fn own_notes(rig: &Rig) -> Vec<Clip> {
    let t = rig.s.document().track(KEYS).unwrap();
    let own = |c: &&Clip| c.name.as_deref() != Some("Loop 1");
    t.clips.iter().filter(own).cloned().collect()
}

fn spans(all: impl Iterator<Item = (MusicalTime, MusicalTime)>) -> Vec<(f64, f64)> {
    all.map(|(at, len)| (at.beats(), (at + len).beats()))
        .collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-6
}

const SEAMS: [f64; 6] = [4.0, 8.0, 12.0, 16.0, 20.0, 24.0];

/// Perform, capture, play it back, and take the capture back again: it is as
/// it was heard, and then the song is what it was.
fn and_back(rig: &mut Rig, track: TrackId, by: f32) -> Vec<(f64, f64)> {
    let before = rig.s.document().clone();
    let live = perform(rig, track);
    assert_eq!(*rig.s.document(), before, "playing changes nothing");
    rig.ask(LoopAsk::Capture);
    let after = rig.s.document().clone();
    let again = rig.played_back(live.len());
    rig.s.undo();
    assert_eq!(*rig.s.document(), before, "one step back");
    rig.s.redo();
    assert_eq!(*rig.s.document(), after, "and forward");
    differs(&live, &again, &SEAMS, by)
}

#[test]
fn a_clip_keeps_its_gain_its_name_and_its_own_fades() {
    let (mut rig, own, _dir) = with_audio();
    audio(&mut rig, 901, &own, 0.0, 28.0);
    let (track, clip) = (VOX, ClipId(901));
    rig.s.edit_all([
        Command::from(ClipCommand::SetAudioMix {
            track,
            clip,
            gain_db: -3.0,
            fade_in: beats(1.0),
            fade_out: beats(2.0),
        }),
        ClipCommand::SetName {
            track,
            clip,
            name: Some("Verse".into()),
        }
        .into(),
    ]);
    assert_eq!(and_back(&mut rig, VOX, 2e-3), []);
    let left = own_audio(&rig);
    let at = spans(left.iter().map(|c| (c.start, c.len)));
    assert_eq!(at, [(0.0, 4.0), (16.0, 20.0), (24.0, 28.0)]);
    assert_eq!(left[0].id, clip, "the first of them is the clip itself");
    for c in &left {
        assert_eq!((c.gain_db, c.name.as_deref()), (-3.0, Some("Verse")));
        assert_eq!(c.source, own);
    }
    let fades: Vec<_> = left.iter().map(|c| (c.fade_in, c.fade_out)).collect();
    let none = beats(0.0);
    let last = fades[2].0;
    // It comes back where no new clip is, with the edge the engine gave it.
    assert_eq!(
        fades,
        [(beats(1.0), none), (none, none), (last, beats(2.0))]
    );
}

#[test]
fn a_fade_that_is_cut_through_goes_on_at_the_level_it_had() {
    let (mut rig, own, _dir) = with_audio();
    let mix = |rig: &mut Rig, id: u64, fade_in: f64, fade_out: f64| {
        rig.s.edit(ClipCommand::SetAudioMix {
            track: VOX,
            clip: ClipId(id),
            gain_db: -2.0,
            fade_in: beats(fade_in),
            fade_out: beats(fade_out),
        });
    };
    // Fading in over the start, and out over the gap in the middle and more.
    audio(&mut rig, 901, &own, 2.0, 7.0);
    mix(&mut rig, 901, 4.0, 0.0);
    audio(&mut rig, 902, &own, 14.0, 27.0);
    mix(&mut rig, 902, 0.0, 11.0);
    assert_eq!(and_back(&mut rig, VOX, 2e-3), []);
    let left = own_audio(&rig);
    assert!(left.iter().all(|c| c.gain_db == -2.0), "still its own");
}

#[test]
fn a_clip_that_is_reversed_or_stretched_goes_on_from_where_it_was() {
    for (stretch, pitch_semitones, reversed) in
        [(1.0, 0.0, true), (1.25, 0.0, false), (0.8, 3.0, true)]
    {
        let (mut rig, own, _dir) = with_audio();
        audio(&mut rig, 901, &own, 2.0, 26.0);
        let (track, clip) = (VOX, ClipId(901));
        rig.s.edit_all([
            Command::from(ClipCommand::SetAudioWarp {
                track,
                clip,
                stretch,
                pitch_semitones,
            }),
            ClipCommand::SetAudioReverse {
                track,
                clip,
                reversed,
            }
            .into(),
        ]);
        // To a sample of the recording, where it is read between two.
        let by = if stretch == 1.0 { 2e-3 } else { 0.02 };
        assert_eq!(and_back(&mut rig, VOX, by), [], "{stretch} {reversed}");
        for c in own_audio(&rig) {
            assert_eq!((c.stretch, c.reversed), (stretch, reversed));
        }
    }
}

#[test]
fn a_clip_stretched_at_its_pitch_reads_on_from_the_same_place() {
    let (mut rig, own, _dir) = with_audio();
    audio(&mut rig, 901, &own, 0.0, 28.0);
    let (track, clip) = (VOX, ClipId(901));
    rig.s.edit_all([
        Command::from(ClipCommand::SetAudioWarp {
            track,
            clip,
            stretch: 2.0,
            pitch_semitones: 5.0,
        }),
        ClipCommand::SetAudioStretchAlgo {
            track,
            clip,
            algo: StretchAlgo::Wsola,
        }
        .into(),
    ]);
    let _ = perform(&mut rig, VOX);
    rig.ask(LoopAsk::Capture);
    let left = own_audio(&rig);
    let read: Vec<f64> = left.iter().map(|c| c.offset_samples as f64).collect();
    // Half as fast, whatever its pitch is.
    let beat = BEAT as f64;
    assert_eq!(read, [0.0, 8.0 * beat, 12.0 * beat]);
    assert!(left.iter().all(|c| c.algo == StretchAlgo::Wsola));
    assert!(left.iter().all(|c| c.pitch_semitones == 5.0));
}

#[test]
fn a_piece_does_not_come_out_on_top_of_what_it_was_under() {
    let (mut rig, own, dir) = with_audio();
    let high: PathBuf = dir.path().join("high.wav");
    wav(&high, (0..BAR * 12).map(tone(880.0, 0.1)).collect());
    audio(&mut rig, 901, &own, 0.0, 28.0);
    audio(&mut rig, 902, &AudioSource::File(high), 17.0, 18.0);
    // One that is muted hides nothing, and is let be.
    audio(&mut rig, 903, &own, 2.0, 26.0);
    let (track, clip, muted) = (VOX, ClipId(903), true);
    rig.s.edit(ClipCommand::SetMuted { track, clip, muted });
    assert_eq!(and_back(&mut rig, VOX, 2e-3), []);
    let left = own_audio(&rig);
    let muted: Vec<_> = left.iter().filter(|c| c.muted).collect();
    assert_eq!(spans(muted.iter().map(|c| (c.start, c.len))), [(2.0, 26.0)]);
}

#[test]
fn a_clip_with_other_takes_is_still_the_take_of_its_group() {
    let (mut rig, own, _dir) = with_audio();
    let (track, comp) = (VOX, CompId(950));
    // Cut short; and one that is quiet from end to end.
    for (n, comp, from, until) in [(901, comp, 2.0, 6.0), (911, CompId(951), 9.0, 11.0)] {
        audio(&mut rig, n, &own, from, until);
        audio(&mut rig, n + 1, &own, from, until);
        let (stash, active) = (ClipId(n), ClipId(n + 1));
        rig.s.edit(TakeCommand::Stash {
            track,
            comp,
            stash,
            active,
        });
    }
    assert_eq!(and_back(&mut rig, VOX, 2e-3), []);
    let t = rig.s.document().track(VOX).unwrap();
    assert_eq!(t.takes.len(), 2, "no take is lost");
    let by = |id: u64| t.audio_clips.iter().find(|c| c.id == ClipId(id)).unwrap();
    assert_eq!((by(902).comp, by(902).len), (Some(comp), beats(2.0)));
    assert_eq!((by(912).comp, by(912).muted), (Some(CompId(951)), true));
}

#[test]
fn a_note_goes_under_a_clip_on_top_and_comes_out_again() {
    let mut rig = with_notes();
    notes(
        &mut rig,
        901,
        0.0,
        28.0,
        &[(2.0, 1.0, 60), (16.5, 3.0, 62), (25.0, 1.0, 64)],
    );
    notes(&mut rig, 902, 17.0, 18.5, &[(17.5, 0.5, 72)]);
    let live = perform(&mut rig, KEYS);
    rig.ask(LoopAsk::Capture);
    let again = rig.played_back(live.len());
    assert_eq!(loud(&live), loud(&again));
    // In the gap: the note, the one on top, and the rest of the note.
    let left = own_notes(&rig);
    let mut at = spans(left.iter().map(|c| (c.start, c.len)));
    at.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let gap = [(16.0, 17.0), (17.0, 18.5), (18.5, 20.0)];
    assert_eq!(at, [&[(0.0, 4.0)], &gap[..], &[(24.0, 28.0)]].concat());
}

#[test]
fn notes_keep_their_bends_and_go_where_they_begin() {
    let mut rig = with_notes();
    let track = KEYS;
    let all = [
        (2.0, 4.0, 60),
        (9.0, 1.0, 64),
        (17.0, 5.0, 65),
        (25.0, 1.0, 67),
    ];
    notes(&mut rig, 901, 1.0, 27.0, &all);
    let bend = vec![
        ExprPoint {
            at: beats(0.0),
            value: 0.0,
        },
        ExprPoint {
            at: beats(4.0),
            value: 2.0,
        },
    ];
    for note in [90_100, 90_102] {
        rig.s.edit(NoteCommand::SetExpression {
            track,
            clip: ClipId(901),
            note: NoteId(note),
            which: Expr::Pitch,
            points: bend.clone(),
        });
    }
    let before = rig.s.document().clone();
    let _ = perform(&mut rig, KEYS);
    rig.ask(LoopAsk::Capture);
    let left = own_notes(&rig);
    let at = spans(left.iter().map(|c| (c.start, c.len)));
    assert_eq!(at, [(1.0, 4.0), (16.0, 20.0), (24.0, 27.0)]);
    let in_song = |c: &Clip| -> Vec<(f64, f64, u8)> {
        let one = |n: &applause_model::note::Note| {
            let at = c.start + n.start;
            (at.beats(), n.len.beats(), n.pitch)
        };
        c.notes.iter().map(one).collect()
    };
    let got: Vec<_> = left.iter().flat_map(in_song).collect();
    // The length is the note's own: it is the end of the clip that ends it.
    assert_eq!(got, [(2.0, 4.0, 60), (17.0, 5.0, 65), (25.0, 1.0, 67)]);
    for c in &left[..2] {
        assert_eq!(c.notes[0].expression.get(Expr::Pitch), &bend[..]);
    }
    rig.s.undo();
    assert_eq!(*rig.s.document(), before);
}

// --- heard along with a loop -----------------------------------------------

#[test]
fn a_loop_that_is_the_clip_itself_can_be_put_in_and_nobody_hears_it() {
    let (mut rig, own, _dir) = with_audio();
    audio(&mut rig, 901, &own, 0.0, 28.0);
    // A bar of 330 a second is 660 times round, so it is in step wherever it
    // is launched.
    rig.ask(LoopAsk::SendRange {
        tracks: vec![VOX],
        from: beats(8.0),
        until: beats(12.0),
    });
    let song = rig.played_back(BAR * 7);
    rig.play();
    rig.quiet(BAR / 2);
    rig.launch(VOX, 1);
    rig.quiet(BAR * 2);
    rig.ask(LoopAsk::Stop(Some(VOX)));
    rig.quiet(BAR * 2);
    rig.s.transport(TransientCommand::Stop);
    rig.quiet(BLOCK);
    rig.ask(LoopAsk::Capture);
    assert_eq!(
        own_audio(&rig).len(),
        4,
        "cut in two, with two laps between"
    );
    let again = rig.played_back(BAR * 7);
    let loudest = |out: &[f32]| out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(near(loudest(&song), loudest(&again)));
    // The seams and all, but for the few milliseconds it comes back over.
    assert_eq!(differs(&song, &again, &[], 2e-3), []);
}

#[test]
fn a_clip_heard_while_a_loop_was_recorded_over_it_is_there_with_it() {
    let (mut rig, own, _dir) = with_audio();
    audio(&mut rig, 901, &own, 2.0, 18.0);
    rig.rewind();
    rig.play();
    let mut live = rig.quiet(BAR / 2);
    rig.press(VOX, 1);
    // In at beat 4, a bar of it, and out at 12. What is sung is not in what
    // comes out, so it is added here.
    let top = rig.at + BAR / 2;
    let sung = move |i: usize| match i {
        i if (top..top + BAR).contains(&i) => hum(i - top),
        _ => 0.0,
    };
    live.extend(rig.run(BAR * 2, sung));
    for (i, s) in live[BAR..BAR * 2].iter_mut().enumerate() {
        *s += sung(top + i);
    }
    rig.ask(LoopAsk::Stop(Some(VOX)));
    live.extend(rig.quiet(BAR * 2));
    rig.s.transport(TransientCommand::Stop);
    rig.quiet(BLOCK);
    rig.ask(LoopAsk::Capture);
    let again = rig.played_back(live.len());
    assert_eq!(differs(&live, &again, &[4.0, 8.0, 12.0], 4e-3), []);
}

#[test]
fn notes_heard_while_a_loop_was_recorded_over_them_are_there_with_it() {
    let mut rig = Rig::new();
    notes(
        &mut rig,
        901,
        0.0,
        16.0,
        &[(3.0, 2.0, 50), (5.0, 0.5, 52), (9.0, 0.5, 53)],
    );
    rig.play();
    rig.quiet(BAR / 2);
    rig.press(KEYS, 0);
    rig.quiet(BAR);
    let data = |v| [0x90, 72, v];
    let key = |rig: &mut Rig, v: u8| {
        let (frame, len) = (0, 3);
        let data = data(v);
        rig.s.write_midi(RawMidi { frame, data, len });
    };
    key(&mut rig, 100);
    rig.quiet(BEAT / 2);
    key(&mut rig, 0);
    rig.quiet(BAR * 3 / 2);
    rig.s.transport(TransientCommand::Stop);
    rig.quiet(BLOCK);
    rig.ask(LoopAsk::Capture);
    let t = rig.s.document().track(KEYS).unwrap();
    let new = t.clips.last().unwrap();
    assert_eq!(new.start, beats(4.0));
    let round = |b: f64| (b * 10.0).round() / 10.0;
    let mut got: Vec<_> = new
        .notes
        .iter()
        .map(|n| (round(n.start.beats()), n.pitch))
        .collect();
    got.sort_by(|a, b| a.partial_cmp(b).unwrap());
    // The one held over the line goes on, the one in the first time round is
    // there, and the one that was quiet in the second is not.
    assert_eq!(&got[..4], [(0.0, 50), (1.0, 52), (2.0, 72), (6.0, 72)]);
    assert!(got.iter().all(|n| n.1 != 53));
}

#[test]
fn a_clip_is_back_as_soon_as_the_loop_begins_to_die_away() {
    let (mut rig, own, _dir) = with_audio();
    audio(&mut rig, 901, &own, 2.0, 26.0);
    rig.rewind();
    rig.play();
    let mut live = rig.quiet(BAR / 2);
    rig.launch(VOX, 0);
    live.extend(rig.quiet(BAR));
    rig.ask(LoopAsk::Fade(Some(VOX)));
    live.extend(rig.quiet(BAR * 4));
    rig.s.transport(TransientCommand::Stop);
    rig.quiet(BLOCK);
    let began = rig.s.document().clone();
    rig.ask(LoopAsk::Capture);
    let again = rig.played_back(live.len());
    let seams: Vec<f64> = (0..28).map(f64::from).collect();
    assert_eq!(differs(&live, &again, &seams, 3e-3), []);
    rig.s.undo();
    assert_eq!(*rig.s.document(), began);
}

#[test]
fn notes_do_not_die_away_and_the_clip_is_back_at_once() {
    let mut rig = with_notes();
    let all = [
        (3.0, 1.0, 60),
        (6.5, 0.5, 62),
        (9.0, 0.5, 64),
        (13.0, 1.0, 65),
    ];
    notes(&mut rig, 901, 0.0, 16.0, &all);
    rig.rewind();
    rig.quiet(BAR);
    rig.play();
    let mut live = rig.quiet(BAR / 2);
    rig.launch(KEYS, 0);
    live.extend(rig.quiet(BAR));
    rig.ask(LoopAsk::Fade(Some(KEYS)));
    live.extend(rig.quiet(BAR * 5 / 2));
    rig.s.transport(TransientCommand::Stop);
    rig.quiet(BLOCK);
    rig.ask(LoopAsk::Capture);
    let again = rig.played_back(live.len());
    assert_eq!(loud(&live), loud(&again));
}

// --- what is not cut -------------------------------------------------------

#[test]
fn a_loop_that_has_been_deleted_since_leaves_the_clips_alone() {
    let (mut rig, own, _dir) = with_audio();
    audio(&mut rig, 901, &own, 0.0, 28.0);
    let _ = perform(&mut rig, VOX);
    rig.ask(LoopAsk::Tweak {
        track: VOX,
        slot: 0,
        how: applause_session::Tweak::Clear,
    });
    let before = own_audio(&rig);
    assert!(rig.s.looper(LoopAsk::Capture).is_err());
    assert_eq!(own_audio(&rig), before);
}

#[test]
fn a_loop_put_down_by_hand_lies_on_top_and_cuts_nothing() {
    let (mut rig, own, _dir) = with_audio();
    audio(&mut rig, 901, &own, 0.0, 28.0);
    let before = own_audio(&rig);
    let put = |laps, onto| LoopAsk::Put {
        track: VOX,
        slot: 0,
        layer: None,
        onto,
        at: beats(4.0),
        laps,
    };
    rig.launch(VOX, 0);
    rig.quiet(BAR);
    rig.rewind();
    rig.s.transport(TransientCommand::Locate { at: beats(4.0) });
    // From the menu, dragged to a track, and from the button.
    for ask in [
        put(1, None),
        put(4, None),
        put(1, Some(VOX)),
        LoopAsk::PutPlaying,
    ] {
        rig.ask(ask.clone());
        assert_eq!(own_audio(&rig), before, "{ask:?}");
        let t = rig.s.document().track(VOX).unwrap();
        assert_eq!(t.audio_clips[1].start, beats(4.0));
        rig.s.undo();
    }
    rig.ask(put(1, None));
    // Only the one on top is heard, as with any clip on another, and the one
    // under it goes on after it.
    let out = rig.played_back(BAR * 3);
    let most = |b: &[f32]| b.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let alone = most(&out[BAR..BAR + 2000]);
    assert!((0.35..0.42).contains(&alone), "not the two added: {alone}");
    assert!((most(&out[BAR * 2 + 2000..]) - 0.2).abs() < 1e-3);
}

#[test]
fn what_is_captured_while_the_song_goes_on_is_captured_once() {
    let (mut rig, own, _dir) = with_audio();
    audio(&mut rig, 901, &own, 0.0, 28.0);
    rig.rewind();
    rig.play();
    let mut live = rig.quiet(BAR / 2);
    rig.launch(VOX, 0);
    live.extend(rig.quiet(BAR * 2));
    rig.ask(LoopAsk::Capture);
    live.extend(rig.quiet(BAR));
    rig.ask(LoopAsk::Stop(Some(VOX)));
    live.extend(rig.quiet(BAR));
    rig.s.transport(TransientCommand::Stop);
    rig.quiet(BLOCK);
    rig.ask(LoopAsk::Capture);
    let again = rig.played_back(live.len());
    let seams: Vec<f64> = (0..20)
        .map(|b| f64::from(b) / 2.0)
        .chain([10.0, 14.0, 16.0])
        .collect();
    assert_eq!(differs(&live, &again, &seams, 3e-3), []);
}
