//! **One track's loops**: which is going round, what is being recorded, and
//! what happens on the next line.

use std::sync::Arc;

use applause_plugin::{key_of, of_key, Keys, NoteEvent, CHANNELS, KEYS};

use super::clock::{tempo_of, Clock, Pulse, Roll, When};
use super::plan::{rank, LoopPlan};
use super::rec::{After, Heard, Rec, Stage, Times};
use super::voice::{place, Cut, Live, Ramp, Voice, LIVES};
use super::{LoopEvent, Mail, Recorded, What};
use crate::id::NodeId;

/// Something to do on a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Act {
    Launch(u64),
    /// Over so many beats; at once for 0.
    Stop(f64),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Next {
    pub at: f64,
    pub act: Act,
}

/// Where the track's own clips give way to a loop, in frames of the block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Hush {
    pub from: usize,
    pub to: usize,
}

impl Hush {
    pub fn covers(&self, frame: usize) -> bool {
        (self.from..self.to).contains(&frame)
    }
}

pub(crate) struct Deck {
    pub node: NodeId,
    /// Where the node is in the running program; `None` if it has gone.
    pub index: Option<usize>,
    pub now: Option<Voice>,
    /// What `now` took over from, dying away under it.
    old: Option<Voice>,
    pub next: Option<Next>,
    pub rec: Option<Rec>,
    /// A recording that has ended and is still hearing the end of itself.
    done: Option<Rec>,
    /// Notes of each pitch started and not ended.
    pub counts: [u8; KEYS],
    /// Keys the instrument was handed because of a recording, still down.
    keys: Keys,
    pub muted: bool,
    mute: Ramp,
    /// The level of the track's own clips, which a loop replaces.
    under: Ramp,
    replaced: bool,
    /// What is played has changed, so what is sounding must be looked at.
    recount: bool,
}

/// Scratch shared by every deck, one block long.
pub(crate) struct Bench {
    g: Vec<f32>,
    own: Vec<f32>,
    mute: Vec<f32>,
    /// The level of the track's own clips over the block.
    pub clips: Vec<f32>,
    raw: Vec<NoteEvent>,
    /// The order to hand `raw` over in, by place in it.
    order: Vec<u16>,
    /// What the loops hand the instrument, in order.
    pub out: Vec<NoteEvent>,
}

/// Events one deck may make in a block, beyond which notes are not started.
const NOTES: usize = 512;

impl Bench {
    pub fn new(max_block: usize) -> Self {
        let block = || vec![0.0; max_block];
        Self {
            g: block(),
            own: block(),
            mute: block(),
            clips: block(),
            raw: Vec::with_capacity(NOTES * 2),
            order: Vec::with_capacity(NOTES * 2),
            out: Vec::with_capacity(NOTES * 2),
        }
    }
}

/// Everything about the block a deck is run over.
pub(crate) struct Run<'a, 'p> {
    pub clock: &'a mut Clock,
    pub roll: Roll<'p>,
    pub n: usize,
    pub times: Times,
    pub heard: Heard<'a>,
    pub plans: &'a [Arc<LoopPlan>],
    pub bench: &'a mut Bench,
    pub mail: &'a mut Mail,
    /// The engine's rate.
    pub rate: f64,
}

impl Run<'_, '_> {
    fn say(&mut self, node: NodeId, id: u64, frame: i64, what: What) {
        let pulse = self.clock.pulse(&self.roll);
        self.mail.say(LoopEvent {
            node,
            id,
            song: pulse.song(frame),
            at: self.clock.abs + frame,
            beat: pulse.beat(frame),
            what,
        });
    }
}

impl Deck {
    pub fn new(node: NodeId) -> Self {
        Self {
            node,
            index: None,
            now: None,
            old: None,
            next: None,
            rec: None,
            done: None,
            counts: [0; KEYS],
            keys: Keys::default(),
            muted: false,
            mute: Ramp::at(1.0),
            under: Ramp::at(1.0),
            replaced: false,
            recount: false,
        }
    }

