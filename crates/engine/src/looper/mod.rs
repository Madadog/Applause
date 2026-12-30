//! **The looper**: loops recorded, launched and added to while they play.
//!
//! A *loop* belongs to a track and is heard through its instrument, its chain
//! and its fader, like a clip. Unlike a clip it has no place on the timeline:
//! it goes round from when it is launched until it is stopped, whether or not
//! the song is moving, and while it does it is heard **instead of** the
//! track's own clips.
//!
//! # What is the document's, and what is not
//!
//! The loops a song has, and what is in them, are part of the document and
//! reach the engine in its [`Program`](crate::Program) like everything else
//! ([`LoopPlan`]). Which of them is going round, since when, and what is being
//! recorded, is a performance, and lives here.
//!
//! Between the two is a gap: a loop closes on an exact sample and has to sound
//! on the next, and the document cannot hear of it for a frame or more. So a
//! recording is made on a [`Reel`] both threads can see, the loop is played
//! straight off it, and when a program arrives that has the recording in it
//! ([`LoopLayer::take`]) the one fades into the other. They are the same
//! samples, so there is nothing to hear.
//!
//! # Where things happen
//!
//! | | |
//! |---|---|
//! | `clock` | what beat it is, with or without the song |
//! | `voice` | which sample of a loop is heard on each frame |
//! | `rec` | where what comes in is put, and what is done at the edges |
//! | `deck` | one track: what is due, and on which frame |
//!
//! The audio thread allocates nothing and drops nothing: whatever it is done
//! with goes back through the [mail](LoopHandle::events). Unused, the whole of
//! it is one comparison a block.
//!
//! **A bounce does not hear it.** Only the timeline is rendered.

mod clock;
mod deck;
mod plan;
mod rec;
mod tape;
mod voice;

use std::collections::VecDeque;
use std::sync::atomic::{fence, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::Arc;

use applause_plugin::NoteEvent;
use rtrb::{Consumer, Producer, RingBuffer};

use crate::id::NodeId;
use crate::program::Program;

use clock::{Clock, Roll};
use deck::{Act, Bench, Deck, Next, Run};
use rec::{Heard, Rec, Stage, Times, EARLY};
use voice::Voice;

pub(crate) use deck::Hush;

pub use clock::{tempo_of, When};
pub use plan::{LoopAudio, LoopBody, LoopLayer, LoopNote, LoopPlan, SHORTEST};
pub use rec::{After, Take};
pub use tape::{NoteTape, Reel, Tape};

/// Tracks that can have a loop going at once.
pub const MAX_DECKS: usize = 64;
/// Messages either way. Launching a scene is one a track, and what comes back
/// is drained every frame.
const SLOTS: usize = 1024;

/// What the session asks for.
enum Msg {
    /// Somewhere to keep it all: the first message there is.
    Room(Box<Room>),
    Setup(Setup),
    Record(Box<RecordLoop>),
    Close {
        node: NodeId,
        when: When,
        after: After,
        spare: Option<Take>,
    },
    Dub(Box<RecordLoop>),
    EndDub(NodeId),
    Launch {
        node: NodeId,
        id: u64,
        when: When,
    },
    Stop {
        node: Option<NodeId>,
        when: When,
        over: f64,
    },
    Mute {
        node: NodeId,
        muted: bool,
    },
    Discard(NodeId),
    Forget(u64),
    Halt,
}

/// How the looper is set up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    /// How long after it was played to the beat a sound arrives at the input,
    /// in samples: the way out and the way back.
    pub audio_late: u32,
    /// The same for keys, which have only the way out.
    pub keys_late: u32,
    /// Whether loops go on when the transport is stopped.
    pub run_on: bool,
    /// What is left of the older layers for each lap recorded over them.
    pub feedback: f32,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            audio_late: 0,
            keys_late: 0,
            run_on: false,
            feedback: 1.0,
        }
    }
}

/// A recording to be made, for [`LoopHandle::record`] and
/// [`LoopHandle::dub`].
#[derive(Clone)]
pub struct RecordLoop {
    pub node: NodeId,
    /// The loop it will be.
    pub id: u64,
    pub take: Take,
    /// The device channels to record, left and right.
    pub inputs: [u32; 2],
    /// Whether to hear the input through the track meanwhile.
    pub monitor: bool,
    pub when: When,
    /// Close by itself after so many bars.
    pub bars: Option<f64>,
    /// Whether the loop says what the tempo is.
    pub free: bool,
    /// Bars to count before it, if nothing is going yet.
    pub count_in: u32,
    /// The grid notes are moved to, in beats; 0 for none.
    pub grid: f64,
    pub after: After,
    /// What to record on top with, for [`After::Dub`].
    pub spare: Option<Take>,
}

impl RecordLoop {
    pub fn new(node: NodeId, id: u64, take: Take) -> Self {
        Self {
            node,
            id,
            take,
            inputs: [0, 1],
            monitor: false,
            when: When::Bar,
            bars: None,
            free: false,
            count_in: 0,
            grid: 0.0,
            after: After::Play,
            spare: None,
        }
    }
}

