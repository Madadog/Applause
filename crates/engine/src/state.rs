//! The **state** — everything the audio thread owns and mutates.
//!
//! The split with [`Program`](crate::Program) is the whole architecture in one
//! line: *the program is what the graph is, the state is where it has got to.*
//! A reverb's plan is "algorithmic, 2.4 s, 30 % wet"; its state is the tail
//! currently ringing. Swapping the plan must not disturb the tail, and that is
//! what [`reconcile`](crate::reconcile) exists to guarantee.
//!
//! So the rule for deciding which side a field belongs on is: **would a user
//! notice if this reset when they nudged an unrelated fader?** Voices, delay
//! lines, meter ballistics, gain smoothers and file cursors all would. Gains,
//! routing, mute flags and note lists would not — those are the program.
//!
//! # Cells are built off-thread, always
//!
//! [`Cells`] is constructed by the compiler, never by the audio thread: fresh
//! entries for things the program adds (buffers already sized, plugins already
//! `prepare`d), and a **hole** — `None` — everywhere the compiler expects the
//! engine to carry a running cell across. The audio thread's whole job is to
//! move cells into holes, which is why it can do it without allocating.

use applause_plugin::{CHANNELS, Keys, NoteEvent, Plugin};
use applause_dsp::shelves::{corner, Shelves};

use crate::tuner::Tuner;
use crate::fork::ForkCell;
use crate::id::{NodeId, ProcId, TakeId};
use crate::overhear::Overheard;

/// Sizes the engine is built against. Fixed for the life of an engine: a
/// change here means new cells for everything, which is a compiler job.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub sample_rate: f32,
    /// The largest block [`Engine::render`](crate::Engine::render) will be
    /// handed. Every buffer is sized to this once, up front.
    pub max_block: usize,
    /// Ceiling on events delivered to one processor in one block. Bounded
    /// because the scratch that holds them is pre-allocated; a block carrying
    /// more than this is a stuck-key-scale pathology, and dropping the excess
    /// beats allocating behind a deadline.
    pub max_events: usize,
    /// How many device input channels the engine will accept. Sizes the input
    /// scratch once, up front — a capture plan naming a channel beyond this
    /// records silence rather than growing a buffer mid-block.
    pub max_in_channels: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            sample_rate: 48_000.0,
            max_block: applause_plugin::MAX_BLOCK,
            max_events: 512,
            max_in_channels: 2,
        }
    }
}

/// A one-pole ramp toward a target, so a gain change glides instead of
/// clicking — and, more to the point here, so it keeps gliding *across a
/// program swap*. Its `cur` is exactly the kind of value that must be carried:
/// resetting it to the new target is the click it exists to prevent.
#[derive(Clone, Copy, Debug)]
pub struct Smoother {
    cur: f32,
    coeff: f32,
}

impl Smoother {
    /// Start at `cur`. A new node starts at 0 (silence) and ramps up, so
    /// appearing mid-playback fades in rather than popping.
    pub fn new(cur: f32, coeff: f32) -> Self {
        Self { cur, coeff }
    }

    /// Advance one sample toward `target` and return the value to apply.
    #[inline]
    pub fn next(&mut self, target: f32) -> f32 {
        self.cur += (target - self.cur) * self.coeff;
        self.cur
    }

    /// Where it stands, if [`next`](Self::next) towards `target` would not move
    /// it any more: it is as near as it will ever come, and a whole block can
    /// be given one value.
    pub fn at_rest(&self, target: f32) -> Option<f32> {
        let mut on = *self;
        (on.next(target) == self.cur).then_some(self.cur)
    }

    /// Jump straight to `value` with no ramp.
    ///
    /// For a render that must start from a defined state rather than from
    /// wherever the last one left off — a bounce, where a fade-in would be an
    /// artefact of the render rather than part of the mix.
    pub fn snap(&mut self, value: f32) {
        self.cur = value;
    }

    pub fn value(&self) -> f32 {
        self.cur
    }
}