    /// Nothing is going on and nothing is going to.
    pub fn idle(&self) -> bool {
        self.now.is_none()
            && self.old.is_none()
            && self.next.is_none()
            && self.rec.is_none()
            && self.done.is_none()
            && self.under.now() == 1.0
            && !self.keys.any()
            && self.counts.iter().all(|n| *n == 0)
    }

    /// Whether it keeps the clock going.
    pub fn busy(&self) -> bool {
        self.now.is_some() || self.next.is_some() || self.rec.is_some() || self.done.is_some()
    }

    pub fn pass(
        &mut self,
        live: &[NoteEvent],
        at: impl Fn(u32) -> f64,
        events: &mut Vec<NoteEvent>,
    ) {
        for ev in live {
            if events.len() == events.capacity() {
                return;
            }
            match *ev {
                NoteEvent::Off { pitch, channel, .. } if self.keys.lift(channel, pitch) => {}
                _ if self.rec.is_none() => continue,
                NoteEvent::On { pitch, channel, .. } => {
                    let beat = at(ev.frame());
                    if !self.rec.as_ref().is_some_and(|r| r.has_keys(beat)) {
                        continue;
                    }
                    self.keys.press(channel, pitch);
                }
                _ => {}
            }
            events.push(*ev);
        }
    }

    pub fn sounding(&self) -> bool {
        self.counts.iter().any(|n| *n > 0)
    }

    /// One block: play up to each thing that is due, do it, and go on. Then
    /// record, so that a loop is not heard answering itself.
    pub fn run(&mut self, run: &mut Run<'_, '_>, l: &mut [f32], r: &mut [f32]) -> Hush {
        let n = run.n as i64;
        run.bench.out.clear();
        run.bench.clips[..run.n].fill(1.0);
        self.recount(run);
        let mut hush: Option<Hush> = None;
        let mut j = 0;
        loop {
            if self.replaces() != self.replaced {
                self.replaced = !self.replaced;
                let to = f32::from(u8::from(!self.replaced));
                self.under.go(to, run.times.fade as usize);
            }
            let pulse = run.clock.pulse(&run.roll);
            let due = self.due(&pulse, j, n);
            let until = due.map_or(n, |(f, _)| f);
            self.play(run, &pulse, j, until, l, r);
            let (a, b) = (j as usize, until as usize);
            self.under.fold(&mut run.bench.clips[a..b]);
            if self.replaced {
                hush.get_or_insert(Hush { from: a, to: b }).to = b;
            }
            j = until;
            let Some((_, what)) = due else { break };
            self.happen(run, what, j);
        }
        self.record(run);
        self.settle(run);
        hush.unwrap_or_default()
    }

    /// Whether a loop is heard instead of the track's own clips.
    fn replaces(&self) -> bool {
        self.now.as_ref().is_some_and(|v| v.env.to() > 0.0)
    }

    /// The first thing due in `j..n`.
    fn due(&self, pulse: &Pulse<'_>, j: i64, n: i64) -> Option<(i64, Due)> {
        let mut first: Option<(i64, Due)> = None;
        let mut offer = |beat: f64, due: Due| {
            let f = pulse.frame(beat).max(j);
            if f < n && first.is_none_or(|(had, _)| f < had) {
                first = Some((f, due));
            }
        };
        if let Some(rec) = &self.rec {
            match (rec.stage, rec.end) {
                (Stage::Waiting, _) => offer(rec.start, Due::Begin),
                (Stage::Running, Some(end)) => offer(end, Due::Close),
                _ => {}
            }
            if rec.dub && rec.stage == Stage::Running && rec.feedback < 1.0 {
                offer(rec.start + f64::from(rec.laps + 1) * rec.len, Due::Lap);
            }
        }
        if let Some(next) = &self.next {
            offer(next.at, Due::Next);
        }
        first
    }

