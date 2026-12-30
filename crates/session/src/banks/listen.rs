//! What is in a bank, to be heard before it is used: an instrument by a few
//! notes that suit it, and a recording that goes round for long enough to hear
//! that it does.

use std::io;

use applause_audio_file::soundfont::{Preset, Sound, SoundFont};
use applause_audio_file::WavReader;
use applause_time::MusicalTime;

use crate::preview::{Phrase, PhraseNote};

/// How long a recording that goes round is held, in seconds, and how much of
/// that is the end of it fading.
const HELD: f64 = 3.0;
const FADE: f64 = 0.5;
/// However late it comes to its turn, that is heard for so long.
const ROUND: f64 = 1.5;

/// An instrument of fewer keys than this has a sound on each, and is heard by
/// them one after the other.
const FEW: usize = 12;

const VELOCITY: f32 = 0.8;

/// A kick, a snare and a hat, and the half beats they are on.
const BEAT: [(u8, &[u32]); 3] = [
    (36, &[0, 5]),
    (38, &[2, 6]),
    (42, &[0, 1, 2, 3, 4, 5, 6, 7]),
];

/// A bar of notes for an instrument: a chord spread out where most of its
/// recordings are, or a beat of drums.
pub(crate) fn tune(font: &SoundFont, at: usize) -> Phrase {
    let preset: &Preset = &font.presets[at];
    let layers = font.layers(at);
    let has = |key: u8| {
        let mut all = layers.iter();
        all.any(|l| (l.keys[0]..=l.keys[1]).contains(&key))
    };
    let keys: Vec<u8> = (0..128).filter(|k| has(*k)).collect();
    let beat = || {
        let one = |(key, times): &(u8, &[u32])| {
            let key = *key;
            let hits = times.iter().map(move |t| note(key, *t, 1));
            hits.collect::<Vec<_>>()
        };
        let there = BEAT.iter().filter(|(key, _)| has(*key));
        there.flat_map(one).collect::<Vec<_>>()
    };
    let mut roots: Vec<u8> = layers.iter().map(|l| l.root).collect();
    roots.sort_unstable();
    let middle = roots.get(roots.len() / 2).copied().unwrap_or(60);
    let notes = match preset.is_drums() {
        true if BEAT.iter().any(|(key, _)| has(*key)) => beat(),
        false if keys.len() >= FEW => chord(&keys, middle),
        _ => one_by_one(&keys),
    };
    Phrase {
        notes,
        len: MusicalTime::BEAT * 4,
        // They are keys of the bank, whatever sounds on them.
        drums: false,
    }
}

/// From one half beat, for some.
fn note(pitch: u8, from: u32, long: u32) -> PhraseNote {
    let half = |n: u32| MusicalTime(MusicalTime::BEAT.0 / 2 * i64::from(n));
    PhraseNote {
        pitch,
        velocity: VELOCITY,
        start: half(from),
        len: half(long),
        channel: 0,
    }
}

/// A major chord from the bottom up, each note held to the end of the bar. A
/// low one would growl, and is played one note at a time.
fn chord(keys: &[u8], middle: u8) -> Vec<PhraseNote> {
    /// Under the C below middle C.
    const LOW: u8 = 48;
    let tonic = (middle.saturating_add(6) / 12 * 12).clamp(24, 96);
    let nearest = |key: u8| keys.iter().copied().min_by_key(|k| k.abs_diff(key));
    let steps = [0, 4, 7, 12].iter().enumerate();
    steps
        .filter_map(|(i, step)| {
            let i = i as u32;
            let long = match tonic < LOW && i < 3 {
                true => 1,
                false => 8 - i,
            };
            Some(note(nearest(tonic + step)?, i, long))
        })
        .collect()
}

/// Up to eight of them, from all over.
fn one_by_one(keys: &[u8]) -> Vec<PhraseNote> {
    let some = keys.len().min(8);
    let long = 8 / some.max(1) as u32;
    (0..some)
        .map(|i| note(keys[i * keys.len() / some], i as u32 * long, long))
        .collect()
}

/// A recording of a bank as it is heard before it is used.
pub(crate) struct Held {
    pub channels: Vec<Vec<f32>>,
    pub rate: u32,
    /// How long the recording is by itself.
    pub seconds: f64,
    /// Where it goes round, in shares of that.
    pub turn: Option<(f32, f32)>,
}

pub(crate) fn held(font: &SoundFont, sound: Sound) -> io::Result<Held> {
    let mut wav = WavReader::new(io::Cursor::new(font.wav(sound)?))?;
    let info = wav.info();
    let mut channels = wav.read(0, info.frames as usize)?;
    let looped = font.marks(sound).loops.first().map(|l| (l.from, l.to));
    let turn = looped.filter(|(from, to)| from < to && *to <= info.frames);
    if let Some((from, to)) = turn {
        let rate = f64::from(info.sample_rate);
        let long = (from as f64 / rate + ROUND).max(HELD);
        for c in &mut channels {
            go_round(c, (from as usize, to as usize), (long * rate) as usize);
            fade(c, (FADE * rate) as usize);
        }
    }
    let share = |at: u64| at as f32 / info.frames.max(1) as f32;
    Ok(Held {
        channels,
        rate: info.sample_rate,
        seconds: info.seconds(),
        turn: turn.map(|(from, to)| (share(from), share(to))),
    })
}

fn go_round(c: &mut Vec<f32>, (from, to): (usize, usize), long: usize) {
    c.truncate(to);
    let round = to - from;
    while c.len() < long {
        c.push(c[c.len() - round]);
    }
}

fn fade(c: &mut [f32], over: usize) {
    let over = over.min(c.len());
    let from = c.len() - over;
    for (i, s) in c[from..].iter_mut().enumerate() {
        *s *= 1.0 - i as f32 / over as f32;
    }
}
