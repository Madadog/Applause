//! **Notes of a recording sung at another pitch**, each by as much as somebody says:
//! the corrector's voice ([`super::tuner`]) without its own idea of where to go.
//!
//! Only what lies about those notes is made again. The rest is the recording itself,
//! and the one goes over into the other where the voice is at its own pitch anyway.

use super::ear::Ear;
use super::params::{Character, Settings};
use super::tuner::{look, render, standard};

/// A note of a recording, and what is done to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    /// From when to when, in samples.
    pub from: i64,
    pub to: i64,
    /// Semitones up or down.
    pub by: f32,
    /// How much of its wavering is taken out, 0 to 1.
    pub steady: f32,
}

/// How long the voice takes from one note to the next, in seconds.
const SLIDE: f32 = 0.05;
/// How much about a note is made again with it, and over how much of that it goes over
/// into the recording.
const ABOUT: f32 = 0.16;
const OVER: f32 = 0.05;

/// Where the voice is to go, as the corrector asks it.
pub(super) struct Hand {
    notes: Vec<(Note, f32)>,
    slide: f32,
}

impl Hand {
    /// How far from `note`, heard at `t`, it is to be.
    pub(super) fn off(&self, t: i64, note: f32) -> f32 {
        let of = |(n, middle): &(Note, f32)| {
            let here = self.here(n, t);
            // What is a long way off is an octave heard wrongly, or another note.
            let wavers = Some(middle - note).filter(|w| w.abs() < 3.0);
            here * (n.by + n.steady * wavers.unwrap_or(0.0))
        };
        self.notes.iter().map(of).sum()
    }

    /// How much of `t` is that note's: all, none, or some on the way in and out.
    fn here(&self, n: &Note, t: i64) -> f32 {
        // A short one is there at once, or it would be over before it got anywhere.
        let slide = self.slide.min(0.5 * (n.to - n.from) as f32).max(1.0);
        let part = |x: i64| {
            let x = (x as f32 / slide + 0.5).clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        part(t - n.from) * part(n.to - t)
    }

    /// Whether it has a say at `t`, be it that the voice is right already.
    pub(super) fn holds(&self, t: i64) -> bool {
        self.notes.iter().any(|(n, _)| self.here(n, t) > 0.0)
    }
}

/// The pitch of `sound` at every so many samples, as MIDI counts, and NaN where there is
/// none; and how many that is.
pub fn line(sound: &[f32], rate: f32) -> (Vec<f32>, usize) {
    let look = look(rate, false);
    let hop = look / 4;
    let set = standard();
    let mut ear = Ear::new(rate, look, hop);
    ear.set_range(set.range[0], set.range[1]);
    let mut out = Vec::with_capacity(sound.len() / hop + 1);
    let mut room = vec![0.0; hop];
    let beats = (sound.len() + look).div_ceil(hop);
    for k in 0..beats {
        let from = k * hop;
        room.fill(0.0);
        if let Some(here) = sound.get(from..sound.len().min(from + hop)) {
            room[..here.len()].copy_from_slice(here);
        }
        ear.hear(from as i64, &room);
        let t = (from + hop) as i64 - look as i64;
        let heard = ear.listen(t);
        if t >= 0 {
            out.push(match heard.voiced {
                true => 69.0 + 12.0 * (heard.hz[1] / set.reference).log2(),
                false => f32::NAN,
            });
        }
    }
    (out, hop)
}

/// The middle of what `line` has from one sample to another.
pub fn middle((line, hop): (&[f32], usize), from: i64, to: i64) -> Option<f32> {
    let at = |x: i64| (x.max(0) as usize / hop).min(line.len());
    let mut here: Vec<f32> = line[at(from)..at(to).max(at(from))].to_vec();
    here.retain(|x| x.is_finite());
    here.sort_by(f32::total_cmp);
    here.get(here.len() / 2).copied()
}

/// What was made of the same recording before, and with which notes.
pub type Before<'a> = (&'a [Note], &'a [&'a [f32]]);

