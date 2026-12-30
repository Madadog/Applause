//! Drums, a bass and chords previewed together, with the song or without it,
//! and what turning a knob under them costs.

use applause_session_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};

use applause_model::tempo::TempoCommand;
use applause_model::TransientCommand;
use applause_plugin::BuiltinId;
use applause_session::{
    Band, BandPart, BandPlayer, Config, PhraseNote, Preview, Session, Sound, Stage, Start, Through,
};
use applause_time::MusicalTime;

const RATE: u32 = 48_000;
const BAR: MusicalTime = MusicalTime(7680);

fn session() -> Session {
    Session::new(Config {
        sample_rate: RATE as f32,
        ..Config::default()
    })
}

/// Render `frames`, a block at a time, polling as an app would.
fn run(s: &mut Session, frames: usize) -> Vec<f32> {
    let mut out = Vec::new();
    while out.len() < frames {
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        s.render(&mut l, &mut r);
        s.poll();
        out.extend(l);
    }
    out
}

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0, |p, s| p.max(s.abs()))
}

fn player(drums: bool) -> BandPlayer {
    BandPlayer {
        drums,
        through: Through::Own,
        gain_db: 0.0,
        pan: 0.0,
    }
}

/// A short note of `pitch` on the beats of the timeline that are in `on`, for
/// a hundred bars.
fn beats(pitch: u8, on: impl Fn(i64) -> bool) -> Vec<PhraseNote> {
    (0..400)
        .filter(|b| on(*b))
        .map(|b| PhraseNote {
            pitch,
            velocity: 0.8,
            start: MusicalTime::BEAT * b,
            len: MusicalTime::BEAT / 4,
            channel: 0,
        })
        .collect()
}

fn band(name: &str, lap: i64, parts: Vec<(bool, Vec<PhraseNote>)>) -> Preview {
    let players = parts.iter().map(|p| player(p.0)).collect();
    let notes: Vec<BandPart> = parts.into_iter().map(|p| p.1.into()).collect();
    Preview {
        start: Start::Bar,
        looped: true,
        ..Preview::of(Sound::Band(Arc::new(Band {
            name: name.into(),
            players,
            lap: (BAR * lap, BAR * 2),
            end: BAR * 100,
            notes: Arc::new(move || notes.clone()),
        })))
    }
}

/// Where something is struck: the sample, to the nearest hundredth of a second.
fn onsets(out: &[f32]) -> Vec<usize> {
    let hop = RATE as usize / 100;
    let loud: Vec<bool> = out.chunks(hop).map(|c| peak(c) > 0.02).collect();
    let mut found = Vec::new();
    for i in 0..loud.len() {
        if loud[i] && (i == 0 || !loud[i - 1]) {
            found.push(i * hop);
        }
    }
    found
}

#[test]
fn at_rest_a_band_goes_round_its_lap_and_says_how_far_it_has_got() {
    let mut s = session();
    // Two bars from bar 8: a side stick on the first beat of the first.
    let only = beats(37, |b| b == 32 || b == 0);
    s.preview(band("x", 8, vec![(true, only), (false, vec![])]));
    s.settle_preview();
    let out = run(&mut s, RATE as usize * 9);
    // 120 to the minute: two bars are four seconds.
    let at = onsets(&out);
    assert_eq!(at.len(), 3, "{at:?}");
    for (a, b) in at.iter().zip([0, 4, 8]) {
        assert!(a.abs_diff(b * RATE as usize) < 1000, "{at:?}");
    }
    let now = s.previewing().unwrap();
    assert_eq!(now.stage, Stage::Playing);
    assert!((now.position - 0.25).abs() < 0.01, "{}", now.position);
    assert_eq!(now.sound, Sound::Band(Arc::new(Band::named("x"))));
}

