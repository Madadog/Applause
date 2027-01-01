//! **What is played into a take, as it is written down against a crash.**
//!
//! The session is told of each event and has the take when it ends (see
//! [`CapturedEvent`](crate::CapturedEvent)). A program that crashes before that
//! takes all of it along, so the audio thread says it a second time, to the
//! thread that writes recordings aside ([`applause_rt::capture`]), which does
//! not wait for a window to be drawn. The file it makes says all there is to
//! know of the take: its track, where it began and at what sample rate, what was
//! played and how far it had come.

use std::io;
use std::path::Path;

use applause_plugin::NoteExpr;
use applause_rt::{CaptureSink, NOTE};

use crate::id::NodeId;
use crate::{FinishedMidi, NoteEvent, OpenTake, TakeId};

/// How often it is said how far a take has come, in parts of a second: a key
/// that is held says nothing.
const OFTEN: f32 = 10.0;

/// The first byte of each: what the rest is.
const NODE: u8 = 1;
const START: u8 = 2;
const REACHED: u8 = 3;
const ON: u8 = 4;
const OFF: u8 = 5;
const CC: u8 = 6;
const BEND: u8 = 7;
const PROGRAM: u8 = 8;
const PRESSURE: u8 = 9;
const ENDED: u8 = 10;
const LEANT: u8 = 11;
const LIFT: u8 = 12;
const BENT: u8 = 13;
const SLID: u8 = 14;

/// What it is, two small numbers, a big one, and where in the song.
fn pack(what: u8, small: [u8; 2], value: [u8; 4], at: u64) -> [u8; NOTE] {
    let mut all = [0; NOTE];
    all[0] = what;
    all[1..3].copy_from_slice(&small);
    all[4..8].copy_from_slice(&value);
    all[8..].copy_from_slice(&at.to_le_bytes());
    all
}

fn pack_event(at: u64, ev: NoteEvent) -> Option<[u8; NOTE]> {
    let small = |what, a, b| Some(pack(what, [a, b], [0; 4], at));
    match ev {
        NoteEvent::On { pitch, velocity, channel, .. } => {
            Some(pack(ON, [pitch, channel], velocity.to_le_bytes(), at))
        }
        NoteEvent::Off { pitch, channel, .. } => small(OFF, pitch, channel),
        NoteEvent::Cc { controller, value, channel, .. } => {
            Some(pack(CC, [controller, value], [channel, 0, 0, 0], at))
        }
        NoteEvent::PitchBend { value, channel, .. } => {
            Some(pack(BEND, [0, channel], i32::from(value).to_le_bytes(), at))
        }
        NoteEvent::ProgramChange { program, channel, .. } => small(PROGRAM, program, channel),
        NoteEvent::ChannelPressure { value, channel, .. } => small(PRESSURE, value, channel),
        NoteEvent::Lift { pitch, velocity, channel, .. } => {
            Some(pack(LIFT, [pitch, channel], velocity.to_le_bytes(), at))
        }
        NoteEvent::Expression { pitch, which, value, .. } => {
            let what = match which {
                NoteExpr::Pressure => LEANT,
                NoteExpr::Tuning => BENT,
                NoteExpr::Modulation => SLID,
            };
            Some(pack(what, [pitch, 0], value.to_le_bytes(), at))
        }
        // No keyboard says these.
        NoteEvent::Mark { .. }
        | NoteEvent::Length { .. }
        | NoteEvent::Slur { .. } => None,
    }
}

fn unpack_event(what: u8, [a, b]: [u8; 2], value: [u8; 4]) -> Option<NoteEvent> {
    let frame = 0;
    // What a note or a program has there; zero in a file from before it had.
    let channel = b & 15;
    Some(match what {
        ON => {
            let velocity = f32::from_le_bytes(value);
            if !(0.0..=1.0).contains(&velocity) {
                return None;
            }
            NoteEvent::On { frame, pitch: a & 127, velocity, channel }
        }
        OFF => NoteEvent::Off { frame, pitch: a & 127, channel },
        CC => {
            let channel = value[0] & 15;
            NoteEvent::Cc { frame, controller: a & 127, value: b & 127, channel }
        }
        BEND => {
            let value = i32::from_le_bytes(value).clamp(-8192, 8191) as i16;
            NoteEvent::PitchBend { frame, value, channel }
        }
        PROGRAM => NoteEvent::ProgramChange { frame, program: a & 127, channel },
        PRESSURE => NoteEvent::ChannelPressure { frame, value: a & 127, channel },
        BENT => {
            let value = Some(f32::from_le_bytes(value)).filter(|v| v.abs() <= 24.0)?;
            NoteEvent::Expression { frame, pitch: a & 127, which: NoteExpr::Tuning, value }
        }
        LIFT | LEANT | SLID => {
            let how = Some(f32::from_le_bytes(value)).filter(|v| (0.0..=1.0).contains(v))?;
            let pitch = a & 127;
            match what {
                LIFT => NoteEvent::Lift { frame, pitch, velocity: how, channel },
                SLID => {
                    NoteEvent::Expression { frame, pitch, which: NoteExpr::Modulation, value: how }
                }
                _ => NoteEvent::Expression { frame, pitch, which: NoteExpr::Pressure, value: how },
            }
        }
        _ => return None,
    })
}

