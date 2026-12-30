//! **Between the looper and the timeline**, both ways: what is written down
//! sounds like what was heard, and what is picked up sounds like the clip.

use applause_session_shared as _;

use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, NoteId};
use applause_model::looper::{LooperPrefs, Material};
use applause_model::note::NoteCommand;
use applause_model::tempo::TempoCommand;
use applause_model::{Command, PrefsCommand, TransientCommand};
use applause_session::{LoopAsk, Phrase, PhraseNote, RawMidi, Tweak};

mod loop_rig;
use loop_rig::*;

#[test]
fn what_was_performed_is_what_the_song_plays_afterwards() {
    let mut rig = Rig::new();
    rig.press(VOX, 0);
    rig.run(BAR * 2, hum);
    rig.s.looper(LoopAsk::Stop(None)).unwrap();
    rig.quiet(BAR);
    // From a standstill: in at bar 2, out at 5, back at 6, and a second of
    // silence in it.
    rig.rewind();
    rig.play();
    let mut live = rig.quiet(BAR / 2);
    rig.launch(VOX, 0);
    live.extend(rig.quiet(BAR * 3));
    rig.ask(LoopAsk::Stop(Some(VOX)));
    live.extend(rig.quiet(BAR));
    rig.launch(VOX, 0);
    live.extend(rig.quiet(BAR));
    rig.ask(LoopAsk::Mute(VOX));
    live.extend(rig.quiet(48_128));
    rig.ask(LoopAsk::Mute(VOX));
    live.extend(rig.quiet(BAR));
    assert!(rig.s.performance_waiting());
    rig.ask(LoopAsk::Capture);
    assert!(!rig.s.performance_waiting());
    assert!(rig.s.loop_news().unwrap().contains("on 1 track"));
    let where_to = [(4.0, 4.0), (8.0, 4.0), (12.0, 4.0)];
    assert_eq!(rig.clips(VOX)[..3], where_to);
    let again = rig.played_back(live.len());
    // A loop that is stopped lets go over a few milliseconds, and a clip ends.
    let same = |a: usize, b: usize| apart(&live[a..b], &again[a..b], 1e-4);
    assert_eq!(same(0, BAR * 4), None);
    assert_eq!(same(BAR * 4 + 300, live.len() - BAR - 48_128), None);
    assert_eq!(same(live.len() - BAR + 300, live.len() - 16), None);

    // All of it is one step.
    rig.s.undo();
    assert!(rig.clips(VOX).is_empty());
    assert_eq!(rig.looped(VOX, 0).slot, 0, "and the loop is still there");
}

#[test]
fn a_loop_built_while_the_song_rolls_is_on_the_timeline_as_it_was_built() {
    let mut rig = Rig::new();
    rig.play();
    // The second bar over again, and then something on top of it.
    let click = |at: usize| move |i: usize| if i == at { 0.5 } else { 0.0 };
    rig.quiet(1024);
    rig.press(VOX, 0);
    rig.run(BAR * 2 - 1024, click(BAR + 10_000));
    rig.quiet(BAR / 2);
    rig.press(VOX, 0);
    rig.run(BAR, click(BAR * 2 + 70_000));
    rig.press(VOX, 0);
    rig.quiet(BAR / 2 + BAR);
    rig.ask(LoopAsk::Capture);
    assert_eq!(rig.looped(VOX, 0).layers.len(), 2);
    // While the song goes on, so do the loops.
    assert!(rig.s.loops_running());
    let out = rig.played_back(BAR * 5);
    assert_eq!(
        hits(&out),
        [
            BAR + 10_000,
            BAR * 2 + 10_000,
            BAR * 2 + 70_000,
            BAR * 3 + 10_000,
            BAR * 3 + 70_000,
            BAR * 4 + 10_000,
            BAR * 4 + 70_000
        ]
    );
}

