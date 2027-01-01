//! **The arpeggiator**: the keys that are held, a note at a time.
//!
//! Its steps are the song's own, so what is held a little early or a little late
//! still comes out in time; the first note of a chord that is only just late is
//! played at once. With the song standing still the first key begins the time.
//!
//! What is played at a step goes by two rows that need not be as long as each
//! other: which of the keys ([`Order`], over so many octaves), and the rhythm,
//! up to sixteen steps each so loud or left out.

use applause_plugin::{NoteEvent, NoteExpr, ParamInfo};

use super::clock::{Clock, Piece};
use super::made::Made;
use super::{chance, rate_names, Style, Values, RATES, SIXTEENTH};

pub mod param {
    pub const RATE: u32 = 0;
    pub const ORDER: u32 = 1;
    pub const OCTAVES: u32 = 2;
    pub const GATE: u32 = 3;
    pub const SWING: u32 = 4;
    pub const HOLD: u32 = 5;
    pub const STARTS: u32 = 6;
    pub const LENGTH: u32 = 7;
    /// The first of [`STEPS`](super::STEPS): how loud, 0 being not at all.
    pub const STEP: u32 = 8;
}

/// Steps a rhythm can have.
pub const STEPS: usize = 16;

/// Keys it can hold.
const KEYS: usize = 32;

/// Half a sample: as far as a step may be from the sample it is on.
const HALF: f64 = 0.5 + 1e-6;

/// How late, in steps, a first note may be and still be played at once.
const LATE: f64 = 0.35;

/// In which order the keys are played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Up,
    Down,
    UpDown,
    DownUp,
    AsPlayed,
    OutsideIn,
    Random,
    Chord,
}

impl Order {
    pub const ALL: [(Order, &str); 8] = [
        (Order::Up, "Up"),
        (Order::Down, "Down"),
        (Order::UpDown, "Up and down"),
        (Order::DownUp, "Down and up"),
        (Order::AsPlayed, "As played"),
        (Order::OutsideIn, "Outside in"),
        (Order::Random, "Random"),
        (Order::Chord, "Chord"),
    ];

    /// Which of `many` is played `at` steps in, for the ones that go by that.
    pub fn which(self, at: usize, many: usize) -> usize {
        let there_and_back = |at: usize| {
            let round = (2 * many).saturating_sub(2).max(1);
            let k = at % round;
            if k < many {
                k
            } else {
                round - k
            }
        };
        match self {
            _ if many == 0 => 0,
            Order::Down => many - 1 - at % many,
            Order::UpDown => there_and_back(at),
            Order::DownUp => many - 1 - there_and_back(at),
            Order::OutsideIn => match at % many {
                k if k % 2 == 0 => k / 2,
                k => many - 1 - k / 2,
            },
            _ => at % many,
        }
    }
}

#[derive(Clone, Copy)]
struct Key {
    pitch: u8,
    channel: u8,
    velocity: f32,
    /// Semitones it is off its key as it begins.
    tune: f32,
    down: bool,
}

/// What the key that goes down on `frame` is off itself, which is told after it
/// does.
fn tune_of<'a>(
    rest: &(impl Iterator<Item = &'a NoteEvent> + Clone),
    frame: u32,
    pitch: u8,
) -> f32 {
    let then = rest.clone().take_while(|e| e.frame() == frame);
    let tune = then.filter_map(|e| match *e {
        NoteEvent::Expression {
            pitch: of,
            which: NoteExpr::Tuning,
            value,
            ..
        } if of == pitch => Some(value),
        _ => None,
    });
    tune.last().unwrap_or(0.0)
}

pub struct Arpeggiator {
    values: Values,
    /// In the order they were pressed.
    keys: Vec<Key>,
    /// The same from the lowest up.
    sorted: Vec<Key>,
    /// Steps since the chord began.
    since: usize,
    /// Where the steps are counted from: the first key, while the song stands.
    origin: f64,
    /// The last step at which there was something to play.
    played: Option<i64>,
    /// The last step there was, and where the song should be by the next block.
    last: Option<i64>,
    /// How long the steps are that those two are counted in.
    counted: f64,
    due: f64,
    was_playing: bool,
    /// A step that is played as soon as everything pressed with it is heard.
    now: Option<(u32, i64)>,
    step: Option<usize>,
}

impl Arpeggiator {
    pub fn new() -> Self {
        let mut infos = vec![
            ParamInfo::choice(param::RATE, "Rate", &rate_names(), SIXTEENTH as f32),
            ParamInfo::choice(param::ORDER, "Order", &Order::ALL.map(|o| o.1), 0.0),
            ParamInfo::stepped(param::OCTAVES, "Octaves", 1.0, 4.0, 1.0),
            ParamInfo::new(param::GATE, "Gate", 5.0, 200.0, 60.0),
            ParamInfo::new(param::SWING, "Swing", 0.0, 100.0, 0.0),
            ParamInfo::choice(param::HOLD, "Hold", &["Off", "On"], 0.0),
            ParamInfo::choice(
                param::STARTS,
                "Starts over",
                &["With each chord", "Every bar", "Never"],
                0.0,
            ),
            ParamInfo::stepped(param::LENGTH, "Rhythm length", 1.0, STEPS as f32, 8.0),
        ];
        infos.extend((0..STEPS as u32).map(|k| {
            ParamInfo::stepped(
                param::STEP + k,
                format!("Step {}", k + 1),
                0.0,
                100.0,
                100.0,
            )
            .in_section("Rhythm")
        }));
        Self {
            values: Values::new(infos),
            keys: Vec::with_capacity(KEYS),
            sorted: Vec::with_capacity(KEYS),
            since: 0,
            origin: 0.0,
            played: None,
            last: None,
            counted: RATES[SIXTEENTH].1,
            due: 0.0,
            was_playing: false,
            now: None,
            step: None,
        }
    }

