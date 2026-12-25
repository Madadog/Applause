//! **The edge of a pick down the windings** of the two lowest strings.
//!
//! A wound string has three turns of wire to the millimetre, and an edge that
//! goes over them knocks the string that often: that is the whine. And it stops
//! the string where it is, so that what is heard of every knock is the piece
//! between it and the bridge, which is shorter and higher the nearer it is: that
//! is the howl that goes down as the hand goes up the neck.

use super::finer::settle;
use super::touch::Hiss;

/// Turns of wire along one string, about 0.35 mm each on 650.
const TURNS: f32 = 1850.0;
/// Where it begins and ends, from the bridge.
const FROM: f32 = 0.07;
const TO: f32 = 0.62;
/// Room for the lowest note there is, a little over half of it.
const ROOM: usize = 1 << 14;

#[derive(Clone, Copy, Debug)]
struct Going {
    /// Seconds into it, and how long it takes.
    t: f32,
    over: f32,
    size: f32,
    /// From the bridge up the neck, or back.
    down: bool,
    /// Samples a wave takes round each of the two strings.
    round: [f32; 2],
    /// Seconds since it was to stop.
    gone: Option<f32>,
}

pub struct Scrape {
    rate: f32,
    going: Option<Going>,
    past: [Vec<f32>; 2],
    low: [f32; 2],
    at: usize,
    /// Parts of a turn until the next.
    turn: [f32; 2],
    noise: Hiss,
    /// The key it is for.
    pub key: u8,
}

impl Scrape {
    pub fn new(rate: f32) -> Self {
        Scrape {
            rate,
            going: None,
            past: std::array::from_fn(|_| vec![0.0; ROOM]),
            low: [0.0; 2],
            at: 0,
            turn: [0.0; 2],
            noise: Hiss(0x5C4A_9E11),
            key: 0,
        }
    }

    pub fn on(&self) -> bool {
        self.going.is_some()
    }

    /// Along strings of so many hertz, in `over` seconds.
    pub fn begin(&mut self, hertz: [f32; 2], size: f32, over: f32, down: bool) {
        if self.going.is_none() {
            self.past.iter_mut().for_each(|p| p.fill(0.0));
            self.low = [0.0; 2];
        }
        self.going = Some(Going {
            t: 0.0,
            over: over.max(0.05),
            size,
            down,
            round: hertz.map(|hz| self.rate / hz),
            gone: None,
        });
    }

    /// Lift it.
    pub fn end(&mut self) {
        if let Some(g) = &mut self.going {
            g.gone = g.gone.or(Some(0.0));
        }
    }

    pub fn clear(&mut self) {
        self.going = None;
    }

    pub fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        let Some(mut g) = self.going else { return };
        let dt = l.len() as f32 / self.rate;
        // The hand gets going, and is fastest towards the end.
        let x = (g.t / g.over).min(1.0);
        let speed = (0.45 + 1.1 * x) / g.over;
        let way = x * (0.45 + 0.55 * x);
        let way = if g.down { way } else { 1.0 - way };
        let place = FROM + (TO - FROM) * way;
        let turns = TURNS * (TO - FROM) * speed / self.rate;
        let fades = match g.gone {
            Some(gone) => (1.0 - gone / 0.03).max(0.0),
            None => ((1.0 - x) * 12.0).min(1.0),
        } * (g.t * 60.0 + 0.1).min(1.0);
        for (n, past) in self.past.iter_mut().enumerate() {
            let round = (g.round[n] * place).clamp(8.0, (ROOM - 2) as f32);
            let (whole, part) = (round as usize, round.fract());
            let mut low = self.low[n];
            let mut at = self.at;
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                self.turn[n] += turns * (1.0 + 0.13 * n as f32);
                let mut push = 0.06 * self.noise.draw();
                if self.turn[n] >= 1.0 {
                    self.turn[n] -= 1.0;
                    // No turn is like the last, and now and then it skips.
                    push += 0.6 + 0.5 * self.noise.draw();
                }
                let a = past[(at + ROOM - whole) % ROOM];
                let b = past[(at + ROOM - whole - 1) % ROOM];
                low += 0.55 * (a + part * (b - a) - low);
                let y = push - 0.035 + 0.9 * low;
                past[at] = y;
                at = (at + 1) % ROOM;
                let y = 0.5 * g.size * fades * y;
                *l += y;
                *r += y;
            }
            self.low[n] = low;
        }
        self.at = (self.at + l.len()) % ROOM;
        settle(&mut self.low);
        g.t += dt;
        if let Some(gone) = &mut g.gone {
            *gone += dt;
        }
        let done = g.t >= g.over || g.gone.is_some_and(|t| t > 0.03);
        self.going = (!done).then_some(g);
    }
}
