//! Turning a performance back into notes — and into the shapes around them.
//!
//! The engine streams a MIDI recording as it happens — one
//! [`CapturedEvent`](applause_engine::CapturedEvent) per message, stamped with
//! the frame it landed on — and stops there. What arrives is therefore a list of
//! *edges*, and a document holds *notes*: things with a length. Pairing them is
//! this module, and it is here rather than in the engine because it is variable
//! work over a growable list, which is the shape that must not happen under a
//! deadline.
//!
//! # Notes are clip-shaped and controllers are lane-shaped
//!
//! A performance is not only notes. A hand on a mod wheel, a foot on a sustain
//! pedal, a thumb on the pitch bender: all of it is played at the same time as
//! the notes and none of it belongs in a clip, because it is a *curve* — it has
//! a value at every instant and no length. So [`assemble`] makes notes and
//! [`controllers`] makes automation, out of the same list of events, and the
//! session commits both as one edit.

use std::collections::BTreeMap;

use applause_model::automation::AutomationTarget;
use applause_plugin::NoteEvent;

/// One note as it was played, in frames from the start of the pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Played {
    pub pitch: u8,
    /// Normalized `[0, 1]`, as the document wants it.
    pub velocity: f32,
    /// Counted from 0.
    pub channel: u8,
    pub start: u64,
    pub len: u64,
}

/// Pair the note-ons in a captured pass with their note-offs.
///
/// `events` are absolute timeline frames in arrival order; the pass ran from
/// `from` until `until`. The three decisions worth stating:
///
/// * **A note still held when the pass ends is closed at the end.** Nobody's
///   hand leaves the keys because the transport stopped, and a note with no off
///   is not representable in a document. This is also the *only* thing that
///   closes a note when the port was swapped mid-take, because the note-offs
///   that would have closed it are being sent to a port that no longer exists.
/// * **A note-on for a pitch already sounding on its channel closes the previous
///   one.** That is a retrigger, and the alternative — two overlapping notes of the same pitch
///   — is a thing a keyboard cannot express and a synth cannot play.
/// * **A note-off with nothing open is discarded.** Punching in halfway through
///   a held note gives one, and inventing a note that starts when recording
///   started would put a note in the document that nobody played.
///
/// Output is ordered by position, then pitch — the order they are looked at in,
/// not the order they finished in.
pub fn assemble(events: &[(u64, NoteEvent)], from: u64, until: u64) -> Vec<Played> {
    // By channel and pitch, so a retrigger can find what it replaces.
    type Open = BTreeMap<(u8, u8), (u64, f32)>;
    let mut open = Open::new();
    let mut out = Vec::new();

    let close = |open: &mut Open, key: (u8, u8), at: u64, out: &mut Vec<_>| {
        let Some((on, velocity)) = open.remove(&key) else {
            return;
        };
        out.push(Played {
            pitch: key.1,
            velocity,
            channel: key.0,
            start: on.saturating_sub(from),
            // At least one frame: a note whose on and off land in the same block
            // is a real note played very fast, and a zero-length one would be
            // dropped by the compiler as a clip-boundary artefact.
            len: at.saturating_sub(on).max(1),
        });
    };

    for &(at, ev) in events {
        let at = at.max(from);
        match ev {
            NoteEvent::On {
                pitch,
                velocity,
                channel,
                ..
            } => {
                close(&mut open, (channel, pitch), at, &mut out);
                open.insert((channel, pitch), (at, velocity));
            }
            NoteEvent::Off { pitch, channel, .. } => {
                close(&mut open, (channel, pitch), at, &mut out)
            }
            // Not notes. See the module note.
            _ => {}
        }
    }
    let end = until.max(from);
    while let Some((&key, _)) = open.first_key_value() {
        close(&mut open, key, end, &mut out);
    }

    out.sort_by_key(|p| (p.start, p.pitch, p.channel));
    out
}

