//! **Clips made longer and shorter with what is in them**: what becomes of the clip, of
//! what belongs to it, and of the other clips it is stretched with.

use applause_edit_shared as _;

use applause_edit::action::Value;
use applause_edit::ops::clips;
use applause_edit::ops::stretch::{bars_near, percent, said_tempo, tempo_guess};
use applause_edit::ops::stretch::{End, Limit, Pull, Together};
use applause_edit::Driver;
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioClip, AudioSource, ClipCommand, StretchAlgo};
use applause_model::curve::Interp;
use applause_model::ids::{ClipId, CompId, LaneId, TrackId};
use applause_model::prefs::PrefsCommand;
use applause_model::takes::TakeCommand;
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::compile::reads_on;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const BEAT: MusicalTime = MusicalTime::BEAT;
const TRACK: TrackId = TrackId(900);
const LOOP: ClipId = ClipId(901);

fn beats(n: f64) -> MusicalTime {
    MusicalTime::from_beats(n)
}

/// A clip of eight beats from beat 4 on, of a recording no two places of which are
/// alike, read from its second half second on.
fn song() -> (Session, Driver) {
    let mut s = Session::new(Config::default());
    let rate = f64::from(s.sample_rate());
    let sweep = |i: usize| {
        let t = i as f64 / rate;
        (0.4 * (std::f64::consts::TAU * (80.0 + 10.0 * t) * t).sin()) as f32
    };
    s.adopt_take(41, vec![(0..(rate * 20.0) as usize).map(sweep).collect()]);
    s.edit(TrackCommand::Add {
        id: TRACK,
        kind: TrackKind::Audio,
        name: "Gtr".into(),
    });
    add(&mut s, LOOP, 4.0, 8.0, 24_000);
    let mut d = Driver::new();
    d.edit.selection.select_clip(TRACK, LOOP);
    (s, d)
}

fn add(s: &mut Session, clip: ClipId, start: f64, len: f64, offset_samples: i64) {
    s.edit(ClipCommand::AddAudio {
        track: TRACK,
        clip,
        source: AudioSource::Take(41),
        start: beats(start),
        len: beats(len),
        offset_samples,
    });
}

fn warp(s: &mut Session, clip: ClipId, stretch: f64, pitch_semitones: f64) {
    s.edit(ClipCommand::SetAudioWarp {
        track: TRACK,
        clip,
        stretch,
        pitch_semitones,
    });
}

fn get(s: &Session, clip: ClipId) -> AudioClip {
    let t = s.document().track(TRACK).unwrap();
    t.audio_clips.iter().find(|c| c.id == clip).unwrap().clone()
}

/// The selected clips stretched by one end to `len`, as a handle does it.
fn pull(s: &mut Session, d: &mut Driver, end: End, len: MusicalTime) {
    let doc = s.document();
    let all = Together::of(&clips::of(doc, &d.edit.selection)).unwrap();
    let pull = Pull::new(end, len, d.edit.keep_pitch);
    let now = all.stretched(&doc.tempo, 48_000, &pull);
    let cmds = all.commands(doc, &pull, &now);
    d.apply(s, applause_edit::Outcome::commands(cmds));
}

fn run(s: &mut Session, d: &mut Driver, id: &str, value: Option<Value>) -> Option<String> {
    d.run(s, id, value).expect("it is there").status
}

/// Where in the song it is, in beats, and how many per cent long.
fn is_at(c: &AudioClip) -> (f64, f64, f64) {
    let to = |x: f64| (x * 1000.0).round() / 1000.0;
    (to(c.start.beats()), to(c.len.beats()), to(percent(c)))
}

