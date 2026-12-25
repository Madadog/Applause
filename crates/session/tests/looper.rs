//! **The looper in a whole session**: the button pressed, the sound heard, and
//! what is in the document after. The device is driven by hand, so the test is
//! the soundcard and the musician both.

use applause_session_shared as _;

use std::time::{Duration, Instant};

use applause_engine::Config;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::looper::{LaunchOn, Loop, LoopCommand, LooperPrefs, Material};
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::RoutingCommand;
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, PrefsCommand};
use applause_plugin::BuiltinId;
use applause_session::{DeckState, LoopAsk, Player, RawMidi, Session, Tweak};
use applause_time::MusicalTime;

const VOX: TrackId = TrackId(1);
const KEYS: TrackId = TrackId(2);
const BLOCK: usize = 256;

struct Rig {
    s: Session,
    player: Player,
    input: rtrb::Producer<f32>,
    /// Samples played.
    at: usize,
    rate: f32,
}

fn config(rate: f32) -> Config {
    Config {
        sample_rate: rate,
        max_in_channels: 2,
        ..Config::default()
    }
}

/// An audio track and a synth, at rest and with a flat pan law: what is
/// recorded on the first is what is heard of it.
fn studio() -> Session {
    let mut s = Session::new(config(48_000.0));
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: VOX,
            kind: TrackKind::Audio,
            name: "vox".into(),
        }),
        TrackCommand::Add {
            id: KEYS,
            kind: TrackKind::Midi,
            name: "keys".into(),
        }
        .into(),
        PluginCommand::Insert {
            track: KEYS,
            slot: PluginSlot::Instrument,
            id: ProcessorId(1),
            plugin: PluginRef::Builtin(BuiltinId::PolySynth),
        }
        .into(),
        RoutingCommand::SetPanLaw {
            law: applause_engine::PanLaw::ZeroDb,
        }
        .into(),
    ]);
    s.set_inputs(vec![0]);
    s
}

impl Rig {
    fn new() -> Self {
        Self::of(studio())
    }

    fn of(mut s: Session) -> Self {
        let rate = 48_000.0;
        let (player, input) = s.open_device_by_hand(config(rate));
        let mut rig = Self {
            s,
            player,
            input,
            at: 0,
            rate,
        };
        rig.quiet(BLOCK * 40);
        rig.at = 0;
        rig
    }

    /// Play `frames` with `f` at the microphone; what was heard on the left.
    fn run(&mut self, frames: usize, f: impl Fn(usize) -> f32) -> Vec<f32> {
        let mut heard = Vec::new();
        let mut left = frames;
        while left > 0 {
            let n = left.min(BLOCK);
            for j in 0..n {
                let s = f(self.at + j);
                let _ = self.input.push(s).and(self.input.push(s));
            }
            let mut out = vec![0.0; n * 2];
            self.player.play(&mut out, 2, self.rate);
            heard.extend(out.iter().step_by(2));
            self.at += n;
            left -= n;
            self.s.poll();
        }
        heard
    }

    fn quiet(&mut self, frames: usize) -> Vec<f32> {
        self.run(frames, |_| 0.0)
    }

    fn press(&mut self, track: TrackId, slot: usize) {
        self.s
            .looper(LoopAsk::Press { track, slot })
            .expect("it can");
    }

    fn tweak(&mut self, how: Tweak) {
        let (track, slot) = (VOX, 0);
        self.s
            .looper(LoopAsk::Tweak { track, slot, how })
            .expect("it can");
    }

    fn state(&self, track: TrackId) -> DeckState {
        self.s.loop_now(track).state
    }

    fn held(&self, track: TrackId) -> Vec<Loop> {
        self.s.document().track(track).unwrap().loops.clone()
    }

    fn prefs(&mut self, looper: LooperPrefs) {
        self.s.prefer(PrefsCommand::SetLooper { looper });
    }

    /// Make it a song with a tempo, so that a loop does not set it.
    fn at_120(&mut self) {
        self.prefs(LooperPrefs {
            bars: 1,
            ..LooperPrefs::default()
        });
    }

