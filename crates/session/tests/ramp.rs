//! **A tempo that goes gradually**, as it is heard: the click, the notes and
//! the lanes are where the formula has them, and a file takes it out and back.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, IdAlloc, ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::prefs::PrefsCommand;
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, Document, TransientCommand};
use applause_session::{midi_file, Session};
use applause_time::MusicalTime;

const BAR: MusicalTime = MusicalTime(4 * applause_time::PPQN);
const BLOCK: usize = 64;
const RATE: u32 = 48_000;

/// 100 bpm, from bar 3 on to `to` over `bars` bars, and there from then on.
fn ramped(to: f64, bars: i64) -> Session {
    let mut session = Session::new(Config {
        sample_rate: RATE as f32,
        ..Config::default()
    });
    let (start, end) = (BAR * 2, BAR * (2 + bars));
    session.edit_all([
        Command::from(TempoCommand::Set { bpm: 100.0 }),
        TempoCommand::SetSegment {
            at: start,
            bpm: 100.0,
        }
        .into(),
        TempoCommand::SetSegment { at: end, bpm: to }.into(),
        TempoCommand::SetRamp {
            at: start,
            on: true,
        }
        .into(),
    ]);
    session
}

/// The seconds beat `beat` of that song comes at, by the formula.
fn formula(to: f64, bars: i64, beat: f64) -> f64 {
    let long = bars as f64 * 4.0;
    let k = (to - 100.0) / long;
    let into = (beat - 8.0).clamp(0.0, long);
    let ramp = 60.0 / k * ((100.0 + k * into) / 100.0).ln();
    beat.min(8.0) * 0.6 + ramp + (beat - 8.0 - long).max(0.0) * 60.0 / to
}

/// What is heard of so many blocks, on the left.
fn play(session: &mut Session, blocks: usize) -> Vec<f32> {
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    let mut out = Vec::with_capacity(blocks * BLOCK);
    for _ in 0..blocks {
        session.render(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

/// Where each sound begins in `x`, which is silent in between. A click opens on
/// nothing, so it begins a sample before it is heard.
fn clicks(x: &[f32]) -> Vec<usize> {
    let heard = (1..x.len()).filter(|&i| x[i] != 0.0 && x[i - 1] == 0.0);
    heard.map(|i| i - 1).collect()
}

#[test]
fn a_click_through_a_ramp_is_on_the_sample_the_formula_has() {
    for (to, bars) in [(180.0, 8), (60.0, 4), (101.0, 6)] {
        let mut session = ramped(to, bars);
        session.prefer(PrefsCommand::SetMetronome { on: true });
        session.transport(TransientCommand::Play);
        let beats = (bars + 4) * 4;
        let blocks = formula(to, bars, beats as f64) * f64::from(RATE) / BLOCK as f64;
        let heard = clicks(&play(&mut session, blocks as usize));
        assert_eq!(heard.len() as i64, beats, "to {to} over {bars} bars");
        for (beat, at) in heard.into_iter().enumerate() {
            let want = formula(to, bars, beat as f64) * f64::from(RATE);
            // Where the tempo holds, the clicks are counted from a whole sample.
            let near = match beat as i64 > (bars + 2) * 4 {
                true => 1.0,
                false => 0.500_001,
            };
            let off = at as f64 - want;
            assert!(off.abs() <= near, "beat {beat} to {to}: {at} for {want}");
        }
    }
}

#[test]
fn a_ramp_goes_to_a_midi_file_as_the_steps_it_is_played_in_and_comes_back() {
    let session = ramped(180.0, 8);
    let map = &session.document().tempo;
    let song = midi_file::song_of(session.document());
    let bytes = applause_midi::smf::write(&song, midi_file::FILE_PPQ);
    let read = applause_midi::smf::read(&bytes).unwrap();
    assert_eq!(read.tempo.len(), map.steps().len());
    // A file has whole microseconds to a beat, so it is that exact.
    let mut seconds = 0.0;
    for w in read.tempo.windows(2) {
        seconds += (w[1].start_beats - w[0].start_beats) * 60.0 / w[0].bpm;
        let says = formula(180.0, 8, w[1].start_beats);
        assert!((seconds - says).abs() < 20e-6, "{seconds} for {says}");
    }
    let mut empty = Document::default();
    let mut ids = IdAlloc::new();
    for cmd in midi_file::commands_for(&read, &Document::default(), &mut ids, "song") {
        empty.apply(cmd);
    }
    assert_eq!(empty.tempo, *map);
}

#[test]
fn an_echo_in_time_with_the_song_goes_through_a_ramp_without_a_click() {
    let mut session = ramped(180.0, 4);
    let hum = |n: usize| (n as f32 * 220.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.4;
    session.adopt_take(1, vec![(0..RATE as usize * 30).map(hum).collect()]);
    let (track, clip, slot) = (TrackId(1), ClipId(2), PluginSlot::Fx(0));
    let (kind, name) = (TrackKind::Audio, "hum".into());
    session.edit_all([
        Command::from(TrackCommand::Add {
            id: track,
            kind,
            name,
        }),
        ClipCommand::AddAudio {
            track,
            clip,
            source: AudioSource::Take(1),
            start: MusicalTime::ZERO,
            len: BAR * 9,
            offset_samples: 0,
        }
        .into(),
        PluginCommand::Insert {
            track,
            slot,
            id: ProcessorId(4),
            plugin: PluginRef::Builtin(BuiltinId::Delay),
        }
        .into(),
    ]);
    let mut params = session.params(ProcessorId(4)).iter();
    let param = params.find(|p| p.name == "sync").expect("a switch").id;
    let value = 1.0;
    session.edit(PluginCommand::SetParam {
        track,
        slot,
        param,
        value,
    });
    session.transport(TransientCommand::Play);
    let heard = play(&mut session, 10 * RATE as usize / BLOCK);
    // A sine of this pitch is this steep for how loud it is, however many
    // echoes of it there are.
    let loudest = heard.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let steepest = (heard.windows(2)).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    let usual = loudest * 220.0 * std::f32::consts::TAU / RATE as f32;
    assert!(
        loudest > 0.3 && steepest < usual * 1.3,
        "{steepest} where {usual} is usual"
    );
}
