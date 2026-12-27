//! **Transport** — the loop region, and where the playhead is.
//!
//! This module holds two things that look like one, and the line between them
//! is the point:
//!
//! * The **loop region** is part of the [`Document`]. It is a decision about the
//!   piece — "these eight bars are the chorus I am working on" — it is saved,
//!   and setting it belongs on the undo stack.
//! * **Whether the transport is rolling, and where the playhead sits**, is
//!   [`Transient`]. It is not saved and it is not undoable.
//!
//! Keeping the playhead out of the document means undo never moves it and a
//! locate never dirties the project — structurally, because there is no field
//! on `Document` for a locate to write to.

use serde::{Deserialize, Serialize};

use applause_time::MusicalTime;

use crate::command::Commands;
use crate::document::{reject, Document, Event};

/// Loop-region editing — the *document* half of the transport.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "transport", category = Transport)]
pub enum TransportCommand {
    SetLoop {
        start: MusicalTime,
        end: MusicalTime,
    },
    ClearLoop,
    /// Record only between these two places — a punch. The song's, as the
    /// loop is: it says which bars are being done again, and a session that
    /// is closed and opened again is still doing them.
    SetPunch {
        start: MusicalTime,
        end: MusicalTime,
    },
    ClearPunch,
}

/// What actually changed.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum TransportEvent {
    LoopChanged {
        region: Option<(MusicalTime, MusicalTime)>,
    },
    PunchChanged {
        region: Option<(MusicalTime, MusicalTime)>,
    },
    /// The rate offsets are counted at. No command does this: it is said when
    /// a project is saved or opened, or played at another rate.
    RateStated {
        rate: Option<u32>,
    },
}

impl Document {
    pub(crate) fn apply_transport(&mut self, cmd: TransportCommand) -> Vec<Event> {
        let region = match cmd {
            TransportCommand::SetLoop { start, end } => {
                if start < MusicalTime::ZERO || end <= start {
                    return reject(format!("loop needs 0 <= start < end, got ({start}, {end})"));
                }
                Some((start, end))
            }
            TransportCommand::ClearLoop => None,
            TransportCommand::SetPunch { start, end } => {
                if start < MusicalTime::ZERO || end <= start {
                    return reject(format!("a punch needs 0 <= in < out, got ({start}, {end})"));
                }
                self.punch = Some((start, end));
                return vec![TransportEvent::PunchChanged { region: self.punch }.into()];
            }
            TransportCommand::ClearPunch => {
                self.punch = None;
                return vec![TransportEvent::PunchChanged { region: None }.into()];
            }
        };
        self.loop_region = region;
        vec![TransportEvent::LoopChanged { region }.into()]
    }

    pub(crate) fn fold_transport(&mut self, ev: &TransportEvent) {
        match ev {
            TransportEvent::LoopChanged { region } => self.loop_region = *region,
            TransportEvent::PunchChanged { region } => self.punch = *region,
            TransportEvent::RateStated { rate } => self.sample_rate = *rate,
        }
    }
}

// ---------------------------------------------------------------------------
// Transient state
// ---------------------------------------------------------------------------

/// State that is neither saved nor undoable: where the transport is right now.
///
/// It has its own command and event types rather than sharing the document's,
/// so "this cannot be undone" is a property of the *type* and not a rule the
/// undo stack has to apply selectively.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Transient {
    pub playing: bool,
    pub playhead: MusicalTime,
    /// Recording is armed globally; which tracks capture is each track's `arm`.
    pub recording: bool,
    /// Where the playhead was when this pass started rolling, or `None` if
    /// nothing is playing.
    ///
    /// Kept here rather than worked out by whoever presses stop, because by
    /// then the playhead has moved and the answer is gone. What is *done* with
    /// it is a preference — see [`OnStop`](crate::prefs::OnStop) — and this
    /// type deliberately does not know about that: it remembers the fact, the
    /// session applies the policy.
    pub played_from: Option<MusicalTime>,
}

/// Live transport control. Not undoable, not saved.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "live", category = Transport)]
pub enum TransientCommand {
    Play,
    Stop,
    /// Move the playhead. Named for what it is: `SetPlayhead` invites reading it
    /// as an edit.
    Locate {
        at: MusicalTime,
    },
    SetRecording {
        recording: bool,
    },
}

/// What actually changed in the live transport.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum TransientEvent {
    Rolling {
        playing: bool,
        playhead: MusicalTime,
    },
    Located {
        playhead: MusicalTime,
    },
    RecordingChanged {
        recording: bool,
    },
}

impl Transient {
    /// Apply a live transport command.
    ///
    /// Returns its events rather than nothing, because a second client watching
    /// the session still needs to see the playhead move — "not undoable" is not
    /// the same as "private".
    pub fn apply(&mut self, cmd: TransientCommand) -> Vec<TransientEvent> {
        match cmd {
            TransientCommand::Play => {
                // Only on a *transition*: pressing play while already rolling
                // must not re-mark the start at wherever the playhead has got
                // to, or the return-to-start-of-pass preference would creep
                // forward every time the button was pressed.
                if !self.playing {
                    self.played_from = Some(self.playhead);
                }
                self.playing = true;
                vec![TransientEvent::Rolling {
                    playing: true,
                    playhead: self.playhead,
                }]
            }
            TransientCommand::Stop => {
                self.playing = false;
                // Stopping does not rewind *here*. Where the playhead ends up
                // is `OnStop`, applied by the session, which has the prefs and
                // can turn it into an ordinary `Locate` that the engine already
                // knows how to hear.
                vec![TransientEvent::Rolling {
                    playing: false,
                    playhead: self.playhead,
                }]
            }
            TransientCommand::Locate { at } => {
                self.playhead = at.at_least_zero();
                vec![TransientEvent::Located {
                    playhead: self.playhead,
                }]
            }
            TransientCommand::SetRecording { recording } => {
                self.recording = recording;
                vec![TransientEvent::RecordingChanged { recording }]
            }
        }
    }