#[test]
fn a_performance_of_notes_is_a_clip_of_notes() {
    let mut rig = Rig::new();
    rig.press(KEYS, 0);
    let key = |rig: &mut Rig, pitch: u8, down: bool| {
        let data = [0x90, pitch, if down { 100 } else { 0 }];
        let (frame, len) = (0, 3);
        rig.s.write_midi(RawMidi { frame, data, len });
    };
    rig.quiet(BLOCK * 100);
    key(&mut rig, 60, true);
    rig.quiet(BLOCK * 100);
    key(&mut rig, 60, false);
    rig.quiet(BAR * 2);
    rig.ask(LoopAsk::Stop(None));
    rig.quiet(BAR);
    rig.play();
    rig.launch(KEYS, 0);
    let live = rig.quiet(BAR * 3);
    rig.s.transport(TransientCommand::Stop);
    rig.quiet(BLOCK);
    rig.ask(LoopAsk::Capture);
    let t = rig.s.document().track(KEYS).unwrap();
    assert_eq!(t.clips.len(), 1, "one clip for all of it");
    assert_eq!(t.clips[0].notes.len(), 3);
    let loud = |out: &[f32]| hits(out).first().copied();
    let again = rig.played_back(BAR * 3);
    let (a, b) = (loud(&live).unwrap(), loud(&again).unwrap());
    assert!(a.abs_diff(b) <= 60, "{a} and {b}");
}

#[test]
fn loops_already_going_when_the_song_starts_are_in_it() {
    let mut rig = Rig::new();
    rig.press(VOX, 0);
    rig.run(BAR * 2 + 30_000, hum);
    rig.play();
    let live = rig.quiet(BAR * 2);
    rig.s.transport(TransientCommand::Stop);
    rig.quiet(BLOCK);
    rig.ask(LoopAsk::Capture);
    let again = rig.played_back(60_000);
    // The song waited for the loop's next bar, so that they are in step.
    assert_eq!(apart(&live[66_000..], &again, 1e-4), None);
}

#[test]
fn playing_the_song_with_no_loops_does_not_lose_the_performance() {
    let mut rig = Rig::new();
    rig.press(VOX, 0);
    rig.run(BAR * 2, hum);
    rig.rewind();
    rig.play();
    rig.quiet(BAR * 2);
    rig.s.transport(TransientCommand::Stop);
    rig.ask(LoopAsk::Stop(None));
    rig.quiet(BAR);
    rig.rewind();
    rig.play();
    rig.quiet(BAR);
    rig.rewind();
    assert!(rig.s.performance_waiting());
    rig.ask(LoopAsk::Capture);
    assert_eq!(rig.clips(VOX)[0], (0.0, 4.0));
    assert!(rig.s.looper(LoopAsk::Capture).is_err(), "it has been");
}

#[test]
fn a_fade_is_captured_as_it_died_away() {
    let mut rig = Rig::new();
    rig.press(VOX, 0);
    rig.run(BAR * 2, hum);
    rig.rewind();
    rig.play();
    let mut live = rig.quiet(BAR);
    rig.ask(LoopAsk::Fade(Some(VOX)));
    live.extend(rig.quiet(BAR * 3));
    rig.s.transport(TransientCommand::Stop);
    rig.quiet(BLOCK);
    rig.ask(LoopAsk::Capture);
    let again = rig.played_back(live.len());
    assert!(hits(&live[BAR..]).len() > 1000, "it was there to be heard");
    assert_eq!(apart(&live[400..], &again[400..], 2e-3), None);
}

#[test]
fn laps_are_put_where_they_are_asked_for() {
    let mut rig = Rig::new();
    rig.press(VOX, 0);
    rig.run(BAR * 2, hum);
    rig.ask(LoopAsk::Put {
        track: VOX,
        slot: 0,
        layer: None,
        onto: None,
        at: beats(8.0),
        laps: 3,
    });
    assert_eq!(rig.clips(VOX), [(8.0, 4.0), (12.0, 4.0), (16.0, 4.0)]);
    let t = rig.s.document().track(VOX).unwrap();
    let Material::Audio { ref source, .. } = rig.looped(VOX, 0).layers[0].material else {
        panic!("audio")
    };
    assert!(t.audio_clips.iter().all(|c| c.source == *source), "no copy");
    let out = rig.played_back(BAR * 4);
    let whole = |i: usize| hum(i + BAR);
    // (It was begun on the very beat, so from nothing over a millisecond.)
    let off = (100..BAR).find(|&i| (out[BAR * 2 + i] - whole(i)).abs() > 0.02);
    assert_eq!(off, None);
    let why = rig.s.looper(LoopAsk::Put {
        track: VOX,
        slot: 0,
        layer: None,
        onto: Some(KEYS),
        at: beats(0.0),
        laps: 1,
    });
    assert!(why.unwrap_err().contains("keys plays notes"));
}