#[test]
fn the_end_that_is_not_pulled_stays_and_the_same_sound_is_played() {
    for reversed in [false, true] {
        let (mut s, mut d) = song();
        let (track, clip) = (TRACK, LOOP);
        s.edit(ClipCommand::SetAudioReverse {
            track,
            clip,
            reversed,
        });
        pull(&mut s, &mut d, End::Right, BEAT * 12);
        let now = get(&s, LOOP);
        assert_eq!(is_at(&now), (4.0, 12.0, 150.0));
        assert_eq!(
            (now.offset_samples, now.algo),
            (24_000, StretchAlgo::Spectral)
        );

        pull(&mut s, &mut d, End::Left, BEAT * 6);
        let now = get(&s, LOOP);
        assert_eq!(is_at(&now), (10.0, 6.0, 75.0), "the end stays");
        assert_eq!(now.offset_samples, 24_000);
        s.undo();
        s.undo();
        assert_eq!(is_at(&get(&s, LOOP)), (4.0, 8.0, 100.0), "each is one step");
    }
}

#[test]
fn a_clip_goes_on_in_its_own_way_and_one_never_stretched_in_the_way_chosen_last() {
    let (mut s, mut d) = song();
    d.edit.keep_pitch = false;
    pull(&mut s, &mut d, End::Right, BEAT * 12);
    assert_eq!(get(&s, LOOP).algo, StretchAlgo::Resample);
    // It has a way now.
    d.edit.keep_pitch = true;
    pull(&mut s, &mut d, End::Right, BEAT * 16);
    assert_eq!(get(&s, LOOP).algo, StretchAlgo::Resample);
    assert_eq!(is_at(&get(&s, LOOP)), (4.0, 16.0, 200.0));

    // And choosing one is remembered for the next.
    run(&mut s, &mut d, "clip.toggle-keep-pitch", None);
    assert_eq!(get(&s, LOOP).algo, StretchAlgo::Spectral);
    run(&mut s, &mut d, "clip.toggle-keep-pitch", None);
    assert_eq!(get(&s, LOOP).algo, StretchAlgo::Resample);
    assert!(!d.edit.keep_pitch);
    d.start_over();
    assert!(
        !d.edit.keep_pitch,
        "it is this machine's, and not the project's"
    );
}

#[test]
fn the_switch_says_what_a_handle_would_do_with_a_clip_that_was_never_stretched() {
    let (mut s, mut d) = song();
    assert!(is_kept(&s, &d));
    run(&mut s, &mut d, "clip.toggle-keep-pitch", None);
    assert!(!is_kept(&s, &d));
    pull(&mut s, &mut d, End::Right, BEAT * 12);
    assert_eq!(get(&s, LOOP).algo, StretchAlgo::Resample);
}

fn is_kept(s: &Session, d: &Driver) -> bool {
    let mut ids = applause_model::ids::IdAlloc::new();
    let ctx = applause_edit::action::Ctx::new(&d.edit, s.document(), &mut ids);
    applause_edit::actions::stretch::keeps_pitch(&ctx)
}

#[test]
fn the_fades_stay_over_the_same_sound() {
    let (mut s, mut d) = song();
    s.edit(ClipCommand::SetAudioMix {
        track: TRACK,
        clip: LOOP,
        gain_db: -3.0,
        fade_in: BEAT,
        fade_out: BEAT * 2,
    });
    pull(&mut s, &mut d, End::Right, BEAT * 12);
    let now = get(&s, LOOP);
    assert_eq!((now.fade_in, now.fade_out), (beats(1.5), beats(3.0)));
    assert_eq!(now.gain_db, -3.0);
}

/// The loop in pieces, at beats that are not on the grid, and each of them selected.
fn in_pieces(s: &mut Session, d: &mut Driver) -> Vec<ClipId> {
    let mut all = vec![LOOP];
    for (k, at) in [5.037, 6.51, 7.0, 9.333, 11.2].into_iter().enumerate() {
        let id = ClipId(910 + k as u64);
        let (doc, rate) = (s.document(), s.sample_rate() as u32);
        let of = *all.last().unwrap();
        let cmds = clips::split(doc, of, beats(at), id, |t| {
            doc.tempo.ticks_to_samples(t, rate)
        });
        s.edit_all(cmds);
        all.push(id);
    }
    for id in &all {
        d.edit.selection.add_clip(TRACK, *id);
    }
    all
}

