//! The **`Program`** — everything about how a block renders, decided off the
//! audio thread and then frozen.
//!
//! Flattening a clip's notes, sorting the render order, sizing the buses: the
//! work happens once, in the compiler, and the result is immutable. The audio
//! thread reads it and never writes it, so there is nothing to recompute and
//! nothing to grow.
//!
//! # Two shapes, on purpose
//!
//! A caller describes a graph in the vocabulary it actually has — ids —
//! through [`NodeSpec`]. [`ProgramBuilder::build`] turns that into [`NodePlan`],
//! where every cross-reference has been **resolved to an index**. So a dangling
//! reference is a build error with a message, off-thread, instead of a lookup
//! that can fail on the audio thread, where there is nothing useful to do
//! about it.
//!
//! Two orders coexist and are deliberately not the same:
//!
//! * **Storage order** — `nodes` and `procs` are sorted by id. This is what
//!   makes [`reconcile`](crate::reconcile) a merge join.
//! * **Execution order** — [`Program::order`] is a topological permutation of
//!   the node indices, so a source always renders before whatever it feeds.

use std::ops::Range;
use std::sync::Arc;

use applause_dsp::parts::care::Care;
use applause_dsp::parts::read::SPAN;
use applause_dsp::{db_to_lin, PanLaw};
use applause_plugin::{Keys, NoteEvent, OUTS};
use applause_stretch::Warp;

use crate::tuner::Tuned;
use crate::fork::{self, ForkPlan, PartOf, Step};
use crate::id::{NodeId, ProcId, TakeId};
use crate::looper::LoopPlan;
use crate::song::{SongMap, SongPlan};
use crate::source::{Source, Varispeed};
use crate::timeline::{held_before, Layout, Ride, Score, Turned};

/// What solo does.
///
/// The distinction is between an operation on the **mix** and one on the
/// **monitor path**, and only the first belongs in a bounce.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SoloMode {
    /// Solo in place: everything not soloed (or solo-isolated) is silenced in
    /// the mix itself. The only mode that changes what a bounce contains.
    #[default]
    Sip,
    /// After-fader listen: the mix is untouched; the *monitor* output is
    /// replaced by the soloed channels, tapped after their faders.
    Afl,
    /// Pre-fader listen: the same, tapped before the faders, so a channel's
    /// level in the listen bus is independent of where its fader sits.
    Pfl,
}

/// The master strip's plan — small enough to live inline in the program.
///
/// The pan law lives here rather than per node because it is a property of the
/// desk, not of a channel. So is the solo mode.
#[derive(Clone, Copy, Debug)]
pub struct MasterPlan {
    pub gain_db: f32,
    /// Left/right **balance** of the finished mix, −1…+1.
    ///
    /// Deliberately not subject to [`pan_law`](Self::pan_law): a law positions a
    /// *source* in a field and pays for it with a centre dip, which is right for
    /// a channel and wrong for the desk — an equal-power master would quietly
    /// drop the whole mix 3 dB at centre. So this is always the balance law:
    /// unity at centre, the far side fading out.
    pub pan: f32,
    pub mute: bool,
    pub pan_law: PanLaw,
    pub solo_mode: SoloMode,
}

impl Default for MasterPlan {
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
            pan_law: PanLaw::default(),
            solo_mode: SoloMode::default(),
        }
    }
}

/// The control-room section: what the operator hears.
///
/// **Live only.** A bounce renders the mix, not what the operator happens to be
/// listening through, so an offline render ignores all of it — the rule the
/// listen bus follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Monitor {
    /// Fold the output to mono, for checking a mix.
    pub mono: bool,
    /// Drop the output by [`DIM_DB`].
    pub dim: bool,
    /// Silence the output.
    pub cut: bool,
    /// Hear what is routed to [`Route::Reference`] in place of the mix.
    pub reference: bool,
    /// The metronome is heard only in the headphones, where there are any.
    pub click_in_phones: bool,
}

/// How far [`Monitor::dim`] drops the output.
pub const DIM_DB: f32 = -20.0;

/// One stretch of the metronome's grid: from `start`, a click every `period`
/// samples beginning `phase` samples in, accented on each bar.
///
/// The compiler turns the tempo map into these, so the engine still never sees
/// a beat: the grid is arithmetic over samples, and a stretch runs until the
/// next one starts — the last one forever, so the click keeps going past the
/// end of the arrangement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClickSpan {
    /// Where this stretch takes over from the one before.
    pub start: u64,
    /// How far after `start` the first click is. Zero unless the stretch
    /// starts part-way through a beat, as a tempo change can.
    pub phase: f64,
    pub period: f64,
    /// Which beat of its bar the first click is, from 0 — non-zero when the
    /// stretch starts part-way through a bar.
    pub beat: u32,
    /// Beats to the bar: the click on beat 0 of each is accented.
    pub accent_every: u32,
}

impl ClickSpan {
    /// A stretch that starts on the first beat of a bar.
    pub fn new(start: u64, period: f64, accent_every: u32) -> Self {
        Self {
            start,
            phase: 0.0,
            period,
            beat: 0,
            accent_every,
        }
    }
}

/// An aux send as the caller states it.
#[derive(Clone, Copy, Debug)]
pub struct SendSpec {
    pub dest: NodeId,
    pub level_db: f32,
    /// Tap the signal *before* the fader, so the send level is independent of
    /// the channel fader (the cue-mix case). Post-fader sends follow the
    /// fader, which is what an effects send usually wants.
    pub pre: bool,
}

/// An aux send, resolved: destination by index, level already in linear gain.
#[derive(Clone, Copy, Debug)]
pub struct Send {
    pub dest: u32,
    pub gain: f32,
    pub pre: bool,
    /// How many samples it waits, to be there together with the rest of what its
    /// destination gets.
    pub wait: u32,
}

/// What an automation lane drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoTargetSpec {
    /// The node's fader, in dB. Replaces [`NodeSpec::gain_db`] while the lane
    /// has a value; the VCA chain still applies on top.
    Gain,
    /// The node's pan, −1…+1.
    Pan,
    /// How wide the node's stereo is: [`NodeSpec::width`].
    Width,
    /// One of the shelves after the node's chain, in dB.
    LowShelf,
    HighShelf,
    /// Where one of them is, in hertz.
    LowShelfHz,
    HighShelfHz,
    /// The node's mute: on from a half up. It closes the fader and the
    /// pre-fader sends, as the mute button does, and comes on top of
    /// [`NodeSpec::mute`] — a compiler that means the lane to *be* the button
    /// leaves that off.
    Mute,
    /// The level, in dB, of the node's send to `dest`.
    Send { dest: NodeId },
    /// A parameter on one of the node's processors, by id.
    Param { proc: ProcId, param: u32 },
    /// Whether one of the node's processors is bypassed: from a half up it
    /// is. While the lane has points [`ProcSpec::bypass`] is not asked, and
    /// the processor's latency is always allowed for, in or out.
    Bypass { proc: ProcId },
}

/// Resolved: the processor and the send named by index rather than id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoTarget {
    Gain,
    Pan,
    Width,
    LowShelf,
    HighShelf,
    LowShelfHz,
    HighShelfHz,
    Mute,
    /// An index into [`NodePlan::sends`].
    Send(u32),
    Param {
        proc: u32,
        param: u32,
    },
    /// An index into [`Program::procs`].
    Bypass(u32),
}

/// One corner of a lane: the value **at** this sample. Between two corners the
/// value runs along the straight line joining them; before the first it is the
/// first, and after the last, the last. A step is two corners on one sample.
///
/// Curves are cut into straight pieces by the compiler, so the engine has no
/// notion of a segment's shape, which is one less thing to get subtly
/// different between the realtime and offline paths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoPoint {
    pub at: u64,
    pub value: f64,
}

/// An automation lane as stated.
#[derive(Clone, Debug)]
pub struct LaneSpec {
    pub target: AutoTargetSpec,
    pub ride: Ride,
}

/// An automation lane, resolved.
#[derive(Clone, Debug)]
pub struct Lane {
    pub target: AutoTarget,
    pub points: Arc<[AutoPoint]>,
}

/// The value at `sample`: on the line between the corners either side of it.
///
/// Stateless, unlike the event cursor — which is why automation needs nothing
/// from [`reconcile`](crate::reconcile) and a locate costs it nothing.
#[inline]
pub fn value_at(points: &[AutoPoint], sample: u64) -> Option<f64> {
    let after = points.partition_point(|p| p.at <= sample);
    if after == 0 {
        return points.first().map(|p| p.value);
    }
    let a = points[after - 1];
    let Some(b) = points.get(after) else {
        return Some(a.value);
    };
    // `b.at > sample >= a.at`, so the span is never nothing.
    let u = (sample - a.at) as f64 / (b.at - a.at) as f64;
    Some(a.value + (b.value - a.value) * u)
}

/// How far apart, in samples, a lane is read for a fader, a pan, a mute or a
/// send. The readings are on a grid **fixed to the timeline** and joined by
/// straight lines, so what a sample is multiplied by depends on where it is in
/// the song and on nothing else: not on how the audio was cut into blocks, and
/// not on whether a device or a bounce asked for it. A step in the lane comes
/// out as a ramp one cell long, which is short enough to be a step and long
/// enough not to click.
pub const GRID: u64 = 64;

/// How far apart, in samples, the engine stops to move a plugin's parameter
/// while a lane on it is moving — see [`Program::control`].
pub const CONTROL: u64 = 64;

/// One sample of a lane as [`fill`] reads it.
#[inline]
pub fn read(points: &[AutoPoint], sample: u64, map: &impl Fn(f64) -> f32) -> f32 {
    let cell = sample - sample % GRID;
    let a = map(value_at(points, cell).unwrap_or(0.0));
    let b = map(value_at(points, cell + GRID).unwrap_or(0.0));
    a + (b - a) * ((sample - cell) as f32 / GRID as f32)
}

/// The one value a lane has for the whole of a block of `n` samples at
/// `playhead`, put through `map` — if it has one: the transport is stopped,
/// or the lane holds still there, which is most blocks of most lanes. Then
/// there is no row to [`fill`], and a fader on a lane costs what a fader
/// costs.
pub fn still(
    points: &[AutoPoint],
    playhead: u64,
    playing: bool,
    n: usize,
    map: impl Fn(f64) -> f32,
) -> Option<f32> {
    if !playing {
        return Some(read(points, playhead, &map));
    }
    let end = playhead + n.checked_sub(1)? as u64;
    standing(points, playhead - playhead % GRID, end - end % GRID + GRID).map(map)
}

/// [`still`] for a lane heard as two things at once — a pan, as each side's
/// share.
pub fn still_pair(
    points: &[AutoPoint],
    playhead: u64,
    playing: bool,
    n: usize,
    map: impl Fn(f64) -> (f32, f32),
) -> Option<(f32, f32)> {
    if !playing {
        return Some((
            read(points, playhead, &|v| map(v).0),
            read(points, playhead, &|v| map(v).1),
        ));
    }
    let end = playhead + n.checked_sub(1)? as u64;
    standing(points, playhead - playhead % GRID, end - end % GRID + GRID).map(map)
}

/// One value across a row. (A plain loop, as the ones below are: this is run
/// unoptimised too, where `fill` and an iterator are a call a sample.)
pub fn spread(row: &mut [f32], value: f32) {
    let mut k = 0;
    while k < row.len() {
        row[k] = value;
        k += 1;
    }
}

