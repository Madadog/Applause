//! **One plugin's block, shared by two processes**: what it is asked, what it
//! answers, and how each side waits for the other. The only place where the
//! audio thread waits for anything.
//!
//! # The protocol
//!
//! There is one asker (the engine's half of the plugin, which is `&mut` while it
//! asks) and one answerer (a thread in the plugin's process that does nothing
//! else). They share a page or two of memory with two numbers in it:
//!
//! ```text
//!   asker                                 answerer
//!   ─────                                 ────────
//!   writes To                             sleeps while `ask` is the number
//!   ask ← n      (release), wakes  ────▶  it answered last
//!   sleeps while `answer` is n - 1        reads `ask` (acquire), and so To
//!                                         plays, writes From
//!   reads `answer` (acquire),      ◀────  answer ← n   (release), wakes
//!   and so From
//! ```
//!
//! 1. **The memory belongs to whoever's turn it is.** From `ask ← n` to
//!    `answer ← n` it is the answerer's, and otherwise the asker's. Nobody reads
//!    or writes any of it out of turn. So every other field is plain data, and
//!    the release that ends a turn with the acquire that begins the next is all
//!    the ordering there is.
//! 2. **An asker that stops waiting does not get its turn back.** The answer is
//!    late, not cancelled: the answerer may be reading `To` still. Until it comes
//!    the asker writes nothing and asks nothing ([`Asker::settled`]). When it
//!    comes it is for a block that has gone by, and its sound is thrown away. So
//!    no block is ever filled with the answer to another.
//! 3. **Neither side can miss being woken.** Both sleep on a futex, with the
//!    number they have already seen; the kernel puts one to sleep only if that
//!    is still the number.
//! 4. **A process that ends says so in `answer`**, with [`GONE`], which nobody but
//!    the one who saw it end sets. It changes the number, so by the last rule an
//!    asker that was about to sleep does not.
//!
//! A wake that comes early, a signal, and a wake meant for an earlier sleep are
//! all the same to both: they look at the number again.
//!
//! # Priority
//!
//! While the audio thread waits, the answerer is the audio thread, and whatever
//! keeps it off the processor keeps the whole project waiting. So each ask says
//! what its thread runs at and the answerer takes the same, which costs a system
//! call only when it changes. Equal and not higher: the asker is asleep while it
//! matters. Asked by a bounce, which is in no hurry, it goes back to ordinary.
//!
//! # What it is made of
//!
//! Memory with no name (`memfd_create`), so there is nothing in `/dev/shm` to
//! leave behind, however either side ends; sealed at its size, because memory
//! shrunk by the other side is a crash on this one. Every field is a number for
//! which any bits are a value, and every count read is held to its array: what a
//! plugin writes over its own process can be nonsense here and no worse.

use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use applause_plugin::{
    NoteEvent, NoteExpr, SongLoop, SongPosition, CHANNELS, EVERY_CHANNEL, MAX_BLOCK, OUTS,
};

/// The most of each there can be in one block. The engine's own limits are
/// below these (512 events, 16 changes to the song), and so is what a hosted
/// plugin's own queue holds of its edits (256).
pub(crate) const MOVES: usize = 1024;
pub(crate) const NOTES: usize = 1024;
pub(crate) const SONG: usize = 32;
pub(crate) const EDITS: usize = 512;

/// In `answer`: the process has ended, and no more answers will come.
pub(crate) const GONE: u32 = 1 << 31;

/// What is asked for.
pub(crate) mod op {
    /// Play a block.
    pub const PLAY: u32 = 1;
    /// Take the moves and do no more: when there are too many for one block.
    pub const MOVE: u32 = 2;
    /// Let go of the plugin. The last thing asked.
    pub const END: u32 = 3;
}

/// Kinds of [`Move`].
pub(crate) mod how {
    pub const SET: u32 = 0;
    pub const TURN: u32 = 1;
    /// Let every note go. In among the others, where it was said.
    pub const HUSH: u32 = 2;
}

/// A number each side sleeps on, with a cache line to itself.
#[repr(C, align(128))]
struct Word(AtomicU32);

/// A parameter moved, and by whom, or another thing said between two blocks.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Move {
    pub how: u32,
    pub id: u32,
    pub value: f32,
}

