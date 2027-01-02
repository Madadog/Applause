//! **How fast a sample loop is**: a recording that is a number of beats long and is meant to go
//! round, as the ones people keep folders of are.
//!
//! The file says so itself, if whoever made it wrote that in (the `acid` chunk of a WAV). Else
//! its name does, as in "Funk 98bpm" or "drums_124_Am". Else it is listened to, and is a loop
//! if it has a beat and its length is a number of bars of that. Nothing else is one: a hit, a
//! sound, a whole song are played as they are.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use applause_model::clip::Care;
use applause_model::document::Document;
use applause_model::prefs::Scale;
use applause_time::TempoMap;
use applause_stretch::{stretcher_for, StretchAlgo, Warp};

/// Longer than this, in seconds, is a song and not a loop.
pub const LONGEST: f64 = 60.0;
/// How far its length may be from a whole number of beats, in beats, with its tempo in its name.
const NEAR: f64 = 0.06;
/// And where its tempo was only heard: that has to be bars, and this is of one of them.
const HEARD: f64 = 0.01;

/// What a loop is brought to where it is played or dropped. Nothing else ever is.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Fit {
    /// It stays as it is.
    #[default]
    No,
    /// The song's tempo, at its own pitch.
    Tempo,
    /// That, and the song's key, which this is: see [`crate::ears::into_key`].
    Key(Scale),
}

impl Fit {
    /// By how many semitones the loop in `path` is moved for it.
    pub fn semitones(self, path: &Path, channels: &[&[f32]], rate: f64) -> i32 {
        match self {
            Fit::Key(scale) => crate::ears::into_key(path, channels, rate, scale),
            Fit::No | Fit::Tempo => 0,
        }
    }
}

/// Whether there is nothing in a song yet that goes by its tempo, which nobody has set
/// either: then the first loop is not brought to that, and the song goes as the loop does.
/// Who sings over a beat wants the beat as it is.
pub fn is_free(song: &Document) -> bool {
    let empty = (song.tracks.iter()).all(|t| t.clips.is_empty() && t.audio_clips.is_empty());
    empty && song.tempo == TempoMap::default()
}

/// The tempo a song gets from a loop of `bpm`: a whole number, if what was measured is only
/// a rounded length away from one.
pub fn given(bpm: f64) -> f64 {
    let whole = bpm.round();
    if (bpm / whole - 1.0).abs() < SAME {
        whole
    } else {
        bpm
    }
}

/// Two tempos that are as near as this are one: a few samples in a bar.
pub const SAME: f64 = 1e-4;

/// What a loop that was brought along was before.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Was {
    pub bpm: f64,
    /// The semitones it was moved by.
    pub moved: i32,
}

impl Was {
    /// How it was moved: "up 2 semitones", or nothing for not at all.
    pub fn in_words(self) -> Option<String> {
        let way = if self.moved > 0 { "up" } else { "down" };
        match self.moved.abs() {
            0 => None,
            1 => Some(format!("{way} a semitone")),
            n => Some(format!("{way} {n} semitones")),
        }
    }
}

/// What a loop goes by.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct OwnTempo {
    pub bpm: f64,
    /// How many of its beats there are in it. What comes after them is the last ringing out.
    pub beats: f64,
}

impl OwnTempo {
    /// How long its beats last.
    pub fn seconds(&self) -> f64 {
        self.beats * 60.0 / self.bpm
    }
}