/// A lane across a block, a value a sample, each put through `map` (decibels
/// to gain, a pan to one side's share): `out[j]` is the lane at
/// `playhead + j`, or at `playhead` throughout while the transport is stopped.
///
/// `map` is asked on the [`GRID`] only, and once for the end of one cell and the
/// start of the next, so its cost is a sixty-fourth of a call a sample. Ask [`still`] first: where it has an answer there is no
/// need of a row at all.
pub fn fill(
    points: &[AutoPoint],
    playhead: u64,
    playing: bool,
    out: &mut [f32],
    map: impl Fn(f64) -> f32,
) {
    if !playing {
        spread(out, read(points, playhead, &map));
        return;
    }
    let at = |s: u64| map(value_at(points, s).unwrap_or(0.0));
    let mut a = at(playhead - playhead % GRID);
    let mut j = 0;
    while j < out.len() {
        let s = playhead + j as u64;
        let cell = s - s % GRID;
        let b = at(cell + GRID);
        let run = ((cell + GRID - s) as usize).min(out.len() - j);
        ramp(&mut out[j..j + run], a, b, (s - cell) as f32);
        a = b;
        j += run;
    }
}

/// [`fill`] for a lane that is heard as two things at once, with the lane
/// looked up and `map` asked once for both. Sample for sample what two calls
/// to [`fill`] would write.
pub fn fill_pair(
    points: &[AutoPoint],
    playhead: u64,
    playing: bool,
    left: &mut [f32],
    right: &mut [f32],
    map: impl Fn(f64) -> (f32, f32),
) {
    let n = left.len().min(right.len());
    if let (false, Some((l, r))) = (playing, still_pair(points, playhead, playing, n, &map)) {
        spread(&mut left[..n], l);
        spread(&mut right[..n], r);
        return;
    }
    let at = |s: u64| map(value_at(points, s).unwrap_or(0.0));
    let mut a = at(playhead - playhead % GRID);
    let mut j = 0;
    while j < n {
        let s = playhead + j as u64;
        let cell = s - s % GRID;
        let b = at(cell + GRID);
        let run = ((cell + GRID - s) as usize).min(n - j);
        let from = (s - cell) as f32;
        ramp(&mut left[j..j + run], a.0, b.0, from);
        ramp(&mut right[j..j + run], a.1, b.1, from);
        a = b;
        j += run;
    }
}

/// Part of one cell of the grid: from `a` at the cell's first sample toward
/// `b` at the next cell's, starting `from` samples in.
///
/// Each sample from its own position, not by adding a step to the one before:
/// a block that starts mid-cell must say what a block that started at the
/// cell's first sample said. A sixty-fourth is a power of two, so the step is
/// exact.
fn ramp(cells: &mut [f32], a: f32, b: f32, from: f32) {
    if a == b {
        spread(cells, a);
        return;
    }
    let step = (b - a) * (1.0 / GRID as f32);
    let mut k = 0;
    while k < cells.len() {
        cells[k] = a + step * (from + k as f32);
        k += 1;
    }
}

/// The one value a lane has everywhere in `from..=to`, if it holds still
/// there: no corner inside that differs, and no sloping line across any of
/// it. Before its first corner and after its last a lane holds still.
fn standing(points: &[AutoPoint], from: u64, to: u64) -> Option<f64> {
    let after = points.partition_point(|p| p.at <= from);
    // The corner the stretch starts at or after, if there is one, and what
    // the lane reads at `from`.
    let mut behind = after.checked_sub(1).map(|i| points[i]);
    let value = behind.or(points.first().copied())?.value;
    for p in &points[after..] {
        if p.at > to {
            // The line into the first corner beyond: it slopes across the
            // end of the stretch unless it starts on its last sample, or
            // nowhere (before the first corner there is no line).
            let slopes = p.value != value && behind.is_some_and(|b| b.at < to);
            return (!slopes).then_some(value);
        }
        if p.value != value {
            return None;
        }
        behind = Some(*p);
    }
    Some(value)
}

/// A note event at an absolute position on the timeline, in samples.
///
/// The engine's event lists are pre-flattened to sample positions by the
/// compiler — the beats→samples crossing happens exactly once, off-thread, and
/// the engine never sees a beat, so a tempo bug is fixable in one place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    /// Absolute timeline position, in samples.
    pub at: u64,
    pub ev: NoteEvent,
}

/// An audio clip on a node's timeline, as the caller states it.
///
/// Clips **stack**: given in bottom-to-top order, the last one covering a
/// sample wins. That is what makes a comp lane work — clips keep their full
/// extent and you reorder rather than trim.
#[derive(Clone, Debug)]
pub struct ClipSpec {
    pub source: Arc<Source>,
    /// Timeline position of the clip's first sample.
    pub start: u64,
    /// How long the clip occupies the timeline.
    pub len: u64,
    /// Where in the source the clip starts reading. Below zero, it is silent
    /// for that long before the source begins.
    pub offset: i64,
    pub gain_db: f32,
    /// Equal-power fade lengths in samples. Anchored to the *clip*, not to the
    /// stretch of it that happens to be visible, so a clip partly covered by
    /// another still fades where the user put the fade.
    pub fade_in: u64,
    pub fade_out: u64,
    /// Varispeed read rate: the source advances this many samples per output
    /// sample. `1.0` reads 1:1 and takes a fast path.
    ///
    /// This is also the WSOLA handoff. A pitch-preserving warp is *rendered*,
    /// off-thread, into a new [`Source`]; the clip then plays that source at
    /// rate 1.0. The render lands by being *in the next program*, so there is
    /// nothing to drain on the audio thread, nothing to cap, and no generation
    /// to check — a program that arrives late is simply superseded by the next
    /// one.
    pub rate: f64,
    /// How carefully it is read at any rate but `1.0`.
    pub care: Care,
    /// Play the clip's source region backwards.
    pub reversed: bool,
    /// Muted clips are dropped by the compiler, so a clip beneath one shows
    /// through: mute behaves as though the clip were not there.
    pub muted: bool,
    /// A line of decibels over the clip: clip-relative samples, in order and no two the
    /// same, and how loud it is there, at −60 and below not at all. Level before the
    /// first and after the last, and with none it does nothing.
    pub line: Arc<[(i64, f32)]>,
}

impl ClipSpec {
    pub fn new(source: Arc<Source>, start: u64, len: u64) -> Self {
        Self {
            source,
            start,
            len,
            offset: 0,
            gain_db: 0.0,
            fade_in: 0,
            fade_out: 0,
            rate: 1.0,
            care: Care::Best,
            reversed: false,
            muted: false,
            line: Arc::default(),
        }
    }

    /// A clip playing a whole source from `start`.
    pub fn whole(source: Arc<Source>, start: u64) -> Self {
        let len = source.frames() as u64;
        Self::new(source, start, len)
    }

    pub fn offset(mut self, offset: i64) -> Self {
        self.offset = offset;
        self
    }

    pub fn gain_db(mut self, gain_db: f32) -> Self {
        self.gain_db = gain_db;
        self
    }

    pub fn line(mut self, points: impl IntoIterator<Item = (i64, f32)>) -> Self {
        let mut all: Vec<(i64, f32)> = points.into_iter().collect();
        all.sort_by_key(|p| p.0);
        all.dedup_by_key(|p| p.0);
        self.line = all.into();
        self
    }

    pub fn fades(mut self, fade_in: u64, fade_out: u64) -> Self {
        self.fade_in = fade_in;
        self.fade_out = fade_out;
        self
    }

    pub fn reversed(mut self, reversed: bool) -> Self {
        self.reversed = reversed;
        self
    }

    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    pub fn rate(mut self, rate: f64) -> Self {
        self.rate = rate;
        self
    }

    pub fn care(mut self, care: Care) -> Self {
        self.care = care;
        self
    }

    /// Set the live varispeed rate a [`Warp`] implies: time and pitch collapse
    /// into one read rate, which is exactly what tape does and what
    /// [`StretchAlgo::Resample`](applause_stretch::StretchAlgo::Resample)
    /// renders.
    ///
    /// For a pitch-preserving warp this is the **fallback** — set it so the
    /// clip is already in the right place while the render is in flight,
    /// then publish a program whose source is the rendered buffer at rate 1.0.
    pub fn varispeed(mut self, warp: Warp) -> Self {
        let w = warp.sanitized();
        self.rate = 2f64.powf(w.pitch_semitones / 12.0) / w.stretch;
        self
    }
}

/// A clip, resolved: dB folded to linear gain, and the unity-rate test decided
/// once instead of per sample.
#[derive(Clone, Debug)]
pub struct ClipPlan {
    pub source: Arc<Source>,
    /// The whole clip's length — the anchor the fade-out is measured back from,
    /// which is why it survives flattening even when only part of the clip is
    /// visible.
    pub len: u64,
    pub offset: i64,
    pub gain: f32,
    pub fade_in: u64,
    pub fade_out: u64,
    pub rate: f64,
    /// How the source is read between its frames, unless `rate` is 1.0 and it is
    /// read as it is.
    pub varispeed: Option<Varispeed>,
    pub reversed: bool,
    /// See [`ClipSpec::line`](crate::ClipSpec::line).
    pub line: Arc<[(i64, f32)]>,
}

impl ClipPlan {
    /// Where in its source it is at clip-relative sample `rel`.
    pub fn reads(&self, rel: u64) -> f64 {
        let into = match self.reversed {
            true => self.len.saturating_sub(1).saturating_sub(rel),
            false => rel,
        };
        self.offset as f64 + into as f64 * self.rate
    }

    /// What it plays from clip-relative sample `rel` on, `n` samples of it and at
    /// most [`SPAN`], before its envelope.
    #[inline]
    pub(crate) fn sound(&self, rel: u64, n: usize, out: &mut [[f32; SPAN]; 2]) {
        // Distance into the source region, counted from the far end when the
        // clip plays backwards so the same span reads in reverse.
        let last = self.len.saturating_sub(1);
        let into = |k: usize| match self.reversed {
            true => last.saturating_sub(rel + k as u64),
            false => rel + k as u64,
        };
        if let Some(varispeed) = &self.varispeed {
            let at = |k: usize| self.offset as f64 + into(k) as f64 * self.rate;
            return varispeed.frames(&self.source, n, at, out);
        }
        for k in 0..n {
            // Before the source begins there is nothing.
            let at = usize::try_from(self.offset.saturating_add_unsigned(into(k)));
            let (l, r) = at.map_or((0.0, 0.0), |at| self.source.frame(at));
            (out[0][k], out[1][k]) = (l, r);
        }
    }

    /// How loud the line has it at the clip-relative samples from `rel` on, times what is in
    /// `out` already. Read every [`GRID`] samples of the clip, and straight between.
    #[inline]
    pub(crate) fn ride(&self, rel: u64, out: &mut [f32]) {
        if self.line.is_empty() {
            return;
        }
        let at = |sample: u64| {
            let sample = sample as i64;
            let next = self.line.partition_point(|p| p.0 <= sample);
            let db = match (next.checked_sub(1).map(|k| self.line[k]), self.line.get(next)) {
                (Some((from, a)), Some((to, b))) => {
                    a + (b - a) * ((sample - from) as f64 / (to - from) as f64) as f32
                }
                (Some((_, db)), None) => db,
                (None, next) => next.map_or(0.0, |p| p.1),
            };
            if db <= -60.0 { 0.0 } else { db_to_lin(db) }
        };
        let mut k = 0;
        while k < out.len() {
            let here = rel + k as u64;
            let cell = here - here % GRID;
            let (a, b) = (at(cell), at(cell + GRID));
            let run = ((cell + GRID - here) as usize).min(out.len() - k);
            for (j, out) in out[k..k + run].iter_mut().enumerate() {
                *out *= a + (b - a) * ((here + j as u64 - cell) as f32 / GRID as f32);
            }
            k += run;
        }
    }

    /// The clip's gain envelope at clip-relative sample `rel`: equal-power fade
    /// in/out times the per-clip gain. The two fades are capped so they never
    /// overlap — `sin × sin` would notch the gain by ~6 dB and break the
    /// equal-power property each region holds on its own. What the line does is not in
    /// it: see [`ride`](Self::ride).
    #[inline]
    pub fn envelope(&self, rel: u64) -> f32 {
        let mut g = self.gain;
        let fi = self.fade_in.min(self.len);
        let fo = self.fade_out.min(self.len.saturating_sub(fi));
        if fi > 0 && rel < fi {
            let x = (rel as f32 + 0.5) / fi as f32;
            g *= (x * std::f32::consts::FRAC_PI_2).sin();
        }
        if fo > 0 {
            let from_end = self.len.saturating_sub(rel);
            if from_end <= fo {
                let x = (from_end as f32 - 0.5).max(0.0) / fo as f32;
                g *= (x * std::f32::consts::FRAC_PI_2).sin();
            }
        }
        g
    }
}