/// Take out of a pass the notes that were struck for the one after it: from
/// `from` on, a moment before the loop came round, and still held at its `end`.
/// The next has them, on its first beat.
pub fn leave_to_the_next(played: &mut Vec<Played>, from: u64, end: u64) {
    played.retain(|p| p.start < from || p.start + p.len < end);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(at: u64, pitch: u8) -> (u64, NoteEvent) {
        (
            at,
            NoteEvent::On {
                frame: 0,
                pitch,
                velocity: 0.8,
                channel: 0,
            },
        )
    }
    fn off(at: u64, pitch: u8) -> (u64, NoteEvent) {
        (at, NoteEvent::Off { frame: 0, pitch, channel: 0 })
    }

    #[test]
    fn a_note_is_its_on_and_its_off() {
        let played = assemble(&[on(100, 60), off(400, 60)], 100, 900);
        assert_eq!(
            played,
            vec![Played {
                pitch: 60,
                velocity: 0.8,
                start: 0,
                len: 300,
                channel: 0,
            }]
        );
    }

    #[test]
    fn one_key_on_two_channels_is_two_notes_at_once() {
        let on = |at, channel| {
            let (frame, pitch, velocity) = (0, 60, 0.8);
            (at, NoteEvent::On { frame, pitch, velocity, channel })
        };
        let off = |at, channel| (at, NoteEvent::Off { frame: 0, pitch: 60, channel });
        let played = assemble(&[on(0, 0), on(10, 9), off(50, 0), off(90, 9)], 0, 100);
        let all: Vec<_> = played.iter().map(|p| (p.start, p.len, p.channel)).collect();
        assert_eq!(all, [(0, 50, 0), (10, 80, 9)]);
    }

    #[test]
    fn positions_are_relative_to_the_start_of_the_pass() {
        // The clip goes at `from`; a note inside it is measured from there, not
        // from zero, or every recording made away from the top of the timeline
        // would have its notes pushed to the far end of it.
        let played = assemble(&[on(48_000, 64), off(48_500, 64)], 48_000, 96_000);
        assert_eq!(played[0].start, 0);
        assert_eq!(played[0].len, 500);
    }

    #[test]
    fn a_note_still_held_when_the_pass_ends_is_closed_at_the_end() {
        let played = assemble(&[on(0, 60)], 0, 1_000);
        assert_eq!(
            played,
            vec![Played {
                pitch: 60,
                velocity: 0.8,
                start: 0,
                len: 1_000,
                channel: 0,
            }]
        );
    }

    #[test]
    fn a_second_on_for_a_sounding_pitch_retriggers_rather_than_overlapping() {
        let played = assemble(&[on(0, 60), on(500, 60), off(800, 60)], 0, 1_000);
        assert_eq!(
            played.len(),
            2,
            "two notes, not one long one and not an overlap"
        );
        assert_eq!((played[0].start, played[0].len), (0, 500));
        assert_eq!((played[1].start, played[1].len), (500, 300));
    }

    #[test]
    fn an_off_with_nothing_sounding_is_discarded() {
        // Punching in halfway through a held note. The alternative — a note
        // starting where recording started — is one nobody played.
        assert!(assemble(&[off(100, 60)], 0, 1_000).is_empty());
    }

    #[test]
    fn a_note_shorter_than_a_frame_survives_as_one_frame() {
        let played = assemble(&[on(100, 60), off(100, 60)], 0, 1_000);
        assert_eq!(
            played[0].len, 1,
            "a zero-length note is dropped by the compiler"
        );
    }

    #[test]
    fn a_chord_comes_back_as_a_chord() {
        let played = assemble(
            &[
                on(0, 60),
                on(0, 64),
                on(0, 67),
                off(96, 67),
                off(96, 60),
                off(96, 64),
            ],
            0,
            200,
        );
        assert_eq!(
            played.iter().map(|p| p.pitch).collect::<Vec<_>>(),
            vec![60, 64, 67]
        );
        assert!(played.iter().all(|p| p.start == 0 && p.len == 96));
    }

    #[test]
    fn notes_come_back_in_position_order_not_the_order_they_finished_in() {
        // Two overlapping notes: the second one starts later and ends first, so
        // arrival order and position order disagree.
        let played = assemble(&[on(0, 60), on(50, 62), off(60, 62), off(500, 60)], 0, 600);
        assert_eq!(
            played.iter().map(|p| p.start).collect::<Vec<_>>(),
            vec![0, 50]
        );
    }

    #[test]
    fn velocity_arrives_normalized() {
        let played = assemble(
            &[
                (
                    0,
                    NoteEvent::On {
                        frame: 0,
                        pitch: 60,
                        velocity: 0.25,
                        channel: 0,
                    },
                ),
                off(10, 60),
            ],
            0,
            100,
        );
        assert_eq!(played[0].velocity, 0.25);
    }

    #[test]
    fn what_is_not_a_note_is_not_a_note() {
        // CC and bend belong in a lane, and there is nowhere to put them yet.
        let played = assemble(
            &[
                (
                    0,
                    NoteEvent::Cc {
                        frame: 0,
                        controller: 1,
                        value: 64,
                    },
                ),
                (
                    0,
                    NoteEvent::PitchBend {
                        frame: 0,
                        value: 200,
                    },
                ),
            ],
            0,
            100,
        );
        assert!(played.is_empty());
    }

    #[test]
    fn a_pass_nobody_played_assembles_to_nothing() {
        assert!(assemble(&[], 0, 48_000).is_empty());
    }
}