/// Something that happened, on the sample it did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopEvent {
    pub node: NodeId,
    /// The loop it happened to.
    pub id: u64,
    /// Where the song was, if it was moving.
    pub song: Option<i64>,
    /// The looper's own count of samples.
    pub at: i64,
    /// The looper's beat.
    pub beat: f64,
    pub what: What,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    /// The song has started from where the event says, or got there in a jump;
    /// or it has stopped there, or left.
    Song(bool),
    /// A recording has begun: on top of the loop, or the loop's own.
    Recording {
        take: u64,
        dub: bool,
    },
    /// The first time round is over. The audio is not all there yet.
    Closed {
        len: f64,
        frames: i64,
        /// The tempo it set, if it set one.
        tempo: Option<f64>,
    },
    /// A recording is whole and can be read off its reel.
    Recorded(Recorded),
    /// A recording came to nothing.
    Lost {
        take: u64,
    },
    /// A loop is heard from here, so far into its lap, in beats.
    Started {
        phase: f64,
    },
    /// A loop is heard no more, or dies away from here over so many beats.
    Stopped {
        over: f64,
    },
    Muted(bool),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recorded {
    pub take: u64,
    /// On top of a loop that was there.
    pub dub: bool,
    pub len: f64,
    /// Where on the tape the lap is.
    pub frames: u64,
    pub offset: u64,
    /// What recording it left of the layers beneath it.
    pub left: f32,
}

/// What comes back.
enum Back {
    Event(LoopEvent),
    /// To be dropped where dropping is allowed.
    Plan(#[allow(dead_code)] Arc<LoopPlan>),
    Reel(#[allow(dead_code)] Reel),
    Msg(#[allow(dead_code)] Msg),
}

/// The audio thread's end of what goes back.
pub(crate) struct Mail {
    tx: Producer<Back>,
    /// What the ring had no room for. Its own room is made beforehand.
    waiting: VecDeque<Back>,
    pub(crate) feedback: f32,
}

impl Mail {
    fn send(&mut self, back: Back) {
        if let Err(rtrb::PushError::Full(back)) = self.tx.push(back) {
            match self.waiting.len() < self.waiting.capacity() {
                true => self.waiting.push_back(back),
                // Nobody has looked for a very long time. A leak is better
                // than a free in the callback.
                false => std::mem::forget(back),
            }
        }
    }

    fn flush(&mut self) {
        while let Some(back) = self.waiting.pop_front() {
            if let Err(rtrb::PushError::Full(back)) = self.tx.push(back) {
                self.waiting.push_front(back);
                return;
            }
        }
    }

    pub(crate) fn say(&mut self, ev: LoopEvent) {
        self.send(Back::Event(ev));
    }

    pub(crate) fn drop_plan(&mut self, plan: Arc<LoopPlan>) {
        self.send(Back::Plan(plan));
    }

    pub(crate) fn drop_reel(&mut self, reel: Reel) {
        self.send(Back::Reel(reel));
    }

    pub(crate) fn drop_rec(&mut self, rec: Rec) {
        self.drop_reel(rec.reel);
        if let Some(spare) = rec.spare {
            self.drop_reel(spare.reel);
        }
    }

    pub(crate) fn bin(&mut self, voice: Voice) {
        if let Some(plan) = voice.plan {
            self.drop_plan(plan);
        }
        for live in voice.lives.into_iter().flatten() {
            self.drop_reel(live.reel);
        }
    }

    /// A recording is whole.
    pub(crate) fn finish(&mut self, node: NodeId, rec: Rec, times: &Times) {
        self.say(LoopEvent {
            node,
            id: rec.id,
            song: None,
            at: rec.end_abs,
            beat: rec.end.unwrap_or(0.0),
            what: What::Recorded(rec.recorded(times)),
        });
        self.drop_rec(rec);
    }
}

/// What a deck is doing, for a display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeckState {
    #[default]
    Idle,
    /// Waiting for the line a recording starts on.
    Waiting,
    Recording,
    Playing,
    /// Playing, and recording on top.
    Dubbing,
}

/// What it will do on the next line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeckNext {
    #[default]
    Nothing,
    Launch,
    Stop,
    /// The recording closes.
    Close,
    /// The recording begins.
    Begin,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeckReading {
    pub node: u64,
    pub state: DeckState,
    pub next: DeckNext,
    /// The loop it is doing it with, and the one it will launch.
    pub id: u64,
    pub next_id: u64,
    /// How far round it is, in beats, and how long a lap is: 0 while that is
    /// not known.
    pub beat: f64,
    pub len: f64,
    /// Beats until [`next`](Self::next).
    pub due: f64,
    pub muted: bool,
}

/// One deck's readout.
#[derive(Default)]
struct Dial {
    /// Odd while it is being written.
    seq: AtomicU32,
    node: AtomicU64,
    flags: AtomicU32,
    id: AtomicU64,
    next_id: AtomicU64,
    beat: AtomicU64,
    len: AtomicU64,
    due: AtomicU64,
}

/// What the looper is doing, published every block it is used.
pub struct Board {
    decks: Box<[Dial]>,
    live: AtomicUsize,
    /// The clock: its beat, the bar line before it, a bar and a beat of the
    /// meter, the tempo, and whether it runs alone.
    clock: [AtomicU64; 5],
    flags: AtomicU32,
}

/// The looper's clock, as a reader sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoopClock {
    pub running: bool,
    /// With the song stopped.
    pub alone: bool,
    /// Counting in.
    pub counting: bool,
    /// The song is to start on the next bar line.
    pub holding: bool,
    pub beat: f64,
    /// The bar line at or before it.
    pub line: f64,
    pub bar: f64,
    /// A beat of the meter, in quarter notes.
    pub unit: f64,
    pub bpm: f64,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            decks: (0..MAX_DECKS).map(|_| Dial::default()).collect(),
            live: AtomicUsize::new(0),
            clock: Default::default(),
            flags: AtomicU32::new(0),
        }
    }
}

