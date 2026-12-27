//! **Playing by itself**: of the keys that are down, one after another.
//!
//! While the song plays, the steps are the song's: they fall on its sixteenths
//! or whatever they are set to, however late a hand was. While it stands still
//! they are counted from the first key. A key struck in the first third of a
//! step is heard at once, and any later waits for the next, so that a chord
//! played a little behind the beat does not lose its first note.
//!
//! It only says what is to be struck and let go of, and when, to the sample.
//! The synth does it, with everything a note has: its glide, its place from
//! left to right, a voice of its own to die away in.

use applause_plugin::SongPosition;

use super::fast::chance;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Up,
    Down,
    /// Up and then down, neither end twice.
    UpAndDown,
    /// As the keys went down.
    Played,
    Chance,
}

impl Order {
    pub const ALL: [Self; 5] = [
        Self::Up,
        Self::Down,
        Self::UpAndDown,
        Self::Played,
        Self::Chance,
    ];
    pub const NAMES: [&'static str; 5] = ["Up", "Down", "Up and down", "As played", "Chance"];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0).round() as usize).min(Self::ALL.len() - 1)]
    }
}

/// How long a step can be, in quarter notes.
const STEPS: [(&str, f64); 8] = [
    ("1/32", 0.125),
    ("1/16T", 1.0 / 6.0),
    ("1/16", 0.25),
    ("1/8T", 1.0 / 3.0),
    ("1/8", 0.5),
    ("1/8.", 0.75),
    ("1/4", 1.0),
    ("1/2", 2.0),
];

pub fn names() -> [&'static str; STEPS.len()] {
    STEPS.map(|s| s.0)
}

/// How it is set.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ways {
    pub(super) order: Order,
    /// Quarter notes a step.
    pub(super) step: f64,
    pub(super) octaves: usize,
    /// How much of a step a note is held.
    pub(super) length: f64,
}

pub(super) fn step(v: f32) -> f64 {
    STEPS[(v.max(0.0).round() as usize).min(STEPS.len() - 1)].1
}

#[derive(Clone, Copy, Debug, Default)]
struct Key {
    pitch: u8,
    velocity: f32,
    /// Let go of, and there because the pedal is down.
    up: bool,
}

/// What is to be done now, and when to ask again.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Next {
    pub(super) let_go: Option<u8>,
    pub(super) strike: Option<(u8, f32)>,
    /// Samples until there may be something again.
    pub(super) wait: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Arp {
    /// In the order they went down.
    keys: [Key; 16],
    down: usize,
    /// How many it has played since there was a key.
    taken: usize,
    /// The step it is in, if it has begun.
    step: Option<i64>,
    /// The note it is holding, and until when.
    on: Option<(u8, f64)>,
    /// Where it is, in quarter notes: the song's, or since the first key.
    at: f64,
    /// Where the song says it is in this block: from which sample, where, and
    /// how fast.
    marks: [(u32, f64, f64); 8],
    count: usize,
}

impl Arp {
    pub(super) fn press(&mut self, pitch: u8, velocity: f32) {
        if self.down == 0 {
            (self.taken, self.step, self.at) = (0, None, 0.0);
        }
        self.remove(|k| k.pitch == pitch);
        if self.down == self.keys.len() {
            self.keys.copy_within(1.., 0);
            self.down -= 1;
        }
        self.keys[self.down] = Key {
            pitch,
            velocity,
            up: false,
        };
        self.down += 1;
    }

    pub(super) fn lift(&mut self, pitch: u8, pedal: bool) {
        match pedal {
            true => {
                for k in &mut self.keys[..self.down] {
                    k.up |= k.pitch == pitch;
                }
            }
            false => self.remove(|k| k.pitch == pitch),
        }
    }

    pub(super) fn pedal_up(&mut self) {
        self.remove(|k| k.up);
    }