/// One controller's movement during a pass, in the units its lane is measured
/// in and in frames from the start of the pass.
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    pub target: AutomationTarget,
    pub points: Vec<(u64, f64)>,
}

/// Take everything that is *not* a note out of a captured pass.
///
/// The three decisions:
///
/// * **Each kind gets its own lane**, and pitch bend gets its own target rather
///   than a CC number: it is a different message with fourteen bits in it, and a
///   wheel recorded into a 0–127 lane would come back a hundred and
///   twenty-eighth as expressive as it was played.
/// * **A repeat is not a move.** A controller sends its current value
///   continuously while it is being held, so a two-second hold on a wheel is a
///   thousand identical messages; keeping them would be a thousand breakpoints
///   describing a straight line. Consecutive duplicates are dropped, which is
///   the cheap half of thinning — a curve simplifier that also drops points on
///   a *straight* line is a nicety and this is the correctness.
/// * **A program change is not a curve.** It selects a patch; a lane
///   interpolating between patch 3 and patch 9 would play patches 4 to 8 on the
///   way, which is not a thing anybody means. It is dropped, and a performance
///   that changed patch records the notes and not the change.
///
/// Lanes come back in the order they were first touched, so the result is a
/// function of what was played and not of a hash.
pub fn controllers(events: &[(u64, NoteEvent)], from: u64) -> Vec<Moved> {
    let mut out: Vec<Moved> = Vec::new();
    for &(at, ev) in events {
        let (target, value) = match ev {
            NoteEvent::Cc {
                controller, value, ..
            } => (AutomationTarget::MidiCc { controller }, value as f64),
            NoteEvent::PitchBend { value, .. } => (AutomationTarget::PitchBend, value as f64),
            NoteEvent::ChannelPressure { value, .. } => {
                (AutomationTarget::Aftertouch, value as f64)
            }
            // A keyboard sends no note expression (it is not MPE), and one
            // would be the note's own curve rather than a lane's.
            NoteEvent::On { .. }
            | NoteEvent::Off { .. }
            | NoteEvent::ProgramChange { .. }
            | NoteEvent::Expression { .. }
            | NoteEvent::Mark { .. }
            | NoteEvent::Length { .. }
            | NoteEvent::Slur { .. } => continue,
        };
        let lane = match out.iter_mut().find(|m| m.target == target) {
            Some(lane) => lane,
            None => {
                out.push(Moved {
                    target,
                    points: Vec::new(),
                });
                out.last_mut().expect("just pushed")
            }
        };
        if lane.points.last().map(|(_, v)| *v) == Some(value) {
            continue;
        }
        lane.points.push((at.saturating_sub(from), value));
    }
    out
}

