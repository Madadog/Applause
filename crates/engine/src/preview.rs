//! **The preview player**: one sound played outside the document.
//!
//! What a browser needs to let a user hear a sample, a MIDI file or a loop
//! before it is in the song: not on a track, not recorded, not in a bounce, not
//! in the loudness reading or the master meter, and playable whether or not the
//! transport is rolling. It is added to the output where the metronome is,
//! after everything that measures the programme and before the monitor section,
//! so Dim and Cut still apply.
//!
//! One thing previews at a time. A [`PreviewCell`] is built whole on another
//! thread — the audio decoded and resampled, the instrument prepared, the notes
//! sorted — and handed over a ring; the one it replaces fades out over a few
//! milliseconds under it and goes back over a second ring to be dropped where
//! dropping is allowed. With nothing previewing the cost is three comparisons a
//! block.
//!
//! # Two ways to play notes
//!
//! [`PreviewVoice::Own`] is an instrument that belongs to the preview and goes
//! straight to the output. [`PreviewVoice::Node`] is *in context*: the notes go
//! to the instrument already running on a track, and are heard through its
//! chain, fader and sends. Such a preview is the track's sound, so the track's
//! meter shows it; everything else above still holds. [`Alone`] decides
//! whether the track's own notes are held back meanwhile, so that a groove can
//! be tried *instead of* the one on the timeline.
//!
//! # Several at once
//!
//! [`PreviewBody::Band`] is a few patterns, each through a voice of its own,
//! on one clock: drums, a bass and chords that keep together because nothing
//! could make them drift. They are revised while they play
//! ([`PreviewHandle::revise`]): the new notes take over on the next line of a
//! fine grid ([`PreviewPattern::with_step`]), where what is sounding and is
//! still to sound goes on without being struck again, what is not is ended, and
//! what should have been sounding by then is started. So a knob can be turned
//! under a loop without a gap, a pile-up or a hung note.
//!
//! # Two clocks
//!
//! A pattern's positions are in units of its own (the session uses ticks; this
//! crate never asks). At rest they go by at a fixed [`PreviewClock::per_unit`].
//! With a [`PreviewGrid`] and the transport rolling they are read off the
//! **timeline** instead: the grid says which sample each step of the timeline
//! falls on, so a looping pattern follows the song's tempo map, stays in phase
//! through a locate or a loop wrap, and starts on the line it was told to. A
//! preview that is following the transport stops when the transport does.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

use rtrb::{Consumer, Producer, RingBuffer};

use applause_plugin::{EVERY_CHANNEL, NoteEvent, NoteExpr, Plugin, SongPosition};

use crate::id::NodeId;
use crate::source::Source;

/// Messages that may be waiting. Human gestures, one or two at a time.
const SLOTS: usize = 16;
/// Room for everything that can be on its way back at once.
const BACK_SLOTS: usize = SLOTS * 2;
/// How long a preview takes to fade when it is stopped or replaced, in seconds.
const FADE: f32 = 0.008;
/// How long an instrument may ring on after its last note, in seconds.
const TAIL: f32 = 4.0;
/// Quieter than this for [`QUIET`] seconds and a ringing instrument is done.
const SILENT: f32 = 1e-4;
const QUIET: f32 = 0.1;
/// Events one preview may put in a block. Ons are refused past half of it, so
/// there is always room for the offs that end what is sounding.
const EVENTS: usize = 1024;
/// How many times a pattern may come round inside one block, so a pattern of
/// no length cannot hold the callback.
const ROUNDS: usize = 64;

/// A pattern: what to play, at positions in its own units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewPattern {
    events: Box<[(f64, NoteEvent)]>,
    len: f64,
    looped: bool,
    /// What to go round while no transport is followed, if not all of it.
    rest: Option<(f64, f64)>,
    /// What is sounding at each line of the grid, for picking it up there, and
    /// how far apart the lines are. Empty for one that is never picked up.
    held: Box<[[u64; 2]]>,
    step: f64,
    /// The controllers that are moved anywhere in it.
    turned: Box<[u8]>,
}

impl PreviewPattern {
    /// `events` in any order; ties keep offs before ons, so a repeated note is
    /// two notes, but a note of no length still begins before it ends. A wheel
    /// and what is written on a note come before the note, and its own bend and
    /// modulation after.
    /// Anything at or past `len` is left out: what is still sounding there is
    /// released there.
    pub fn new(mut events: Vec<(f64, NoteEvent)>, len: f64, looped: bool) -> Self {
        events.retain(|(at, _)| at.is_finite() && *at >= 0.0 && *at < len);
        events.sort_by(|a, b| {
            let rank = |e: &NoteEvent| match e {
                NoteEvent::Off { .. } => 0,
                NoteEvent::On { .. } => 2,
                NoteEvent::Expression { .. } => 3,
                _ => 1,
            };
            a.0.total_cmp(&b.0).then(rank(&a.1).cmp(&rank(&b.1)))
        });
        instants(&mut events);
        let mut turned: Vec<u8> = (events.iter())
            .filter_map(|(_, ev)| match ev {
                NoteEvent::Cc { controller, .. } => Some(*controller),
                _ => None,
            })
            .collect();
        turned.sort_unstable();
        turned.dedup();
        Self {
            events: events.into_boxed_slice(),
            turned: turned.into(),
            len: len.max(0.0),
            looped,
            rest: None,
            held: Box::default(),
            step: 0.0,
        }
    }

    /// With the transport stopped, go round `from..to` rather than all of it.
    /// For a pattern written along a whole song, whose own length is the
    /// song's: at rest it is one stretch of it that is wanted.
    pub fn resting(mut self, from: f64, to: f64) -> Self {
        let from = from.clamp(0.0, self.len);
        self.rest = (to.min(self.len) > from).then_some((from, to.min(self.len)));
        self
    }

