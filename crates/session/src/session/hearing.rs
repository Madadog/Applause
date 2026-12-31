//! **Listening to a track, or to the mix, to say what its sound does over time**:
//! how loud it is, how bright, what pitch it has ([`Traces`]). A curve drawn from
//! that is `applause_edit::ops::follow`'s.
//!
//! It is rendered as an [export](super::exporting) is, by the same engine on a
//! thread that has borrowed it, but nothing has to stand still for it: whoever
//! needs the engine meanwhile gets it within a moment, and the listening is off.
//! A client that still wants it asks again when things are quiet. Notes from a
//! keyboard end it as well, since they would not be heard until it is over.
//!
//! A track is heard **after its effects and before its fader**. So one that is
//! muted, or turned down, can still be followed: a kick that is only there to
//! duck the bass. And drawing a track's own volume from its own sound does not
//! change that sound.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use applause_dsp::follow::{Follower, Traces};
use applause_engine::{NodeId, Tap};
use applause_model::ids::TrackId;
use applause_plugin::TakesState;
use applause_time::MusicalTime;

use crate::audio::EngineCell;

use super::{back_to_live, ready, settle_for_offline, Session};

/// Seconds that are played before the beginning, for an echo or a long note that
/// is still sounding there.
const BEFORE: u64 = 2;

/// What is to be listened to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listen {
    /// A track or a bus, or the whole mix.
    pub to: Option<TrackId>,
    pub from: MusicalTime,
    pub until: MusicalTime,
}

/// What was heard.
#[derive(Clone, Debug, PartialEq)]
pub struct Overheard {
    pub of: Listen,
    /// The project as it was then: see [`Session::revision`].
    pub revision: u64,
    /// Which sample of the song the first reading begins at, and the rate that
    /// is counted at.
    pub begins: u64,
    pub rate: u32,
    pub traces: Traces,
}

type Outcome = Result<Overheard, String>;