#[cfg(test)]
mod controller_tests {
    use super::*;

    fn cc(at: u64, controller: u8, value: u8) -> (u64, NoteEvent) {
        (
            at,
            NoteEvent::Cc {
                frame: 0,
                controller,
                value,
            },
        )
    }

    #[test]
    fn each_kind_of_shaping_gets_its_own_lane() {
        let played = [
            cc(100, 1, 20),
            (
                110,
                NoteEvent::PitchBend {
                    frame: 0,
                    value: -4096,
                },
            ),
            (
                120,
                NoteEvent::ChannelPressure {
                    frame: 0,
                    value: 90,
                },
            ),
            cc(130, 64, 127),
        ];
        let moved = controllers(&played, 100);
        assert_eq!(
            moved.iter().map(|m| m.target).collect::<Vec<_>>(),
            vec![
                AutomationTarget::MidiCc { controller: 1 },
                AutomationTarget::PitchBend,
                AutomationTarget::Aftertouch,
                AutomationTarget::MidiCc { controller: 64 },
            ],
            "in the order they were first touched"
        );
        assert_eq!(
            moved[0].points,
            vec![(0, 20.0)],
            "positions are from the pass start"
        );
        assert_eq!(
            moved[1].points,
            vec![(10, -4096.0)],
            "a bend keeps its fourteen bits"
        );
        assert_eq!(moved[2].points, vec![(20, 90.0)]);
    }

    #[test]
    fn a_controller_repeating_itself_is_one_point() {
        // A wheel held still sends its value continuously — a two-second hold is
        // a thousand identical messages, and a thousand breakpoints describing a
        // straight line is a curve nobody can edit.
        let mut played = vec![cc(0, 1, 0)];
        played.extend((1..500).map(|i| cc(i, 1, 64)));
        played.push(cc(500, 1, 0));

        let moved = controllers(&played, 0);
        assert_eq!(moved.len(), 1);
        assert_eq!(moved[0].points, vec![(0, 0.0), (1, 64.0), (500, 0.0)]);
    }

    #[test]
    fn a_program_change_is_not_a_curve() {
        // Interpolating from patch 3 to patch 9 would play patches 4 through 8
        // on the way there.
        let played = [
            (
                0,
                NoteEvent::ProgramChange {
                    frame: 0,
                    program: 3,
                    channel: 0,
                },
            ),
            (
                10,
                NoteEvent::ProgramChange {
                    frame: 0,
                    program: 9,
                    channel: 0,
                },
            ),
        ];
        assert!(controllers(&played, 0).is_empty());
    }

    #[test]
    fn the_notes_and_the_shaping_come_out_of_the_same_list() {
        // Both functions read the whole pass and take what is theirs, so a hand
        // playing chords while the other works the wheel loses neither.
        let played = [
            (
                0,
                NoteEvent::On {
                    frame: 0,
                    pitch: 60,
                    velocity: 0.8,
                    channel: 0,
                },
            ),
            cc(10, 1, 40),
            (
                20,
                NoteEvent::Off {
                    frame: 0,
                    pitch: 60,
                    channel: 0,
                },
            ),
        ];
        assert_eq!(assemble(&played, 0, 30).len(), 1);
        assert_eq!(
            controllers(&played, 0),
            vec![Moved {
                target: AutomationTarget::MidiCc { controller: 1 },
                points: vec![(10, 40.0)],
            }]
        );
    }
}