    fn happen(&mut self, run: &mut Run<'_, '_>, due: Due, j: i64) {
        match due {
            Due::Begin => {
                let (id, take) = match &mut self.rec {
                    Some(rec) => {
                        rec.begin(run.clock.abs, j);
                        (rec.id, rec.take)
                    }
                    None => return,
                };
                // What this track was playing stops where the new loop starts.
                self.leave(run, j, run.times.fade as usize);
                run.say(self.node, id, j, What::Recording { take, dub: false });
            }
            Due::Close => self.close(run, j),
            Due::Lap => self.lap(run.times.fade as usize * 2),
            Due::Next => {
                let Some(next) = self.next.take() else { return };
                match next.act {
                    Act::Launch(id) => self.launch(run, id, next.at, j),
                    Act::Stop(over) => {
                        let pulse = run.clock.pulse(&run.roll);
                        let frames = (over * pulse.per()).round() as usize;
                        self.leave(run, j, frames.max(run.times.fade as usize));
                    }
                }
            }
        }
    }

    /// The recording on top has been once round, and what is under it is that
    /// much quieter.
    fn lap(&mut self, frames: usize) {
        let Some(rec) = &mut self.rec else { return };
        rec.laps += 1;
        let (take, left) = (rec.take, rec.feedback);
        if let Some(v) = &mut self.now {
            v.decay.go(v.decay.to() * left, frames);
            for live in v.lives.iter_mut().flatten().filter(|l| l.take != take) {
                live.decay.go(live.decay.to() * left, frames);
            }
        }
    }

    /// Play loop `id` from its top, on the line `at`.
    fn launch(&mut self, run: &mut Run<'_, '_>, id: u64, at: f64, j: i64) {
        let plan = run.plans.iter().find(|p| p.id == id).cloned();
        let same = self.now.as_ref().filter(|v| v.id == id);
        let mut voice = Voice::new(id, plan, at, same.map_or(4.0, |v| v.len));
        if let Some(same) = same {
            voice.lives = same.lives.clone();
            voice.decay = same.decay;
        }
        self.leave(run, j, run.times.fade as usize);
        self.enter(run, voice, j);
    }

    /// Start `voice` on frame `j`, without a click if it begins in the middle
    /// of a sound and without touching it if it does not.
    fn enter(&mut self, run: &mut Run<'_, '_>, mut voice: Voice, j: i64) {
        let pulse = run.clock.pulse(&run.roll);
        let cut = Cut {
            pulse: &pulse,
            from: j,
            to: j + 1,
            seam: run.times.fade,
        };
        let (mut l, mut r) = ([0.0], [0.0]);
        voice.twin().audio(&cut, &[1.0], &mut [0.0], &mut l, &mut r);
        if l[0].abs().max(r[0].abs()) > 0.003 {
            voice.env = Ramp::at(0.0);
            voice.env.go(1.0, run.times.declick as usize);
        }
        let phase = (pulse.beat(j) - voice.origin).rem_euclid(voice.len);
        let what = What::Started {
            phase: match voice.len - phase < pulse.near() {
                true => 0.0,
                false => phase,
            },
        };
        run.say(self.node, voice.id, j, what);
        if let Some(had) = self.now.replace(voice) {
            run.mail.bin(had);
        }
    }

    /// What is playing dies away over `frames` from `j`.
    fn leave(&mut self, run: &mut Run<'_, '_>, j: i64, frames: usize) {
        let Some(mut voice) = self.now.take() else {
            return;
        };
        // An overdub goes with the loop it is on.
        if self.rec.as_ref().is_some_and(|r| r.dub) {
            self.end_dub(run, j);
        }
        let over = match frames as i64 > run.times.fade {
            true => frames as f64 / run.clock.pulse(&run.roll).per(),
            false => 0.0,
        };
        run.say(self.node, voice.id, j, What::Stopped { over });
        self.hush(run, j);
        voice.env.go(0.0, frames);
        if let Some(had) = self.old.replace(voice) {
            run.mail.bin(had);
        }
    }

