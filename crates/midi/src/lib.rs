//! MIDI clips and the **stacking** rule that resolves overlaps, plus Standard
//! MIDI File import/export ([`smf`]).
//!
//! Clips keep their full extent and are layered in z-order (later in the vec =
//! on top). Where clips overlap, the topmost one wins and the ones beneath are
//! masked — *non-destructively*, so deleting the top clip reveals what was
//! underneath again. (Applause governs audio clips by the same rule.)
//!
//! On any edit, a track's clips are compiled once (off the audio thread) into a
//! flat, time-sorted [`TimedNote`] list with the masking already baked in,
//! including note-offs inserted at mask boundaries so a note cut by a clip on
//! top of it doesn't hang. The realtime sequencer then just walks that list.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

use serde::{Deserialize, Serialize};

pub mod desk;
pub mod mpe;
pub mod smf;

/// A raw MIDI message captured from a live input device. `data[..len]` is the
/// channel-voice message. `Copy` so it ships wait-free over a ring, like input
/// audio samples.
#[derive(Clone, Copy, Debug)]
pub struct RawMidi {
    /// When it came, on [`clock`]: only the engine knows which frame that is.
    /// `0` where nobody looked, and it is taken to have come just now.
    pub frame: u32,
    pub data: [u8; 3],
    pub len: u8,
}

/// A message on its way out of the machine, from whoever plays to whoever holds the
/// ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sent {
    pub from: From,
    /// When the sample it goes with is asked for by the device, on [`clock`]; it is
    /// heard later than that by what the device keeps in hand. `0` for now.
    pub at: u32,
    pub data: [u8; 3],
    pub len: u8,
}

/// Who a [`Sent`] message is from, which says where it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum From {
    /// The instrument with this id. With no message in it, it has been made anew, and
    /// what the one before it has down is to end.
    Instrument(u64),
    /// The song: its clock, and where it is.
    Clock,
    /// Nobody: whatever sounds is to end, and there is no message.
    Hush,
}

/// Microseconds, on a clock of this process's that goes round every seventy
/// minutes: what a [`RawMidi`] is stamped with, and what whoever is told of one
/// compares it to. Never `0`, which is no stamp.
pub fn clock() -> u32 {
    static BEGAN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let began = BEGAN.get_or_init(std::time::Instant::now);
    stamp(began.elapsed().as_micros() as u64)
}

/// So many microseconds, as the [`clock`] says it.
pub fn stamp(micros: u64) -> u32 {
    (micros as u32).max(1)
}

pub type ClipId = u64;

/// A note inside a clip, positioned in samples relative to the clip's start.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MidiNote {
    pub pitch: u8,
    pub velocity: f32,
    pub start: u64,
    pub len: u64,
}

impl MidiNote {
    pub fn end(&self) -> u64 {
        self.start + self.len
    }
}

/// A MIDI clip on a track's timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MidiClip {
    pub id: ClipId,
    pub start: u64,
    pub len: u64,
    pub notes: Vec<MidiNote>,
}

impl MidiClip {
    pub fn new(id: ClipId, start: u64, len: u64) -> Self {
        Self {
            id,
            start,
            len,
            notes: Vec::new(),
        }
    }
    pub fn end(&self) -> u64 {
        self.start + self.len
    }
}

/// A note edge resolved onto the absolute timeline (post-masking).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    On { pitch: u8, velocity: f32 },
    Off { pitch: u8 },
}