/// The tempo of the recording in `path`: these `channels`, all of it, at so many samples a
/// second. Of twice or half a tempo the one that is nearer to the `song`'s, where there is
/// nothing to say which.
pub fn of(path: &Path, channels: &[&[f32]], rate: f64, song: f64) -> Option<OwnTempo> {
    let frames = channels.first()?.len();
    let seconds = frames as f64 / rate;
    if !(0.2..=LONGEST).contains(&seconds) {
        return None;
    }
    match written(path) {
        Some(Written::Once) => return None,
        Some(Written::Loop(own)) if (own.seconds() / seconds - 1.0).abs() < 0.05 => return Some(own),
        _ => {}
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    if let Some(bpm) = said_tempo(&name) {
        return lasting(bpm, seconds, true);
    }
    if let Some(own) = numbers(&name).find_map(|bpm| lasting(bpm, seconds, false)) {
        return Some(own);
    }
    let mono: Vec<f32> = match channels {
        [one] => one.to_vec(),
        [l, r, ..] => l.iter().zip(*r).map(|(l, r)| (l + r) * 0.5).collect(),
        [] => return None,
    };
    let heard = applause_dsp::beat::beat(&mono, rate as f32)?.bpm;
    let bars = seconds * heard / 240.0;
    let whole = bars.round();
    if whole < 1.0 || (bars - whole).abs() > HEARD * whole.max(1.0) {
        return None;
    }
    let mut own = OwnTempo { bpm: 240.0 * whole / seconds, beats: 4.0 * whole };
    while own.bpm * std::f64::consts::SQRT_2 < song {
        own = OwnTempo { bpm: own.bpm * 2.0, beats: own.beats * 2.0 };
    }
    while own.bpm > song * std::f64::consts::SQRT_2 && own.beats >= 2.0 {
        own = OwnTempo { bpm: own.bpm / 2.0, beats: own.beats / 2.0 };
    }
    Some(own)
}

/// A loop at the `song`'s tempo and so many semitones from its own pitch, as long as its beats
/// are there to the sample, so that it can go round for as long as anybody listens.
pub fn brought_to(channels: &[&[f32]], rate: f64, own: OwnTempo, song: f64, semitones: i32) -> Vec<Vec<f32>> {
    let long = ((own.seconds() * rate).round() as usize).max(1);
    let to = ((own.beats * 60.0 / song * rate).round() as usize).max(1);
    let at = |c: &[f32], i: usize| c.get(i % long).copied().unwrap_or(0.0);
    if long == to && semitones == 0 {
        return channels.iter().map(|c| (0..to).map(|i| at(c, i)).collect()).collect();
    }
    // A little of it before and after, so that where it goes round is like any other place.
    let round = (rate / 4.0) as usize;
    let more: Vec<Vec<f32>> = (channels.iter())
        .map(|c| (0..long + 2 * round).map(|i| at(c, i + long * round.div_ceil(long) - round)).collect())
        .collect();
    let more: Vec<&[f32]> = more.iter().map(|c| &c[..]).collect();
    let by = to as f64 / long as f64;
    let warp = Warp { stretch: by, pitch_semitones: semitones.into() };
    let made = stretcher_for(StretchAlgo::Spectral, Care::default()).render_all(&more, warp, rate as f32);
    let from = (round as f64 * by).round() as usize;
    let cut = |c: Vec<f32>| {
        let at = |i: usize| c.get(i).copied().unwrap_or(0.0);
        // The waves need not be where they were after going round once, so the end goes over
        // into what came before the beginning.
        let over = ((rate * 0.01) as usize).min(from).min(to);
        let join = |i: usize| match (i + over).checked_sub(to) {
            None => at(from + i),
            Some(k) => {
                let part = (k as f32 + 0.5) / over as f32;
                at(from + i) * (1.0 - part) + at(from - over + k) * part
            }
        };
        (0..to).map(join).collect()
    };
    made.into_iter().map(cut).collect()
}

/// A loop of `seconds` at `bpm`, if it is an even number of beats, and where that is `sure` also
/// if it is some bars and what rings on after them.
fn lasting(bpm: f64, seconds: f64, sure: bool) -> Option<OwnTempo> {
    let beats = seconds * bpm / 60.0;
    let whole = beats.round();
    if whole >= 2.0 && whole % 2.0 == 0.0 && (beats - whole).abs() <= NEAR {
        return Some(OwnTempo { bpm, beats: whole });
    }
    let bars = (beats / 4.0).floor();
    (sure && bars >= 1.0).then_some(OwnTempo { bpm, beats: bars * 4.0 })
}

/// The tempo that a name like "Funk Loop 98bpm" or "bpm_124_drums" says.
pub fn said_tempo(name: &str) -> Option<f64> {
    let name = name.to_lowercase();
    let at = name.find("bpm")?;
    let gap = |c: char| matches!(c, ' ' | '_' | '-' | '=' | ':');
    let digits = |c: char| c.is_ascii_digit() || c == '.';
    let before = name[..at].trim_end_matches(gap);
    let before = &before[before.trim_end_matches(digits).len()..];
    let after = name[at + 3..].trim_start_matches(gap);
    let after = &after[..after.len() - after.trim_start_matches(digits).len()];
    let sane = |s: &str| {
        s.trim_matches('.')
            .parse()
            .ok()
            .filter(|bpm| (20.0..=400.0).contains(bpm))
    };
    sane(before).or_else(|| sane(after))
}

/// The numbers in a name that may be a tempo, each by itself between spaces or the like.
fn numbers(name: &str) -> impl Iterator<Item = f64> + '_ {
    let words = name.split(|c: char| !c.is_alphanumeric() && c != '.');
    words.filter_map(|w| w.parse().ok()).filter(|n| (60.0..=200.0).contains(n))
}

enum Written {
    Loop(OwnTempo),
    /// It is to be played once.
    Once,
}

