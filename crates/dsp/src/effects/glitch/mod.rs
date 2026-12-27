//! **Glitch**: what is played, cut into slices on the beat, and something done
//! to each: turned round, repeated, slowed to a stop, crushed, silenced.
//!
//! * **Where the cuts are** ([`grid`]) and what is done to each slice are worked
//!   out from where the song is and a seed, and from nothing that happened
//!   before: a song plays the same every time, a render is what was heard, and
//!   it does not matter where either of them began.
//! * **How a slice sounds** ([`voice`]) is a head on a ring of what was played
//!   ([`past`]). A slice can only be turned round once it is over, so a reverse
//!   is of the one just finished. Nothing is ever waited for: there is no
//!   latency.
//! * **What is done** ([`treat`]) is chosen by lot, with a weight for each, or
//!   drawn by hand, a step at a time ([`pattern`]).
//! * **What moves by itself** ([`moves`]) can move the chopping as well as
//!   everything else.
//!
//! What this file does is keep time. Every [`TICK`] samples, counted from the
//! beginning of the song and not from the beginning of a block, it looks far
//! enough ahead to know the next cut before the fade into it must begin. Two
//! voices are enough: the slice that is playing, and the one that is coming.

pub(crate) mod beat;
pub(crate) mod board;
mod cut;
mod grid;
pub mod moves;
pub mod params;
pub(crate) mod past;
pub mod pattern;
mod presets;
pub mod treat;
mod voice;

use std::sync::Arc;

use applause_plugin::{
    Inbox, NoteEvent, ParamInfo, Plugin, PluginKind, SongPosition, TakesState, Watch,
};

use self::beat::Beats;
use self::board::Board;
use self::grid::{Grid, Place, Slice};
use self::moves::{Dest, Moves};
use self::params::param as p;
use self::past::Past;
use self::pattern::Pattern;
use self::treat::Kind;
use self::voice::{corner, tone_hz, Set, Tone, Voice};
use super::common::{db2lin, ease, Glide, Pace, GLIDE};
use crate::shelf::Preset;

pub use self::grid::{chop_beats, chop_name};
pub use self::voice::{bent, interval, repeat_at, repeats};

/// Samples between one look at what is coming and the next.
const TICK: i64 = 32;
/// How late a hand, or a host that says things a block at a time, may be and
/// still have meant the slice that has just begun. In seconds.
const LATE: f64 = 0.025;
/// How many places in a block the song may be said to be at.
const MARKS: usize = 16;

/// What a reading of the [`Watch`] has in it, in order.
pub mod told {
    /// Where the song is, in quarter notes.
    pub const BEAT: usize = 0;
    /// The slice that is playing: when it began and how long it is, in quarter
    /// notes, what is done to it and how much.
    pub const FROM: usize = 1;
    pub const LONG: usize = 2;
    pub const KIND: usize = 3;
    pub const AMOUNT: usize = 4;
    /// The loudest there was since the last reading, coming in and going out.
    pub const IN: usize = 5;
    pub const OUT: usize = 6;
    /// 1 for a slice that is held, 2 for one turned round, 4 with the song
    /// playing.
    pub const FLAGS: usize = 7;
    /// How it is chopped, with everything that moves that.
    pub const CHOP: usize = 8;
    pub const LFO: usize = 9;
    pub const LANE: usize = 10;
    pub const LANE_STEP: usize = 11;
    pub const FOLLOWER: usize = 12;
    /// The step of the pattern.
    pub const STEP: usize = 13;
    /// The bar: where it began and how long it is, in quarter notes.
    pub const BAR: usize = 14;
    pub const BAR_LONG: usize = 15;
    pub const WIDTH: usize = 16;
}

/// Where a pattern is left for the audio thread.
#[derive(Default)]
struct Desk(Inbox<Pattern>);

impl TakesState for Desk {
    fn put_state(&self, state: Option<&[u8]>) {
        let pattern = state.and_then(Pattern::from_bytes).unwrap_or_default();
        self.0.put(Box::new(pattern));
    }
}