/// A [`NoteEvent`] as plain numbers.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Note {
    kind: u32,
    frame: u32,
    a: u32,
    value: f32,
}

/// A [`SongPosition`], likewise.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Where {
    frame: u32,
    is: u32,
    sample: i64,
    beat: f64,
    tempo: f64,
    meter: [u32; 2],
    bar: i32,
    pad: u32,
    bar_start: f64,
    ends: [u64; 2],
    end_beats: [f64; 2],
}

/// One the plugin moved itself.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Edit {
    pub id: u32,
    pub value: f32,
}

/// The question. The asker's between answers, the answerer's after an ask.
#[repr(C)]
pub(crate) struct To {
    pub op: u32,
    pub frames: u32,
    /// What the asking thread is scheduled as.
    pub policy: i32,
    pub priority: i32,
    /// Whether `key` is for this block.
    pub keyed: u32,
    pub moves_n: u32,
    pub notes_n: u32,
    pub song_n: u32,
    /// The outputs that are wanted apart: see `Plugin::process_outs`.
    pub outs_n: u32,
    pub outs: [u32; OUTS],
    pub moves: [Move; MOVES],
    pub notes: [Note; NOTES],
    pub song: [Where; SONG],
    pub key: [f32; MAX_BLOCK],
}

/// The sound, both ways: a processor plays in place.
#[repr(C, align(64))]
pub(crate) struct Sound {
    pub l: [f32; MAX_BLOCK],
    pub r: [f32; MAX_BLOCK],
    /// Left and right of each of `To::outs`. Only ever from there to here.
    pub outs: [[[f32; MAX_BLOCK]; 2]; OUTS],
}

/// The rest of the answer.
#[repr(C)]
pub(crate) struct From {
    pub latency: u32,
    /// How long the plugin itself took, in nanoseconds.
    pub took: u32,
    pub edits_n: u32,
    pub edits: [Edit; EDITS],
}

#[repr(C)]
pub(crate) struct Shared {
    ask: Word,
    answer: Word,
    /// The signal the process is ending by, if it saw it coming.
    signal: Word,
    to: To,
    sound: Sound,
    from: From,
}

const SIZE: usize = std::mem::size_of::<Shared>();

/// This process's view of one plugin's block.
pub(crate) struct Map(NonNull<Shared>);

// SAFETY: the numbers the two sides take turns by are atomics, and everything
// else is reached by whoever's turn it is, through one of the two types below.
unsafe impl Send for Map {}
unsafe impl Sync for Map {}

impl Map {
    /// New memory, all zeros, and what to hand the other process to see it by.
    pub fn new() -> Result<(Map, OwnedFd), String> {
        let why = |what: &str| format!("{what}: {}", std::io::Error::last_os_error());
        let flags = libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING;
        // SAFETY: a name that ends in a nul; what comes back is a new
        // descriptor or an error, which is asked about before it is owned.
        let fd = unsafe { libc::memfd_create(c"applause-plugin".as_ptr(), flags) };
        if fd < 0 {
            return Err(why("no shared memory"));
        }
        // SAFETY: just made, and nobody else's.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let seals = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
        // SAFETY: calls on a descriptor that is ours.
        let sized = unsafe {
            libc::ftruncate(fd.as_raw_fd(), SIZE as libc::off_t) == 0
                && libc::fcntl(fd.as_raw_fd(), libc::F_ADD_SEALS, seals) == 0
        };
        if !sized {
            return Err(why("no shared memory"));
        }
        Ok((Map::of(fd.as_raw_fd())?, fd))
    }

    /// The memory another process made.
    pub fn open(fd: BorrowedFd) -> Result<Map, String> {
        // SAFETY: plain data for the call to fill in.
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: a live descriptor and somewhere to write.
        let known = unsafe { libc::fstat(fd.as_raw_fd(), &mut stat) } == 0;
        if !known || stat.st_size != SIZE as libc::off_t {
            return Err("the shared memory is not the size it should be".into());
        }
        Map::of(fd.as_raw_fd())
    }

