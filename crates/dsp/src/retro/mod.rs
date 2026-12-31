//! **The chip synthesiser**: the sound chips of the machines of 1977 to 1992,
//! as one instrument with none of them built in.
//!
//! What a chip was is a list of numbers: how many levels its volume had and how
//! far apart, how many bits divided its clock, how long its waves were, how its
//! noise was wired. Here those are the parameters. A chip is a set of them
//! ([`chips`]) and a sound is a set of the rest ([`presets`]), and both can be
//! turned away from at any point: a Game Boy wave of sixty-four steps, a SID
//! with the AY's envelope, a 2A03 that is in tune.
//!
//! | | |
//! |---|---|
//! | [`edge`] | how a jump is put into samples without aliasing; everything else is made of them |
//! | [`tone`] | pulses, stepped and drawn waves; two of them restarting, ringing and gating each other |
//! | [`noise`] | shift registers |
//! | [`sid`] | the SID's waves joined together |
//! | [`tuning`] | which pitches, and which noise clocks, a chip could make |
//! | [`envelope`] | the three ways down |
//! | [`draw`] | waves, LFO shapes and sequences drawn by hand, and how they are kept |
//! | [`voice`] | one channel, and the tracker's player that moves it |
//! | [`params`] | the parameters |
//! | [`chips`], [`presets`] | where they stand |
//! | [`glimpse`] | one note of a sound, to draw |
//!
//! FM is not here. A chip of operators shares nothing with these but the
//! volume register, and would be an instrument of its own.
//!
//! # What is kept where
//!
//! The parameters are ordinary parameters. What is drawn is the plugin's state
//! ([`Plugin::takes_state`]): the session hands new bytes to [`Desk`], which
//! works them out there and then and leaves the result for the audio thread to
//! pick up at its next block, so a stroke of the mouse is heard at once and a
//! note that is sounding goes on sounding.
//!
//! # Notes
//!
//! Chords, one note at a time, or an arpeggio of whatever is held; as many
//! channels as you allow. A *late* note and an echo are kept in a queue of
//! [`Coming`] ones. An echo is the same note again, quieter, and it gives way:
//! it only ever takes a channel that has nothing better to do, which is how one
//! channel echoed itself.

pub mod chips;
pub mod draw;
pub mod edge;
pub mod envelope;
pub mod glimpse;
pub mod noise;
pub mod params;
pub mod presets;
pub mod sid;
pub mod tone;
pub mod tuning;
pub mod voice;

use std::sync::Arc;

use applause_plugin::{
    Inbox, NoteEvent, NoteExpr, ParamInfo, Plugin, PluginKind, Slurs, SongPosition, TakesState,
    Watch,
};

use draw::{Bank, Drawing};
use edge::Kernel;
use params::{Play, Settings, Values};
use sid::Joined;
use tone::Table;
use voice::{Frame, Held, Strike, Voice};

/// The most channels, which is the most notes at once.
pub const CHANNELS: usize = 16;
/// What one channel at full comes out at: room for a chord of them.
const ROOM: f32 = 0.4;
/// How a key was echoed: how late it is, ticks between echoes, how many and
/// how loud each is against the last.
#[derive(Clone, Copy, Default)]
struct Echoed {
    late: u32,
    echo: u32,
    echoes: u32,
    level: f32,
}

/// Notes that are waiting to sound: late ones and echoes.
const COMING: usize = 512;
/// The fine grid, at 44.1 and 48 kHz: every two-thirds of a millisecond.
const GRID: u32 = 32;

/// Where a new drawing is left. See [`Plugin::takes_state`].
#[derive(Default)]
pub struct Desk(Inbox<Bank>);

impl TakesState for Desk {
    fn put_state(&self, state: Option<&[u8]>) {
        // A drawing that cannot be read is no drawing: the plain waves.
        let drawing = state.and_then(Drawing::from_bytes).unwrap_or_default();
        self.0.put(Box::new(Bank::new(&drawing)));
    }
}

/// Something that will happen later.
#[derive(Clone, Copy)]
struct Coming {
    at: u64,
    on: bool,
    pitch: u8,
    velocity: f32,
    /// 1 for a note that is only late.
    loud: f32,
}

/// One pole, for the low and the high end of what comes out of the machine.
#[derive(Clone, Copy, Default)]
struct Pole(f32);