    fn long(&self) -> f64 {
        RATES[self.values.at(param::RATE).min(RATES.len() - 1)].1
    }

    /// Where step `k` is. Every other one is late by the swing, at the most by
    /// half a step.
    fn beat_of(&self, k: i64) -> f64 {
        let late = match k.rem_euclid(2) {
            1 => f64::from(self.values.get(param::SWING)) / 200.0,
            _ => 0.0,
        };
        self.origin + (k as f64 + late) * self.long()
    }

    /// The first step from `beat` on that has not been.
    fn next(&self, beat: f64, pace: f64) -> i64 {
        let mut k = ((beat - self.origin) / self.long()).floor() as i64 - 1;
        while self.beat_of(k) < beat - pace * HALF {
            k += 1;
        }
        self.last.map_or(k, |last| k.max(last + 1))
    }

    fn sort(&mut self) {
        self.sorted.clear();
        self.sorted.extend_from_slice(&self.keys);
        self.sorted.sort_unstable_by_key(|k| (k.pitch, k.channel));
    }

    fn press(&mut self, key: Key, frame: u32, piece: &Piece) {
        if !self.keys.iter().any(|k| k.down) {
            // Whatever was held on to makes way for a new chord.
            self.keys.clear();
        }
        let first = self.keys.is_empty();
        self.keys
            .retain(|k| (k.pitch, k.channel) != (key.pitch, key.channel));
        if self.keys.len() < KEYS {
            self.keys.push(key);
        }
        self.sort();
        if !first {
            return;
        }
        self.since = 0;
        let beat = piece.beat_at(frame);
        if !piece.playing {
            self.origin = beat;
            self.last = None;
            self.played = None;
            self.now = Some((frame, 0));
            return;
        }
        let gone = ((beat - self.origin) / self.long()).floor() as i64;
        for k in [gone, gone - 1] {
            let late = beat - self.beat_of(k);
            if late > piece.pace * HALF && late < LATE * self.long() && self.played < Some(k) {
                self.now = Some((frame, k));
                return;
            }
        }
    }

    fn release(&mut self, pitch: u8, channel: u8, frame: u32, made: &mut Made) {
        let of = |k: &Key| k.pitch == pitch && k.channel == channel;
        if !self.keys.iter().any(of) {
            // It was down before this came, so it is not this that has it.
            made.end_a_stranger(frame.into(), pitch, channel);
            return;
        }
        if self.values.on(param::HOLD) {
            self.keys
                .iter_mut()
                .filter(|k| of(k))
                .for_each(|k| k.down = false);
            return;
        }
        self.keys.retain(|k| !of(k));
        self.sort();
        if self.keys.is_empty() {
            self.finish(i64::from(frame), made);
        }
    }

    /// Nobody is holding anything: what sounds ends now, and not when it would
    /// have.
    fn finish(&mut self, at: i64, made: &mut Made) {
        self.now = None;
        self.step = None;
        made.end_by(at);
    }

    /// Play step `k`.
    fn play(&mut self, k: i64, frame: u32, piece: &Piece, made: &mut Made) {
        self.last = Some(k);
        if self.sorted.is_empty() {
            return;
        }
        self.played = Some(k);
        let long = self.long();
        let at = match self.values.at(param::STARTS) {
            1 if piece.playing => {
                let (begins, bar) = piece.bar;
                let into = (self.origin + k as f64 * long - begins).rem_euclid(bar);
                (into / long + 1e-6) as usize
            }
            2 if piece.playing => k.max(0) as usize,
            _ => self.since,
        };
        self.since += 1;
        let step = at % self.values.at(param::LENGTH).clamp(1, STEPS);
        self.step = Some(step);
        let loud = self.values.get(param::STEP + step as u32) / 100.0;
        if loud <= 0.0 {
            return;
        }
        let order = Order::ALL[self.values.at(param::ORDER).min(Order::ALL.len() - 1)].0;
        let octaves = self.values.at(param::OCTAVES).max(1);
        let many = self.sorted.len();
        let gate = f64::from(self.values.get(param::GATE)) / 100.0;
        let ends = i64::from(frame) + piece.samples_of(gate * long).max(1);
        let from = match order {
            Order::AsPlayed => &self.keys,
            _ => &self.sorted,
        };
        let mut strike = |key: Key, octave: usize| {
            let mut pitch = usize::from(key.pitch) + 12 * octave;
            while pitch > 127 {
                pitch -= 12;
            }
            let (pitch, channel) = (pitch as u8, key.channel);
            let on = NoteEvent::On {
                frame,
                pitch,
                velocity: (key.velocity * loud).clamp(1.0 / 127.0, 1.0),
                channel,
            };
            if made.put(frame.into(), on) {
                if key.tune != 0.0 {
                    let (which, value) = (NoteExpr::Tuning, key.tune);
                    let tune = NoteEvent::Expression { frame, pitch, which, value };
                    made.put(frame.into(), tune);
                }
                made.put(
                    ends,
                    NoteEvent::Off {
                        frame,
                        pitch,
                        channel,
                    },
                );
            }
        };
        match order {
            Order::Chord => from.iter().for_each(|key| strike(*key, at % octaves)),
            _ => {
                let all = many * octaves;
                let which = match order {
                    Order::Random => (chance(self.beat_of(k), 0) * all as f32) as usize,
                    _ => order.which(at, all),
                };
                strike(from[which % many], which / many);
            }
        }
    }
}