#[test]
fn what_is_playing_goes_down_at_the_playhead_the_short_ones_repeated() {
    let mut rig = Rig::new();
    rig.press(VOX, 0);
    rig.run(BAR * 2, hum);
    rig.s.prefer(PrefsCommand::SetLooper {
        looper: LooperPrefs {
            bars: 2,
            ..LooperPrefs::default()
        },
    });
    rig.press(KEYS, 0);
    rig.quiet(BAR * 4);
    rig.s
        .transport(TransientCommand::Locate { at: beats(16.0) });
    rig.quiet(BLOCK);
    rig.ask(LoopAsk::PutPlaying);
    assert_eq!(rig.clips(VOX), [(16.0, 4.0), (20.0, 4.0)]);
    assert_eq!(rig.clips(KEYS), [(16.0, 8.0)]);
}

// --- the other way ---------------------------------------------------------

/// Three bars on the audio track from bar 3, all hum.
fn with_a_clip(rig: &mut Rig) {
    rig.press(VOX, 0);
    rig.run(BAR * 2, hum);
    rig.ask(LoopAsk::Put {
        track: VOX,
        slot: 0,
        layer: None,
        onto: None,
        at: beats(8.0),
        laps: 1,
    });
    rig.ask(LoopAsk::Stop(None));
    rig.ask(LoopAsk::Tweak {
        track: VOX,
        slot: 0,
        how: Tweak::Clear,
    });
    rig.quiet(BAR);
}

#[test]
fn a_clip_sent_to_the_looper_and_put_back_is_the_same_clip() {
    let mut rig = Rig::new();
    with_a_clip(&mut rig);
    let clip = rig.s.document().track(VOX).unwrap().audio_clips[0].clone();
    let clips = vec![(VOX, clip.id)];
    rig.ask(LoopAsk::Send { clips, to: None });
    let item = rig.looped(VOX, 0);
    assert_eq!(item.len, beats(4.0));
    rig.ask(LoopAsk::Put {
        track: VOX,
        slot: 0,
        layer: None,
        onto: None,
        at: beats(20.0),
        laps: 1,
    });
    let back = rig.s.document().track(VOX).unwrap().audio_clips[1].clone();
    assert_eq!(
        (back.source, back.offset_samples, back.len, back.gain_db),
        (clip.source, clip.offset_samples, clip.len, clip.gain_db)
    );
}

#[test]
fn clips_that_were_cut_faded_and_stretched_are_looped_as_they_sound() {
    let mut rig = Rig::new();
    with_a_clip(&mut rig);
    let (track, clip) = (VOX, rig.s.document().track(VOX).unwrap().audio_clips[0].id);
    rig.s.edit(ClipCommand::SetAudioMix {
        track,
        clip,
        gain_db: -6.0,
        fade_in: beats(1.0),
        fade_out: beats(1.0),
    });
    let before = rig.played_back(BAR * 4);
    rig.ask(LoopAsk::Send {
        clips: vec![(VOX, clip)],
        to: Some((VOX, 3)),
    });
    assert_eq!(rig.s.document().track(VOX).unwrap().audio_clips.len(), 1);
    rig.launch(VOX, 3);
    rig.quiet(BLOCK);
    let now = rig.s.loop_now(VOX);
    let at = (now.beat * 24_000.0).round() as usize;
    let out = rig.quiet(BAR * 2);
    let lap = &before[BAR * 2 + at..BAR * 3];
    let far = apart(lap, &out[..lap.len()], 1e-3);
    assert_eq!(far, None, "from {at}");
}