#[test]
fn a_loop_in_pieces_is_still_a_loop_when_it_is_stretched() {
    for (reversed, end) in [(false, End::Right), (true, End::Right), (false, End::Left)] {
        let (mut s, mut d) = song();
        let (track, clip) = (TRACK, LOOP);
        s.edit(ClipCommand::SetAudioReverse {
            track,
            clip,
            reversed,
        });
        let pieces = in_pieces(&mut s, &mut d);
        pull(&mut s, &mut d, end, beats(11.171));

        let doc = s.document();
        let samples = |t| doc.tempo.ticks_to_samples(t, 48_000);
        let now: Vec<AudioClip> = pieces.iter().map(|id| get(&s, *id)).collect();
        for pair in now.windows(2) {
            let [a, b] = pair else { unreachable!() };
            assert_eq!(a.start + a.len, b.start, "they meet");
            assert!(
                reads_on(a, b, samples),
                "and one goes on where the other stops: {a:?} {b:?}"
            );
        }
        let whole = now.last().unwrap();
        assert_eq!(whole.start + whole.len - now[0].start, beats(11.171));
    }
}

/// Stretched as a tape, which is the same to the sample however it is cut.
#[test]
fn where_a_loop_was_cut_is_not_heard_after_it_was_stretched() {
    let heard = |cut: bool| {
        let (mut s, mut d) = song();
        d.edit.keep_pitch = false;
        if cut {
            in_pieces(&mut s, &mut d);
        }
        pull(&mut s, &mut d, End::Right, beats(11.171));
        s.bounce(MusicalTime::ZERO, BEAT * 16).0
    };
    let (whole, pieces) = (heard(false), heard(true));
    let apart = whole
        .iter()
        .zip(&pieces)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(
        whole.iter().any(|x| x.abs() > 0.1) && apart < 0.02,
        "{apart}"
    );
}

#[test]
fn the_gaps_between_clips_are_stretched_with_them() {
    let (mut s, mut d) = song();
    let other = ClipId(902);
    add(&mut s, other, 14.0, 2.0, 96_000);
    d.edit.selection.add_clip(TRACK, other);
    pull(&mut s, &mut d, End::Right, BEAT * 18);
    assert_eq!(is_at(&get(&s, LOOP)), (4.0, 12.0, 150.0));
    assert_eq!(is_at(&get(&s, other)), (19.0, 3.0, 150.0));
    assert_eq!(get(&s, other).offset_samples, 96_000);
    pull(&mut s, &mut d, End::Left, BEAT * 9);
    assert_eq!(is_at(&get(&s, LOOP)), (13.0, 6.0, 75.0));
    assert_eq!(is_at(&get(&s, other)), (20.5, 1.5, 75.0));
}

#[test]
fn a_clip_that_is_brought_back_is_exactly_what_it_was() {
    let (mut s, mut d) = song();
    let was = get(&s, LOOP);
    for len in [beats(11.171), beats(3.3), beats(8.01)] {
        pull(&mut s, &mut d, End::Right, len);
    }
    assert!(percent(&get(&s, LOOP)) != 100.0);
    run(&mut s, &mut d, "clip.own-speed", None);
    let now = get(&s, LOOP);
    assert_eq!((now.stretch, now.pitch_semitones), (1.0, 0.0));
    assert_eq!(
        (now.start, now.len, now.offset_samples),
        (was.start, was.len, was.offset_samples)
    );
    // It is there already.
    let status = run(&mut s, &mut d, "clip.own-speed", None);
    assert_eq!(status.as_deref(), Some("It plays at its own speed already"));
}