/// Default per-sample smoothing coefficient — the ramp 1.0 used, so the render
/// corpus's comparison against 1.0's bounces isn't fighting a different one.
pub const GAIN_SMOOTH: f32 = 0.01;

/// A stereo compensating delay, for plugin-delay compensation.
///
/// Its buffer is sized once, off-thread, from
/// [`NodePlan::delay_capacity`](crate::NodePlan::delay_capacity) — the compiler
/// sizes every node to the *graph's* worst case rather than its own, so adding
/// a latent plugin somewhere else doesn't force this node's cell to be rebuilt
/// and drop the audio currently inside the line.
///
/// `process` is allocation-free with a fast path for the overwhelmingly common
/// `delay == 0`.
pub struct DelayLine {
    l: Vec<f32>,
    r: Vec<f32>,
    write: usize,
    delay: usize,
}

/// The last of a sound, to be heard from as many samples ago as whoever asks for it likes:
/// where several hear the same thing, each later than it is made by a time of its own.
pub struct Line<const C: usize> {
    last: [Vec<f32>; C],
    write: usize,
    /// Whether what is in it goes on to the sample before the next.
    fed: bool,
}

impl<const C: usize> Line<C> {
    /// For being heard up to `capacity` late, and written `block` at a time.
    pub fn new(capacity: usize, block: usize) -> Self {
        let n = if capacity == 0 { 0 } else { capacity + block };
        Self { last: std::array::from_fn(|_| vec![0.0; n]), write: 0, fed: false }
    }

    /// What was before is not to be heard after.
    pub fn clear(&mut self) {
        self.fed = false;
    }

    /// The next of the sound, if anybody is going to ask for it.
    pub fn feed(&mut self, wanted: bool, sound: [&[f32]; C]) {
        let (n, size) = (sound[0].len(), self.last[0].len());
        if !wanted || n > size {
            self.fed = false;
            return;
        }
        if !self.fed {
            self.last.iter_mut().for_each(|x| x.fill(0.0));
            (self.write, self.fed) = (0, true);
        }
        let most = n.min(size - self.write);
        for (last, new) in self.last.iter_mut().zip(sound) {
            last[self.write..self.write + most].copy_from_slice(&new[..most]);
            last[..n - most].copy_from_slice(&new[most..]);
        }
        self.write = (self.write + n) % size;
    }

    /// What was fed last, `wait` samples late. Silence if it is not being fed.
    pub fn heard(&self, wait: usize, out: [&mut [f32]; C]) {
        let (n, size) = (out[0].len(), self.last[0].len());
        if !self.fed || n > size {
            out.into_iter().for_each(|x| x.fill(0.0));
            return;
        }
        let from = (self.write + 2 * size - n - wait.min(size - n)) % size;
        let most = n.min(size - from);
        for (last, out) in self.last.iter().zip(out) {
            out[..most].copy_from_slice(&last[from..from + most]);
            out[most..].copy_from_slice(&last[..n - most]);
        }
    }
}

/// What a node keeps for those who hear it late: see [`Lined`](crate::program::Lined).
pub struct Lines {
    pub out: Line<2>,
    pub pre: Line<2>,
    pub said: Line<1>,
    /// Where its own sound waits for what its effects are keyed by.
    pub hold: DelayLine,
}

impl Lines {
    pub fn clear(&mut self) {
        self.out.clear();
        self.pre.clear();
        self.said.clear();
        self.hold.clear();
    }
}

/// The most samples [`DelayLine::process`] moves at once.
const AT_ONCE: usize = 64;

