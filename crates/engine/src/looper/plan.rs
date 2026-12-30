//! **A loop as the session compiles it**: what one lap sounds like.
//!
//! Immutable and shared by `Arc`, like the clips beside it. A program that
//! changes nothing about a loop carries the same `Arc`, and by that the audio
//! thread knows there is nothing to do.
//!
//! Lengths are in **beats** — quarter notes — because a loop is locked to the
//! song's tempo map, and which sample a lap begins on is worked out from the
//! map every time round. Added up in samples, a loop at 117 bpm would be ten
//! milliseconds out after a thousand laps.

use std::sync::Arc;

use applause_plugin::{lined_up, mark_events, NoteEvent, NoteExpr};

use crate::source::Source;

/// The shortest a loop or a layer may be, in beats.
pub const SHORTEST: f64 = 1.0 / 16.0;

/// The shortest a note is played, in beats.
///
/// A note of no length, which is what a quick key recorded into a clip
/// becomes, has to end after it begins and on another sample: on one sample
/// what ends goes first, and it would sound until the next of its pitch. A
/// thousandth of a beat is a sample or more at any tempo below some 2,500 bpm
/// at 44.1 kHz, and is no longer than a key can be tapped.
pub const INSTANT: f64 = 1.0 / 1024.0;

/// One loop.
#[derive(Clone, Debug)]
pub struct LoopPlan {
    pub id: u64,
    /// How long one lap is, in beats.
    pub len: f64,
    pub gain: f32,
    pub layers: Box<[LoopLayer]>,
}

/// One layer of a loop. Shorter than the loop, it goes round inside it; longer,
/// it is cut off where the loop ends.
#[derive(Clone, Debug)]
pub struct LoopLayer {
    /// The recording it was made from, by the number the session gave it, so a
    /// deck still playing that recording knows it has arrived. 0 for none.
    pub take: u64,
    pub len: f64,
    pub gain: f32,
    pub body: LoopBody,
}

#[derive(Clone, Debug)]
pub enum LoopBody {
    Audio {
        /// The same music made for different tempos; the nearest is played.
        /// Never empty.
        made: Box<[LoopAudio]>,
        reversed: bool,
    },
    /// Every event of one lap of the **loop**, in order, at beats from its top:
    /// see [`LoopBody::notes`]. A note held over the seam has its end before
    /// its beginning.
    Notes(Box<[(f64, NoteEvent)]>),
}

/// What a [`NoteEvent::Length`] is counted in here, in parts of a beat: how
/// many samples that is depends on the tempo it is played at, and is worked out
/// as it is.
pub(crate) const LENGTH_UNIT: f64 = 1000.0;

/// A note of a layer, at beats from the top of it.
#[derive(Clone, Debug, PartialEq)]
pub struct LoopNote {
    pub at: f64,
    pub len: f64,
    pub pitch: u8,
    pub velocity: f32,
    pub channel: u8,
    /// Its own bend and modulation: values, at beats from its start.
    pub curve: Vec<(f64, NoteExpr, f32)>,
    /// What is written on it, for an instrument that reads that.
    pub mark: String,
    /// The phrase it is part of. A round of the loop is a phrase of its own.
    pub phrase: Option<u64>,
}

impl LoopBody {
    /// The notes of a layer `len` beats long, written out for a loop of `whole`
    /// beats: again and again if the layer is shorter, cut off if it is longer.
    /// What is still sounding where the loop ends and the layer does not is cut
    /// off too; what sounds over the end of both goes on into the next lap.
    pub fn notes(len: f64, whole: f64, notes: &[LoopNote]) -> Self {
        let (len, whole) = (len.max(SHORTEST), whole.max(SHORTEST));
        let mut out = Vec::new();
        let near = 1e-6;
        // Whoever reads what is written on the notes is told how long they are.
        let read = notes.iter().any(|n| !n.mark.is_empty());
        let here: Vec<&LoopNote> = notes.iter().filter(|n| (0.0..len).contains(&n.at)).collect();
        // By ticks and a little finer: the order is all that counts.
        let when = |n: &LoopNote| (n.at * 65_536.0).round() as i64;
        let places = lined_up(&here, |n| n.phrase.map(|p| (p, when(n), n.pitch)));
        for lap in 0.. {
            let top = f64::from(lap) * len;
            if top >= whole - near {
                break;
            }
            let cut = top + len > whole + near;
            for (n, place) in here.iter().zip(&places).filter(|(_, p)| !p.passed_over) {
                let long = place.then.map_or(n.len, |k| here[k].at - n.at);
                let (on, off) = (top + n.at, top + n.at + long.clamp(INSTANT, len));
                if on >= whole - near {
                    continue;
                }
                let off = match off < whole - near {
                    true => off.max(on + near),
                    false if cut => 0.0,
                    false => (off - whole).max(0.0),
                };
                let (pitch, velocity, channel) = (n.pitch & 127, n.velocity, n.channel);
                if let Some(before) = place.after {
                    let from = here[before].pitch & 127;
                    out.push((on, NoteEvent::Slur { frame: 0, pitch, from }));
                }
                out.extend(mark_events(pitch, &n.mark).map(|ev| (on, ev)));
                if read {
                    let samples = (long.clamp(0.0, len) * LENGTH_UNIT).round() as u32;
                    out.push((
                        on,
                        NoteEvent::Length {
                            frame: 0,
                            pitch,
                            samples,
                        },
                    ));
                }
                out.push((
                    on,
                    NoteEvent::On {
                        frame: 0,
                        pitch,
                        velocity,
                        channel,
                    },
                ));
                out.push((off, NoteEvent::Off { frame: 0, pitch, channel }));
                for &(after, which, value) in &n.curve {
                    let at = on + after;
                    let at = match at < whole - near {
                        true => at,
                        false if cut => continue,
                        false => at - whole,
                    };
                    if after < long {
                        let frame = 0;
                        out.push((
                            at,
                            NoteEvent::Expression {
                                frame,
                                pitch,
                                which,
                                value,
                            },
                        ));
                    }
                }
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0).then(rank(&a.1).cmp(&rank(&b.1))));
        Self::Notes(out.into())
    }
}