#[test]
fn while_the_song_plays_it_comes_in_on_the_next_bar_with_what_belongs_there() {
    let mut s = session();
    s.transport(TransientCommand::Locate {
        at: MusicalTime::BEAT * 5,
    });
    s.transport(TransientCommand::Play);
    run(&mut s, 256);
    // Every third bar of the song has a hit: 0, 3, 6.
    s.preview(band("x", 0, vec![(true, beats(37, |b| b % 12 == 0))]));
    s.settle_preview();
    run(&mut s, 256);
    assert_eq!(s.previewing().unwrap().stage, Stage::Waiting);
    let out = run(&mut s, RATE as usize * 6);
    // From beat 5, beat 12 is three and a half seconds on.
    let at = onsets(&out);
    let want = RATE as usize * 7 / 2;
    assert_eq!(at.len(), 1, "{at:?}");
    assert!(at[0].abs_diff(want) < 1500, "{at:?}, {want}");
    // Beat 17, of laps of eight from 0: an eighth of the way through one.
    let now = s.previewing().unwrap();
    assert!((now.position - 0.12).abs() < 0.02, "{}", now.position);
}

#[test]
fn a_knob_turned_is_heard_within_a_sixteenth_and_the_instruments_stay() {
    let mut s = session();
    s.preview(band("x", 0, vec![(true, vec![]), (true, vec![])]));
    s.settle_preview();
    assert!(
        peak(&run(&mut s, RATE as usize / 3)) == 0.0,
        "silent so far"
    );
    let again = band("x", 0, vec![(true, beats(37, |_| true)), (true, vec![])]);
    assert!(s.revise_preview(again));
    s.settle_preview();
    let out = run(&mut s, RATE as usize);
    let at = onsets(&out);
    // Beats are half a second apart, and the first third of one is gone.
    assert_eq!(at.len(), 2, "{at:?}");
    assert!(at[0] < RATE as usize / 4);
    // A band of another name is another band.
    assert!(!s.revise_preview(band("y", 0, vec![(true, vec![])])));
    s.stop_preview();
    assert!(!s.revise_preview(band("x", 0, vec![(true, vec![])])));
}

#[test]
fn a_tempo_edited_under_a_band_moves_it() {
    let mut s = session();
    s.transport(TransientCommand::Play);
    s.preview(band("x", 0, vec![(true, beats(37, |b| b % 4 == 0))]));
    s.settle_preview();
    run(&mut s, RATE as usize * 3);
    s.edit(TempoCommand::Set { bpm: 60.0 });
    let now = s.transient().playhead;
    let out = run(&mut s, RATE as usize * 8);
    let at = onsets(&out);
    assert_eq!(
        at.len(),
        2,
        "a bar is four seconds now: {at:?} from {now:?}"
    );
    assert!((at[1] - at[0]).abs_diff(RATE as usize * 4) < 1000, "{at:?}");
}

#[test]
fn a_band_through_a_font_that_is_not_there_is_heard_all_the_same() {
    let mut s = session();
    let mut p = band("x", 0, vec![(false, beats(60, |_| true))]);
    let Sound::Band(b) = &p.sound else { panic!() };
    let mut b = (**b).clone();
    b.players[0].through = Through::Font("/nowhere/at-all.sf2".into(), vec![(0, 33.0)]);
    p.sound = Sound::Band(Arc::new(b));
    s.preview(p);
    s.settle_preview();
    assert!(peak(&run(&mut s, 4800)) > 0.01);
}

#[test]
fn turning_a_knob_costs_the_frame_nothing_and_is_written_as_often_as_it_can_be() {
    let mut s = session();
    let made = Arc::new(AtomicUsize::new(0));
    // Three parts that take ten milliseconds to write, of two thousand notes.
    let slow = |made: &Arc<AtomicUsize>| {
        let mut p = band(
            "x",
            0,
            vec![(true, vec![]), (false, vec![]), (false, vec![])],
        );
        let Sound::Band(b) = &p.sound else { panic!() };
        let mut b = (**b).clone();
        let made = Arc::clone(made);
        b.notes = Arc::new(move || {
            made.fetch_add(1, SeqCst);
            std::thread::sleep(Duration::from_millis(10));
            (0..3).map(|p| beats(40 + p, |_| true).into()).collect()
        });
        p.sound = Sound::Band(Arc::new(b));
        p
    };
    s.preview(slow(&made));
    s.settle_preview();
    run(&mut s, 256);
    made.store(0, SeqCst);
    let mut worst = Duration::ZERO;
    for _ in 0..100 {
        let p = slow(&made);
        let t = Instant::now();
        assert!(s.revise_preview(p));
        worst = worst.max(t.elapsed());
        run(&mut s, 64);
    }
    s.settle_preview();
    let made = made.load(SeqCst);
    println!("a knob turned: {worst:?} of the frame at worst; written {made} times for 100 turns");
    assert!(worst < Duration::from_millis(5), "{worst:?}");
    assert!(made < 60, "those overtaken are not written: {made}");
}