    /// End every note the loop has sounding.
    fn hush(&mut self, run: &mut Run<'_, '_>, j: i64) {
        if run.n == 0 {
            // Between blocks: the next one sees to it.
            self.recount = true;
            return;
        }
        for (key, n) in self.counts.iter_mut().enumerate() {
            if *n > 0 && run.bench.out.len() < run.bench.out.capacity() {
                *n = 0;
                let (channel, pitch) = of_key(key);
                run.bench.out.push(NoteEvent::Off {
                    frame: j as u32,
                    pitch,
                    channel,
                });
            }
        }
    }

    /// The first time round is over, on frame `j` or before it.
    fn close(&mut self, run: &mut Run<'_, '_>, j: i64) {
        let Some(mut rec) = self.rec.take() else {
            return;
        };
        let pulse = run.clock.pulse(&run.roll);
        let abs = run.clock.abs;
        let end = rec.end.unwrap_or_else(|| pulse.beat(j));
        let end_abs = match rec.free {
            true => abs + j,
            false => abs + pulse.frame(end),
        };
        if end_abs - rec.start_abs < run.times.shortest {
            run.say(self.node, rec.id, j, What::Lost { take: rec.take });
            return run.mail.drop_rec(rec);
        }
        rec.finish(end_abs);
        let mut tempo = None;
        if rec.free {
            let bar = pulse.bar(pulse.beat(j));
            let (beats, bpm) = tempo_of(rec.frames() as u64, run.rate, bar);
            // The tape of notes is in beats of the tempo that was guessed at.
            rec.rescale(beats / (end - rec.start));
            run.clock.abs += j;
            run.clock.take_tempo(rec.frames(), beats);
            run.clock.abs -= j;
            (rec.start, rec.origin, rec.len) = (0.0, 0.0, beats);
            rec.end = Some(beats);
            tempo = Some(bpm);
        } else {
            rec.len = end - rec.start;
        }
        let dub = match rec.after {
            After::Dub => rec.spare.take(),
            _ => None,
        };
        rec.handed = dub.is_some();

        let what = What::Closed {
            len: rec.len,
            frames: rec.frames(),
            tempo,
        };
        run.say(self.node, rec.id, j, what);
        let mut voice = Voice::new(rec.id, None, rec.origin, rec.len);
        voice.own = true;
        voice.lives[0] = Some(Live {
            take: rec.take,
            reel: rec.reel.clone(),
            offset: run.times.pre as usize,
            frames: rec.frames() as usize,
            len: rec.len,
            decay: Ramp::at(1.0),
            left: 1.0,
        });
        let (stops, id) = (rec.after == After::Stop, rec.id);
        let (inputs, monitor, grid) = (rec.inputs, rec.monitor, rec.grid());
        if let Some(had) = self.done.replace(rec) {
            run.mail.finish(self.node, had, &run.times);
        }
        if stops {
            return run.mail.bin(voice);
        }
        self.enter(run, voice, j);
        self.catch_up(run, j);
        if let Some(take) = dub {
            let mut rec = Rec::new(id, take, inputs, monitor, grid);
            rec.follows = true;
            rec.feedback = run.mail.feedback;
            let started = end_abs - run.clock.abs;
            self.dub(run, rec, started);
        }
    }

    /// The notes at the top of a loop that closed a little late, which would
    /// otherwise be left out of the lap they were played for.
    fn catch_up(&mut self, run: &mut Run<'_, '_>, j: i64) {
        let pulse = run.clock.pulse(&run.roll);
        let Some(voice) = &self.now else { return };
        let from = pulse.frame(voice.origin + voice.len);
        if from >= j {
            return;
        }
        let cut = Cut {
            pulse: &pulse,
            from,
            to: j,
            seam: 0,
        };
        let mut held = [0; KEYS];
        voice.held(pulse.beat(j), &mut held);
        let raw = &mut run.bench.raw;
        raw.clear();
        voice.notes(&cut, |_, ev| {
            if let NoteEvent::On {
                pitch, velocity, channel, ..
            } = ev
            {
                if held[key_of(channel, pitch)] > 0 && raw.len() < NOTES {
                    raw.push(NoteEvent::On {
                        frame: j as u32,
                        pitch,
                        velocity,
                        channel,
                    });
                }
            }
        });
        self.hand_over(run);
    }