#[test]
fn clips_at_different_speeds_are_brought_back_each_from_its_own_beginning() {
    let (mut s, mut d) = song();
    let other = ClipId(902);
    add(&mut s, other, 20.0, 4.0, 0);
    warp(&mut s, LOOP, 2.0, 0.0);
    warp(&mut s, other, 0.5, 0.0);
    d.edit.selection.add_clip(TRACK, other);
    run(&mut s, &mut d, "clip.own-speed", None);
    assert_eq!(is_at(&get(&s, LOOP)), (4.0, 4.0, 100.0));
    assert_eq!(is_at(&get(&s, other)), (20.0, 8.0, 100.0));
}

#[test]
fn a_tape_that_was_turned_up_in_pitch_has_its_own_speed_too() {
    let (mut s, mut d) = song();
    // An octave higher is twice as fast.
    warp(&mut s, LOOP, 1.0, 12.0);
    assert_eq!(percent(&get(&s, LOOP)), 50.0);
    run(&mut s, &mut d, "clip.own-speed", None);
    let now = get(&s, LOOP);
    assert_eq!(
        (now.stretch, now.pitch_semitones, now.len),
        (1.0, 0.0, BEAT * 16)
    );
}

#[test]
fn it_goes_from_a_tenth_to_ten_times_and_not_before_the_song_begins() {
    let (mut s, mut d) = song();
    let within = |s: &Session, d: &Driver, end, len| {
        let all = Together::of(&clips::of(s.document(), &d.edit.selection)).unwrap();
        all.within(&s.document().tempo, end, len)
    };
    assert_eq!(within(&s, &d, End::Right, BEAT * 9), (BEAT * 9, None));
    assert_eq!(
        within(&s, &d, End::Right, BEAT * 99),
        (BEAT * 80, Some(Limit::Longest))
    );
    assert_eq!(
        within(&s, &d, End::Right, MusicalTime(3)),
        (beats(0.8), Some(Limit::Shortest))
    );
    assert_eq!(
        within(&s, &d, End::Left, BEAT * 13),
        (BEAT * 12, Some(Limit::Start))
    );
    // From where it is now, and never further than it is if it is there already.
    warp(&mut s, LOOP, 10.0, 0.0);
    assert_eq!(
        within(&s, &d, End::Right, BEAT * 9),
        (BEAT * 8, Some(Limit::Longest))
    );

    let status = run(
        &mut s,
        &mut d,
        "clip.fit-to-bars",
        Some(Value::Number(64.0)),
    );
    assert_eq!(
        status.as_deref(),
        Some("That cannot be done: ten times its own length is as long as it goes")
    );
}

#[test]
fn over_a_change_of_tempo_the_same_sound_is_played() {
    for ramp in [false, true] {
        let (mut s, mut d) = song();
        s.edit(TempoCommand::SetSegment {
            at: BEAT * 6,
            bpm: 171.0,
        });
        s.edit(TempoCommand::SetSegment {
            at: BEAT * 15,
            bpm: 80.0,
        });
        s.edit(TempoCommand::SetRamp {
            at: BEAT * 6,
            on: ramp,
        });
        let seconds = |s: &Session| {
            let (c, tempo) = (get(s, LOOP), &s.document().tempo);
            let lasts = tempo.seconds_at(c.start + c.len) - tempo.seconds_at(c.start);
            lasts * c.read_rate()
        };
        let was = seconds(&s);
        for (end, len) in [(End::Right, 14.0), (End::Left, 6.0), (End::Right, 20.0)] {
            pull(&mut s, &mut d, end, beats(len));
            assert!(
                (seconds(&s) - was).abs() < 1e-3,
                "{} not {was}",
                seconds(&s)
            );
        }
        run(&mut s, &mut d, "clip.own-speed", None);
        let now = get(&s, LOOP);
        assert_eq!(now.stretch, 1.0);
        assert!((seconds(&s) - was).abs() < 1e-3);
    }
}

