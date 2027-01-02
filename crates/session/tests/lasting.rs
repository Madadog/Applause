//! **Recordings through a change of tempo**: as long as they were, also while the tempo is
//! being dragged, and as they were put where they were put in a row.

use applause_session_shared as _;

use applause_model::clip::{AudioClip, AudioSource, ClipCommand};
use applause_model::document::Command;
use applause_model::ids::{ClipId, TrackId};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const TRACK: TrackId = TrackId(1);

/// A song at 120 with clips of one recording, each at a beat, so many beats long, and read
/// from so many samples on.
fn song(clips: &[(f64, f64, i64)]) -> Session {
    let mut s = Session::new(Config { sample_rate: 48_000.0, ..Config::default() });
    s.adopt_take(41, vec![vec![0.1; 48_000 * 20]]);
    s.edit(TrackCommand::Add { id: TRACK, kind: TrackKind::Audio, name: "Stem".into() });
    for (n, &(start, len, offset_samples)) in clips.iter().enumerate() {
        s.edit(ClipCommand::AddAudio {
            track: TRACK,
            clip: ClipId(10 + n as u64),
            source: AudioSource::Take(41),
            start: MusicalTime::from_beats(start),
            len: MusicalTime::from_beats(len),
            offset_samples,
        });
    }
    s
}

fn bpm(bpm: f64) -> Command {
    TempoCommand::SetSegment { at: MusicalTime::ZERO, bpm }.into()
}

fn clips(s: &Session) -> Vec<AudioClip> {
    s.document().track(TRACK).unwrap().audio_clips.iter().cloned().collect()
}

/// Where each begins and how long it is, in beats to a thousandth.
fn places(s: &Session) -> Vec<(f64, f64)> {
    let round = |t: MusicalTime| (t.beats() * 1_000.0).round() / 1_000.0;
    clips(s).iter().map(|c| (round(c.start), round(c.len))).collect()
}

#[test]
fn a_recording_is_as_long_as_it_was_at_another_tempo() {
    let mut s = song(&[(4.0, 20.0, 0)]);
    let was = clips(&s);
    s.edit(ClipCommand::SetAudioMix {
        track: TRACK,
        clip: ClipId(10),
        gain_db: 0.0,
        fade_in: MusicalTime::BEAT,
        fade_out: MusicalTime::BEAT * 2,
    });
    s.edit_all([bpm(150.0)]);
    assert_eq!(places(&s), [(4.0, 25.0)]);
    let c = &clips(&s)[0];
    assert_eq!((c.fade_in.beats(), c.fade_out.beats()), (1.25, 2.5));
    s.edit_all([bpm(60.0)]);
    assert_eq!(places(&s), [(4.0, 10.0)]);
    s.undo();
    s.undo();
    s.undo();
    assert_eq!(clips(&s), was);
    // Only what lasts longer for it is longer, and a meter is no tempo.
    s.edit(TempoCommand::SetSegment { at: MusicalTime::BEAT * 14, bpm: 240.0 });
    assert_eq!(places(&s), [(4.0, 30.0)]);
    s.edit(TempoCommand::SetTimeSignature { at: MusicalTime::ZERO, numer: 3, denom: 4 });
    assert_eq!(places(&s), [(4.0, 30.0)]);
}

#[test]
fn what_was_put_in_a_row_stays_in_it() {
    // Three times the same bar, and one that lies over the next by a beat.
    let row = [(0.0, 4.0, 0), (4.0, 4.0, 0), (8.0, 5.0, 0), (12.0, 4.0, 0)];
    let mut s = song(&row);
    s.edit_all([bpm(160.0)]);
    let now = places(&s);
    assert_eq!(now[..3], [(0.0, 4.0), (4.0, 4.0), (8.0, 5.0)]);
    assert!((now[3].1 - 4.0 * 160.0 / 120.0).abs() < 0.002, "{now:?}");
}

#[test]
fn the_pieces_of_one_recording_go_along_with_the_first() {
    // Cut at two seconds and at five.
    let mut s = song(&[(0.0, 4.0, 0), (4.0, 6.0, 96_000), (10.0, 8.0, 240_000)]);
    s.edit_all([bpm(137.0)]);
    let (now, tempo) = (clips(&s), s.document().tempo.clone());
    for (c, (from, to)) in now.iter().zip([(0.0, 2.0), (2.0, 5.0), (5.0, 9.0)]) {
        assert!((tempo.seconds_at(c.start) - from).abs() < 1e-3);
        assert!((tempo.seconds_at(c.start + c.len) - to).abs() < 1e-3);
        let read = tempo.ticks_to_samples(c.start, 48_000) as i64;
        assert!((c.offset_samples - read).abs() <= 1, "{} {read}", c.offset_samples);
    }
}

#[test]
fn a_tempo_that_is_dragged_far_and_back_leaves_no_trace() {
    let mut s = song(&[(0.0, 4.0, 0), (4.5, 4.0, 300_000)]);
    let was = clips(&s);
    s.edit_all([bpm(130.0)]);
    s.edit_all_continuing([bpm(300.0)]);
    assert_eq!(places(&s)[0], (0.0, 4.5), "up to the next one and no further");
    s.edit_all_continuing([bpm(40.0)]);
    s.edit_all_continuing([bpm(120.0)]);
    assert_eq!(clips(&s), was);
    s.edit_all_continuing([bpm(60.0)]);
    assert_eq!(places(&s), [(0.0, 2.0), (4.5, 2.0)]);
    s.undo();
    assert_eq!(clips(&s), was);
}
