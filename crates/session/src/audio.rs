//! **Giving the engine to a device** — and taking it back.
//!
//! Up to here the session has *been* the audio thread: it called
//! [`Engine::render`] itself, on whatever thread it happened to be on, and
//! every question about the engine was a method call. Opening a device inverts
//! that. The engine moves into a callback the operating system schedules, and
//! the session is left holding two wires — a [`Control`](applause_engine::Control)
//! ring going in and a [`Shared`] block coming back.
//!
//! # The engine is parked, not moved
//!
//! The obvious implementation moves the engine into the callback closure. Then
//! it is *gone*: a bounce cannot render it, a sample-rate change cannot rebuild
//! it, and closing the device drops it along with every plugin instance the
//! project has loaded.
//!
//! So it is parked in an [`EngineCell`] instead, which both sides hold. The
//! audio thread takes it with [`try_take`](EngineCell::try_take) — a
//! compare-exchange that never waits and never allocates. The session takes it
//! with [`take`](EngineCell::take), which does wait, and that is the point:
//! while the session holds it the callback finds the cell occupied and renders
//! silence, which is exactly the behaviour a bounce wants. Freewheeling falls
//! out of the ownership rather than being a mode.
//!
//! **This is the one place the audio thread touches a lock, and it never
//! blocks on one.** A failed acquire is not contention to be waited out; it is
//! the session deliberately holding the engine, and silence is the correct
//! output for the duration. [`Health::freewheels`](applause_engine::Health)
//! counts the blocks it happened to, so "the audio cut out" is a number rather
//! than a report.
//!
//! # Input is a ring, not a callback
//!
//! Capture arrives on its own thread, on its own clock, in its own callback.
//! It pushes interleaved frames into a ring; the *output* callback pulls from
//! it and hands them to the engine one block at a time. Two devices are two
//! clocks, so the ring is also where drift shows up: it drains dry (the engine
//! reads silence) or it backs up (the backlog is dropped rather than allowed to
//! become latency).
//!
//! # One device, several engines
//!
//! A program with two projects open has two engines and one soundcard. The
//! callback therefore does not hold *an* engine: it holds a `Socket`, and
//! [`Device::plug`] changes what is in it while the stream runs — a finished
//! `Arc` in over one ring, the old one back over another, so the audio thread
//! neither allocates, waits nor drops. Closing and reopening the stream would
//! do the same job and cost a gap, a renegotiated buffer size and, under JACK,
//! every connection somebody had made by hand. See
//! [`Session::hand_over`](crate::Session::hand_over).

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use applause_engine::{Config, DisposalWorker, Engine, EngineHandle, Shared};
use applause_io::{cpal, IoError};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::measure::Measure;

/// How much capture the input ring holds, as a fraction of a second. Deep
/// enough to absorb the jitter between two independent device clocks, shallow
/// enough that a backlog is a glitch rather than a growing delay.
const INPUT_RING_SECONDS: f32 = 0.25;

/// The engine, parked where a device callback and the session can both reach
/// it — but only one at a time.
///
/// See this module's docs for why it is a lock and why that is not the thing it
/// looks like.
pub struct EngineCell {
    engine: Mutex<Engine>,
    /// Held out here so the callback can report a failed acquire *without*
    /// acquiring anything.
    shared: Arc<Shared>,
}

impl EngineCell {
    pub fn new(cfg: Config) -> (Arc<Self>, EngineHandle, DisposalWorker) {
        let (engine, handle, worker) = Engine::new(cfg);
        let shared = Arc::clone(engine.shared());
        (
            Arc::new(Self {
                engine: Mutex::new(engine),
                shared,
            }),
            handle,
            worker,
        )
    }

    /// Take the engine, waiting for the current block to finish if a device is
    /// mid-callback. At most one period — a few milliseconds.
    pub fn take(&self) -> MutexGuard<'_, Engine> {
        // A poisoned cell means a previous holder panicked mid-block. What is
        // behind it is a mix that may be mid-ramp, not a broken invariant, so
        // recovering the engine beats refusing to ever play again.
        self.engine.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Take the engine **or don't** — the audio thread's version. Never waits.
    pub fn try_take(&self) -> Option<MutexGuard<'_, Engine>> {
        match self.engine.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// Replace the engine, keeping this cell's identity **and its readout**.
    ///
    /// [`Config`] is fixed for the life of an engine, so changing the sample
    /// rate or the input width means building a new one. Doing it here rather
    /// than by replacing the cell is what lets it happen while a device is
    /// running: the callback holds this `Arc`, and its next block finds the new
    /// engine behind it. A display holding the [`Shared`] doesn't go blank
    /// either, because the new engine publishes into the same one.
    pub fn install(&self, cfg: Config) -> (EngineHandle, DisposalWorker) {
        let (engine, handle, worker) = Engine::with_shared(cfg, Arc::clone(&self.shared));
        // The old engine is dropped here, on this thread — plugin instances and
        // all. That is the whole reason the disposal thread exists for the
        // *audio* thread and is not needed here.
        *self.take() = engine;
        (handle, worker)
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }
}

