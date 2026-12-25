//! **MIDI learn** — a hardware controller wired to something in the document.
//!
//! A [`CcBinding`] maps one Control Change number onto an
//! [`AutomationTarget`] on one track, scaled into `[min, max]`. It is part of
//! the *document*, not the user's preferences: which knob drives which parameter
//! is a property of the piece, and a collaborator opening the project should
//! find the same mapping.
//!
//! One binding per CC number. That is a real constraint rather than an
//! oversight: a controller sending CC 7 has one physical position, and letting
//! it drive two parameters means the second one is silently along for the ride.

use serde::{Deserialize, Serialize};

use crate::automation::AutomationTarget;
#[cfg(test)]
use crate::automation::{GAIN_MAX, GAIN_MIN};
use crate::command::Commands;
use crate::document::{reject, Document, Event};
use crate::ids::TrackId;

/// An incoming CC wired to a target.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct CcBinding {
    pub cc: u8,
    pub track: TrackId,
    pub target: AutomationTarget,
    pub min: f64,
    pub max: f64,
}

impl CcBinding {
    /// Map a raw 0–127 CC value onto this binding's range.
    ///
    /// The single definition of that mapping: whatever applies a live knob and
    /// whatever records the same move into a lane both call this, so a bound
    /// control drives and *records* the identical value.
    ///
    /// **The knob sweeps the control's travel, not its numbers.** Gain is not
    /// linear in dB — see [`AutomationTarget::travel`], the one statement of
    /// that curve. Mapping a hardware knob
    /// linearly onto −60…+12 dB puts unity at 91% of its throw and spends the
    /// bottom half of it below −24 dB, where a decibel is not a decision anyone
    /// makes; a hardware fader and the one on screen would then be at visibly
    /// different heights for the same gain. Both endpoints still land exactly,
    /// so a knob at either end is at either end.
    ///
    /// A plugin parameter is the exception, and it is the same exception as
    /// everywhere else ([`AutomationTarget::needs_scale`]): its range is the
    /// plugin's to know, this binding carries it, and the shape in between is
    /// not the document's business — so that one is linear across the span it
    /// was given.
    pub fn map_value(&self, value: u8) -> f64 {
        if self.target.needs_scale() {
            return map_cc_value(value, self.min, self.max);
        }
        let (lo, hi) = (self.target.travel(self.min), self.target.travel(self.max));
        self.target
            .value(lo + (f64::from(value) / 127.0) * (hi - lo))
    }
}

/// Linearly map a raw 0–127 CC value onto `[min, max]`, for callers holding a
/// bare range rather than a whole binding.
pub fn map_cc_value(value: u8, min: f64, max: f64) -> f64 {
    min + (f64::from(value) / 127.0) * (max - min)
}

/// MIDI-learn editing.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "learn", category = Project)]
pub enum LearnCommand {
    #[cmd(title = "Set MIDI Learn Binding")]
    SetCcBinding {
        #[param(min = 0, max = 127)]
        cc: u8,
        track: TrackId,
        target: AutomationTarget,
        min: f64,
        max: f64,
    },
    ClearCcBinding {
        #[param(min = 0, max = 127)]
        cc: u8,
    },
}

/// What actually changed.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum LearnEvent {
    CcBindingSet {
        cc: u8,
        track: TrackId,
        target: AutomationTarget,
        min: f64,
        max: f64,
    },
    CcBindingCleared {
        cc: u8,
    },
}