    fn key(&mut self, pitch: u8, down: bool) {
        let data = [0x90, pitch, if down { 100 } else { 0 }];
        self.s.write_midi(RawMidi {
            frame: 0,
            data,
            len: 3,
        });
    }
}

fn hits(out: &[f32]) -> Vec<usize> {
    (0..out.len()).filter(|&i| out[i].abs() > 0.1).collect()
}

fn click(at: usize) -> impl Fn(usize) -> f32 {
    move |i| if i == at { 0.5 } else { 0.0 }
}

#[test]
fn one_button_records_plays_overdubs_and_plays() {
    let mut rig = Rig::new();
    rig.at_120();
    rig.prefs(LooperPrefs::default());
    rig.s.prefer(PrefsCommand::SetMetronome { on: true });
    rig.press(VOX, 0);
    rig.run(90_000, click(10_000));
    assert_eq!(rig.state(VOX), DeckState::Recording);
    assert_eq!(rig.s.loop_now(VOX).slot, Some(0));
    assert!(rig.held(VOX).is_empty(), "it is not a loop until it closes");
    rig.press(VOX, 0);
    rig.s.prefer(PrefsCommand::SetMetronome { on: false });
    rig.quiet(96_000 - 90_000 + 48_000);
    assert_eq!(rig.state(VOX), DeckState::Playing);
    let held = rig.held(VOX);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].len, MusicalTime::BEAT * 4);
    let Material::Audio { bpm, .. } = held[0].layers[0].material else {
        panic!("{held:?}")
    };
    assert!((bpm - 120.0).abs() < 1e-9);

    // Over the top, from half way round to half way round again.
    rig.press(VOX, 0);
    rig.run(96_000, click(96_000 + 60_000));
    assert_eq!(rig.state(VOX), DeckState::Dubbing);
    rig.press(VOX, 0);
    rig.quiet(48_000);
    assert_eq!(rig.state(VOX), DeckState::Playing);
    assert_eq!(rig.held(VOX)[0].layers.len(), 2);
    let out = rig.quiet(96_000);
    assert_eq!(rig.at, 384_000);
    assert_eq!(hits(&out), [10_000, 60_000], "both, where they were played");
}

#[test]
fn the_first_loop_of_an_empty_song_says_how_fast_it_is_in_one_step() {
    let mut rig = Rig::new();
    assert!(rig.s.sets_the_tempo());
    rig.press(VOX, 0);
    // Two bars at 100.
    rig.run(230_400, click(1000));
    rig.press(VOX, 0);
    rig.quiet(40_000);
    let bpm = |rig: &Rig| rig.s.document().tempo.bpm_at_tick(MusicalTime::ZERO);
    let off = (bpm(&rig) - 100.0).abs();
    assert!(off < 0.2, "{}", bpm(&rig));
    assert_eq!(rig.held(VOX)[0].len, MusicalTime::BEAT * 8);
    let news = rig.s.loop_news().expect("it says so");
    assert!(news.contains("100") && news.contains("2 bars"), "{news}");
    assert_eq!(rig.s.loop_news(), None, "once");
    assert!(!rig.s.sets_the_tempo());

    // One step, for one thing that was done.
    rig.s.undo();
    assert_eq!(bpm(&rig), 120.0);
    assert!(rig.held(VOX).is_empty());
    rig.quiet(9600);
    assert_eq!(rig.state(VOX), DeckState::Idle, "there is nothing to play");
    rig.s.redo();
    assert_eq!(rig.held(VOX).len(), 1);
}

#[test]
fn keys_become_notes_and_the_instrument_goes_on_playing_them() {
    let mut rig = Rig::new();
    rig.prefs(LooperPrefs {
        bars: 1,
        quantize: Some(MusicalTime::note(16)),
        ..LooperPrefs::default()
    });
    rig.press(KEYS, 2);
    rig.quiet(24_000 + 900);
    rig.key(60, true);
    rig.quiet(12_000);
    rig.key(60, false);
    let first = rig.quiet(96_000 * 2 - 36_900);
    assert!(hits(&first[96_000 - 36_900 + 24_000..][..4000]).len() > 100);
    let held = rig.held(KEYS);
    assert_eq!((held[0].slot, held[0].len), (2, MusicalTime::BEAT * 4));
    let notes = held[0].layers[0].notes();
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].pitch, notes[0].start), (60, MusicalTime::BEAT));
    let long = notes[0].len.beats();
    assert!((long - 0.5).abs() < 0.02, "{long}");
}