    fn remove(&mut self, which: impl Fn(&Key) -> bool) {
        let mut left = 0;
        for k in 0..self.down {
            if !which(&self.keys[k]) {
                self.keys[left] = self.keys[k];
                left += 1;
            }
        }
        self.down = left;
    }

    /// Nobody plays any more. The note it is holding is let go of by whoever
    /// says so.
    pub(super) fn clear(&mut self) {
        let (marks, count) = (self.marks, self.count);
        *self = Self {
            marks,
            count,
            ..Self::default()
        };
    }

    /// The note it is holding, which it no longer is.
    pub(super) fn drop(&mut self) -> Option<u8> {
        self.step = None;
        self.on.take().map(|(pitch, _)| pitch)
    }

    pub(super) fn song(&mut self, song: &[SongPosition]) {
        self.count = 0;
        for at in song.iter().filter(|at| at.playing).take(self.marks.len()) {
            self.marks[self.count] = (at.frame, at.beat, at.tempo);
            self.count += 1;
        }
    }

    /// The block is over, and what was said about it with it.
    pub(super) fn done(&mut self) {
        self.count = 0;
    }

    /// `n` samples have gone by, at `tempo`.
    pub(super) fn go_on(&mut self, n: usize, tempo: f64, rate: f32) {
        self.at += n as f64 * tempo / 60.0 / f64::from(rate);
    }

    /// What is to happen at sample `frame` of the block. `seed` is a number no
    /// other step has.
    pub(super) fn next(
        &mut self,
        ways: &Ways,
        frame: usize,
        tempo: f64,
        rate: f32,
        seed: u32,
    ) -> Next {
        let mut wait = usize::MAX;
        let mut tempo = tempo;
        for &(from, beat, there) in &self.marks[..self.count] {
            match from as usize <= frame {
                true => {
                    let since = (frame - from as usize) as f64;
                    self.at = beat + since * there / 60.0 / f64::from(rate);
                    tempo = there;
                }
                false => wait = wait.min(from as usize - frame),
            }
        }
        let a_sample = tempo / 60.0 / f64::from(rate);
        // What sums as long as a song come out wrong by, and more.
        let near = 2e-3 * a_sample;
        let samples = |beats: f64| ((beats / a_sample - 1e-3).ceil().max(1.0)) as usize;
        let mut out = Next::default();

        if self.down > 0 {
            let k = ((self.at + near) / ways.step).floor();
            let end = (k + 1.0) * ways.step;
            if self.step != Some(k as i64) {
                let late = self.at / ways.step - k;
                if self.step.is_some() || late < 1.0 / 3.0 {
                    out.let_go = self.on.take().map(|(pitch, _)| pitch);
                    let (pitch, velocity) = self.pick(ways, seed);
                    out.strike = Some((pitch, velocity));
                    self.taken += 1;
                    let until = (self.at + ways.length * ways.step).min(end);
                    self.on = Some((pitch, until));
                }
                self.step = Some(k as i64);
            }
            wait = wait.min(samples(end - self.at));
        }
        if let Some((pitch, until)) = self.on {
            let left = until - self.at;
            // Further off than a step is long, and the song has jumped.
            if left <= near || left > ways.step + near {
                (out.let_go, self.on) = (Some(pitch), None);
            } else {
                wait = wait.min(samples(left));
            }
        }
        out.wait = wait;
        out
    }