impl Pole {
    #[inline]
    fn low(&mut self, x: f32, g: f32) -> f32 {
        let v = (x - self.0) * g;
        let y = v + self.0;
        // To nothing while it is still a number the processor is quick with,
        // and at the same sample however the blocks fall.
        let next = y + v;
        self.0 = if next.abs() < 1e-15 { 0.0 } else { next };
        y
    }
}

pub struct ChipSynth {
    values: Values,
    settings: Settings,
    /// The settings are behind the values.
    stale: bool,
    edition: u64,
    tempo: f64,
    desk: Arc<Desk>,
    bank: Box<Bank>,
    shapes: [Table; 2],
    voices: Vec<Voice>,
    held: Held,
    coming: Vec<Coming>,
    /// How each key was echoed when it went down.
    echoed: [Echoed; 128],
    now: u64,
    born: u64,
    sr: f64,
    grid: u32,
    bend: f32,
    wheel: f32,
    pedal: bool,
    slurs: Slurs,
    /// The last pitch played, for a glide to begin from.
    last: Option<f32>,
    /// Nothing has sounded since the transport stopped.
    fresh: bool,
    volume: f32,
    poles: [[Pole; 2]; 2],
    /// Samples of silence put through the output so far.
    quiet: u32,
    /// Where the newest note is in each sequence, by [`Lane`](draw::Lane), or
    /// -1: once a block, to whoever has the sequences on screen.
    watch: Arc<Watch>,
}

impl ChipSynth {
    pub fn new() -> Self {
        // Both are worked out on first asking, which must not be while playing.
        let _ = (Kernel::get(), Joined::get());
        let values = Values::default();
        let settings = Settings::read(&values, 120.0, None);
        let room = || Table::with_room(512);
        let mut synth = Self {
            volume: settings.volume,
            values,
            settings,
            stale: true,
            edition: 0,
            tempo: 120.0,
            desk: Arc::default(),
            bank: Box::new(Bank::new(&Drawing::default())),
            shapes: [room(), room()],
            voices: (0..CHANNELS).map(Voice::new).collect(),
            held: Held::NONE,
            coming: Vec::with_capacity(COMING),
            echoed: [Echoed::default(); 128],
            now: 0,
            born: 0,
            sr: 48_000.0,
            grid: GRID,
            bend: 0.0,
            wheel: 0.0,
            pedal: false,
            slurs: Slurs::default(),
            last: None,
            fresh: true,
            poles: Default::default(),
            quiet: u32::MAX,
            watch: Watch::new(draw::LANES),
        };
        synth.catch_up();
        synth
    }

    /// Put a whole sound on it: a preset, or a test's.
    pub fn load(&mut self, params: &[(u32, f32)], drawing: &Drawing) {
        self.values = Values::default();
        for &(id, v) in params {
            self.values.set(id, v);
        }
        *self.bank = Bank::new(drawing);
        self.stale = true;
        self.edition += 1;
    }

    /// Bring everything worked out from the parameters up to date.
    fn catch_up(&mut self) {
        if self.desk.0.take(&mut self.bank) {
            self.edition += 1;
        }
        if !std::mem::take(&mut self.stale) {
            return;
        }
        self.edition += 1;
        self.settings = Settings::read(&self.values, self.tempo, Some(&self.settings));
        for (shape, osc) in self.shapes.iter_mut().zip(&self.settings.osc) {
            voice::shape(shape, osc, &self.settings);
        }
    }

    /// Do something to the voices with everything they need to be told.
    fn with(&mut self, act: impl FnOnce(&mut [Voice], &Frame)) {
        let frame = Frame {
            k: Kernel::get(),
            joined: Joined::get(),
            s: &self.settings,
            edition: self.edition,
            bank: &self.bank,
            shapes: &self.shapes,
            held: &self.held,
            sr: self.sr,
            grid: self.grid,
            bend: self.bend,
            wheel: self.wheel,
        };
        act(&mut self.voices, &frame);
    }

