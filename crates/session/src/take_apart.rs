//! **A sound taken apart for the spectral synth**: a short WAV read, its
//! pitch and harmonics found ([`applause_dsp::spectral::resynth`]), and the
//! result put into the synth's state beside what was drawn.
//!
//! The state keeps what the sound was made of, never the sound: a project
//! with one in it is a few kilobytes more and needs no file beside it.

use std::path::Path;

use applause_dsp::spectral::draw::Drawing;
use applause_dsp::spectral::resynth;

/// The spectral synth's state `old` with the sound at `path` taken apart into
/// it, everything drawn kept as it was.
pub fn into_state(path: &Path, old: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let (samples, rate) =
        applause_audio_file::read_mono(path).map_err(|e| format!("{name}: {e}"))?;
    let sound = resynth::analyse(&samples, rate as f32)
        .ok_or_else(|| format!("{name}: no pitch could be heard in it"))?;
    let mut drawing = old.and_then(Drawing::from_bytes).unwrap_or_default();
    drawing.sound = Some(sound);
    Ok(drawing.to_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_with_a_pitch_is_taken_apart_and_one_without_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let rate = 44_100;
        let tone: Vec<f32> = (0..rate / 2)
            .map(|i| {
                let t = i as f32 / rate as f32;
                (1..=6)
                    .map(|k| (std::f32::consts::TAU * 220.0 * k as f32 * t).sin() / k as f32)
                    .sum::<f32>()
                    * 0.3
            })
            .collect();
        let path = dir.path().join("tone.wav");
        applause_audio_file::write(&path, &tone, rate as u32).unwrap();
        let bytes = into_state(&path, None).unwrap();
        let sound = Drawing::from_bytes(&bytes).unwrap().sound.unwrap();
        assert!((sound.pitch / 220.0 - 1.0).abs() < 0.01, "{}", sound.pitch);
        let quiet = dir.path().join("quiet.wav");
        applause_audio_file::write(&quiet, &vec![0.0; 22_050], rate as u32).unwrap();
        assert!(into_state(&quiet, None).is_err());
        assert!(into_state(&dir.path().join("none.wav"), None).is_err());
    }
}