pub(crate) fn begun(sink: &mut CaptureSink<TakeId>, node: NodeId, take: &OpenTake, rate: f32) {
    sink.note(take.id, pack(NODE, [0; 2], [0; 4], node.0));
    sink.note(take.id, pack(START, [0; 2], rate.to_le_bytes(), take.start));
}

pub(crate) fn played(sink: &mut CaptureSink<TakeId>, take: &OpenTake, at: u64, ev: NoteEvent) {
    if let Some(said) = pack_event(at, ev) {
        sink.note(take.id, said);
    }
}

/// `take` is `more` frames longer than it was: say so if it is time to.
pub(crate) fn went_on(sink: &mut CaptureSink<TakeId>, take: &OpenTake, more: u64, rate: f32) {
    let each = ((rate / OFTEN) as u64).max(1);
    if take.frames / each != (take.frames - more) / each {
        come_to(REACHED, sink, take);
    }
}

fn come_to(what: u8, sink: &mut CaptureSink<TakeId>, take: &OpenTake) {
    sink.note(take.id, pack(what, [0; 2], [0; 4], take.start + take.frames));
}

pub(crate) fn ended(sink: &mut CaptureSink<TakeId>, take: &OpenTake) {
    come_to(ENDED, sink, take);
    sink.end_notes(take.id);
}

/// The take in the file at `path`, as far as it had come, under the number `id`,
/// in samples of `rate` whatever it was recorded at. One of which there is not
/// even the beginning is an error.
pub fn read_noted(path: &Path, id: TakeId, rate: f32) -> io::Result<FinishedMidi> {
    let (mut node, mut start, mut end, mut ended) = (None, None, 0, None);
    let mut events = Vec::new();
    let mut was = rate;
    for said in applause_rt::read_notes(path)? {
        let [what, a, b, _, v0, v1, v2, v3, place @ ..] = said;
        let at = u64::from_le_bytes(place);
        match what {
            NODE => node = Some(NodeId(at)),
            START => {
                start = Some(at);
                was = f32::from_le_bytes([v0, v1, v2, v3]);
            }
            REACHED => end = end.max(at),
            ENDED => ended = Some(at),
            _ => events.extend(unpack_event(what, [a, b], [v0, v1, v2, v3]).map(|ev| (at, ev))),
        }
    }
    let (Some(node), Some(start), true) = (node, start, was >= 1.0) else {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    };
    // One that was broken off came at least as far as what was last played. One
    // that ended did so where it says, as it is in `EngineHandle::pop_midi_take`.
    let last = events.iter().map(|(at, _)| at.saturating_add(1)).max().unwrap_or(0);
    let end = ended.unwrap_or(end.max(last)).max(start);
    let to_rate = |at: u64| match was == rate {
        true => at,
        false => (at as f64 * f64::from(rate) / f64::from(was)).round() as u64,
    };
    events.iter_mut().for_each(|(at, _)| *at = to_rate((*at).clamp(start, end)));
    let (start, end) = (to_rate(start), to_rate(end));
    Ok(FinishedMidi { node, id, start, frames: end - start, events, dropped: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_a_keyboard_says_comes_back_as_it_was() {
        let frame = 0;
        let all = [
            NoteEvent::On { frame, pitch: 60, velocity: 0.7, channel: 0 },
            NoteEvent::Cc { frame, controller: 64, value: 127, channel: 3 },
            NoteEvent::PitchBend { frame, value: -8192, channel: 4 },
            NoteEvent::ProgramChange { frame, program: 9, channel: 0 },
            NoteEvent::ChannelPressure { frame, value: 33, channel: 5 },
            NoteEvent::Lift { frame, pitch: 60, velocity: 0.25, channel: 2 },
            NoteEvent::Expression { frame, pitch: 60, which: NoteExpr::Pressure, value: 0.75 },
            NoteEvent::Expression { frame, pitch: 60, which: NoteExpr::Modulation, value: 0.5 },
            NoteEvent::Expression { frame, pitch: 60, which: NoteExpr::Tuning, value: -7.25 },
            NoteEvent::Off { frame, pitch: 60, channel: 0 },
        ];
        for ev in all {
            let said = pack_event(1 << 40, ev).unwrap();
            let v = [said[4], said[5], said[6], said[7]];
            assert_eq!(unpack_event(said[0], [said[1], said[2]], v), Some(ev));
        }
    }
}