    /// A key goes down, or comes up, and everything that follows from it.
    ///
    /// `slur` is of a note that goes on from another, or another from it: the key
    /// it goes on from, or for one that comes up, itself.
    fn key(&mut self, on: bool, pitch: u8, velocity: f32, slur: Option<u8>) {
        let s = &self.settings;
        let tick = self.sr / s.tick;
        // A key comes up as it went down: its echoes end as they began,
        // however the sound has been changed since, or one begun before the
        // change would never end.
        let slot = &mut self.echoed[usize::from(pitch & 127)];
        if on {
            *slot = Echoed {
                late: s.late,
                echo: s.echo,
                echoes: s.echoes,
                level: s.echo_level,
            };
        }
        let Echoed {
            late,
            echo,
            echoes,
            level,
        } = *slot;
        let after = |ticks: u32| (f64::from(ticks) * tick).round() as u64;
        if echo > 0 && level > 0.0 {
            for n in 1..=echoes {
                let c = Coming {
                    at: self.now + after(late + echo * n),
                    on,
                    pitch,
                    velocity,
                    loud: level.powi(n as i32),
                };
                self.expect(c);
            }
        }
        if late > 0 {
            self.expect(Coming {
                at: self.now + after(late),
                on,
                pitch,
                velocity,
                loud: 1.0,
            });
        } else {
            match slur.filter(|_| self.settings.play != Play::Arpeggio) {
                Some(_) if !on => self.held.lift(pitch),
                Some(from) if self.slur(from, pitch, velocity) => {}
                _ => self.play(on, pitch, velocity, 1.0),
            }
        }
    }

    /// Go on to `pitch` with the voice that has `from`, as one key after another
    /// does in legato. Whether there was one.
    fn slur(&mut self, from: u8, pitch: u8, velocity: f32) -> bool {
        let has = |v: &(usize, &Voice)| {
            v.1.is_active() && !v.1.released && !v.1.echo && !v.1.kept && v.1.pitch == from
        };
        let all = self.voices.iter().enumerate();
        let Some((at, _)) = all.filter(has).min_by_key(|(_, v)| v.born) else {
            return false;
        };
        self.held.press(pitch, velocity);
        self.born += 1;
        let born = self.born;
        self.with(|voices, f| {
            let v = &mut voices[at];
            v.settle();
            v.slide(f, pitch);
            v.born = born;
        });
        self.last = Some(f32::from(pitch));
        true
    }

    /// Put something in the queue, behind what is due at the same time.
    fn expect(&mut self, c: Coming) {
        if self.coming.len() < COMING {
            let at = self.coming.partition_point(|o| o.at <= c.at);
            self.coming.insert(at, c);
        }
    }

    fn play(&mut self, on: bool, pitch: u8, velocity: f32, loud: f32) {
        match (on, loud < 1.0) {
            (true, false) => self.press(pitch, velocity),
            (false, false) => self.lift(pitch),
            (true, true) => self.echo(pitch, velocity, loud),
            // Every voice this echo of the key began, as the key itself ends
            // every voice it began: struck twice and let go once, it is
            // over. Another echo of it may still be sounding.
            (false, true) => self.with(|voices, f| {
                let ours = voices.iter_mut().filter(|v| v.echo && v.pitch == pitch);
                for v in ours.filter(|v| !v.released && v.copy == loud) {
                    v.release(f.bank);
                }
            }),
        }
    }

    fn press(&mut self, pitch: u8, velocity: f32) {
        let down = !self.held.keys().is_empty();
        self.held.press(pitch, velocity);
        let s = &self.settings;
        let from = self.last.filter(|_| down || s.glide_always);
        let strike = Strike {
            pitch,
            velocity,
            loud: 1.0,
            echo: false,
            from,
            fresh: self.fresh,
        };
        let (legato, priority) = (s.legato, s.priority);
        match s.play {
            Play::Chords => {
                let at = self.channel(s.channels.min(CHANNELS), pitch);
                self.strike(at, strike);
            }
            Play::One => self.choose(priority, legato, strike),
            Play::Arpeggio => {
                let v = &self.voices[0];
                if !down || !v.is_active() || v.echo || v.released {
                    self.strike(0, strike);
                }
            }
        }
        self.last = Some(f32::from(pitch));
    }

    /// Sound the key that counts, on the one channel there is.
    fn choose(&mut self, priority: u8, legato: bool, mut strike: Strike) {
        let Some((pitch, velocity)) = self.held.chosen(priority) else {
            return;
        };
        let v = &self.voices[0];
        let sounding = v.is_active() && !v.released && !v.echo;
        if sounding && v.pitch == pitch && strike.pitch != pitch {
            return;
        }
        if sounding && legato {
            self.with(|voices, f| voices[0].slide(f, pitch));
            return;
        }
        if sounding && strike.from.is_some() {
            let mut now = 0.0;
            self.with(|voices, f| now = voices[0].sliding(f));
            strike.from = Some(now);
        }
        (strike.pitch, strike.velocity) = (pitch, velocity);
        self.strike(0, strike);
    }

