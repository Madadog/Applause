//! What goes out to instruments on the other end of a cable: what they are played, and
//! the clock of the song for those that keep time by it.
//!
//! Everything is put in one ring, each message with when its sample is asked for; who
//! has the other end of it knows the ports, and waits until it is heard. Nothing goes
//! out during a bounce, but that what was sounding is to end.
//!
//! # The clock
//!
//! Twenty-four ticks to a quarter note, which go on while the song stands still, as
//! synths with an echo in time with it want them. MIDI counts where a song is in
//! sixteenths, and one starts on the tick after it is told to. So a song that is begun
//! between two sixteenths, or goes to somewhere else while it plays, has the others
//! join in on the next one. A loop that comes round is not such a jump: the pattern of
//! a drum machine goes on over it.

use applause_midi::{From, Sent};
use applause_plugin::SongPosition;
use rtrb::Producer;

/// Ticks to a quarter note, and to a sixteenth.
const TICKS: f64 = 24.0;
const SIXTEENTH: i64 = 6;

const TICK: u8 = 0xF8;
const START: u8 = 0xFA;
const CONTINUE: u8 = 0xFB;
const STOP: u8 = 0xFC;
const POSITION: u8 = 0xF2;
/// As far as a position can say.
const FURTHEST: i64 = (1 << 14) - 1;

#[derive(Default)]
pub(crate) struct Outside {
    tx: Option<Producer<Sent>>,
    pub(crate) clock: bool,
    offline: bool,
    playing: bool,
    /// The tick that is next while the song plays.
    next: i64,
    /// The one the others join in on, if they have not yet.
    joins: Option<(i64, u8)>,
    /// Samples until the next while it stands still.
    wait: f64,
}

impl Outside {
    pub(crate) fn new(tx: Option<Producer<Sent>>, clock: bool) -> Self {
        Self { tx, clock, ..Self::default() }
    }

    /// Before a block: whether anything that is said in it goes out.
    pub(crate) fn begin(&mut self, offline: bool) -> bool {
        if offline && !self.offline {
            self.say(From::Hush, 0, [0; 3], 0);
            if std::mem::take(&mut self.playing) && self.clock {
                self.say(From::Clock, 0, [STOP, 0, 0], 1);
            }
        }
        self.offline = offline;
        !offline && self.tx.is_some()
    }

    /// A full ring drops, as the one that comes in does.
    pub(crate) fn say(&mut self, from: From, at: u32, data: [u8; 3], len: u8) {
        if let Some(tx) = &mut self.tx {
            let _ = tx.push(Sent { from, at, data, len });
        }
    }

    fn one(&mut self, at: u32, what: u8) {
        self.say(From::Clock, at, [what, 0, 0], 1);
    }

    /// Have the others begin at `tick`, or at the first sixteenth after it.
    fn cue(&mut self, tick: i64, at: u32) {
        let sixteenth = (tick.max(0) + SIXTEENTH - 1) / SIXTEENTH;
        let sixteenth = sixteenth.min(FURTHEST);
        let how = if sixteenth == 0 { START } else { CONTINUE };
        if sixteenth > 0 {
            let halves = [(sixteenth & 127) as u8, (sixteenth >> 7) as u8];
            self.say(From::Clock, at, [POSITION, halves[0], halves[1]], 3);
        }
        self.joins = Some((sixteenth * SIXTEENTH, how));
        self.next = tick;
    }