impl Document {
    pub(crate) fn apply_learn(&mut self, cmd: LearnCommand) -> Vec<Event> {
        use LearnCommand as C;
        use LearnEvent as E;
        match cmd {
            C::SetCcBinding {
                cc,
                track,
                target,
                min,
                max,
            } => {
                if cc > 127 {
                    return reject(format!("cc must be 0..=127, got {cc}"));
                }
                if !min.is_finite() || !max.is_finite() {
                    return reject("cc binding range must be finite".into());
                }
                if self.track(track).is_none() {
                    return reject(format!("no such track {track}"));
                }
                self.set_cc_binding(CcBinding {
                    cc,
                    track,
                    target,
                    min,
                    max,
                });
                vec![E::CcBindingSet {
                    cc,
                    track,
                    target,
                    min,
                    max,
                }
                .into()]
            }
            C::ClearCcBinding { cc } => {
                let before = self.cc_bindings.len();
                self.cc_bindings.retain(|b| b.cc != cc);
                if self.cc_bindings.len() == before {
                    return reject(format!("no CC binding for {cc}"));
                }
                vec![E::CcBindingCleared { cc }.into()]
            }
        }
    }

    pub(crate) fn fold_learn(&mut self, ev: &LearnEvent) {
        use LearnEvent as E;
        match ev {
            E::CcBindingSet {
                cc,
                track,
                target,
                min,
                max,
            } => {
                self.set_cc_binding(CcBinding {
                    cc: *cc,
                    track: *track,
                    target: *target,
                    min: *min,
                    max: *max,
                });
            }
            E::CcBindingCleared { cc } => self.cc_bindings.retain(|b| b.cc != *cc),
        }
    }

    /// Upsert by CC number — one binding per controller. Shared by `apply` and
    /// `fold`, so "replace" cannot become "append" on one path.
    fn set_cc_binding(&mut self, b: CcBinding) {
        match self.cc_bindings.iter_mut().find(|x| x.cc == b.cc) {
            Some(x) => *x = b,
            None => self.cc_bindings.push(b),
        }
    }
}

// ---------------------------------------------------------------------------
// diff support
// ---------------------------------------------------------------------------

use crate::diff::emit;