    fn strike(&mut self, at: usize, with: Strike) {
        self.born += 1;
        self.fresh = false;
        let born = self.born;
        self.with(|voices, f| {
            voices[at].strike(f, with);
            voices[at].born = born;
        });
    }

    /// Which channel to use: one that is free, or the one least missed.
    fn channel(&self, most: usize, pitch: u8) -> usize {
        let voices = &self.voices[..most];
        let missed = |v: &Voice| match v {
            v if !v.is_active() => 0,
            v if v.pitch == pitch && (v.released || v.kept) => 1,
            v if v.echo => 2,
            v if v.released => 3,
            _ => 4,
        };
        (0..most)
            .min_by_key(|&n| {
                let v = &voices[n];
                let free = !v.is_active();
                (missed(v), if free { n as u64 } else { v.born })
            })
            .unwrap_or(0)
    }

    fn lift(&mut self, pitch: u8) {
        self.held.lift(pitch);
        let s = &self.settings;
        let (legato, priority, play) = (s.legato, s.priority, s.play);
        let pedal = self.pedal;
        if play == Play::One && !self.held.keys().is_empty() {
            let strike = Strike {
                pitch,
                velocity: 1.0,
                loud: 1.0,
                echo: false,
                from: self.last,
                fresh: false,
            };
            // The next key in line, unless it is the one sounding anyway.
            if self.voices[0].pitch == pitch {
                self.choose(priority, legato, strike);
            }
            return;
        }
        if play == Play::Arpeggio && !self.held.keys().is_empty() {
            return;
        }
        self.with(|voices, f| {
            let all = play != Play::Chords;
            for v in voices.iter_mut().filter(|v| v.is_active() && !v.echo) {
                if !v.released && (all || v.pitch == pitch) {
                    match pedal {
                        true => v.kept = true,
                        false => v.release(f.bank),
                    }
                }
            }
        });
    }

    /// An echo takes a channel nobody is using, or does without.
    fn echo(&mut self, pitch: u8, velocity: f32, loud: f32) {
        let most = match self.settings.play {
            Play::Chords => self.settings.channels.min(CHANNELS),
            _ => 1,
        };
        let at = self.channel(most, pitch);
        let v = &self.voices[at];
        if v.is_active() && !v.released && !v.echo {
            return;
        }
        let strike = Strike {
            pitch,
            velocity,
            loud,
            echo: true,
            from: None,
            fresh: false,
        };
        self.strike(at, strike);
    }

    fn event(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::On {
                pitch, velocity, ..
            } => {
                let from = self.slurs.arrives(pitch);
                self.key(velocity > 0.0, pitch, velocity, from.filter(|_| velocity > 0.0));
            }
            NoteEvent::Off { pitch, .. } => {
                let slur = self.slurs.leaves(pitch).then_some(pitch);
                self.key(false, pitch, 0.0, slur);
            }
            NoteEvent::PitchBend { value, .. } => self.bend = f32::from(value) / 8192.0 * 2.0,
            NoteEvent::Cc {
                controller, value, ..
            } => match controller {
                1 => self.wheel = f32::from(value) / 127.0,
                64 => {
                    self.pedal = value >= 64;
                    if !self.pedal {
                        self.with(|voices, f| {
                            for v in voices.iter_mut().filter(|v| v.kept) {
                                v.kept = false;
                                v.release(f.bank);
                            }
                        });
                    }
                }
                120 | 123 => self.all_notes_off(),
                _ => {}
            },
            NoteEvent::Expression {
                pitch,
                which,
                value,
                ..
            } => {
                // An arpeggio and a single line have one voice for every key.
                let all = self.settings.play != Play::Chords;
                let ours = self.voices.iter_mut();
                let ours = ours.filter(|v| v.is_active() && (all || v.pitch == pitch));
                if let Some(v) = ours.max_by_key(|v| v.born) {
                    match which {
                        NoteExpr::Tuning => v.bend = value,
                        NoteExpr::Modulation => v.wheel = value.clamp(0.0, 1.0),
                        // No chip of these has anything for it.
                        NoteExpr::Pressure => {}
                    }
                }
            }
            NoteEvent::ProgramChange { .. }
            | NoteEvent::ChannelPressure { .. }
            | NoteEvent::Mark { .. }
            | NoteEvent::Length { .. }
            | NoteEvent::Lift { .. } => {}
            NoteEvent::Slur { .. } => self.slurs.hear(e),
        }
    }

    /// What the machine does to the sound on its way out.
    fn output(&mut self, l: &mut [f32], r: &mut [f32]) {
        let s = &self.settings;
        let turn = |hz: f32| {
            let g = (std::f64::consts::PI * (f64::from(hz) / self.sr).min(0.49)).tan();
            (g / (1.0 + g)) as f32
        };
        let (low, high) = (turn(s.low_cut), turn(s.high_cut));
        let open = s.high_cut >= 21_999.0;
        let near = 1.0 - (-1.0 / (0.005 * self.sr)).exp() as f32;
        let mut volume = self.volume;
        for (l, r) in l.iter_mut().zip(r) {
            volume += (s.volume - volume) * near;
            for (y, [a, b]) in [l, r].into_iter().zip(&mut self.poles) {
                let x = *y - a.low(*y, low);
                *y = if open { x } else { b.low(x, high) } * volume * ROOM;
            }
        }
        self.volume = match (s.volume - volume).abs() < 1e-6 {
            true => s.volume,
            false => volume,
        };
    }
}