    /// Record on top of what is playing, from frame `j`, which may be before
    /// this block.
    pub fn dub(&mut self, run: &mut Run<'_, '_>, mut rec: Rec, j: i64) {
        let pulse = run.clock.pulse(&run.roll);
        let free = |v: &Voice| v.lives.iter().position(Option::is_none);
        let (Some(voice), None) = (&mut self.now, &self.rec) else {
            run.say(self.node, rec.id, j, What::Lost { take: rec.take });
            return run.mail.drop_rec(rec);
        };
        let Some(slot) = free(voice) else {
            run.say(self.node, rec.id, j, What::Lost { take: rec.take });
            return run.mail.drop_rec(rec);
        };
        let beat = pulse.beat(j);
        let (into, left) = place(&pulse, voice.origin, voice.len, j);
        rec.id = voice.id;
        rec.dub = true;
        rec.stage = Stage::Running;
        rec.start = beat;
        rec.start_abs = run.clock.abs + j;
        rec.origin = voice.origin;
        rec.len = voice.len;
        rec.lap_frames = into + left;
        voice.lives[slot] = Some(Live {
            take: rec.take,
            reel: rec.reel.clone(),
            offset: 0,
            frames: rec.lap_frames as usize,
            len: voice.len,
            decay: Ramp::at(1.0),
            left: 1.0,
        });
        // A tape of notes goes by where the loop began, so the loop has to
        // have begun there.
        voice.own = true;
        let (id, take) = (rec.id, rec.take);
        self.rec = Some(rec);
        run.say(self.node, id, j, What::Recording { take, dub: true });
    }

    /// Stop recording on top, and go on playing.
    pub fn end_dub(&mut self, run: &mut Run<'_, '_>, j: i64) {
        // A lap that ends exactly here has been made.
        let pulse = run.clock.pulse(&run.roll);
        let round = |r: &Rec| {
            let next = r.start + f64::from(r.laps + 1) * r.len;
            r.dub && r.feedback < 1.0 && next <= pulse.beat(j) + pulse.near()
        };
        while self.rec.as_ref().is_some_and(round) {
            self.lap(run.times.fade as usize * 2);
        }
        let Some(mut rec) = self.rec.take_if(|r| r.dub) else {
            return;
        };
        rec.finish(run.clock.abs + j);
        let live = self.now.iter_mut().flat_map(|v| &mut v.lives).flatten();
        for live in live.filter(|l| l.take == rec.take) {
            live.left = rec.left();
        }
        rec.end = Some(run.clock.pulse(&run.roll).beat(j));
        if let Some(had) = self.done.replace(rec) {
            run.mail.finish(self.node, had, &run.times);
        }
    }

    /// Forget the recording being made.
    pub fn discard(&mut self, run: &mut Run<'_, '_>) {
        let Some(rec) = self.rec.take() else { return };
        run.say(self.node, rec.id, 0, What::Lost { take: rec.take });
        if rec.dub {
            self.change(run, |voice, mail| {
                for live in &mut voice.lives {
                    if live.as_ref().is_some_and(|l| l.take == rec.take) {
                        if let Some(live) = live.take() {
                            mail.drop_reel(live.reel);
                        }
                    }
                }
                // And what it took away from the others is given back.
                let left = voice.lives.iter().flatten().map(|l| l.left).product();
                voice.decay = Ramp::at(left);
                for i in 0..LIVES {
                    let after = voice.lives[i + 1..].iter().flatten();
                    let left = after.map(|l| l.left).product();
                    if let Some(live) = &mut voice.lives[i] {
                        live.decay = Ramp::at(left);
                    }
                }
            });
        }
        run.mail.drop_rec(rec);
    }