impl DelayLine {
    /// `capacity` is the largest delay this line will ever be asked for.
    pub fn new(capacity: usize) -> Self {
        // +1 so a delay equal to the capacity still has a distinct read slot.
        let n = capacity + 1;
        Self {
            l: vec![0.0; n],
            r: vec![0.0; n],
            write: 0,
            delay: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.l.len().saturating_sub(1)
    }

    /// Zero the line — on a locate, a loop wrap, or the start of an offline
    /// render, so audio from before the discontinuity doesn't bleed across it.
    pub fn clear(&mut self) {
        self.l.fill(0.0);
        self.r.fill(0.0);
        self.write = 0;
    }

    /// Delay `l`/`r` in place by `delay` samples.
    ///
    /// A delay larger than the buffer is **clamped**, not honoured. That is a
    /// compiler contract violation (it sized the buffer), and the choice here
    /// is between slightly misaligned audio and either allocating or reading
    /// out of bounds. Misalignment wins.
    pub fn process(&mut self, delay: usize, l: &mut [f32], r: &mut [f32]) {
        let delay = delay.min(self.capacity());
        if delay != self.delay {
            // A changed delay would read from a position the line was never
            // written at. Starting clean costs a moment of silence on that
            // branch; not doing it costs a burst of stale audio.
            self.clear();
            self.delay = delay;
        }
        if delay == 0 {
            return;
        }
        let n = self.l.len();
        let mut done = 0;
        while done < l.len() {
            // As many at once as are all in the line already, and in one piece
            // both where they are read and where the next are written.
            let read = match self.write >= delay {
                true => self.write - delay,
                false => self.write + n - delay,
            };
            let some = (l.len() - done)
                .min(delay)
                .min(n - self.write.max(read))
                .min(AT_ONCE);
            for (line, x) in [(&mut self.l, &mut *l), (&mut self.r, &mut *r)] {
                let x = &mut x[done..done + some];
                let mut late = [0.0; AT_ONCE];
                late[..some].copy_from_slice(&line[read..read + some]);
                line[self.write..self.write + some].copy_from_slice(x);
                x.copy_from_slice(&late[..some]);
            }
            done += some;
            self.write += some;
            if self.write == n {
                self.write = 0;
            }
        }
    }
}

/// A recording pass in progress.
///
/// The engine holds only the take's *identity and shape* — the samples are
/// already gone, streamed to the capture worker as they arrived. A take buffer
/// grown on the audio thread would, at worst, double a minutes-long allocation
/// inside the callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenTake {
    pub id: TakeId,
    /// Timeline position of the take's first captured frame.
    pub start: u64,
    /// Frames the capture ring accepted.
    pub frames: u64,
    /// Frames it refused. Nonzero means the recording has a hole in it — bad,
    /// but bounded and recoverable, which is the trade the ring exists to make
    /// against an xrun.
    pub dropped: u64,
    /// How many channels are interleaved in the stream, so the session can
    /// split the finished buffer back into a [`Source`](crate::Source). Zero on
    /// a MIDI pass, which has no samples at all.
    pub channels: u32,
    /// This pass recorded notes, not audio.
    ///
    /// Carried on the take rather than re-read from the plan when it closes,
    /// because closing is exactly the moment the plan may no longer say what it
    /// said when the pass opened — disarming a node is the ordinary way a take
    /// ends, and a take that changed kind on its way out would be filed as the
    /// wrong thing or, worse, wait forever for audio nobody is recording.
    pub midi: bool,
    /// What it records is still on its way when the song stops, so it ends
    /// when the last of that has come and not on the stop itself.
    pub late: bool,
}

