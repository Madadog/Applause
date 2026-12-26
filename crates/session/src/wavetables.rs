//! **A wavetable out of a file, and into one**: a WAV that is one already, as
//! other programs save them, or any recording with a pitch, for an oscillator of
//! the wavetable synth ([`applause_dsp::wavetable::own::recording`]).
//!
//! What is made of it goes into the synth's state; the file is not needed
//! again.

use std::path::Path;

use applause_dsp::wavetable::own::recording::{self, How};
use applause_dsp::wavetable::own::Table;

/// The longest recording that is read, in samples: a minute and a half at
/// 48 kHz, and of no use to a table long before that.
const LONGEST: usize = 1 << 22;

/// The table in the file at `path`, called what the file is.
pub fn from_file(path: &Path, how: How) -> Result<Table, String> {
    let name = |s: Option<&std::ffi::OsStr>| s.map(|s| s.to_string_lossy().into_owned());
    let file = name(path.file_name()).unwrap_or_else(|| path.display().to_string());
    let (mut sound, rate) =
        applause_audio_file::read_mono(path).map_err(|e| format!("{file}: {e}"))?;
    sound.truncate(LONGEST);
    // Only the file itself says how long a frame of it is.
    let says = std::fs::read(path)
        .ok()
        .and_then(|b| recording::frame_in(&b));
    let called = name(path.file_stem()).unwrap_or_default();
    recording::table(&called, &sound, rate as f32, says, how)
        .ok_or_else(|| format!("{file}: there is no sound in it to make a table of"))
}

/// Write `table` to `path`: 2048 samples to a frame, and a mark that says so.
pub fn to_file(path: &Path, table: &Table) -> Result<(), String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    std::fs::write(path, recording::wav(table)).map_err(|e| format!("{name}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_dsp::wavetable::own::{waves, Between, Wave, LONG};

    #[test]
    fn a_table_goes_into_a_file_and_comes_out_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Four waves.wav");
        let all = (0..4).map(|k| Wave::of(&waves::plain(k)));
        let mut table = Table::new("Four waves", all.collect());
        table.spread(10);
        table.between = Between::Harmonics;
        to_file(&path, &table).unwrap();
        for how in [How::Best, How::Fixed(LONG)] {
            let back = from_file(&path, how).unwrap();
            assert_eq!(
                (back.long, back.keys.len()),
                (10, 10),
                "each is a frame now"
            );
            assert_eq!(back.name, "Four waves");
            // What comes between can be higher than a wave can be kept, and then
            // all of them are softer by as much.
            let high = (0..10).map(|at| waves::highest(&table.wave(at)));
            let most = high.fold(1.0, f32::max);
            for at in 0..10 {
                let (a, b) = (table.wave(at), back.wave(at));
                let far = a.iter().zip(&b).map(|(a, b)| (a / most - b).abs());
                let far = far.fold(0.0, f32::max);
                assert!(far < 1e-4, "frame {at}: {far}");
            }
        }
    }

    #[test]
    fn a_recording_is_cut_by_its_pitch_and_what_is_none_is_said_to_be_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.wav");
        let turn = |k: usize| std::f32::consts::TAU * 196.0 * k as f32 / 44_100.0;
        let note: Vec<f32> = (0..44_100)
            .map(|k| 0.4 * turn(k).sin() + 0.2 * (3.0 * turn(k)).sin())
            .collect();
        applause_audio_file::write(&path, &note, 44_100).unwrap();
        let table = from_file(&path, How::Pitch(16)).unwrap();
        assert_eq!(table.long, 16);
        let level = |k: usize| {
            let [c, s] = table.frame(8)[k - 1];
            c.hypot(s)
        };
        assert!((level(3) / level(1) - 0.5).abs() < 0.03, "{}", level(3));
        assert!(level(2) < 0.02 * level(1));

        let quiet = dir.path().join("quiet.wav");
        applause_audio_file::write(&quiet, &vec![0.0; 22_050], 44_100).unwrap();
        assert!(from_file(&quiet, How::Best).is_err());
        assert!(from_file(&dir.path().join("none.wav"), How::Best).is_err());
        std::fs::write(&quiet, b"RIFFnothing").unwrap();
        assert!(from_file(&quiet, How::Best).is_err());
    }
}