    /// Change what is playing, the old fading into the new: what is in both is
    /// not touched by it.
    fn change(&mut self, run: &mut Run<'_, '_>, change: impl FnOnce(&mut Voice, &mut Mail)) {
        let Some(voice) = &mut self.now else { return };
        let frames = run.times.fade as usize;
        let mut old = voice.twin();
        let level = voice.env.now();
        old.env = Ramp::at(level);
        old.env.go(0.0, frames);
        change(voice, run.mail);
        let to = voice.env.to();
        voice.env = Ramp::at(0.0);
        voice.env.go(to, frames);
        if let Some(had) = self.old.replace(old) {
            run.mail.bin(had);
        }
        self.recount = true;
    }

    /// A program has arrived. What it says of the loop that is playing, if it
    /// says anything new.
    pub fn adopt(&mut self, run: &mut Run<'_, '_>) {
        let Some(voice) = &self.now else { return };
        let plan = run.plans.iter().find(|p| p.id == voice.id).cloned();
        match (plan, &voice.plan) {
            (Some(new), Some(had)) if Arc::ptr_eq(&new, had) => run.mail.drop_plan(new),
            (Some(new), _) => {
                // The recording being made stays, whatever the document has.
                let taking = self.rec.as_ref().filter(|r| r.dub);
                let (taking, left) = taking.map_or((0, 1.0), |r| (r.take, r.left()));
                self.change(run, |voice, mail| {
                    for live in &mut voice.lives {
                        let known = live
                            .as_ref()
                            .is_some_and(|l| l.take != taking && new.has(l.take));
                        if let Some(live) = live.take_if(|_| known) {
                            mail.drop_reel(live.reel);
                        }
                    }
                    // The document's levels have in them what its own
                    // recordings left, and not what these have.
                    let lives = voice.lives.iter().flatten();
                    voice.decay = Ramp::at(left * lives.map(|l| l.left).product::<f32>());
                    voice.len = new.len;
                    if let Some(had) = voice.plan.replace(new) {
                        mail.drop_plan(had);
                    }
                });
            }
            (None, Some(_)) => self.leave(run, 0, run.times.fade as usize),
            // The document has not heard of it yet.
            (None, None) => {}
        }
    }

    /// Recording `take` has been taken back before there was a program with it.
    pub fn forget(&mut self, run: &mut Run<'_, '_>, take: u64) {
        let Some(voice) = &self.now else { return };
        let is = |l: &Live| l.take == take;
        let others = voice.lives.iter().flatten().any(|l| !is(l));
        if !voice.lives.iter().flatten().any(is) {
            return;
        }
        if voice.plan.is_none() && !others {
            return self.leave(run, 0, run.times.fade as usize);
        }
        self.change(run, |voice, mail| {
            for live in &mut voice.lives {
                if let Some(live) = live.take_if(|l| is(l)) {
                    mail.drop_reel(live.reel);
                }
            }
        });
    }

    /// The node has gone, or everything is to stop at once.
    pub fn clear(&mut self, mail: &mut Mail, times: &Times) {
        for voice in [self.now.take(), self.old.take()].into_iter().flatten() {
            mail.bin(voice);
        }
        self.next = None;
        if let Some(rec) = self.done.take() {
            mail.finish(self.node, rec, times);
        }
        if let Some(rec) = self.rec.take() {
            mail.say(LoopEvent {
                node: self.node,
                id: rec.id,
                song: None,
                at: 0,
                beat: 0.0,
                what: What::Lost { take: rec.take },
            });
            mail.drop_rec(rec);
        }
        self.counts = [0; KEYS];
        (self.under, self.replaced) = (Ramp::at(1.0), false);
    }

    pub fn set_mute(&mut self, run: &mut Run<'_, '_>, muted: bool) {
        if self.muted == muted {
            return;
        }
        self.muted = muted;
        self.mute
            .go(f32::from(u8::from(!muted)), run.times.fade as usize);
        self.recount = true;
        let id = self.now.as_ref().map_or(0, |v| v.id);
        run.say(self.node, id, 0, What::Muted(muted));
    }