/// `sides` with `notes` sung as they say. As long as it was, and the very same where
/// none of them is near. What `before` has is not made again: it goes phrase by phrase.
pub fn sung(
    sides: &[&[f32]],
    rate: f32,
    notes: &[Note],
    before: Option<Before<'_>>,
) -> Vec<Vec<f32>> {
    let mut out: Vec<Vec<f32>> = sides.iter().map(|s| s.to_vec()).collect();
    let long = sides.iter().map(|s| s.len()).min().unwrap_or(0) as i64;
    let (about, over) = ((ABOUT * rate) as i64, (OVER * rate) as i64);
    let had = before.filter(|(_, x)| x.len() == sides.len() && x.iter().all(|x| x.len() as i64 == long));
    let had = had.map(|(notes, x)| (phrases(notes, about), x));
    let set = standard();
    for these in phrases(notes, about) {
        let first = these[0].from;
        let until = these.iter().map(|n| n.to).max().unwrap_or(first);
        // The corrector wants to have heard a little before it.
        let begin = (first - 3 * about).clamp(0, long);
        let end = (until + about).clamp(begin, long);
        let starts = (first - about).clamp(0, end);
        if let Some((_, x)) = had.as_ref().filter(|(had, _)| had.contains(&these)) {
            let here = starts as usize..end as usize;
            for (out, x) in out.iter_mut().zip(*x) {
                out[here.clone()].copy_from_slice(&x[here.clone()]);
            }
            continue;
        }
        let here: Vec<&[f32]> = sides.iter().map(|s| &s[begin as usize..end as usize]).collect();
        let mono: Vec<f32> = match here[..] {
            [one] => one.to_vec(),
            [a, b, ..] => a.iter().zip(b).map(|(a, b)| 0.5 * (a + b)).collect(),
            [] => return out,
        };
        let (line, hop) = line(&mono, rate);
        let of = |n: &Note| {
            let n = Note { from: n.from - begin, to: n.to - begin, ..*n };
            Some((n, middle((&line, hop), n.from, n.to)?))
        };
        let hand = Hand { notes: these.iter().filter_map(of).collect(), slide: SLIDE * rate };
        let made = render(&here, rate, &set, hand);
        for (out, made) in out.iter_mut().zip(made) {
            for t in starts..end {
                let (k, t) = (t as usize, t - begin);
                // At an end of the recording there is nothing to go over into.
                let rise = if starts == 0 { 1.0 } else { (t + begin - starts) as f32 / over as f32 };
                let fall = if end == long { 1.0 } else { (end - begin - t) as f32 / over as f32 };
                let w = rise.min(fall).clamp(0.0, 1.0);
                out[k] += (made[t as usize] - out[k]) * w;
            }
        }
    }
    out
}

/// Those of `notes` that do anything, in order; those that are near enough to one another
/// to be made in one go are together.
fn phrases(notes: &[Note], about: i64) -> Vec<Vec<Note>> {
    let mut notes: Vec<Note> = notes.to_vec();
    notes.retain(|n| n.to > n.from && (n.by != 0.0 || n.steady != 0.0));
    notes.sort_by_key(|n| n.from);
    let mut out: Vec<Vec<Note>> = Vec::new();
    let mut until = i64::MIN;
    for n in notes {
        match out.last_mut().filter(|_| n.from - until <= 2 * about) {
            Some(last) => last.push(n),
            None => out.push(vec![n]),
        }
        until = until.max(n.to);
    }
    out
}

/// What is heard in the recording of a voice: its pitch all the way, and its notes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Voice {
    /// The pitch every `step` seconds, as MIDI counts, and NaN where there is none.
    pub line: Vec<f32>,
    pub step: f64,
    pub notes: Vec<Heard>,
}

impl Voice {
    /// The pitch in the middle of all that there is between two moments, in seconds.
    pub fn middle(&self, from: f64, to: f64) -> Option<f32> {
        let place = |at: f64| (at / self.step).round() as i64;
        middle((&self.line, 1), place(from), place(to))
    }
}

/// A note of it, in seconds, and the pitch in the middle of all that it goes through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub from: f64,
    pub to: f64,
    pub pitch: f32,
}

