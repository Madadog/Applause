//! **Listening in** — the signal at any point of the mix, for a client to draw
//! or to keep.
//!
//! The engine's half is [`applause_engine::probe`]: points named by node and
//! processor, copied off the audio thread block by block, each saying how late
//! it runs. This half names them by **track**, as a surface does, and keeps
//! the asking simple: [`Session::probe`] is a level, not an event. A client
//! says each frame what it is looking at; saying the same thing again costs a
//! comparison, and a new engine (a device change, a hand-over) is asked again
//! without the client knowing there was one.
//!
//! The same points can be [rendered](Session::render_points) instead of
//! listened to, with nothing missing and no playing, and either kind of audio
//! can be [put on a track](Session::place_sample).

use std::collections::VecDeque;
use std::path::Path;

use applause_engine::{Heard, NodeId, ProbeBlock, ProbePoint, ProbeReader, Probed, ProcId};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, Event};
use applause_time::MusicalTime;

use super::{back_to_live, settle_for_offline, Level, Session};

/// A place in the mix to listen, named as a surface names things.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Point {
    /// Everything that reaches a track: what is routed and sent to it, its
    /// clips, its monitored input.
    Arriving(TrackId),
    /// The same after the input trim and polarity: what the first plugin gets.
    Input(TrackId),
    /// After one plugin of a track, bypassed or not.
    After(TrackId, ProcessorId),
    /// One part of what a split of a track takes the sound into, before anything
    /// that is on that part. Silent while nothing is.
    Part(TrackId, ProcessorId, u8),
    /// A track's output as it arrives where it is routed: after the fader, the
    /// pan and the latency compensation.
    Output(TrackId),
    /// What a send adds to its destination.
    Send { from: TrackId, to: TrackId },
    /// The master sum, before the master fader.
    Master,
    /// The mix, after the master fader.
    MasterOut,
}

impl Point {
    /// The track it is on, or `None` for the master's two.
    pub fn track(self) -> Option<TrackId> {
        match self {
            Point::Arriving(t) | Point::Input(t) | Point::After(t, _) | Point::Part(t, ..) | Point::Output(t) => {
                Some(t)
            },
            Point::Send { from, .. } => Some(from),
            Point::Master | Point::MasterOut => None,
        }
    }

    fn wired(self) -> ProbePoint {
        let node = |t: TrackId| NodeId(t.get());
        match self {
            Point::Arriving(t) => ProbePoint::Arriving(node(t)),
            Point::Input(t) => ProbePoint::Input(node(t)),
            Point::After(t, p) => ProbePoint::After(node(t), ProcId(p.get())),
            Point::Part(t, p, part) => ProbePoint::Part(node(t), ProcId(p.get()), part),
            Point::Output(t) => ProbePoint::Output(node(t)),
            Point::Send { from, to } => ProbePoint::Send {
                from: node(from),
                to: node(to),
            },
            Point::Master => ProbePoint::Master,
            Point::MasterOut => ProbePoint::MasterOut,
        }
    }

    fn named(p: ProbePoint) -> Self {
        let track = |n: NodeId| TrackId(n.0);
        match p {
            ProbePoint::Arriving(n) => Point::Arriving(track(n)),
            ProbePoint::Input(n) => Point::Input(track(n)),
            ProbePoint::After(n, p) => Point::After(track(n), ProcessorId(p.0)),
            ProbePoint::Part(n, p, part) => Point::Part(track(n), ProcessorId(p.0), part),
            ProbePoint::Output(n) => Point::Output(track(n)),
            ProbePoint::Send { from, to } => Point::Send {
                from: track(from),
                to: track(to),
            },
            ProbePoint::Master => Point::Master,
            ProbePoint::MasterOut => Point::MasterOut,
        }
    }
}

/// One block of every point being listened to, played or rendered: whoever
/// reads it need not know which.
#[derive(Clone, Copy)]
pub struct Block<'a> {
    /// Frames rendered before this block. The next block's is this plus
    /// [`frames`](Self::frames), or the audio between them was lost.
    pub clock: u64,
    pub frames: usize,
    /// Where the transport was, in samples, and whether it was rolling.
    pub at: u64,
    pub playing: bool,
    from: From<'a>,
}

#[derive(Clone, Copy)]
enum From<'a> {
    Played(ProbeBlock<'a>),
    Rendered(&'a [Probed]),
    Made(&'a [Signal<'a>]),
}

/// One point's part of a [`Block`].
#[derive(Clone, Copy, Debug)]
pub struct Signal<'a> {
    pub point: Point,
    /// How many samples late the signal runs here. The one heard at clock `c`
    /// belongs at `c - lag`, on a time axis every point shares. `None` if the
    /// running graph has no such point, and what is here is silence.
    pub lag: Option<u32>,
    pub l: &'a [f32],
    pub r: &'a [f32],
}