/// A stretch of timeline where exactly one clip is heard.
///
/// The compiler flattens the stack into these: sorted, non-overlapping, and
/// already resolved to a winner. "Which clip is on top here?" is a question
/// about the arrangement, so it gets an arrangement-shaped answer rather than a
/// scan over every clip for every sample.
///
/// Note what a span does *not* need: a cursor. Events are **consumed** (a
/// note-on must fire exactly once, so the engine tracks how far it has got, and
/// [`reconcile`](crate::reconcile) has to re-seek it). A span is **sampled** —
/// a position maps to a value — so a binary search per block answers it from
/// nothing, like automation, and a locate costs it nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    /// Timeline position where this stretch begins.
    pub at: u64,
    pub len: u64,
    /// Index into [`NodePlan::clips`].
    pub clip: u32,
    /// Clip-relative position at `at`, so fades stay anchored to the clip even
    /// when the stretch starts in its middle.
    pub rel: u64,
}

impl Span {
    #[inline]
    pub fn end(&self) -> u64 {
        self.at.saturating_add(self.len)
    }
}

/// What a node records, and from where.
///
/// Arming is a property of the *plan*, not a transport mode: the compiler knows
/// which nodes are armed, which inputs feed them, and which take ids the
/// session has minted for the passes ahead. So the engine's whole contribution
/// is comparing the playhead against a window.
#[derive(Clone, Debug)]
pub struct CaptureSpec {
    /// Device input channels feeding this node, in order — one entry per
    /// captured channel. A single entry records mono, two record stereo, and
    /// more is a multi-mic take the session will file as an N-channel
    /// [`Source`].
    pub inputs: Vec<u32>,
    /// Take ids to use, one per pass, in order.
    ///
    /// A list rather than a single id because loop recording needs the *next*
    /// take to start the instant the previous one ends. If the engine had to
    /// wait for the session to mint an id after each wrap, every loop pass
    /// would begin with a round-trip's worth of missing audio — and comping is
    /// the whole reason to loop-record. An empty list arms the node for
    /// monitoring and metering without capturing.
    pub takes: Vec<TakeId>,
    /// Punch-in: capture only from here onward.
    pub from: u64,
    /// Punch-out: stop here. [`u64::MAX`] records until the transport stops.
    pub until: u64,
    /// Sum the input into this node's bus, so the performer hears themselves
    /// through the chain and the fader.
    pub monitor: bool,
    /// Monitor as a tape machine does: the input while the song stands still
    /// and while this node is recording, and what is on the track, alone, the
    /// rest of the time. While it records, what was on the track is not heard
    /// under what is being played over it. Says nothing without
    /// [`monitor`](Self::monitor).
    pub tape: bool,
    /// What is recorded sounds together with what is on the track, so that is
    /// heard while it is, monitored as a [`tape`](Self::tape) or not.
    pub over: bool,
    /// Record what was **played** rather than what was heard: this pass captures
    /// the live MIDI stream, and the device's audio inputs are not its business.
    ///
    /// A switch and not an extra channel, because a track is one kind or the
    /// other and its kind decides. Making it explicit rather than inferring it
    /// from an empty `inputs` matters: an armed *audio* track with no device
    /// open also has no inputs, and it must not quietly start recording notes.
    ///
    /// It also settles what an armed MIDI track does with the audio input it was
    /// never connected to — nothing. No capture, no monitoring, and no input
    /// meter, so the level a frontend draws for it is silent because the plan
    /// says so and not because the frontend remembered to check.
    pub midi: bool,
    /// Record what **another node, or the master, puts out** instead of the
    /// device's inputs: a print of a bus, a track through its effects, the
    /// whole mix. Two channels, after the fader, and put on the timeline where
    /// the song was when that sound was made — however late the plugins on the
    /// way made it.
    ///
    /// Never heard through this node (it is being heard already, where it is
    /// made), so [`monitor`](Self::monitor) says nothing with it.
    ///
    /// Louder than it was by what the pan law takes off in the middle, so
    /// that the take played from this node, panned to the middle with its
    /// fader at rest, is what was printed and not that much quieter.
    pub print: Option<PrintFrom>,
}

/// What a node prints: see [`CaptureSpec::print`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintFrom {
    /// A node's output, after its fader.
    Node(NodeId),
    /// The master's, after its fader: what a bounce would hold.
    Master,
}

/// [`PrintFrom`] as the engine goes by it: found, and how late it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Print {
    /// The node, by index; `None` for the master.
    pub node: Option<u32>,
    /// How late that sound is, in samples: what the plugins before it keep
    /// back, and the wait that lines it up with its siblings.
    pub late: u32,
}

impl CaptureSpec {
    /// Arm for monitoring only — metered and audible, recording nothing.
    pub fn armed(inputs: impl IntoIterator<Item = u32>) -> Self {
        Self {
            inputs: inputs.into_iter().collect(),
            takes: Vec::new(),
            from: 0,
            until: u64::MAX,
            monitor: true,
            tape: false,
            over: false,
            midi: false,
            print: None,
        }
    }

    /// Record what `from` puts out instead of the device's inputs.
    pub fn print(mut self, from: PrintFrom) -> Self {
        self.print = Some(from);
        self.inputs.clear();
        self.monitor = false;
        self.tape = false;
        self
    }

    /// Record into `takes`, one per pass.
    pub fn recording(inputs: impl IntoIterator<Item = u32>, takes: Vec<TakeId>) -> Self {
        Self {
            takes,
            ..Self::armed(inputs)
        }
    }

    /// Punch in and out at fixed timeline positions.
    pub fn punch(mut self, from: u64, until: u64) -> Self {
        self.from = from;
        self.until = until;
        self
    }

    pub fn monitoring(mut self, monitor: bool) -> Self {
        self.monitor = monitor;
        self
    }

    /// Monitor as a tape machine does — see [`Self::tape`].
    pub fn tape(mut self, tape: bool) -> Self {
        self.tape = tape;
        self
    }

    /// Have what is on the track heard while this records — see [`Self::over`].
    pub fn over(mut self, over: bool) -> Self {
        self.over = over;
        self
    }

    /// Whether this node is to be recording at `playhead`, with the song
    /// rolling and Record on: inside the punch, with a take to record into.
    pub fn records_at(&self, playhead: u64) -> bool {
        !self.takes.is_empty() && playhead >= self.from && playhead < self.until
    }

    /// Record the live MIDI stream instead of the device's audio inputs.
    pub fn midi(mut self, midi: bool) -> Self {
        self.midi = midi;
        self
    }
}

/// Where a node's output goes. Out-degree is one, so this is a value and not a
/// list; a graph with a cycle is rejected by the builder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The master sum.
    Master,
    /// Another node, by **index** into [`Program::nodes`].
    Node(u32),
    /// Beside the mix, to be heard instead of it: see [`Monitor::reference`].
    Reference,
    /// Past the mix, to a pair of the device's outputs: 1 is the third and the fourth.
    /// Those of `phones` have the metronome too.
    Outputs { pair: u8, phones: bool },
    /// Nowhere — the node renders and is metered but contributes no signal.
    None,
}

/// How a caller states a route: by id, before resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RouteSpec {
    #[default]
    Master,
    Node(NodeId),
    Reference,
    Outputs { pair: u8, phones: bool },
    None,
}

/// A node as described to the builder.
#[derive(Clone, Debug)]
pub struct NodeSpec {
    pub id: NodeId,
    /// Processor chain **by id**, in run order. An instrument, if any, comes
    /// first: instruments overwrite the buffer and effects edit in place (see
    /// [`applause_plugin::Plugin::process`]).
    pub chain: Vec<ProcId>,
    /// Fader position in dB. Stated in dB rather than linear because VCA
    /// chains compose *additively* in dB, and the builder folds them in.
    pub gain_db: f32,
    /// Input trim in dB — the first knob on the strip, applied to everything
    /// arriving at the node (routed-in signal, audio clips, monitored device
    /// input) *before* the chain runs.
    ///
    /// It is gain **staging**, not level: it sets how hard the processors are
    /// driven, which is why it cannot be folded into the fader.
    pub trim_db: f32,
    /// Invert the polarity (phase) of the node's input, alongside the trim.
    pub polarity: bool,
    /// −1 hard left … +1 hard right.
    pub pan: f32,
    /// What the difference between the sides is multiplied by, before the
    /// pan: 1 leaves them alone, 0 is mono.
    pub width: f32,
    /// The low and the high shelf after the chain, in dB. They are the last
    /// of it: the sends, the fader and whoever listens in come after them.
    pub shelves_db: (f32, f32),
    /// Where each is halfway to that, in hertz.
    pub shelves_hz: [f32; 2],
    pub mute: bool,
    pub solo: bool,
    /// Exempt from being silenced while other nodes are soloed — how an aux
    /// return stays audible when you solo the track feeding it.
    pub solo_isolate: bool,
    /// A VCA master whose fader (and mute) this node follows. Chains compose.
    pub vca: Option<NodeId>,
    pub route: RouteSpec,
    pub sends: Vec<SendSpec>,
    /// Automation lanes driving this node and its processors.
    ///
    /// A lane the user is currently *writing* (a live Touch/Latch/Write pass)
    /// is simply **not emitted** — the static value the performer is setting
    /// wins because there is nothing to override it. No suppression list is
    /// consulted per block: when the graph is recompiled anyway, omission is
    /// free.
    pub automation: Vec<LaneSpec>,
    /// Pre-compiled events for this node.
    pub score: Score,
    /// Audio clips on this node's timeline, in stack order (bottom first).
    pub clips: Vec<ClipSpec>,
    /// The clips, if they have been laid out already. `clips` is not read then.
    pub layout: Option<Layout>,
    /// What this node records, if it is armed.
    pub capture: Option<CaptureSpec>,
    /// The loops that can be launched on it — see [`crate::looper`].
    pub loops: Vec<Arc<LoopPlan>>,
    /// Those of the chain that work on a part of what another takes apart. The
    /// rest work on all of it.
    pub parts: Vec<PartOf>,
    /// The output of an instrument, on another node, that comes in here and not there.
    pub hears: Option<(ProcId, u16)>,
    /// Where the keys sound, if not where they do on an ordinary keyboard.
    pub tuned: Option<Arc<Tuned>>,
    /// A place the mix passes through and not a strip in it: see
    /// [`through`](Self::through).
    pub through: bool,
}

impl NodeSpec {
    /// A unity-gain node routed to master — the base every construction site
    /// starts from, so adding a field here doesn't break all of them.
    pub fn new(id: NodeId) -> Self {
        Self {
            id,
            chain: Vec::new(),
            gain_db: 0.0,
            trim_db: 0.0,
            polarity: false,
            pan: 0.0,
            width: 1.0,
            shelves_db: (0.0, 0.0),
            shelves_hz: [150.0, 6_000.0],
            mute: false,
            solo: false,
            solo_isolate: false,
            vca: None,
            route: RouteSpec::Master,
            sends: Vec::new(),
            automation: Vec::new(),
            score: Score::default(),
            clips: Vec::new(),
            layout: None,
            capture: None,
            loops: Vec::new(),
            parts: Vec::new(),
            hears: None,
            tuned: None,
            through: false,
        }
    }

    /// Something the whole mix goes through, as the effects on the master are.
    /// Two things are true of it that are of no strip: its pan is the desk's
    /// ([`MasterPlan::pan`]), so at the centre it takes nothing off, and it is
    /// open from its first sample, where a strip that appears fades in: the mix
    /// that now goes through it was being heard already.
    pub fn through(mut self) -> Self {
        self.through = true;
        self
    }