    fn of(fd: libc::c_int) -> Result<Map, String> {
        // All of it is there from the start: a page that has to be found is a
        // wait in the middle of a block.
        let flags = libc::MAP_SHARED | libc::MAP_POPULATE;
        let both = libc::PROT_READ | libc::PROT_WRITE;
        // SAFETY: asks for a mapping of a file that is as long as it.
        let at = unsafe { libc::mmap(std::ptr::null_mut(), SIZE, both, flags, fd, 0) };
        match NonNull::new(at.cast::<Shared>()) {
            Some(at) if at.as_ptr().cast() != libc::MAP_FAILED => Ok(Map(at)),
            _ => Err(format!(
                "no shared memory: {}",
                std::io::Error::last_os_error()
            )),
        }
    }

    // SAFETY of the three: the mapping lives as long as `self`, is aligned (a
    // page is) and was zeroed, which is a value of an atomic number.
    fn ask(&self) -> &AtomicU32 {
        unsafe { &(*self.0.as_ptr()).ask.0 }
    }
    fn answer(&self) -> &AtomicU32 {
        unsafe { &(*self.0.as_ptr()).answer.0 }
    }
    fn signal(&self) -> &AtomicU32 {
        unsafe { &(*self.0.as_ptr()).signal.0 }
    }

    /// The process that answers has ended: let go of whoever is waiting for it,
    /// now and from now on. Safe in a signal handler.
    pub fn say_gone(&self) {
        self.answer().fetch_or(GONE, Ordering::AcqRel);
        wake(self.answer());
    }

    /// The same, by the process itself, of the signal it is ending by.
    pub fn say_signal(&self, signal: i32) {
        self.signal().store(signal as u32, Ordering::Release);
        self.say_gone();
    }

    /// The signal it said it was ending by.
    pub fn said_signal(&self) -> Option<i32> {
        match self.signal().load(Ordering::Acquire) {
            0 => None,
            s => Some(s as i32),
        }
    }

    #[cfg(test)]
    pub fn gone(&self) -> bool {
        self.answer().load(Ordering::Acquire) & GONE != 0
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: what `of` mapped, and nothing borrowed from it outlives it.
        unsafe { libc::munmap(self.0.as_ptr().cast(), SIZE) };
    }
}

/// How long an answer is waited for.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Patience {
    /// Until then, and not after: the sound card wants its block.
    Until(Instant),
    /// As long as it takes, up to this: nobody is listening yet.
    Within(Duration),
}

/// What came of waiting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Came {
    /// The answer to the last ask.
    Answer,
    /// Nothing yet. It is still owed.
    Nothing,
    /// The process has ended.
    Gone,
}

/// The side that asks. One for each [`Map`], which is what makes rule 1 hold.
pub(crate) struct Asker {
    map: Arc<Map>,
    /// The number of the last ask.
    asked: u32,
    /// The last number known to have been answered.
    answered: u32,
}

impl Asker {
    pub fn new(map: Arc<Map>) -> Self {
        Self {
            map,
            asked: 0,
            answered: 0,
        }
    }

    /// Whether it is this side's turn.
    pub fn settled(&self) -> bool {
        self.asked == self.answered
    }

    /// Wait for the answer to the last ask.
    pub fn wait(&mut self, patience: Patience) -> Came {
        let within = |d: Duration| Instant::now() + d;
        let mut until = None;
        loop {
            let seen = self.map.answer().load(Ordering::Acquire);
            if seen & GONE != 0 {
                return Came::Gone;
            }
            if seen == self.asked {
                self.answered = seen;
                return Came::Answer;
            }
            let until = *until.get_or_insert_with(|| match patience {
                Patience::Until(at) => at,
                Patience::Within(d) => within(d),
            });
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Came::Nothing;
            }
            sleep(self.map.answer(), seen, Some(left));
        }
    }

    /// What to write the next question in: there, if it is this side's turn.
    pub fn question(&mut self) -> Option<(&mut To, &mut Sound)> {
        // SAFETY: rule 1. Settled, the answerer is asleep or on its way there
        // and touches nothing but the numbers; and there is one asker, borrowed
        // for as long as these are.
        self.settled().then(|| unsafe {
            let at = self.map.0.as_ptr();
            (&mut (*at).to, &mut (*at).sound)
        })
    }

    /// Ask it. Only after [`question`](Self::question) gave somewhere to write.
    pub fn ask(&mut self) {
        debug_assert!(self.settled());
        self.asked = (self.asked + 1) & !GONE;
        self.map.ask().store(self.asked, Ordering::Release);
        wake(self.map.ask());
    }

    /// The last answer, if it has come.
    pub fn reply(&self) -> Option<(&Sound, &From)> {
        // SAFETY: as for `question`, and nothing is written while these are
        // borrowed, for that takes `&mut self`.
        self.settled().then(|| unsafe {
            let at = self.map.0.as_ptr();
            (&(*at).sound, &(*at).from)
        })
    }
}

