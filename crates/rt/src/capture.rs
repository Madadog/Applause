//! Off-thread **recording-capture assembly** for the audio engine.
//!
//! A take buffer grown on the audio thread is an amortized alloc whose worst
//! case (doubling a minutes-long take) is a huge malloc + memcpy inside the
//! callback. Instead the engine **streams** captured samples over a
//! pre-allocated wait-free ring pair to a background worker (the same pattern
//! as [`crate::disk::DiskWorker`]), which owns the growing buffer:
//!
//! ```text
//!  audio thread                                capture worker
//!  ────────────                                ──────────────
//!  push_block(id, samples)  ── data ring ──▶   assemble Vec per id
//!  end_take(id)             ── ctl ring  ──▶   finish: Arc the buffer,
//!  pop_finished()           ◀── return ring ── hand it back
//! ```
//!
//! [`split`](CaptureBus::split) hands the producers ([`CaptureSink`]) to the
//! audio thread and keeps the collector ([`TakeSource`]) off it; whoever holds
//! the collector decides where a finished buffer lives and when it reaches a
//! disk. The capture worker itself touches no disk: its drain loop never
//! blocks, so a slow write can neither delay the next take's delivery nor
//! stall ring drainage into dropped samples.
//!
//! # A copy aside, against a crash
//!
//! A take is an hour of somebody's playing, and until it is finished it is only
//! in memory. So the worker passes on what arrives to a second thread, which
//! writes it to a file as it comes ([`keep_aside`](TakeSource::keep_aside)), and
//! may take as long over that as the disk does. Nothing here reads or removes
//! those files. [`read_aside`] is for whoever finds one.
//!
//! What is played on a keyboard is no sound, and whoever records it has it by
//! another way. But it has the same need of a copy, so it can be
//! [noted](CaptureSink::note) here as well: a few bytes at a time, of a shape
//! that is the caller's affair, which go to a [file of their own](notes_beside)
//! at once and nowhere else.
//!
//! Takes are keyed by an id **you** choose (`Id`) — whatever identifies a
//! recording in your own store. It need only be a cheap `Copy` key.
//!
//! **Protocol invariant:** a `Block` header is pushed onto the control ring
//! *after* its samples are on the data ring, so when the worker sees a header
//! the samples are guaranteed present (both rings share the one producer
//! thread; each push publishes with release semantics).
//!
//! **Overflow:** if a ring is full the audio thread *drops* the block (bounded
//! work, never blocks/allocs) and [`push_block`](CaptureBus::push_block)
//! reports how many samples it actually accepted, so the caller can count the
//! difference — the recording glitches rather than the audio xrunning. The
//! data ring holds ~40 s of mono @48 kHz and the worker drains every
//! millisecond while there is anything to drain, so this is a
//! pathological-stall path.
//!
//! # Seeing a take before it is finished
//!
//! Somebody recording wants to see that it is. The worker has the samples as
//! they arrive, so it keeps the lowest and highest of every [`SKETCH`] frames
//! beside them, and [`sketch`](TakeSource::sketch) hands over what has been
//! added since it was last asked. The two share a lock, which is why it is
//! between the worker and the collector: the audio thread has no part in it.
//!
//! Somebody singing over the last time round a loop needs it before it has
//! ended, or its first beat would be missing while they do. So the worker will
//! copy what there is of a take ([`so_far`](TakeSource::so_far)).

use std::collections::HashMap;
use std::fs::File;
use std::hash::Hash;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use rtrb::{Consumer, Producer, PushError, RingBuffer};