/// A stretch of a source, to be fitted into a lap.
#[derive(Clone, Debug)]
pub struct LoopAudio {
    pub source: Arc<Source>,
    pub offset: u64,
    pub frames: u64,
    /// The lap this was made for, in samples. In a lap of another length it is
    /// played faster or slower.
    pub natural: f64,
}

impl LoopPlan {
    /// With lengths a lap can be made of, and without layers of nothing.
    pub fn new(id: u64, len: f64, gain: f32, layers: Vec<LoopLayer>) -> Arc<Self> {
        let sane = |len: f64| match len.is_finite() {
            true => len.max(SHORTEST),
            false => SHORTEST,
        };
        let layers = layers.into_iter().filter_map(|mut layer| {
            layer.len = sane(layer.len);
            match &mut layer.body {
                LoopBody::Audio { made, .. } if made.iter().all(|a| a.frames == 0) => return None,
                _ => {}
            }
            Some(layer)
        });
        Arc::new(Self {
            id,
            len: sane(len),
            gain,
            layers: layers.collect(),
        })
    }

    pub(crate) fn has(&self, take: u64) -> bool {
        take != 0 && self.layers.iter().any(|l| l.take == take)
    }
}

/// On one sample, what ends goes before what begins, and before both what is only
/// the way from one note to the next.
pub(crate) fn rank(ev: &NoteEvent) -> u8 {
    match ev {
        NoteEvent::Slur { .. } => 0,
        NoteEvent::Off { .. } => 1,
        NoteEvent::On { .. } => 3,
        NoteEvent::Expression { .. } => 4,
        _ => 2,
    }
}

impl LoopAudio {
    /// Played through as it is.
    pub fn whole(source: Arc<Source>) -> Self {
        let frames = source.frames() as u64;
        Self {
            source,
            offset: 0,
            frames,
            natural: frames as f64,
        }
    }
}

/// The one of `made` nearest to what a lap of `samples` needs.
#[inline]
pub(crate) fn nearest(made: &[LoopAudio], samples: f64) -> Option<&LoopAudio> {
    let off = |a: &LoopAudio| (a.natural.max(1.0) / samples.max(1.0)).ln().abs();
    made.iter()
        .filter(|a| a.frames > 0)
        .min_by(|a, b| off(a).total_cmp(&off(b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lap(len: f64, whole: f64, notes: &[(f64, f64)]) -> Vec<(f64, bool)> {
        let note = |&(at, len): &(f64, f64)| LoopNote {
            at,
            len,
            pitch: 60,
            velocity: 1.0,
            curve: Vec::new(),
            mark: String::new(),
            phrase: None,
            channel: 0,
        };
        let notes: Vec<_> = notes.iter().map(note).collect();
        let LoopBody::Notes(out) = LoopBody::notes(len, whole, &notes) else {
            unreachable!()
        };
        out.iter()
            .map(|(at, ev)| (*at, matches!(ev, NoteEvent::On { .. })))
            .collect()
    }

    #[test]
    fn a_note_held_over_the_seam_ends_in_the_next_lap() {
        assert_eq!(lap(4.0, 4.0, &[(3.0, 2.0)]), [(1.0, false), (3.0, true)]);
        // Up to the seam exactly, it ends on it, before anything begins.
        assert_eq!(lap(4.0, 4.0, &[(0.0, 4.0)]), [(0.0, false), (0.0, true)]);
    }

    #[test]
    fn a_layer_is_written_out_to_the_length_of_the_loop() {
        assert_eq!(
            lap(2.0, 4.0, &[(1.5, 1.0)]),
            [(0.5, false), (1.5, true), (2.5, false), (3.5, true)]
        );
        // Longer than the loop, it stops where the loop does.
        assert_eq!(
            lap(8.0, 4.0, &[(3.0, 3.0), (5.0, 1.0)]),
            [(0.0, false), (3.0, true)]
        );
    }

    /// The slurs of a loop of `whole` beats, and what ends and begins with them.
    #[test]
    fn a_phrase_is_a_new_one_every_time_round() {
        let note = |at, len, pitch| LoopNote {
            at,
            len,
            pitch,
            velocity: 1.0,
            curve: Vec::new(),
            mark: String::new(),
            phrase: Some(7),
            channel: 0,
        };
        let notes = [note(0.0, 0.5, 60), note(1.0, 0.5, 64)];
        let LoopBody::Notes(out) = LoopBody::notes(2.0, 4.0, &notes) else {
            unreachable!()
        };
        let out: Vec<_> = (out.iter())
            .map(|(at, ev)| match *ev {
                NoteEvent::On { pitch, .. } => (*at, "on", pitch),
                NoteEvent::Off { pitch, .. } => (*at, "off", pitch),
                NoteEvent::Slur { from, .. } => (*at, "from", from),
                ref other => panic!("not a note: {other:?}"),
            })
            .collect();
        let lap = |t: f64| {
            [
                (t, "on", 60),
                (t + 1.0, "from", 60),
                (t + 1.0, "off", 60),
                (t + 1.0, "on", 64),
                (t + 1.5, "off", 64),
            ]
        };
        assert_eq!(out, [lap(0.0), lap(2.0)].concat());
    }
}