    /// Whether a note is sounding at `pitch`, on whichever channel: its bend does
    /// not say.
    fn has(&self, pitch: u8) -> bool {
        (0..CHANNELS).any(|channel| self.counts[key_of(channel, pitch)] > 0)
    }

    /// End what is sounding that nothing playing now would have sounding.
    fn recount(&mut self, run: &mut Run<'_, '_>) {
        if !std::mem::take(&mut self.recount) || !self.sounding() {
            return;
        }
        let mut held = [0; KEYS];
        if let (Some(voice), false) = (&self.now, self.muted) {
            voice.held(run.clock.pulse(&run.roll).beat(0), &mut held);
        }
        for (key, n) in self.counts.iter_mut().enumerate() {
            if *n > 0 {
                *n = held[key];
                if *n == 0 && run.bench.out.len() < NOTES {
                    let (channel, pitch) = of_key(key);
                    run.bench.out.push(NoteEvent::Off {
                        frame: 0,
                        pitch,
                        channel,
                    });
                }
            }
        }
    }

    /// Frames `from..to` of what is going round.
    fn play(
        &mut self,
        run: &mut Run<'_, '_>,
        pulse: &Pulse<'_>,
        from: i64,
        to: i64,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        if from >= to {
            return;
        }
        let (a, b) = (from as usize, to as usize);
        let cut = Cut {
            pulse,
            from,
            to,
            seam: run.times.fade,
        };
        let bench = &mut *run.bench;
        let mute = &mut bench.mute[a..b];
        mute.fill(1.0);
        self.mute.fold(mute);
        bench.raw.clear();
        for voice in [&mut self.old, &mut self.now].into_iter().flatten() {
            let g = &mut bench.g[a..b];
            g.copy_from_slice(mute);
            let leaving = voice.env.to() == 0.0;
            voice.env.fold(g);
            let own = &mut bench.own[a..b];
            voice.audio(&cut, g, own, &mut l[a..b], &mut r[a..b]);
            if !leaving {
                let (raw, muted) = (&mut bench.raw, self.muted);
                voice.notes(&cut, |frame, ev| {
                    let on = matches!(
                        ev,
                        NoteEvent::On { .. } | NoteEvent::Mark { .. } | NoteEvent::Length { .. }
                    );
                    let room = match on {
                        true => NOTES,
                        false => NOTES * 2,
                    };
                    if raw.len() < room && !(on && muted) {
                        raw.push(ev.on_frame(frame as u32));
                    }
                });
            }
        }
        self.hand_over(run);
    }

    /// Put the notes just gathered in order and count them, so that an end
    /// nothing began is not sent, and a pitch two layers hold is let go once.
    ///
    /// What is said on one sample keeps the order it was said in, past the
    /// ends going before the beginnings: two bends of one note are heard in
    /// their order. Sorted by place rather than with a stable sort, which
    /// would want memory the audio thread cannot ask for.
    fn hand_over(&mut self, run: &mut Run<'_, '_>) {
        let Bench {
            raw, order, out, ..
        } = &mut *run.bench;
        if raw.is_empty() {
            return;
        }
        order.clear();
        order.extend((0..raw.len().min(order.capacity())).map(|k| k as u16));
        order.sort_unstable_by_key(|&k| {
            let ev = &raw[usize::from(k)];
            (ev.frame(), rank(ev), k)
        });
        for ev in order.iter().map(|&k| raw[usize::from(k)]) {
            let room = out.len() < out.capacity();
            match ev {
                NoteEvent::On { pitch, channel, .. } if room && out.len() < NOTES => {
                    let n = &mut self.counts[key_of(channel, pitch)];
                    *n = n.saturating_add(1);
                    out.push(ev);
                }
                NoteEvent::Off { pitch, channel, .. } => {
                    let n = &mut self.counts[key_of(channel, pitch)];
                    if *n == 1 && !room {
                        continue;
                    }
                    if *n == 1 {
                        out.push(ev);
                    }
                    *n = n.saturating_sub(1);
                }
                NoteEvent::Expression { pitch, .. }
                    if out.len() < NOTES && self.has(pitch) =>
                {
                    out.push(ev);
                }
                NoteEvent::Mark { .. } | NoteEvent::Length { .. } if out.len() < NOTES => {
                    out.push(ev)
                }
                _ => {}
            }
        }
        raw.clear();
    }