pub fn voice(sides: &[&[f32]], rate: f32) -> Voice {
    let (Some(l), Some(r)) = (sides.first(), sides.last()) else {
        return Voice::default();
    };
    let mono: Vec<f32> = l.iter().zip(*r).map(|(l, r)| 0.5 * (l + r)).collect();
    let (line, hop) = line(&mono, rate);
    let place = |at: f64| (at * f64::from(rate)).round() as i64;
    let of = |n: &crate::written::Sung| {
        let middle = middle((&line, hop), place(n.from), place(n.to))?;
        // Where the two ears do not agree, nothing could be done to it.
        let (from, to) = (n.from, n.to);
        ((middle - f32::from(n.key)).abs() < 2.0).then_some(Heard { from, to, pitch: middle })
    };
    let mut notes: Vec<Heard> = Vec::new();
    for n in crate::written::melody(l, r, rate).notes.iter().filter_map(of) {
        // A wave of a vibrato that came nearer to the next key is no note of its own.
        match notes.last_mut().filter(|last| is_one(last, &n)) {
            Some(last) => {
                last.to = n.to;
                last.pitch = middle((&line, hop), place(last.from), place(n.to)).unwrap_or(last.pitch);
            }
            None => notes.push(n),
        }
    }
    let step = hop as f64 / f64::from(rate);
    let notes = with_short_ones(&line, step, notes);
    Voice { line, step, notes }
}

/// Shorter than this, in seconds, what has a pitch is no note of its own.
const BLIP: f64 = 0.02;
/// Shorter than this, it is on the way to a note, if there is one so near.
const WAY: f64 = 0.04;
const BESIDE: f64 = 0.03;
/// The pitch is somewhere else once it is this far from where the note is, in semitones,
/// for so many points.
const AWAY: f32 = 0.8;
const POINTS: usize = 3;

/// `notes`, with one wherever else `line` has a pitch. The melody is heard as somebody
/// would write it down, without what is over in a moment; but what is seen here can be
/// put right.
fn with_short_ones(line: &[f32], step: f64, mut notes: Vec<Heard>) -> Vec<Heard> {
    let melody = notes.len();
    for (from, to) in left_over(line, step, &notes) {
        let Some(pitch) = middle((line, 1), from as i64, to as i64) else {
            continue;
        };
        let new = Heard { from: from as f64 * step, to: to as f64 * step, pitch };
        // The beginning or the end of the note beside it, if that is about as high: the
        // voice in a consonant, or the way from one note to the next.
        let long = new.to - new.from;
        // Of the quick ones found here each may be a note, so they are not put together.
        let far = |k: usize| match long {
            x if x < WAY => 3.0,
            x if x < PIECE && k < melody => 1.5,
            _ => 0.0,
        };
        let apart = |n: &Heard| (new.from - n.to).max(n.from - new.to);
        let off = |n: &Heard| (n.pitch - pitch).abs();
        let of = (notes.iter().enumerate())
            .filter(|(k, n)| apart(n) < BESIDE && off(n) < far(*k))
            .min_by(|(_, a), (_, b)| off(a).total_cmp(&off(b)))
            .map(|(k, _)| k);
        match of {
            Some(k) => {
                let n = &mut notes[k];
                (n.from, n.to) = (n.from.min(new.from), n.to.max(new.to));
                let place = |at: f64| (at / step).round() as i64;
                n.pitch = middle((line, 1), place(n.from), place(n.to)).unwrap_or(n.pitch);
            }
            None if long >= BLIP => notes.push(new),
            None => {}
        }
    }
    notes.sort_by(|a, b| a.from.total_cmp(&b.from));
    notes
}

/// The stretches of `line` that have a pitch and are in none of `notes`, cut where it
/// goes to another one.
fn left_over(line: &[f32], step: f64, notes: &[Heard]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut notes = notes.iter().peekable();
    // Where the stretch began, its pitches added up, and for how long it has been away.
    let mut now: Option<(usize, f32)> = None;
    let mut away = 0;
    for (k, pitch) in line.iter().enumerate() {
        let at = (k as f64 + 0.5) * step;
        while notes.next_if(|n| n.to <= at).is_some() {}
        if pitch.is_nan() || notes.peek().is_some_and(|n| n.from <= at) {
            out.extend(now.take().map(|(from, _)| (from, k)));
            away = 0;
            continue;
        }
        let Some((from, sum)) = &mut now else {
            now = Some((k, *pitch));
            continue;
        };
        let so_far = k - *from - away;
        if (pitch - *sum / so_far as f32).abs() < AWAY {
            *sum += *pitch + away as f32 * *pitch;
            away = 0;
            continue;
        }
        away += 1;
        if away == POINTS {
            let cut = k + 1 - POINTS;
            out.push((*from, cut));
            now = Some((cut, line[cut..=k].iter().sum()));
            away = 0;
        }
    }
    out.extend(now.map(|(from, _)| (from, line.len())));
    out
}