const fn bits(v: f64) -> u64 {
    v.to_bits()
}

impl Board {
    /// Every deck that is doing something.
    pub fn decks(&self) -> impl Iterator<Item = DeckReading> + '_ {
        let live = self.live.load(Acquire).min(MAX_DECKS);
        self.decks[..live].iter().filter_map(Dial::read)
    }

    pub fn deck(&self, node: NodeId) -> DeckReading {
        let idle = DeckReading {
            node: node.0,
            ..DeckReading::default()
        };
        self.decks().find(|d| d.node == node.0).unwrap_or(idle)
    }

    pub fn clock(&self) -> LoopClock {
        let get = |i: usize| f64::from_bits(self.clock[i].load(Relaxed));
        let flags = self.flags.load(Relaxed);
        LoopClock {
            running: flags & 1 != 0,
            alone: flags & 2 != 0,
            counting: flags & 4 != 0,
            holding: flags & 8 != 0,
            beat: get(0),
            line: get(1),
            bar: get(2),
            unit: get(3),
            bpm: get(4),
        }
    }
}

impl Dial {
    fn read(&self) -> Option<DeckReading> {
        for _ in 0..8 {
            let seq = self.seq.load(Acquire);
            let flags = self.flags.load(Relaxed);
            let of = |a: &AtomicU64| f64::from_bits(a.load(Relaxed));
            let got = DeckReading {
                node: self.node.load(Relaxed),
                state: match flags & 15 {
                    1 => DeckState::Waiting,
                    2 => DeckState::Recording,
                    3 => DeckState::Playing,
                    4 => DeckState::Dubbing,
                    _ => DeckState::Idle,
                },
                next: match flags >> 4 & 15 {
                    1 => DeckNext::Launch,
                    2 => DeckNext::Stop,
                    3 => DeckNext::Close,
                    4 => DeckNext::Begin,
                    _ => DeckNext::Nothing,
                },
                muted: flags & 256 != 0,
                id: self.id.load(Relaxed),
                next_id: self.next_id.load(Relaxed),
                beat: of(&self.beat),
                len: of(&self.len),
                due: of(&self.due),
            };
            fence(Acquire);
            if seq & 1 == 0 && self.seq.load(Relaxed) == seq {
                return Some(got);
            }
            std::hint::spin_loop();
        }
        None
    }

    fn write(&self, r: &DeckReading) {
        let seq = self.seq.load(Relaxed);
        self.seq.store(seq.wrapping_add(1), Relaxed);
        fence(Release);
        let flags = r.state as u32 | (r.next as u32) << 4 | u32::from(r.muted) << 8;
        self.node.store(r.node, Relaxed);
        self.flags.store(flags, Relaxed);
        self.id.store(r.id, Relaxed);
        self.next_id.store(r.next_id, Relaxed);
        self.beat.store(bits(r.beat), Relaxed);
        self.len.store(bits(r.len), Relaxed);
        self.due.store(bits(r.due), Relaxed);
        self.seq.store(seq.wrapping_add(2), Release);
    }
}

/// The session's end.
pub struct LoopHandle {
    tx: Producer<Msg>,
    back: Consumer<Back>,
    board: Arc<Board>,
    max_block: usize,
    /// Whether there is somewhere for it to happen yet.
    roomy: bool,
    /// Sent once there is.
    setup: Setup,
    told: Option<Setup>,
}

impl LoopHandle {
    pub fn board(&self) -> &Arc<Board> {
        &self.board
    }

    pub fn setup(&mut self, setup: Setup) {
        self.setup = setup;
        if self.roomy {
            self.tell();
        }
    }

    fn tell(&mut self) {
        if self.told != Some(self.setup) && self.tx.push(Msg::Setup(self.setup)).is_ok() {
            self.told = Some(self.setup);
        }
    }

    /// `false` if the ring is full, which is an engine nobody is running.
    fn send(&mut self, msg: Msg) -> bool {
        if !self.roomy {
            let room = Msg::Room(Box::new(Room::new(self.max_block)));
            self.roomy = self.tx.push(room).is_ok();
        }
        self.tell();
        self.tx.push(msg).is_ok()
    }

    /// Record a loop's first time round.
    #[must_use]
    pub fn record(&mut self, rec: RecordLoop) -> bool {
        self.send(Msg::Record(Box::new(rec)))
    }

    /// Close the loop being recorded on `node`, on the line `when` says — or on
    /// the last one, if it has only just gone.
    #[must_use]
    pub fn close(&mut self, node: NodeId, when: When, after: After, spare: Option<Take>) -> bool {
        self.send(Msg::Close {
            node,
            when,
            after,
            spare,
        })
    }

    /// Record on top of what is playing on the node, from now.
    #[must_use]
    pub fn dub(&mut self, rec: RecordLoop) -> bool {
        self.send(Msg::Dub(Box::new(rec)))
    }