    /// Let the pattern be picked up in the middle: after a locate, on the line
    /// it begins on, and where a [revised](PreviewHandle::revise) one takes
    /// over, which happens on a line of this grid. Notes sounding there are
    /// then started there. Without it they are silent until they next begin.
    pub fn with_step(mut self, step: f64) -> Self {
        // A pattern the length of a long song, at a sixteenth, is some ten
        // thousand lines; a step that asks for a million is a mistake.
        let lines = (self.len / step).ceil();
        if !(1.0..1e6).contains(&lines) {
            return self;
        }
        self.step = step;
        let mut held = vec![[0u64; 2]; lines as usize];
        let mut since = [None::<f64>; 128];
        // Not one that began on the line, which is struck there anyway, nor
        // one that is as good as over.
        let mut hold = |pitch: usize, from: f64, to: f64| {
            let first = (from / step).floor() as usize + 1;
            let last = ((to - step * 0.1) / step).floor();
            for k in first..((last + 1.0).max(0.0) as usize).min(held.len()) {
                held[k][pitch >> 6 & 1] |= 1 << (pitch & 63);
            }
        };
        for (at, ev) in &self.events {
            match *ev {
                NoteEvent::On { pitch, .. } => since[usize::from(pitch & 127)] = Some(*at),
                NoteEvent::Off { pitch, .. } => {
                    let pitch = usize::from(pitch & 127);
                    if let Some(from) = since[pitch].take() {
                        hold(pitch, from, *at);
                    }
                }
                _ => {}
            }
        }
        for (pitch, from) in since.into_iter().enumerate() {
            if let Some(from) = from {
                hold(pitch, from, self.len);
            }
        }
        self.held = held.into();
        self
    }

    /// Where it goes round.
    fn window(&self, following: bool) -> (f64, f64) {
        match self.rest {
            Some(r) if !following => r,
            _ => (0.0, self.len),
        }
    }

    /// What is sounding at `at`, and will go on sounding: a note is only
    /// counted if its end is still to come.
    fn held_at(&self, at: f64) -> [u64; 2] {
        if self.held.is_empty() {
            return [0; 2];
        }
        let line = ((at / self.step + 1e-6).floor().max(0.0) as usize).min(self.held.len() - 1);
        let mut found = self.held[line];
        let next = self.events.partition_point(|(t, _)| *t < at);
        for pitch in bits(found) {
            let ends = self.events[next..].iter().find_map(|(_, ev)| match ev {
                NoteEvent::Off { pitch: p, .. } if *p == pitch => Some(true),
                NoteEvent::On { pitch: p, .. } if *p == pitch => Some(false),
                _ => None,
            });
            // With no end of its own it lasts as long as the pattern.
            if ends == Some(false) {
                found[usize::from(pitch >> 6 & 1)] &= !(1 << (pitch & 63));
            }
        }
        found
    }

    /// How hard the note sounding at `at` was struck.
    fn struck(&self, pitch: u8, at: f64) -> f32 {
        let before = self.events.partition_point(|(t, _)| *t < at);
        let on = self.events[..before]
            .iter()
            .rev()
            .find_map(|(_, ev)| match ev {
                NoteEvent::On {
                    pitch: p, velocity, ..
                } if *p == pitch => Some(*velocity),
                _ => None,
            });
        on.unwrap_or(0.7)
    }

    /// What the note sounding at `at` had for its own bend, modulation and
    /// pressure by then.
    fn shaped(&self, pitch: u8, at: f64) -> [Option<NoteEvent>; 3] {
        let before = self.events.partition_point(|(t, _)| *t < at);
        let mut found = [None; 3];
        for (_, ev) in self.events[..before].iter().rev() {
            match *ev {
                NoteEvent::On { pitch: p, .. } if p == pitch => break,
                NoteEvent::Expression {
                    pitch: p, which, ..
                } if p == pitch => {
                    let k = match which {
                        NoteExpr::Tuning => 0,
                        NoteExpr::Modulation => 1,
                        NoteExpr::Pressure => 2,
                    };
                    found[k] = found[k].or(Some(*ev));
                }
                _ => {}
            }
        }
        found
    }

    /// Where `controller` is at `at`: at rest until it is first moved.
    fn turned_to(&self, controller: u8, at: f64) -> u8 {
        let before = self.events.partition_point(|(t, _)| *t < at);
        let moved = (self.events[..before].iter().rev()).find_map(|(_, ev)| match ev {
            NoteEvent::Cc {
                controller: c,
                value,
                ..
            } if *c == controller => Some(*value),
            _ => None,
        });
        moved.unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

/// Whether a track's own notes are heard while something previews on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Alone {
    /// The preview replaces them: no note the timeline starts is played.
    #[default]
    Yes,
    /// The two are heard together.
    No,
}

/// What plays a pattern.
pub enum PreviewVoice {
    /// An instrument of the preview's own, already prepared.
    Own(Box<dyn Plugin>),
    /// The instrument on this node, through the node's own chain and fader.
    Node(NodeId, Alone),
}

/// One player of a [`PreviewBody::Band`].
pub struct PreviewPart {
    pub pattern: PreviewPattern,
    pub voice: PreviewVoice,
    /// How loud beside the others, as a factor for the left and one for the
    /// right. An instrument of the preview's own only: one on a track is as
    /// loud as the track, and where the track is.
    pub sides: (f32, f32),
}

/// Where the steps of the timeline fall.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewGrid {
    /// Units from one entry of `at` to the next.
    pub step: f64,
    /// The sample each step falls on, from the start of the timeline. The last
    /// interval is taken to go on for ever.
    pub at: Box<[u64]>,
    /// Where on the timeline the pattern begins, in units.
    pub origin: f64,
    /// The position in the pattern it is first heard from, which it waits for:
    /// its top, unless it was written along the whole timeline and is to come
    /// in somewhere on it.
    pub line: f64,
}

impl PreviewGrid {
    /// The position on the pattern's clock of timeline sample `t`, which is
    /// negative before the line it begins on.
    fn units(&self, t: u64) -> f64 {
        let n = self.at.len();
        if n < 2 {
            return -self.origin;
        }
        let k = self.at.partition_point(|&a| a <= t).clamp(1, n - 1) - 1;
        let (a, b) = (self.at[k], self.at[k + 1].max(self.at[k] + 1));
        let frac = (t as f64 - a as f64) / (b - a) as f64;
        (k as f64 + frac) * self.step - self.origin
    }
}