impl<'a> Block<'a> {
    /// A block that nobody played, for testing what reads them. The signals
    /// are all as long as the first.
    pub fn made(clock: u64, at: u64, playing: bool, signals: &'a [Signal<'a>]) -> Self {
        Self {
            clock,
            frames: signals.first().map_or(0, |s| s.l.len()),
            at,
            playing,
            from: From::Made(signals),
        }
    }

    /// Every point that was asked for, in the order it was asked.
    pub fn each(&self, mut f: impl FnMut(Signal<'a>)) {
        match self.from {
            From::Played(block) => {
                for Heard { point, lag, l, r } in block.heard() {
                    let point = Point::named(point);
                    f(Signal { point, lag, l, r });
                }
            }
            From::Rendered(points) => {
                for p in points {
                    f(Signal {
                        point: Point::named(p.point),
                        lag: p.lag,
                        l: &p.l,
                        r: &p.r,
                    });
                }
            }
            From::Made(signals) => signals.iter().copied().for_each(f),
        }
    }
}

impl<'a> std::convert::From<ProbeBlock<'a>> for Block<'a> {
    fn from(b: ProbeBlock<'a>) -> Self {
        Self {
            clock: b.clock,
            frames: b.frames,
            at: b.at,
            playing: b.playing,
            from: From::Played(b),
        }
    }
}

/// How loud one point is, measured from what is heard there the way the engine
/// measures a track: its peak since it was last read, and a 300 ms average.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gauge(applause_engine::Level);

impl Gauge {
    /// Take in what came, at `rate` samples a second.
    pub fn hear(&mut self, signal: &Signal<'_>, rate: f32) {
        let coef = applause_engine::level::rms_coef(rate);
        for (l, r) in signal.l.iter().zip(signal.r) {
            self.0.push_pair(*l, *r, coef);
        }
        // A plugin that puts out something that is not a number must not stay
        // in the average for good.
        if !(self.0.ms[0] + self.0.ms[1]).is_finite() {
            self.0.ms = [0.0; 2];
        }
    }

    /// How loud it is. The peak starts again.
    pub fn read(&mut self) -> Level {
        let level = Level {
            peak: self.0.peak,
            rms: [self.0.rms(0), self.0.rms(1)],
            channels: 2,
        };
        self.0.peak = [0.0; 2];
        level
    }
}

/// What is being listened to, and where it arrives.
#[derive(Default)]
pub(super) struct Probing {
    points: Vec<Point>,
    /// The engine has not been told yet: it was behind when it was asked.
    untold: bool,
    /// Oldest first. More than one only until the newest has something to say.
    readers: VecDeque<ProbeReader>,
}

/// Audio taken from a point: played or rendered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sampled {
    /// Where its first sample belongs on the timeline, in samples.
    pub at: u64,
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

impl Session {
    /// Listen to `points`, and to nothing else. Up to
    /// [`MAX_PROBES`](crate::MAX_PROBES); the rest are not heard.
    ///
    /// Say it as often as you like: only a change does anything. An empty list
    /// stops, and the audio thread is back to doing nothing for it.
    pub fn probe(&mut self, points: &[Point]) {
        if self.probing.points != points {
            self.probing.points = points.to_vec();
            self.probing.untold = true;
        }
        self.tell_probes();
    }

    /// What is being listened to.
    pub fn probing(&self) -> &[Point] {
        &self.probing.points
    }