    fn pick(&self, ways: &Ways, seed: u32) -> (u8, f32) {
        let mut keys = self.keys;
        let keys = &mut keys[..self.down];
        if ways.order != Order::Played {
            keys.sort_unstable_by_key(|k| k.pitch);
        }
        let all = keys.len() * ways.octaves.max(1);
        let k = match ways.order {
            Order::Up | Order::Played => self.taken % all,
            Order::Down => all - 1 - self.taken % all,
            Order::UpAndDown => {
                let round = (2 * (all - 1)).max(1);
                let k = self.taken % round;
                k.min(round - k)
            }
            Order::Chance => {
                let x = 0.5 + 0.5 * chance(seed.wrapping_mul(7_919).wrapping_add(13));
                ((x * all as f32) as usize).min(all - 1)
            }
        };
        let key = keys[k % keys.len()];
        let mut pitch = usize::from(key.pitch) + 12 * (k / keys.len());
        while pitch > 127 {
            pitch -= 12;
        }
        (pitch as u8, key.velocity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn ways(order: Order, octaves: usize) -> Ways {
        Ways {
            order,
            step: 0.25,
            octaves,
            length: 0.5,
        }
    }

    /// What is struck, and at which sample, over `n` samples of a second or so.
    fn played(a: &mut Arp, w: &Ways, n: usize) -> Vec<(usize, u8)> {
        let (mut out, mut at) = (Vec::new(), 0);
        while at < n {
            let next = a.next(w, 0, 120.0, RATE, out.len() as u32);
            out.extend(next.strike.map(|(pitch, _)| (at, pitch)));
            let to = next.wait.min(n - at);
            a.go_on(to, 120.0, RATE);
            at += to;
        }
        out
    }

    #[test]
    fn the_keys_come_in_order_on_every_step() {
        let of = |order, octaves| {
            let mut a = Arp::default();
            for pitch in [64, 60, 67] {
                a.press(pitch, 0.5);
            }
            let all = played(&mut a, &ways(order, octaves), 48_000);
            assert_eq!(all.len(), 8);
            for (k, (at, _)) in all.iter().enumerate() {
                assert_eq!(*at, k * 6_000);
            }
            all.iter().map(|x| x.1).collect::<Vec<_>>()
        };
        assert_eq!(of(Order::Up, 1), [60, 64, 67, 60, 64, 67, 60, 64]);
        assert_eq!(of(Order::Up, 2), [60, 64, 67, 72, 76, 79, 60, 64]);
        assert_eq!(of(Order::Down, 1), [67, 64, 60, 67, 64, 60, 67, 64]);
        assert_eq!(of(Order::UpAndDown, 1), [60, 64, 67, 64, 60, 64, 67, 64]);
        assert_eq!(of(Order::Played, 1), [64, 60, 67, 64, 60, 67, 64, 60]);
        let by_chance = of(Order::Chance, 2);
        assert!(by_chance.iter().any(|p| *p != by_chance[0]));
    }

    #[test]
    fn one_key_and_the_highest_there_is_are_no_trouble() {
        let mut a = Arp::default();
        a.press(127, 1.0);
        for order in Order::ALL {
            for (_, pitch) in played(&mut a, &ways(order, 4), 24_000) {
                assert_eq!(pitch, 127 - 12 * ((127 - pitch) / 12));
            }
        }
    }

    #[test]
    fn a_key_is_heard_at_once_early_in_a_step_and_waits_later_in_one() {
        // Quarter notes into the song, and samples until the first note: steps
        // are a quarter of one, which is 6000 samples.
        for (beat, after) in [(0.0, 0), (4.05, 0), (4.10, 3_600), (4.24, 240)] {
            let mut a = Arp::default();
            a.marks[0] = (0, beat, 120.0);
            a.count = 1;
            a.press(60, 1.0);
            let mut frame = 0;
            loop {
                let next = a.next(&ways(Order::Up, 1), frame, 120.0, RATE, 0);
                if next.strike.is_some() {
                    break;
                }
                frame += next.wait;
            }
            assert!(frame.abs_diff(after) <= 1, "at {beat}: {frame}");
        }
    }

    #[test]
    fn a_pedal_holds_the_chord_and_letting_go_ends_it() {
        let mut a = Arp::default();
        let w = ways(Order::Up, 1);
        a.press(60, 1.0);
        a.press(64, 1.0);
        a.lift(60, true);
        a.lift(64, true);
        assert_eq!(played(&mut a, &w, 11_000).len(), 2);
        a.pedal_up();
        assert_eq!(played(&mut a, &w, 48_000).len(), 0);
        assert!(a.on.is_none(), "the last one was let go of");
    }
}
