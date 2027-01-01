//! **A soundcard that is not one**, for a script and for a test: it plays the
//! engine at the speed a real one would, into nothing, and what comes in at
//! its inputs is made up here, a channel at a time.
//!
//! Without it nothing that has to do with an input can be looked at in a run
//! that may not open a microphone: no meter moves, nothing is heard through a
//! strip, no take grows. With it, `studio --script f --inputs 8` has eight
//! sockets, each with a tone of its own, as loud as the script says:
//!
//! | step | does |
//! |---|---|
//! | `input 3 -12` | a steady tone on input 3, peaking at −12 dBFS |
//! | `input 3 plucks -6` | the same, struck twice a second and dying away |
//! | `input all off` | silence on every input |
//! | `input 2 clip` | input 2 over full scale |
//! | `device lose` | the card stops answering, as one unplugged does |
//! | `device back` | it can be opened again |
//!
//! Nothing here is used by the app when a person runs it.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Arc;

/// Frames a callback, as a card set to 256 would ask for.
pub const PERIOD: usize = 256;
/// Callbacks the sound is taken to be on its way for, there and back: what a
/// card under JACK is taken to need.
pub const CALLBACKS: u32 = 3;

/// How many outputs it can be opened with.
pub const OUTPUTS: usize = 4;

/// What is on one input.
#[derive(Default)]
struct Socket {
    /// Peak amplitude, as `f32` bits.
    level: AtomicU32,
    /// Struck and dying away, rather than held.
    plucked: AtomicBool,
}

/// The made-up inputs, and whether the card is there: what a script turns.
pub struct Desk {
    sockets: Vec<Socket>,
    /// The card has stopped answering.
    gone: AtomicBool,
    /// The loudest of late that came out of each output, as `f32` bits.
    out: [AtomicU32; OUTPUTS],
}

impl Desk {
    pub fn new(inputs: usize) -> Arc<Self> {
        Arc::new(Self {
            sockets: (0..inputs).map(|_| Socket::default()).collect(),
            gone: AtomicBool::new(false),
            out: Default::default(),
        })
    }

    pub fn inputs(&self) -> usize {
        self.sockets.len()
    }

    /// What a server would call its capture ports, as JACK and PipeWire write
    /// them: a stereo pair that says which side it is, two with names of
    /// their own, and the rest by number, which is no name at all.
    pub fn ports(&self) -> Vec<String> {
        (0..self.sockets.len())
            .map(|c| match c {
                0 => "Made-up card:capture_FL".to_string(),
                1 => "Made-up card:capture_FR".to_string(),
                2 => "Made-up card:Mic_3".to_string(),
                3 => "Made-up card:capture_Line 4".to_string(),
                c => format!("Made-up card:capture_AUX{c}"),
            })
            .collect()
    }

    /// A tone on `channel` (from 0) peaking at `amplitude`.
    pub fn set(&self, channel: usize, amplitude: f32, plucked: bool) {
        if let Some(s) = self.sockets.get(channel) {
            s.level.store(amplitude.max(0.0).to_bits(), Relaxed);
            s.plucked.store(plucked, Relaxed);
        }
    }

    /// What was played into it, interleaved.
    pub fn heard(&self, out: &[f32], channels: usize) {
        for (c, peak) in self.out.iter().enumerate().take(channels) {
            let loud = out.iter().skip(c).step_by(channels).fold(0.0f32, |m, x| m.max(x.abs()));
            let was = f32::from_bits(peak.load(Relaxed));
            peak.store(loud.max(0.9 * was).to_bits(), Relaxed);
        }
    }

    /// About how loud an output is now, from 0.
    pub fn out(&self, channel: usize) -> f32 {
        self.out.get(channel).map_or(0.0, |x| f32::from_bits(x.load(Relaxed)))
    }

    pub fn lose(&self, gone: bool) {
        self.gone.store(gone, Relaxed);
    }

    pub fn gone(&self) -> bool {
        self.gone.load(Relaxed)
    }

