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
//! session commits both as one edit. What a keyboard says of one key alone, how
//! hard it is pressed and how fast it came up, is the note's own.

use std::collections::{BTreeMap, BTreeSet};

use applause_model::automation::{AutomationTarget, Message};
use applause_model::curve::Interp;
use applause_model::note::{ExprPoint, Join};
use applause_plugin::{NoteEvent, NoteExpr};
use applause_time::MusicalTime;

/// One note as it was played, in frames from the start of the pass.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Played {
    pub pitch: u8,
    /// Normalized `[0, 1]`, as the document wants it.
    pub velocity: f32,
    /// Counted from 0.
    pub channel: u8,
    pub start: u64,
    pub len: u64,
    /// How fast the key came up, `[0, 1]`; 0 if the keyboard did not say.
    pub release: f32,
    /// How hard the key was pressed while it was down, from the keyboards that
    /// tell each key's: frames from the note's start, and `[0, 1]`.
    pub pressed: Vec<(u64, f32)>,
    /// Likewise how far its finger bent it, in semitones, and how far it slid up the key.
    pub bent: Vec<(u64, f32)>,
    pub slid: Vec<(u64, f32)>,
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
    type Open = BTreeMap<(u8, u8), Played>;
    let mut open = Open::new();
    let mut out = Vec::new();

    let close = |open: &mut Open, key: (u8, u8), at: u64, out: &mut Vec<_>| {
        let Some(note) = open.remove(&key) else {
            return;
        };
        out.push(Played {
            // At least one frame: a note whose on and off land in the same block
            // is a real note played very fast, and a zero-length one would be
            // dropped by the compiler as a clip-boundary artefact.
            len: at.saturating_sub(from).saturating_sub(note.start).max(1),
            ..note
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
                let note = Played {
                    pitch,
                    velocity,
                    channel,
                    start: at.saturating_sub(from),
                    ..Default::default()
                };
                open.insert((channel, pitch), note);
            }
            NoteEvent::Off { pitch, channel, .. } => {
                close(&mut open, (channel, pitch), at, &mut out)
            }
            NoteEvent::Lift {
                pitch,
                velocity,
                channel,
                ..
            } => {
                if let Some(note) = open.get_mut(&(channel, pitch)) {
                    note.release = velocity;
                }
            }
            NoteEvent::Expression {
                pitch, which, value, ..
            } => {
                for note in open.values_mut().filter(|n| n.pitch == pitch) {
                    let now = at.saturating_sub(from).saturating_sub(note.start);
                    let said = match which {
                        NoteExpr::Pressure => &mut note.pressed,
                        NoteExpr::Tuning => &mut note.bent,
                        NoteExpr::Modulation => &mut note.slid,
                    };
                    match said.last_mut() {
                        // It is at rest until it is moved.
                        None if value == 0.0 => {}
                        Some(p) if p.1 == value => {}
                        Some(p) if p.0 == now => p.1 = value,
                        _ => said.push((now, value)),
                    }
                }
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

/// How hard a key was pressed, as a note's line: each value holds until the
/// next, and it is at rest until the first.
pub fn pressing(said: impl Iterator<Item = (MusicalTime, f32)>) -> Vec<ExprPoint> {
    let held = Join {
        interp: Interp::Hold,
        ..Join::STRAIGHT
    };
    let mut points: Vec<ExprPoint> = Vec::new();
    for (at, value) in said {
        match points.last_mut() {
            Some(last) if last.at == at => last.value = value,
            None if at > MusicalTime::ZERO => {
                points.push(ExprPoint::new(MusicalTime::ZERO, 0.0).joined(held));
                points.push(ExprPoint::new(at, value).joined(held));
            }
            _ => points.push(ExprPoint::new(at, value).joined(held)),
        }
    }
    points
}

/// What a finger did to its note as the few points a hand would have drawn it with: a
/// keyboard says it hundreds of times a second. The line between them is never further
/// than `near` from what was played. At rest until the first of `said`, and where nothing
/// was said for a while nothing moved. None where it never went as far as `near`.
pub fn drawn(said: &[(u64, f32)], rate: f32, near: f32) -> Vec<(u64, f32)> {
    if said.iter().all(|(_, v)| v.abs() < near) {
        return Vec::new();
    }
    let still = (STILL * rate) as u64;
    let mut all: Vec<(u64, f32)> = Vec::with_capacity(said.len() + 2);
    for &(at, value) in said {
        let last = all.last().copied().unwrap_or((0, 0.0));
        if at > 0 && all.is_empty() {
            all.push(last);
        }
        if at - last.0 > still {
            all.push((at - still / 2, last.1));
        }
        all.push((at, value));
    }
    // The point that is furthest from the line between two that stay does too, until
    // none is far.
    let mut kept = vec![false; all.len()];
    let mut between = vec![(0, all.len() - 1)];
    while let Some((a, b)) = between.pop() {
        (kept[a], kept[b]) = (true, true);
        let (from, to) = (all[a], all[b]);
        let wide = (to.0 - from.0).max(1) as f32;
        let off = |p: (u64, f32)| (from.1 + (to.1 - from.1) * (p.0 - from.0) as f32 / wide - p.1).abs();
        let inside = (a + 1..b).map(|k| (k, off(all[k])));
        let furthest = inside.max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((k, _)) = furthest.filter(|(_, off)| *off > near) {
            between.extend([(a, k), (k, b)]);
        }
    }
    all.into_iter().zip(kept).filter_map(|(p, kept)| kept.then_some(p)).collect()
}

/// A finger that says nothing for this long has not moved, in seconds: every such keyboard
/// says something ten times as often while it has.
const STILL: f32 = 0.05;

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
                ..Default::default()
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
                ..Default::default()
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
                        channel: 0,
                    },
                ),
                (
                    0,
                    NoteEvent::PitchBend {
                        frame: 0,
                        value: 200,
                        channel: 0,
                    },
                ),
            ],
            0,
            100,
        );
        assert!(played.is_empty());
    }

    #[test]
    fn a_bend_of_hundreds_of_messages_is_a_few_points_near_all_of_them() {
        // Nothing for half a second, two semitones up over a second, and a vibrato of
        // six waves a second after it.
        let bend = |k: u64| match k {
            0..=200 => k as f32 / 100.0,
            _ => 2.0 + 0.3 * ((k - 200) as f32 / 200.0 * 6.0 * std::f32::consts::TAU).sin(),
        };
        let said: Vec<(u64, f32)> = (1..=400).map(|k| (24_000 + k * 240, bend(k))).collect();
        let drawn = drawn(&said, 48_000.0, 0.04);
        assert!(drawn.len() < 60, "{}", drawn.len());
        assert_eq!(drawn[0], (0, 0.0));
        assert!(drawn[1].0 > 20_000 && drawn[1].1 < 0.05, "{:?}", drawn[1]);
        for (at, value) in said {
            let k = drawn.partition_point(|p| p.0 <= at).clamp(1, drawn.len() - 1);
            let (a, b) = (drawn[k - 1], drawn[k]);
            let on = a.1 + (b.1 - a.1) * (at - a.0) as f32 / (b.0 - a.0) as f32;
            assert!((on - value).abs() < 0.041, "{at}: {value} {on}");
        }
        assert!(super::drawn(&[(0, 0.01), (500, 0.02)], 48_000.0, 0.04).is_empty());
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
/// * **What was played on one channel is for all of them**, as a wheel is with
///   a keyboard on whichever channel it happens to send. What was played on
///   several, by a keyboard that is split or a sequencer, keeps them apart: a
///   lane for each channel that moved something. A program change always says
///   whose sound it is.
///
/// Lanes come back in the order they were first touched, so the result is a
/// function of what was played and not of a hash.
pub fn controllers(events: &[(u64, NoteEvent)], from: u64) -> Vec<Moved> {
    let mut out: Vec<Moved> = Vec::new();
    let several = channels(events.iter().map(|(_, ev)| ev)).len() > 1;
    for &(at, ev) in events {
        let (message, channel, value) = match ev {
            NoteEvent::Cc {
                controller,
                value,
                channel,
                ..
            } => (Message::Cc { controller }, channel, f64::from(value)),
            NoteEvent::PitchBend { value, channel, .. } => {
                (Message::PitchBend, channel, f64::from(value))
            }
            NoteEvent::ChannelPressure { value, channel, .. } => {
                (Message::Aftertouch, channel, f64::from(value))
            }
            NoteEvent::ProgramChange {
                program, channel, ..
            } => (Message::Program, channel, f64::from(program)),
            // What is said of one note is the note's own.
            NoteEvent::On { .. }
            | NoteEvent::Off { .. }
            | NoteEvent::Lift { .. }
            | NoteEvent::Expression { .. }
            | NoteEvent::Mark { .. }
            | NoteEvent::Length { .. }
            | NoteEvent::Slur { .. } => continue,
        };
        let one = several || message == Message::Program;
        let target = message.on(one.then_some(channel));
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

/// The channels a performance is on.
pub fn channels<'a>(events: impl Iterator<Item = &'a NoteEvent>) -> BTreeSet<u8> {
    let of = |ev: &NoteEvent| match *ev {
        NoteEvent::On { channel, .. }
        | NoteEvent::Cc { channel, .. }
        | NoteEvent::PitchBend { channel, .. }
        | NoteEvent::ChannelPressure { channel, .. }
        | NoteEvent::ProgramChange { channel, .. } => Some(channel),
        _ => None,
    };
    events.filter_map(of).collect()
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
                channel: 0,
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
                    channel: 0,
                },
            ),
            (
                120,
                NoteEvent::ChannelPressure {
                    frame: 0,
                    value: 90,
                    channel: 0,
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
    fn a_program_change_is_for_its_own_channel() {
        let program = |at, program| {
            let (frame, channel) = (0, 4);
            (at, NoteEvent::ProgramChange { frame, program, channel })
        };
        let moved = controllers(&[program(0, 3), program(10, 9), program(12, 9)], 0);
        let target = AutomationTarget::OnChannel {
            channel: 4,
            message: Message::Program,
        };
        let points = vec![(0, 3.0), (10, 9.0)];
        assert_eq!(moved, [Moved { target, points }]);
    }

    #[test]
    fn what_was_played_on_several_channels_is_kept_apart() {
        let on = |channel, value| {
            let (frame, controller) = (0, 7);
            (0, NoteEvent::Cc { frame, controller, value, channel })
        };
        let targets = |played: &[(u64, NoteEvent)]| -> Vec<_> {
            controllers(played, 0).iter().map(|m| m.target).collect()
        };
        let volume = Message::Cc { controller: 7 };
        assert_eq!(targets(&[on(3, 1), on(3, 2)]), [volume.on(None)]);
        assert_eq!(
            targets(&[on(3, 1), on(4, 2)]),
            [volume.on(Some(3)), volume.on(Some(4))]
        );
    }

    #[test]
    fn what_is_said_of_a_key_is_its_notes() {
        let (frame, pitch, channel) = (0, 60, 0);
        let pressed = |at, value| {
            let which = NoteExpr::Pressure;
            (at, NoteEvent::Expression { frame, pitch, which, value })
        };
        let played = [
            (100, NoteEvent::On { frame, pitch, velocity: 0.5, channel }),
            pressed(110, 0.0),
            pressed(120, 0.25),
            pressed(130, 0.25),
            pressed(140, 0.5),
            (200, NoteEvent::Lift { frame, pitch, velocity: 0.75, channel }),
            (200, NoteEvent::Off { frame, pitch, channel }),
        ];
        let notes = assemble(&played, 100, 300);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].release, 0.75);
        assert_eq!(notes[0].pressed, [(20, 0.25), (40, 0.5)]);
        assert!(controllers(&played, 100).is_empty());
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