    pub fn fold(&mut self, ev: &TransientEvent) {
        match ev {
            TransientEvent::Rolling { playing, playhead } => {
                self.playing = *playing;
                self.playhead = *playhead;
            }
            TransientEvent::Located { playhead } => self.playhead = *playhead,
            TransientEvent::RecordingChanged { recording } => self.recording = *recording,
        }
    }
}

// ---------------------------------------------------------------------------
// diff support
// ---------------------------------------------------------------------------

use crate::diff::emit;

pub(crate) fn diff_transport(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    if work.loop_region != new.loop_region {
        emit(
            events,
            work,
            TransportEvent::LoopChanged {
                region: new.loop_region,
            }
            .into(),
        );
    }
    if work.sample_rate != new.sample_rate {
        let rate = new.sample_rate;
        emit(events, work, TransportEvent::RateStated { rate }.into());
    }
    if work.punch != new.punch {
        emit(
            events,
            work,
            TransportEvent::PunchChanged { region: new.punch }.into(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: MusicalTime = MusicalTime::BEAT;

    #[test]
    fn undo_cannot_move_the_playhead_because_the_document_has_no_playhead() {
        // If this ever stops compiling because a `playhead` field appeared on
        // Document, that is the regression — the assertion is the type, not
        // the value.
        let mut t = Transient::default();
        t.apply(TransientCommand::Locate { at: B * 32 });
        let doc = Document::default();
        let json = serde_json::to_string(&doc).unwrap();
        assert!(
            !json.contains("playhead"),
            "the saved document carries no playhead: {json}"
        );
        assert_eq!(t.playhead, B * 32);
    }

    #[test]
    fn a_backwards_loop_is_refused() {
        let mut d = Document::default();
        for (start, end) in [(B * 8, B * 4), (B * 4, B * 4), (MusicalTime(-1), B)] {
            let evs = d.apply(TransportCommand::SetLoop { start, end });
            assert!(
                matches!(evs.as_slice(), [Event::Rejected { .. }]),
                "({start}, {end})"
            );
        }
        assert_eq!(d.loop_region, None);
    }

    #[test]
    fn a_punch_is_the_songs_and_a_backwards_one_is_refused() {
        let mut d = Document::default();
        let before = d.clone();
        assert!(!serde_json::to_string(&d).unwrap().contains("punch"), "nothing written for none");
        let evs = d.apply(TransportCommand::SetPunch { start: B * 8, end: B * 4 });
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
        d.apply(TransportCommand::SetPunch { start: B * 4, end: B * 8 });
        assert_eq!(d.punch, Some((B * 4, B * 8)));
        assert_eq!(d.loop_region, None, "and is not the loop");
        let back: Document = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(back.punch, d.punch, "saved with it");
        let mut undone = d.clone();
        for ev in crate::diff::diff(&d, &before) {
            undone.fold(&ev);
        }
        assert_eq!(undone, before);
        d.apply(TransportCommand::ClearPunch);
        assert_eq!(d, before);
    }

    #[test]
    fn stopping_leaves_the_playhead_where_it_was() {
        // Still true of `Transient` itself, and deliberately so: rewinding on
        // stop is a *preference*, and this type applies no policy. See
        // `OnStop` and `Session::transport`.
        let mut t = Transient::default();
        t.apply(TransientCommand::Locate { at: B * 16 });
        t.apply(TransientCommand::Play);
        t.apply(TransientCommand::Stop);
        assert_eq!((t.playing, t.playhead), (false, B * 16));
    }

    #[test]
    fn a_pass_remembers_where_it_started() {
        let mut t = Transient::default();
        t.apply(TransientCommand::Locate { at: B * 16 });
        t.apply(TransientCommand::Play);
        assert_eq!(t.played_from, Some(B * 16), "the start of this pass");

        // The playhead runs on, as the engine reports it...
        t.playhead = B * 24;
        // ...and pressing play again must not move the mark, or "back to the
        // start of the pass" would creep forward with every press.
        t.apply(TransientCommand::Play);
        assert_eq!(t.played_from, Some(B * 16));
    }

    #[test]
    fn the_policy_is_the_preferences_and_not_this_types() {
        use crate::prefs::OnStop;
        let from = Some(B * 16);
        assert_eq!(OnStop::KeepGoing.target(from), None);
        assert_eq!(OnStop::ReturnToPlayStart.target(from), from);
        assert_eq!(OnStop::ReturnToStart.target(from), Some(MusicalTime::ZERO));
        // Nothing was playing, so there is nothing to return to.
        assert_eq!(OnStop::ReturnToPlayStart.target(None), None);
    }

    #[test]
    fn locating_before_the_start_clamps() {
        let mut t = Transient::default();
        t.apply(TransientCommand::Locate {
            at: MusicalTime(-999),
        });
        assert_eq!(t.playhead, MusicalTime::ZERO);
    }
}