/// The slice that is playing.
#[derive(Clone, Copy)]
struct Playing {
    slice: Slice,
    /// When it began, and its place on the tape.
    at: i64,
    first: i64,
    /// Samples it is long.
    len: i64,
    /// It lasts until something ends it.
    open: bool,
}

/// The slice that is coming.
#[derive(Clone, Copy)]
struct Coming {
    slice: Slice,
    /// When it is to be all there, how far into it that is, and when the fade
    /// into it begins.
    at: i64,
    into: i64,
    from: i64,
    len: i64,
    open: bool,
}

/// How the one voice gives way to the other.
#[derive(Clone, Copy, Default)]
struct Fade {
    /// Samples it takes, and how many of them are left; none when it is over.
    over: i64,
    left: i64,
}

impl Fade {
    /// The next sample's place in it.
    #[inline]
    fn next(&mut self) -> f32 {
        self.left -= 1;
        ease((self.over - self.left) as f32 / (self.over + 1) as f32)
    }
}

pub struct Glitch {
    rate: f32,
    board: Board,
    pattern: Box<Pattern>,
    desk: Arc<Desk>,
    beats: Beats,
    past: Past,
    moves: Moves,
    voices: [Voice; 2],
    /// Which of them is, or will be, all that is heard.
    cur: usize,
    fade: Fade,
    /// What is left of a fade that was cut short, dying away.
    mend: [f32; 2],
    mending: Fade,
    last: [f32; 2],
    /// Samples there have been.
    time: i64,
    song: [Option<SongPosition>; MARKS],
    now: Playing,
    next: Option<Coming>,
    /// The first place that has not been looked at.
    seek: Option<Place>,
    /// Something was turned that may change the slice that has just begun.
    turned: bool,
    /// The tape being held: its first frame and its length.
    held: Option<(i64, i64)>,
    /// When the LFO that keeps its own time was last moved on.
    ticked: i64,
    side: Vec<f32>,
    sided: usize,
    /// The loudest since the last tick, of what is followed.
    loud: f32,
    /// What a hit has to stand out from, and when there may be another.
    floor: f32,
    rest: i64,
    pace: Pace,
    mix: Glide,
    output: Glide,
    tone: Tone,
    /// Where the tone knob has got to.
    toned: f32,
    /// Samples since there was anything to hear, coming in and going out.
    quiet: [i64; 2],
    /// How many of the last on the tape are silent.
    blank: i64,
    /// There is nothing on the tape at all.
    asleep: bool,
    watch: Arc<Watch>,
    row: [f32; told::WIDTH],
    peaks: [f32; 2],
    since: i64,
}

impl Glitch {
    pub fn new() -> Self {
        let slice = Slice {
            beat: 0.0,
            beats: 4.0,
            kind: Kind::Nothing,
            amount: 0.0,
            key: 0,
        };
        let mut g = Self {
            rate: 48_000.0,
            board: Board::new(params::infos()),
            pattern: Box::default(),
            desk: Arc::default(),
            beats: Beats::new(48_000.0),
            past: Past::new(),
            moves: Moves::new(),
            voices: [Voice::new(), Voice::new()],
            cur: 0,
            fade: Fade::default(),
            mend: [0.0; 2],
            mending: Fade::default(),
            last: [0.0; 2],
            time: 0,
            song: [None; MARKS],
            now: Playing {
                slice,
                at: 0,
                first: 0,
                len: 1,
                open: true,
            },
            next: None,
            seek: None,
            turned: true,
            held: None,
            ticked: 0,
            side: Vec::new(),
            sided: 0,
            loud: 0.0,
            floor: 0.0,
            rest: 0,
            pace: Pace::default(),
            mix: Glide::at(1.0),
            output: Glide::at(1.0),
            tone: Tone::default(),
            toned: 0.0,
            quiet: [0; 2],
            blank: 0,
            asleep: true,
            watch: Watch::new(told::WIDTH),
            row: [0.0; told::WIDTH],
            peaks: [0.0; 2],
            since: 0,
        };
        g.moves.lane = g.pattern.lane;
        g.aim();
        g
    }