impl Default for ChipSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for ChipSynth {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }

    fn name(&self) -> &str {
        "Chip Synth"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.sr = f64::from(sample_rate.max(8000.0));
        // As many samples more as the rate is higher, in whole steps, so that
        // the grid is as fine whatever the rate.
        self.grid = GRID * ((self.sr / 44_100.0) as u32).max(1);
        self.voices = (0..CHANNELS).map(Voice::new).collect();
        self.coming.clear();
        self.held.clear();
        (self.bend, self.wheel, self.pedal) = (0.0, 0.0, false);
        self.poles = Default::default();
        self.last = None;
        self.fresh = true;
        self.quiet = u32::MAX;
        self.edition += 1;
        self.catch_up();
        self.volume = self.settings.volume;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        l.fill(0.0);
        r.fill(0.0);
        self.catch_up();
        let n = l.len().min(r.len());
        let begin = self.now;
        let mut events = notes.iter().peekable();
        let mut at = 0;
        loop {
            while let Some(e) = events.next_if(|e| e.frame() as usize <= at) {
                self.event(e);
            }
            while self.coming.first().is_some_and(|c| c.at <= self.now) {
                let c = self.coming.remove(0);
                self.play(c.on, c.pitch, c.velocity, c.loud);
            }
            if at >= n {
                break;
            }
            let mut to = events.peek().map_or(n, |e| (e.frame() as usize).min(n));
            if let Some(c) = self.coming.first() {
                to = to.min((c.at - begin) as usize);
            }
            let to = to.max(at + 1);
            if self.voices.iter().any(Voice::is_active) {
                self.quiet = 0;
                let (l, r) = (&mut l[at..to], &mut r[at..to]);
                self.with(|voices, f| {
                    for v in voices.iter_mut().filter(|v| v.is_active()) {
                        v.render(f, [&mut *l, &mut *r]);
                    }
                });
            }
            self.now += (to - at) as u64;
            at = to;
        }
        // The output's own filters ring on for a moment, and then nothing need
        // be done at all.
        if self.quiet < self.sr as u32 {
            self.output(l, r);
            self.quiet += n as u32;
        } else {
            self.volume = self.settings.volume;
            self.poles = Default::default();
        }
        if self.watch.on() {
            let sounding = self.voices.iter().filter(|v| v.is_active());
            let newest = sounding.max_by_key(|v| v.born);
            let steps = newest.map_or([-1.0; draw::LANES], Voice::steps);
            self.watch.tell(&steps);
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.values.infos()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.stale |= self.values.set(id, value);
    }

    fn follows_song(&self) -> bool {
        true
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        let Some(tempo) = song.first().map(|s| s.tempo) else {
            return;
        };
        if tempo.is_finite() && tempo > 0.0 && tempo != self.tempo {
            self.tempo = tempo;
            self.stale = true;
        }
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn takes_state(&self) -> Option<Arc<dyn TakesState>> {
        Some(self.desk.clone())
    }

    fn all_notes_off(&mut self) {
        self.slurs.forget();
        self.coming.clear();
        self.held.clear();
        self.pedal = false;
        self.last = None;
        self.fresh = true;
        for v in self.voices.iter_mut().filter(|v| v.is_active()) {
            v.silence();
        }
    }
}

#[cfg(test)]
mod tests;