    #[must_use]
    pub fn end_dub(&mut self, node: NodeId) -> bool {
        self.send(Msg::EndDub(node))
    }

    /// Play loop `id` from its top on the next line, in place of what is
    /// playing there.
    #[must_use]
    pub fn launch(&mut self, node: NodeId, id: u64, when: When) -> bool {
        self.send(Msg::Launch { node, id, when })
    }

    /// Stop what is playing on `node`, or everywhere, fading over so many
    /// beats.
    #[must_use]
    pub fn stop(&mut self, node: Option<NodeId>, when: When, over: f64) -> bool {
        self.send(Msg::Stop { node, when, over })
    }

    #[must_use]
    pub fn mute(&mut self, node: NodeId, muted: bool) -> bool {
        self.send(Msg::Mute { node, muted })
    }

    /// Forget the recording being made on `node`.
    #[must_use]
    pub fn discard(&mut self, node: NodeId) -> bool {
        self.send(Msg::Discard(node))
    }

    /// Recording `take` is not in the document, and will not be: it was filed
    /// and taken back before the audio thread had heard of it.
    #[must_use]
    pub fn forget(&mut self, take: u64) -> bool {
        self.send(Msg::Forget(take))
    }

    /// Stop everything on the spot, keeping what there is of every recording up
    /// to its last whole beat.
    #[must_use]
    pub fn halt(&mut self) -> bool {
        self.send(Msg::Halt)
    }

    /// What has happened since this was last asked; and whatever the audio
    /// thread is done with is dropped here.
    pub fn events(&mut self) -> Vec<LoopEvent> {
        self.tell();
        let mut out = Vec::new();
        while let Ok(back) = self.back.pop() {
            if let Back::Event(ev) = back {
                out.push(ev);
            }
        }
        out
    }
}

/// Everything the looper needs that has a size, made by the session the first
/// time it is used.
struct Room {
    decks: Vec<Deck>,
    bench: Bench,
    waiting: VecDeque<Back>,
}

impl Room {
    fn new(max_block: usize) -> Self {
        Self {
            decks: Vec::with_capacity(MAX_DECKS),
            bench: Bench::new(max_block),
            waiting: VecDeque::with_capacity(SLOTS),
        }
    }
}

/// The transport and the input, as the engine has them for one callback.
#[derive(Clone, Copy)]
pub(crate) struct Now<'a> {
    pub program: &'a Program,
    pub playhead: u64,
    pub playing: bool,
}

impl<'a> Now<'a> {
    fn roll(&self) -> Roll<'a> {
        Roll {
            map: &self.program.song().map,
            playhead: self.playhead,
            playing: self.playing,
        }
    }
}

/// What a node's input is, for one block.
#[derive(Clone, Copy)]
pub(crate) struct Input<'a> {
    pub samples: &'a [f32],
    pub frames: usize,
    pub channels: usize,
    pub live: &'a [NoteEvent],
}

/// The audio thread's end.
pub(crate) struct Looper {
    rx: Consumer<Msg>,
    mail: Mail,
    board: Arc<Board>,
    room: Option<Box<Room>>,
    clock: Clock,
    setup: Setup,
    times: Times,
    rate: f64,
    /// Click until this beat whatever the metronome is set to.
    count: f64,
    /// Start the song when the clock gets here.
    hold: Option<f64>,
    /// The program has changed since the last block.
    stale: bool,
}

pub(crate) fn pair(rate: f32, max_block: usize) -> (Looper, LoopHandle) {
    let (tx, rx) = RingBuffer::new(SLOTS);
    let (back_tx, back) = RingBuffer::new(SLOTS);
    let board = Arc::new(Board::default());
    let looper = Looper {
        rx,
        mail: Mail {
            tx: back_tx,
            waiting: VecDeque::new(),
            feedback: 1.0,
        },
        board: Arc::clone(&board),
        room: None,
        clock: Clock::default(),
        setup: Setup::default(),
        times: Times::new(rate),
        rate: f64::from(rate),
        count: f64::NEG_INFINITY,
        hold: None,
        stale: true,
    };
    let handle = LoopHandle {
        tx,
        back,
        board,
        max_block,
        roomy: false,
        setup: Setup::default(),
        told: None,
    };
    (looper, handle)
}

const NO_INPUT: Input<'static> = Input {
    samples: &[],
    frames: 0,
    channels: 0,
    live: &[],
};

impl Looper {
    /// Whether any of this has to be thought about.
    #[inline]
    pub fn idle(&self) -> bool {
        self.room.as_ref().is_none_or(|r| r.decks.is_empty()) && self.rx.is_empty()
    }

    /// Whether there is something for [`pump`](Self::pump) to take.
    #[inline]
    pub fn asked(&self) -> bool {
        !self.rx.is_empty()
    }

    fn with(&mut self, now: &Now<'_>, k: usize, f: impl FnOnce(&mut Deck, &mut Run<'_, '_>)) {
        let Some(room) = self.room.as_deref_mut() else {
            return;
        };
        let Room { decks, bench, .. } = room;
        let deck = &mut decks[k];
        let mut run = Run {
            clock: &mut self.clock,
            roll: now.roll(),
            n: 0,
            times: self.times,
            heard: heard(&NO_INPUT, &self.setup),
            plans: deck
                .index
                .and_then(|i| now.program.nodes().get(i))
                .map_or(&[], |p| &p.loops),
            bench,
            mail: &mut self.mail,
            rate: self.rate,
        };
        f(deck, &mut run);
    }