/// Control ring depth (block headers + end markers). Drained every ~1 ms, or
/// [`LONGEST`] for the first of a take; even tiny blocks on many armed tracks
/// stay far below this.
const CTL_SLOTS: usize = 4096;
/// How long the worker sleeps when it first finds nothing to do.
const IDLE: Duration = Duration::from_millis(1);
/// And at the longest. The audio thread cannot wake it (that is a system call),
/// so it has to look, and each time there is nothing it waits twice as long, up
/// to this: nobody is recording most of the time.
const LONGEST: Duration = Duration::from_millis(16);
/// Data ring depth in samples: 2^21 f32 = 8 MB ≈ 43 s of mono @48 kHz shared
/// across simultaneously armed tracks.
const DATA_SLOTS: usize = 1 << 21;
/// Finished-take return ring depth.
const RET_SLOTS: usize = 256;
/// How many samples of a take are written aside at a time: a fifth of a second of
/// one channel, which is as much as a crash then costs.
const ASIDE: usize = 8192;
/// How many bytes a note is, in the file as well.
pub const NOTE: usize = 16;
/// Frames to a pair of a sketch.
pub const SKETCH: usize = 64;

/// Engine → worker control messages.
#[derive(Clone, Copy)]
enum CapCtl<Id> {
    /// `n` samples for take `id` were just pushed onto the data ring, that many
    /// channels interleaved.
    Block { id: Id, n: u32, channels: u16 },
    /// Take `id` is complete: assemble and hand back.
    End { id: Id },
    /// Something to be written in the copy of take `id`, or that there is no
    /// more of that.
    Note { id: Id, said: [u8; NOTE] },
    NoMore { id: Id },
}

/// A finished take handed back to the engine.
pub struct FinishedTake<Id> {
    pub id: Id,
    pub samples: Arc<Vec<f32>>,
}

/// The **audio thread's** half: two wait-free producers and nothing else.
///
/// Holding only producers is the point — there is no `Arc` on this side to
/// drop, so no path by which a `free` can reach the callback.
pub struct CaptureSink<Id: Copy + Eq + Hash + Send + 'static> {
    ctl: Producer<CapCtl<Id>>,
    data: Producer<f32>,
}

impl<Id: Copy + Eq + Hash + Send + 'static> CaptureSink<Id> {
    /// Stream a block of captured samples for take `id`. RT-safe: bounded
    /// writes into pre-allocated rings, no alloc/lock/syscall. Returns how many
    /// samples were accepted (fewer than `samples.len()` only when a ring is
    /// full — the caller counts the difference as dropped).
    pub fn push_block(&mut self, id: Id, samples: &[f32]) -> usize {
        self.push_frames(id, samples, 1)
    }

    /// The same, for interleaved multi-channel audio: truncation on a full ring
    /// happens on a **frame** boundary.
    ///
    /// The distinction matters because a take is one flat stream that the
    /// session deinterleaves at the end. Dropping half a frame would shift
    /// every channel against every other for the whole remainder of the take —
    /// turning a bounded glitch into a ruined recording. Returns the number of
    /// samples accepted, always a multiple of `channels`.
    pub fn push_frames(&mut self, id: Id, samples: &[f32], channels: usize) -> usize {
        if channels == 0 || self.ctl.slots() == 0 {
            return 0;
        }
        let frames = (samples.len() / channels).min(self.data.slots() / channels);
        let n = frames * channels;
        if n == 0 {
            return 0;
        }
        // Samples first, header second — see the module protocol invariant.
        for &s in &samples[..n] {
            let _ = self.data.push(s);
        }
        let _ = self.ctl.push(CapCtl::Block {
            id,
            n: n as u32,
            channels: channels.min(u16::MAX as usize) as u16,
        });
        n
    }

    /// Close take `id`: the worker assembles the full buffer and hands it to
    /// the [`TakeSource`]. RT-safe. Returns `false` if the control ring was
    /// full (pathological — the take is lost; the worker-side partial buffer
    /// lingers until exit).
    pub fn end_take(&mut self, id: Id) -> bool {
        self.ctl.push(CapCtl::End { id }).is_ok()
    }

    /// Write `said` in the copy of take `id`, if copies are
    /// [kept](TakeSource::keep_aside). RT-safe. With no room it is not in the
    /// copy, and nothing else is the matter.
    pub fn note(&mut self, id: Id, said: [u8; NOTE]) {
        let _ = self.ctl.push(CapCtl::Note { id, said });
    }

    /// There is nothing more to [note](Self::note) of take `id`. RT-safe.
    pub fn end_notes(&mut self, id: Id) {
        let _ = self.ctl.push(CapCtl::NoMore { id });
    }
}