    /// Add a clip. Order is stack order: later clips sit on top.
    pub fn clip(mut self, clip: ClipSpec) -> Self {
        self.clips.push(clip);
        self
    }

    pub fn clips(mut self, clips: impl IntoIterator<Item = ClipSpec>) -> Self {
        self.clips = clips.into_iter().collect();
        self
    }

    /// Clips that have been laid out before, in place of a stack of them.
    pub fn laid_out(mut self, layout: Layout) -> Self {
        self.layout = Some(layout);
        self
    }

    pub fn loops(mut self, loops: Vec<Arc<LoopPlan>>) -> Self {
        self.loops = loops;
        self
    }

    /// Have one of an instrument's outputs come in here. An instrument that is in no
    /// chain has none.
    pub fn hears(mut self, out: Option<(ProcId, u16)>) -> Self {
        self.hears = out;
        self
    }

    /// Have its keys sound elsewhere than on an ordinary keyboard.
    pub fn tuned(mut self, tuned: Option<Arc<Tuned>>) -> Self {
        self.tuned = tuned;
        self
    }

    pub fn capture(mut self, capture: CaptureSpec) -> Self {
        self.capture = Some(capture);
        self
    }

    /// A lane by its corners, sorted by [`AutoPoint::at`].
    pub fn automate(self, target: AutoTargetSpec, points: Vec<AutoPoint>) -> Self {
        self.ride(target, Ride::new(points))
    }

    pub fn ride(mut self, target: AutoTargetSpec, ride: Ride) -> Self {
        self.automation.push(LaneSpec { target, ride });
        self
    }

    pub fn gain_db(mut self, gain_db: f32) -> Self {
        self.gain_db = gain_db;
        self
    }

    pub fn trim(mut self, trim_db: f32, polarity: bool) -> Self {
        self.trim_db = trim_db;
        self.polarity = polarity;
        self
    }

    pub fn pan(mut self, pan: f32) -> Self {
        self.pan = pan;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn shelves_at(mut self, low_hz: f32, high_hz: f32) -> Self {
        self.shelves_hz = [low_hz, high_hz];
        self
    }

    pub fn shelves(mut self, low_db: f32, high_db: f32) -> Self {
        self.shelves_db = (low_db, high_db);
        self
    }

    pub fn muted(mut self, mute: bool) -> Self {
        self.mute = mute;
        self
    }

    pub fn soloed(mut self, solo: bool) -> Self {
        self.solo = solo;
        self
    }

    pub fn solo_isolated(mut self, isolate: bool) -> Self {
        self.solo_isolate = isolate;
        self
    }

    pub fn vca(mut self, master: NodeId) -> Self {
        self.vca = Some(master);
        self
    }

    pub fn chain(mut self, chain: impl IntoIterator<Item = ProcId>) -> Self {
        self.chain = chain.into_iter().collect();
        self
    }

    /// Have some of the chain work on a part of the sound: see [`PartOf`].
    pub fn parts(mut self, parts: impl IntoIterator<Item = PartOf>) -> Self {
        self.parts = parts.into_iter().collect();
        self
    }

    pub fn into_node(mut self, dest: NodeId) -> Self {
        self.route = RouteSpec::Node(dest);
        self
    }

    pub fn unrouted(mut self) -> Self {
        self.route = RouteSpec::None;
        self
    }

    pub fn send(mut self, dest: NodeId, level_db: f32, pre: bool) -> Self {
        self.sends.push(SendSpec {
            dest,
            level_db,
            pre,
        });
        self
    }

    /// What it plays, sorted by [`Event::at`].
    pub fn events(self, events: impl IntoIterator<Item = Event>) -> Self {
        self.score(Score::new(events.into_iter().collect()))
    }

    pub fn score(mut self, score: Score) -> Self {
        self.score = score;
        self
    }
}

/// A node, resolved: the same information with every reference turned into an
/// index the executor can follow without a lookup, and every graph-wide
/// question already answered.
#[derive(Clone, Debug)]
pub struct NodePlan {
    pub id: NodeId,
    /// Indices into [`Program::procs`], in run order.
    pub chain: Vec<u32>,
    /// What to do with them, and with their parts.
    pub steps: Vec<Step>,
    /// How late the chain makes the sound, in samples.
    pub spent: u32,
    /// The node's own fader, in dB. Kept in dB rather than pre-converted so an
    /// automation lane can replace it and still compose with `vca_db`, which
    /// is additive.
    pub gain_db: f32,
    /// The summed dB of this node's VCA chain, folded by the compiler.
    pub vca_db: f32,
    /// Input trim as a linear multiplier, with polarity folded into its sign.
    /// `1.0` is the no-op the executor skips.
    pub trim: f32,
    pub pan: f32,
    pub width: f32,
    /// The two shelves' gains, linear. One is a shelf that does nothing.
    pub shelves: [f32; 2],
    /// And where they are, in hertz.
    pub shelves_hz: [f32; 2],
    pub automation: Vec<Lane>,
    /// Whether this node contributes signal at all. Distinct from `gain == 0`
    /// because it also gates **pre-fader** sends, which by definition don't
    /// see the fader: without this, muting a track would still leak it into
    /// every aux bus it cues to.
    pub audible: bool,
    pub route: Route,
    pub sends: Vec<Send>,
    /// PDC: samples to delay this node's output so it lands phase-aligned with
    /// its higher-latency siblings at their shared destination.
    pub delay: u32,
    /// How long the sound waits before its effects, for what they are keyed by and is
    /// later than it: before which of [`steps`](Self::steps), and how many samples. After
    /// its instrument, which cannot wait.
    pub hold: (u32, u32),
    /// Which of its [`Lines`](crate::state::Lines) somebody hears late.
    pub lines: Lined,
    /// How late what reaches this node runs, in samples: the worst of the
    /// branches routed here, which the others are delayed to meet.
    pub arrival: u32,
    /// How big this node's delay line must be. Sized by the compiler, because
    /// growing a buffer is exactly what the audio thread cannot do.
    pub delay_capacity: u32,
    pub events: Arc<[Event]>,
    /// The keys [`events`](Self::events) have sounding here and there on the
    /// way: where [`held_before`](Self::held_before) begins to count from.
    pub held: Arc<[Keys]>,
    /// Where [`events`](Self::events) put each controller.
    pub(crate) turned: Turned,
    /// The clips [`spans`](Self::spans) point into. Muted and empty clips are
    /// already gone.
    pub clips: Arc<[ClipPlan]>,
    /// The flattened arrangement: sorted, non-overlapping, one winner each.
    pub spans: Arc<[Span]>,
    /// The other of two clips where one is faded into the next, and both are
    /// heard.
    pub under: Arc<[Span]>,
    pub capture: Option<CaptureSpec>,
    /// What [`capture`](Self::capture) prints, found — see
    /// [`CaptureSpec::print`].
    pub print: Option<Print>,
    /// How late this node's output is where it is handed on, in samples: what
    /// reaches it late, what its own chain keeps back, and its wait.
    pub late: u32,
    pub loops: Vec<Arc<LoopPlan>>,
    /// The processors, elsewhere, that have this node's notes too: indices into
    /// [`Program::procs`].
    pub listeners: Vec<u32>,
    /// Its instrument, if something it puts out is wanted elsewhere: which outputs,
    /// each once, and where they go, as a place in those and an index into
    /// [`Program::nodes`].
    pub gives: Option<u32>,
    pub outs: Vec<u16>,
    pub feeds: Vec<(u32, u32)>,
    /// Whether they are heard. A solo that leaves this node out does not shut them,
    /// since they are on channels of their own; muting it does.
    pub open: bool,
    /// See [`NodeSpec::tuned`].
    pub tuned: Option<Arc<Tuned>>,
    /// Whether this node feeds the AFL/PFL listen bus — soloed *or*
    /// solo-isolated, because isolate's contract is "stay audible while others
    /// are soloed", and in a listen mode the monitor bus is where audible
    /// happens.
    pub listen: bool,
    /// See [`NodeSpec::through`].
    pub through: bool,
}

impl NodePlan {
    /// The keys the timeline has sounding at `at`, before anything on it is
    /// played. A swap ends whatever was sounding that the new song does not
    /// have sounding there: its end is no longer ahead of the cursor.
    pub fn held_before(&self, at: u64) -> Keys {
        held_before(&self.events, &self.held, at)
    }
}

/// What of a node has to be kept for those who hear it later than it is made: what it puts
/// out, what its pre-fader sends do, and what it says to who listens to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Lined {
    pub out: bool,
    pub pre: bool,
    pub said: bool,
}

/// A processor as described to the builder.
#[derive(Clone, Copy, Debug)]
pub struct ProcSpec {
    pub id: ProcId,
    pub bypass: bool,
    /// Reported latency in samples, read off the instance by the session —
    /// the engine never asks a plugin anything during a block.
    pub latency: u32,
    /// A node whose post-fader signal feeds this processor's detector input
    /// instead of its own (compressor keyed off a kick, and so on).
    pub sidechain: Option<NodeId>,
    /// Whether it is to have the notes of that node as well as its sound:
    /// [`Plugin::hears_notes`](applause_plugin::Plugin::hears_notes), read off
    /// the instance as its latency is.
    pub hears: bool,
    /// Whether it is an instrument, which makes the sound and has none to keep back.
    pub plays: bool,
}

impl ProcSpec {
    pub fn new(id: ProcId) -> Self {
        Self {
            id,
            bypass: false,
            latency: 0,
            sidechain: None,
            hears: false,
            plays: false,
        }
    }

    pub fn bypassed(mut self, bypass: bool) -> Self {
        self.bypass = bypass;
        self
    }

    pub fn latency(mut self, samples: u32) -> Self {
        self.latency = samples;
        self
    }

    pub fn sidechain(mut self, from: NodeId) -> Self {
        self.sidechain = Some(from);
        self
    }

    pub fn hears(mut self, hears: bool) -> Self {
        self.hears = hears;
        self
    }

    pub fn plays(mut self, plays: bool) -> Self {
        self.plays = plays;
        self
    }
}

/// One processor slot. The *instance* lives in the state — it is mutable, and
/// it is what continuity is about; the plan holds only what the compiler decides.
#[derive(Clone, Copy, Debug)]
pub struct ProcPlan {
    pub id: ProcId,
    pub bypass: bool,
    pub latency: u32,
    /// Sidechain source, as an **index** into [`Program::nodes`].
    pub sidechain: Option<u32>,
    /// Whether it has that node's notes too.
    pub hears: bool,
    /// See [`ProcSpec::plays`].
    pub plays: bool,
    /// How many samples of what it is keyed by it waits with, so that it is of the same
    /// moment as the sound it works on.
    pub key_wait: u32,
    /// How far behind the playhead the audio reaching it is, in samples: the
    /// latency of everything before it, down the chain and into the node. See
    /// [`crate::SongMap`].
    pub late: u32,
    /// The same of what comes out of it. For one that takes the sound apart, once
    /// it is together again.
    pub out: u32,
}

impl ProcPlan {
    /// How far behind the playhead its lanes are read: they are about the sound that reaches
    /// it. The notes of an instrument are never late.
    pub(crate) fn moves_late(&self) -> u64 {
        match self.plays {
            true => 0,
            false => u64::from(self.late),
        }
    }
}