/// One under way.
pub(super) struct Hearing {
    stop: Arc<AtomicBool>,
    /// Frames rendered, and of how many.
    done: Arc<AtomicU64>,
    total: u64,
    made: Arc<Mutex<Option<Outcome>>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Hearing {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Session {
    /// Begin to listen. [`hearing`](Self::hearing) says how far it is and
    /// [`take_heard`](Self::take_heard) what came of it. Refused while the song
    /// or a loop plays, and while it is being exported.
    pub fn begin_hearing(&mut self, of: Listen) -> Result<(), String> {
        let playing = self.transient.playing || self.loop_clock().running;
        if playing || self.exporting.is_some() {
            return Err("it listens when the song is not playing".into());
        }
        if of.until <= of.from {
            return Err("there is nothing there to listen to".into());
        }
        let doc = self.history.document();
        if of.to.is_some_and(|t| t.is_master() || doc.track(t).is_none()) {
            return Err("that track is gone".into());
        }
        // A take that is still coming in is put away first.
        self.finish_recording();
        // Whatever was being listened to before is not wanted any more.
        self.want_engine();
        self.sources.settle_warps(self.history.document());
        self.publish();
        self.catch_up();

        let rate = self.cfg.sample_rate as u32;
        let (from, until) = (self.samples(of.from), self.samples(of.until));
        let block = self.cfg.max_block.max(1);
        // Blocks that begin where they would if it were played from the top.
        let early = from.saturating_sub(BEFORE * u64::from(rate));
        let early = early - early % block as u64;
        let work = Work {
            cell: Arc::clone(&self.cell),
            desks: self.plugins.desks(),
            // Short, because somebody may be waiting for the engine.
            chunk: (block * (4_800 / block).max(1)) as u64,
            stop: Arc::new(AtomicBool::new(false)),
            done: Arc::new(AtomicU64::new(0)),
            early,
            skip: from - early,
            len: until - from,
            arrival: self.arrival.into(),
            rate,
            of,
            revision: self.revision(),
        };
        let made = Arc::new(Mutex::new(None));
        let (stop, done) = (Arc::clone(&work.stop), Arc::clone(&work.done));
        let total = (work.skip + work.len).max(1);
        let thread = {
            let made = Arc::clone(&made);
            std::thread::Builder::new()
                .name("applause-hearing".into())
                .spawn(move || {
                    let came = work.run();
                    *made.lock().unwrap_or_else(|e| e.into_inner()) = came;
                })
                .map_err(|e| format!("could not begin to listen: {e}"))?
        };
        self.hearing = Some(Hearing {
            stop,
            done,
            total,
            made,
            thread: Some(thread),
        });
        Ok(())
    }

    /// How far the listening that is under way is, from 0 to 1.
    pub fn hearing(&self) -> Option<f32> {
        let h = self.hearing.as_ref()?;
        Some((h.done.load(Relaxed) as f32 / h.total as f32).min(1.0))
    }

    /// What came of it once it is over. Nothing ever comes of one that was
    /// called off, and [`hearing`](Self::hearing) says there is none.
    pub fn take_heard(&mut self) -> Option<Outcome> {
        let over = |h: &Hearing| h.thread.as_ref().is_none_or(|t| t.is_finished());
        if !self.hearing.as_ref().is_some_and(over) {
            return None;
        }
        self.close_hearing()
    }

    /// Wait for it, for a client with nothing else to do.
    pub fn finish_hearing(&mut self) -> Option<Outcome> {
        self.hearing.as_mut()?.thread.take().map(|t| t.join());
        self.close_hearing()
    }

    fn close_hearing(&mut self) -> Option<Outcome> {
        let hearing = self.hearing.take()?;
        let made = hearing.made.lock().unwrap_or_else(|e| e.into_inner()).take();
        // A thread that fell over left nothing.
        Some(made.unwrap_or_else(|| Err("it could not be listened to".into())))
    }

    /// Call it off.
    pub fn cancel_hearing(&mut self) {
        self.hearing = None;
    }
}

/// What the thread has with it.
struct Work {
    cell: Arc<EngineCell>,
    desks: Vec<Arc<dyn TakesState>>,
    chunk: u64,
    stop: Arc<AtomicBool>,
    done: Arc<AtomicU64>,
    /// Where the render begins, how much of it comes before what was asked for,
    /// and how much was asked for.
    early: u64,
    skip: u64,
    len: u64,
    /// How late the mix is.
    arrival: u64,
    rate: u32,
    of: Listen,
    revision: u64,
}

impl Work {
    fn off(&self) -> bool {
        self.stop.load(Relaxed)
    }

    /// `None` if it was called off.
    fn run(&self) -> Option<Outcome> {
        // Voices that are still finding their words would be silent.
        let mut patience = ready::PATIENCE.as_millis() / 2;
        while self.desks.iter().any(|d| d.waiting() > 0) {
            if self.off() {
                return None;
            }
            if patience == 0 {
                return Some(Err("a voice never got ready, and would be silent".into()));
            }
            patience -= 1;
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut engine = self.cell.take();
        if self.off() {
            return None;
        }
        let live = settle_for_offline(&mut engine, self.early);
        let node = self.of.to.map(|t| NodeId(t.get()));
        let late = match node {
            Some(node) => u64::from(engine.program().lateness_before_fader(node).unwrap_or(0)),
            None => self.arrival,
        };
        let mut keep_up = || ready::catch_up(&self.desks, ready::PATIENCE);
        let mut run = engine.offline(self.early);
        run.after_each_block(&mut keep_up);
        run.capture(Tap::PreFader, node.as_slice());
        let mut follower = Follower::new(self.rate as f32);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        // What is wanted, of all that is rendered.
        let (first, last) = (self.skip + late, self.skip + late + self.len);
        let mut at = 0;
        let mut keys = false;
        while at < last && !self.off() {
            keys = run.interrupted();
            if keys {
                break;
            }
            let n = self.chunk.min(last - at);
            run.render(n, &mut l, &mut r);
            let within = |t: u64| (t.clamp(at, at + n) - at) as usize;
            let ours = within(first)..within(last);
            match run.captures().first_mut() {
                Some(c) => {
                    follower.push(&c.l[ours.clone()], &c.r[ours]);
                    c.l.clear();
                    c.r.clear();
                }
                None => follower.push(&l[ours.clone()], &r[ours]),
            }
            l.clear();
            r.clear();
            at += n;
            self.done.fetch_add(n, Relaxed);
        }
        drop(run);
        back_to_live(&mut engine, live);
        drop(engine);
        if keys {
            // Not begun again by itself, or it would be in the way of every note.
            return Some(Err("You began to play. Press Listen Again when you are done".into()));
        }
        if at < last {
            return None;
        }
        Some(Ok(Overheard {
            of: self.of,
            revision: self.revision,
            begins: self.early + self.skip,
            rate: self.rate,
            traces: follower.finish(),
        }))
    }
}