/// How many engines can be on their way to a callback at once. One is usual;
/// the rest is for a callback that has stalled while somebody flicks between
/// projects, and past that the last one waits in [`Plug::waiting`].
const PLUG_SLOTS: usize = 8;

/// The session's end of the wire that says which engine a device plays.
struct Plug {
    next: Producer<Arc<EngineCell>>,
    /// Engines the callback has finished with, to be let go of on this thread.
    spent: Consumer<Arc<EngineCell>>,
    /// The engine that did not fit in the ring, if one did not. Only the
    /// latest: an engine plugged in and replaced before it was ever played
    /// need not be.
    waiting: Option<Arc<EngineCell>>,
}

/// The callback's end: the engine it is playing, and where the next arrives.
struct Socket {
    now: Arc<EngineCell>,
    next: Consumer<Arc<EngineCell>>,
    spent: Producer<Arc<EngineCell>>,
}

/// Both ends, with `cell` already plugged in.
fn wire(cell: &Arc<EngineCell>) -> (Plug, Socket) {
    let (next, arriving) = RingBuffer::new(PLUG_SLOTS);
    let (leaving, spent) = RingBuffer::new(PLUG_SLOTS);
    (
        Plug {
            next,
            spent,
            waiting: None,
        },
        Socket {
            now: Arc::clone(cell),
            next: arriving,
            spent: leaving,
        },
    )
}

impl Plug {
    fn plug(&mut self, cell: Arc<EngineCell>) {
        self.waiting = Some(cell);
        self.tend();
    }

    /// Let go of what the callback has finished with, and send what is waiting.
    fn tend(&mut self) {
        while self.spent.pop().is_ok() {}
        if let Some(cell) = self.waiting.take() {
            if let Err(rtrb::PushError::Full(cell)) = self.next.push(cell) {
                self.waiting = Some(cell);
            }
        }
    }
}

impl Socket {
    /// The engine to play this callback, taking up a new one if it has come.
    ///
    /// Takes one only while there is room to send the old one back: the last
    /// reference to an engine may be the one in here, and dropping it would be
    /// freeing a whole project on the audio thread.
    fn cell(&mut self) -> &EngineCell {
        while !self.spent.is_full() {
            let Ok(next) = self.next.pop() else { break };
            let old = std::mem::replace(&mut self.now, next);
            // Cannot fail: this is the only producer, and there was room.
            let _ = self.spent.push(old);
        }
        &self.now
    }
}

/// What a device callback does: take the engine that is plugged in, feed it
/// what was captured, and fill the buffer.
///
/// A value rather than a closure so that something which is not a soundcard can
/// be the callback — see [`Device::by_hand`].
pub struct Player {
    socket: Socket,
    /// Captured frames, interleaved, from the capture callback.
    rx: Option<Consumer<f32>>,
    in_channels: usize,
    max_block: usize,
    scratch: Vec<f32>,
    dropped: Arc<AtomicUsize>,
    gauge: Arc<Gauge>,
}

/// What a callback finds out about its device, for [`Device::way_round`].
struct Gauge {
    /// Frames it was last asked for at a time, 0 before the first.
    frames: AtomicU32,
    /// How many times it has been asked: a device that has stopped asking has
    /// gone away, whatever it says.
    beats: AtomicU32,
    measure: Measure,
}

impl Gauge {
    fn new(sample_rate: f32) -> Arc<Self> {
        Arc::new(Self {
            frames: AtomicU32::new(0),
            beats: AtomicU32::new(0),
            measure: Measure::new(sample_rate),
        })
    }
}

impl Player {
    /// Everything is sized here, before the first callback: the steady state
    /// must not allocate, and a `resize` on block one is an allocation behind a
    /// deadline just like any other.
    fn new(
        socket: Socket,
        rx: Option<Consumer<f32>>,
        in_channels: usize,
        max_block: usize,
        dropped: Arc<AtomicUsize>,
        gauge: Arc<Gauge>,
    ) -> Self {
        Self {
            socket,
            rx,
            in_channels,
            max_block,
            scratch: vec![0.0f32; max_block * in_channels.max(1)],
            dropped,
            gauge,
        }
    }

    /// Whether the device this plays for has been closed. Whoever drives one
    /// [by hand](Device::by_hand) has to ask; a soundcard's callback simply
    /// stops being called.
    pub fn closed(&self) -> bool {
        self.socket.next.is_abandoned()
    }