/// An immutable render plan. Built by [`ProgramBuilder`], published to the
/// engine inside a [`ProgramUpdate`](crate::ProgramUpdate), and thereafter
/// read-only for as long as it is live.
#[derive(Debug)]
pub struct Program {
    /// Sorted by [`NodePlan::id`].
    nodes: Vec<NodePlan>,
    /// Sorted by [`ProcPlan::id`].
    procs: Vec<ProcPlan>,
    /// Sorted by [`ForkPlan::id`].
    forks: Vec<ForkPlan>,
    /// Execution order: indices into `nodes`, sources before destinations.
    order: Vec<u32>,
    /// See [`waves`](Self::waves).
    waves: Vec<Range<usize>>,
    master: MasterPlan,
    /// What moves the master's fader, balance and mute by itself.
    master_lanes: Vec<Lane>,
    /// A listen mode is active *and* something is soloed, so the monitor output
    /// is the listen bus rather than the mix. Decided here because it is a
    /// graph-wide question, not a per-block one.
    listening: bool,
    /// Where the transport falls back to when it reaches the end, in samples,
    /// or nothing.
    ///
    /// **Plan state, not a control message.** The loop is in the document: it
    /// is undoable, it is saved, and it is stated in ticks that only the tempo
    /// map turns into samples — the same three properties that keep a fader out
    /// of [`Control`](crate::Control). Its sibling here is
    /// [`CaptureSpec::from`]/[`until`](CaptureSpec::until), which is also a
    /// transport window the compiler resolved to samples.
    ///
    /// Carrying it here is what makes a tempo edit move the loop with it for
    /// free: a tempo change recompiles, and a recompile re-resolves this.
    loop_region: Option<(u64, u64)>,
    /// The control-room section. Plan state for the same reason the loop is:
    /// it changes when a preference does, and a recompile is how any change
    /// reaches the audio thread.
    monitor: Monitor,
    /// The metronome's grid, sorted by start, or empty when it is off.
    click: Vec<ClickSpan>,
    click_level: f32,
    /// How late the master sum runs — [`NodePlan::arrival`], for the master.
    master_arrival: u32,
    prints: bool,
    /// Tempo and meter, for the processors that ask.
    song: SongPlan,
    /// Where some lane is moving a plugin's parameter — see
    /// [`control`](Self::control).
    control: Vec<(u64, u64)>,
    /// See [`begins`](Self::begins).
    begins: Vec<u32>,
    /// Monotonic stamp, for telemetry and for reading a log.
    generation: u64,
}

impl Program {
    pub fn nodes(&self) -> &[NodePlan] {
        &self.nodes
    }

    pub fn master(&self) -> &MasterPlan {
        &self.master
    }

    /// The lanes on the master's fader, pan and mute: at most one of each, and
    /// none with nothing on it.
    pub fn master_lanes(&self) -> &[Lane] {
        &self.master_lanes
    }

    /// How late the master sum runs, in samples.
    pub fn master_arrival(&self) -> u32 {
        self.master_arrival
    }

    /// How late the signal runs at `point`, in samples: what is there now was
    /// asked for that long ago. `None` if there is no such place.
    pub fn lateness(&self, point: crate::probe::ProbePoint) -> Option<u32> {
        crate::probe::find(point, self).map(|(_, _, late)| late)
    }

    /// How late a node's sound is after its last processor, before its fader:
    /// where [`Tap::PreFader`](crate::Tap::PreFader) takes it.
    pub fn lateness_before_fader(&self, node: NodeId) -> Option<u32> {
        let plan = &self.nodes[self.node_index(node)?];
        Some(plan.arrival + plan.spent)
    }

    /// Whether any node prints another's output.
    pub fn prints(&self) -> bool {
        self.prints
    }

    /// Where `id` sits in [`nodes`](Self::nodes), which are sorted by id.
    pub fn node_index(&self, id: NodeId) -> Option<usize> {
        self.nodes.binary_search_by_key(&id, |n| n.id).ok()
    }

    pub fn procs(&self) -> &[ProcPlan] {
        &self.procs
    }

    /// Where a chain is forked: `Cells::forks` runs parallel to it.
    pub fn forks(&self) -> &[ForkPlan] {
        &self.forks
    }

    /// Where `id` sits in [`procs`](Self::procs) — and therefore in
    /// `Cells::procs`, which runs parallel to it.
    ///
    /// A binary search, `procs` being sorted by id. The same resolution
    /// [`build`](ProgramBuilder::build) does once for [`AutoTarget::Param`],
    /// available at *apply* time for a message that arrives independently of
    /// any program and so cannot have been resolved in advance.
    pub fn proc_index(&self, id: ProcId) -> Option<usize> {
        self.procs.binary_search_by_key(&id, |p| p.id).ok()
    }

    /// The loop region in samples, if this program has one. See the field.
    pub fn loop_region(&self) -> Option<(u64, u64)> {
        self.loop_region
    }

    /// The control-room section. See [`Monitor`].
    pub fn monitor(&self) -> Monitor {
        self.monitor
    }

    /// The metronome's grid, or nothing when it is off. See [`ClickSpan`].
    pub fn click(&self) -> &[ClickSpan] {
        &self.click
    }

    /// How loud a click is, of what it is by itself: the metronome's, and a
    /// count-in's whether it is on or not.
    pub fn click_level(&self) -> f32 {
        self.click_level
    }

    pub(crate) fn song(&self) -> &SongPlan {
        &self.song
    }

    pub fn order(&self) -> &[u32] {
        &self.order
    }

    /// The same in pieces: no two nodes of one have anything to do with one another, so
    /// that they can be worked on side by side.
    pub fn waves(&self) -> &[Range<usize>] {
        &self.waves
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether the monitor output should be the AFL/PFL listen bus this
    /// program. Never true offline — a bounce renders the mix, always.
    pub fn listening(&self) -> bool {
        self.listening
    }

    /// The stretches of the timeline, sorted and apart, in which some lane is
    /// moving a plugin's parameter: each as much later than it was drawn as the sound that
    /// reaches the plugin is late.
    ///
    /// A parameter is set between blocks, since a plugin is handed a block
    /// whole. So that where it is set does not depend on how long the device's
    /// blocks are, the engine ends a block where one of these begins and ends,
    /// and every [`CONTROL`] samples of the timeline inside it — see
    /// [`ends_at`](Self::ends_at). Outside them nothing is cut.
    pub fn control(&self) -> &[(u64, u64)] {
        &self.control
    }

    /// How far into the song the beginning of it comes out of each node that has lanes, and
    /// out of the master, where that is late: sorted. Until then those lanes stand still, and
    /// a block ends there, so that it does not matter how long the blocks are.
    pub fn begins(&self) -> &[u32] {
        &self.begins
    }

    /// When a block starting at `playhead` reads a parameter's lane (at where
    /// the sound is by then, see [`ProcPlan::late`]): the last place the engine would have stopped to move it, however the
    /// blocks actually fell. A device whose blocks are shorter than
    /// [`CONTROL`], or not in step with it, then moves a parameter exactly
    /// where a longer one does.
    pub fn read_at(&self, playhead: u64) -> u64 {
        let k = self.control.partition_point(|span| span.1 <= playhead);
        match self.control.get(k) {
            Some(&(from, _)) if from <= playhead => (playhead - playhead % CONTROL).max(from),
            _ => playhead,
        }
    }

    /// How long a block starting at `playhead` and wanting `want` samples may
    /// be before a parameter has to be moved.
    pub fn ends_at(&self, playhead: u64, want: usize) -> usize {
        let k = self.control.partition_point(|span| span.1 <= playhead);
        let Some(&(from, to)) = self.control.get(k) else {
            return want;
        };
        let until = if playhead < from {
            from
        } else {
            ((playhead / CONTROL + 1) * CONTROL).min(to)
        };
        want.min((until - playhead).min(usize::MAX as u64) as usize)
            .max(1)
    }

    /// An empty program: no nodes, silence. What the engine runs before it has
    /// been given anything, so "not configured yet" is an ordinary state rather
    /// than a special case threaded through the executor.
    pub fn empty() -> Arc<Program> {
        Arc::new(Program {
            nodes: Vec::new(),
            procs: Vec::new(),
            forks: Vec::new(),
            order: Vec::new(),
            waves: Vec::new(),
            master: MasterPlan::default(),
            master_lanes: Vec::new(),
            listening: false,
            loop_region: None,
            monitor: Monitor::default(),
            click: Vec::new(),
            click_level: 1.0,
            master_arrival: 0,
            prints: false,
            song: SongPlan::default(),
            control: Vec::new(),
            begins: Vec::new(),
            generation: 0,
        })
    }
}

/// What went wrong while building — all of it off the audio thread, where an
/// error can be a message instead of a silence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    /// Two nodes, or two processors, share an id. Continuity is keyed by id,
    /// so a duplicate makes "which one is the same one?" unanswerable.
    DuplicateId(String),
    /// A chain names a processor that isn't in the program.
    DanglingProc { node: NodeId, proc: ProcId },
    /// A route or send names a node that isn't in the program.
    DanglingRoute { node: NodeId, dest: NodeId },
    /// A processor's sidechain names a node that isn't in the program.
    DanglingSidechain { proc: ProcId, source: NodeId },
    /// A node's VCA master isn't in the program.
    DanglingVca { node: NodeId, master: NodeId },
    /// The routing graph has a cycle, so no execution order exists.
    Cycle { node: NodeId },
    /// A node's events aren't sorted by position. The executor advances a
    /// cursor and never sorts, so this would silently drop notes.
    UnsortedEvents(NodeId),
    /// An automation lane's breakpoints aren't sorted. The lookup is a binary
    /// search, so this would return an arbitrary value.
    UnsortedAutomation(NodeId),
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BuildError::DuplicateId(what) => write!(f, "duplicate id: {what}"),
            BuildError::DanglingProc { node, proc } => {
                write!(
                    f,
                    "node {node:?} names {proc:?}, which is not in the program"
                )
            }
            BuildError::DanglingRoute { node, dest } => {
                write!(
                    f,
                    "node {node:?} feeds {dest:?}, which is not in the program"
                )
            }
            BuildError::DanglingSidechain { proc, source } => {
                write!(
                    f,
                    "{proc:?} keys off {source:?}, which is not in the program"
                )
            }
            BuildError::DanglingVca { node, master } => {
                write!(
                    f,
                    "node {node:?} follows VCA {master:?}, which is not in the program"
                )
            }
            BuildError::Cycle { node } => write!(f, "routing cycle through {node:?}"),
            BuildError::UnsortedEvents(node) => write!(f, "node {node:?} has events out of order"),
            BuildError::UnsortedAutomation(node) => {
                write!(f, "node {node:?} has automation breakpoints out of order")
            }
        }
    }
}

impl std::error::Error for BuildError {}

/// Assembles a [`Program`]: takes nodes and processors keyed by id, resolves
/// every reference to an index, sorts, and topologically orders.
///
/// The builder is where all the fallible, allocating, order-*n* log *n* work of
/// a graph change happens — which is the whole point, because it runs on the
/// session's thread.
#[derive(Default)]
pub struct ProgramBuilder {
    nodes: Vec<NodeSpec>,
    procs: Vec<ProcSpec>,
    master: MasterPlan,
    master_lanes: Vec<Lane>,
    loop_region: Option<(u64, u64)>,
    monitor: Monitor,
    click: Vec<ClickSpan>,
    click_level: f32,
    song: SongMap,
    generation: u64,
}

impl ProgramBuilder {
    pub fn new(generation: u64) -> Self {
        Self {
            nodes: Vec::new(),
            procs: Vec::new(),
            master: MasterPlan::default(),
            master_lanes: Vec::new(),
            loop_region: None,
            monitor: Monitor::default(),
            click: Vec::new(),
            click_level: 1.0,
            song: SongMap::default(),
            generation,
        }
    }

    pub fn node(&mut self, spec: NodeSpec) -> &mut Self {
        self.nodes.push(spec);
        self
    }

    pub fn proc(&mut self, spec: ProcSpec) -> &mut Self {
        self.procs.push(spec);
        self
    }

    pub fn master(&mut self, master: MasterPlan) -> &mut Self {
        self.master = master;
        self
    }

    /// Put a lane on the master's fader, pan or mute. Anything else is a node's,
    /// and is left out; so is one with no corners, or with corners out of order.
    pub fn master_ride(&mut self, target: AutoTargetSpec, ride: Ride) -> &mut Self {
        let target = match target {
            AutoTargetSpec::Gain => AutoTarget::Gain,
            AutoTargetSpec::Pan => AutoTarget::Pan,
            AutoTargetSpec::Mute => AutoTarget::Mute,
            _ => return self,
        };
        if ride.sorted && !ride.points.is_empty() {
            self.master_lanes.retain(|l| l.target != target);
            self.master_lanes.push(Lane { target, points: ride.points });
        }
        self
    }