/// How a pattern's units become samples.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewClock {
    /// Samples per unit, while the transport is not what it follows.
    pub per_unit: f64,
    /// The timeline to follow while it rolls; `None` to take no notice of it.
    pub grid: Option<PreviewGrid>,
}

/// What a preview plays.
pub enum PreviewBody {
    /// A buffer at the engine's rate, once through or round and round. `start` is the
    /// timeline sample to wait for if the transport is rolling, which one that goes round
    /// keeps to wherever the song jumps.
    Audio {
        source: Arc<Source>,
        start: Option<u64>,
        looped: bool,
    },
    Notes {
        pattern: PreviewPattern,
        voice: PreviewVoice,
        clock: PreviewClock,
    },
    /// Several patterns together. They go round where the first does.
    Band {
        parts: Vec<PreviewPart>,
        clock: PreviewClock,
    },
}

/// The same, as the player has it.
enum Body {
    Audio {
        source: Arc<Source>,
        start: Option<u64>,
        looped: bool,
    },
    Band {
        parts: Box<[Part]>,
        clock: PreviewClock,
        /// Other patterns for the same parts, to take over on the next line.
        next: Option<Box<[PreviewPattern]>>,
    },
}

struct Part {
    pattern: PreviewPattern,
    voice: PreviewVoice,
    sides: (f32, f32),
    /// The pitches started and not yet ended, a bit each.
    sounding: [u64; 2],
}

impl From<PreviewBody> for Body {
    fn from(body: PreviewBody) -> Self {
        let (parts, clock) = match body {
            PreviewBody::Audio { source, start, looped } => {
                return Body::Audio { source, start, looped }
            }
            PreviewBody::Notes {
                pattern,
                voice,
                clock,
            } => {
                let only = PreviewPart {
                    pattern,
                    voice,
                    sides: (1.0, 1.0),
                };
                (vec![only], clock)
            }
            PreviewBody::Band { parts, clock } => (parts, clock),
        };
        let part = |p: PreviewPart| Part {
            pattern: p.pattern,
            voice: p.voice,
            sides: p.sides,
            sounding: [0; 2],
        };
        Body::Band {
            parts: parts.into_iter().map(part).collect(),
            clock,
            next: None,
        }
    }
}

/// What a pattern's units are in a song.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Count {
    /// To a quarter note.
    units: f64,
    meter: (u16, u16),
}

impl Count {
    /// Where the song is at the first sample of a block that goes by `legs`,
    /// as if the meter had always been this one.
    fn at(&self, legs: &Legs, sample_rate: f32) -> SongPosition {
        let beat = legs.zero / self.units;
        let per_bar = f64::from(self.meter.0.max(1)) * 4.0 / f64::from(self.meter.1.max(1));
        let bar = (beat / per_bar + 1e-9).floor();
        SongPosition {
            frame: 0,
            playing: true,
            recording: false,
            sample: (legs.zero * legs.per).round() as i64,
            beat,
            tempo: f64::from(sample_rate) * 60.0 / (legs.per * self.units),
            meter: self.meter,
            bar: bar as i32,
            bar_start: bar * per_bar,
            looping: None,
        }
    }
}

/// One preview, built off the audio thread and moved in whole.
pub struct PreviewCell {
    id: u64,
    body: Body,
    count: Option<Count>,

    /// Whether it has been through a block at all. One that has not can be
    /// replaced without being faded.
    heard: bool,
    /// Samples of audio played, or samples since a ringing instrument's last
    /// note.
    frame: u64,
    /// Where the pattern has got to, in units, not wrapped.
    pos: f64,
    /// Whether it has made, or is owed, its first sound.
    begun: bool,
    /// Whether it is being driven by the transport.
    rolling: bool,
    /// Where the next block is expected to start, to notice a locate.
    expect: u64,
    /// The pattern or the buffer has been played through.
    played: bool,
    /// Samples the instrument has been silent for since then.
    quiet: u64,
    /// `1.0` while playing; counts down to nothing once `leaving`.
    level: f32,
    leaving: bool,
}

impl PreviewCell {
    /// `id` is the caller's, and is what [`PreviewReading`] names it by.
    pub fn new(id: u64, body: PreviewBody) -> Box<Self> {
        let body = Body::from(body);
        // From where it rests, for one that has somewhere to.
        let pos = match &body {
            Body::Band { parts, .. } => parts.first().map_or(0.0, |p| p.pattern.window(false).0),
            Body::Audio { .. } => 0.0,
        };
        Box::new(Self {
            id,
            body,
            count: None,
            heard: false,
            frame: 0,
            pos,
            begun: false,
            rolling: false,
            expect: 0,
            played: false,
            quiet: 0,
            level: 1.0,
            leaving: false,
        })
    }

    /// Its patterns are in `units` to a quarter note, in `meter`: so that an
    /// instrument of its own is told where in the song it is, and what goes
    /// round with the bars in it does so here too.
    pub fn counting(mut self: Box<Self>, units: f64, meter: (u16, u16)) -> Box<Self> {
        self.count = (units > 0.0).then_some(Count { units, meter });
        self
    }
}

/// What the session says to the player.
enum Msg {
    Play(Box<PreviewCell>),
    Stop,
    Gain(f32),
    /// The same preview on a new clock: the tempo has been edited.
    Retime(u64, Box<PreviewClock>),
    /// The same audio, and more of it: the rest of a file whose start was
    /// enough to begin with.
    Extend(u64, Arc<Source>),
    /// The same parts, playing something else: a knob has been turned.
    Revise(u64, Box<[PreviewPattern]>),
}