/// The outline of a take that is still being recorded: the lowest and highest
/// sample, over all its channels, of every [`SKETCH`] frames.
#[derive(Default)]
struct Outline {
    pairs: Vec<(f32, f32)>,
    /// Samples so far, and how many to a pair.
    samples: usize,
    each: usize,
    copy: Copied,
}

/// A copy of what there is of a take, for whoever asked for one.
#[derive(Default)]
enum Copied {
    #[default]
    No,
    Wanted,
    Made(Vec<f32>),
}

impl Outline {
    fn add(&mut self, samples: &[f32], channels: usize) {
        if self.each == 0 {
            self.each = SKETCH * channels.max(1);
        }
        for &s in samples {
            if self.samples.is_multiple_of(self.each) {
                self.pairs.push((s, s));
            } else if let Some((lo, hi)) = self.pairs.last_mut() {
                (*lo, *hi) = (lo.min(s), hi.max(s));
            }
            self.samples += 1;
        }
    }
}

type Outlines<Id> = Mutex<HashMap<Id, Outline>>;

/// Where the copies go: a file for each take.
type Places<Id> = Arc<dyn Fn(Id) -> PathBuf + Send + Sync>;
/// `None` until somebody wants them.
type Aside<Id> = Mutex<Option<Places<Id>>>;

/// More of a take, or that there will be none.
enum Piece {
    More(PathBuf, u16, Vec<f32>),
    Notes(PathBuf, Vec<u8>),
    End(PathBuf),
    Gone(PathBuf),
}

/// Write what comes to the files it is for: how many channels there are, in four
/// bytes, and then the samples as they are in memory, little end first. With
/// nothing to be put right at the end it is whole wherever it stops.
fn write_aside(said: mpsc::Receiver<Piece>) {
    // `None` is one that could not be written, of which no more is tried.
    let mut open: HashMap<PathBuf, Option<File>> = HashMap::new();
    let begin = |path: &Path, head: &[u8]| -> io::Result<File> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = File::create(path)?;
        file.write_all(head)?;
        Ok(file)
    };
    for copy in said {
        let (path, head, bytes) = match copy {
            Piece::More(path, channels, samples) => {
                let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
                (path, u32::from(channels).to_le_bytes().to_vec(), bytes)
            }
            Piece::Notes(path, bytes) => (path, Vec::new(), bytes),
            Piece::End(path) => {
                open.remove(&path);
                continue;
            }
            Piece::Gone(path) => {
                open.remove(&path);
                let _ = std::fs::remove_file(&path);
                continue;
            }
        };
        let begun = || begin(&path, &head).ok();
        let file = open.entry(path.clone()).or_insert_with(begun);
        if file.as_mut().is_some_and(|f| f.write_all(&bytes).is_err()) {
            *file = None;
        }
    }
}