/// The running state of one node.
pub struct NodeCell {
    pub id: NodeId,
    /// Stereo bus. Pre-sized to [`Config::max_block`]; never resized.
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    /// What its pre-fader sends send, while it has any.
    pub pre_l: Vec<f32>,
    pub pre_r: Vec<f32>,
    /// Post-fader gain ramp.
    pub gain: Smoother,
    /// The same for what its instrument puts out elsewhere.
    pub open: Smoother,
    /// The same for how wide its stereo is.
    pub width: Smoother,
    /// The shelves after the chain, and the gain and the [`corner`] of each.
    pub shelves: Shelves,
    pub shelf_gains: [Smoother; 2],
    pub shelf_corners: [Smoother; 2],
    /// PDC alignment. A cell that carries keeps whatever is in the line, which
    /// is the difference between a seamless edit and a gap on every latent
    /// branch in the session.
    pub align: DelayLine,
    pub lines: Lines,
    /// Post-fader mono, kept **across** the block-start bus clear so a
    /// sidechain can key off this node whatever the render order — at most one
    /// block stale when the source renders after the sink, which is inaudible
    /// for a detector signal.
    pub tap: Vec<f32>,
    /// The same before the fader, for whoever listens to this node rather than
    /// being worked by how loud it is: see `Plugin::hears_notes`. Only kept
    /// while somebody does.
    pub said: Vec<f32>,
    /// Post-fader level, for metering — see [`crate::level`].
    pub level: crate::level::Level,
    /// How far into the running program's event list this node has played.
    ///
    /// Note what this *cannot* be: carried across a swap unchanged. It indexes
    /// a list that belongs to the old program, and the new program's list may
    /// be longer, shorter or differently spaced. [`reconcile`](crate::reconcile)
    /// re-seeks it, exactly as a transport locate does.
    pub cursor: usize,
    /// This node's input level — a pre-fader input meter, live whenever the
    /// node is armed so levels can be set with the transport stopped. Its
    /// `channels` is how many inputs it captures, and 0 while it captures none.
    pub input_level: crate::level::Level,
    /// The recording pass currently being written.
    ///
    /// Carried across a swap like everything else in a cell, which is what lets
    /// the session recompile the graph mid-take without splitting the take.
    /// The engine checks the running id against the one the plan expects and
    /// restarts only if they differ, so an unrelated edit is invisible to a
    /// recording and a *deliberate* change of take is not.
    pub take: Option<OpenTake>,
    /// The last take this node ended. The next is whichever comes after it in
    /// the plan's list, or the first there is if it is not in it: the list is a
    /// new one every time recording is switched on, so how many takes there
    /// have been says nothing about where in it to go on. Carried, so a loop
    /// wrap advances to the next id rather than reusing the last.
    pub last_take: Option<TakeId>,
    /// Up to when this node has written down what was played, if it is or has
    /// just been: a take that begins there follows another without a gap.
    pub played_to: Option<i64>,
    /// Notes the timeline has started on this node and not ended, a bit a
    /// pitch, and those it owes an end to because it was somewhere else by
    /// then. Looked at while a loop holds notes of its own on the same
    /// instrument, when silencing everything would silence those, and when a
    /// new program no longer has a note that is sounding.
    pub sounding: Keys,
    pub owed: Keys,
    /// Whether the instrument is to be told where the controllers are before the
    /// next event: the song has jumped, or has just started, or it is new.
    pub(crate) told: bool,
    /// The sound the timeline last asked for on each channel: asked for again,
    /// a plugin may load it again.
    pub(crate) programs: [Option<u8>; CHANNELS as usize],
    /// What the MIDI input put down on this node while it was armed, whose
    /// ends still come here once it is not.
    pub(crate) down: crate::down::Down,
    /// Which effects for notes stood before the instrument in the last block:
    /// a number that is another one if they are others, 0 for none.
    pub(crate) shaped_by: u64,
    /// Which keys of the instrument those that are down play, in another tuning
    /// than the ordinary.
    pub(crate) tuner: Box<Tuner>,
    /// How long it takes to work out, in nanoseconds: what it mostly does, while somebody
    /// [helps](crate::crew) with that.
    pub(crate) cost: u32,
}