    /// The loop region, in samples. See [`Program::loop_region`].
    ///
    /// An empty or inverted region is *no loop*, and it is decided here rather
    /// than at every read: a caller that has computed `(n, n)` from a selection
    /// of nothing should not have to know that, and an executor asking "am I
    /// looping" should never get an answer it has to second-guess.
    pub fn looping(&mut self, region: Option<(u64, u64)>) -> &mut Self {
        self.loop_region = region.filter(|(start, end)| end > start);
        self
    }

    /// The control-room section. See [`Monitor`].
    pub fn monitor(&mut self, monitor: Monitor) -> &mut Self {
        self.monitor = monitor;
        self
    }

    /// Turn the metronome on, over this grid. Sorted here, and a span that
    /// could not click — a period under a sample, or an accent every zero
    /// beats — is dropped rather than left for the executor to trip over.
    pub fn click(&mut self, mut spans: Vec<ClickSpan>) -> &mut Self {
        spans.retain(|s| s.period.is_finite() && s.period >= 1.0 && s.accent_every > 0);
        spans.sort_by_key(|s| s.start);
        self.click = spans;
        self
    }

    /// How loud every click is, in decibels: at 0 as it is by itself.
    pub fn click_level(&mut self, db: f32) -> &mut Self {
        self.click_level = db_to_lin(db);
        self
    }

    /// The song's tempo and meter, for processors that follow it.
    pub fn song(&mut self, map: SongMap) -> &mut Self {
        self.song = map;
        self
    }

    /// Resolve, validate, analyse, freeze.
    ///
    /// Everything a block would otherwise have to work out for itself happens
    /// here: the topological order, which nodes solo leaves audible, how much
    /// each branch must be delayed for plugin-delay compensation. They are
    /// graph-wide questions with graph-wide answers, and the answers only
    /// change when the graph does.
    pub fn build(&mut self) -> Result<Arc<Program>, BuildError> {
        let mut specs = std::mem::take(&mut self.nodes);
        let mut procs = std::mem::take(&mut self.procs);

        // Storage order is id order, for the merge join. Sort first, so every
        // index computed below is an index into the final layout.
        specs.sort_by_key(|n| n.id);
        procs.sort_by_key(|p| p.id);

        if let Some(w) = specs.windows(2).find(|w| w[0].id == w[1].id) {
            return Err(BuildError::DuplicateId(format!("{:?}", w[0].id)));
        }
        if let Some(w) = procs.windows(2).find(|w| w[0].id == w[1].id) {
            return Err(BuildError::DuplicateId(format!("{:?}", w[0].id)));
        }

        let ids: Vec<NodeId> = specs.iter().map(|n| n.id).collect();
        let node_index = |from: NodeId, dest: NodeId| {
            ids.binary_search(&dest)
                .map(|at| at as u32)
                .map_err(|_| BuildError::DanglingRoute { node: from, dest })
        };

        let mut procs: Vec<ProcPlan> = procs
            .iter()
            .map(|p| {
                Ok(ProcPlan {
                    id: p.id,
                    bypass: p.bypass,
                    latency: p.latency,
                    sidechain: match p.sidechain {
                        None => None,
                        Some(src) => {
                            Some(ids.binary_search(&src).map(|at| at as u32).map_err(|_| {
                                BuildError::DanglingSidechain {
                                    proc: p.id,
                                    source: src,
                                }
                            })?)
                        }
                    },
                    hears: p.hears,
                    plays: p.plays,
                    key_wait: 0,
                    late: 0,
                    out: 0,
                })
            })
            .collect::<Result<_, BuildError>>()?;

        let mut splits: Vec<ProcId> =
            specs.iter().flat_map(|n| &n.parts).map(|p| p.split).collect();
        splits.sort_unstable();
        splits.dedup();
        let new = |id| ForkPlan {
            id,
            wait: Default::default(),
            capacity: 0,
        };
        let mut forks: Vec<ForkPlan> = splits.into_iter().map(new).collect();

        let mut nodes = Vec::with_capacity(specs.len());
        // Where a parameter is on the move, across every node, and whose it is.
        let mut control: Vec<(u32, (u64, u64))> = Vec::new();
        for (i, spec) in specs.iter().enumerate() {
            if !spec.score.sorted {
                return Err(BuildError::UnsortedEvents(spec.id));
            }
            // Chains: ids in, indices out. Binary search, `procs` being sorted.
            let mut chain = Vec::with_capacity(spec.chain.len());
            for want in &spec.chain {
                let at = procs.binary_search_by_key(want, |p| p.id).map_err(|_| {
                    BuildError::DanglingProc {
                        node: spec.id,
                        proc: *want,
                    }
                })?;
                chain.push(at as u32);
            }
            let route = match spec.route {
                RouteSpec::Master => Route::Master,
                RouteSpec::None => Route::None,
                RouteSpec::Reference => Route::Reference,
                RouteSpec::Outputs { pair, phones } => {
                    Route::Outputs { pair: pair.clamp(1, crate::LAST_PAIR), phones }
                }
                RouteSpec::Node(dest) => Route::Node(node_index(spec.id, dest)?),
            };
            if route == Route::Node(i as u32) {
                return Err(BuildError::Cycle { node: spec.id });
            }
            let mut sends = Vec::with_capacity(spec.sends.len());
            for s in &spec.sends {
                let dest = node_index(spec.id, s.dest)?;
                if dest == i as u32 {
                    return Err(BuildError::Cycle { node: spec.id });
                }
                sends.push(Send {
                    wait: 0,
                    dest,
                    gain: db_to_lin(s.level_db),
                    pre: s.pre,
                });
            }
            let mut automation = Vec::with_capacity(spec.automation.len());
            for lane in &spec.automation {
                if !lane.ride.sorted {
                    return Err(BuildError::UnsortedAutomation(spec.id));
                }
                let target = match lane.target {
                    AutoTargetSpec::Gain => AutoTarget::Gain,
                    AutoTargetSpec::Pan => AutoTarget::Pan,
                    AutoTargetSpec::Width => AutoTarget::Width,
                    AutoTargetSpec::LowShelf => AutoTarget::LowShelf,
                    AutoTargetSpec::HighShelf => AutoTarget::HighShelf,
                    AutoTargetSpec::LowShelfHz => AutoTarget::LowShelfHz,
                    AutoTargetSpec::HighShelfHz => AutoTarget::HighShelfHz,
                    AutoTargetSpec::Mute => AutoTarget::Mute,
                    AutoTargetSpec::Send { dest } => {
                        let k = spec.sends.iter().position(|s| s.dest == dest).ok_or(
                            BuildError::DanglingRoute {
                                node: spec.id,
                                dest,
                            },
                        )?;
                        AutoTarget::Send(k as u32)
                    }
                    AutoTargetSpec::Param { proc, param } => AutoTarget::Param {
                        proc: procs.binary_search_by_key(&proc, |p| p.id).map_err(|_| {
                            BuildError::DanglingProc {
                                node: spec.id,
                                proc,
                            }
                        })? as u32,
                        param,
                    },
                    AutoTargetSpec::Bypass { proc } => AutoTarget::Bypass(
                        procs.binary_search_by_key(&proc, |p| p.id).map_err(|_| {
                            BuildError::DanglingProc {
                                node: spec.id,
                                proc,
                            }
                        })? as u32,
                    ),
                };
                if let AutoTarget::Param { proc, .. } | AutoTarget::Bypass(proc) = target {
                    control.extend(lane.ride.moving.iter().map(|span| (proc, *span)));
                }
                let points = Arc::clone(&lane.ride.points);
                automation.push(Lane { target, points });
            }
            let layout = match &spec.layout {
                Some(layout) => layout.clone(),
                None => Layout::new(&spec.clips),
            };
            nodes.push(NodePlan {
                id: spec.id,
                steps: fork::steps(&chain, &procs, &spec.parts, &forks),
                spent: 0,
                chain,
                // Filled in by the analysis passes below, which need the whole
                // graph and so cannot run inside this loop.
                gain_db: 0.0,
                vca_db: 0.0,
                audible: true,
                listen: false,
                delay: 0,
                hold: (0, 0),
                lines: Lined::default(),
                arrival: 0,
                delay_capacity: 0,
                trim: db_to_lin(spec.trim_db) * if spec.polarity { -1.0 } else { 1.0 },
                pan: spec.pan,
                width: spec.width,
                shelves_hz: spec.shelves_hz,
                shelves: [db_to_lin(spec.shelves_db.0), db_to_lin(spec.shelves_db.1)],
                automation,
                route,
                sends,
                held: Arc::clone(&spec.score.held),
                turned: spec.score.turned.clone(),
                events: Arc::clone(&spec.score.events),
                clips: layout.clips,
                spans: layout.spans,
                under: layout.under,
                capture: spec.capture.clone(),
                print: None,
                late: 0,
                loops: spec.loops.clone(),
                listeners: Vec::new(),
                gives: None,
                outs: Vec::new(),
                feeds: Vec::new(),
                open: true,
                tuned: spec.tuned.clone(),
                through: spec.through,
            });
        }

        // A processor a lane switches in and out is in the graph for good, so
        // what it costs in delay is allowed for whichever it is at a moment.
        for lane in nodes.iter().flat_map(|n| &n.automation) {
            if let (AutoTarget::Bypass(proc), false) = (lane.target, lane.points.is_empty()) {
                procs[proc as usize].bypass = false;
            }
        }

        for (to, spec) in specs.iter().enumerate() {
            let Some((proc, out)) = spec.hears else { continue };
            let Some(from) = specs.iter().position(|s| s.chain.contains(&proc)) else {
                continue;
            };
            if from == to {
                return Err(BuildError::Cycle { node: spec.id });
            }
            let node = &mut nodes[from];
            let place = match node.outs.iter().position(|o| *o == out) {
                Some(place) => place,
                // The rest stay in the whole.
                None if node.outs.len() == OUTS => continue,
                None => {
                    node.outs.push(out);
                    node.outs.len() - 1
                }
            };
            node.feeds.push((place as u32, to as u32));
            node.gives = procs.binary_search_by_key(&proc, |p| p.id).ok().map(|p| p as u32);
        }

        let pairs = listening(&mut nodes, &procs);
        let (order, waves) = in_waves(&nodes, &procs, topo_order(&nodes, &pairs)?);
        apply_solo_and_vca(&specs, &mut nodes, &ids, self.master.solo_mode)?;
        let master_arrival = apply_pdc(&mut nodes, &mut procs, &mut forks, &order, &pairs);
        let prints = nodes.iter().any(|n| n.capture.as_ref().is_some_and(|c| c.print.is_some()));
        // What is printed, found and timed. A node that is not there prints
        // nothing, as a socket the device does not have records silence.
        for i in 0..nodes.len() {
            let from = nodes[i].capture.as_ref().and_then(|c| c.print);
            nodes[i].print = match from {
                None => None,
                Some(PrintFrom::Master) => Some(Print {
                    node: None,
                    late: master_arrival,
                }),
                Some(PrintFrom::Node(id)) => nodes
                    .binary_search_by_key(&id, |n| n.id)
                    .ok()
                    .filter(|&j| j != i)
                    .map(|j| Print {
                        node: Some(j as u32),
                        // Where it arrives is where its wait has lined it up.
                        late: nodes[j].late,
                    }),
            };
        }
        let mut song = SongPlan::new(self.song.clone(), self.loop_region);
        for cap in specs.iter().filter_map(|s| s.capture.as_ref()) {
            if !cap.takes.is_empty() {
                song.recording(cap.from, cap.until);
            }
        }

        // It moves when the sound it was drawn over is there.
        let when = |(proc, (from, to)): (u32, (u64, u64))| {
            let late = procs[proc as usize].moves_late();
            (from + late, to + late)
        };
        let mut control: Vec<(u64, u64)> = control.into_iter().map(when).collect();
        control.sort_unstable();
        let mut joined: Vec<(u64, u64)> = Vec::with_capacity(control.len());
        for (from, to) in control {
            match joined.last_mut() {
                Some(last) if from <= last.1 => last.1 = last.1.max(to),
                _ => joined.push((from, to)),
            }
        }

        // How late each thing is that a lane is read for.
        let late = |n: &NodePlan| {
            let out = n.arrival + n.spent;
            let sends: Vec<u32> = n.sends.iter().map(|s| out + s.wait).collect();
            std::iter::once(out).chain(sends)
        };
        let moved = nodes.iter().filter(|n| !n.automation.is_empty());
        let mut begins: Vec<u32> = moved.flat_map(late).collect();
        if !self.master_lanes.is_empty() {
            begins.push(master_arrival);
        }
        begins.retain(|late| *late > 0);
        begins.sort_unstable();
        begins.dedup();

        Ok(Arc::new(Program {
            listening: self.master.solo_mode != SoloMode::Sip && specs.iter().any(|s| s.solo),
            control: joined,
            begins,
            nodes,
            procs,
            forks,
            order,
            waves,
            master: self.master,
            master_lanes: self.master_lanes.clone(),
            loop_region: self.loop_region,
            monitor: self.monitor,
            click: self.click.clone(),
            click_level: self.click_level,
            master_arrival,
            prints,
            song,
            generation: self.generation,
        }))
    }
}