/// What [`keep_aside`](TakeSource::keep_aside) wrote at `path`: the samples,
/// interleaved, and how many channels they are. Half a frame at the end, where
/// the writing was cut short, is left off.
pub fn read_aside(path: &Path) -> io::Result<(Vec<f32>, usize)> {
    let bytes = std::fs::read(path)?;
    let mut all = bytes.chunks_exact(4).map(|b| [b[0], b[1], b[2], b[3]]);
    let channels = all.next().map_or(0, u32::from_le_bytes) as usize;
    if !(1..=usize::from(u16::MAX)).contains(&channels) {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    let mut samples: Vec<f32> = all.map(f32::from_le_bytes).collect();
    samples.truncate(samples.len() / channels * channels);
    Ok((samples, channels))
}

/// Where what was [noted](CaptureSink::note) of a take is, whose sound would be
/// at `path`.
pub fn notes_beside(path: &Path) -> PathBuf {
    path.with_extension("notes")
}

/// What was noted in the file at `path`, in order. Half of one at the end,
/// where the writing was cut short, is left off.
pub fn read_notes(path: &Path) -> io::Result<Vec<[u8; NOTE]>> {
    let bytes = std::fs::read(path)?;
    let all = bytes.chunks_exact(NOTE);
    Ok(all.map(|b| std::array::from_fn(|i| b[i])).collect())
}

/// Nothing in here can be left half done, so a thread that died holding it has
/// spoiled nothing.
fn open<Id>(outlines: &Outlines<Id>) -> MutexGuard<'_, HashMap<Id, Outline>> {
    outlines.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The **collecting** half: finished takes, and the worker's lifetime.
///
/// Owning the join handle here means the worker is joined wherever this is
/// dropped, which must not be the audio thread — another reason the halves are
/// separable.
pub struct TakeSource<Id: Copy + Eq + Hash + Send + 'static> {
    ret: Consumer<FinishedTake<Id>>,
    outlines: Arc<Outlines<Id>>,
    aside: Arc<Aside<Id>>,
    gone: Arc<Mutex<Vec<PathBuf>>>,
    _handle: JoinHandle<()>,
}

impl<Id: Copy + Eq + Hash + Send + 'static> TakeSource<Id> {
    /// Pop the next finished take, if any.
    pub fn pop_finished(&mut self) -> Option<FinishedTake<Id>> {
        self.ret.pop().ok()
    }

    /// Write a copy of every take to the file `place` has for it, as it arrives,
    /// or with `None` no more of them. One that is being recorded already is
    /// copied from its beginning.
    pub fn keep_aside(&self, place: Option<Places<Id>>) {
        *self.aside.lock().unwrap_or_else(PoisonError::into_inner) = place;
    }

    /// Remove these copies, of takes that are over, and whatever of them is still on its way
    /// there. In a moment: the thread that writes them does it.
    pub fn remove_aside(&self, these: impl IntoIterator<Item = PathBuf>) {
        self.gone.lock().unwrap_or_else(PoisonError::into_inner).extend(these);
    }

    /// Bring `pairs`, the outline of take `id` as it was when this was last
    /// asked, up to date, and say how many frames it covers now. It costs what
    /// was added and not how long the take is. `None`, and nothing touched, for
    /// a take of which nothing has arrived, or which is finished.
    pub fn sketch(&self, id: Id, pairs: &mut Vec<(f32, f32)>) -> Option<u64> {
        let outlines = open(&self.outlines);
        let o = outlines.get(&id)?;
        // The last one was of a bucket that may have filled up since.
        pairs.truncate(pairs.len().saturating_sub(1).min(o.pairs.len()));
        pairs.extend_from_slice(&o.pairs[pairs.len()..]);
        Some((o.samples * SKETCH / o.each.max(1)) as u64)
    }

    /// What has arrived of take `id` so far, its channels interleaved. The first
    /// call asks the worker for it, and one a few milliseconds later is given
    /// it; `None` until then, and for a take that is finished.
    pub fn so_far(&self, id: Id) -> Option<Vec<f32>> {
        let mut outlines = open(&self.outlines);
        let o = outlines.get_mut(&id)?;
        match std::mem::take(&mut o.copy) {
            Copied::Made(samples) => Some(samples),
            _ => {
                o.copy = Copied::Wanted;
                None
            }
        }
    }
}

/// Both halves together: wait-free producers for the audio thread plus the
/// finished-take consumer. The worker thread exits when this is dropped (ring
/// abandonment).
///
/// Use [`split`](Self::split) when the two ends live on different threads —
/// which is the arrangement that makes the RT side provably allocation-free.
pub struct CaptureBus<Id: Copy + Eq + Hash + Send + 'static> {
    sink: CaptureSink<Id>,
    source: TakeSource<Id>,
}