/// As a track with its fader and its pan there: half as loud six decibels
/// down, and nothing on the right from the far left.
#[test]
fn a_player_is_as_loud_as_it_is_said_to_be_and_where() {
    let heard = |gain_db: f32, pan: f32| {
        let mut s = session();
        let mut p = band("x", 0, vec![(false, beats(60, |b| b == 0))]);
        if let Sound::Band(b) = &p.sound {
            let mut b = (**b).clone();
            (b.players[0].gain_db, b.players[0].pan) = (gain_db, pan);
            p.sound = Sound::Band(Arc::new(b));
        }
        s.preview(p);
        s.settle_preview();
        let mut top = (0.0f32, 0.0f32);
        for _ in 0..100 {
            let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
            s.render(&mut l, &mut r);
            s.poll();
            top = (top.0.max(peak(&l)), top.1.max(peak(&r)));
        }
        top
    };
    let there = heard(0.0, 0.0);
    let lower = heard(-6.0206, 0.0);
    assert!(there.0 > 0.02, "{there:?}");
    assert!(
        (lower.0 / there.0 - 0.5).abs() < 0.01,
        "{there:?} {lower:?}"
    );
    let left = heard(0.0, -1.0);
    assert!(left.0 > there.0 && left.1 < 1e-4, "{there:?} {left:?}");
}

/// What the audio thread pays, against the same engine with nothing playing.
#[test]
fn three_parts_cost_the_audio_thread_a_little_and_nothing_once_stopped() {
    let mut s = session();
    let per_block = |s: &mut Session| {
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        let each = |s: &mut Session, l: &mut [f32], r: &mut [f32]| {
            let t = clock::now();
            for _ in 0..200 {
                s.render(l, r);
            }
            t.elapsed() / 200
        };
        (0..8).map(|_| each(s, &mut l, &mut r)).min().unwrap()
    };
    let idle = per_block(&mut s);
    let chord = |p: u8| {
        let mut notes = beats(p, |b| b % 2 == 0);
        for n in &mut notes {
            n.len = MusicalTime::BEAT * 2;
        }
        notes
    };
    let chords = [60, 64, 67, 71].iter().flat_map(|p| chord(*p)).collect();
    let kit = [36, 42, 38]
        .iter()
        .flat_map(|p| beats(*p, |_| true))
        .collect();
    let mut p = band(
        "x",
        0,
        vec![(true, kit), (false, chord(36)), (false, chords)],
    );
    if let Sound::Band(b) = &p.sound {
        let mut b = (**b).clone();
        b.players[0].through = Through::Built(BuiltinId::DrumMachine, vec![]);
        p.sound = Sound::Band(Arc::new(b));
    }
    s.preview(p);
    s.settle_preview();
    let playing = per_block(&mut s);
    assert!(s.previewing().is_some());
    s.stop_preview();
    run(&mut s, 4096);
    let after = per_block(&mut s);
    let budget = Duration::from_secs_f64(256.0 / f64::from(RATE));
    let ns = |d: Duration| d.as_nanos() as f64 / 256.0;
    println!(
        "a block of 256: idle {idle:.2?}, three parts {playing:.2?} ({:.0} ns a sample), \
         stopped {after:.2?}",
        ns(playing.saturating_sub(idle))
    );
    assert!(playing < budget / 4, "{playing:?} of {budget:?}");
    assert!(
        after < idle * 2 + Duration::from_micros(5),
        "{after:?}, {idle:?}"
    );
}
