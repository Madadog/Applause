//! **How fast an LFO goes**: so many times a second, in time with the song, or
//! so many times as fast as the note. The last two of these make it a tone.

/// What its rate is of: a number of its own, the song's beat, or the note.
pub const SYNCS: [&str; 3] = ["Free", "Song", "Note"];
pub const SONG: f32 = 1.0;
pub const NOTE: f32 = 2.0;
/// The most it goes round in a second by itself.
pub const FASTEST: f32 = 1_000.0;
/// From here on, in turns a second, what it moves follows every sample of it.
/// Under this there are eighty ticks of sixteen samples to a turn, and a line
/// from one to the next is as good.
pub const QUICK: f32 = 40.0;

/// How many times the note's frequency it can go: parts of it, and after those
/// one to sixteen times.
const PARTS: [(f32, &str); 3] = [(0.125, "⅛"), (0.25, "¼"), (0.5, "½")];
const TIMES: usize = 16;
/// The choice that is once the note's frequency.
pub const ONCE: f32 = PARTS.len() as f32;

/// How many times it is at choice `v`.
pub fn ratio(v: f32) -> f32 {
    let k = v.max(0.0) as usize;
    match PARTS.get(k) {
        Some((ratio, _)) => *ratio,
        None => (k - PARTS.len() + 1).min(TIMES) as f32,
    }
}

/// The names of them all, as a choice wants them.
pub fn ratio_names() -> Vec<String> {
    let parts = PARTS.iter().map(|(_, name)| (*name).to_owned());
    parts.chain((1..=TIMES).map(|k| k.to_string())).collect()
}