    /// Fill one interleaved buffer at `rate`. Realtime-safe.
    pub fn play(&mut self, out: &mut [f32], channels: usize, rate: f32) {
        let started = Instant::now();
        let asked = applause_midi::clock();
        let (in_channels, max_block) = (self.in_channels, self.max_block);
        let frames = out.len() / channels.max(1);
        self.gauge.frames.store(frames as u32, Ordering::Relaxed);
        self.gauge.beats.fetch_add(1, Ordering::Relaxed);
        // Plugins in other processes are waited for until this is due, and not
        // as a bounce waits.
        let _live = applause_hosts::apart::live(frames, rate);
        let cell = self.socket.cell();
        let Some(mut engine) = cell.try_take() else {
            // The session is holding the engine — a bounce, or a device
            // change. Silence is the answer, and the count is how anyone
            // finds out it happened.
            out.fill(0.0);
            self.gauge.measure.interrupted();
            cell.shared().note_freewheel();
            return;
        };
        trim_backlog(
            self.rx.as_mut(),
            frames,
            in_channels,
            max_block,
            &self.dropped,
        );
        engine.called(asked, frames);
        let mut done = 0;
        while done < frames {
            // In lockstep, a block at a time: the engine's input scratch is
            // sized to `max_block` and drops what won't fit, so feeding a
            // whole 1024-frame period at once would silently record half of
            // it.
            let n = (frames - done).min(max_block);
            if in_channels > 0 {
                let block = &mut self.scratch[..n * in_channels];
                pull(self.rx.as_mut(), block);
                engine.write_input(block, in_channels);
            }
            let (from, to) = (done * channels, (done + n) * channels);
            engine.render_interleaved(&mut out[from..to], channels);
            let heard = &self.scratch[..n * in_channels];
            let measure = &self.gauge.measure;
            measure.run(heard, in_channels, &mut out[from..to], channels);
            done += n;
        }
        // Released the instant the audio is written, not at the end of the
        // callback: a device that holds the engine for anything it does
        // *besides* rendering is a device the session has to wait behind.
        drop(engine);
        cell.shared().record_load(started.elapsed(), frames, rate);
    }
}

/// Where to capture from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputRequest {
    /// Device name, matched as a case-insensitive substring; `None` takes the
    /// host default.
    pub device: Option<String>,
    /// How many channels to open, counting from the first.
    ///
    /// `None` takes the device's natural width. Deliberately not "every channel
    /// it could offer": under JACK that is 64, because JACK creates as many
    /// ports as anyone asks for, and the answer to "how many inputs has this
    /// interface got" is not a number cpal can be trusted for.
    ///
    /// Ask for a number when a track is armed on a channel beyond the natural
    /// width — a UMC1820's input 6, say. All of them are opened rather than
    /// just the one, so that arming a *different* input is an arrangement edit
    /// and not a device reconfiguration.
    pub channels: Option<usize>,
}

/// What to open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceRequest {
    /// Output device by **exact** name; `None` takes the host default.
    ///
    /// Exact, because silently substituting the default for a device that has
    /// been unplugged is how you end up monitoring the wrong interface.
    pub output: Option<String>,
    /// Where to capture from; `None` opens playback only.
    pub input: Option<InputRequest>,
    /// Requested sample rate. A device that cannot do it runs at its own, and
    /// the session reconfigures to match rather than pretending.
    pub sample_rate: Option<u32>,
    /// Frames per callback — what every DAW's settings dialog calls the buffer
    /// size. `None` leaves it to the host. See
    /// [`PERIODS_PER_BUFFER`](applause_io::PERIODS_PER_BUFFER) for why this is
    /// not the number cpal is asked for.
    pub period: Option<u32>,
    /// How many outputs to open, where that is more than the device has by default: the
    /// third and those after it are for what goes past the mix, such as headphones.
    pub output_channels: Option<usize>,
}

/// An open device: the streams, and what they turned out to be.
///
/// Dropping this stops the audio. The engine is not in here — it is in the
/// [`EngineCell`], which is the whole point.
pub struct Device {
    /// `None` for a device driven [by hand](Device::by_hand).
    _output: Option<applause_io::OutputStream>,
    _input: Option<applause_io::InputStream>,
    /// Which engine the callback plays.
    plug: Plug,
    /// What an engine has to have been built with to be plugged in here.
    cfg: Config,
    /// The rate everything is actually running at, which is not necessarily the
    /// rate that was asked for.
    pub sample_rate: u32,
    /// Frames per callback, when the host committed to one.
    pub period: Option<u32>,
    pub output_name: String,
    pub input_name: Option<String>,
    /// What the backend calls each input socket, in order, where it says
    /// more than a number: empty for one it does not, and for all of them on
    /// a backend that has no names (see [`applause_io::socket_names`]). What a
    /// socket is called until somebody types something better.
    pub input_ports: Vec<String>,
    /// How many outputs there are.
    pub output_channels: usize,
    /// The stride of a captured frame — the number a
    /// [`RecordPlan`](crate::RecordPlan)'s input indices are indices into.
    pub input_channels: usize,
    /// Samples the input ring has thrown away because the output callback was
    /// not draining it: a bounce, or two device clocks disagreeing. Nonzero
    /// during a freewheel is expected.
    dropped: Arc<AtomicUsize>,
    gauge: Arc<Gauge>,
    /// How many callbacks' worth of sound is on its way, there and back — see
    /// [`way_round`](Self::way_round).
    callbacks: u32,
    /// What went less than well in opening it, in words for a person: an
    /// input that could not be had, or one at another rate than the output.
    pub warnings: Vec<String>,
    /// Whether it is watched for going away. A soundcard is; a device driven
    /// by hand stops whenever the hand does, unless it asks to be.
    watched: bool,
    /// How many callbacks there had been when that last changed, and when.
    beat: (u32, Instant),
}

