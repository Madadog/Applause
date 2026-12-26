//! **Who makes the responses**: a thread that has nothing to do with the sound,
//! one for all the convolution reverbs there are.
//!
//! A knob that changes a response is turned on the audio thread, which may not
//! do the work. It writes down what is [`Asked`] for, in plain words anybody may
//! read, and plays on with the response it has. The thread looks at those words
//! some tens of times a second while anything is moving, makes what is wanted,
//! and leaves it in the [`Inbox`]. (The speech synthesiser has its voice files
//! looked after the same way.)
//!
//! A render to a file does not wait for the clock, so it has to wait for the
//! thread instead: before it begins ([`TakesState::waiting`]) and after every
//! block that asked for something ([`TakesState::catching_up`]). So a decay that
//! is automated lands on the same sample each time.
//!
//! What has been worked out is shared: ten tracks in the same hall have one
//! hall between them.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread::Thread;
use std::time::{Duration, Instant};

use applause_plugin::{Inbox, Recording, TakesState};

use super::super::common::ease;
use super::engine::{Ir, Parcel};
use super::params::{Shape, SHAPES};
use super::shape::{self, Picture, Sound, Times, BANDS, CENTRES};
use super::spaces::{self, LONGEST, OWN};

/// How often the thread looks while something is being changed, and when
/// nothing has been for a while.
const BUSY: Duration = Duration::from_millis(12);
const IDLE: Duration = Duration::from_millis(70);
/// How long that while is.
const CALM: Duration = Duration::from_secs(2);
/// How long what may be wanted again is kept.
const KEPT: Duration = Duration::from_secs(20);

/// What is wanted, as the audio thread last had it.
struct Asked {
    /// Goes up with every change.
    times: AtomicU32,
    values: [AtomicU32; SHAPES.len()],
}

/// A finished response, and what there is to know about it.
#[derive(Clone)]
pub struct Shown {
    pub picture: Arc<Picture>,
    /// How long each octave takes to die away.
    pub times: Times,
    /// The same, before anything was done to it.
    pub was: Times,
    /// How long it is, in seconds.
    pub seconds: f32,
    /// Whether it is heard from each side on both.
    pub crosses: bool,
    /// What it is of.
    pub shape: Shape,
}

/// What the processor and everybody else have in common.
pub struct Desk {
    asked: Asked,
    pub(super) inbox: Inbox<Parcel>,
    /// The one it plays has been arrived at.
    pub(super) settled: AtomicBool,
    rate: AtomicU32,
    kept: Mutex<Kept>,
    me: Weak<Desk>,
}

#[derive(Default)]
struct Kept {
    /// The file of one's own, and which of all there have been.
    own: Option<Arc<dyn Recording>>,
    no: u32,
    /// What the last response was made by: the count of [`Asked`], the file and
    /// the rate.
    made: Option<(u32, u32, u32)>,
    shown: Option<Shown>,
    /// How many times something has still to be sent for the old ones to come
    /// back.
    sweeps: u8,
}