    fn put(&mut self, id: u32, value: f32) {
        if self.board.set(id, value) {
            self.aim();
            self.turned |= !matches!(id, p::MIX | p::OUTPUT | p::TONE | p::CLOCK | p::TEMPO);
        }
    }

    fn aim(&mut self) {
        let over = self.pace.over();
        self.output.go(db2lin(self.board.get(p::OUTPUT)), over);
        self.moves.set(&self.board, self.rate, TICK as f32);
        if !self.moves.any(Dest::Mix) {
            self.mix.go(self.board.get(p::MIX), over);
        }
    }

    fn grid(&self) -> Grid<'_> {
        self.grid_of(&self.beats)
    }

    fn grid_of<'a>(&'a self, beats: &'a Beats) -> Grid<'a> {
        Grid {
            board: &self.board,
            beats,
            moves: &self.moves,
            pattern: &self.pattern,
            now: self.time,
            rate: f64::from(self.rate),
            longest: self.past.len() as f64 * 0.44,
        }
    }

    fn smooth(&self) -> i64 {
        (self.board.get(p::SMOOTH) * 0.001 * self.rate) as i64
    }

    /// Everything about how `slice` is to sound.
    fn set_for(&self, slice: &Slice, len: i64) -> Set {
        let b = &self.board;
        let grid = self.grid();
        let moved = |id: u32, to: Dest, low: f32, high: f32| {
            (b.get(id) + grid.moved_for(to, slice)).clamp(low, high)
        };
        let flip = b.is(p::REVERSE_ALL);
        let plain = slice.kind == Kind::Nothing && !flip && self.held.is_none();
        let pitch = moved(p::PITCH, Dest::Pitch, -36.0, 36.0);
        let sweep = grid.moved_for(Dest::Filter, slice).exp2();
        Set {
            kind: slice.kind,
            amount: slice.amount,
            flip,
            held: self.held,
            len,
            smooth: self.smooth(),
            start: moved(p::START, Dest::Start, 0.0, 1.0),
            speed: if plain {
                1.0
            } else {
                f64::from(pitch / 12.0).exp2()
            },
            fade_in: b.get(p::FADE_IN),
            fade_out: b.get(p::FADE_OUT),
            curve: b.get(p::CURVE),
            length: moved(p::LENGTH, Dest::Length, 0.05, 1.0),
            pan: moved(p::PAN, Dest::Pan, -1.0, 1.0),
            repeats: moved(p::REPEATS, Dest::Repeats, 2.0, 32.0).round(),
            pace: b.get(p::PACE),
            repeat_pitch: b.get(p::REPEAT_PITCH),
            repeat_fade: b.get(p::REPEAT_FADE),
            tape_curve: b.get(p::TAPE_CURVE),
            spin: b.get(p::SPIN),
            interval: b.get(p::INTERVAL),
            intervals: b.pick(p::INTERVALS),
            gates: b.get(p::GATES),
            duty: b.get(p::DUTY),
            bits: b.get(p::BITS),
            rate: b.get(p::RATE),
            filter: b.pick(p::FILTER),
            filter_freq: (b.get(p::FILTER_FREQ) * sweep).clamp(20.0, 20_000.0),
            sweep: b.get(p::SWEEP),
            resonance: b.get(p::RESONANCE),
            comb: b.get(p::COMB_TIME),
            comb_feedback: b.get(p::COMB_FEEDBACK),
            pan_width: b.get(p::PAN_WIDTH),
            reach: b.get(p::REACH),
        }
    }

    /// Give the sound to `slice`, `into` samples in, over the next `over`
    /// samples. None of them, and it is all there at once.
    fn begin(&mut self, slice: Slice, into: i64, len: i64, over: i64, open: bool) {
        let set = self.set_for(&slice, len);
        let here = self.past.end();
        self.now = Playing {
            slice,
            at: self.time - into,
            first: here - into,
            len,
            open,
        };
        let old = self.cur;
        let both = self.voices[old].is_plain() && set.is_plain();
        if self.fade.left > 0 && !both {
            // There is no third voice for what was still fading: what is
            // missing of it at this moment dies away.
            self.mending = Fade {
                over: over.max(1),
                left: over.max(1),
            };
        }
        self.cur = 1 - old;
        self.voices[self.cur].begin(into, here, set, &self.past);
        let over = if both { 0 } else { over };
        self.fade = Fade { over, left: over };
    }

    /// Whatever moves without there being a new slice.
    fn glide(&mut self) {
        let grid = self.grid();
        let here = Slice {
            beat: self.beats.beat_at(self.time),
            ..self.now.slice
        };
        let mix = self.board.get(p::MIX) + grid.moved_for(Dest::Mix, &here);
        let tone = self.board.get(p::TONE) + grid.moved_for(Dest::Tone, &here);
        if self.moves.any(Dest::Mix) {
            self.mix.go(mix.clamp(0.0, 1.0), TICK as u32);
        }
        let was = self.toned;
        let most = 2.0 * TICK as f32 / (GLIDE * self.rate);
        self.toned += (tone.clamp(-1.0, 1.0) - was).clamp(-most, most);
        let on = self.toned != 0.0 || was != 0.0;
        if on || self.tone.on {
            let g = |t: f32| tone_hz(t).map(|hz| corner(hz, self.rate));
            let (from, to) = (g(was), g(self.toned));
            self.tone = Tone {
                on,
                g: from,
                step: [0, 1].map(|k| (to[k] - from[k]) / TICK as f32),
                since: 0,
            };
        }
    }

    /// Whether what goes by now is to be kept. It always is, but for a slice
    /// that is held for longer than the tape is, which it would run over.
    fn rolls(&self, n: usize) -> bool {
        let [now, old] = [self.cur, 1 - self.cur].map(|k| self.voices[k].held());
        let (Some((first, _)), true) = (now, self.fade.left == 0 || old.is_some()) else {
            return true;
        };
        let len = self.past.len();
        self.past.end() + n as i64 - len < first - len / 16
    }

    /// The next samples, no more than [`TICK`] of them, in all of which the
    /// same slices play.
    fn sound(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let here = self.past.end();
        let rolling = self.rolls(n);
        if rolling {
            self.past.write(l, r);
        }
        let newest = here - !rolling as i64;
        let tone = self.tone;
        let mut room = [[0.0f32; 2]; TICK as usize];
        let wet = &mut room[..n];
        let [now, old] = match self.voices.each_mut() {
            [a, b] if self.cur == 0 => [a, b],
            [a, b] => [b, a],
        };
        if now.is_plain() {
            // What is coming in, to the bit.
            for (w, (l, r)) in wet.iter_mut().zip(l.iter().zip(r.iter())) {
                *w = [*l, *r];
            }
            now.skip(n);
        } else {
            now.run(&self.past, newest, rolling, tone, wet);
        }
        if self.fade.left > 0 {
            let mut room = [[0.0f32; 2]; TICK as usize];
            let was = &mut room[..n];
            old.run(&self.past, newest, rolling, tone, was);
            for (w, was) in wet.iter_mut().zip(was) {
                if self.fade.left == 0 {
                    break;
                }
                let f = self.fade.next();
                *w = [0, 1].map(|s| was[s] + (w[s] - was[s]) * f);
            }
        }
        if self.mending.left > 0 {
            if self.mending.left == self.mending.over {
                self.mend = [0, 1].map(|s| self.last[s] - wet[0][s]);
            }
            for w in wet.iter_mut() {
                if self.mending.left == 0 {
                    break;
                }
                let f = 1.0 - self.mending.next();
                *w = [0, 1].map(|s| w[s] + self.mend[s] * f);
            }
        }
        self.last = wet[n - 1];
        self.tone.since = (self.tone.since + n).min(TICK as usize);
        self.finish(l, r, &room, rolling);
    }

    /// Mix what was made with what came in, and take note of how loud both are.
    fn finish(&mut self, l: &mut [f32], r: &mut [f32], wet: &[[f32; 2]], rolling: bool) {
        let (mut went_in, mut came_out) = (0.0f32, 0.0f32);
        for ((l, r), w) in l.iter_mut().zip(r.iter_mut()).zip(wet) {
            let (mix, output) = (self.mix.next(), self.output.next());
            went_in = went_in.max(l.abs()).max(r.abs());
            *l = (*l + (w[0] - *l) * mix) * output;
            *r = (*r + (w[1] - *r) * mix) * output;
            came_out = came_out.max(l.abs()).max(r.abs());
        }
        let n = l.len() as i64;
        let count = |was: i64, peak: f32, least: f32| if peak > least { 0 } else { was + n };
        self.quiet[0] = count(self.quiet[0], went_in, 1e-6);
        self.quiet[1] = count(self.quiet[1], came_out, 1e-6);
        if rolling {
            self.blank = count(self.blank, went_in, 0.0);
        }
        self.peaks = [self.peaks[0].max(went_in), self.peaks[1].max(came_out)];
        if !self.follows_aside() {
            self.loud = self.loud.max(went_in);
        }
        if self.blank > self.past.len() && self.held.is_none() {
            self.sleep();
        }
    }

    /// There is nothing on the tape, and nothing to do until there is.
    fn sleep(&mut self) {
        self.asleep = true;
        self.now.open = true;
        self.next = None;
        self.moves.forget();
        (self.floor, self.loud) = (0.0, 0.0);
        (self.fade.left, self.mending.left) = (0, 0);
        self.last = [0.0; 2];
    }

    /// The first sound after there was none is on this very sample. What is
    /// played from here on is what would have been, had it been awake.
    fn wake(&mut self) {
        self.catch_up();
        self.settle(i64::MAX, true);
        self.asleep = false;
        self.blank = 0;
    }

    /// `n` samples go by without a sound.
    fn doze(&mut self, n: usize) {
        self.mix.skip(n as u32);
        self.output.skip(n as u32);
        self.time += n as i64;
        self.since += n as i64;
        self.quiet = self.quiet.map(|q| q + n as i64);
    }

    /// Tell an editor how things are, some 125 times a second. What stands
    /// still is told again as it was.
    fn tell(&mut self) {
        let every = (self.rate / 125.0) as i64 / TICK * TICK;
        if self.since < every.max(TICK) {
            return;
        }
        self.since = 0;
        let peaks = std::mem::take(&mut self.peaks);
        if !self.watch.on() {
            return;
        }
        let silent = self.quiet.iter().all(|q| *q as f32 > self.rate);
        if !silent || self.row[told::BAR_LONG] == 0.0 {
            self.row = self.reading(peaks);
        }
        self.row[told::IN] = peaks[0];
        self.row[told::OUT] = peaks[1];
        self.watch.tell(&self.row);
    }

    fn reading(&self, peaks: [f32; 2]) -> [f32; told::WIDTH] {
        let beat = self.beats.beat_at(self.time);
        let bar = self.beats.bar_at(beat);
        let grid = self.grid();
        let slice = &self.now.slice;
        let here = Slice { beat, ..*slice };
        let (step, lane) = self.moves.lane(beat);
        let flags = self.held.is_some() as u8
            + 2 * self.board.is(p::REVERSE_ALL) as u8
            + 4 * self.beats.playing() as u8;
        let chop = self.board.get(p::CHOP) + grid.moved_for(Dest::Chop, &here);
        [
            beat as f32,
            slice.beat as f32,
            slice.beats as f32,
            f32::from(slice.kind as u8),
            slice.amount,
            peaks[0],
            peaks[1],
            f32::from(flags),
            chop.clamp(0.0, params::CHOPS),
            self.moves.lfo(beat, 0.0),
            lane,
            step as f32,
            self.moves.follower(),
            grid.step_at(beat) as f32,
            bar.start as f32,
            bar.long as f32,
        ]
    }

    /// Whether it goes by the side-chain and not by the sound: asked to, and
    /// with one to go by.
    fn follows_aside(&self) -> bool {
        self.board.pick(p::FOLLOWS) == 1 && self.sided > 0
    }

    /// The loudest of the side-chain in these samples, if it goes by that.
    fn overhear(&mut self, from: usize, n: usize) {
        if self.follows_aside() {
            let side = &self.side[..self.sided];
            let side = &side[from.min(side.len())..(from + n).min(side.len())];
            self.loud = side.iter().fold(self.loud, |m, x| m.max(x.abs()));
        }
    }
}