/// Shorter than this, in seconds, a note may be a piece of the one beside it.
const PIECE: f64 = 0.12;

fn is_one(a: &Heard, b: &Heard) -> bool {
    let short = (a.to - a.from).min(b.to - b.from) < PIECE;
    short && b.from - a.to < 0.02 && (a.pitch - b.pitch).abs() < 0.8
}

/// As the corrector is out of the box, but that its voice keeps its throat.
pub(super) fn plain(mut set: Settings) -> Settings {
    set.harmony.iter_mut().for_each(|h| h.gain = [0.0; 2]);
    (set.breath, set.transpose) = (0.0, 0.0);
    set.character = Character::Modern;
    set
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const RATE: f32 = 48_000.0;

    /// A voice of ten harmonics at `note`, as far as its waver goes.
    fn voice(seconds: f32, note: impl Fn(f32) -> f32) -> Vec<f32> {
        let mut turn = 0.0f32;
        (0..(seconds * RATE) as usize)
            .map(|k| {
                let hz = 440.0 * 2f32.powf((note(k as f32 / RATE) - 69.0) / 12.0);
                turn = (turn + hz / RATE).fract();
                (1..11).map(|h| (TAU * turn * h as f32).sin() / h as f32).sum::<f32>() * 0.2
            })
            .collect()
    }

    fn at(x: &[f32], from: f32, to: f32) -> f32 {
        let (line, hop) = line(x, RATE);
        middle((&line, hop), (from * RATE) as i64, (to * RATE) as i64).expect("it is a voice")
    }

    fn note(from: f32, to: f32, by: f32, steady: f32) -> Note {
        Note { from: (from * RATE) as i64, to: (to * RATE) as i64, by, steady }
    }

    #[test]
    fn one_note_goes_where_it_is_put_and_the_rest_is_the_recording() {
        let x = voice(4.0, |t| if t < 2.0 { 57.3 } else { 60.0 });
        let made = sung(&[&x], RATE, &[note(1.0, 2.0, -0.3, 0.0)], None).remove(0);
        assert_eq!(made.len(), x.len());
        assert!((at(&made, 1.1, 1.9) - 57.0).abs() < 0.05, "{}", at(&made, 1.1, 1.9));
        assert!((at(&made, 2.1, 3.0) - 60.0).abs() < 0.03);
        let same = |from: f32, to: f32| {
            let r = (from * RATE) as usize..(to * RATE) as usize;
            made[r.clone()] == x[r]
        };
        assert!(same(0.0, 0.8) && same(2.2, 4.0) && !same(1.0, 2.0));
        // As loud as it was all the way, where it goes over too.
        let loud = |x: &[f32]| (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt();
        for (k, (a, b)) in made.chunks(1920).zip(x.chunks(1920)).enumerate() {
            let off = 20.0 * (loud(a) / loud(b)).log10();
            assert!(off.abs() < 1.5, "{off} dB at {} s", k as f32 * 0.04);
        }
    }

    #[test]
    fn wavering_is_taken_out_by_as_much_as_is_asked() {
        let x = voice(3.0, |t| 62.0 + 0.5 * (TAU * 5.0 * t).sin());
        let width = |x: &[f32]| {
            let (line, hop) = line(x, RATE);
            let of = |t: f32| (t * RATE) as usize / hop;
            let here = &line[of(0.8)..of(2.2)];
            let most = here.iter().copied().fold(f32::MIN, f32::max);
            most - here.iter().copied().fold(f32::MAX, f32::min)
        };
        let of = |steady| width(&sung(&[&x], RATE, &[note(0.5, 2.5, 0.0, steady)], None).remove(0));
        assert!((width(&x) - 1.0).abs() < 0.1, "{}", width(&x));
        assert!(of(1.0) < 0.15, "{}", of(1.0));
        assert!((of(0.5) - 0.5).abs() < 0.12, "{}", of(0.5));
    }

    #[test]
    fn silence_and_the_ends_are_no_trouble() {
        let quiet = vec![0.0; 9000];
        assert_eq!(sung(&[&quiet, &quiet], RATE, &[note(-1.0, 9.0, 3.0, 1.0)], None)[1], quiet);
        let x = voice(0.5, |_| 60.0);
        let made = sung(&[&x], RATE, &[note(0.0, 0.5, 2.0, 0.0)], None).remove(0);
        assert!((at(&made, 0.1, 0.4) - 62.0).abs() < 0.05);
        assert!(sung(&[], RATE, &[], None).is_empty());
    }

    #[test]
    fn what_was_made_before_is_taken_from_there() {
        let x = voice(5.0, |_| 60.0);
        let notes = [note(0.5, 1.0, 1.0, 0.0), note(3.0, 3.5, 2.0, 0.0)];
        let had = sung(&[&x], RATE, &notes, None).remove(0);
        let then = [notes[0], Note { by: -1.0, ..notes[1] }];
        let again = sung(&[&x], RATE, &then, Some((&notes, &[&had]))).remove(0);
        assert!(again == sung(&[&x], RATE, &then, None).remove(0));
        // Taken, and not made: a mark left in it is there again.
        let mut had = had;
        had[30_000] = 9.0;
        let marked = sung(&[&x], RATE, &then, Some((&notes, &[&had]))).remove(0);
        assert_eq!(marked[30_000], 9.0);
    }

    /// Wherever a pitch is drawn there is a note to take hold of, however short.
    #[test]
    fn a_short_note_is_a_note_as_well() {
        for long in [0.05f32, 0.07, 0.1] {
            // One on its own in the silence every 0.4 s, and then a run of them.
            let keys = [60.2f32, 64.1, 57.3, 62.0];
            let mut x = Vec::new();
            for key in keys {
                x.extend(voice(long, |_| key));
                x.extend(vec![0.0; (0.4 * RATE) as usize]);
            }
            let alone = x.len() as f64 / f64::from(RATE);
            x.extend(voice(long * 4.0, |t| keys[((t / long) as usize).min(3)]));
            x.extend(vec![0.0; 4800]);
            let heard = super::voice(&[&x], RATE);
            let drawn = heard.line.iter().filter(|p| !p.is_nan()).count();
            let held = (heard.line.iter().enumerate())
                .filter(|(_, p)| !p.is_nan())
                .filter(|(k, _)| {
                    let at = (*k as f64 + 0.5) * heard.step;
                    heard.notes.iter().any(|n| n.from <= at && at < n.to)
                })
                .count();
            println!("{long}: {held} of {drawn}, {:?}", heard.notes);
            let first: Vec<&Heard> = heard.notes.iter().filter(|n| n.from < alone - 0.2).collect();
            assert_eq!(first.len(), 4, "{long}: {first:?}");
            for (n, key) in first.iter().zip(keys) {
                assert!((n.pitch - key).abs() < 0.3, "{long}: {n:?} is {key}");
            }
            let of = |n: &Heard| note(n.from as f32, n.to as f32, 2.0, 0.0);
            let notes: Vec<Note> = first.iter().map(|n| of(n)).collect();
            let made = sung(&[&x], RATE, &notes, None).remove(0);
            for (n, key) in notes.iter().zip(keys) {
                let (line, hop) = line(&made, RATE);
                let now = middle((&line, hop), n.from, n.to).expect("it is still a voice");
                assert!((now - key - 2.0).abs() < 0.35, "{long}: {key} went to {now}");
            }
            assert!(held * 20 >= drawn * 19, "{long}: {held} of {drawn} are in a note");
        }
    }

    #[test]
    fn its_notes_are_heard_with_their_pitch() {
        let x = voice(3.0, |t| if t < 1.5 { 57.3 } else { 62.2 });
        let heard = super::voice(&[&x], RATE);
        assert_eq!(heard.notes.len(), 2, "{:?}", heard.notes);
        for (n, (to, pitch)) in heard.notes.iter().zip([(1.5, 57.3), (3.0, 62.2)]) {
            assert!((n.to - to).abs() < 0.05 && (n.pitch - pitch).abs() < 0.05, "{n:?}");
        }
    }
}
