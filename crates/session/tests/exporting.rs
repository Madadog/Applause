//! **A song written to a file on a thread of its own** is the song a bounce
//! has, in whatever form was asked for, as loud as was asked for, and with its
//! end left to ring; and called off, it leaves everything as it was.

use applause_session_shared as _;

use std::path::Path;

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_model::Command;
use applause_plugin::BuiltinId;
use applause_session::{Export, Exported, OneSound, HowLoud, Session, SoundFormat as Format, CEILING};
use applause_time::MusicalTime;

fn song() -> Session {
    let mut s = Session::new(Config::default());
    for track in [1, 2] {
        let (id, clip) = (TrackId(track), ClipId(10 * track));
        s.edit_all([
            Command::from(TrackCommand::Add {
                id,
                kind: TrackKind::Midi,
                name: format!("part {track}"),
            }),
            PluginCommand::Insert {
                track: id,
                slot: PluginSlot::Instrument,
                id: ProcessorId(track),
                plugin: PluginRef::Builtin(BuiltinId::PolySynth),
            }
            .into(),
            ClipCommand::AddMidi {
                track: id,
                clip,
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT * 4,
            }
            .into(),
            NoteCommand::Add {
                track: id,
                clip,
                note: NoteId(100 * track),
                pitch: 45 + 7 * track as u8,
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT * 4,
                velocity: 0.7,
            }
            .into(),
        ]);
    }
    s
}

fn export(s: &Session, to: &Path) -> Export {
    Export {
        from: MusicalTime::ZERO,
        until: s.end(),
        to: to.to_path_buf(),
        each_track: false,
        sections: Vec::new(),
        sounds: Vec::new(),
        format: Format::WavFloat,
        rate: None,
        level: HowLoud::AsItIs,
        level_each: false,
        mono: false,
        ring_out: false,
        about: Default::default(),
    }
}

fn read(path: &Path) -> (Vec<Vec<f32>>, u32) {
    applause_audio_file::read_channels(path).unwrap()
}

fn peak(c: &[Vec<f32>]) -> f32 {
    c.iter().flatten().fold(0.0, |m, s| m.max(s.abs()))
}

#[test]
fn it_is_the_bounce_to_the_bit_and_the_playhead_stays() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = song();
    s.transport(TransientCommand::Locate {
        at: MusicalTime::BEAT,
    });
    let (l, r) = s.bounce(MusicalTime::ZERO, s.end());
    let to = dir.path().join("a.wav");
    s.begin_export(export(&s, &to)).unwrap();
    assert!(s.exporting().is_some());
    let made = s.finish_export().unwrap().unwrap();
    assert_eq!(read(&to).0, [l.clone(), r.clone()]);
    assert_eq!((made.gain, made.paths.len()), (0.0, 1));
    assert!(s.exporting().is_none() && s.take_exported().is_none());
    assert_eq!(s.transient().playhead, MusicalTime::BEAT);
    // And what is rendered after it is what was before.
    assert_eq!(s.bounce(MusicalTime::ZERO, s.end()), (l, r));
}

#[test]
fn it_is_as_loud_as_was_asked() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = song();
    let to = dir.path().join("a.flac");
    for (level, rate) in [
        (HowLoud::Peak(-3.0), None),
        (HowLoud::Loudness(-23.0), Some(44_100)),
        (HowLoud::Loudness(0.0), None),
    ] {
        let mut e = export(&s, &to);
        (e.level, e.rate, e.format) = (level, rate, Format::Flac24);
        s.begin_export(e).unwrap();
        let made = s.finish_export().unwrap().unwrap();
        let (got, at) = read(&to);
        assert_eq!(at, rate.unwrap_or(48_000));
        assert!((made.seconds - got[0].len() as f64 / f64::from(at)).abs() < 1e-9);
        let (loud, high) = made.measured.unwrap();
        let mut meter = applause_dsp::LoudnessMeter::new();
        meter.prepare(at as f32);
        got[0]
            .iter()
            .zip(&got[1])
            .for_each(|(l, r)| meter.push(*l, *r));
        assert!(
            (meter.lufs_integrated() - loud).abs() < 0.2,
            "{} {loud}",
            meter.lufs_integrated()
        );
        let db = 20.0 * peak(&got).log10();
        // Never over, and under only by what is between the samples.
        assert!(db <= high + 0.01 && db > high - 1.0, "{db} {high}");
        match level {
            HowLoud::Peak(p) => assert!((high - p).abs() < 0.01),
            HowLoud::Loudness(l) if l < -20.0 => {
                assert!((loud - l).abs() < 0.01 && !made.held_back)
            }
            _ => assert!((high - CEILING).abs() < 0.01 && made.held_back),
        }
    }
}