/// How long a device may go without asking for sound before it is taken to
/// have gone away. Longer than any buffer, and than a bounce holding the
/// engine (the callback still runs then, and plays silence).
pub const STALL: std::time::Duration = std::time::Duration::from_millis(1_500);

/// What a callback is taken to be before there has been one.
const PERIOD: u32 = 512;
/// Under JACK, which is also what PipeWire answers to: two on the way to the
/// speakers, and one on the way in.
const JACK_CALLBACKS: u32 = 3;
/// Straight to ALSA the buffer is [longer](applause_io::PERIODS_PER_BUFFER),
/// and kept full: the three before this one, this one, and one coming in.
const ALSA_CALLBACKS: u32 = 4;

impl Device {
    /// What the input is called, if there is one: its own name, or the
    /// output's where one device is both. What a machine files the names of
    /// its sockets under.
    pub fn input_label(&self) -> Option<&str> {
        (self.input_channels > 0).then(|| self.input_name.as_deref().unwrap_or(&self.output_name))
    }

    /// Capture the device dropped for want of anyone reading it.
    pub fn input_dropped(&self) -> usize {
        self.dropped.load(Ordering::Relaxed)
    }

    /// How many frames the device asks for at a time: what it really does, once
    /// it has, which is not always what it said it would. (JACK is asked for
    /// four of its periods and has only ever one.)
    pub fn callback_frames(&self) -> Option<u32> {
        match self.gauge.frames.load(Ordering::Relaxed) {
            0 => self.period,
            n => Some(n),
        }
    }

    /// How long it is from a sample being rendered to what somebody played on
    /// hearing it being there to record, in samples, as far as can be told from
    /// the buffers. What else there is on the way only a
    /// [measurement](Self::measure) can say.
    pub fn way_round(&self) -> u32 {
        self.callback_frames().unwrap_or(PERIOD) * self.callbacks
    }

    /// How long it is from a sample being asked for to it being heard: the way round
    /// without what comes in.
    pub fn ahead(&self) -> Duration {
        let frames = self.callback_frames().unwrap_or(PERIOD) * self.callbacks.saturating_sub(1);
        Duration::from_secs_f64(f64::from(frames) / f64::from(self.sample_rate.max(1)))
    }

    /// The measurement this device makes of itself.
    pub(crate) fn measure(&self) -> &Measure {
        &self.gauge.measure
    }

    /// What an engine has to have been built with to be played by this device:
    /// its rate, and how wide a captured frame is.
    pub fn config(&self) -> Config {
        self.cfg
    }

    /// Play the engine in `cell` from the next callback on, instead of the one
    /// that is playing now. The stream carries on.
    ///
    /// The engine must already have been built with [`config`](Self::config),
    /// for the reason [`resolve`] gives.
    pub(crate) fn plug(&mut self, cell: &Arc<EngineCell>) {
        self.plug.plug(Arc::clone(cell));
    }

    /// The once-a-frame housekeeping of [`plug`](Self::plug): drop, on this
    /// thread, the engines the callback has finished with.
    pub(crate) fn tend(&mut self) {
        self.plug.tend();
    }

    /// Whether there is a soundcard under it, not a hand.
    pub fn is_real(&self) -> bool {
        self._output.is_some()
    }

    /// Watch a device driven [by hand](Self::by_hand) for going away, as a
    /// soundcard is watched: for something that stands in for one.
    pub fn watch(&mut self) {
        self.watched = true;
        self.beat = (self.gauge.beats.load(Ordering::Relaxed), Instant::now());
    }

    /// Whether it has stopped asking for sound: it did ask, and has not for
    /// [`STALL`]. One that never has is not said to have stopped — a server
    /// with nothing to drive it is waiting, and there is nothing to go back to.
    pub fn stalled(&mut self, now: Instant) -> bool {
        let beats = self.gauge.beats.load(Ordering::Relaxed);
        if beats != self.beat.0 {
            self.beat = (beats, now);
            return false;
        }
        self.watched && beats > 0 && now.saturating_duration_since(self.beat.1) >= STALL
    }