impl Edge {
    /// Sort key so that, at one timestamp, note-offs precede note-ons (a note
    /// ending exactly where another begins must not silence the new one).
    fn order(&self) -> u8 {
        match self {
            Edge::Off { .. } => 0,
            Edge::On { .. } => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimedNote {
    pub sample: u64,
    pub edge: Edge,
}

/// Subtract a set of holes from `base`, returning the remaining sub-intervals.
fn subtract(base: (u64, u64), holes: &[(u64, u64)]) -> Vec<(u64, u64)> {
    let mut segs = vec![base];
    for &(hs, he) in holes {
        let mut next = Vec::with_capacity(segs.len() + 1);
        for (s, e) in segs {
            if he <= s || hs >= e {
                next.push((s, e)); // disjoint
            } else {
                if s < hs {
                    next.push((s, hs));
                }
                if he < e {
                    next.push((he, e));
                }
            }
        }
        segs = next;
    }
    segs
}

/// The visible (top-most) sub-intervals of each clip, after higher clips mask
/// lower ones. Returns `(clip_index, start, end)` sorted by start.
pub fn visible_intervals(clips: &[MidiClip]) -> Vec<(usize, u64, u64)> {
    let mut out = Vec::new();
    for i in 0..clips.len() {
        let base = (clips[i].start, clips[i].end());
        let holes: Vec<(u64, u64)> = clips[i + 1..].iter().map(|c| (c.start, c.end())).collect();
        for (s, e) in subtract(base, &holes) {
            if s < e {
                out.push((i, s, e));
            }
        }
    }
    out.sort_by_key(|&(_, s, _)| s);
    out
}

/// Compile a track's clips into a flat, time-sorted edge list with stacking
/// applied (notes clamped to the visible interval of their clip).
pub fn compile_events(clips: &[MidiClip]) -> Vec<TimedNote> {
    let mut evs = Vec::new();
    for (i, vs, ve) in visible_intervals(clips) {
        let clip = &clips[i];
        for note in &clip.notes {
            let ns = clip.start + note.start;
            let ne = ns + note.len;
            let cs = ns.max(vs);
            let ce = ne.min(ve);
            if cs < ce {
                evs.push(TimedNote {
                    sample: cs,
                    edge: Edge::On {
                        pitch: note.pitch,
                        velocity: note.velocity,
                    },
                });
                evs.push(TimedNote {
                    sample: ce,
                    edge: Edge::Off { pitch: note.pitch },
                });
            }
        }
    }
    evs.sort_by(|a, b| {
        a.sample
            .cmp(&b.sample)
            .then(a.edge.order().cmp(&b.edge.order()))
    });
    evs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(id: u64, start: u64, len: u64, notes: &[(u8, u64, u64)]) -> MidiClip {
        MidiClip {
            id,
            start,
            len,
            notes: notes
                .iter()
                .map(|&(p, s, l)| MidiNote {
                    pitch: p,
                    velocity: 1.0,
                    start: s,
                    len: l,
                })
                .collect(),
        }
    }

    #[test]
    fn newest_clip_masks_the_one_beneath_in_the_overlap() {
        // bottom [0,100), top [40,100) -> bottom visible only [0,40)
        let clips = vec![clip(1, 0, 100, &[]), clip(2, 40, 60, &[])];
        let vis = visible_intervals(&clips);
        assert!(
            vis.contains(&(0, 0, 40)),
            "bottom visible up to the overlap"
        );
        assert!(vis.contains(&(1, 40, 100)), "top visible over the overlap");
        assert!(!vis
            .iter()
            .any(|&(i, _, _)| i == 0 && vis.contains(&(0, 40, 100))));
    }

    #[test]
    fn deleting_the_top_clip_reveals_the_bottom_again() {
        let full = vec![clip(1, 0, 100, &[]), clip(2, 40, 60, &[])];
        let masked = visible_intervals(&full);
        assert_eq!(masked.iter().filter(|&&(i, ..)| i == 0).count(), 1); // only [0,40)

        // drop the top clip -> bottom is whole again
        let just_bottom = vec![full[0].clone()];
        let revealed = visible_intervals(&just_bottom);
        assert_eq!(revealed, vec![(0, 0, 100)]);
    }

    #[test]
    fn a_note_under_a_higher_clip_is_suppressed_and_a_boundary_note_is_cut() {
        // bottom note 60 spans [10,90); top clip covers [50,100)
        let clips = vec![clip(1, 0, 100, &[(60, 10, 80)]), clip(2, 50, 50, &[])];
        let evs = compile_events(&clips);
        // bottom note should sound [10,50) then be cut at the mask boundary
        assert!(evs.contains(&TimedNote {
            sample: 10,
            edge: Edge::On {
                pitch: 60,
                velocity: 1.0
            }
        }));
        assert!(evs.contains(&TimedNote {
            sample: 50,
            edge: Edge::Off { pitch: 60 }
        }));
        // it must NOT extend to its natural end at 90
        assert!(!evs.iter().any(|e| e.sample == 90));
    }

    #[test]
    fn top_clip_notes_play_over_the_overlap() {
        let clips = vec![
            clip(1, 0, 100, &[(48, 0, 100)]),
            clip(2, 40, 40, &[(72, 0, 40)]),
        ];
        let evs = compile_events(&clips);
        // the top note (pitch 72) plays in absolute [40,80)
        assert!(evs.contains(&TimedNote {
            sample: 40,
            edge: Edge::On {
                pitch: 72,
                velocity: 1.0
            }
        }));
        assert!(evs.contains(&TimedNote {
            sample: 80,
            edge: Edge::Off { pitch: 72 }
        }));
    }

    #[test]
    fn offs_sort_before_ons_at_the_same_sample() {
        let clips = vec![clip(1, 0, 100, &[(60, 0, 50), (62, 50, 50)])];
        let evs = compile_events(&clips);
        let at50: Vec<_> = evs.iter().filter(|e| e.sample == 50).collect();
        assert_eq!(at50.len(), 2);
        assert!(
            matches!(at50[0].edge, Edge::Off { .. }),
            "off first at a shared sample"
        );
        assert!(matches!(at50[1].edge, Edge::On { .. }));
    }
}