/// Fold the VCA chain into each node's gain, and work out what solo leaves
/// audible. Both are graph-wide, so neither is done per block.
///
/// Solo's rule: if anything is soloed, what stays audible is the soloed nodes,
/// anything **solo-isolated**, and everything downstream of those — following
/// send edges as well as routes, so soloing a track doesn't mute the reverb it
/// is feeding.
///
/// That gating applies in [`SoloMode::Sip`] only. AFL and PFL are monitor-path
/// functions — a desk's listen buttons don't touch the mix bus — so they
/// replace the monitor output and leave the mix alone, and a bounce is the
/// same whichever way the operator happens to be listening.
fn apply_solo_and_vca(
    specs: &[NodeSpec],
    nodes: &mut [NodePlan],
    ids: &[NodeId],
    mode: SoloMode,
) -> Result<(), BuildError> {
    let n = nodes.len();

    // --- VCA: gains sum in dB down the chain, and a muted master silences its
    // whole subtree. Bounded by the node count so a cycle can't hang the build.
    let mut gain_db = vec![0.0f32; n];
    let mut vca_muted = vec![false; n];
    for i in 0..n {
        let mut db = specs[i].gain_db;
        let mut muted = false;
        let mut cursor = specs[i].vca;
        let mut steps = 0;
        while let Some(master) = cursor {
            let at = ids
                .binary_search(&master)
                .map_err(|_| BuildError::DanglingVca {
                    node: specs[i].id,
                    master,
                })?;
            db += specs[at].gain_db;
            muted |= specs[at].mute;
            cursor = specs[at].vca;
            steps += 1;
            if steps > n {
                return Err(BuildError::Cycle { node: specs[i].id });
            }
        }
        gain_db[i] = db;
        vca_muted[i] = muted;
    }

    // --- Solo reachability. Only SIP touches the mix; see the note above.
    let any_solo = mode == SoloMode::Sip && specs.iter().any(|s| s.solo);
    let mut kept = vec![!any_solo; n];
    if any_solo {
        let mut stack: Vec<usize> = (0..n)
            .filter(|&i| specs[i].solo || specs[i].solo_isolate)
            .collect();
        for &i in &stack {
            kept[i] = true;
        }
        while let Some(i) = stack.pop() {
            let mut downstream = |d: u32, stack: &mut Vec<usize>| {
                let d = d as usize;
                if !kept[d] {
                    kept[d] = true;
                    stack.push(d);
                }
            };
            if let Route::Node(d) = nodes[i].route {
                downstream(d, &mut stack);
            }
            for send in &nodes[i].sends {
                downstream(send.dest, &mut stack);
            }
            for &(_, dest) in &nodes[i].feeds {
                downstream(dest, &mut stack);
            }
        }
    }

    for i in 0..n {
        // Solo is about the mix, which neither of these is in.
        let past = matches!(nodes[i].route, Route::Reference | Route::Outputs { .. });
        let kept = kept[i] || past;
        nodes[i].audible = kept && !specs[i].mute && !vca_muted[i];
        // Isolate feeds the listen bus too: in AFL/PFL the monitor bus *is*
        // where audible happens, so an isolated aux return that stayed audible
        // in SIP must stay audible here or isolate would mean nothing in two of
        // the three modes.
        nodes[i].open = !specs[i].mute && !vca_muted[i];
        nodes[i].listen = specs[i].solo || specs[i].solo_isolate;
        nodes[i].gain_db = specs[i].gain_db;
        // The chain's contribution only — the node's own fader is kept separate
        // so an automation lane can replace it and still sum with the VCA.
        nodes[i].vca_db = gain_db[i] - specs[i].gain_db;
    }
    // Listening to an instrument is listening to all of it.
    for i in 0..n {
        for (_, dest) in nodes[i].feeds.clone() {
            nodes[dest as usize].listen |= nodes[i].listen;
        }
    }
    Ok(())
}

/// Plugin-delay compensation: delay each branch so that parallel paths of
/// different latency arrive together.
///
/// Walk the topological order accumulating each node's output latency, then
/// delay every branch by the difference between its own latency and its
/// destination's arrival latency.
///
/// Each of a node's sends has a wait of its own ([`Send::wait`]), since it may go where
/// less or more is late than where the node itself goes.
///
/// What a processor is keyed by is to be of the same moment as what it works on. If it is
/// the earlier of the two it waits ([`ProcPlan::key_wait`]); if it is the later, the sound
/// does, before the first effect ([`NodePlan::hold`]). Where the key comes round from the
/// node itself (`keys` has not the pair) neither can, and it is a block late.
///
/// Returns how late the master sum runs.
fn apply_pdc(
    nodes: &mut [NodePlan],
    procs: &mut [ProcPlan],
    forks: &mut [ForkPlan],
    order: &[u32],
    keys: &[(u32, u32)],
) -> u32 {
    let n = nodes.len();
    if n == 0 {
        return 0;
    }

    // Sources first: a node's output latency is its input's plus its own chain,
    // and it raises its destination's input latency to the worst of the
    // branches arriving there.
    let mut input = vec![0u32; n];
    let mut out = vec![0u32; n];
    let mut master_in = 0u32;
    for &i in order {
        let i = i as usize;
        // After its instrument.
        let plays = |s: &Step| matches!(s, Step::Run { k }
            if procs[nodes[i].chain[*k as usize] as usize].plays);
        let first = nodes[i].steps.iter().rposition(plays).map_or(0, |at| at as u32 + 1);
        let node = &mut nodes[i];
        node.hold = (first, 0);
        out[i] = fork::time(&node.steps, &node.chain, procs, forks, input[i], node.hold);
        // Those of its processors whose key is there before it, and when that is.
        let keyed: Vec<(usize, u32)> = (node.chain.iter().map(|p| *p as usize))
            .filter_map(|p| Some((p, procs[p].sidechain?)))
            .filter(|(_, from)| keys.contains(&(*from, i as u32)))
            .map(|(p, from)| (p, out[from as usize]))
            .collect();
        let too_late = |(p, key): &(usize, u32)| match procs[*p].plays || procs[*p].bypass {
            true => 0,
            false => key.saturating_sub(procs[*p].late),
        };
        node.hold.1 = keyed.iter().map(too_late).max().unwrap_or(0);
        if node.hold.1 > 0 {
            out[i] = fork::time(&node.steps, &node.chain, procs, forks, input[i], node.hold);
        }
        for (p, key) in keyed {
            procs[p].key_wait = procs[p].late.saturating_sub(key);
        }
        node.spent = out[i] - input[i];
        for s in &nodes[i].sends {
            input[s.dest as usize] = input[s.dest as usize].max(out[i]);
        }
        // What an instrument puts out elsewhere has only the instrument behind it.
        if let Some(gives) = nodes[i].gives.map(|p| &procs[p as usize]) {
            let late = if gives.bypass { 0 } else { gives.latency };
            for &(_, dest) in &nodes[i].feeds {
                input[dest as usize] = input[dest as usize].max(late);
            }
        }
        match nodes[i].route {
            Route::Master => master_in = master_in.max(out[i]),
            Route::Node(d) => input[d as usize] = input[d as usize].max(out[i]),
            // It waits for the mix, and not the mix for it.
            Route::Reference | Route::Outputs { .. } | Route::None => {}
        }
    }

    let global_max = master_in.max(out.iter().copied().max().unwrap_or(0));
    for i in 0..n {
        let target = match nodes[i].route {
            Route::Master | Route::Reference | Route::Outputs { .. } => master_in,
            Route::Node(d) => input[d as usize],
            Route::None => out[i],
        };
        nodes[i].delay = target.saturating_sub(out[i]);
        nodes[i].late = out[i].max(target);
        nodes[i].arrival = input[i];
        // Every node is sized to the graph's worst case, not its own, so that
        // an unrelated latency change elsewhere doesn't force this node's cell
        // to be rebuilt (which would drop its delay tail on the floor).
        nodes[i].delay_capacity = global_max;
        let NodePlan { sends, lines, delay, .. } = &mut nodes[i];
        for s in sends {
            s.wait = input[s.dest as usize].saturating_sub(out[i]);
            match s.pre {
                true => lines.pre |= s.wait > 0,
                false => lines.out |= s.wait != *delay,
            }
        }
    }
    for p in procs.iter().filter(|p| p.key_wait > 0) {
        let Some(from) = p.sidechain else { continue };
        let lines = &mut nodes[from as usize].lines;
        match p.hears {
            true => lines.said = true,
            false => lines.out = true,
        }
    }
    // For the same reason. No part waits for longer than its whole chain takes.
    forks.iter_mut().for_each(|f| f.capacity = global_max);
    master_in
}

/// Tell every node who listens to its notes, and find which nodes had better
/// come before which, being what something on the other is keyed by.
/// Where the second feeds the first they cannot, and are left out.
fn listening(nodes: &mut [NodePlan], procs: &[ProcPlan]) -> Vec<(u32, u32)> {
    let mut pairs = Vec::new();
    for to in 0..nodes.len() {
        for k in 0..nodes[to].chain.len() {
            let p = nodes[to].chain[k];
            let Some(from) = procs[p as usize].sidechain else {
                continue;
            };
            if procs[p as usize].hears {
                nodes[from as usize].listeners.push(p);
            }
            if from as usize != to
                && !pairs.contains(&(from, to as u32))
                && !feeds(nodes, &pairs, to as u32, from) {
                pairs.push((from, to as u32));
            }
        }
    }
    pairs
}

/// Whether what `from` puts out reaches `to`, or it has to come first anyway.
fn feeds(nodes: &[NodePlan], pairs: &[(u32, u32)], from: u32, to: u32) -> bool {
    let mut been = vec![false; nodes.len()];
    let mut next = vec![from];
    while let Some(at) = next.pop() {
        if at == to {
            return true;
        }
        if std::mem::replace(&mut been[at as usize], true) {
            continue;
        }
        let node = &nodes[at as usize];
        if let Route::Node(dest) = node.route {
            next.push(dest);
        }
        next.extend(node.sends.iter().map(|s| s.dest));
        next.extend(node.feeds.iter().map(|f| f.1));
        next.extend(pairs.iter().filter(|p| p.0 == at).map(|p| p.1));
    }
    false
}

