//! **Tempo and meter** — the map that turns musical time into real time.
//!
//! The document owns a [`TempoMap`]: piecewise-constant BPM with a time
//! signature per segment, going gradually from one to the next where it is
//! asked to. A constant-tempo session is simply a one-segment map, so there is
//! no separate "no tempo automation" case to get wrong.
//!
//! # Why the event carries the whole map
//!
//! Every other domain emits the smallest delta it can. This one emits the map.
//! A tempo edit is a change to a *function*, and its effect is nonlocal — every
//! position after the edit maps to a different sample — so a per-segment delta
//! would be smaller on the wire and no smaller in meaning. Sending the map is
//! the honest description of what changed, and it makes the fold trivially
//! correct.

use serde::{Deserialize, Serialize};

use applause_time::{MusicalTime, TempoMap};

use crate::command::Commands;
use crate::document::{reject, Document, Event};

/// Tempo-map editing.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "tempo", category = Tempo)]
pub enum TempoCommand {
    /// Collapse the map to one constant segment, discarding tempo automation.
    /// This is what the tempo box in a transport bar does.
    #[cmd(title = "Set Tempo")]
    Set {
        bpm: f64,
    },
    /// Add or replace a tempo change at `at`.
    SetSegment {
        at: MusicalTime,
        bpm: f64,
    },
    RemoveSegment {
        at: MusicalTime,
    },
    /// Whether the tempo set at `at` goes gradually to the next one or holds
    /// until there.
    #[cmd(title = "Change Tempo Gradually")]
    SetRamp {
        at: MusicalTime,
        on: bool,
    },
    SetTimeSignature {
        at: MusicalTime,
        #[param(min = 1, max = 32)]
        numer: u8,
        #[param(min = 1, max = 32)]
        denom: u8,
    },
}

/// The tempo map changed.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum TempoEvent {
    MapChanged { map: TempoMap },
}

impl Document {
    pub(crate) fn apply_tempo(&mut self, cmd: TempoCommand) -> Vec<Event> {
        use TempoCommand as C;
        match cmd {
            C::Set { bpm } => {
                if !bpm.is_finite() || bpm <= 0.0 {
                    return reject(format!("tempo must be finite and > 0, got {bpm}"));
                }
                self.tempo = TempoMap::constant(bpm);
            }
            C::SetSegment { at, bpm } => {
                if at < MusicalTime::ZERO {
                    return reject(format!("tempo segment must be at or after 0, got {at}"));
                }
                if !bpm.is_finite() || bpm <= 0.0 {
                    return reject(format!("tempo must be finite and > 0, got {bpm}"));
                }
                self.tempo.set_tempo_at(at, bpm);
            }
            C::RemoveSegment { at } => {
                // Segment 0 is structural: the map has to say what the tempo is
                // before the first change, and there is nothing to fall back to.
                if at <= MusicalTime::ZERO {
                    return reject("the tempo anchor at the start cannot be removed".into());
                }
                if !self.tempo.remove_segment_at(at) {
                    return reject(format!("no tempo segment at {at}"));
                }
            }
            C::SetRamp { at, on } => {
                if !self.tempo.set_ramp_at(at, on) {
                    return reject(format!("no tempo segment at {at}"));
                }
            }
            C::SetTimeSignature { at, numer, denom } => {
                if at < MusicalTime::ZERO {
                    return reject(format!("time signature must be at or after 0, got {at}"));
                }
                if numer == 0 || numer > 32 || denom == 0 || denom > 32 {
                    return reject(format!(
                        "time signature {numer}/{denom} out of range (1..=32)"
                    ));
                }
                self.tempo.set_meter_at(at, numer, denom);
            }
        }
        vec![TempoEvent::MapChanged {
            map: self.tempo.clone(),
        }
        .into()]
    }

    pub(crate) fn fold_tempo(&mut self, ev: &TempoEvent) {
        match ev {
            TempoEvent::MapChanged { map } => self.tempo = map.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// diff support
// ---------------------------------------------------------------------------

use crate::diff::emit;

pub(crate) fn diff_tempo(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    if work.tempo != new.tempo {
        emit(
            events,
            work,
            TempoEvent::MapChanged {
                map: new.tempo.clone(),
            }
            .into(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setting_a_flat_tempo_discards_automation() {
        // Deliberate: the transport-bar tempo box means "the whole piece is this
        // fast", and silently keeping a later ramp would contradict it.
        let mut d = Document::default();
        d.apply(TempoCommand::SetSegment {
            at: MusicalTime::BEAT * 8,
            bpm: 90.0,
        });
        assert_eq!(d.tempo.segments().len(), 2);
        d.apply(TempoCommand::Set { bpm: 150.0 });
        assert_eq!(d.tempo.segments().len(), 1);
        assert_eq!(d.tempo.bpm_at_tick(MusicalTime::BEAT * 8), 150.0);
    }

    #[test]
    fn a_ramp_is_asked_for_where_a_tempo_is_set() {
        let mut d = Document::default();
        let at = MusicalTime::BEAT * 8;
        d.apply(TempoCommand::SetSegment { at, bpm: 160.0 });
        let start = MusicalTime::ZERO;
        d.apply(TempoCommand::SetRamp {
            at: start,
            on: true,
        });
        let half = MusicalTime::BEAT * 4;
        assert_eq!(d.tempo.bpm_at_tick(half), 140.0);
        d.apply(TempoCommand::SetRamp {
            at: start,
            on: false,
        });
        assert_eq!(d.tempo.bpm_at_tick(half), 120.0);
        let evs = d.apply(TempoCommand::SetRamp { at: half, on: true });
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
    }

    #[test]
    fn the_anchor_segment_cannot_be_removed() {
        let mut d = Document::default();
        let evs = d.apply(TempoCommand::RemoveSegment {
            at: MusicalTime::ZERO,
        });
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
        assert_eq!(d.tempo.segments().len(), 1);
    }

    #[test]
    fn an_absurd_time_signature_is_refused() {
        let mut d = Document::default();
        for (numer, denom) in [(0, 4), (4, 0), (99, 4), (4, 99)] {
            let evs = d.apply(TempoCommand::SetTimeSignature {
                at: MusicalTime::ZERO,
                numer,
                denom,
            });
            assert!(
                matches!(evs.as_slice(), [Event::Rejected { .. }]),
                "{numer}/{denom}"
            );
        }
        assert_eq!(d.tempo.time_sig_at_tick(MusicalTime::ZERO), (4, 4));
    }

    #[test]
    fn a_removed_segment_has_to_exist() {
        let mut d = Document::default();
        d.apply(TempoCommand::SetSegment {
            at: MusicalTime::BEAT * 4,
            bpm: 60.0,
        });
        assert!(
            matches!(
                d.apply(TempoCommand::RemoveSegment {
                    at: MusicalTime::BEAT * 5
                })
                .as_slice(),
                [Event::Rejected { .. }]
            ),
            "near-miss positions do not round onto a segment — ticks compare exactly"
        );
        assert_eq!(d.tempo.segments().len(), 2);
        d.apply(TempoCommand::RemoveSegment {
            at: MusicalTime::BEAT * 4,
        });
        assert_eq!(d.tempo.segments().len(), 1);
    }
}