    /// Do what a script's `input …` or `device …` line says. `Err` says what
    /// was wrong with it.
    pub fn say(&self, line: &str) -> Result<(), String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["device", "lose"] => self.lose(true),
            ["device", "back"] => self.lose(false),
            ["input", which, rest @ ..] => {
                let (plucked, level) = match rest {
                    ["plucks", level] => (true, *level),
                    [level] => (false, *level),
                    _ => return Err("`input <n|all> [plucks] <dB|off|clip>`".into()),
                };
                let amplitude = match level {
                    "off" => 0.0,
                    "clip" => 1.3,
                    db => {
                        let db: f32 = db.parse().map_err(|_| format!("`{db}` is not a level"))?;
                        10f32.powf(db.min(12.0) / 20.0)
                    }
                };
                let channels = match *which {
                    "all" => 0..self.inputs(),
                    n => {
                        let n: usize = n.parse().map_err(|_| format!("`{n}` is not an input"))?;
                        if n == 0 || n > self.inputs() {
                            return Err(format!("there is no input {n}"));
                        }
                        n - 1..n
                    }
                };
                for c in channels {
                    self.set(c, amplitude, plucked);
                }
            }
            _ => return Err(format!("`{line}` is not something a made-up card does")),
        }
        Ok(())
    }
}

/// What makes the inputs' sound: a tone a channel, each a fifth or so from its
/// neighbour so that two can be told apart in a take.
pub struct Voices {
    desk: Arc<Desk>,
    phase: Vec<f32>,
    step: Vec<f32>,
    /// Samples since the last stroke.
    since: Vec<u32>,
    rate: f32,
}

impl Voices {
    pub fn new(desk: &Arc<Desk>, rate: f32) -> Self {
        let n = desk.inputs();
        let rate = if rate.is_finite() && rate > 0.0 { rate } else { 48_000.0 };
        Self {
            desk: Arc::clone(desk),
            phase: vec![0.0; n],
            step: (0..n)
                .map(|c| 110.0 * 1.5f32.powi((c % 8) as i32) / rate)
                .collect(),
            since: vec![0; n],
            rate,
        }
    }

    /// The next frames, interleaved, as wide as the desk.
    pub fn fill(&mut self, out: &mut [f32]) {
        let n = self.phase.len();
        if n == 0 {
            return;
        }
        let stroke = (self.rate * 0.5) as u32;
        for frame in out.chunks_exact_mut(n) {
            for (c, x) in frame.iter_mut().enumerate() {
                let socket = &self.desk.sockets[c];
                let level = f32::from_bits(socket.level.load(Relaxed));
                self.phase[c] = (self.phase[c] + self.step[c]).fract();
                let mut y = (self.phase[c] * std::f32::consts::TAU).sin() * level;
                if socket.plucked.load(Relaxed) {
                    self.since[c] = (self.since[c] + 1) % stroke.max(1);
                    y *= (-6.0 * self.since[c] as f32 / self.rate).exp();
                }
                *x = y;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_says_how_loud_each_input_is() {
        let desk = Desk::new(4);
        desk.say("input 2 -6").unwrap();
        desk.say("input 4 plucks 0").unwrap();
        let mut voices = Voices::new(&desk, 48_000.0);
        let mut out = vec![0.0f32; 4 * 4_800];
        voices.fill(&mut out);
        let peak = |c: usize| out.chunks(4).map(|f| f[c].abs()).fold(0.0, f32::max);
        assert_eq!(peak(0), 0.0);
        assert!((peak(1) - 0.501).abs() < 0.01, "{}", peak(1));
        assert_eq!(peak(2), 0.0);
        assert!(peak(3) > 0.5);
        desk.say("input all off").unwrap();
        voices.fill(&mut out);
        assert!(out.iter().all(|x| *x == 0.0));
        desk.say("input 1 clip").unwrap();
        voices.fill(&mut out);
        assert!(peak_of(&out, 4, 0) > 1.0);
    }

    fn peak_of(out: &[f32], wide: usize, c: usize) -> f32 {
        out.chunks(wide).map(|f| f[c].abs()).fold(0.0, f32::max)
    }

    #[test]
    fn what_it_cannot_do_it_says() {
        let desk = Desk::new(2);
        assert!(desk.say("input 3 -6").is_err());
        assert!(desk.say("input 0 -6").is_err());
        assert!(desk.say("input 1 loud").is_err());
        assert!(desk.say("device explode").is_err());
        assert!(!desk.gone());
        desk.say("device lose").unwrap();
        assert!(desk.gone());
        // A card with no inputs at all makes no sound and does not fall over.
        Voices::new(&Desk::new(0), 0.0).fill(&mut [0.0; 8]);
    }
}