impl NodeCell {
    /// Build a cell for a node the program is adding. Off-thread only: this
    /// allocates, which is exactly why the compiler does it and the engine
    /// doesn't.
    ///
    /// `delay_capacity` comes from the node's plan
    /// ([`NodePlan::delay_capacity`](crate::NodePlan::delay_capacity)).
    pub fn new(id: NodeId, cfg: &Config, delay_capacity: usize) -> Self {
        Self {
            id,
            l: vec![0.0; cfg.max_block],
            r: vec![0.0; cfg.max_block],
            pre_l: vec![0.0; cfg.max_block],
            pre_r: vec![0.0; cfg.max_block],
            // From silence: a track that appears mid-playback fades in.
            gain: Smoother::new(0.0, GAIN_SMOOTH),
            open: Smoother::new(1.0, GAIN_SMOOTH),
            width: Smoother::new(1.0, GAIN_SMOOTH),
            shelves: Shelves::default(),
            shelf_gains: [Smoother::new(1.0, GAIN_SMOOTH); 2],
            shelf_corners: [Smoother::new(0.0, GAIN_SMOOTH); 2],
            align: DelayLine::new(delay_capacity),
            lines: Lines {
                out: Line::new(delay_capacity, cfg.max_block),
                pre: Line::new(delay_capacity, cfg.max_block),
                said: Line::new(delay_capacity, cfg.max_block),
                hold: DelayLine::new(delay_capacity),
            },
            tap: vec![0.0; cfg.max_block],
            said: vec![0.0; cfg.max_block],
            level: crate::level::Level {
                channels: 2,
                ..Default::default()
            },
            cursor: 0,
            input_level: crate::level::Level::default(),
            take: None,
            last_take: None,
            played_to: None,
            sounding: Keys::default(),
            owed: Keys::default(),
            told: true,
            programs: Default::default(),
            down: crate::down::Down::default(),
            shaped_by: 0,
            tuner: Box::new(Tuner::new()),
            cost: 0,
        }
    }

    /// Take note of `ev`, on its way to the instrument, if it asks for a sound.
    pub(crate) fn said_program(&mut self, ev: &NoteEvent) {
        if let NoteEvent::ProgramChange { program, channel, .. } = *ev {
            if let Some(said) = self.programs.get_mut(usize::from(channel)) {
                *said = Some(program);
            }
        }
    }
}

/// The running state of one processor: the instance itself.
pub struct ProcCell {
    pub id: ProcId,
    pub plugin: Box<dyn Plugin>,
    /// Whether it wants telling where the song is: [`Plugin::follows_song`],
    /// asked once here.
    pub follows: bool,
    /// Whether it changes the notes and not the sound:
    /// [`Plugin::shapes_notes`], asked once here.
    pub shapes: bool,
    /// Whether it says what it is played to something outside: [`Plugin::sends`],
    /// asked once here.
    pub sends: bool,
    /// It has been run in this block, and nobody has asked it yet what it moved by itself.
    pub(crate) ran: bool,
    /// Nothing has been sent from it yet.
    pub fresh: bool,
    /// The notes of its side-chain's source on their way to it, if it
    /// [asked](Plugin::hears_notes) for them.
    pub overheard: Option<Overheard>,
}

impl ProcCell {
    /// Take ownership of an instance the session has already `prepare`d.
    pub fn new(id: ProcId, plugin: Box<dyn Plugin>) -> Self {
        let follows = plugin.follows_song();
        let shapes = plugin.shapes_notes();
        let sends = plugin.sends();
        let overheard = plugin.hears_notes().then(Overheard::new);
        Self {
            id,
            plugin,
            follows,
            shapes,
            sends,
            ran: false,
            fresh: true,
            overheard,
        }
    }

    /// End every note, those on their way to it too.
    pub fn silence(&mut self) {
        self.plugin.all_notes_off();
        if let Some(ears) = &mut self.overheard {
            ears.forget();
        }
    }
}

/// The cell arrays for one program: parallel to its `nodes` and `procs`, and
/// therefore **sorted by id** like they are.
///
/// `None` means *carry*: "the engine is already running a cell with this id;
/// move it here." `Some` means *replace*: "use this fresh one, and retire
/// whatever was running." Since the compiler decides, a sample-rate change —
/// where every id survives but every instance must be rebuilt — is expressible
/// without a special case: emit `Some` for everything.
pub struct Cells {
    pub nodes: Vec<Option<NodeCell>>,
    pub procs: Vec<Option<ProcCell>>,
    /// The same for its `forks`.
    pub forks: Vec<Option<ForkCell>>,
}

impl Cells {
    /// All holes: every node and processor is expected to be already running.
    /// The starting point for a recompile that changed no identities.
    pub fn carry_all(nodes: usize, procs: usize) -> Self {
        Self {
            nodes: (0..nodes).map(|_| None).collect(),
            procs: (0..procs).map(|_| None).collect(),
            forks: Vec::new(),
        }
    }