impl<Id: Copy + Eq + Hash + Send + 'static> CaptureBus<Id> {
    /// Spawn the worker.
    pub fn spawn() -> Self {
        let (ctl_tx, ctl_rx) = RingBuffer::<CapCtl<Id>>::new(CTL_SLOTS);
        let (data_tx, data_rx) = RingBuffer::<f32>::new(DATA_SLOTS);
        let (ret_tx, ret_rx) = RingBuffer::<FinishedTake<Id>>::new(RET_SLOTS);
        let outlines = Arc::new(Outlines::default());
        let kept = Arc::clone(&outlines);
        let aside = Arc::new(Aside::default());
        let places = Arc::clone(&aside);
        let gone = Arc::new(Mutex::new(Vec::new()));
        let going = Arc::clone(&gone);
        let handle = std::thread::Builder::new()
            .name("applause-capture".into())
            .spawn(move || worker(ctl_rx, data_rx, ret_tx, &kept, &places, &going))
            .expect("spawn capture worker");
        Self {
            sink: CaptureSink {
                ctl: ctl_tx,
                data: data_tx,
            },
            source: TakeSource {
                ret: ret_rx,
                outlines,
                aside,
                gone,
                _handle: handle,
            },
        }
    }

    /// Hand the producers to the audio thread and keep the collector.
    ///
    /// The engine that owns a [`CaptureSink`] cannot reach an `Arc<Vec<f32>>`
    /// at all, so "the finished buffer must be *moved* into the store, never
    /// dropped here" stops being a rule someone has to remember and becomes
    /// something the types won't let you get wrong.
    pub fn split(self) -> (CaptureSink<Id>, TakeSource<Id>) {
        (self.sink, self.source)
    }

    /// See [`CaptureSink::push_block`].
    pub fn push_block(&mut self, id: Id, samples: &[f32]) -> usize {
        self.sink.push_block(id, samples)
    }

    /// See [`CaptureSink::push_frames`].
    pub fn push_frames(&mut self, id: Id, samples: &[f32], channels: usize) -> usize {
        self.sink.push_frames(id, samples, channels)
    }

    /// See [`CaptureSink::end_take`].
    pub fn end_take(&mut self, id: Id) -> bool {
        self.sink.end_take(id)
    }

    /// See [`TakeSource::pop_finished`].
    pub fn pop_finished(&mut self) -> Option<FinishedTake<Id>> {
        self.source.pop_finished()
    }

    /// See [`TakeSource::sketch`].
    pub fn sketch(&self, id: Id, pairs: &mut Vec<(f32, f32)>) -> Option<u64> {
        self.source.sketch(id, pairs)
    }

    /// See [`TakeSource::so_far`].
    pub fn so_far(&self, id: Id) -> Option<Vec<f32>> {
        self.source.so_far(id)
    }
}