/// What comes back to be dropped.
enum Spent {
    Cell(#[allow(dead_code)] Box<PreviewCell>),
    Clock(#[allow(dead_code)] Box<PreviewClock>),
    Source(#[allow(dead_code)] Arc<Source>),
    Patterns(#[allow(dead_code)] Box<[PreviewPattern]>),
}

/// What the player is doing with the preview it was last given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewState {
    #[default]
    Idle,
    /// Holding for the line it starts on.
    Waiting,
    Playing,
}

/// The player's state as a reader sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PreviewReading {
    /// The low 24 bits of the id of the preview being described.
    pub id: u64,
    pub state: PreviewState,
    /// How far it has got. Through a buffer, in samples — the buffer may still
    /// be [growing](PreviewHandle::extend), so a fraction of it would mean
    /// nothing. Through a pattern, as a fraction of it, starting again each
    /// time round.
    pub position: f32,
}

/// The bits of a [`PreviewCell`]'s id that a reading carries.
pub const PREVIEW_ID_MASK: u64 = 0x00ff_ffff;

/// The reading, in one word so that no reader can see half of two: the id, the
/// state, and the position.
#[derive(Default)]
struct Published(AtomicU64);

impl Published {
    fn set(&self, id: u64, state: PreviewState, position: f32) {
        let state = match state {
            PreviewState::Idle => 0u64,
            PreviewState::Waiting => 1,
            PreviewState::Playing => 2,
        };
        let word = (id & PREVIEW_ID_MASK) << 40 | state << 32 | u64::from(position.to_bits());
        self.0.store(word, Relaxed);
    }

    fn get(&self) -> PreviewReading {
        let word = self.0.load(Relaxed);
        PreviewReading {
            id: word >> 40,
            state: match (word >> 32) & 0xff {
                1 => PreviewState::Waiting,
                2 => PreviewState::Playing,
                _ => PreviewState::Idle,
            },
            position: f32::from_bits(word as u32),
        }
    }
}

/// The session's end of the player.
///
/// Nothing said to it is lost for want of room. A ring that is full belongs to
/// an engine nobody is running — a bounce has it, or there is no device — and
/// what matters when it runs again is the last thing that was asked, so that is
/// [`held`](Self::held) until there is.
pub struct PreviewHandle {
    tx: Producer<Msg>,
    back: Consumer<Spent>,
    published: Arc<Published>,
    /// The last play or stop, if it has not been sent.
    held: Option<Msg>,
    /// The last revision, if it has not: only the newest matters.
    revised: Option<(u64, Box<[PreviewPattern]>)>,
    /// What the player was last told, and what it is to be told.
    gain: f32,
    gain_to: f32,
}

impl PreviewHandle {
    /// Play this instead of whatever is playing.
    pub fn play(&mut self, cell: Box<PreviewCell>) {
        self.held = Some(Msg::Play(cell));
        self.tidy();
    }

    /// Fade out whatever is playing.
    pub fn stop(&mut self) {
        self.held = Some(Msg::Stop);
        self.tidy();
    }

    /// How loud previews of the player's own sound are, as a factor.
    pub fn set_gain(&mut self, gain: f32) {
        self.gain_to = gain;
        self.tidy();
    }

    /// Put preview `id` on a new clock, keeping its place. `false` if that was
    /// not possible just now.
    pub fn retime(&mut self, id: u64, clock: PreviewClock) -> bool {
        self.tidy();
        match &mut self.held {
            Some(Msg::Play(cell)) if cell.id == id => {
                cell.retime(&mut { clock });
                true
            }
            _ => self.tx.push(Msg::Retime(id, Box::new(clock))).is_ok(),
        }
    }

    /// Give preview `id` a longer buffer that begins with the one it has.
    /// `false` if that was not possible just now.
    pub fn extend(&mut self, id: u64, source: Arc<Source>) -> bool {
        self.tidy();
        match &mut self.held {
            Some(Msg::Play(cell)) if cell.id == id => {
                if let Body::Audio { source: had, .. } = &mut cell.body {
                    *had = source;
                }
                true
            }
            _ => self.tx.push(Msg::Extend(id, source)).is_ok(),
        }
    }

    /// Have preview `id` play `patterns` from the next line of its grid on: one
    /// for each of its parts, in the order they were given. It keeps its place
    /// and its instruments. One sent before the last has been taken up
    /// replaces it, so this can be called as fast as a hand moves.
    pub fn revise(&mut self, id: u64, patterns: Vec<PreviewPattern>) {
        let patterns = patterns.into_boxed_slice();
        match &mut self.held {
            Some(Msg::Play(cell)) if cell.id == id => cell.revise(&mut Some(patterns), true),
            _ => self.revised = Some((id, patterns)),
        }
        self.tidy();
    }

    /// Drop everything the player has finished with, and send what there was
    /// no room for. Once a frame is plenty.
    pub fn tidy(&mut self) {
        while self.back.pop().is_ok() {}
        if self.gain != self.gain_to && self.tx.push(Msg::Gain(self.gain_to)).is_ok() {
            self.gain = self.gain_to;
        }
        if let Some(msg) = self.held.take() {
            if let Err(rtrb::PushError::Full(msg)) = self.tx.push(msg) {
                self.held = Some(msg);
            }
        }
        if self.held.is_none() {
            if let Some((id, patterns)) = self.revised.take() {
                if let Err(rtrb::PushError::Full(Msg::Revise(id, patterns))) =
                    self.tx.push(Msg::Revise(id, patterns))
                {
                    self.revised = Some((id, patterns));
                }
            }
        }
    }

    pub fn reading(&self) -> PreviewReading {
        self.published.get()
    }
}

/// Where the transport is, for one block.
#[derive(Clone, Copy)]
pub(crate) struct Roll {
    pub playhead: u64,
    pub playing: bool,
    pub sample_rate: f32,
}

/// The audio thread's end.
pub(crate) struct Player {
    rx: Consumer<Msg>,
    back: Producer<Spent>,
    published: Arc<Published>,
    now: Option<Box<PreviewCell>>,
    /// The one before, fading out. The ring waits while there is one, so there
    /// are never more than two.
    old: Option<Box<PreviewCell>>,
    /// Something that could not be sent back yet.
    spare: Option<Spent>,

    gain: f32,
    gain_to: f32,

    /// This block's sound, to be added to the output, and whether there is any.
    l: Vec<f32>,
    r: Vec<f32>,
    sounds: bool,
    tmp_l: Vec<f32>,
    tmp_r: Vec<f32>,
    /// One cell's events for this block.
    events: Vec<NoteEvent>,
    /// What this block owes the tracks' own instruments.
    to_nodes: Vec<(NodeId, NoteEvent)>,
}

/// Build the two ends.
pub(crate) fn pair(max_block: usize) -> (Player, PreviewHandle) {
    let (tx, rx) = RingBuffer::new(SLOTS);
    let (back_tx, back_rx) = RingBuffer::new(BACK_SLOTS);
    let published = Arc::new(Published::default());
    let block = || vec![0.0f32; max_block];
    (
        Player {
            rx,
            back: back_tx,
            published: Arc::clone(&published),
            now: None,
            old: None,
            spare: None,
            gain: 1.0,
            gain_to: 1.0,
            l: block(),
            r: block(),
            sounds: false,
            tmp_l: block(),
            tmp_r: block(),
            events: Vec::with_capacity(EVENTS),
            to_nodes: Vec::with_capacity(EVENTS * 2),
        },
        PreviewHandle {
            tx,
            back: back_rx,
            published,
            held: None,
            revised: None,
            gain: 1.0,
            gain_to: 1.0,
        },
    )
}

impl Player {
    /// Work out this block: take what has arrived, play what there is. Before
    /// the nodes run, because some of it may be for one of them.
    pub fn block(&mut self, n: usize, roll: Roll) {
        self.to_nodes.clear();
        self.sounds = false;
        if self.now.is_none() && self.old.is_none() && self.rx.is_empty() {
            return;
        }
        self.pump();

        self.l[..n].fill(0.0);
        self.r[..n].fill(0.0);
        for which in 0..2 {
            let Some(mut cell) = (match which {
                0 => self.old.take(),
                _ => self.now.take(),
            }) else {
                continue;
            };
            let done = self.run(&mut cell, n, roll);
            if which == 1 {
                self.publish(&cell, done);
            }
            // Finished, and sent back to be dropped. With no room for that it
            // stays where it was, silent, and is sent back next time.
            let keep = match done {
                true => match self.back.push(Spent::Cell(cell)) {
                    Err(rtrb::PushError::Full(Spent::Cell(c))) => Some(c),
                    _ => None,
                },
                false => Some(cell),
            };
            match which {
                0 => self.old = keep,
                _ => self.now = keep,
            }
        }
        // The output's own fader, ramped across the block.
        if self.sounds {
            let step = (self.gain_to - self.gain) / n as f32;
            for j in 0..n {
                let g = self.gain + step * j as f32;
                self.l[j] *= g;
                self.r[j] *= g;
            }
        }
        self.gain = self.gain_to;
    }

    /// Say what `cell` is doing, for whoever is drawing it.
    fn publish(&self, cell: &PreviewCell, done: bool) {
        let state = match (done || cell.leaving || cell.played, cell.begun) {
            (true, _) => PreviewState::Idle,
            (false, false) => PreviewState::Waiting,
            (false, true) => PreviewState::Playing,
        };
        self.published.set(cell.id, state, cell.position());
    }

    /// Take messages, as long as there is room for the preview each displaces:
    /// one being heard needs the place of the one that is fading, and one that
    /// never was needs nothing.
    fn pump(&mut self) {
        if let Some(spent) = self.spare.take() {
            self.give_back(spent);
        }
        while self.spare.is_none()
            && (self.old.is_none() || self.now.as_ref().is_none_or(|c| !c.heard))
        {
            let Ok(msg) = self.rx.pop() else {
                return;
            };
            match msg {
                Msg::Play(cell) => {
                    self.leave();
                    self.now = Some(cell);
                }
                Msg::Stop => {
                    self.leave();
                    self.published.set(0, PreviewState::Idle, 0.0);
                }
                Msg::Gain(g) => {
                    self.gain_to = g.clamp(0.0, 8.0);
                    if self.now.is_none() {
                        self.gain = self.gain_to;
                    }
                }
                Msg::Retime(id, mut clock) => {
                    if let Some(cell) = self.now.as_deref_mut().filter(|c| c.id == id) {
                        cell.retime(&mut clock);
                    }
                    self.give_back(Spent::Clock(clock));
                }
                Msg::Extend(id, mut source) => {
                    let mine = self.now.as_deref_mut().filter(|c| c.id == id);
                    if let Some(Body::Audio { source: had, .. }) = mine.map(|c| &mut c.body) {
                        std::mem::swap(had, &mut source);
                    }
                    self.give_back(Spent::Source(source));
                }
                Msg::Revise(id, patterns) => {
                    let mut patterns = Some(patterns);
                    if let Some(cell) = self.now.as_deref_mut().filter(|c| c.id == id) {
                        cell.revise(&mut patterns, false);
                    }
                    if let Some(old) = patterns {
                        self.give_back(Spent::Patterns(old));
                    }
                }
            }
        }
    }

    fn give_back(&mut self, spent: Spent) {
        if let Err(rtrb::PushError::Full(spent)) = self.back.push(spent) {
            self.spare = Some(spent);
        }
    }

    /// Start the current preview on its way out.
    fn leave(&mut self) {
        match self.now.take() {
            Some(mut cell) if cell.heard => {
                cell.leaving = true;
                self.old = Some(cell);
            }
            Some(cell) => self.give_back(Spent::Cell(cell)),
            None => {}
        }
    }

    /// One block of one cell. `true` when there is nothing more to come.
    fn run(&mut self, cell: &mut PreviewCell, n: usize, roll: Roll) -> bool {
        // The transport it was following has stopped.
        if cell.rolling && !roll.playing {
            cell.leaving = true;
        }
        cell.heard = true;
        let was_leaving = cell.leaving;
        let finished = match cell.body {
            Body::Audio { .. } => self.audio(cell, n, roll),
            Body::Band { .. } => self.notes(cell, n, roll),
        };
        cell.expect = roll.playhead + n as u64;
        finished || (was_leaving && cell.level <= 0.0)
    }

    fn audio(&mut self, cell: &mut PreviewCell, n: usize, roll: Roll) -> bool {
        let Body::Audio { source, start, looped } = &cell.body else {
            return true;
        };
        let mut from = 0;
        if !cell.begun {
            if cell.leaving {
                return true;
            }
            match *start {
                Some(at) if roll.playing => {
                    let jumped = cell.rolling && roll.playhead != cell.expect;
                    cell.rolling = true;
                    if !jumped && at > roll.playhead {
                        let wait = at - roll.playhead;
                        if wait >= n as u64 {
                            return false;
                        }
                        from = wait as usize;
                    }
                }
                _ => {}
            }
            cell.begun = true;
        }
        self.sounds = true;
        let long = source.frames() as u64;
        let looped = *looped && long > 0;
        // Where the song goes, it goes: in step with the bars there too.
        if let (true, true, Some(at)) = (looped, cell.rolling && from == 0, *start) {
            if roll.playhead != cell.expect {
                cell.frame = (roll.playhead + long - at % long) % long;
            }
        }
        let step = 1.0 / (FADE * roll.sample_rate).max(1.0);
        for j in from..n {
            if looped && cell.frame >= long {
                cell.frame = 0;
            }
            let i = cell.frame as usize;
            if i >= source.frames() {
                cell.played = true;
                return true;
            }
            let (l, r) = source.frame(i);
            self.l[j] += l * cell.level;
            self.r[j] += r * cell.level;
            cell.frame += 1;
            if cell.leaving {
                cell.level -= step;
                if cell.level <= 0.0 {
                    break;
                }
            }
        }
        false
    }

    fn notes(&mut self, cell: &mut PreviewCell, n: usize, roll: Roll) -> bool {
        let legs = cell.legs(n, roll);
        let count = cell.count.filter(|_| legs.per > 0.0);
        let song = count.map(|c| c.at(&legs, roll.sample_rate));
        let Body::Band { parts, next, .. } = &mut cell.body else {
            return true;
        };
        let done = cell.leaving || cell.played;
        let fade = 1.0 / (FADE * roll.sample_rate).max(1.0);
        let (mut peak, mut own, mut level) = (0.0f32, false, cell.level);
        for (i, part) in parts.iter_mut().enumerate() {
            self.events.clear();
            let next = next.as_deref().and_then(|all| all.get(i));
            match cell.leaving {
                true => release(&mut part.sounding, 0, &mut self.events),
                false => legs.play(part, next, n, &mut self.events),
            }
            match &mut part.voice {
                PreviewVoice::Node(node, _) => {
                    for &ev in &self.events {
                        if self.to_nodes.len() < self.to_nodes.capacity() {
                            self.to_nodes.push((*node, ev));
                        }
                    }
                }
                PreviewVoice::Own(plugin) => {
                    own = true;
                    if !cell.begun {
                        continue;
                    }
                    let (l, r) = (&mut self.tmp_l[..n], &mut self.tmp_r[..n]);
                    l.fill(0.0);
                    r.fill(0.0);
                    if let Some(song) = song {
                        plugin.set_song(&[song]);
                    }
                    plugin.process(l, r, &self.events);
                    level = cell.level;
                    for j in 0..n {
                        peak = peak.max(l[j].abs()).max(r[j].abs());
                        self.l[j] += l[j] * level * part.sides.0;
                        self.r[j] += r[j] * level * part.sides.1;
                        if cell.leaving {
                            level = (level - fade).max(0.0);
                        }
                    }
                    self.sounds = true;
                }
            }
        }
        // The patterns that took over change places with the ones they took
        // over from, which go back to be dropped.
        if legs.swap.is_some() {
            if let Some(mut old) = next.take() {
                for (part, was) in parts.iter_mut().zip(old.iter_mut()) {
                    std::mem::swap(&mut part.pattern, was);
                }
                self.give_back(Spent::Patterns(old));
            }
        }
        cell.level = level;
        if !own {
            // Nothing of it is heard here, so there is nothing to fade: it
            // is over as soon as what it started has been ended.
            return done;
        }
        if !cell.begun {
            return cell.leaving;
        }
        if !cell.played {
            return false;
        }
        // Ringing on after the last note, for as long as it has something to
        // say.
        cell.frame += n as u64;
        cell.quiet = match peak < SILENT {
            true => cell.quiet + n as u64,
            false => 0,
        };
        cell.quiet as f32 > QUIET * roll.sample_rate || cell.frame as f32 > TAIL * roll.sample_rate
    }

    /// Whether the notes the timeline starts on `node` are to be held back.
    pub fn silences(&self, node: NodeId) -> bool {
        let mine = |p: &Part| matches!(p.voice, PreviewVoice::Node(at, Alone::Yes) if at == node);
        self.now.as_deref().is_some_and(|c| match &c.body {
            Body::Band { parts, .. } => c.begun && parts.iter().any(mine),
            Body::Audio { .. } => false,
        })
    }

    /// Whether it has anything to do with `node` in this block.
    pub fn reaches(&self, node: NodeId) -> bool {
        self.to_nodes.iter().any(|(at, _)| *at == node) || self.silences(node)
    }

    /// Put what this block owes `node`'s instrument among its other events,
    /// which are in order and stay so. Never past the list's capacity.
    pub fn merge(&self, node: NodeId, events: &mut Vec<NoteEvent>) {
        for &(_, ev) in self.to_nodes.iter().filter(|(at, _)| *at == node) {
            if events.len() == events.capacity() {
                return;
            }
            let at = events.partition_point(|e| e.frame() <= ev.frame());
            events.insert(at, ev);
        }
    }

    /// Add this block's sound to the output.
    pub fn mix(&self, l: &mut [f32], r: &mut [f32]) {
        if !self.sounds {
            return;
        }
        for (out, s) in l.iter_mut().zip(&self.l) {
            *out += s;
        }
        for (out, s) in r.iter_mut().zip(&self.r) {
            *out += s;
        }
    }

    /// Forget this block: a render that is not the one being listened to.
    pub fn mute(&mut self) {
        self.to_nodes.clear();
        self.sounds = false;
    }
}

/// What one block of a band has to play: one stretch of the patterns, or two
/// with a revision taking over between them.
struct Legs {
    /// Positions not wrapped, the samples they fall on found from `zero` and
    /// `per`. Empty if there is nothing to play yet.
    from: f64,
    to: f64,
    /// Where the patterns change, if they do.
    swap: Option<f64>,
    zero: f64,
    per: f64,
    following: bool,
    /// Pick up what should be sounding at `from`, and end what should not.
    pick_up: bool,
}

impl Legs {
    const NONE: Legs = Legs {
        from: 0.0,
        to: 0.0,
        swap: None,
        zero: 0.0,
        per: 0.0,
        following: false,
        pick_up: false,
    };

    /// One part's events.
    fn play(
        &self,
        part: &mut Part,
        next: Option<&PreviewPattern>,
        n: usize,
        out: &mut Vec<NoteEvent>,
    ) {
        let Part {
            pattern, sounding, ..
        } = part;
        match (self.swap, next) {
            (Some(at), Some(next)) => {
                self.stretch(pattern, self.from, at, self.pick_up, n, sounding, out);
                self.stretch(next, at, self.to, true, n, sounding, out);
            }
            _ => self.stretch(pattern, self.from, self.to, self.pick_up, n, sounding, out),
        }
    }

    /// The events of `pattern` from one position to another.
    #[allow(clippy::too_many_arguments)]
    fn stretch(
        &self,
        pattern: &PreviewPattern,
        p0: f64,
        p1: f64,
        pick_up: bool,
        n: usize,
        sounding: &mut [u64; 2],
        out: &mut Vec<NoteEvent>,
    ) {
        // Rounded: a beat is a whole number of samples more often than the
        // arithmetic that finds it comes out as one.
        let frame = |units: f64| {
            (((units - self.zero) * self.per).max(0.0).round() as u32).min(n as u32 - 1)
        };
        let (a, b) = pattern.window(self.following);
        let long = b - a;
        if long <= 0.0 || (p1 <= p0 && !pick_up) {
            return;
        }
        let mut base = match pattern.looped {
            true => ((p0 - a) / long).floor() * long,
            false => 0.0,
        };
        let mut from = p0 - base;
        if pick_up {
            carry_on(pattern, from, frame(p0), sounding, out);
        }
        for _ in 0..ROUNDS {
            let to = p1 - base;
            let first = pattern.events.partition_point(|(at, _)| *at < from);
            for (at, ev) in &pattern.events[first..] {
                if *at >= to.min(b) {
                    break;
                }
                push(sounding, ev, frame(base + at), out);
            }
            if to < b {
                return;
            }
            if !pattern.looped {
                release(sounding, frame(base + b), out);
                return;
            }
            carry_on(pattern, a, frame(base + b), sounding, out);
            base += long;
            from = a;
        }
    }
}

impl PreviewCell {
    fn position(&self) -> f32 {
        match &self.body {
            Body::Audio { .. } => self.frame as f32,
            Body::Band { parts, .. } if self.begun && !parts.is_empty() => {
                let p = &parts[0].pattern;
                let (a, b) = p.window(self.rolling);
                if b <= a {
                    return 0.0;
                }
                let at = match p.looped {
                    true => a + (self.pos - a).rem_euclid(b - a),
                    false => self.pos.clamp(a, b),
                };
                (at / p.len) as f32
            }
            Body::Band { .. } => 0.0,
        }
    }

    /// Swap in a new clock, leaving the old one in its place.
    fn retime(&mut self, clock: &mut PreviewClock) {
        if let Body::Band { clock: mine, .. } = &mut self.body {
            std::mem::swap(mine, clock);
        }
    }

    /// Take other patterns for the same parts, to take over on the next line —
    /// or there and then, for one that has not been `heard`. What is left in
    /// `patterns` is for the caller to be rid of.
    fn revise(&mut self, patterns: &mut Option<Box<[PreviewPattern]>>, now: bool) {
        let Body::Band { parts, next, .. } = &mut self.body else {
            return;
        };
        let Some(new) = patterns.as_deref_mut().filter(|p| p.len() == parts.len()) else {
            return;
        };
        if now || !self.begun {
            for (part, new) in parts.iter_mut().zip(new) {
                std::mem::swap(&mut part.pattern, new);
            }
            if let Some(first) = parts.first() {
                self.pos = first.pattern.window(false).0;
            }
        } else {
            std::mem::swap(next, patterns);
        }
    }

    /// What this block has to play, and the clock moved on past it.
    fn legs(&mut self, n: usize, roll: Roll) -> Legs {
        let Self {
            body,
            pos,
            begun,
            rolling,
            expect,
            played,
            leaving,
            ..
        } = self;
        let Body::Band { parts, clock, next } = body else {
            return Legs::NONE;
        };
        if *leaving || *played {
            return Legs::NONE;
        }
        let Some(pattern) = parts.first().map(|p| &p.pattern) else {
            *played = true;
            return Legs::NONE;
        };
        if pattern.len <= 0.0 {
            *played = true;
            *begun = true;
            return Legs::NONE;
        }

        // Which clock. A one-shot that has begun on its own finishes on its
        // own; a loop joins the transport when it starts.
        let follow = clock
            .grid
            .as_mut()
            .filter(|_| roll.playing && (*rolling || !*begun || pattern.looped));
        let following = follow.is_some();
        let mut pick_up = false;
        let (p0, p1, line) = match follow {
            Some(grid) => {
                let jumped = (*begun && !*rolling) || (*rolling && roll.playhead != *expect);
                if jumped && pattern.looped {
                    // In phase with the timeline wherever it goes — and if it
                    // was still waiting for its line, that may never come now,
                    // so it starts where it finds itself.
                    pick_up = true;
                    *begun = true;
                } else if jumped {
                    // Once through, whatever the transport does: the line it
                    // began on moves with it.
                    grid.origin += grid.units(roll.playhead) - *pos;
                    *begun = true;
                }
                let (a, b) = (
                    grid.units(roll.playhead),
                    grid.units(roll.playhead + n as u64),
                );
                *rolling = true;
                if !*begun && b <= grid.line {
                    return Legs::NONE;
                }
                (a, b, grid.line)
            }
            None => (*pos, *pos + n as f64 / clock.per_unit.max(1e-9), *pos),
        };
        // Its first sound is at its line, however far before that the block
        // starts; after that it goes round both ways.
        let from = match *begun {
            true => p0,
            false => p0.max(line),
        };
        pick_up |= !*begun;
        *begun = true;
        *pos = p1;
        if !pattern.looped && p1 >= pattern.len {
            *played = true;
        }
        let swap = next.as_ref().and_then(|_| {
            let step = match pattern.step > 0.0 {
                true => pattern.step,
                false => return Some(from),
            };
            let at = (from / step - 1e-6).ceil() * step;
            (at < p1).then_some(at.max(from))
        });
        Legs {
            from,
            to: p1,
            swap,
            zero: p0,
            per: n as f64 / (p1 - p0).max(1e-9),
            following,
            pick_up,
        }
    }
}

/// Put the end of each note of no length after its beginning.
///
/// Sorted with ends first, a tap (which is what a note recorded from a quick
/// key is) would end before it began and then sound until the pattern did. On
/// one position an end with nothing of its pitch sounding before it, where
/// that pitch begins, can only be the end of a note that begins there: the
/// list is the whole pattern, so nothing else could have begun it.
fn instants(events: &mut [(f64, NoteEvent)]) {
    let mut sounding = [false; 128];
    let mut i = 0;
    while i < events.len() {
        let at = events[i].0;
        let n = events[i..].iter().take_while(|(t, _)| *t == at).count();
        let here = &mut events[i..i + n];
        let mut k = 0;
        while k < here.len() {
            match here[k].1 {
                NoteEvent::Off { pitch, .. } if !sounding[usize::from(pitch & 127)] => {
                    let begins = |(_, e): &(f64, NoteEvent)| matches!(e, NoteEvent::On { pitch: p, .. } if *p == pitch);
                    if let Some(on) = here[k..].iter().position(begins) {
                        here[k..=k + on].rotate_left(1);
                        continue;
                    }
                }
                NoteEvent::Off { pitch, .. } => sounding[usize::from(pitch & 127)] = false,
                NoteEvent::On { pitch, .. } => sounding[usize::from(pitch & 127)] = true,
                _ => {}
            }
            k += 1;
        }
        i += n;
    }
}

/// The pitches of a set, low to high.
fn bits(set: [u64; 2]) -> impl Iterator<Item = u8> {
    set.into_iter().enumerate().flat_map(|(word, mut left)| {
        std::iter::from_fn(move || {
            (left != 0).then(|| {
                let bit = left.trailing_zeros();
                left &= left - 1;
                (word as u32 * 64 + bit) as u8
            })
        })
    })
}

/// Have sounding what `pattern` has sounding at `at`, and nothing else, with its
/// controllers where they are there. What already is goes on as it was.
fn carry_on(
    pattern: &PreviewPattern,
    at: f64,
    frame: u32,
    sounding: &mut [u64; 2],
    out: &mut Vec<NoteEvent>,
) {
    let held = pattern.held_at(at);
    for pitch in bits([sounding[0] & !held[0], sounding[1] & !held[1]]) {
        push(sounding, &NoteEvent::Off { frame, pitch, channel: 0 }, frame, out);
    }
    for &controller in &pattern.turned {
        let value = pattern.turned_to(controller, at);
        let cc = NoteEvent::Cc {
            frame,
            controller,
            value,
            channel: EVERY_CHANNEL,
        };
        push(sounding, &cc, frame, out);
    }
    for pitch in bits([held[0] & !sounding[0], held[1] & !sounding[1]]) {
        let velocity = pattern.struck(pitch, at);
        let on = NoteEvent::On {
            frame,
            pitch,
            velocity,
            channel: 0,
        };
        push(sounding, &on, frame, out);
        for ev in pattern.shaped(pitch, at).iter().flatten() {
            push(sounding, ev, frame, out);
        }
    }
}

/// Add one event at `frame`, keeping count of what is sounding. All of a preview
/// is on the first channel: it is one part, on one instrument.
fn push(sounding: &mut [u64; 2], ev: &NoteEvent, frame: u32, out: &mut Vec<NoteEvent>) {
    let down = |pitch: u8| sounding[usize::from(pitch >> 6 & 1)] >> (pitch & 63) & 1 == 1;
    let ev = match *ev {
        // The other half is for what ends notes.
        NoteEvent::Expression { pitch, .. } if !down(pitch) || out.len() >= EVENTS / 2 => return,
        NoteEvent::Expression { .. } => ev.on_frame(frame),
        NoteEvent::Mark { .. } | NoteEvent::Cc { .. } if out.len() < EVENTS / 2 => {
            ev.on_frame(frame)
        }
        NoteEvent::On {
            pitch, velocity, ..
        } => {
            if out.len() >= EVENTS / 2 {
                return;
            }
            sounding[usize::from(pitch >> 6 & 1)] |= 1 << (pitch & 63);
            NoteEvent::On {
                frame,
                pitch,
                velocity,
                channel: 0,
            }
        }
        NoteEvent::Off { pitch, .. } => {
            sounding[usize::from(pitch >> 6 & 1)] &= !(1 << (pitch & 63));
            NoteEvent::Off { frame, pitch, channel: 0 }
        }
        _ => return,
    };
    if out.len() < out.capacity() {
        out.push(ev);
    }
}

/// End everything that is sounding.
fn release(sounding: &mut [u64; 2], frame: u32, out: &mut Vec<NoteEvent>) {
    for (word, bits) in sounding.iter_mut().enumerate() {
        while *bits != 0 {
            let pitch = (word as u32 * 64 + bits.trailing_zeros()) as u8;
            *bits &= *bits - 1;
            if out.len() < out.capacity() {
                out.push(NoteEvent::Off { frame, pitch, channel: 0 });
            }
        }
    }
}
