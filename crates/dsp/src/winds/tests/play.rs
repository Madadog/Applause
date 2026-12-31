//! Playing it: a few notes written down, and what comes out.

use applause_plugin::{mark_events, NoteEvent, Plugin};

use crate::winds::instruments::Instrument;
use crate::winds::params::{param as p, Values};
use crate::winds::WindPlayer;

pub use crate::strings::tests::play::{at_frame, hertz, RATE};

/// As `i` sets them.
pub fn values(i: &Instrument) -> Values {
    Values::of(&i.params())
}

pub fn named(name: &str) -> &'static Instrument {
    Instrument::named(name).unwrap_or_else(|| panic!("no {name}"))
}

/// Everything that makes it no more than itself: nobody uneven, no vibrato, no
/// breath beside the note, one of it, in no room.
pub const PLAIN: &[(u32, f32)] = &[
    (p::HUMAN, 0.0),
    (p::VIBRATO, 0.0),
    (p::VIBRATO_LOUD, 0.0),
    (p::SHARP, 0.0),
    (p::HISS, 0.0),
    (p::GROWL, 0.0),
    (p::CLICKS, 0.0),
    (p::PLAYERS, 1.0),
    (p::KIND, 0.0),
    (p::EACH, 1.0),
    (p::ROOM, 0.0),
];

/// An instrument and what it is to play.
pub struct Song {
    pub s: WindPlayer,
    pub rate: f64,
    events: Vec<(f64, u8, NoteEvent)>,
}

impl Song {
    pub fn of(i: &Instrument, sets: &[(u32, f32)]) -> Self {
        let mut all = i.params();
        all.extend(sets);
        let mut s = WindPlayer::new();
        s.load(&all);
        Song {
            s,
            rate: RATE,
            events: Vec::new(),
        }
    }

    pub fn plain(name: &str, sets: &[(u32, f32)]) -> Self {
        Self::of(named(name), &[PLAIN, sets].concat())
    }

    pub fn at_rate(mut self, rate: f64) -> Self {
        self.rate = rate;
        self
    }

    pub fn event(&mut self, at: f64, e: NoteEvent) -> &mut Self {
        self.events.push((at, 1, e));
        self
    }

    pub fn note(&mut self, at: f64, pitch: u8, velocity: f32, seconds: f64) -> &mut Self {
        self.marked(at, pitch, velocity, seconds, "")
    }

    pub fn chord(&mut self, at: f64, keys: &[u8], velocity: f32, seconds: f64) -> &mut Self {
        for k in keys {
            self.note(at, *k, velocity, seconds);
        }
        self
    }

    /// Written down, so that how long it is is known before it begins.
    pub fn marked(
        &mut self,
        at: f64,
        pitch: u8,
        velocity: f32,
        seconds: f64,
        mark: &str,
    ) -> &mut Self {
        let long = NoteEvent::Length {
            frame: 0,
            pitch,
            samples: (seconds * self.rate) as u32,
        };
        let on = NoteEvent::On {
            frame: 0,
            pitch,
            velocity,
            channel: 0,
        };
        let marks = mark_events(pitch, mark);
        for e in marks.chain([long, on]) {
            self.events.push((at, 1, e));
        }
        let off = NoteEvent::Off { frame: 0, pitch, channel: 0 };
        self.events.push((at + seconds, 0, off));
        self
    }

    pub fn cc(&mut self, at: f64, controller: u8, value: u8) -> &mut Self {
        self.event(
            at,
            NoteEvent::Cc {
                frame: 0,
                controller,
                value,
                channel: 0,
            },
        )
    }

    /// The two sides of it for so many seconds, in blocks of 256.
    pub fn play(&mut self, seconds: f64) -> [Vec<f32>; 2] {
        self.watched(seconds, 256, |_, _| {})
    }

    /// The same in blocks of another size, and a look at whoever plays it after
    /// each of them, with how many samples there have been.
    pub fn watched(
        &mut self,
        seconds: f64,
        block: usize,
        mut look: impl FnMut(usize, &WindPlayer),
    ) -> [Vec<f32>; 2] {
        self.s.prepare(self.rate as f32, block);
        self.events
            .sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let n = (seconds * self.rate) as usize;
        let mut out = [vec![0.0f32; n], vec![0.0f32; n]];
        let [l, r] = &mut out;
        let mut events = self.events.iter().peekable();
        for (b, (l, r)) in l.chunks_mut(block).zip(r.chunks_mut(block)).enumerate() {
            let mut due = Vec::new();
            let end = (b * block + l.len()) as f64 / self.rate;
            while let Some((at, _, e)) = events.next_if(|e| e.0 < end) {
                let frame = ((at * self.rate) as usize).saturating_sub(b * block);
                due.push(at_frame(e, frame.min(l.len() - 1) as u32));
            }
            self.s.process(l, r, &due);
            look(b * block + l.len(), &self.s);
        }
        out
    }

    /// Both sides together.
    pub fn heard(&mut self, seconds: f64) -> Vec<f32> {
        let [l, r] = self.play(seconds);
        l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect()
    }
}
