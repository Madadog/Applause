//! **Where the song goes on from**: to another section when this one ends, round
//! this one again, or nowhere. Asked for while it plays, and done by the engine
//! on the sample it was asked for, so that what is played live stays in time.
//!
//! Like the playhead it is a thing of the moment. It is not in the document, and
//! moving or stopping the transport ends it.

use applause_engine::{Ahead, Control};
use applause_model::transport::TransientCommand;
use applause_time::MusicalTime;

use super::Session;

/// What the song does when it gets to `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Going {
    pub at: MusicalTime,
    /// Where it goes on from, or nothing if it stops.
    pub to: Option<MusicalTime>,
    /// Whether it does so every time it gets there, until told otherwise.
    pub stays: bool,
}

/// The one there is, and how many there have been.
#[derive(Default)]
pub(super) struct Onward {
    going: Option<Going>,
    number: u64,
}

impl Session {
    /// What the song has been told to do next.
    pub fn going(&self) -> Option<Going> {
        self.onward.going
    }

    /// Tell it what to do next, or to play on as it is written. Nothing to a song
    /// that is stopped.
    pub fn go_on(&mut self, going: Option<Going>) {
        let going = going.filter(|_| self.transient.playing);
        if going == self.onward.going {
            return;
        }
        self.onward.number += 1;
        self.onward.going = going.map(|g| self.before_the_loop(g));
        self.tell_going();
        self.deliver();
    }

    /// The end of the loop the song is in comes first: what would be done after it
    /// is done at it.
    fn before_the_loop(&self, going: Going) -> Going {
        let inside = |l: &(MusicalTime, MusicalTime)| (l.0..l.1).contains(&self.transient.playhead);
        let ends = self.history.document().loop_region.filter(inside).map(|l| l.1);
        match ends {
            Some(end) if !going.stays => Going { at: going.at.min(end), ..going },
            _ => going,
        }
    }

    /// To the engine, in samples. Again after every change of the song, which may
    /// have changed where they are.
    pub(super) fn tell_going(&mut self) {
        let number = self.onward.number;
        let ahead = self.onward.going.map(|g| Ahead {
            number,
            at: self.samples(g.at),
            to: g.to.map(|to| self.samples(to)),
            stays: g.stays,
        });
        self.handle.control(Control::Ahead(ahead));
    }

    /// The transport was moved or stopped by hand.
    pub(super) fn forget_going(&mut self) {
        self.onward.going = None;
    }

    pub(super) fn onward_waits(&self) -> bool {
        self.onward.going.is_some()
    }

    /// Where the song goes on from, if it is known to go anywhere.
    pub(super) fn goes_to(&self) -> Option<u64> {
        let to = self.onward.going.and_then(|g| g.to);
        to.map(|to| self.samples(to))
    }

    /// Hear of it when it is done.
    pub(super) fn tend_going(&mut self) {
        let Some(going) = self.onward.going else { return };
        if going.stays || self.shared.went() != self.onward.number {
            return;
        }
        self.onward.going = None;
        if going.to.is_none() {
            // The engine has stopped already, and this is the session hearing of it.
            let ends = self.transient.recording && !self.prefs.record_stays;
            self.transport(TransientCommand::Stop);
            if ends {
                self.transport(TransientCommand::SetRecording { recording: false });
            }
            self.transport(TransientCommand::Locate { at: going.at });
        }
    }
}