    /// Let what is being recorded, and what has just been, hear the block.
    fn record(&mut self, run: &mut Run<'_, '_>) {
        let pulse = run.clock.pulse(&run.roll);
        let abs = run.clock.abs;
        if let Some(rec) = &mut self.rec {
            if rec.stage == Stage::Waiting {
                // Where it will start, for what is played just before.
                rec.start_abs = abs + pulse.frame(rec.start);
            }
            rec.hear(&run.heard, &pulse, abs, run.n, &run.times);
            if rec.full && !rec.dub && rec.end.is_none() {
                // As many whole units as there are, or all of it.
                let unit = pulse.unit();
                let got = pulse.beat(-run.heard.audio_late) - rec.start;
                let whole = (got / unit).floor() * unit;
                rec.end = Some(match whole > 0.0 && !rec.free {
                    true => rec.start + whole,
                    false => pulse.beat(run.n as i64),
                });
            }
        }
        if let Some(rec) = &mut self.done {
            if rec.hear(&run.heard, &pulse, abs, run.n, &run.times) {
                if let Some(rec) = self.done.take() {
                    run.mail.finish(self.node, rec, &run.times);
                }
            }
        }
    }

    /// Let go of what has died away.
    fn settle(&mut self, run: &mut Run<'_, '_>) {
        if let Some(voice) = self.old.take_if(|v| v.env.now() == 0.0) {
            run.mail.bin(voice);
        }
    }

    /// Where the recording in progress should end, asked to on beat `now`: on
    /// the line just gone if that is hardly over, and on the next if not.
    pub fn closing(&mut self, pulse: &Pulse<'_>, now: f64, when: When) {
        let Some(rec) = &mut self.rec else { return };
        let unit = match when {
            When::Now => return rec.end = Some(now),
            When::Bar => pulse.bar(rec.start),
            When::Beat => pulse.unit(),
        };
        let units = (now - rec.start) / unit;
        let over = (units - units.floor()) * unit;
        // Half a beat late is late; more than that is early for the next one.
        let late = units >= 1.0 && over <= (unit / 2.0).min(pulse.unit() / 2.0);
        let units = match late {
            true => units.floor(),
            false => (units - pulse.near() / unit).ceil().max(1.0),
        };
        rec.end = Some(rec.start + units * unit);
    }

    /// The take of every reel still being written, for the readout.
    /// Where the notes it is recording begin, if it is recording any.
    pub fn keys_from(&self) -> Option<f64> {
        let rec = self.rec.as_ref()?;
        matches!(rec.reel, super::Reel::Notes(_)).then_some(rec.start)
    }

    pub fn taking(&self) -> Option<&Rec> {
        self.rec.as_ref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Due {
    Begin,
    Close,
    Lap,
    Next,
}

impl Rec {
    /// What there is to tell the session, now that it is whole.
    pub fn recorded(&self, times: &Times) -> Recorded {
        Recorded {
            take: self.take,
            dub: self.dub,
            len: self.len,
            frames: match self.dub {
                true => self.lap_frames.max(0) as u64,
                false => self.frames().max(0) as u64,
            },
            offset: match self.dub {
                true => 0,
                false => times.pre as u64,
            },
            left: self.left(),
        }
    }

    /// What it has left of the layers beneath it.
    pub fn left(&self) -> f32 {
        self.feedback.powi(self.laps as i32)
    }
}

const _: () = assert!(LIVES >= 2, "a loop and what is recorded on top of it");