    /// Say what a device driven [by hand](Self::by_hand) is to be taken for:
    /// its names, how many frames it is played at a time, and how many of
    /// those the sound is on its way for, there and back. For something that
    /// stands in for a soundcard, so that what is said about one can be seen.
    pub fn pretend(&mut self, output: &str, input: Option<&str>, period: u32, callbacks: u32) {
        self.output_name = output.into();
        self.input_name = input.map(str::to_string);
        self.period = Some(period);
        self.callbacks = callbacks;
    }

    /// Say how many outputs it has: what it is asked for is this wide.
    pub fn pretend_outputs(&mut self, channels: usize) {
        self.output_channels = channels;
    }

    /// Say what the server calls the capture ports of a device driven [by
    /// hand](Self::by_hand), as it writes them (`client:port`): what a
    /// soundcard's are asked for when it is opened.
    pub fn pretend_ports(&mut self, ports: &[String]) {
        let mut names = applause_io::socket_names(ports);
        names.truncate(self.input_channels);
        self.input_ports = names;
    }

    /// A device with no hardware under it: the caller is the callback, and
    /// drives the [`Player`] whenever it likes, on whatever thread it likes.
    /// The last value is the capture end — interleaved frames, `cfg`'s
    /// [`max_in_channels`](Config::max_in_channels) wide.
    ///
    /// For a host this crate has no backend for, and for a test of everything
    /// a device does that is not the hardware's doing.
    pub fn by_hand(cfg: Config, cell: &Arc<EngineCell>) -> (Device, Player, Producer<f32>) {
        let (plug, socket) = wire(cell);
        let dropped = Arc::new(AtomicUsize::new(0));
        let channels = cfg.max_in_channels;
        let slots = (cfg.sample_rate * INPUT_RING_SECONDS) as usize * channels.max(1);
        let gauge = Gauge::new(cfg.sample_rate);
        let (tx, rx) = RingBuffer::<f32>::new(slots.max(cfg.max_block * 4));
        let player = Player::new(
            socket,
            Some(rx),
            channels,
            cfg.max_block,
            Arc::clone(&dropped),
            Arc::clone(&gauge),
        );
        let device = Device {
            _output: None,
            _input: None,
            plug,
            cfg,
            sample_rate: cfg.sample_rate as u32,
            period: None,
            output_name: "by hand".into(),
            input_name: None,
            input_ports: Vec::new(),
            input_channels: channels,
            output_channels: 2,
            dropped,
            gauge,
            // What is handed in is there at once.
            callbacks: 0,
            warnings: Vec::new(),
            watched: false,
            beat: (0, Instant::now()),
        };
        (device, player, tx)
    }
}

/// A device request, turned into the actual devices and the [`Config`] they
/// imply. The result of asking the hardware rather than assuming.
pub struct Resolved {
    output: cpal::Device,
    callbacks: u32,
    input: Option<cpal::Device>,
    /// What the engine must be built with for these devices: the rate they will
    /// really run at, and how wide a captured frame is.
    pub cfg: Config,
}

/// The output devices this machine has, by name.
///
/// Here rather than left to the caller so a frontend needs no dependency of its
/// own on the device layer: a picker is a session question ("what could I open
/// this on?"), and the answer is what [`DeviceRequest::output`] takes.
pub fn output_devices() -> Vec<String> {
    applause_io::output_devices(&applause_io::pick_host())
}

/// The input devices, as `(name, how many channels it could offer)`.
///
/// The channel count is the *maximum* across the device's supported
/// configurations — what a picker should offer — and not what
/// [`InputRequest::channels`] defaults to. Under JACK those differ sharply: the
/// server will create as many ports as anything asks for, so the maximum is a
/// number like 64 while the natural width is two.
pub fn input_devices() -> Vec<(String, u16)> {
    applause_io::input_devices(&applause_io::pick_host())
}

/// The MIDI input ports this machine has, by name.
///
/// Here for the same reason [`output_devices`] is: a picker is a session
/// question, and the answer is what [`Session::open_midi_port`] takes. Matched
/// by name and not by index, because a port list reorders when anything is
/// plugged in and an index would then name a different keyboard.
///
/// [`Session::open_midi_port`]: crate::Session::open_midi_port
pub fn midi_ports() -> Vec<String> {
    applause_io::midi::list_input_ports()
}

/// How many messages the ring from a MIDI port holds.
///
/// Generous on purpose: the producer is a `midir` callback thread that must
/// never block, so the only thing a full ring can do is drop notes, and a
/// dropped note-off is a note that sounds forever. A thousand messages is
/// several seconds of hard playing against a consumer that drains every block.
const MIDI_SLOTS: usize = 1024;