pub(crate) fn diff_cc_bindings(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    for wb in work.cc_bindings.clone() {
        if !new.cc_bindings.iter().any(|b| b.cc == wb.cc) {
            emit(
                events,
                work,
                LearnEvent::CcBindingCleared { cc: wb.cc }.into(),
            );
        }
    }
    for nb in &new.cc_bindings {
        if work.cc_bindings.iter().find(|b| b.cc == nb.cc) != Some(nb) {
            emit(
                events,
                work,
                LearnEvent::CcBindingSet {
                    cc: nb.cc,
                    track: nb.track,
                    target: nb.target,
                    min: nb.min,
                    max: nb.max,
                }
                .into(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::{TrackCommand, TrackKind};

    const T: TrackId = TrackId(1);

    fn doc() -> Document {
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: T,
            kind: TrackKind::Midi,
            name: "t".into(),
        });
        d
    }

    fn bind(d: &mut Document, cc: u8, target: AutomationTarget) -> Vec<Event> {
        d.apply(LearnCommand::SetCcBinding {
            cc,
            track: T,
            target,
            min: -60.0,
            max: 0.0,
        })
    }

    #[test]
    fn rebinding_a_cc_replaces_rather_than_stacks() {
        let mut d = doc();
        bind(&mut d, 7, AutomationTarget::TrackGain);
        bind(&mut d, 7, AutomationTarget::TrackPan);
        assert_eq!(d.cc_bindings.len(), 1);
        assert_eq!(d.cc_bindings[0].target, AutomationTarget::TrackPan);
    }

    #[test]
    fn a_binding_to_a_missing_track_is_refused() {
        let mut d = doc();
        let evs = d.apply(LearnCommand::SetCcBinding {
            cc: 7,
            track: TrackId(99),
            target: AutomationTarget::TrackGain,
            min: 0.0,
            max: 1.0,
        });
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
        assert!(d.cc_bindings.is_empty());
    }

    #[test]
    fn the_range_maps_the_endpoints_exactly() {
        let b = CcBinding {
            cc: 7,
            track: T,
            target: AutomationTarget::TrackGain,
            min: -60.0,
            max: 0.0,
        };
        assert_eq!(b.map_value(0), -60.0);
        assert_eq!(b.map_value(127), 0.0);
    }

    #[test]
    fn a_knob_bound_to_gain_is_where_the_fader_would_be() {
        let b = CcBinding {
            cc: 7,
            track: T,
            target: AutomationTarget::TrackGain,
            min: crate::automation::GAIN_OFF,
            max: GAIN_MAX,
        };
        // Halfway along its throw, the knob is halfway up the fader — which is
        // about −14 dB and not the −47 a linear map onto decibels would give.
        let half = b.map_value(63);
        assert!(
            (-16.0..=-9.0).contains(&half),
            "half a knob's throw read {half} dB"
        );
        assert!((AutomationTarget::TrackGain.travel(half) - 0.5).abs() < 0.01);
        // At the bottom of its throw it is off, and a binding made when a
        // fader stopped at −60 still stops there.
        assert_eq!(b.map_value(0), crate::automation::GAIN_OFF);
        let old = CcBinding { min: GAIN_MIN, ..b };
        assert_eq!(old.map_value(0), GAIN_MIN);
        assert!((old.map_value(127) - GAIN_MAX).abs() < 1e-9);
    }

    #[test]
    fn the_foot_of_a_fader_is_off_and_everything_above_it_is_where_it_was() {
        use crate::automation::{GAIN_OFF, OFF_TRAVEL};
        let fader = AutomationTarget::TrackGain;
        assert_eq!(fader.travel(GAIN_OFF), 0.0);
        assert_eq!(fader.value(0.0), GAIN_OFF);
        assert!((fader.travel(crate::automation::GAIN_KNEE) - OFF_TRAVEL).abs() < 1e-12);
        // From the knee up it is the square it always was, to the last bit.
        for db in [-53.0, -48.0, -24.0, -12.0, -6.0, 0.0, 3.0] {
            let t: f64 = (db - GAIN_MIN) / (GAIN_MAX - GAIN_MIN);
            assert_eq!(fader.travel(db), t * t, "{db} dB has moved");
        }
        assert!(fader.travel(GAIN_MIN) > 0.0 && fader.travel(GAIN_MIN) < OFF_TRAVEL);
        assert_eq!(fader.travel(GAIN_MAX), 1.0);
        let mut last = -1.0;
        for i in 0..=1060 {
            let db = GAIN_OFF + f64::from(i) * 0.1;
            let t = fader.travel(db);
            assert!(t >= last, "travel went backwards at {db} dB");
            assert!((fader.value(t) - db).abs() < 1e-6, "{db} dB came back as {}", fader.value(t));
            last = t;
        }
        // A send is shut at the foot of its own travel, as it was.
        let send = AutomationTarget::SendLevel { dest: T };
        assert_eq!(send.range().0, GAIN_MIN);
        assert_eq!(send.travel(GAIN_MIN), 0.0);
    }

    #[test]
    fn pan_is_linear_because_its_travel_is() {
        let b = CcBinding {
            cc: 10,
            track: T,
            target: AutomationTarget::TrackPan,
            min: -1.0,
            max: 1.0,
        };
        assert!(b.map_value(64).abs() < 0.02);
    }

    #[test]
    fn a_plugin_parameter_is_linear_across_the_span_it_was_given() {
        // The one target whose range the document does not know: whatever curve
        // 20 Hz–20 kHz wants is the plugin's business, not this crate's.
        let b = CcBinding {
            cc: 74,
            track: T,
            target: AutomationTarget::PluginParam {
                processor: crate::ids::ProcessorId(1),
                param: 0,
            },
            min: 20.0,
            max: 20_000.0,
        };
        assert_eq!(b.map_value(0), 20.0);
        assert_eq!(b.map_value(127), 20_000.0);
        assert!((b.map_value(63) - 9_940.0).abs() < 20.0);
    }
}