/// What a WAV says of itself.
fn written(path: &Path) -> Option<Written> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut head = [0; 12];
    file.read_exact(&mut head).ok()?;
    if &head[..4] != b"RIFF" || &head[8..] != b"WAVE" {
        return None;
    }
    // A file with more in it than this is not one to go on looking in.
    for _ in 0..64 {
        let mut head = [0; 8];
        file.read_exact(&mut head).ok()?;
        let long = u32::from_le_bytes(head[4..].try_into().ok()?);
        if &head[..4] != b"acid" {
            file.seek(SeekFrom::Current(i64::from(long) + i64::from(long % 2))).ok()?;
            continue;
        }
        let mut said = [0; 24];
        file.read_exact(&mut said).ok()?;
        let whole = |at: usize| u32::from_le_bytes([said[at], said[at + 1], said[at + 2], said[at + 3]]);
        let (flags, beats, bpm) = (whole(0), whole(12), f32::from_bits(whole(20)));
        if flags & 1 != 0 {
            return Some(Written::Once);
        }
        let sane = (1..=4096).contains(&beats) && (20.0..=400.0).contains(&bpm);
        return sane.then_some(Written::Loop(OwnTempo { bpm: bpm.into(), beats: beats.into() }));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// So many seconds of a hit on every beat at `bpm`, harder on the first of four.
    fn drums(bpm: f64, seconds: f64) -> Vec<f32> {
        let rate = 48_000.0;
        let beat = 60.0 / bpm;
        (0..(seconds * rate).round() as usize)
            .map(|i| {
                let t = i as f64 / rate;
                let (n, into) = ((t / beat).floor(), t % beat);
                let loud = if n as i64 % 4 == 0 { 0.9 } else { 0.5 };
                let hz = if n as i64 % 2 == 0 { 60.0 } else { 190.0 };
                (loud * (-30.0 * into).exp() * (into * hz * std::f64::consts::TAU).sin()) as f32
            })
            .collect()
    }

    fn named(name: &str, x: &[f32], song: f64) -> Option<(f64, f64)> {
        of(Path::new(name), &[x], 48_000.0, song).map(|o| ((o.bpm * 100.0).round() / 100.0, o.beats))
    }

    #[test]
    fn a_name_says_it_where_the_length_bears_it_out() {
        let eight = vec![0.0; (48_000.0 * 8.0 * 60.0 / 98.0) as usize];
        assert_eq!(named("Funk 98bpm.wav", &eight, 120.0), Some((98.0, 8.0)));
        assert_eq!(named("drums_98_Am.wav", &eight, 120.0), Some((98.0, 8.0)));
        assert_eq!(named("drums_97_Am.wav", &eight, 120.0), None, "a number of something else");
        // With a tail after two bars, which only a name that is sure of itself may have.
        let tail = vec![0.0; eight.len() + 30_000];
        assert_eq!(named("Funk 98 bpm.wav", &tail, 120.0), Some((98.0, 8.0)));
        assert_eq!(named("drums_98_Am.wav", &tail, 120.0), None);
    }

    #[test]
    fn with_nothing_said_it_is_heard() {
        let two_bars = drums(90.0, 8.0 * 60.0 / 90.0);
        assert_eq!(named("break.wav", &two_bars, 120.0), Some((90.0, 8.0)));
        // Half or twice is as true, and the song decides.
        assert_eq!(named("break.wav", &two_bars, 174.0), Some((180.0, 16.0)));
        let cut = &two_bars[..two_bars.len() - 20_000];
        assert_eq!(named("break.wav", cut, 120.0), None, "it does not go round");
        assert_eq!(named("hit.wav", &drums(90.0, 0.5), 120.0), None);
        let long = drums(120.0, 64.0);
        assert_eq!(named("song 120bpm.wav", &long, 120.0), None);
    }

    #[test]
    fn it_goes_round_at_the_other_tempo_without_a_seam() {
        // Eight beats at 100, of a tone that goes round in them.
        let (rate, hz) = (48_000.0, 240.0);
        let own = OwnTempo { bpm: 100.0, beats: 8.0 };
        let tone = |i: usize| (i as f64 / rate * hz * std::f64::consts::TAU).sin() as f32 * 0.5;
        // And what rings on after them, which is not played.
        let x: Vec<f32> = (0..230_400 + 9_000).map(tone).collect();
        for song in [100.0, 120.0, 87.0] {
            let out = brought_to(&[&x], rate, own, song, 0).remove(0);
            assert_eq!(out.len(), (8.0 * 60.0 / song * rate).round() as usize);
            let round: Vec<f32> = out.iter().chain(&out[..4_800]).copied().collect();
            let steepest = (hz * std::f64::consts::TAU / rate * 0.5) as f32;
            let jump = round.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            assert!(jump < 1.3 * steepest, "{jump} at {song}");
            let up = round.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f64;
            let heard = up / (round.len() as f64 / rate);
            assert!((heard / hz - 1.0).abs() < 0.01, "{heard} Hz at {song}");
        }
    }

    #[test]
    fn what_is_written_in_the_file_goes_before() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Loop 98bpm.wav");
        let x = drums(120.0, 4.0);
        applause_audio_file::write(&path, &x, 48_000).unwrap();
        let plain = std::fs::read(&path).unwrap();
        for (flags, want) in [(2u32, Some((120.0, 8.0))), (1, None)] {
            let mut bytes = plain.clone();
            bytes.extend(b"acid");
            bytes.extend(24u32.to_le_bytes());
            bytes.extend(flags.to_le_bytes());
            bytes.extend([0; 8]);
            bytes.extend(8u32.to_le_bytes());
            bytes.extend([4, 0, 4, 0]);
            bytes.extend(120f32.to_le_bytes());
            std::fs::write(&path, &bytes).unwrap();
            assert_eq!(named(path.to_str().unwrap(), &x, 120.0), want);
        }
    }
}