/// A live MIDI input port, parked.
///
/// `midir`'s connection **closes when dropped** and is `Send + !Sync`, so it
/// lives on the session's thread exactly like the cpal streams inside
/// [`Device`] — the same discipline, for the same reason.
pub struct MidiPort {
    _conn: applause_io::midi::MidiConnection,
    pub name: String,
}

/// What reads the ports, by name. See [`applause_midi::mpe`].
pub(crate) type Readers = std::collections::BTreeMap<String, Arc<Mutex<applause_midi::mpe::Reader>>>;

/// Every open MIDI input port, all feeding the engine's one input.
///
/// The engine has one ring, and a ring has one sending end — so the ports
/// share it behind a lock. The lock is taken on the `midir` callback threads
/// (one per port), never on the audio thread, and only against each other:
/// two keyboards played in the same instant wait a few nanoseconds for each
/// other, which no one can hear.
pub struct MidiPorts {
    pub ports: Vec<MidiPort>,
    /// The sending end they share, for what is played without a port.
    tx: Arc<Mutex<Producer<applause_midi::RawMidi>>>,
}

impl MidiPorts {
    /// Open every port in `names` into one fresh ring and hand the engine its
    /// consuming end. A port that will not open is left out and reported; if
    /// none opens, the engine is given no input at all.
    ///
    /// The engine is *taken* rather than messaged: installing a consumer means
    /// dropping the previous one, and a `drop` must not happen in an audio
    /// callback. Holding the engine puts it on this thread instead, at the cost
    /// of one silent block — which is what a device change costs too, and a
    /// port change is just as rare.
    pub(crate) fn open(
        cell: &EngineCell,
        names: &[String],
        readers: &mut Readers,
    ) -> (Option<Self>, Vec<(String, IoError)>) {
        let (tx, rx) = RingBuffer::<applause_midi::RawMidi>::new(MIDI_SLOTS);
        let tx = Arc::new(Mutex::new(tx));
        let (mut ports, mut failed) = (Vec::new(), Vec::new());
        for want in names {
            let tx = Arc::clone(&tx);
            let reader = Arc::clone(readers.entry(want.clone()).or_default());
            let sink: applause_io::midi::Sink = Box::new(move |raw| {
                // A full ring drops, as one port's always did; a poisoned lock
                // means another callback panicked, and this one stays quiet.
                if let (Ok(mut tx), Ok(mut reader)) = (tx.lock(), reader.lock()) {
                    reader.hear(raw, |raw| {
                        let _ = tx.push(raw);
                    });
                }
            });
            match applause_io::midi::open_input_port_with(want, sink) {
                Ok((conn, name)) => ports.push(MidiPort { _conn: conn, name }),
                Err(e) => failed.push((want.clone(), e)),
            }
        }
        match ports.is_empty() {
            true => {
                cell.take().set_midi_input(None);
                (None, failed)
            }
            false => {
                cell.take().set_midi_input(Some(rx));
                (Some(Self { ports, tx }), failed)
            }
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.ports.iter().map(|p| p.name.clone()).collect()
    }

    /// Send `msg` in among what the ports send, as another keyboard would.
    pub(crate) fn join_in(&self, msg: applause_midi::RawMidi) {
        if let Ok(mut tx) = self.tx.lock() {
            let _ = tx.push(msg);
        }
    }
}

/// Give the engine a MIDI input nobody is holding the other end of, and keep
/// the sending half here.
///
/// The same ring [`MidiPort::open`] builds, without the hardware — for a caller
/// that has messages of its own to deliver. See
/// [`Session::write_midi`](crate::Session::write_midi).
pub(crate) fn direct_input(cell: &EngineCell) -> Producer<applause_midi::RawMidi> {
    let (tx, rx) = RingBuffer::<applause_midi::RawMidi>::new(MIDI_SLOTS);
    cell.take().set_midi_input(Some(rx));
    tx
}

/// Work out what `req` will actually get, without opening anything.
///
/// Separate from [`open`] because of the ordering it buys. A plugin activated
/// at 48 k feeding a stream running at 96 k is a bug whose only symptom is that
/// everything is the wrong pitch, and by the time the stream exists it is too
/// late to have set the plugin up differently. So: ask first, reconfigure, then
/// build — and there is no window in which a callback could fire against an
/// engine that isn't ready for it.
pub fn resolve(cfg: Config, req: &DeviceRequest) -> Result<Resolved, IoError> {
    use cpal::traits::HostTrait;
    let host = applause_io::pick_host();
    let output = match &req.output {
        Some(name) => applause_io::pick_output(&host, name)
            .ok_or_else(|| IoError::NoDevice(format!("output device {name:?} not found")))?,
        None => host
            .default_output_device()
            .ok_or_else(|| IoError::NoDevice("no default output device".into()))?,
    };
    let callbacks = match host.id().name() {
        "JACK" => JACK_CALLBACKS,
        _ => ALSA_CALLBACKS,
    };
    let want = req.sample_rate.unwrap_or(cfg.sample_rate as u32);
    let rate = applause_io::resolve_output_rate(&output, want);

    let input = req
        .input
        .as_ref()
        .and_then(|want| input_device(&host, want));
    let max_in = match (&req.input, &input) {
        (Some(want), Some(dev)) => match want.channels {
            Some(n) => n.clamp(1, applause_io::input_channel_count(dev).max(1)),
            None => applause_io::input_natural_channels(dev).max(1),
        },
        _ => cfg.max_in_channels,
    };
    let cfg = Config {
        sample_rate: rate as f32,
        max_in_channels: max_in,
        ..cfg
    };
    Ok(Resolved {
        output,
        callbacks,
        input,
        cfg,
    })
}

/// Open the resolved devices and start playing whatever is in `cell`.
///
/// The engine in the cell must already have been built with
/// [`Resolved::cfg`] — see [`resolve`] for why that ordering is the whole
/// design of this pair.
pub fn open(
    cell: &Arc<EngineCell>,
    resolved: Resolved,
    req: &DeviceRequest,
) -> Result<Device, IoError> {
    let Resolved {
        output: device,
        callbacks,
        input,
        cfg,
    } = resolved;
    let rate = cfg.sample_rate as u32;
    let buffer = match req.period {
        Some(period) => applause_io::period_to_buffer(&device, period),
        None => cpal::BufferSize::Default,
    };

    // Capture first: the output callback is what drains the ring, so the ring
    // has to exist before the callback that reads it does.
    let dropped = Arc::new(AtomicUsize::new(0));
    let mut input_stream = None;
    let mut rx = None;
    let mut in_channels = 0;
    let mut warnings = Vec::new();
    if let Some(dev) = input {
        let reach = cfg.max_in_channels.saturating_sub(1);
        let slots = (rate as f32 * INPUT_RING_SECONDS) as usize * cfg.max_in_channels.max(1);
        let (tx, consumer) = RingBuffer::<f32>::new(slots.max(cfg.max_block * 4));
        match applause_io::build_input_all(&dev, tx, reach, Some(rate)) {
            Ok(stream) => {
                if stream.sample_rate != rate {
                    // Nothing resamples between the two, so this is a pitch
                    // error and not a drift one. Say so rather than record it
                    // wrong and leave someone to wonder why the take is flat.
                    eprintln!(
                        "input runs at {} Hz but output at {rate} Hz — recordings will be \
                         the wrong speed",
                        stream.sample_rate
                    );
                    warnings.push(format!(
                        "the input runs at {} Hz and the output at {rate} Hz, so recordings \
                         will be at the wrong speed and pitch: set both to one rate",
                        stream.sample_rate
                    ));
                }
                in_channels = stream.channels;
                rx = Some(consumer);
                input_stream = Some(stream);
            }
            // Playback is the more important half: a machine whose capture is
            // busy or broken should still play the project.
            Err(why) => {
                eprintln!("input device unavailable ({why}); playing back only");
                warnings.push(format!("the input could not be opened ({why}): playing only"));
            }
        }
    }

    let (plug, socket) = wire(cell);
    let counter = Arc::clone(&dropped);
    let gauge = Gauge::new(rate as f32);
    let gauged = Arc::clone(&gauge);
    let max_block = cfg.max_block;
    let wide = req.output_channels.unwrap_or(2);
    let output = applause_io::build_output_on(device, Some(rate), buffer, wide, move |actual| {
        let mut player = Player::new(socket, rx, in_channels, max_block, counter, gauged);
        move |out: &mut [f32], channels: usize| player.play(out, channels, actual as f32)
    })?;

    Ok(Device {
        sample_rate: output.sample_rate,
        period: applause_io::period_frames(&output.config),
        output_name: output.device_name.clone(),
        input_name: input_stream.as_ref().map(|s| s.device_name.clone()),
        input_ports: match input_stream.is_some() {
            true => {
                let mut ports = applause_io::socket_names(&applause_io::capture_ports(&applause_io::pick_host()));
                ports.truncate(in_channels);
                ports
            }
            false => Vec::new(),
        },
        input_channels: in_channels,
        output_channels: output.config.channels as usize,
        _output: Some(output),
        _input: input_stream,
        plug,
        cfg,
        dropped,
        gauge,
        callbacks,
        warnings,
        watched: true,
        beat: (0, Instant::now()),
    })
}

fn input_device(host: &cpal::Host, req: &InputRequest) -> Option<cpal::Device> {
    use cpal::traits::HostTrait;
    match &req.device {
        Some(query) => applause_io::pick_input(host, query).or_else(|| host.default_input_device()),
        None => host.default_input_device(),
    }
}

/// Fill `out` with captured samples, zeroing whatever the ring couldn't supply.
///
/// A short read is normal at startup and after a freewheel, and it means the
/// engine records silence for those frames rather than the previous block
/// again — which would be an audible stutter written into the take.
fn pull(rx: Option<&mut Consumer<f32>>, out: &mut [f32]) {
    // Zeroed first, and unconditionally: every early return below leaves the
    // buffer silent rather than holding whatever the last block put there.
    let Some(rx) = rx else { return out.fill(0.0) };
    let n = out.len().min(rx.slots());
    out[n..].fill(0.0);
    if let Ok(chunk) = rx.read_chunk(n) {
        let (a, b) = chunk.as_slices();
        out[..a.len()].copy_from_slice(a);
        out[a.len()..a.len() + b.len()].copy_from_slice(b);
        chunk.commit_all();
    }
}

/// Throw away capture that has piled up beyond what this callback can use.
///
/// Input and output are separate clocks even on one interface, and a capture
/// device that is fractionally fast has nowhere to put the surplus: it becomes
/// latency, growing every second until the recording is arriving a bar late. A
/// backlog also builds during a freewheel, when nothing is draining the ring at
/// all. Dropping the oldest frames keeps the delay bounded and makes the loss
/// countable, which is the same trade the capture ring itself makes.
fn trim_backlog(
    rx: Option<&mut Consumer<f32>>,
    frames: usize,
    channels: usize,
    max_block: usize,
    dropped: &AtomicUsize,
) {
    let Some(rx) = rx else { return };
    if channels == 0 {
        return;
    }
    // One callback's worth, plus a block of slack for ordinary jitter.
    let keep = (frames + max_block) * channels;
    let excess = rx.slots().saturating_sub(keep);
    if excess == 0 {
        return;
    }
    if let Ok(chunk) = rx.read_chunk(excess) {
        chunk.commit_all();
    }
    dropped.fetch_add(excess, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ring with `have` samples already in it, and its reading end.
    fn ring(capacity: usize, have: usize) -> (rtrb::Producer<f32>, Consumer<f32>) {
        let (mut tx, rx) = RingBuffer::<f32>::new(capacity);
        for i in 0..have {
            tx.push(i as f32 + 1.0).expect("capacity");
        }
        (tx, rx)
    }

    #[test]
    fn a_full_block_of_capture_is_handed_over_in_order() {
        let (_tx, mut rx) = ring(64, 8);
        let mut out = [0.0f32; 4];
        pull(Some(&mut rx), &mut out);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0]);
        pull(Some(&mut rx), &mut out);
        assert_eq!(out, [5.0, 6.0, 7.0, 8.0], "and the next block continues it");
    }