    /// The ticks of a block of `n` samples, the song being where `song` says. `due` is
    /// when a sample of it is.
    pub(crate) fn tick(
        &mut self,
        song: &[SongPosition],
        n: usize,
        rate: f64,
        due: impl Fn(i64) -> u32,
    ) {
        let Some(first) = song.first() else { return };
        if !first.playing {
            if std::mem::take(&mut self.playing) {
                self.one(due(0), STOP);
            }
            let each = rate * 60.0 / first.tempo.max(1.0) / TICKS;
            self.wait = self.wait.min(each);
            while self.wait < n as f64 {
                self.one(due(self.wait.round() as i64), TICK);
                self.wait += each;
            }
            self.wait -= n as f64;
            return;
        }
        for (k, here) in song.iter().enumerate() {
            let (from, until) = (here.frame, song.get(k + 1).map_or(n as u32, |s| s.frame));
            let each = rate * 60.0 / here.tempo.max(1.0) / TICKS;
            let ticks = here.beat * TICKS;
            // The first at or after here. Half a sample is as near as it can be told.
            let near = 0.5 / each;
            let tick = (ticks - near).ceil() as i64;
            if !std::mem::replace(&mut self.playing, true) {
                self.cue(tick, due(i64::from(from)));
            } else if !(tick..=tick + 1).contains(&self.next) {
                let round = here.looping.is_some_and(|l| {
                    let since = ticks - l.start_beat * TICKS;
                    (-1.0..n as f64 / each + 1.0).contains(&since)
                });
                match round {
                    true => self.next = tick,
                    false => {
                        self.one(due(i64::from(from)), STOP);
                        self.cue(tick, due(i64::from(from)));
                    }
                }
            }
            loop {
                let at = f64::from(from) + (self.next as f64 - ticks) * each;
                let at = at.round().max(f64::from(from)) as u32;
                if at >= until {
                    break;
                }
                let at = due(i64::from(at));
                if let Some((_, how)) = self.joins.take_if(|(tick, _)| *tick <= self.next) {
                    self.one(at, how);
                }
                self.one(at, TICK);
                self.next += 1;
            }
            let next = f64::from(from) + (self.next as f64 - ticks) * each;
            self.wait = (next - n as f64).max(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_plugin::SongLoop;
    use rtrb::{Consumer, RingBuffer};

    const RATE: f64 = 48_000.0;
    /// Samples to a tick at 120.
    const EACH: i64 = 1_000;

    fn at(sample: i64, playing: bool, looping: Option<SongLoop>) -> SongPosition {
        SongPosition {
            frame: 0,
            playing,
            recording: false,
            sample,
            beat: sample as f64 / 24_000.0,
            tempo: 120.0,
            meter: (4, 4),
            bar: 0,
            bar_start: 0.0,
            looping,
        }
    }

    struct Gear(Outside, Consumer<Sent>, i64);

    impl Gear {
        fn new() -> Self {
            let (tx, rx) = RingBuffer::new(1024);
            Self(Outside::new(Some(tx), true), rx, 1)
        }

        /// A block of 256, and what was heard in it with when.
        fn block(&mut self, song: SongPosition) -> Vec<(i64, u8)> {
            assert!(self.0.begin(false));
            let now = self.2;
            self.0.tick(&[song], 256, RATE, |at| (now + at) as u32);
            self.2 += 256;
            std::iter::from_fn(|| self.1.pop().ok()).map(|m| (i64::from(m.at), m.data[0])).collect()
        }

        fn blocks(&mut self, from: i64, many: i64) -> Vec<(i64, u8)> {
            (0..many).flat_map(|k| self.block(at(from + k * 256, true, None))).collect()
        }
    }

    #[test]
    fn a_song_from_the_top_starts_and_ticks_evenly() {
        let mut g = Gear::new();
        let heard = g.blocks(0, 400);
        assert_eq!(heard[0], (1, START));
        let ticks: Vec<i64> = heard[1..].iter().map(|m| m.0).collect();
        assert!(heard[1..].iter().all(|m| m.1 == TICK));
        assert_eq!(ticks.len(), 103, "102400 samples of 1000 each, the first at once");
        assert!(ticks.iter().enumerate().all(|(k, t)| *t == 1 + k as i64 * EACH), "{ticks:?}");
        // It stops, and the ticks go on where they were.
        let still: Vec<_> = (0..8).flat_map(|_| g.block(at(102_400, false, None))).collect();
        assert_eq!(still[0].1, STOP);
        assert_eq!(still[1..], [(103_001, TICK), (104_001, TICK)]);
    }

    #[test]
    fn one_from_the_middle_joins_in_on_the_next_sixteenth() {
        let mut g = Gear::new();
        // A little after the first sixteenth, which is six ticks.
        let heard = g.blocks(6_100, 30);
        assert_eq!(heard[0], (1, POSITION));
        let joined = heard.iter().position(|m| m.1 == CONTINUE).unwrap();
        assert_eq!(heard[joined], (1 + 12_000 - 6_100, CONTINUE));
        assert_eq!(heard[joined + 1], (1 + 12_000 - 6_100, TICK));
        // Somewhere else, while it plays.
        let now = g.2;
        let heard = g.block(at(48_000, true, None));
        assert_eq!(heard.iter().map(|m| m.1).collect::<Vec<_>>(), [STOP, POSITION, CONTINUE, TICK]);
        assert!(heard.iter().all(|m| m.0 == now));
    }

    #[test]
    fn a_loop_that_comes_round_is_only_ticks() {
        let mut g = Gear::new();
        let looping = Some(SongLoop { start: 0, end: 25_600, start_beat: 0.0, end_beat: 25_600.0 / 24_000.0 });
        let heard: Vec<_> =
            (0..300).flat_map(|k| g.block(at(k % 100 * 256, true, looping))).collect();
        assert_eq!(heard.iter().filter(|m| m.1 != TICK).count(), 1);
        assert_eq!(heard.len(), 1 + 3 * 26);
    }

    #[test]
    fn a_bounce_ends_what_sounds_and_says_no_more() {
        let mut g = Gear::new();
        g.blocks(0, 1);
        assert!(!g.0.begin(true) && !g.0.begin(true));
        let said: Vec<_> = std::iter::from_fn(|| g.1.pop().ok()).map(|m| (m.from, m.data[0])).collect();
        assert_eq!(said, [(From::Hush, 0), (From::Clock, STOP)]);
    }
}