/// Topological order over the signal graph, so a node always renders before
/// anything it feeds. And, for each of `pairs`, the first before the second:
/// they are known to close no circle.
///
/// **Sends are edges too.** A pre-fader send writes into its destination's bus,
/// so if the destination has already rendered this block the signal arrives a
/// block late — an audible flam on an aux return. Including send edges in the
/// order is what prevents that, and it is why this is a general DAG sort rather
/// than the walk-to-the-root that out-degree-one routing alone would allow.
///
/// Kahn's algorithm, so a cycle falls out as "some nodes never reached
/// in-degree zero" rather than needing separate detection. Iterative, because a
/// deep bus tree should not be able to overflow the stack.
fn topo_order(nodes: &[NodePlan], pairs: &[(u32, u32)]) -> Result<Vec<u32>, BuildError> {
    let n = nodes.len();
    let mut indegree = vec![0u32; n];
    let mut out: Vec<Vec<u32>> = vec![Vec::new(); n];

    for i in 0..n {
        if let Route::Node(dest) = nodes[i].route {
            out[i].push(dest);
            indegree[dest as usize] += 1;
        }
        for s in &nodes[i].sends {
            out[i].push(s.dest);
            indegree[s.dest as usize] += 1;
        }
        for &(_, dest) in &nodes[i].feeds {
            out[i].push(dest);
            indegree[dest as usize] += 1;
        }
    }
    for &(from, to) in pairs {
        out[from as usize].push(to);
        indegree[to as usize] += 1;
    }

    let mut order: Vec<u32> = (0..n as u32)
        .filter(|&i| indegree[i as usize] == 0)
        .collect();
    let mut at = 0;
    while at < order.len() {
        let i = order[at] as usize;
        at += 1;
        for &dest in &out[i] {
            let dest = dest as usize;
            indegree[dest] -= 1;
            if indegree[dest] == 0 {
                order.push(dest as u32);
            }
        }
    }

    if order.len() == n {
        Ok(order)
    } else {
        // Whatever never reached zero is in, or downstream of, the cycle.
        let stuck = (0..n).find(|&i| indegree[i] > 0).unwrap_or(0);
        Err(BuildError::Cycle {
            node: nodes[stuck].id,
        })
    }
}

/// The order in waves: a node is in the one after the last of those before it that it has
/// anything to do with. Which of two comes first stays as it was wherever it matters, also
/// where a node is keyed by one that comes after it, and hears what that did a block ago.
fn in_waves(
    nodes: &[NodePlan],
    procs: &[ProcPlan],
    mut order: Vec<u32>,
) -> (Vec<u32>, Vec<Range<usize>>) {
    let mut with: Vec<Vec<u32>> = vec![Vec::new(); nodes.len()];
    let mut both = |a: u32, b: u32| {
        with[a as usize].push(b);
        with[b as usize].push(a);
    };
    for (i, node) in nodes.iter().enumerate() {
        let i = i as u32;
        if let Route::Node(dest) = node.route {
            both(i, dest);
        }
        node.sends.iter().for_each(|s| both(i, s.dest));
        node.feeds.iter().for_each(|f| both(i, f.1));
        let keys = node.chain.iter().filter_map(|&p| procs[p as usize].sidechain);
        keys.for_each(|from| both(i, from));
    }
    // 0 until it has one.
    let mut wave = vec![0u32; nodes.len()];
    for &i in &order {
        let last = with[i as usize].iter().filter(|o| **o != i).map(|&o| wave[o as usize]).max();
        wave[i as usize] = 1 + last.unwrap_or(0);
    }
    order.sort_by_key(|&i| wave[i as usize]);
    let mut waves: Vec<Range<usize>> = Vec::new();
    for (k, &i) in order.iter().enumerate() {
        match waves.last_mut() {
            Some(last) if wave[order[last.start] as usize] == wave[i as usize] => last.end = k + 1,
            _ => waves.push(k..k + 1),
        }
    }
    (order, waves)
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_sounds_before_a_place_is_what_its_events_say_from_the_start() {
        use super::{Event, NodeId, NodeSpec, NoteEvent, ProgramBuilder};
        // Three keys at a time, some of them let go where others begin, and a
        // wheel moved between.
        let event = |k: usize| {
            let (at, pitch) = ((k as u64 / 3) * 10, (k * 7 % 128) as u8);
            let ev = match k % 5 {
                0 | 2 => NoteEvent::On {
                    frame: 0,
                    pitch,
                    velocity: 0.8,
                    channel: 0,
                },
                4 => NoteEvent::PitchBend { frame: 0, value: 9, channel: 0 },
                _ => NoteEvent::Off {
                    frame: 0,
                    pitch: pitch.wrapping_sub(7) & 127,
                    channel: 0,
                },
            };
            Event { at, ev }
        };
        for many in [0, 1, 63, 64, 65, 128, 300] {
            let events: Vec<Event> = (0..many).map(event).collect();
            let mut b = ProgramBuilder::new(1);
            b.node(NodeSpec::new(NodeId(1)).events(events.clone()));
            let program = b.build().unwrap();
            let node = &program.nodes()[0];
            assert_eq!(node.events[..], events);
            for at in 0..many as u64 * 4 + 20 {
                let mut want = Keys::default();
                for e in events.iter().filter(|e| e.at < at) {
                    match e.ev {
                        NoteEvent::On { pitch, channel, .. } => want.press(channel, pitch),
                        NoteEvent::Off { pitch, channel, .. } => {
                            want.lift(channel, pitch);
                        }
                        _ => {}
                    }
                }
                assert_eq!(node.held_before(at), want, "{at} of {many}");
            }
        }
    }

    #[test]
    fn a_lane_holds_still_only_where_nothing_in_it_moves() {
        use super::{fill, standing, still, AutoPoint, GRID};
        let at = |at: u64, value: f64| AutoPoint { at, value };
        // Flat to 1000, a ramp to 2000, flat to 3000, a step there.
        let lane = [at(0, 1.0), at(1_000, 1.0), at(2_000, 5.0), at(3_000, 5.0), at(3_000 + 1, 9.0)];
        assert_eq!(standing(&lane, 0, 1_000), Some(1.0), "up to the corner the ramp leaves from");
        assert_eq!(standing(&lane, 0, 1_001), None, "and not a sample into it");
        assert_eq!(standing(&lane, 1_500, 1_600), None);
        assert_eq!(standing(&lane, 2_000, 3_000), Some(5.0));
        assert_eq!(standing(&lane, 2_500, 3_001), None, "a step is a move");
        assert_eq!(standing(&lane, 4_000, 9_000), Some(9.0), "after the last corner");
        let late = [at(500, 2.0), at(600, 3.0)];
        assert_eq!(standing(&late, 0, 500), Some(2.0), "before the first corner");
        assert_eq!(standing(&late, 0, 501), None);
        assert_eq!(standing(&[], 0, 10), None);

        // And where it says so, that is what a row of it would have held.
        let double = |v: f64| v as f32 * 2.0;
        for (playhead, n) in [(0u64, 256usize), (37, 100), (2_048, 512), (4_000, 64), (900, 300), (2_990, 64)] {
            let mut row = vec![0.0f32; n];
            fill(&lane, playhead, true, &mut row, double);
            match still(&lane, playhead, true, n, double) {
                Some(v) => assert!(row.iter().all(|x| *x == v), "{playhead}+{n}: {v} against {row:?}"),
                None => assert!(
                    row.iter().any(|x| *x != row[0]) || playhead % GRID != 0 || n as u64 % GRID != 0,
                    "{playhead}+{n} moves nowhere and was not found still"
                ),
            }
        }
        assert_eq!(still(&lane, 1_500, false, 64, double), Some(6.0), "stopped, a lane is one value");
        assert_eq!(still(&lane, 0, true, 0, double), None);
    }


    use super::*;

    fn n(id: u64) -> NodeSpec {
        NodeSpec::new(NodeId(id))
    }

    fn ids_in_order(p: &Program) -> Vec<u64> {
        p.order()
            .iter()
            .map(|&k| p.nodes()[k as usize].id.0)
            .collect()
    }

    #[test]
    fn storage_is_id_sorted_regardless_of_insertion_order() {
        let p = ProgramBuilder::new(1)
            .node(n(30))
            .node(n(10))
            .node(n(20))
            .build()
            .unwrap();
        assert_eq!(
            p.nodes().iter().map(|n| n.id.0).collect::<Vec<_>>(),
            vec![10, 20, 30],
            "reconcile is a merge join; storage MUST be sorted by id"
        );
    }

    #[test]
    fn a_source_renders_before_the_bus_it_feeds() {
        let p = ProgramBuilder::new(1)
            .node(n(100)) // the bus, declared first on purpose
            .node(n(1).into_node(NodeId(100)))
            .node(n(2).into_node(NodeId(100)))
            .build()
            .unwrap();
        let order = ids_in_order(&p);
        let pos = |id: u64| order.iter().position(|&k| k == id).unwrap();
        assert!(pos(1) < pos(100));
        assert!(pos(2) < pos(100));
    }

    #[test]
    fn a_chain_of_buses_orders_all_the_way_down() {
        // 1 -> 2 -> 3 -> master, declared in the least helpful order.
        let p = ProgramBuilder::new(1)
            .node(n(3))
            .node(n(1).into_node(NodeId(2)))
            .node(n(2).into_node(NodeId(3)))
            .build()
            .unwrap();
        assert_eq!(ids_in_order(&p), vec![1, 2, 3]);
    }

    #[test]
    fn a_routing_cycle_is_rejected_at_build_time() {
        let e = ProgramBuilder::new(1)
            .node(n(1).into_node(NodeId(2)))
            .node(n(2).into_node(NodeId(1)))
            .build()
            .unwrap_err();
        assert!(matches!(e, BuildError::Cycle { .. }));
    }

    #[test]
    fn a_node_routed_to_itself_is_a_cycle() {
        let e = ProgramBuilder::new(1)
            .node(n(1).into_node(NodeId(1)))
            .build()
            .unwrap_err();
        assert!(matches!(e, BuildError::Cycle { .. }));
    }

    #[test]
    fn dangling_references_are_build_errors_not_runtime_surprises() {
        assert_eq!(
            ProgramBuilder::new(1)
                .node(n(1).into_node(NodeId(99)))
                .build()
                .unwrap_err(),
            BuildError::DanglingRoute {
                node: NodeId(1),
                dest: NodeId(99)
            }
        );
        assert_eq!(
            ProgramBuilder::new(1)
                .node(n(1).chain([ProcId(7)]))
                .build()
                .unwrap_err(),
            BuildError::DanglingProc {
                node: NodeId(1),
                proc: ProcId(7)
            }
        );
    }

    #[test]
    fn duplicate_ids_are_rejected_because_continuity_is_keyed_by_id() {
        let e = ProgramBuilder::new(1)
            .node(n(5))
            .node(n(5))
            .build()
            .unwrap_err();
        assert!(matches!(e, BuildError::DuplicateId(_)));
    }

    #[test]
    fn chains_resolve_to_indices_in_the_sorted_proc_array() {
        let p = ProgramBuilder::new(1)
            .proc(ProcSpec::new(ProcId(50)))
            .proc(ProcSpec::new(ProcId(20)))
            .node(n(1).chain([ProcId(50), ProcId(20)]))
            .build()
            .unwrap();
        // procs sort to [20, 50]; the chain keeps its RUN order, as indices.
        assert_eq!(p.nodes()[0].chain, vec![1, 0]);
        assert_eq!(p.procs()[0].id, ProcId(20));
    }

    #[test]
    fn unsorted_events_are_rejected_rather_than_silently_dropped() {
        let e = ProgramBuilder::new(1)
            .node(n(1).events([
                Event {
                    at: 100,
                    ev: NoteEvent::Off {
                        frame: 0,
                        pitch: 60,
                        channel: 0,
                    },
                },
                Event {
                    at: 10,
                    ev: NoteEvent::Off {
                        frame: 0,
                        pitch: 60,
                        channel: 0,
                    },
                },
            ]))
            .build()
            .unwrap_err();
        assert_eq!(e, BuildError::UnsortedEvents(NodeId(1)));
    }
}