#[test]
fn the_end_rings_out_and_no_longer() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = song();
    let to = dir.path().join("a.wav");
    let mut e = export(&s, &to);
    e.ring_out = true;
    s.begin_export(e).unwrap();
    let made = s.finish_export().unwrap().unwrap();
    let (got, _) = read(&to);
    // 4 beats at 120 are two seconds.
    assert!(made.seconds > 2.3 && made.seconds < 6.0, "{}", made.seconds);
    assert!(peak(&[got[0][got[0].len() - 4800..].to_vec()]) < 1e-3);
    let cut = s.bounce(MusicalTime::ZERO, s.end()).0;
    assert_eq!(got[0][..cut.len()], cut);
}

#[test]
fn a_file_from_each_track() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = song();
    let mut e = export(&s, dir.path());
    (e.each_track, e.format) = (true, Format::Flac24);
    s.begin_export(e.clone()).unwrap();
    let made = s.finish_export().unwrap().unwrap();
    let names: Vec<_> = made
        .paths
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(names, ["01-part 1.flac", "02-part 2.flac"]);
    // Together they are the mix.
    let mix = s.bounce(MusicalTime::ZERO, s.end()).0;
    let (a, b) = (read(&made.paths[0]).0, read(&made.paths[1]).0);
    assert_eq!(a[0].len(), mix.len());
    for ((a, b), m) in a[0].iter().zip(&b[0]).zip(&mix) {
        assert!((a + b - m).abs() < 1e-5);
    }
    for format in [Format::Opus(128), Format::Mp3(128)] {
        e.format = format;
        assert!(s.begin_export(e.clone()).is_err());
    }
}

/// An MP3 where the bounce is, to the sample, at a rate there is of it, that says what it is.
#[test]
fn a_file_from_each_section_and_together_they_are_the_mix() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = song();
    let whole = dir.path().join("whole.wav");
    s.begin_export(export(&s, &whole)).unwrap();
    s.finish_export().unwrap().unwrap();
    let (whole, _) = read(&whole);
    let beat = MusicalTime::BEAT;
    let sections = [("Verse / 1", 0), ("Chorus", 1), ("Nothing", 3), ("Chorus", 3)];
    let sections = sections.map(|(name, at)| (name.to_string(), beat * at)).to_vec();
    let to = dir.path().join("parts");
    let parts = Export { sections, ..export(&s, &to) };
    s.begin_export(parts.clone()).unwrap();
    let made = s.finish_export().unwrap().unwrap();
    let name = |p: &std::path::PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
    let names: Vec<_> = made.paths.iter().map(name).collect();
    assert_eq!(names, ["01-Verse _ 1.wav", "02-Chorus.wav", "04-Chorus.wav"]);
    let mut joined = vec![Vec::new(), Vec::new()];
    for path in &made.paths {
        for (all, c) in joined.iter_mut().zip(read(path).0) {
            all.extend(c);
        }
    }
    assert!(joined == whole);
    // All are turned up by the same, and at another rate they still meet.
    let louder = Export { level: HowLoud::Peak(-1.0), rate: Some(44_100), ..parts };
    s.begin_export(louder).unwrap();
    let made = s.finish_export().unwrap().unwrap();
    let parts: Vec<_> = made.paths.iter().map(|p| read(p).0).collect();
    let top = parts.iter().map(|p| peak(p)).fold(0.0, f32::max);
    assert!((20.0 * top.log10() + 1.0).abs() < 0.1, "{top}");
    let long: usize = parts.iter().map(|p| p[0].len()).sum();
    assert!((long as f64 / 44_100.0 - made.seconds).abs() < 1e-3);
}