#[test]
fn the_other_takes_of_a_clip_are_stretched_with_it() {
    let (mut s, mut d) = song();
    let (track, comp, stash) = (TRACK, CompId(7), ClipId(902));
    add(&mut s, stash, 4.0, 8.0, 200_000);
    s.edit(TakeCommand::Stash {
        track,
        comp,
        stash,
        active: LOOP,
    });
    pull(&mut s, &mut d, End::Right, BEAT * 12);
    let t = s.document().track(TRACK).unwrap();
    assert_eq!((t.audio_clips.len(), t.takes.len()), (1, 1));
    let take = t.takes.iter().next().unwrap();
    assert_eq!(
        (is_at(take), take.offset_samples),
        ((4.0, 12.0, 150.0), 200_000)
    );
    assert_eq!((take.comp, take.algo), (Some(comp), StretchAlgo::Spectral));
    s.undo();
    let t = s.document().track(TRACK).unwrap();
    assert_eq!(is_at(t.takes.iter().next().unwrap()), (4.0, 8.0, 100.0));
}

#[test]
fn automation_is_stretched_with_a_clip_that_it_follows() {
    let (mut s, mut d) = song();
    let (track, lane) = (TRACK, LaneId(3));
    s.edit(AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::TrackGain,
        default: 0.0,
        scale: None,
    });
    for (at, value) in [(4.0, -12.0), (8.0, 0.0), (12.0, -12.0)] {
        s.edit(AutomationCommand::SetPoint {
            track,
            lane,
            at: beats(at),
            value,
            interp: Interp::Linear,
            tension: 0.0,
        });
    }
    let peak = |s: &Session, at: f64| {
        let t = s.document().track(TRACK).unwrap();
        t.lanes[0].curve.value_at(beats(at))
    };
    // The automation is the track's, and stays where it is.
    pull(&mut s, &mut d, End::Right, BEAT * 16);
    assert_eq!((peak(&s, 8.0), peak(&s, 12.0)), (0.0, -12.0));
    s.undo();
    s.prefer(PrefsCommand::SetLanesFollow { on: true });
    pull(&mut s, &mut d, End::Right, BEAT * 16);
    assert_eq!(
        (peak(&s, 8.0), peak(&s, 12.0), peak(&s, 20.0)),
        (-6.0, 0.0, -12.0)
    );
    s.undo();
    pull(&mut s, &mut d, End::Left, BEAT * 4);
    assert_eq!(
        (peak(&s, 8.0), peak(&s, 10.0), peak(&s, 12.0)),
        (-12.0, 0.0, -12.0)
    );
    s.undo();
    assert_eq!((peak(&s, 8.0), peak(&s, 12.0)), (0.0, -12.0), "in one step");
}

#[test]
fn a_clip_is_fitted_to_bars_and_to_the_songs_tempo() {
    let (mut s, mut d) = song();
    run(&mut s, &mut d, "clip.fit-to-bars", Some(Value::Number(1.0)));
    assert_eq!(is_at(&get(&s, LOOP)), (4.0, 4.0, 50.0));
    // Eight beats at 120 are four seconds, which at 90 are six beats.
    run(
        &mut s,
        &mut d,
        "clip.match-tempo",
        Some(Value::Number(90.0)),
    );
    assert_eq!(is_at(&get(&s, LOOP)), (4.0, 6.0, 75.0));
    run(
        &mut s,
        &mut d,
        "clip.match-tempo",
        Some(Value::Number(120.0)),
    );
    assert_eq!((get(&s, LOOP).stretch, get(&s, LOOP).len), (1.0, BEAT * 8));
    let done = run(&mut s, &mut d, "clip.match-tempo", Some(Value::Number(3.0)));
    assert_eq!(done.as_deref(), Some("a tempo is between 10 and 1000 BPM"));
}