    /// Take what the session has asked for. At the top of a callback, after the
    /// transport's own commands.
    pub fn pump(&mut self, now: &Now<'_>) {
        while let Ok(msg) = self.rx.pop() {
            match msg {
                // The first message there is, so nothing is replaced and what
                // was there has nothing in it to free.
                Msg::Room(mut room) if self.room.is_none() => {
                    std::mem::swap(&mut self.mail.waiting, &mut room.waiting);
                    self.room = Some(room);
                }
                Msg::Room(room) => self.mail.send(Back::Msg(Msg::Room(room))),
                Msg::Setup(setup) => {
                    self.setup = setup;
                    self.mail.feedback = setup.feedback.clamp(0.0, 1.0);
                }
                msg => self.act(now, msg),
            }
        }
    }

    fn act(&mut self, now: &Now<'_>, msg: Msg) {
        match msg {
            Msg::Record(ask) => {
                let Some(k) = self.deck(now, ask.node) else {
                    return self.mail.send(Back::Msg(Msg::Record(ask)));
                };
                let roll = now.roll();
                // The first thing there is: on the spot, or after a count.
                let mut lead = 0.0;
                if !self.clock.on {
                    let bar = {
                        let mut probe = self.clock;
                        probe.start(&roll, 0.0);
                        probe.pulse(&roll).bar(0.0)
                    };
                    if !now.playing {
                        lead = f64::from(ask.count_in) * bar;
                    }
                    self.clock.start(&roll, lead);
                }
                let pulse = self.clock.pulse(&roll);
                let here = pulse.beat(0);
                let start = match lead > 0.0 {
                    true => 0.0,
                    false => pulse.next(here, ask.when),
                };
                if lead > 0.0 {
                    self.count = start;
                }
                let bars = ask.bars.map(|b| b * pulse.bar(start));
                self.with(now, k, |deck, run| {
                    // A second press is a change of mind about the first.
                    if deck.rec.is_some() {
                        deck.discard(run);
                    }
                    let take = ask.take.clone();
                    let mut rec = Rec::new(ask.id, take, ask.inputs, ask.monitor, ask.grid);
                    (rec.start, rec.origin) = (start, start);
                    rec.end = bars.map(|b| start + b);
                    rec.free = ask.free;
                    rec.after = ask.after;
                    rec.spare = ask.spare.clone();
                    deck.rec = Some(rec);
                    deck.next = None;
                });
                self.mail.send(Back::Msg(Msg::Record(ask)));
            }
            Msg::Close {
                node,
                when,
                after,
                spare,
            } => {
                let Some(k) = self.find(node) else {
                    if let Some(spare) = spare {
                        self.mail.drop_reel(spare.reel);
                    }
                    return;
                };
                let mut spare = spare;
                self.with(now, k, |deck, run| {
                    let pulse = run.clock.pulse(&run.roll);
                    let here = pulse.beat(0);
                    match &deck.rec {
                        Some(rec) if rec.stage == Stage::Waiting => return deck.discard(run),
                        Some(rec) if !rec.dub => {
                            let when = if rec.free { When::Now } else { when };
                            deck.closing(&pulse, here, when);
                        }
                        _ => return,
                    }
                    if let Some(rec) = &mut deck.rec {
                        rec.after = after;
                        std::mem::swap(&mut rec.spare, &mut spare);
                    }
                });
                if let Some(spare) = spare {
                    self.mail.drop_reel(spare.reel);
                }
            }
            Msg::Dub(ask) => {
                if let Some(k) = self.find(ask.node) {
                    self.with(now, k, |deck, run| {
                        let take = ask.take.clone();
                        let mut rec = Rec::new(ask.id, take, ask.inputs, ask.monitor, ask.grid);
                        rec.feedback = run.mail.feedback;
                        deck.dub(run, rec, 0);
                    });
                }
                self.mail.send(Back::Msg(Msg::Dub(ask)));
            }
            Msg::EndDub(node) => {
                if let Some(k) = self.find(node) {
                    self.with(now, k, |deck, run| deck.end_dub(run, 0));
                }
            }
            Msg::Launch { node, id, when } => {
                let Some(k) = self.deck(now, node) else {
                    return;
                };
                if !self.clock.on {
                    self.clock.start(&now.roll(), 0.0);
                }
                let pulse = self.clock.pulse(&now.roll());
                let at = pulse.next(pulse.beat(0), when);
                self.with(now, k, |deck, run| {
                    // A recording gives way to it: the first time round closes
                    // where the other starts.
                    match &deck.rec {
                        Some(rec) if rec.stage == Stage::Waiting => deck.discard(run),
                        Some(rec) if !rec.dub => {
                            let pulse = run.clock.pulse(&run.roll);
                            deck.closing(&pulse, at, when);
                        }
                        _ => {}
                    }
                    deck.next = Some(Next {
                        at,
                        act: Act::Launch(id),
                    });
                });
            }
            Msg::Stop { node, when, over } => {
                if !self.clock.on {
                    return;
                }
                let pulse = self.clock.pulse(&now.roll());
                let at = pulse.next(pulse.beat(0), when);
                for k in 0..self.len() {
                    self.with(now, k, |deck, run| {
                        if node.is_some_and(|n| n != deck.node) {
                            return;
                        }
                        match &deck.rec {
                            Some(rec) if rec.stage == Stage::Waiting => deck.discard(run),
                            Some(rec) if !rec.dub => {
                                let pulse = run.clock.pulse(&run.roll);
                                let when = if rec.free { When::Now } else { when };
                                deck.closing(&pulse, at, when);
                                if let Some(rec) = &mut deck.rec {
                                    rec.after = After::Stop;
                                }
                            }
                            _ => {}
                        }
                        deck.next = deck.now.is_some().then_some(Next {
                            at,
                            act: Act::Stop(over),
                        });
                    });
                }
            }
            Msg::Mute { node, muted } => {
                if let Some(k) = self.find(node) {
                    self.with(now, k, |deck, run| deck.set_mute(run, muted));
                }
            }
            Msg::Discard(node) => {
                if let Some(k) = self.find(node) {
                    self.with(now, k, |deck, run| deck.discard(run));
                }
            }
            Msg::Forget(take) => {
                for k in 0..self.len() {
                    self.with(now, k, |deck, run| deck.forget(run, take));
                }
            }
            Msg::Halt => self.halt(now),
            Msg::Room(_) | Msg::Setup(_) => {}
        }
    }