impl Desk {
    pub(super) fn new() -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            asked: Asked {
                times: AtomicU32::new(0),
                values: Default::default(),
            },
            inbox: Inbox::new(),
            settled: AtomicBool::new(true),
            rate: AtomicU32::new(0),
            kept: Mutex::default(),
            me: me.clone(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Say what is wanted. For the audio thread.
    pub(super) fn ask(&self, value: impl Fn(u32) -> f32) {
        let mut new = false;
        for (slot, id) in self.asked.values.iter().zip(SHAPES) {
            let v = value(id).to_bits();
            new |= slot.swap(v, SeqCst) != v;
        }
        if new {
            self.asked.times.fetch_add(1, SeqCst);
        }
    }

    /// Play at this rate from now on. Off the audio thread.
    pub(super) fn begin(&self, rate: f32) {
        self.rate.store(rate.to_bits(), SeqCst);
        self.lock().made = None;
        keep(&self.me);
    }

    fn shape(&self) -> Shape {
        let of = |id: u32| {
            let k = SHAPES.iter().position(|s| *s == id).expect("one of them");
            f32::from_bits(self.asked.values[k].load(SeqCst))
        };
        Shape::read(of)
    }

    fn wanted(&self, no: u32) -> (u32, u32, u32) {
        let times = self.asked.times.load(SeqCst);
        (times, no, self.rate.load(SeqCst))
    }

    fn is_behind(&self) -> bool {
        let kept = self.lock();
        self.rate.load(SeqCst) != 0 && kept.made != Some(self.wanted(kept.no))
    }

    /// The response there is by now, for the window.
    pub fn shown(&self) -> Option<Shown> {
        self.lock().shown.clone()
    }

    /// Whether it has a file of one's own to play, could one be read.
    pub fn has_file(&self) -> bool {
        self.lock().own.is_some()
    }

    /// Do what there is to do. Whether that was anything.
    fn look(&self, shelf: &mut Shelf) -> bool {
        let (wanted, own) = {
            let mut kept = self.lock();
            let wanted = self.wanted(kept.no);
            if kept.made == Some(wanted) {
                if kept.sweeps > 0 && self.settled.load(SeqCst) {
                    kept.sweeps -= 1;
                    self.inbox.put(Box::default());
                }
                return kept.sweeps > 0;
            }
            (wanted, kept.own.clone())
        };
        let shape = self.shape();
        let rate = f32::from_bits(wanted.2);
        if rate <= 0.0 {
            return false;
        }
        let done = shelf.finished(shape, rate, own.as_ref(), wanted.1);
        let mut kept = self.lock();
        // Before it is sent, so that whoever sees it has come knows this.
        self.settled.store(false, SeqCst);
        self.inbox.put(Box::new(Parcel::new(done.ir.clone())));
        kept.made = Some(wanted);
        kept.shown = Some(done.shown.clone());
        kept.sweeps = 2;
        true
    }
}

impl TakesState for Desk {
    /// There is nothing in it: what it plays is a parameter, or the file.
    fn put_state(&self, _state: Option<&[u8]>) {
        self.lock().no = next_number();
        ring();
    }

    fn put_sounds(&self, sounds: &[Option<Arc<dyn Recording>>]) {
        self.lock().own = sounds.first().cloned().flatten();
    }

    fn waiting(&self) -> usize {
        let behind = self.is_behind();
        if behind {
            ring();
        }
        usize::from(behind)
    }

    fn catching_up(&self) -> bool {
        self.waiting() > 0
    }

    fn any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// A different number for every file there has been, whoever has it.
fn next_number() -> u32 {
    static LAST: AtomicU32 = AtomicU32::new(0);
    LAST.fetch_add(1, SeqCst) + 1
}

/// Everybody the thread works for, and the thread if there is one.
#[derive(Default)]
struct Staff {
    desks: Vec<Weak<Desk>>,
    thread: Option<Thread>,
}

fn staff() -> MutexGuard<'static, Staff> {
    static STAFF: Mutex<Staff> = Mutex::new(Staff {
        desks: Vec::new(),
        thread: None,
    });
    STAFF.lock().unwrap_or_else(|e| e.into_inner())
}

/// Look at once.
fn ring() {
    if let Some(thread) = &staff().thread {
        thread.unpark();
    }
}

/// Have the thread look after `desk` as long as it is there.
fn keep(desk: &Weak<Desk>) {
    let mut staff = staff();
    if !staff.desks.iter().any(|d| d.ptr_eq(desk)) {
        staff.desks.push(desk.clone());
    }
    match &staff.thread {
        Some(thread) => thread.unpark(),
        None => {
            let thread = std::thread::Builder::new().name("impulse responses".into());
            let started = thread.spawn(run).ok();
            staff.thread = started.map(|t| t.thread().clone());
        }
    }
}

/// The thread: until there is nobody left to work for.
fn run() {
    let mut shelf = Shelf::default();
    let mut last = Instant::now();
    loop {
        let desks: Vec<Arc<Desk>> = {
            let mut staff = staff();
            staff.desks.retain(|d| d.strong_count() > 0);
            if staff.desks.is_empty() {
                staff.thread = None;
                return;
            }
            staff.desks.iter().filter_map(Weak::upgrade).collect()
        };
        for desk in &desks {
            // One that cannot be made leaves things as they are.
            let look = std::panic::AssertUnwindSafe(|| desk.look(&mut shelf));
            match std::panic::catch_unwind(look) {
                Ok(true) => last = Instant::now(),
                Ok(false) => {}
                Err(_) => {
                    let mut kept = desk.lock();
                    kept.made = Some(desk.wanted(kept.no));
                }
            }
        }
        drop(desks);
        shelf.tidy();
        let calm = last.elapsed() > CALM;
        std::thread::park_timeout(if calm { IDLE } else { BUSY });
    }
}

/// A response as it comes, at the rate and size it is wanted in.
struct Base {
    sound: Sound,
    times: Times,
    /// When there is only noise left of each band.
    knees: Times,
}

/// What a [`Base`] is made by: the space, the size, the rate, whether it is
/// trimmed, and which file.
type BaseKey = (u32, u32, u32, bool, u32);

struct Finished {
    ir: Arc<Ir>,
    shown: Shown,
}

/// What has been worked out, for whoever wants it next.
#[derive(Default)]
struct Shelf {
    bases: Vec<(BaseKey, Arc<Base>, Instant)>,
    /// As long as somebody plays it.
    finished: Vec<(BaseKey, Shape, Weak<Ir>, Shown)>,
}

impl Shelf {
    fn tidy(&mut self) {
        self.bases.retain(|b| b.2.elapsed() < KEPT);
        self.finished.retain(|f| f.2.strong_count() > 0);
    }