/// The side that answers, likewise one for each.
pub(crate) struct Answerer {
    map: Arc<Map>,
    last: u32,
}

impl Answerer {
    pub fn new(map: Arc<Map>) -> Self {
        Self { map, last: 0 }
    }

    /// Wait to be asked something, answer it with `with`, and say so.
    pub fn answer(&mut self, with: impl FnOnce(&mut To, &mut Sound, &mut From)) {
        loop {
            let ask = self.map.ask().load(Ordering::Acquire);
            if ask != self.last {
                self.last = ask;
                break;
            }
            sleep(self.map.ask(), ask, None);
        }
        // SAFETY: rule 1. The ask was seen, so the asker's writes are too, and
        // it touches nothing until it sees the answer; and there is one
        // answerer, borrowed for as long as these are.
        unsafe {
            let at = self.map.0.as_ptr();
            with(&mut (*at).to, &mut (*at).sound, &mut (*at).from);
        }
        // Not a plain store: a watcher may have written GONE, though only of a
        // process that is no more.
        self.map.answer().store(self.last, Ordering::Release);
        wake(self.map.answer());
    }
}

/// Sleep while `word` is `seen`, for `left` at the longest.
fn sleep(word: &AtomicU32, seen: u32, left: Option<Duration>) {
    let left = left.map(|d| libc::timespec {
        tv_sec: d.as_secs() as libc::time_t,
        tv_nsec: d.subsec_nanos() as libc::c_long,
    });
    let left = left.as_ref().map_or(std::ptr::null(), |t| t as *const _);
    // SAFETY: a live number, and a time that outlives the call. Not "private":
    // the one who wakes us is another process. Every way it can return means
    // looking again, so none is asked about.
    unsafe { libc::syscall(libc::SYS_futex, word.as_ptr(), libc::FUTEX_WAIT, seen, left) };
}

fn wake(word: &AtomicU32) {
    // SAFETY: a live number. One side sleeps on each, and only one thread of it.
    unsafe { libc::syscall(libc::SYS_futex, word.as_ptr(), libc::FUTEX_WAKE, 1) };
}

// --- plain numbers and back ---------------------------------------------------

const ON: u32 = 0;
const OFF: u32 = 1;
const CC: u32 = 2;
const BEND: u32 = 3;
const PROGRAM: u32 = 4;
const PRESSURE: u32 = 5;
const TUNING: u32 = 6;
const MODULATION: u32 = 7;
const KEY_PRESSURE: u32 = 8;
const LIFT: u32 = 9;

impl Note {
    /// The event; `None` for one that no hosted plugin is told of.
    pub fn of(event: &NoteEvent) -> Option<Note> {
        let on = |channel: u8, a: u8| u32::from(a) | u32::from(channel) << 8;
        let (kind, frame, a, value) = match *event {
            NoteEvent::On {
                frame,
                pitch,
                velocity,
                channel,
            } => (ON, frame, on(channel, pitch), velocity),
            NoteEvent::Off {
                frame,
                pitch,
                channel,
            } => (OFF, frame, on(channel, pitch), 0.0),
            NoteEvent::Cc {
                frame,
                controller,
                value,
                channel,
            } => (
                CC,
                frame,
                u32::from(controller) | u32::from(value) << 8 | u32::from(channel) << 16,
                0.0,
            ),
            NoteEvent::PitchBend {
                frame,
                value,
                channel,
            } => (BEND, frame, u32::from(value as u16) | u32::from(channel) << 16, 0.0),
            NoteEvent::ProgramChange {
                frame,
                program,
                channel,
            } => (PROGRAM, frame, on(channel, program), 0.0),
            NoteEvent::ChannelPressure {
                frame,
                value,
                channel,
            } => (PRESSURE, frame, on(channel, value), 0.0),
            NoteEvent::Lift {
                frame,
                pitch,
                velocity,
                channel,
            } => (LIFT, frame, on(channel, pitch), velocity),
            NoteEvent::Expression {
                frame,
                pitch,
                which,
                value,
            } => {
                let kind = match which {
                    NoteExpr::Tuning => TUNING,
                    NoteExpr::Modulation => MODULATION,
                    NoteExpr::Pressure => KEY_PRESSURE,
                };
                (kind, frame, pitch.into(), value)
            }
            // What is written on a note is for our own instruments.
            NoteEvent::Mark { .. } | NoteEvent::Length { .. } | NoteEvent::Slur { .. } => return None,
        };
        Some(Note {
            kind,
            frame,
            a,
            value,
        })
    }