    fn len(&self) -> usize {
        self.room.as_ref().map_or(0, |r| r.decks.len())
    }

    fn find(&self, node: NodeId) -> Option<usize> {
        self.room
            .as_ref()?
            .decks
            .iter()
            .position(|d| d.node == node)
    }

    /// The node's deck, put there if there was none. `None` if the program has
    /// no such node or there is no more room.
    fn deck(&mut self, now: &Now<'_>, node: NodeId) -> Option<usize> {
        let index = now.program.node_index(node);
        let room = self.room.as_deref_mut()?;
        if let Some(k) = room.decks.iter().position(|d| d.node == node) {
            return Some(k);
        }
        if index.is_none() || room.decks.len() == room.decks.capacity() {
            return None;
        }
        let mut deck = Deck::new(node);
        deck.index = index;
        room.decks.push(deck);
        Some(room.decks.len() - 1)
    }

    // --- the transport ------------------------------------------------------

    /// The beat to start the song on, so that it and the loops are in step:
    /// `None` if there is nothing to be in step with.
    pub fn hold(&mut self, now: &Now<'_>) -> bool {
        if !self.clock.alone() || self.idle() {
            return false;
        }
        self.hold = Some(self.clock.until_in_step(&now.roll()));
        true
    }

    pub fn let_go(&mut self) {
        self.hold = None;
    }

    /// Frames until the song is to start, if it is waiting to.
    pub fn held_for(&self, now: &Now<'_>) -> Option<i64> {
        let beat = self.hold?;
        if self.len() == 0 {
            return Some(0);
        }
        Some(self.clock.pulse(&now.roll()).frame(beat))
    }

    /// The song has started where `now` says.
    pub fn started(&mut self, now: &Now<'_>) {
        self.hold = None;
        if !self.clock.on {
            return;
        }
        let roll = now.roll();
        let beat = self
            .clock
            .pulse(&Roll {
                playing: false,
                ..roll
            })
            .beat(0);
        self.clock.follow(&roll, beat);
        self.song(now, true);
    }

    /// Say that the song is going, or is not, from where it is.
    fn song(&mut self, now: &Now<'_>, going: bool) {
        self.mail.say(LoopEvent {
            node: NodeId(0),
            id: 0,
            song: Some(now.playhead as i64),
            at: self.clock.abs,
            beat: self.clock.pulse(&now.roll()).beat(0),
            what: What::Song(going),
        });
    }

    /// The song has stopped where `now` says it is.
    pub fn stopped(&mut self, now: &Now<'_>) {
        if !self.clock.on {
            return;
        }
        self.clock.stopped(&now.roll());
        self.song(now, false);
        if !self.setup.run_on {
            self.halt(now);
        }
    }

    /// Stop it all now. A loop being recorded is kept, up to the last line.
    pub fn halt(&mut self, now: &Now<'_>) {
        self.hold = None;
        for k in 0..self.len() {
            self.with(now, k, |deck, run| {
                let at = run.clock.pulse(&run.roll).beat(0);
                match &deck.rec {
                    Some(rec) if rec.stage == Stage::Waiting => deck.discard(run),
                    Some(rec) if !rec.dub => {
                        if let Some(rec) = &mut deck.rec {
                            rec.after = After::Stop;
                            rec.cut = true;
                            let pulse = run.clock.pulse(&run.roll);
                            let unit = pulse.unit();
                            let units = ((at - rec.start + pulse.near()) / unit).floor();
                            // What there is, in whole beats; under one, none.
                            rec.end = Some(match rec.free {
                                true => at,
                                false => rec.start + units.max(0.0) * unit,
                            });
                        }
                    }
                    _ => {}
                }
                deck.next = Some(Next {
                    at,
                    act: Act::Stop(0.0),
                });
            });
        }
    }

    /// The song is somewhere else now: `before` is where it was.
    pub fn moved(&mut self, before: &Now<'_>, now: &Now<'_>) {
        if !self.clock.on {
            return;
        }
        if !now.playing {
            return self.clock.remeasure(&now.roll());
        }
        self.clock.keep_line(&before.roll());
        let beat = self.clock.pulse(&before.roll()).beat(0);
        self.song(before, false);
        self.clock.follow(&now.roll(), beat);
        self.song(now, true);
    }