    pub fn empty() -> Self {
        Self {
            nodes: Vec::new(),
            procs: Vec::new(),
            forks: Vec::new(),
        }
    }

    /// Build the destination array for `program` — the compiler's side of a
    /// swap.
    ///
    /// Use this rather than assembling the vectors by hand. They must be
    /// exactly parallel to the program's **id-sorted** `nodes` and `procs`,
    /// and getting that wrong doesn't fail loudly: the merge simply matches
    /// the wrong things, and a plugin inherits another plugin's voices. Here
    /// the ordering comes from the program itself and cannot disagree.
    ///
    /// * `carry_node` — is the engine already running this node? `true` leaves
    ///   a hole to carry into. Note the caller must answer `false` if the
    ///   node's `delay_capacity` has grown beyond what the running cell was
    ///   built with, since the engine cannot resize a buffer.
    /// * `proc_instance` — return `None` to carry the running instance, or
    ///   `Some(plugin)` to install this one and retire whatever it replaces.
    ///   The instance must already be [`Plugin::prepare`]d; this is the
    ///   session's plugin park handing over a lease.
    pub fn for_program(
        program: &crate::program::Program,
        cfg: &Config,
        carry_node: impl Fn(crate::id::NodeId) -> bool,
        mut proc_instance: impl FnMut(crate::id::ProcId) -> Option<Box<dyn Plugin>>,
    ) -> Self {
        Self {
            nodes: program
                .nodes()
                .iter()
                .map(|n| {
                    (!carry_node(n.id)).then(|| {
                        let mut cell = NodeCell::new(n.id, cfg, n.delay_capacity as usize);
                        // As wide as it is from the start: there is nothing
                        // yet to glide from.
                        cell.width.snap(n.width);
                        for (gain, to) in cell.shelf_gains.iter_mut().zip(n.shelves) {
                            gain.snap(to);
                        }
                        for (at, hz) in cell.shelf_corners.iter_mut().zip(n.shelves_hz) {
                            at.snap(corner(hz, cfg.sample_rate));
                        }
                        if n.through {
                            cell.gain.snap(1.0);
                        }
                        cell
                    })
                })
                .collect(),
            procs: program
                .procs()
                .iter()
                .map(|p| proc_instance(p.id).map(|plugin| ProcCell::new(p.id, plugin)))
                .collect(),
            forks: (program.forks().iter())
                .map(|f| Some(ForkCell::new(f, cfg)))
                .collect(),
        }
    }

    /// Leave a hole for every fork that `running` says the engine has already,
    /// with lines long enough: what its parts have in them is then not lost. All
    /// of them are new otherwise, which always works.
    pub fn carrying_forks(mut self, running: impl Fn(ProcId) -> bool) -> Self {
        for fork in &mut self.forks {
            if fork.as_ref().is_some_and(|f| running(f.id)) {
                *fork = None;
            }
        }
        self
    }
}

/// What one thread works on a node with. Each that helps the audio thread has one.
pub struct Bench {
    /// Where an instrument renders before being summed into its node's bus.
    /// Instruments *overwrite* their output buffer, so rendering straight into
    /// the node bus would wipe anything routed into that node.
    pub src_l: Vec<f32>,
    pub src_r: Vec<f32>,
    /// What an instrument puts out elsewhere.
    pub outs: Vec<[Vec<f32>; 2]>,
    /// A sidechain source's tap, copied out of the source node so the source
    /// and the processor keyed off it aren't borrowed at once.
    pub detector: Vec<f32>,
    /// Events for the processor about to run, rebased to block-relative
    /// frames. Capacity is [`Config::max_events`] and is never exceeded.
    pub events: Vec<NoteEvent>,
    /// What an effect for notes makes of `events`, which then takes its place.
    /// As long.
    pub shaped: Vec<NoteEvent>,
    /// A node's automated fader, mute, pan (left and right), width and one send, a
    /// value a sample, for the block being rendered — see
    /// [`fill`](crate::program::fill).
    pub auto_gain: Vec<f32>,
    pub auto_mute: Vec<f32>,
    pub auto_pl: Vec<f32>,
    pub auto_pr: Vec<f32>,
    pub auto_width: Vec<f32>,
    /// And its two shelves.
    pub auto_low: Vec<f32>,
    pub auto_high: Vec<f32>,
    pub auto_low_at: Vec<f32>,
    pub auto_high_at: Vec<f32>,
    pub auto_send: Vec<f32>,
    /// What it has worked out of where the song is.
    pub(crate) song: crate::song::Song,
}