#[test]
fn a_layer_is_taken_back_and_put_back() {
    let mut rig = Rig::new();
    rig.at_120();
    rig.press(VOX, 0);
    rig.run(192_000, click(10_000));
    rig.press(VOX, 0);
    rig.run(96_000, click(192_000 + 50_000));
    rig.press(VOX, 0);
    rig.quiet(96_000);
    let lap = |rig: &mut Rig| hits(&rig.quiet(96_000));
    assert_eq!(lap(&mut rig), [10_000, 50_000]);
    rig.tweak(Tweak::StepBack);
    assert_eq!(lap(&mut rig), [10_000]);
    rig.tweak(Tweak::StepForward);
    assert_eq!(lap(&mut rig), [10_000, 50_000]);
    // Of one being made, it is that one.
    rig.press(VOX, 0);
    rig.run(48_000, |_| 0.3);
    rig.tweak(Tweak::StepBack);
    rig.quiet(48_000);
    assert_eq!(lap(&mut rig), [10_000, 50_000]);
    assert_eq!(rig.held(VOX)[0].layers.len(), 2);
}

#[test]
fn half_speed_is_twice_as_long_and_backwards_is_backwards() {
    let mut rig = Rig::new();
    rig.at_120();
    rig.press(VOX, 0);
    rig.run(192_000, |i| {
        if (10_000..10_010).contains(&i) {
            0.5
        } else {
            0.0
        }
    });
    rig.tweak(Tweak::HalfSpeed);
    assert_eq!(rig.held(VOX)[0].len, MusicalTime::BEAT * 8);
    let out = rig.quiet(192_000);
    let found = hits(&out);
    assert!(found[0].abs_diff(20_000) < 2, "{found:?}");
    assert!((19..23).contains(&found.len()), "twice as long: {found:?}");
    rig.tweak(Tweak::DoubleSpeed);
    rig.tweak(Tweak::Reverse);
    let out = rig.quiet(96_000);
    assert_eq!(hits(&out)[0], 96_000 - 10_010);
    rig.tweak(Tweak::Reverse);
    rig.tweak(Tweak::HalfLength);
    let out = rig.quiet(96_000);
    let found = hits(&out);
    assert_eq!((found[0], found[10]), (10_000, 58_000));
}

#[test]
fn a_loop_is_stretched_to_another_tempo_and_stays_in_tune() {
    let mut rig = Rig::new();
    rig.at_120();
    rig.press(VOX, 0);
    let sine = |i: usize| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5;
    rig.run(192_000, sine);
    rig.s.edit(TempoCommand::Set { bpm: 100.0 });
    let until = Instant::now() + Duration::from_secs(20);
    while rig.s.loops_stretching() {
        assert!(Instant::now() < until, "it never finished");
        std::thread::sleep(Duration::from_millis(2));
        rig.quiet(BLOCK);
    }
    rig.quiet(9600);
    let out = rig.quiet(48_000);
    let up = out.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    // Played slower it would be 367.
    assert!((430..450).contains(&up), "{up} Hz");
}

#[test]
fn a_scene_starts_a_row_together_and_stops_the_rest() {
    let mut rig = Rig::new();
    rig.at_120();
    rig.press(VOX, 0);
    rig.run(100_000, click(1000));
    rig.press(VOX, 1);
    rig.press(KEYS, 0);
    rig.quiet(96_000 * 3);
    assert_eq!(rig.s.loop_now(VOX).slot, Some(1));
    rig.s.looper(LoopAsk::Scene(0)).unwrap();
    rig.quiet(96_000);
    assert_eq!(rig.s.loop_now(VOX).slot, Some(0));
    assert_eq!(rig.s.loop_now(KEYS).slot, Some(0));
    rig.s.looper(LoopAsk::Scene(1)).unwrap();
    rig.quiet(96_000);
    assert_eq!(rig.s.loop_now(VOX).slot, Some(1));
    assert_eq!(rig.state(KEYS), DeckState::Idle);
    assert!(rig.s.looper(LoopAsk::Scene(9)).is_err());
    rig.s.looper(LoopAsk::Stop(None)).unwrap();
    rig.quiet(96_000);
    assert!(!rig.s.loops_running());
}