    /// A new program is in place of `before`.
    pub fn swapped(&mut self, before: &Now<'_>, now: &Now<'_>) {
        if self.len() == 0 {
            return;
        }
        self.stale = true;
        if now.playing {
            let (was, is) = (before.roll(), now.roll());
            let (a, b) = (
                was.map.at(was.playhead as i64),
                is.map.at(is.playhead as i64),
            );
            let sent = was.playhead != is.playhead;
            if sent || (a.beat - b.beat).abs() > 1e-6 || a.meter != b.meter {
                self.moved(before, now);
            }
        }
    }

    // --- a block ------------------------------------------------------------

    /// One pair of hands. Where one track is being recorded and the next has
    /// been asked for, the keys are the first one's until the line the second
    /// begins on, and the second one's from there.
    fn share_keys(&mut self) {
        let Some(room) = self.room.as_deref_mut() else {
            return;
        };
        for k in 0..room.decks.len() {
            let Some(start) = room.decks[k].keys_from() else {
                continue;
            };
            let mut turn = (f64::NEG_INFINITY, f64::INFINITY);
            let others = room.decks.iter().enumerate().filter(|(j, _)| *j != k);
            for other in others.filter_map(|(_, d)| d.keys_from()) {
                if other < start - 1e-6 {
                    turn.0 = start - EARLY;
                } else if other > start + 1e-6 {
                    turn.1 = turn.1.min(other - EARLY);
                }
            }
            if let Some(rec) = &mut room.decks[k].rec {
                rec.turn = turn;
            }
        }
    }

    /// Before the nodes run.
    pub fn begin(&mut self, now: &Now<'_>) {
        if self.len() == 0 {
            return;
        }
        self.mail.flush();
        self.share_keys();
        if !std::mem::take(&mut self.stale) {
            return;
        }
        // A loop that set the tempo is let go of once the document has it.
        if self.clock.held {
            let known = self.room.as_ref().is_some_and(|room| {
                room.decks.iter().any(|d| {
                    let id = d.now.as_ref().map(|v| v.id);
                    now.program.node_index(d.node).is_some_and(|i| {
                        now.program.nodes()[i]
                            .loops
                            .iter()
                            .any(|p| Some(p.id) == id)
                    })
                })
            });
            self.clock.held = !known;
        }
        if !now.playing {
            self.clock.remeasure(&now.roll());
        }
        for k in 0..self.len() {
            if let Some(room) = self.room.as_deref_mut() {
                let deck = &mut room.decks[k];
                deck.index = now.program.node_index(deck.node);
                if deck.index.is_none() {
                    deck.clear(&mut self.mail, &self.times);
                    continue;
                }
            }
            self.with(now, k, |deck, run| deck.adopt(run));
        }
    }

    /// The deck on node `i`, if it has one.
    #[inline]
    pub fn on(&self, i: usize) -> Option<usize> {
        let room = self.room.as_ref()?;
        room.decks.iter().position(|d| d.index == Some(i))
    }

    /// Hand the instrument of deck `k` what is being played, if it is being
    /// recorded there — and the end of what it was handed, whenever that comes.
    pub fn pass(
        &mut self,
        k: usize,
        now: &Now<'_>,
        live: &[NoteEvent],
        events: &mut Vec<NoteEvent>,
    ) {
        if live.is_empty() {
            return;
        }
        let roll = now.roll();
        let pulse = self.clock.pulse(&roll);
        let late = i64::from(self.setup.keys_late);
        if let Some(room) = self.room.as_deref_mut() {
            room.decks[k].pass(live, |f| pulse.beat(i64::from(f) - late), events);
        }
    }

    /// Play and record deck `k` for a block: audio added to `l` and `r`, notes
    /// left in [`notes`](Self::notes).
    pub fn run(
        &mut self,
        k: usize,
        now: &Now<'_>,
        input: &Input<'_>,
        hears: bool,
        l: &mut [f32],
        r: &mut [f32],
    ) -> Hush {
        let Some(room) = self.room.as_deref_mut() else {
            return Hush::default();
        };
        let Room { decks, bench, .. } = room;
        let deck = &mut decks[k];
        if let (Some(rec), false) = (deck.taking(), hears) {
            if rec.monitor && matches!(rec.reel, Reel::Audio(_)) {
                let inputs = rec.inputs;
                for f in 0..input.frames.min(l.len()) {
                    let read = |c: u32| match (c as usize) < input.channels {
                        true => input.samples[f * input.channels + c as usize],
                        false => 0.0,
                    };
                    l[f] += read(inputs[0]);
                    r[f] += read(inputs[1]);
                }
            }
        }
        let mut run = Run {
            clock: &mut self.clock,
            roll: now.roll(),
            n: l.len(),
            times: self.times,
            heard: heard(input, &self.setup),
            plans: deck
                .index
                .and_then(|i| now.program.nodes().get(i))
                .map_or(&[], |p| &p.loops),
            bench,
            mail: &mut self.mail,
            rate: self.rate,
        };
        deck.run(&mut run, l, r)
    }

    /// What the last [`run`](Self::run) has for the instrument.
    pub fn notes(&self) -> &[NoteEvent] {
        self.room.as_ref().map_or(&[], |r| &r.bench.out)
    }

