//! What an effect for notes has made: what is still to come, and what has begun
//! and not ended.
//!
//! Two notes made can be the same key: a chord on C and one on G both have a G
//! in them. The instrument knows of one, so it is struck again when the second
//! comes, and ends with the last of them. Nothing here is ever lost for want of
//! room but a note that has not begun, so nothing is left sounding.

use applause_plugin::NoteEvent;

use super::told;

/// Events waiting to be played, and how much of that is kept for the ends of
/// notes.
const ROOM: usize = 4096;
const ENDS: usize = 2048;

pub struct Made {
    /// When, in samples from the beginning of the block, in order.
    later: Vec<(i64, NoteEvent)>,
    /// How many are sounding of every key of every channel.
    count: Box<[[u8; 128]; 16]>,
    /// The keys that are down in what is heard.
    down: [u8; 128],
    struck: [f32; 2],
    stir: u8,
}

impl Made {
    pub fn new() -> Self {
        Self {
            later: Vec::with_capacity(ROOM),
            count: Box::new([[0; 128]; 16]),
            down: [0; 128],
            struck: [0.0; 2],
            stir: 0,
        }
    }

    pub fn clear(&mut self) {
        self.later.clear();
        self.count.iter_mut().for_each(|c| c.fill(0));
        self.down.fill(0);
        self.stir = self.stir.wrapping_add(1);
    }

    pub fn forget_what_was_struck(&mut self) {
        self.struck = [0.0; 2];
        self.stir = 0;
    }

    /// Take note of which keys are down.
    pub fn hear(&mut self, notes: &[NoteEvent]) {
        for ev in notes {
            match *ev {
                NoteEvent::On {
                    pitch, velocity, ..
                } if velocity > 0.0 => {
                    let key = &mut self.down[pitch as usize & 127];
                    *key = key.saturating_add(1);
                    self.struck[0] = velocity;
                }
                NoteEvent::On { pitch, .. } | NoteEvent::Off { pitch, .. } => {
                    let key = &mut self.down[pitch as usize & 127];
                    *key = key.saturating_sub(1);
                }
                _ => continue,
            }
            self.stir = self.stir.wrapping_add(1);
        }
    }

    /// Play `ev` at `at`, after whatever else is to be played then. Whether
    /// there is room for it, which there always is for the end of a note that
    /// had some.
    pub fn put(&mut self, at: i64, ev: NoteEvent) -> bool {
        let ends = matches!(ev, NoteEvent::Off { .. });
        if self.later.len() >= if ends { ROOM } else { ROOM - ENDS } {
            return false;
        }
        let k = self.later.partition_point(|(when, _)| *when <= at);
        self.later.insert(k, (at, ev));
        true
    }

    /// End a note at `at` that was begun before any of this was there, unless
    /// one that is made is on the same key by then.
    pub fn end_a_stranger(&mut self, at: i64, pitch: u8, channel: u8) {
        // One struck with no force at all, which is how MIDI has it too.
        let end = NoteEvent::On {
            frame: 0,
            pitch,
            velocity: 0.0,
            channel,
        };
        self.put(at, end);
    }

    /// End everything that has an end to come at `at` already.
    pub fn end_by(&mut self, at: i64) {
        // What was to begin after that does not.
        self.later
            .retain(|(when, ev)| *when <= at || matches!(ev, NoteEvent::Off { .. }));
        for (when, _) in &mut self.later {
            *when = (*when).min(at);
        }
    }

    /// Write down what is due in the block.
    pub fn play(&mut self, out: &mut Vec<NoteEvent>, frames: u32) {
        let mut done = 0;
        for &(at, ev) in &self.later {
            // Two for one that is struck again.
            if at >= i64::from(frames) || out.capacity() - out.len() < 2 {
                break;
            }
            done += 1;
            let frame = at.max(0) as u32;
            match ev {
                NoteEvent::On {
                    pitch,
                    velocity,
                    channel,
                    ..
                } if velocity <= 0.0 => {
                    if self.count[channel as usize & 15][pitch as usize & 127] == 0 {
                        out.push(NoteEvent::Off {
                            frame,
                            pitch,
                            channel,
                        });
                    }
                    continue;
                }
                NoteEvent::On {
                    pitch,
                    velocity,
                    channel,
                    ..
                } => {
                    let many = &mut self.count[channel as usize & 15][pitch as usize & 127];
                    if *many > 0 {
                        out.push(NoteEvent::Off {
                            frame,
                            pitch,
                            channel,
                        });
                    }
                    *many = many.saturating_add(1);
                    self.struck[1] = velocity;
                }
                NoteEvent::Off { pitch, channel, .. } => {
                    let many = &mut self.count[channel as usize & 15][pitch as usize & 127];
                    *many = many.saturating_sub(1);
                    if *many > 0 {
                        continue;
                    }
                }
                _ => {}
            }
            self.stir = self.stir.wrapping_add(1);
            out.push(ev.on_frame(frame));
        }
        self.later.drain(..done);
        for (at, _) in &mut self.later {
            *at -= i64::from(frames);
        }
    }

    /// End everything at once and forget what was to come. Whether all of it
    /// went in.
    pub fn let_go(&mut self, out: &mut Vec<NoteEvent>) -> bool {
        self.later.clear();
        for (channel, keys) in self.count.iter_mut().enumerate() {
            for (pitch, many) in keys.iter_mut().enumerate().filter(|(_, many)| **many > 0) {
                // Half of the room is for what is let by after these.
                if out.len() * 2 >= out.capacity() {
                    return false;
                }
                *many = 0;
                out.push(NoteEvent::Off {
                    frame: 0,
                    pitch: pitch as u8,
                    channel: channel as u8,
                });
            }
        }
        true
    }

    pub fn tell(&self, reading: &mut [f32; told::WIDTH]) {
        for key in 0..128 {
            let bit = (1u32 << (key % 16)) as f32;
            if self.down[key] > 0 {
                reading[told::HELD + key / 16] += bit;
            }
            if self.count.iter().any(|c| c[key] > 0) {
                reading[told::PLAYED + key / 16] += bit;
            }
        }
        reading[told::STRUCK] = self.struck[0];
        reading[told::MADE] = self.struck[1];
        reading[told::STIR] = f32::from(self.stir);
    }
}