// --- being awkward ---------------------------------------------------------

#[test]
fn undoing_the_loop_under_an_overdub_keeps_the_overdub() {
    let mut rig = Rig::new();
    rig.at_120();
    rig.press(VOX, 0);
    rig.run(192_000, click(10_000));
    rig.press(VOX, 0);
    rig.run(48_000, click(192_000 + 20_000));
    rig.s.undo();
    rig.quiet(96_000);
    let held = rig.held(VOX);
    assert_eq!(held.len(), 1, "what was played is there");
    assert_eq!(held[0].layers.len(), 1);
}

#[test]
fn deleting_the_track_stops_its_loop_and_undo_brings_it_back() {
    let mut rig = Rig::new();
    rig.at_120();
    rig.press(VOX, 0);
    rig.run(192_000, click(10_000));
    rig.press(VOX, 0);
    rig.quiet(1000);
    rig.s.edit(TrackCommand::Remove { id: VOX });
    let out = rig.quiet(96_000);
    assert!(hits(&out).is_empty());
    assert!(!rig.s.loops_running());
    rig.s.undo();
    assert_eq!(rig.held(VOX).len(), 1);
    let (track, slot) = (VOX, 0);
    rig.s.looper(LoopAsk::Launch { track, slot }).unwrap();
    assert!(hits(&rig.quiet(96_000))[0] < 10_300);
}

#[test]
fn saving_while_recording_saves_what_there_is_and_the_recording_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.applause");
    let mut rig = Rig::new();
    rig.at_120();
    rig.press(VOX, 0);
    rig.run(192_000, click(10_000));
    rig.press(VOX, 0);
    rig.run(48_000, click(192_000 + 20_000));
    let report = rig.s.save(&path).unwrap();
    assert!(report.is_complete(), "{report:?}");
    rig.quiet(48_000);
    rig.press(VOX, 0);
    rig.quiet(96_000);
    assert_eq!(hits(&rig.quiet(96_000)), [10_000, 20_000]);
    assert!(rig.s.save(&path).unwrap().is_complete());

    let mut again = Session::new(config(48_000.0));
    again.open(&path, &dir.path().join("open")).unwrap();
    let mut rig = Rig::of(again);
    assert_eq!(rig.held(VOX)[0].layers.len(), 2);
    assert!(rig.s.missing_audio().is_empty());
    let (track, slot) = (VOX, 0);
    rig.s.looper(LoopAsk::Launch { track, slot }).unwrap();
    assert_eq!(hits(&rig.quiet(96_000)), [10_000, 20_000]);
}

#[test]
fn a_device_at_another_rate_loses_nothing() {
    let mut rig = Rig::new();
    rig.at_120();
    rig.press(VOX, 0);
    rig.run(192_000, click(12_000));
    rig.prefs(LooperPrefs::default());
    rig.press(KEYS, 0);
    rig.key(60, true);
    rig.quiet(60_000);
    // The soundcard goes while the keys are still held.
    let (player, input) = rig.s.open_device_by_hand(config(96_000.0));
    (rig.player, rig.input, rig.rate) = (player, input, 96_000.0);
    let keys = rig.held(KEYS);
    assert_eq!(keys.len(), 1, "closed at its last whole beat");
    assert_eq!(keys[0].len, MusicalTime::BEAT * 2);
    assert_eq!(keys[0].layers[0].notes().len(), 1);
    // And what was going goes on, at its own pace.
    rig.quiet(BLOCK);
    assert!(rig.s.loops_running());
    rig.s.looper(LoopAsk::Stop(Some(KEYS))).unwrap();
    rig.quiet(192_000 * 2);
    let found = hits(&rig.quiet(192_000 * 2));
    let near = |at: usize| found.iter().any(|i| i.abs_diff(at) < 4);
    assert!(near(found[0] + 192_000), "{found:?}");
}