    fn base(&mut self, key: BaseKey, own: Option<&Arc<dyn Recording>>) -> Arc<Base> {
        if let Some(b) = self.bases.iter_mut().find(|b| b.0 == key) {
            b.2 = Instant::now();
            return b.1.clone();
        }
        let (space, size, rate) = (key.0, f32::from_bits(key.1), f32::from_bits(key.2));
        let base = Arc::new(base(space, size, rate, key.3, own));
        // The biggest are some megabytes each.
        if self.bases.len() >= 4 {
            let oldest = (0..self.bases.len()).min_by_key(|k| self.bases[*k].2);
            self.bases.swap_remove(oldest.expect("there are four"));
        }
        self.bases.push((key, base.clone(), Instant::now()));
        base
    }

    fn finished(
        &mut self,
        shape: Shape,
        rate: f32,
        own: Option<&Arc<dyn Recording>>,
        no: u32,
    ) -> Finished {
        let is_own = shape.space == OWN;
        let key = (
            shape.space,
            shape.size.to_bits(),
            rate.to_bits(),
            is_own && shape.trim,
            if is_own { no } else { 0 },
        );
        let same = self.finished.iter().find(|f| f.0 == key && f.1 == shape);
        if let Some((ir, shown)) = same.and_then(|f| Some((f.2.upgrade()?, f.3.clone()))) {
            return Finished { ir, shown };
        }
        let done = finish(&self.base(key, own), shape);
        let weak = Arc::downgrade(&done.ir);
        self.finished.push((key, shape, weak, done.shown.clone()));
        done
    }
}

/// The file as it is to be used: no more of it than there may be, and none of
/// the silence before it.
fn of_file(own: &dyn Recording, rate: f32, trim: bool) -> Sound {
    let channels = match own.channels() {
        4 => 4,
        n => n.min(2),
    };
    let most = own.frames().min((LONGEST * rate) as usize);
    let mut sides: Vec<Vec<f32>> = (0..channels)
        .map(|c| own.channel(c))
        .map(|x| x[..most.min(x.len())].to_vec())
        .collect();
    for x in sides.iter_mut().flatten() {
        if !x.is_finite() {
            *x = 0.0;
        }
    }
    if trim {
        let from = shape::begins(&sides, rate);
        sides
            .iter_mut()
            .for_each(|s| drop(s.drain(..from.min(s.len()))));
    }
    if own.frames() > most {
        let over = (0.05 * rate) as usize;
        sides.iter_mut().for_each(|s| shape::close(s, over));
    }
    Sound { sides, rate }
}

fn base(space: u32, size: f32, rate: f32, trim: bool, own: Option<&Arc<dyn Recording>>) -> Base {
    let space = spaces::at(space as f32);
    let sound = match (space, own) {
        (Some(space), _) => space.make(),
        (None, Some(own)) => of_file(&**own, rate, trim),
        (None, None) => Sound {
            sides: vec![Vec::new(); 2],
            rate,
        },
    };
    let sound = sound.stretched(size, rate);
    let known = space.and_then(|s| s.times());
    let (times, knees) = match known {
        // Slower is longer, and lower.
        Some(times) => (
            CENTRES.map(|hz| size * shape::between(times, hz * size)),
            [f32::MAX; BANDS],
        ),
        None => {
            let (times, knees) = Picture::of(&sound.sides, rate, 1_000).times();
            // What was worked out has no noise of its own.
            let knees = if space.is_some() {
                [f32::MAX; BANDS]
            } else {
                knees
            };
            (times, knees)
        }
    };
    Base {
        sound,
        times,
        knees,
    }
}

/// Where the early part gives way to the late one, in seconds.
const EARLY: (f32, f32) = (0.05, 0.11);

/// Do to `base` everything that is asked for, and get it ready to play.
fn finish(base: &Base, shape: Shape) -> Finished {
    let rate = base.sound.rate;
    let samples = |seconds: f32| (seconds.clamp(0.0, 60.0) * rate) as usize;
    let mut sides = base.sound.sides.clone();
    let start = samples(shape.start);
    if start > 0 {
        for side in &mut sides {
            side.drain(..start.min(side.len()));
            // Begun in the middle of something.
            let over = (0.001 * rate) as usize;
            for (k, x) in side.iter_mut().enumerate().take(over) {
                *x *= ease(k as f32 / over as f32);
            }
        }
    }
    let mut times = base.times;
    if !shape.bands.is_flat() {
        times = shape.bands.of(&base.times);
        let knees = base.knees.map(|k| (k - shape.start).max(0.0));
        shape::decay(&mut sides, rate, &base.times, &times, &knees);
    }
    let [early, late] = [
        (2.0 * shape.early).min(1.0),
        (2.0 - 2.0 * shape.early).min(1.0),
    ];
    let length = samples(shape.length);
    let whole = shape.length >= super::params::ALL_OF_IT;
    let frames = sides.iter().map(Vec::len).max().unwrap_or(0);
    let kept = if whole { frames } else { frames.min(length) };
    for side in &mut sides {
        side.resize(kept, 0.0);
        if early != late {
            for (k, x) in side.iter_mut().enumerate() {
                let t = k as f32 / rate;
                let far = ((t - EARLY.0) / (EARLY.1 - EARLY.0)).clamp(0.0, 1.0);
                *x *= early + (late - early) * ease(far);
            }
        }
        if kept < frames {
            shape::close(side, samples(0.004 + 0.06 * shape.length).min(kept));
        }
        if shape.reverse {
            side.reverse();
        }
        let over = samples(shape.fade_in);
        for (k, x) in side.iter_mut().enumerate().take(over) {
            *x *= ease(k as f32 / over as f32);
        }
    }
    // Turned round, it is meant to end at its loudest.
    let sharp = shape.reverse.then_some(samples(0.003));
    finish_off(&mut sides, sharp);
    let mut picture = Picture::of(&sides, rate, 240);
    let loud = picture.loudness();
    let gain = if loud > 1e-20 {
        loud.sqrt().recip()
    } else {
        0.0
    };
    sides.iter_mut().flatten().for_each(|x| *x *= gain);
    for column in &mut picture.columns {
        column.iter_mut().for_each(|p| *p *= gain * gain);
    }
    let each: Vec<&[f32]> = sides.iter().map(|s| &s[..]).collect();
    let ir = Arc::new(Ir::new(&each));
    let shown = Shown {
        seconds: ir.frames() as f32 / rate,
        picture: Arc::new(picture),
        times,
        was: base.times,
        crosses: sides.len() >= 4,
        shape,
    };
    Finished { ir, shown }
}

/// Leave out what is too quiet to matter at the end, all of it together 90 dB
/// under the rest, and let what is left end in nothing.
fn finish_off(sides: &mut [Vec<f32>], sharp: Option<usize>) {
    let frames = sides.iter().map(Vec::len).max().unwrap_or(0);
    const STEP: usize = 256;
    let power: Vec<f64> = (0..frames.div_ceil(STEP))
        .map(|k| {
            let piece = |s: &Vec<f32>| -> f64 {
                let piece = s.iter().skip(k * STEP).take(STEP);
                piece.map(|x| f64::from(*x) * f64::from(*x)).sum()
            };
            sides.iter().map(piece).sum()
        })
        .collect();
    let all: f64 = power.iter().sum();
    let mut left = 0.0;
    let mut end = power.len();
    while end > 0 && left + power[end - 1] <= all * 1e-9 {
        left += power[end - 1];
        end -= 1;
    }
    let end = (end * STEP).min(frames);
    let loud_to_the_end = end + STEP >= frames
        && power[power.len().saturating_sub(4)..].iter().sum::<f64>() > all * 1e-7;
    for side in sides {
        side.truncate(end);
        // A decay cut short: over the last tenth of it.
        let slow = if loud_to_the_end {
            side.len() / 10
        } else {
            STEP
        };
        let over = sharp.unwrap_or(slow).min(side.len() / 4);
        shape::close(side, over);
    }
}