#[test]
fn an_mp3_is_the_song_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = song();
    let (l, _) = s.bounce(MusicalTime::ZERO, s.end());
    let to = dir.path().join("a.mp3");
    for (asked, rate) in [(None, 48_000), (Some(44_100), 44_100), (Some(96_000), 48_000)] {
        let mut e = export(&s, &to);
        (e.format, e.rate) = (Format::Mp3(256), asked);
        e.about.title = "The Song".into();
        s.begin_export(e).unwrap();
        let made = s.finish_export().unwrap().unwrap();
        let (got, at) = read(&to);
        assert_eq!(at, rate);
        assert!((made.seconds - got[0].len() as f64 / f64::from(at)).abs() < 1e-9);
        if rate == 48_000 {
            let off: f32 = got[0].iter().zip(&l).map(|(a, b)| (a - b) * (a - b)).sum();
            let all: f32 = l.iter().map(|x| x * x).sum();
            assert!(got[0].len() == l.len() && off < 0.01 * all, "{off} of {all}");
        }
        assert!(std::fs::read(&to).unwrap().starts_with(b"ID3"));
    }
}

#[test]
fn called_off_it_leaves_what_was_there() {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("a.wav");
    std::fs::write(&to, b"what was there").unwrap();
    let mut s = song();
    let mut e = export(&s, &to);
    e.until = MusicalTime::BEAT * 4000;
    s.begin_export(e.clone()).unwrap();
    s.cancel_export();
    assert!(s.exporting().is_none() && s.take_exported().is_none());
    // Playing calls it off as well, and plays.
    s.begin_export(e).unwrap();
    s.transport(TransientCommand::Play);
    assert!(s.exporting().is_none());
    let (mut l, mut r) = ([0.0; 512], [0.0; 512]);
    for _ in 0..20 {
        s.render(&mut l, &mut r);
    }
    assert!(l.iter().any(|s| s.abs() > 0.01));
    assert_eq!(std::fs::read(&to).unwrap(), b"what was there");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

/// A file from each sound has the sound alone: without the silence after it, with what rings on
/// after its clips, and never with any of the next. Each can be as loud as asked by itself.
#[test]
fn a_file_from_each_sound() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = song();
    let beat = MusicalTime::BEAT;
    let whole = dir.path().join("whole.wav");
    s.begin_export(export(&s, &whole)).unwrap();
    s.finish_export().unwrap().unwrap();
    let (whole, rate) = read(&whole);
    let tempo = s.document().tempo.clone();
    let at = |t: MusicalTime| tempo.ticks_to_samples(t, rate) as usize;
    let (one, two, four) = (at(beat), at(beat * 2), at(beat * 4));
    let sound = |name: &str, from: i64, until: i64, next: Option<i64>| OneSound {
        name: name.into(),
        from: beat * from,
        until: beat * until,
        next: next.map(|n| beat * n),
    };
    let to = dir.path().join("sounds");
    let sounds = vec![sound("Step", 0, 1, Some(1)), sound("v1.2 Door", 1, 2, Some(3)), sound("step", 3, 8, None)];
    let cut = Export { sounds, ..export(&s, &to) };
    let names = |made: &Exported| -> Vec<String> {
        let name = |p: &std::path::PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
        made.paths.iter().map(name).collect()
    };
    s.begin_export(Export { until: beat * 8, ..cut.clone() }).unwrap();
    let made = s.finish_export().unwrap().unwrap();
    assert_eq!(names(&made), ["Step_01.wav", "v1_2 Door.wav", "step_02.wav"]);
    let first = read(&made.paths[0]).0;
    assert_eq!(first[0].len(), one);
    // All but the last of it, which is made to end softly.
    assert!(first[0][..one - 200] == whole[0][..one - 200]);
    assert_eq!(read(&made.paths[1]).0[0].len(), two - one);

    // To where it is over.
    s.begin_export(Export { until: beat * 8, ring_out: true, ..cut.clone() }).unwrap();
    let made = s.finish_export().unwrap().unwrap();
    assert_eq!(read(&made.paths[0]).0[0].len(), one, "the next begins there");
    let last = read(&made.paths[2]).0;
    assert!(last[0].len() < at(beat * 8) - at(beat * 3), "{}", last[0].len());
    assert!(last[0].len() > four - at(beat * 3));

    // Each by itself, and in one channel.
    let each = Export { until: beat * 8, level: HowLoud::Peak(-6.0), level_each: true, mono: true, ..cut };
    s.begin_export(each).unwrap();
    let made = s.finish_export().unwrap().unwrap();
    for (path, m) in made.paths.iter().zip(&made.each) {
        let (sides, _) = read(path);
        assert_eq!(sides.len(), 1);
        let peak = 20.0 * peak(&sides).log10();
        assert!((peak + 6.0).abs() < 0.3, "{path:?} {peak}");
        assert!((m.peak + 6.0).abs() < 0.01);
    }
}