#[test]
fn another_project_takes_the_sound_and_this_one_keeps_what_was_played() {
    let mut rig = Rig::new();
    rig.at_120();
    rig.press(VOX, 0);
    rig.run(80_000, click(12_000));
    let mut other = rig.s.beside();
    rig.s.hand_over(&mut other);
    assert!(!rig.s.loops_running());
    let held = rig.held(VOX);
    assert_eq!(held.len(), 1);
    assert_eq!(
        held[0].len,
        MusicalTime::BEAT * 3,
        "80,000 samples are 3.3 beats"
    );
    other.hand_over(&mut rig.s);
    assert!(
        hits(&rig.quiet(96_000)).is_empty(),
        "nothing starts by itself"
    );
    let (track, slot) = (VOX, 0);
    rig.s.looper(LoopAsk::Launch { track, slot }).unwrap();
    assert_eq!(hits(&rig.quiet(72_000)), [12_000]);
}

#[test]
fn what_cannot_be_done_says_why() {
    let mut rig = Rig::new();
    rig.s.edit(TrackCommand::Add {
        id: TrackId(3),
        kind: TrackKind::Bus,
        name: "verb".into(),
    });
    let press = |rig: &mut Rig, track| rig.s.looper(LoopAsk::Press { track, slot: 0 });
    let why = press(&mut rig, TrackId(3)).unwrap_err();
    assert!(why.contains("bus"), "{why}");
    rig.s.set_inputs(vec![7]);
    let why = press(&mut rig, VOX).unwrap_err();
    assert!(why.contains("Audio Settings"), "{why}");
    rig.s.set_inputs(Vec::new());
    assert!(press(&mut rig, VOX).is_err());
    assert!(press(&mut rig, TrackId(99)).is_err());
    assert!(rig.s.looper(LoopAsk::Overdub(KEYS)).is_err());
    rig.quiet(1000);
    assert!(!rig.s.loops_running());
}

#[test]
fn a_new_project_has_none_of_the_old_ones_loops() {
    let mut rig = Rig::new();
    rig.at_120();
    rig.press(VOX, 0);
    rig.run(100_000, click(10_000));
    rig.press(VOX, 0);
    rig.s.new_project();
    assert!(hits(&rig.quiet(192_000)).is_empty());
    assert!(!rig.s.loops_running());
    assert!(rig.s.document().tracks.is_empty());
}

/// The loop's own level, and that a launch can be at once.
#[test]
fn a_loops_level_is_its_own() {
    let mut rig = Rig::new();
    rig.prefs(LooperPrefs {
        bars: 1,
        launch: LaunchOn::Now,
        ..LooperPrefs::default()
    });
    rig.press(VOX, 0);
    rig.run(192_000, click(10_000));
    let id = rig.held(VOX)[0].id;
    rig.s.edit(LoopCommand::SetGain {
        track: VOX,
        id,
        db: -6.0206,
    });
    let out = rig.quiet(96_000);
    assert!((out[10_000] - 0.25).abs() < 1e-3, "{}", out[10_000]);
    rig.quiet(5000);
    let (track, slot) = (VOX, 0);
    rig.s.looper(LoopAsk::Launch { track, slot }).unwrap();
    let out = rig.quiet(20_000);
    assert!((hits(&out)[0]).abs_diff(10_000) < BLOCK, "{:?}", hits(&out));
}

/// A foot switch is pressed and let go of between two frames of a screen, and
/// a pad that presses something does not play the instrument as well.
#[test]
fn a_button_is_counted_and_not_played() {
    use applause_session::Trigger::{Cc, Note};
    let mut rig = Rig::new();
    rig.s.edit(TrackCommand::SetArm {
        id: KEYS,
        arm: true,
    });
    rig.s.presses();
    rig.s.set_buttons(&[Note(36), Cc(64)]);
    let switch = |rig: &mut Rig, value: u8| {
        let (frame, len, data) = (0, 3, [0xb0, 64, value]);
        rig.s.write_midi(RawMidi { frame, data, len });
    };
    for _ in 0..2 {
        switch(&mut rig, 127);
        switch(&mut rig, 0);
    }
    rig.key(36, true);
    let out = rig.quiet(4096);
    assert!(hits(&out).is_empty(), "it is not played");
    assert!(rig.s.button_pressed());
    assert_eq!(rig.s.presses(), [Note(36), Cc(64), Cc(64)]);
    assert!(!rig.s.button_pressed());
    assert!(rig.s.presses().is_empty());
    rig.key(36, false);

    // One that is made a button while it is held still ends.
    rig.key(60, true);
    assert!(hits(&rig.quiet(9600)).len() > 10, "this one is played");
    rig.s.set_buttons(&[Note(60)]);
    rig.key(60, false);
    rig.quiet(96_000);
    assert!(hits(&rig.quiet(4096)).is_empty());
}