#[test]
fn several_tracks_make_a_row_that_starts_together() {
    let mut rig = Rig::new();
    with_a_clip(&mut rig);
    rig.s.edit_all([
        Command::from(ClipCommand::AddMidi {
            track: KEYS,
            clip: ClipId(900),
            start: beats(8.0),
            len: beats(4.0),
        }),
        NoteCommand::Add {
            track: KEYS,
            clip: ClipId(900),
            note: NoteId(901),
            pitch: 64,
            start: beats(1.0),
            len: beats(0.5),
            velocity: 0.8,
        }
        .into(),
    ]);
    // Something already in the first row, on one of them.
    rig.ask(LoopAsk::SendPhrase {
        track: KEYS,
        slot: 0,
        phrase: Phrase::new(vec![PhraseNote {
            pitch: 40,
            velocity: 0.5,
            start: beats(0.0),
            len: beats(1.0),
            channel: 0,
        }]),
        name: Some("Bass".into()),
    });
    assert_eq!(rig.looped(KEYS, 0).label(), "Bass");
    rig.ask(LoopAsk::SendRange {
        tracks: vec![VOX, KEYS],
        from: beats(8.0),
        until: beats(12.0),
    });
    assert!(rig.s.loop_news().unwrap().contains("scene 2"));
    let notes = rig.looped(KEYS, 1).layers[0].notes();
    assert_eq!((notes[0].pitch, notes[0].start), (64, beats(1.0)));
    rig.ask(LoopAsk::Scene(1));
    rig.quiet(BAR);
    assert_eq!(rig.s.loop_now(VOX).slot, Some(1));
    assert_eq!(rig.s.loop_now(KEYS).slot, Some(1));
    let empty = rig.s.looper(LoopAsk::SendRange {
        tracks: vec![VOX, KEYS],
        from: beats(80.0),
        until: beats(84.0),
    });
    assert!(empty.is_err());
}

#[test]
fn a_file_is_taken_for_whole_bars_at_its_own_tempo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("break.wav");
    // Two bars at 100.
    wav(&path, (0..230_400).map(hum).collect());
    let mut rig = Rig::new();
    let (track, slot) = (VOX, 0);
    rig.ask(LoopAsk::SendFile { track, slot, path });
    let item = rig.looped(VOX, 0);
    assert_eq!((item.len, item.label()), (beats(8.0), "break".into()));
    let Material::Audio {
        bpm, ref source, ..
    } = item.layers[0].material
    else {
        panic!("audio")
    };
    assert!((bpm - 100.0).abs() < 1e-6);
    assert!(matches!(source, AudioSource::File(_)));
}

#[test]
fn a_captured_loop_follows_the_tempo_it_was_played_at() {
    let mut rig = Rig::new();
    rig.press(VOX, 0);
    rig.run(BAR * 2, hum);
    rig.ask(LoopAsk::Stop(None));
    rig.quiet(BAR);
    rig.s.edit(TempoCommand::SetSegment {
        at: beats(4.0),
        bpm: 97.0,
    });
    while rig.s.loops_stretching() {
        std::thread::sleep(std::time::Duration::from_millis(2));
        rig.quiet(BLOCK);
    }
    rig.rewind();
    rig.play();
    rig.launch(VOX, 0);
    let live = rig.quiet(BAR * 5);
    rig.s.transport(TransientCommand::Stop);
    rig.quiet(BLOCK);
    rig.ask(LoopAsk::Capture);
    let again = rig.played_back(BAR * 5);
    // The beats are in the same places.
    let strokes = |out: &[f32]| -> Vec<usize> {
        let (mut all, mut last) = (Vec::new(), 0);
        for i in (0..out.len()).filter(|&i| out[i].abs() > 0.15) {
            if all.is_empty() || i - last > 6000 {
                all.push(i);
            }
            last = i;
        }
        all
    };
    let (a, b) = (strokes(&live), strokes(&again));
    assert!(a.len() > 12, "{a:?}");
    assert_eq!(a.len(), b.len(), "{a:?} {b:?}");
    assert!(a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) < 100));
}