    /// The same at the start of a block.
    pub fn now(mut self) -> Note {
        self.frame = 0;
        self
    }

    /// The event again; `None` for what is not one, or is past the block.
    pub fn event(&self, frames: u32) -> Option<NoteEvent> {
        let frame = Some(self.frame).filter(|f| *f < frames)?;
        // A pitch is an index where it is going.
        let pitch = u8::try_from(self.a & 0xff).ok()?;
        let key = (pitch < 128).then_some(pitch);
        let channel = (self.a >> 8) as u8 % CHANNELS;
        let value = self.value;
        // Of a controller, which may be for every channel.
        let turned = |shift: u32| match (self.a >> shift) as u8 {
            EVERY_CHANNEL => EVERY_CHANNEL,
            one => one % CHANNELS,
        };
        Some(match self.kind {
            ON => NoteEvent::On {
                frame,
                pitch: key?,
                velocity: value,
                channel,
            },
            OFF => NoteEvent::Off {
                frame,
                pitch: key?,
                channel,
            },
            CC => NoteEvent::Cc {
                frame,
                controller: pitch,
                value: (self.a >> 8) as u8,
                channel: turned(16),
            },
            BEND => NoteEvent::PitchBend {
                frame,
                value: self.a as u16 as i16,
                channel: turned(16),
            },
            PROGRAM => NoteEvent::ProgramChange {
                frame,
                program: pitch,
                channel,
            },
            PRESSURE => NoteEvent::ChannelPressure {
                frame,
                value: pitch,
                channel: turned(8),
            },
            LIFT => NoteEvent::Lift {
                frame,
                pitch: key?,
                velocity: value,
                channel,
            },
            TUNING | MODULATION | KEY_PRESSURE => NoteEvent::Expression {
                frame,
                pitch: key?,
                which: match self.kind {
                    TUNING => NoteExpr::Tuning,
                    KEY_PRESSURE => NoteExpr::Pressure,
                    _ => NoteExpr::Modulation,
                },
                value,
            },
            _ => return None,
        })
    }
}

const PLAYING: u32 = 1;
const RECORDING: u32 = 2;
const LOOPING: u32 = 4;

impl Where {
    pub fn of(at: &SongPosition) -> Where {
        let lasts = at.looping;
        let is = [
            (at.playing, PLAYING),
            (at.recording, RECORDING),
            (lasts.is_some(), LOOPING),
        ];
        Where {
            frame: at.frame,
            is: is.iter().filter(|(is, _)| *is).map(|(_, bit)| bit).sum(),
            sample: at.sample,
            beat: at.beat,
            tempo: at.tempo,
            meter: [at.meter.0.into(), at.meter.1.into()],
            bar: at.bar,
            pad: 0,
            bar_start: at.bar_start,
            ends: lasts.map_or([0; 2], |l| [l.start, l.end]),
            end_beats: lasts.map_or([0.0; 2], |l| [l.start_beat, l.end_beat]),
        }
    }

    pub fn position(&self) -> SongPosition {
        SongPosition {
            frame: self.frame,
            playing: self.is & PLAYING != 0,
            recording: self.is & RECORDING != 0,
            sample: self.sample,
            beat: self.beat,
            tempo: self.tempo,
            meter: (self.meter[0] as u16, self.meter[1] as u16),
            bar: self.bar,
            bar_start: self.bar_start,
            looping: (self.is & LOOPING != 0).then_some(SongLoop {
                start: self.ends[0],
                end: self.ends[1],
                start_beat: self.end_beats[0],
                end_beat: self.end_beats[1],
            }),
        }
    }
}