    /// A short read is padded with silence, not with what was there before.
    ///
    /// The ring runs dry at startup, after a freewheel, and whenever the capture
    /// clock is fractionally slow. Leaving the tail alone would re-record the
    /// previous block — a stutter written into the take, which is worse than the
    /// gap it is hiding and much harder to recognise.
    #[test]
    fn a_short_read_is_padded_with_silence() {
        let (_tx, mut rx) = ring(64, 2);
        let mut out = [9.0f32; 4];
        pull(Some(&mut rx), &mut out);
        assert_eq!(out, [1.0, 2.0, 0.0, 0.0]);
    }

    #[test]
    fn no_capture_stream_reads_as_silence() {
        let mut out = [7.0f32; 4];
        pull(None, &mut out);
        assert_eq!(out, [0.0; 4]);
    }

    /// A backlog is thrown away rather than allowed to become latency.
    ///
    /// Two devices are two clocks. A capture device that is fractionally fast
    /// has nowhere to put the surplus, so without this the ring fills and the
    /// recording arrives later every second — a delay that grows until the take
    /// is a bar behind. Dropping the oldest keeps it bounded and countable.
    #[test]
    fn a_backlog_is_dropped_rather_than_becoming_latency() {
        let dropped = AtomicUsize::new(0);
        let (_tx, mut rx) = ring(4096, 4000);
        // One callback of 64 frames, stereo, with a 64-frame block of slack:
        // 256 samples may stay, the other 3744 are late by definition.
        trim_backlog(Some(&mut rx), 64, 2, 64, &dropped);
        assert_eq!(rx.slots(), 256);
        assert_eq!(dropped.load(Ordering::Relaxed), 3744);

        // And the samples that survive are the *newest* ones.
        let mut out = [0.0f32; 1];
        pull(Some(&mut rx), &mut out);
        assert_eq!(out[0], 3745.0);
    }

    #[test]
    fn an_ordinary_backlog_is_left_alone() {
        let dropped = AtomicUsize::new(0);
        let (_tx, mut rx) = ring(4096, 200);
        trim_backlog(Some(&mut rx), 64, 2, 64, &dropped);
        assert_eq!(
            rx.slots(),
            200,
            "under a callback's worth is jitter, not drift"
        );
        assert_eq!(dropped.load(Ordering::Relaxed), 0);
    }
}