impl Bench {
    /// With room for `outs` of an instrument that puts sounds out elsewhere.
    pub(crate) fn new(cfg: &Config, outs: usize) -> Self {
        Self {
            src_l: vec![0.0; cfg.max_block],
            src_r: vec![0.0; cfg.max_block],
            outs: (0..outs).map(|_| [0, 1].map(|_| vec![0.0; cfg.max_block])).collect(),
            detector: vec![0.0; cfg.max_block],
            events: Vec::with_capacity(cfg.max_events),
            shaped: Vec::with_capacity(cfg.max_events),
            auto_gain: vec![0.0; cfg.max_block],
            auto_mute: vec![0.0; cfg.max_block],
            auto_pl: vec![0.0; cfg.max_block],
            auto_pr: vec![0.0; cfg.max_block],
            auto_width: vec![0.0; cfg.max_block],
            auto_low: vec![0.0; cfg.max_block],
            auto_high: vec![0.0; cfg.max_block],
            auto_low_at: vec![0.0; cfg.max_block],
            auto_high_at: vec![0.0; cfg.max_block],
            auto_send: vec![0.0; cfg.max_block],
            song: crate::song::Song::new(),
        }
    }
}

/// Scratch the executor reuses every block. Split out from the cells because
/// it belongs to no node in particular and never needs to be carried — it is
/// dead between blocks by construction.
pub struct Scratch {
    /// A node's post-fader output, held while its own borrow is released so it
    /// can be summed into the destination node.
    pub send_l: Vec<f32>,
    pub send_r: Vec<f32>,
    /// This block's live MIDI, decoded once and handed to every armed node.
    ///
    /// Filled before the node loop rather than inside it, because a hardware
    /// port is one queue and popping it per node would give the first armed
    /// track every note and the second none. Capacity is
    /// [`Config::max_events`]; a burst past that waits for the next block,
    /// which is the same bound the timeline's events have and for the same
    /// reason — growing a `Vec` on the audio thread is an allocation behind a
    /// deadline.
    pub live: Vec<NoteEvent>,
    /// Where each of those is written down, in samples from the beginning of
    /// the block: see [`crate::arrivals`].
    pub places: Vec<i64>,
    /// The note-on and note-off an [`Audition`](crate::Audition) change owes
    /// this block, each addressed to the node that must hear it.
    ///
    /// At most two — the off that ends the note that was sounding, and the on
    /// that starts the note that should be — and they can be for *different*
    /// nodes, which is what makes dragging a preview from one track's roll to
    /// another's leave nothing ringing behind it.
    pub audition: Vec<(NodeId, NoteEvent)>,
    /// The master sum.
    pub master_l: Vec<f32>,
    pub master_r: Vec<f32>,
    /// The AFL/PFL listen bus — one stereo pair for the whole desk. Channels
    /// sum into it at the tap rather than keeping per-track snapshots to sum
    /// afterwards, because a listen bus is a sum and a sum doesn't need its
    /// addends kept.
    pub listen_l: Vec<f32>,
    pub listen_r: Vec<f32>,
    /// What is routed beside the mix: see [`crate::program::Route::Reference`].
    pub reference_l: Vec<f32>,
    pub reference_r: Vec<f32>,
    /// What goes to each pair of outputs after the first, one side and then the other.
    pub pairs: Vec<[Vec<f32>; 2]>,
    /// This block's device input, interleaved exactly as the host handed it
    /// over. Written by [`Engine::write_input`](crate::Engine::write_input);
    /// `in_frames` is how much of it is real, and `in_from` how much of that
    /// has been used, by the part of the block before a loop came round.
    pub input: Vec<f32>,
    pub in_frames: usize,
    pub in_from: usize,
    pub in_channels: usize,
    /// One node's selected input channels, gathered interleaved for a single
    /// [`push_block`](applause_rt::CaptureSink::push_block).
    pub capture: Vec<f32>,
}