#[test]
fn a_recording_can_be_seen_while_it_is_made() {
    let mut rig = Rig::new();
    rig.at_120();
    assert!(rig.s.loop_take(VOX).is_none() && !rig.s.loops_recording());
    rig.press(VOX, 0);
    rig.press(KEYS, 1);
    rig.run(24_064, |i| if i > 12_000 { 0.5 } else { 0.0 });
    rig.key(60, true);
    rig.quiet(24_064);
    let take = rig.s.loop_take(VOX).expect("it is being made");
    assert!(!take.dub && rig.s.loops_recording());
    let at = |beat: f64| take.peaks[(beat / take.step) as usize];
    assert_eq!((at(0.2), at(0.8), at(1.5)), (0.0, 0.5, 0.0));
    let keys = rig.s.loop_take(KEYS).expect("so is this");
    assert_eq!((keys.slot, keys.notes.len(), keys.notes[0].2), (1, 1, 60));
    let (on, long) = (keys.notes[0].0, keys.notes[0].1);
    assert!((on - 1.0).abs() < 0.02 && (long - 1.0).abs() < 0.05);
    rig.key(60, false);
    // And on top, where in the lap it was.
    rig.quiet(96_000);
    rig.press(VOX, 0);
    let from = rig.at % 96_000;
    rig.run(24_064, |_| 0.25);
    let take = rig.s.loop_take(VOX).expect("on top of it");
    let peak = |frame: usize| take.peaks[frame / 512];
    assert!(take.dub);
    assert_eq!(peak(from + 12_000), 0.25);
    assert_eq!(peak((from + 60_000) % 96_000), 0.0);
}

#[test]
fn notes_played_on_top_can_be_seen_too() {
    let mut rig = Rig::new();
    rig.at_120();
    rig.press(KEYS, 0);
    rig.quiet(95_000);
    rig.press(KEYS, 0);
    rig.quiet(96_000);
    rig.press(KEYS, 0);
    rig.quiet(3_000);
    rig.key(60, true);
    rig.quiet(24_000);
    rig.key(60, false);
    rig.quiet(256);
    let take = rig.s.loop_take(KEYS).expect("on top of it");
    assert!(take.dub);
    assert_eq!(take.notes.len(), 1);
    // In the lap, however many have gone by.
    let (on, long, _) = take.notes[0];
    assert!((0.0..0.4).contains(&on) && (long - 1.0).abs() < 0.05);
}

#[test]
fn when_the_soundcard_goes_what_was_being_recorded_is_kept() {
    let mut rig = Rig::new();
    rig.at_120();
    rig.press(VOX, 0);
    rig.run(95_900, click(1_000));
    rig.press(VOX, 0);
    rig.quiet(96_000);
    assert_eq!(rig.held(VOX).len(), 1);
    // In the middle of a layer, and of a first time round.
    rig.press(VOX, 0);
    rig.press(KEYS, 2);
    rig.run(30_000, |_| 0.2);
    rig.s.close_device();
    for _ in 0..4 {
        rig.s.poll();
    }
    assert_eq!(rig.state(VOX), DeckState::Idle);
    assert!(!rig.s.loops_running() && !rig.s.loops_recording());
    let kept = rig.held(VOX);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].layers.len(), 2, "and the layer so far with it");
    // And it plays on the next one.
    let (player, input) = rig.s.open_device_by_hand(config(48_000.0));
    (rig.player, rig.input) = (player, input);
    rig.quiet(256 * 40);
    rig.press(VOX, 0);
    let heard = rig.quiet(96_000);
    assert!(!hits(&heard).is_empty());
}