    /// Everything heard since the last call, in order.
    pub fn heard(&mut self, mut each: impl FnMut(Block<'_>)) {
        self.tell_probes();
        let readers = &mut self.probing.readers;
        // The audio thread finishes with one reader before it starts on the
        // next, so anything in a later one means the earlier are complete.
        let last = readers.iter().rposition(ProbeReader::ready).unwrap_or(0);
        for (i, reader) in readers.iter_mut().enumerate().take(last + 1) {
            // As many as were there to begin with would do; a callback is
            // milliseconds and a read is microseconds, so this ends.
            while let Some(block) = reader.read() {
                each(block.into());
            }
            debug_assert!(i <= last);
        }
        readers.drain(..last.min(readers.len()));
    }

    /// A new engine is running and has been told nothing.
    pub(super) fn reprobe(&mut self) {
        self.probing.readers.clear();
        self.probing.untold = !self.probing.points.is_empty();
    }

    fn tell_probes(&mut self) {
        if !self.probing.untold {
            return;
        }
        let told = if self.probing.points.is_empty() {
            self.probing.readers.clear();
            self.handle.stop_probing()
        } else {
            let wired: Vec<ProbePoint> = self.probing.points.iter().map(|p| p.wired()).collect();
            match self.handle.probe(&wired) {
                Some(reader) => {
                    self.probing.readers.push_back(reader);
                    true
                }
                None => false,
            }
        };
        self.probing.untold = !told;
        // With no device nothing else would take it up before the next render.
        self.deliver();
    }

    /// Render `[from, until)` and hand `each` what [`heard`](Self::heard)
    /// would have from playing it — block by block, with nothing missing and
    /// no waiting. Returns after the last of it has come through, however late
    /// it runs, so the blocks go on past `until` by that much.
    ///
    /// A [`bounce`](Session::bounce)'s rules: what sounds before `from` is not
    /// in it, and with a device open the engine is taken for the duration. Up
    /// to [`MAX_PROBES`](crate::MAX_PROBES) points, like listening.
    pub fn render_heard(
        &mut self,
        points: &[Point],
        from: MusicalTime,
        until: MusicalTime,
        mut each: impl FnMut(Block<'_>),
    ) {
        let _ = self.before_offline();
        let (from, until) = (self.samples(from), self.samples(until));
        let wired: Vec<ProbePoint> = points.iter().map(|p| p.wired()).collect();
        // Whole blocks, so this is the same render as one in one piece — see
        // `Offline::render`.
        let chunk = self.cfg.max_block as u64 * 16;
        let mut engine = self.cell.take();
        let live = settle_for_offline(&mut engine, from);
        let mut run = engine.offline(from);
        run.probe(&wired);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        let mut frames = until.saturating_sub(from);
        let mut done = 0;
        while done < frames {
            let n = chunk.min(frames - done);
            run.render(n, &mut l, &mut r);
            l.clear();
            r.clear();
            let probed = run.probed();
            each(Block {
                clock: done,
                frames: n as usize,
                at: from + done,
                playing: true,
                from: From::Rendered(probed),
            });
            if done == 0 {
                frames += u64::from(probed.iter().filter_map(|p| p.lag).max().unwrap_or(0));
            }
            for p in probed {
                p.l.clear();
                p.r.clear();
            }
            done += n;
        }
        drop(run);
        back_to_live(&mut engine, live);
    }

    /// Render `[from, until)` and give back what each of `points` carried,
    /// lined up: the first sample of every one belongs at `from`, however late
    /// the signal runs there. [`render_heard`](Self::render_heard), kept.
    pub fn render_points(
        &mut self,
        points: &[Point],
        from: MusicalTime,
        until: MusicalTime,
    ) -> Vec<Sampled> {
        let at = self.samples(from);
        let frames = self.samples(until).saturating_sub(at) as usize;
        let empty = Sampled {
            at,
            ..Sampled::default()
        };
        let mut out = vec![empty; points.len()];
        let mut lags = vec![0; points.len()];
        self.render_heard(points, from, until, |block| {
            let mut k = 0;
            block.each(|s| {
                out[k].l.extend_from_slice(s.l);
                out[k].r.extend_from_slice(s.r);
                lags[k] = s.lag.unwrap_or(0) as usize;
                k += 1;
            });
        });
        for (s, lag) in out.iter_mut().zip(lags) {
            for x in [&mut s.l, &mut s.r] {
                x.drain(..lag.min(x.len()));
                x.truncate(frames);
            }
        }
        out
    }

    /// Put `audio` on a new audio track called `name`, where it belongs on the
    /// timeline. One undo step.
    ///
    /// The track goes in **muted**, after `beside` if that is a track: what is
    /// on it is already in the mix, and playing it twice would only make it
    /// louder. The audio is a take, saved with the project like a recording.
    pub fn place_sample(
        &mut self,
        audio: Sampled,
        name: &str,
        beside: Option<TrackId>,
    ) -> Result<(TrackId, Vec<Event>), String> {
        let Sampled { at, mut l, mut r } = audio;
        // A clip starts on a tick, and a tick is rarely on a sample: forward
        // to the next one that is at or after `at`, less than 13 samples away.
        let mut start = self.ticks(at);
        while self.samples(start) < at {
            start += MusicalTime(1);
        }
        let lead = ((self.samples(start) - at) as usize).min(l.len());
        l.drain(..lead);
        r.drain(..lead.min(r.len()));
        if l.is_empty() {
            return Err("there is nothing there to sample yet".into());
        }
        let len = self.ticks(self.samples(start) + l.len() as u64) - start;

        let take = self.mint_take();
        self.sources
            .add_take(take, applause_engine::Source::new(vec![l, r]));
        self.ids.observe(self.history.document());
        let (id, clip) = (self.ids.track(), self.ids.clip());
        let mut cmds: Vec<Command> = vec![TrackCommand::Add {
            id,
            kind: TrackKind::Audio,
            name: name.into(),
        }
        .into()];
        let tracks = &self.history.document().tracks;
        if let Some(i) = tracks.iter().position(|t| Some(t.id) == beside) {
            cmds.push(TrackCommand::Reorder { id, to: i + 1 }.into());
        }
        cmds.push(TrackCommand::SetMute { id, mute: true }.into());
        cmds.push(
            ClipCommand::AddAudio {
                track: id,
                clip,
                source: AudioSource::Take(take),
                start,
                len,
                offset_samples: 0,
            }
            .into(),
        );
        Ok((id, self.edit_all(cmds)))
    }

    /// Write `audio` to a 32-bit float WAV at the session's rate.
    pub fn write_sample(&self, audio: &Sampled, path: &Path) -> std::io::Result<()> {
        applause_audio_file::write_stereo_f32(path, &audio.l, &audio.r, self.cfg.sample_rate as u32)
    }
}