impl Scratch {
    pub fn new(cfg: &Config) -> Self {
        Self {
            send_l: vec![0.0; cfg.max_block],
            send_r: vec![0.0; cfg.max_block],
            live: Vec::with_capacity(cfg.max_events),
            places: Vec::with_capacity(cfg.max_events),
            audition: Vec::with_capacity(4 * (1 + crate::live::With::MOST)),
            master_l: vec![0.0; cfg.max_block],
            master_r: vec![0.0; cfg.max_block],
            listen_l: vec![0.0; cfg.max_block],
            listen_r: vec![0.0; cfg.max_block],
            reference_l: vec![0.0; cfg.max_block],
            reference_r: vec![0.0; cfg.max_block],
            pairs: (0..crate::LAST_PAIR)
                .map(|_| [vec![0.0; cfg.max_block], vec![0.0; cfg.max_block]])
                .collect(),
            input: vec![0.0; cfg.max_block * cfg.max_in_channels.max(1)],
            in_frames: 0,
            in_from: 0,
            in_channels: 0,
            // Two wide at the least: a print is a stereo pair, whatever the
            // device has.
            capture: vec![0.0; cfg.max_block * cfg.max_in_channels.max(2)],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smoother_approaches_its_target_without_overshooting() {
        let mut s = Smoother::new(0.0, GAIN_SMOOTH);
        let mut last = 0.0;
        for _ in 0..2000 {
            let v = s.next(1.0);
            assert!(v >= last, "a one-pole ramp is monotonic toward its target");
            assert!(v <= 1.0, "and never overshoots");
            last = v;
        }
        assert!((last - 1.0).abs() < 1e-3, "and gets there: {last}");
    }

    #[test]
    fn a_smoother_at_rest_is_one_that_would_not_move() {
        let mut s = Smoother::new(0.0, GAIN_SMOOTH);
        assert_eq!(s.at_rest(0.7), None);
        let gone = (0..10_000).find(|_| {
            s.next(0.7);
            s.at_rest(0.7).is_some()
        });
        assert!(gone.is_some(), "it never comes to rest");
        let at = s.value();
        assert!((at - 0.7).abs() < 1e-5, "{at}");
        assert_eq!((0..1_000).map(|_| s.next(0.7)).find(|v| *v != at), None);
        assert_eq!(s.at_rest(0.2), None);
    }

    #[test]
    fn a_delay_line_gives_back_what_went_in_that_many_samples_ago() {
        for capacity in [1, 5, 64, 700] {
            for delay in [1, 2, capacity / 2, capacity - 1, capacity, capacity + 9] {
                let mut line = DelayLine::new(capacity);
                let held = delay.min(capacity);
                let sound = |k: usize| if k < held { 0.0 } else { (k - held + 1) as f32 };
                let mut at = 0;
                for n in [1, 256, 63, 64, 65, 512, 3, 0, 700] {
                    let mut l: Vec<f32> = (at..at + n).map(|k| (k + 1) as f32).collect();
                    let mut r: Vec<f32> = l.iter().map(|x| -x).collect();
                    line.process(delay, &mut l, &mut r);
                    for (j, (l, r)) in l.iter().zip(&r).enumerate() {
                        let k = at + j;
                        let want = sound(k);
                        assert_eq!((*l, *r), (want, -want), "{delay} of {capacity} at {k}");
                    }
                    at += n;
                }
            }
        }
    }

    #[test]
    fn a_fresh_node_starts_silent_so_it_fades_in_rather_than_popping() {
        let c = NodeCell::new(NodeId(1), &Config::default(), 0);
        assert_eq!(c.gain.value(), 0.0);
    }
}