impl Style for Arpeggiator {
    fn values(&mut self) -> &mut Values {
        &mut self.values
    }

    fn values_ref(&self) -> &Values {
        &self.values
    }

    fn step(&self) -> Option<usize> {
        self.step
    }

    fn turned(&mut self, made: &mut Made) {
        // At another rate the steps have other numbers. Counted on as they were,
        // it would wait, going over to a slower one, until those came round.
        let long = self.long();
        if long != self.counted {
            let gone = |k: i64| (k as f64 * self.counted / long + 1e-6).floor() as i64;
            self.last = self.last.map(gone);
            self.played = self.played.map(gone);
            self.counted = long;
        }
        // Let go of the button: what only that held on to is let go of too.
        if !self.values.on(param::HOLD) && self.keys.iter().any(|k| !k.down) {
            self.keys.retain(|k| k.down);
            self.sort();
            if self.keys.is_empty() {
                self.finish(0, made);
            }
        }
    }

    fn clear(&mut self) {
        self.keys.clear();
        self.sorted.clear();
        self.last = None;
        self.played = None;
        self.now = None;
        self.step = None;
        self.since = 0;
    }

    fn run(&mut self, notes: &[NoteEvent], clock: &Clock, made: &mut Made) {
        let mut notes = notes.iter().peekable();
        for piece in clock.pieces() {
            let moved = (piece.beat - self.due).abs() > 1e-3;
            if piece.playing != self.was_playing || (piece.playing && moved) {
                self.last = None;
                self.played = None;
                self.origin = if piece.playing { 0.0 } else { piece.beat };
            }
            self.was_playing = piece.playing;
            self.due = piece.beat_at(piece.to);
            // From here on in this piece.
            let mut from = piece.from;
            while from < piece.to {
                let (at, k) = self.now.unwrap_or_else(|| {
                    let k = self.next(piece.beat_at(from), piece.pace);
                    (piece.frame_of(self.beat_of(k)).min(1e9) as u32, k)
                });
                // What is pressed with a step is part of it.
                if let Some(ev) = notes.next_if(|e| e.frame() <= at && e.frame() < piece.to) {
                    from = from.max(ev.frame());
                    match *ev {
                        NoteEvent::On {
                            pitch,
                            velocity,
                            channel,
                            ..
                        } if velocity > 0.0 => {
                            let key = Key {
                                pitch,
                                channel,
                                velocity,
                                tune: tune_of(&notes, ev.frame(), pitch),
                                down: true,
                            };
                            self.press(key, from, piece);
                        }
                        NoteEvent::On { pitch, channel, .. }
                        | NoteEvent::Off { pitch, channel, .. } => {
                            self.release(pitch, channel, from, made);
                        }
                        // What is written on a note is about how that one goes,
                        // and it is not that one that is played. What it was
                        // off its key from the start is known already.
                        NoteEvent::Expression { .. }
                        | NoteEvent::Mark { .. }
                        | NoteEvent::Length { .. }
                        | NoteEvent::Slur { .. } => {}
                        ev => {
                            made.put(from.into(), ev);
                        }
                    }
                    continue;
                }
                if at >= piece.to {
                    break;
                }
                self.now = None;
                self.play(k, at, piece, made);
                from = from.max(at);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first<const N: usize>(order: Order, many: usize) -> [usize; N] {
        std::array::from_fn(|k| order.which(k, many))
    }

    #[test]
    fn an_order_says_which_key_is_next() {
        assert_eq!(first(Order::Up, 3), [0, 1, 2, 0]);
        assert_eq!(first(Order::Down, 3), [2, 1, 0, 2]);
        assert_eq!(first(Order::UpDown, 4), [0, 1, 2, 3, 2, 1, 0, 1]);
        assert_eq!(first(Order::DownUp, 3), [2, 1, 0, 1, 2, 1]);
        assert_eq!(first(Order::OutsideIn, 5), [0, 4, 1, 3, 2, 0]);
        for (order, _) in Order::ALL {
            assert_eq!(first(order, 1), [0, 0, 0], "{order:?} with one key");
        }
    }
}