    /// The level of the track's own clips over it.
    pub fn clips(&self) -> &[f32] {
        self.room.as_ref().map_or(&[], |r| &r.bench.clips)
    }

    /// Whether a loop is holding notes on node `i`.
    pub fn sounding(&self, i: usize) -> bool {
        self.on(i)
            .is_some_and(|k| self.room.as_ref().is_some_and(|r| r.decks[k].sounding()))
    }

    /// Every note has been silenced from outside.
    pub fn silenced(&mut self) {
        for deck in self.room.iter_mut().flat_map(|r| &mut r.decks) {
            deck.counts = [0; applause_plugin::KEYS];
        }
    }

    /// The clicks due in this block that the song's own metronome will not
    /// give, each with whether it is the first of a bar.
    pub fn clicks(
        &self,
        now: &Now<'_>,
        n: usize,
        metronome: bool,
        mut click: impl FnMut(u32, bool),
    ) {
        if !self.clock.alone() || self.len() == 0 {
            return;
        }
        let pulse = self.clock.pulse(&now.roll());
        if !metronome && pulse.beat(0) >= self.count {
            return;
        }
        let mut beat = pulse.next(pulse.beat(0), When::Beat);
        loop {
            let frame = pulse.frame(beat);
            if frame >= n as i64 || (!metronome && beat >= self.count - pulse.near()) {
                return;
            }
            let bar = beat - pulse.line_before(beat);
            click(frame.max(0) as u32, bar < pulse.near() * 2.0);
            beat += pulse.unit();
        }
    }

    /// After the nodes have run: move on, and say where everything is.
    pub fn end(&mut self, now: &Now<'_>, n: usize) {
        if self.len() == 0 {
            return;
        }
        let roll = now.roll();
        self.clock.keep_line(&roll);
        self.publish(now, n);
        self.clock.abs += n as i64;
        let Some(room) = self.room.as_deref_mut() else {
            return;
        };
        // A deck with nothing left to do is taken away. It holds nothing, so
        // there is nothing to drop.
        let mut k = 0;
        while k < room.decks.len() {
            match room.decks[k].idle() {
                true => {
                    let _ = room.decks.swap_remove(k);
                }
                false => k += 1,
            }
        }
        if !room.decks.iter().any(Deck::busy) && self.hold.is_none() {
            self.clock.on = false;
            self.count = f64::NEG_INFINITY;
        }
        if room.decks.is_empty() {
            self.board.live.store(0, Release);
            self.board.flags.store(0, Relaxed);
        }
    }

    fn publish(&self, now: &Now<'_>, n: usize) {
        let pulse = self.clock.pulse(&now.roll());
        let beat = pulse.beat(n as i64);
        let decks = self.room.iter().flat_map(|r| &r.decks);
        let mut live = 0;
        for (dial, deck) in self.board.decks.iter().zip(decks) {
            dial.write(&deck.reading(beat));
            live += 1;
        }
        self.board.live.store(live, Release);
        let clock = [
            beat,
            pulse.line_before(beat),
            pulse.bar(beat),
            pulse.unit(),
            self.rate * 60.0 / pulse.per(),
        ];
        for (slot, v) in self.board.clock.iter().zip(clock) {
            slot.store(bits(v), Relaxed);
        }
        let flags = u32::from(self.clock.on)
            | u32::from(self.clock.alone()) << 1
            | u32::from(beat < self.count) << 2
            | u32::from(self.hold.is_some()) << 3;
        self.board.flags.store(flags, Relaxed);
    }
}

impl Deck {
    fn reading(&self, beat: f64) -> DeckReading {
        let mut out = DeckReading {
            node: self.node.0,
            muted: self.muted,
            ..DeckReading::default()
        };
        if let Some(v) = &self.now {
            out.state = DeckState::Playing;
            out.id = v.id;
            out.len = v.len;
            out.beat = (beat - v.origin).rem_euclid(v.len);
        }
        if let Some(next) = &self.next {
            out.due = next.at - beat;
            (out.next, out.next_id) = match next.act {
                Act::Launch(id) => (DeckNext::Launch, id),
                Act::Stop(_) => (DeckNext::Stop, 0),
            };
        }
        if let Some(rec) = &self.rec {
            match rec.stage {
                Stage::Waiting => {
                    if self.now.is_none() {
                        (out.state, out.id) = (DeckState::Waiting, rec.id);
                    }
                    (out.next, out.next_id) = (DeckNext::Begin, rec.id);
                    out.due = rec.start - beat;
                }
                _ if rec.dub => out.state = DeckState::Dubbing,
                _ => {
                    (out.state, out.id) = (DeckState::Recording, rec.id);
                    out.beat = beat - rec.start;
                    out.len = rec.end.map_or(0.0, |end| end - rec.start);
                    if let Some(end) = rec.end {
                        (out.next, out.due) = (DeckNext::Close, end - beat);
                    }
                }
            }
        }
        out
    }
}

fn heard<'a>(input: &Input<'a>, setup: &Setup) -> Heard<'a> {
    Heard {
        samples: input.samples,
        frames: input.frames,
        channels: input.channels,
        live: input.live,
        audio_late: i64::from(setup.audio_late),
        keys_late: i64::from(setup.keys_late),
    }
}