impl Default for Glitch {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Glitch {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Glitch"
    }

    fn prepare(&mut self, rate: f32, block: usize) {
        self.rate = rate.max(8_000.0);
        self.beats = Beats::new(f64::from(self.rate));
        self.past.prepare(self.rate);
        self.voices.iter_mut().for_each(|v| v.prepare(self.rate));
        self.side = vec![0.0; block.max(512)];
        self.pace.prepare(self.rate);
        (self.time, self.ticked, self.rest, self.since) = (0, 0, 0, 0);
        (self.held, self.seek, self.song) = (None, None, [None; MARKS]);
        (self.quiet, self.blank, self.toned) = ([0; 2], 0, 0.0);
        self.tone = Tone::default();
        self.row = [0.0; told::WIDTH];
        self.aim();
        self.sleep();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        if self.desk.0.take(&mut self.pattern) {
            self.moves.lane = self.pattern.lane;
            self.turned = true;
        }
        let song = std::mem::replace(&mut self.song, [None; MARKS]);
        let itself = self.board.pick(p::CLOCK) == 1;
        let mut song = song.iter().flatten().filter(|_| !itself).peekable();
        if itself {
            let tempo = f64::from(self.board.get(p::TEMPO));
            let moved = self.beats.alone(self.time, tempo);
            self.heard(moved);
        }
        let mut done = 0;
        while done < n {
            while let Some(position) = song.next_if(|s| s.frame as usize <= done) {
                self.hear(position);
            }
            let until = song.peek().map_or(n, |s| (s.frame as usize).min(n));
            let mut long = until - done;
            if self.asleep {
                let silent = |k: &usize| l[*k] == 0.0 && r[*k] == 0.0;
                let quiet = (done..until).take_while(silent).count();
                if quiet > 0 {
                    self.doze(quiet);
                    done += quiet;
                    continue;
                }
                self.wake();
            }
            let phase = self.beats.sample_at(self.time).rem_euclid(TICK);
            if phase == 0 {
                self.tick();
            }
            if let Some(next) = self.next.take_if(|x| x.from <= self.time) {
                let to = next.at - self.time;
                let over = if to > 0 { to } else { self.smooth() };
                self.begin(next.slice, next.into - to, next.len, over, next.open);
            }
            long = long.min((TICK - phase) as usize);
            if let Some(next) = &self.next {
                long = long.min((next.from - self.time) as usize);
            }
            self.overhear(done, long);
            self.sound(&mut l[done..done + long], &mut r[done..done + long]);
            self.time += long as i64;
            self.since += long as i64;
            self.tell();
            done += long;
        }
        self.tell();
        self.sided = 0;
        self.pace.begun();
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.board.tell(params::infos())
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.put(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        self.put(id, value);
    }

    fn set_sidechain(&mut self, detector: &[f32]) {
        let n = detector.len().min(self.side.len());
        self.side[..n].copy_from_slice(&detector[..n]);
        self.sided = n;
    }

    fn follows_song(&self) -> bool {
        true
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        self.song = [None; MARKS];
        for (own, told) in self.song.iter_mut().zip(song) {
            *own = Some(*told);
        }
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(self.watch.clone())
    }

    fn takes_state(&self) -> Option<Arc<dyn TakesState>> {
        Some(self.desk.clone())
    }
}

pub fn make() -> Box<dyn Plugin> {
    Box::new(Glitch::new())
}

/// What it comes with.
pub fn presets() -> &'static [Preset] {
    presets::all()
}