#[test]
fn the_selected_stretch_of_the_song_goes_along() {
    let (mut s, mut d) = song();
    d.edit.selection.set_span(Some((BEAT * 4, BEAT * 12)));
    run(&mut s, &mut d, "clip.fit-to-bars", Some(Value::Number(4.0)));
    assert_eq!(d.edit.selection.span(), Some((BEAT * 4, BEAT * 20)));
}

#[test]
fn typed_numbers_make_a_clip_as_long_as_they_say() {
    let set = |s: &mut Session, d: &mut Driver, text: &str| {
        run(
            s,
            d,
            "clip.set-warp-selected",
            Some(Value::Text(text.into())),
        )
    };
    let (mut s, mut d) = song();
    let was = get(&s, LOOP);
    assert!(
        set(&mut s, &mut d, "1, 0").is_some(),
        "nothing is changed, and that is said"
    );
    assert_eq!(get(&s, LOOP), was);
    set(&mut s, &mut d, "1.5, 3");
    let now = get(&s, LOOP);
    assert_eq!(
        (is_at(&now), now.pitch_semitones),
        ((4.0, 12.0, 150.0), 3.0)
    );
    // From what it is now, not on top of it.
    set(&mut s, &mut d, "0.5, 0");
    assert_eq!(is_at(&get(&s, LOOP)), (4.0, 4.0, 50.0));
    // A tape is faster the higher it is.
    run(&mut s, &mut d, "clip.toggle-keep-pitch", None);
    set(&mut s, &mut d, "1, 12");
    let now = get(&s, LOOP);
    assert_eq!((is_at(&now), now.stretch), ((4.0, 4.0, 50.0), 1.0));
    for wrong in ["2", "a, b", "0.05, 0", "1, 30"] {
        assert!(set(&mut s, &mut d, wrong).is_some(), "{wrong}");
        assert_eq!(get(&s, LOOP), now);
    }
}

#[test]
fn a_tempo_is_read_from_a_name_or_guessed_from_the_length() {
    assert_eq!(said_tempo("Funk Loop 98bpm"), Some(98.0));
    assert_eq!(said_tempo("bpm_124_drums"), Some(124.0));
    assert_eq!(said_tempo("Break 87.5 BPM (dry)"), Some(87.5));
    assert_eq!(said_tempo("Take 12"), None);
    assert_eq!(
        said_tempo("909 kick bpm"),
        None,
        "nothing between 20 and 400 is said"
    );
    // Two bars at 100 are 4.8 seconds.
    assert_eq!(tempo_guess("Guitar", 4.8, 120.0), 100.0);
    assert_eq!(tempo_guess("Guitar 140 bpm", 4.8, 120.0), 140.0);
    assert_eq!(tempo_guess("Guitar", 4.8, 60.0), 50.0);
}

#[test]
fn the_nearest_numbers_of_bars_are_offered() {
    let tempo = applause_time::TempoMap::constant(120.0);
    let near = |beats_long: f64| bars_near(&tempo, MusicalTime::ZERO, beats(beats_long));
    assert_eq!(near(8.0), [1, 2, 4]);
    assert_eq!(near(13.0), [2, 4, 8]);
    assert_eq!(near(0.5), [1, 2, 4]);
    assert_eq!(near(1000.0), [32, 64, 128]);
}

#[test]
fn a_clip_of_no_length_and_no_clip_at_all_are_left_alone() {
    let (mut s, mut d) = song();
    s.edit(ClipCommand::Resize {
        track: TRACK,
        clip: LOOP,
        len: MusicalTime::ZERO,
    });
    assert!(Together::of(&clips::of(s.document(), &d.edit.selection)).is_none());
    for (id, value) in [
        ("clip.fit-to-bars", Some(Value::Number(2.0))),
        ("clip.own-speed", None),
    ] {
        run(&mut s, &mut d, id, value);
    }
    assert_eq!(get(&s, LOOP).len, MusicalTime::ZERO);
}