fn worker<Id: Copy + Eq + Hash>(
    mut ctl: Consumer<CapCtl<Id>>,
    mut data: Consumer<f32>,
    mut ret: Producer<FinishedTake<Id>>,
    outlines: &Outlines<Id>,
    places: &Aside<Id>,
    gone: &Mutex<Vec<PathBuf>>,
) {
    // The thread that writes copies, once there is one to write, and for each
    // take how much of it has gone there.
    let mut writer: Option<mpsc::Sender<Piece>> = None;
    let mut tell = move |piece: Piece| {
        let to = writer.get_or_insert_with(|| {
            let (to, said) = mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("applause-aside".into())
                .spawn(move || write_aside(said));
            // Without one there are no copies, and nothing else is the matter.
            drop(spawned);
            to
        });
        let _ = to.send(piece);
    };
    let placed = |id: Id| {
        let places = places.lock().unwrap_or_else(PoisonError::into_inner);
        places.as_ref().map(|place| place(id))
    };
    // What was noted of each take that has not gone there yet, and where it is
    // to go once that is known.
    let mut noted: HashMap<Id, (Option<PathBuf>, Vec<u8>)> = HashMap::new();
    let mut aside: HashMap<Id, (PathBuf, u16, usize)> = HashMap::new();
    let mut copy = |id: Id, buf: &[f32], channels: u16, end: bool, tell: &mut dyn FnMut(Piece)| {
        if !aside.contains_key(&id) {
            let Some(path) = placed(id).filter(|_| !end) else {
                return;
            };
            aside.insert(id, (path, channels, 0));
        }
        if let Some((path, channels, sent)) = aside.get_mut(&id) {
            if buf.len() >= *sent + ASIDE || (end && buf.len() > *sent) {
                tell(Piece::More(path.clone(), *channels, buf[*sent..].to_vec()));
                *sent = buf.len();
            }
            if end {
                tell(Piece::End(std::mem::take(path)));
                aside.remove(&id);
            }
        }
    };
    // In-flight takes, keyed by their pre-reserved store id. Allocation is fine
    // here — that's the point of the worker.
    let mut takes: HashMap<Id, Vec<f32>> = HashMap::new();
    let mut wait = IDLE;
    loop {
        let mut worked = false;
        // Taken before what there is to be written is looked at, and done after it.
        let going = std::mem::take(&mut *gone.lock().unwrap_or_else(PoisonError::into_inner));
        while let Ok(msg) = ctl.pop() {
            worked = true;
            match msg {
                CapCtl::Block { id, n, channels } => {
                    let buf = takes
                        .entry(id)
                        .or_insert_with(|| Vec::with_capacity(1 << 20));
                    let had = buf.len();
                    for _ in 0..n {
                        match data.pop() {
                            Ok(s) => buf.push(s),
                            // Unreachable per the protocol invariant (samples
                            // precede their header); bail rather than spin.
                            Err(_) => break,
                        }
                    }
                    copy(id, buf, channels, false, &mut tell);
                    let mut outlines = open(outlines);
                    let outline = outlines.entry(id).or_default();
                    outline.add(&buf[had..], channels as usize);
                    if matches!(outline.copy, Copied::Wanted) {
                        outline.copy = Copied::Made(buf.clone());
                    }
                }
                CapCtl::Note { id, said } => {
                    let (path, bytes) = noted.entry(id).or_default();
                    bytes.extend(said);
                    if path.is_none() {
                        *path = placed(id).map(|p| notes_beside(&p));
                    }
                    if let Some(path) = path {
                        tell(Piece::Notes(path.clone(), std::mem::take(bytes)));
                    }
                }
                CapCtl::NoMore { id } => {
                    if let Some((Some(path), _)) = noted.remove(&id) {
                        tell(Piece::End(path));
                    }
                }
                CapCtl::End { id } => {
                    open(outlines).remove(&id);
                    let samples = takes.remove(&id).unwrap_or_default();
                    copy(id, &samples, 0, true, &mut tell);
                    let samples = Arc::new(samples);
                    let mut item = FinishedTake { id, samples };
                    for tries in 0.. {
                        match ret.push(item) {
                            Ok(()) => break,
                            Err(PushError::Full(v)) => {
                                // The engine has stalled its drain; retry
                                // briefly, then give up — the take is lost
                                // (nothing else references this id).
                                if tries > 5_000 {
                                    break;
                                }
                                item = v;
                                std::thread::sleep(Duration::from_millis(1));
                            }
                        }
                    }
                }
            }
        }
        for path in going {
            tell(Piece::Gone(notes_beside(&path)));
            tell(Piece::Gone(path));
        }
        if worked {
            wait = IDLE;
        } else {
            if ctl.is_abandoned() {
                return; // the owner was dropped; in-flight takes are moot
            }
            std::thread::sleep(wait);
            wait = (wait * 2).min(LONGEST);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for whatever a caller keys recordings by.
    #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
    struct TakeId(u64);

    /// Wait (bounded) for the next finished take.
    fn wait_finished(bus: &mut CaptureBus<TakeId>) -> FinishedTake<TakeId> {
        for _ in 0..2_000 {
            if let Some(f) = bus.pop_finished() {
                return f;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("capture worker did not deliver in time");
    }

    /// What a crash would leave: the file, as far as it had got.
    #[test]
    fn a_take_is_on_disk_before_it_is_finished() {
        let dir = std::env::temp_dir().join(format!("applause-aside-{}", std::process::id()));
        let mut bus = CaptureBus::spawn();
        let at = |id: TakeId| dir.join(format!("{}", id.0));
        let ramp: Vec<f32> = (0..40_000).map(|i| i as f32).collect();
        let written = |id| match read_aside(&at(id)) {
            Ok((samples, 2)) => samples.len(),
            _ => 0,
        };
        let wait = |id, len| {
            for _ in 0..2_000 {
                if written(id) >= len {
                    return;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            panic!("{} of {len} written", written(id));
        };
        // Begun before anybody wanted it on disk.
        bus.push_frames(TakeId(1), &ramp[..1000], 2);
        std::thread::sleep(Duration::from_millis(40));
        let dir_of = dir.clone();
        let place = move |id: TakeId| dir_of.join(format!("{}", id.0));
        bus.source.keep_aside(Some(Arc::new(place)));
        bus.push_frames(TakeId(1), &ramp[1000..30_000], 2);
        wait(TakeId(1), 30_000);
        assert_eq!(read_aside(&at(TakeId(1))).unwrap().0, ramp[..30_000]);
        // The rest, however little, when it ends.
        bus.push_frames(TakeId(1), &ramp[30_000..30_010], 2);
        bus.end_take(TakeId(1));
        assert_eq!(wait_finished(&mut bus).samples.len(), 30_010);
        wait(TakeId(1), 30_010);
        // Cut off in the middle of a frame.
        let bytes = std::fs::read(at(TakeId(1))).unwrap();
        std::fs::write(at(TakeId(2)), &bytes[..4 + 8 * 5 + 6]).unwrap();
        assert_eq!(read_aside(&at(TakeId(2))).unwrap(), (ramp[..10].to_vec(), 2));
        std::fs::write(at(TakeId(2)), []).unwrap();
        assert!(read_aside(&at(TakeId(2))).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Blocks streamed for a take come back assembled in order.
    #[test]
    fn streams_and_assembles_a_take() {
        let mut bus = CaptureBus::spawn();
        let id = TakeId(7);

        let a: Vec<f32> = (0..500).map(|i| i as f32 / 1000.0).collect();
        let b: Vec<f32> = (500..1200).map(|i| i as f32 / 1000.0).collect();
        assert_eq!(bus.push_block(id, &a), a.len());
        assert_eq!(bus.push_block(id, &b), b.len());
        assert!(bus.end_take(id));

        let fin = wait_finished(&mut bus);
        assert_eq!(fin.id, id);
        assert_eq!(fin.samples.len(), 1200, "both blocks assembled");
        assert_eq!(fin.samples[499], 0.499, "in order");
        assert_eq!(fin.samples[500], 0.5, "no seam gap");
    }

    /// Two takes interleaved block-by-block (simultaneous armed tracks) don't
    /// cross-contaminate.
    #[test]
    fn interleaved_takes_stay_separate() {
        let mut bus = CaptureBus::spawn();
        let (ida, idb) = (TakeId(1), TakeId(2));
        for _ in 0..10 {
            assert_eq!(bus.push_block(ida, &[0.25; 64]), 64);
            assert_eq!(bus.push_block(idb, &[-0.5; 64]), 64);
        }
        assert!(bus.end_take(ida));
        assert!(bus.end_take(idb));
        let fin1 = wait_finished(&mut bus);
        let fin2 = wait_finished(&mut bus);
        let (fa, fb) = if fin1.id == ida {
            (fin1, fin2)
        } else {
            (fin2, fin1)
        };
        assert_eq!(fa.samples.len(), 640);
        assert!(
            fa.samples.iter().all(|&s| s == 0.25),
            "take A holds only A's signal"
        );
        assert_eq!(fb.samples.len(), 640);
        assert!(
            fb.samples.iter().all(|&s| s == -0.5),
            "take B holds only B's signal"
        );
    }

    #[test]
    fn what_there_is_of_a_take_can_be_had_before_it_ends() {
        let mut bus = CaptureBus::spawn();
        let id = TakeId(3);
        let a: Vec<f32> = (0..500).map(|i| i as f32).collect();
        bus.push_block(id, &a);
        let mut had = None;
        for _ in 0..2_000 {
            had = bus.so_far(id);
            if had.is_some() {
                break;
            }
            // It goes on being recorded meanwhile.
            bus.push_block(id, &[1000.0]);
            std::thread::sleep(Duration::from_millis(1));
        }
        let had = had.expect("a copy");
        assert_eq!(had[..500], a);
        bus.end_take(id);
        let whole = wait_finished(&mut bus);
        assert_eq!(whole.samples[..had.len()], had, "and the take has lost nothing");
        assert!(bus.so_far(id).is_none(), "one that is finished is not looked at");
    }

    /// What a take looks like can be seen while it is being recorded, a little
    /// at a time, and comes out the same as if it had been looked at once.
    #[test]
    fn a_take_can_be_seen_before_it_is_finished() {
        let mut bus = CaptureBus::spawn();
        let id = TakeId(4);
        assert_eq!(bus.sketch(id, &mut Vec::new()), None, "nothing yet");

        // Two channels, the second the louder one, in blocks that end in the
        // middle of a pair.
        let wave = |f: usize| ((f * 37) % 101) as f32 / 101.0 - 0.5;
        let both: Vec<f32> = (0..1000)
            .flat_map(|f| [0.1 * wave(f), wave(f + 3)])
            .collect();
        let mut seen = Vec::new();
        for (done, block) in both.chunks(2 * 90).enumerate() {
            assert_eq!(bus.push_frames(id, block, 2), block.len());
            let frames = (90 * (done + 1)).min(1000) as u64;
            for tries in 0.. {
                assert!(tries < 2_000, "the worker never drew block {done}");
                if bus.sketch(id, &mut seen) == Some(frames) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let want: Vec<(f32, f32)> = both
            .chunks(2 * SKETCH)
            .map(|b| {
                b.iter()
                    .fold((f32::MAX, f32::MIN), |(lo, hi), s| (lo.min(*s), hi.max(*s)))
            })
            .collect();
        assert_eq!(seen, want);

        assert!(bus.end_take(id));
        wait_finished(&mut bus);
        assert_eq!(bus.sketch(id, &mut seen), None, "it is a recording now");
        assert_eq!(seen, want, "and what was seen of it is left alone");
    }

    /// A full data ring makes `push_block` accept a partial block (and report
    /// it) instead of blocking or spilling.
    #[test]
    fn overflow_drops_bounded_not_blocking() {
        let mut bus = CaptureBus::spawn();
        let id = TakeId(3);
        let chunk = vec![0.1f32; 100_000];
        let mut accepted = 0usize;
        // Push way past the data ring capacity, faster than the worker can
        // possibly drain: accepted must be bounded by capacity + drainage, and
        // every call returns promptly.
        for _ in 0..64 {
            accepted += bus.push_block(id, &chunk);
        }
        assert!(accepted > 0, "some samples accepted");
        assert!(bus.end_take(id));
        let fin = wait_finished(&mut bus);
        assert_eq!(
            fin.samples.len(),
            accepted,
            "assembled exactly the accepted samples"
        );
    }
}
