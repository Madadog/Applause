//! Keys that do not sound at twelve equal steps to the octave.
//!
//! Nothing in the document or the engine says a note in hertz: a note is a key,
//! and so it stays all the way to the instrument, where it is written down, lit
//! up, looped and shaped as the key it is. Only the last step tells an
//! instrument anything else. There each key is turned into the nearest one of
//! the ordinary keyboard, and what it is off from there is told as the note's
//! own [`NoteExpr::Tuning`], on top of whatever bend it has.
//!
//! The *nearest* one, rather than the key that was played with a large bend,
//! for three reasons. In 31 steps to the octave a key two octaves up is not far
//! from the next sample of a sampler, which a bend of an octave and a half
//! would stretch out of shape. A plugin that cannot tune one note still plays
//! the semitone next to the right one. And it is what filters that follow the
//! keyboard are after. Where no key is as much as a semitone off, as in a just
//! or a well tempered scale of twelve, each stays itself.
//!
//! Two notes can be after the same key of the instrument. The second gets the
//! nearest that is free, and a bigger bend: a key is how the two are told
//! apart when one of them ends.

use applause_plugin::{NoteEvent, NoteExpr};

/// Keys there are.
const KEYS: usize = 128;
/// Of a key that has nothing to play.
const SILENT: u8 = 255;
/// How far from the one it is after a note may end up, in keys.
const REACH: i16 = 24;

/// Where the keys of a node sound. Made by the session and shared with the
/// program it is in.
#[derive(Clone, Debug, PartialEq)]
pub struct Tuned {
    /// As a key of the ordinary keyboard, 69 being 440 Hz. Not a number for one
    /// that plays nothing.
    sounds: [f32; KEYS],
    /// No key is as much as a semitone from where it would be.
    near: bool,
    /// Those that are no notes, and that no note may play: a bit each.
    switches: u128,
    /// Another number for another tuning.
    stamp: u64,
}

impl Tuned {
    pub fn new(sounds: impl Fn(u8) -> Option<f32>) -> Self {
        Self::with_switches(sounds, 0)
    }

    /// The same for an instrument some of whose keys (a bit each) choose how the
    /// others are played. They do so wherever the rest are tuned.
    pub fn with_switches(sounds: impl Fn(u8) -> Option<f32>, switches: u128) -> Self {
        let sounds: [f32; KEYS] = std::array::from_fn(|k| match switches >> k & 1 {
            1 => k as f32,
            _ => sounds(k as u8).filter(|s| s.is_finite()).unwrap_or(f32::NAN),
        });
        let near = (sounds.iter().enumerate())
            .all(|(k, s)| s.is_nan() || (s - k as f32).abs() < 1.0);
        let mix = |h: u64, by: u64| (h ^ by).wrapping_mul(0x100_0000_01b3);
        let stamp = [switches as u64, (switches >> 64) as u64].into_iter();
        let stamp = stamp.chain(sounds.iter().map(|s| u64::from(s.to_bits())));
        let stamp = stamp.fold(0xcbf2_9ce4_8422_2325, mix);
        Self {
            sounds,
            near,
            switches,
            stamp: stamp | 1,
        }
    }

    /// Where a key sounds, and which one of the instrument's it is after.
    fn of(&self, key: u8) -> Option<(f32, u8)> {
        let sounds = self.sounds[usize::from(key) % KEYS];
        if sounds.is_nan() {
            return None;
        }
        let after = match self.near {
            true => key,
            false => sounds.round().clamp(0.0, 127.0) as u8,
        };
        Some((sounds, after))
    }
}

/// Which key of the instrument each that is down is playing, for one node.
pub struct Tuner {
    /// The key it plays, or played last: an end that comes twice goes to the
    /// same place twice.
    to: [u8; KEYS],
    /// Who plays this one.
    by: [Option<u8>; KEYS],
    /// The bend it has of its own.
    bent: [f32; KEYS],
    /// The channels it is down on, and one bit more for all of them.
    on: [u32; KEYS],
    /// Those that have one of the instrument's: a bit each.
    claimed: u128,
    stamp: u64,
}

impl Tuner {
    pub fn new() -> Self {
        Self {
            to: std::array::from_fn(|k| k as u8),
            by: [None; KEYS],
            bent: [0.0; KEYS],
            on: [0; KEYS],
            claimed: 0,
            stamp: 0,
        }
    }

    /// Nothing is down any more.
    pub fn forget(&mut self) {
        if self.stamp != 0 || self.claimed != 0 {
            *self = Self::new();
        }
    }

    /// Whether there is anything to do. Most songs never get past this.
    pub fn idle(&mut self, tuned: Option<&Tuned>) -> bool {
        let idle = tuned.is_none() && self.claimed == 0;
        if idle {
            self.forget();
        }
        idle
    }

    /// The key `key` is to play, which it has until it comes up.
    fn claim(&mut self, key: u8, tuned: Option<&Tuned>) -> u8 {
        let k = usize::from(key);
        if self.claimed >> k & 1 == 1 {
            return self.to[k];
        }
        let to = match tuned.map_or(Some((f32::from(key), key)), |t| t.of(key)) {
            None => SILENT,
            Some((_, after)) if tuned.is_some_and(|t| t.switches >> key & 1 == 1) => after,
            Some((sounds, after)) => {
                self.free_by(sounds, after, tuned.map_or(0, |t| t.switches))
            }
        };
        self.to[k] = to;
        self.bent[k] = 0.0;
        self.on[k] = 0;
        self.claimed |= 1 << k;
        if let Some(by) = self.by.get_mut(usize::from(to)) {
            *by = Some(key);
        }
        to
    }

    /// `after`, or the nearest to what sounds that nobody has.
    fn free_by(&self, sounds: f32, after: u8, switches: u128) -> u8 {
        let free = |k: i16| {
            let there = (0..KEYS as i16).contains(&k);
            there && self.by[k as usize].is_none() && switches >> k & 1 == 0
        };
        let after = i16::from(after);
        let up = sounds >= f32::from(after);
        (0..=REACH)
            .flat_map(|d| match up {
                true => [after + d, after - d],
                false => [after - d, after + d],
            })
            .find(|k| free(*k))
            .unwrap_or(after) as u8
    }

    fn release(&mut self, key: u8) {
        let k = usize::from(key);
        self.claimed &= !(1 << k);
        if let Some(by) = self.by.get_mut(usize::from(self.to[k])) {
            if *by == Some(key) {
                *by = None;
            }
        }
    }

    /// What `key` is off from the key of the instrument it plays.
    fn off(&self, key: u8, tuned: Option<&Tuned>) -> Option<f32> {
        let to = self.to[usize::from(key)];
        let sounds = tuned.map_or(Some(f32::from(key)), |t| t.of(key).map(|(s, _)| s))?;
        (to != SILENT).then(|| sounds - f32::from(to))
    }

    /// `events` as the instrument is to have them, into `out`.
    ///
    /// One note becomes two events here, and there is no making room for more on
    /// this thread: if it runs out, notes are left in the semitone they are
    /// nearest to, and every one of them still ends.
    pub fn tune(&mut self, tuned: Option<&Tuned>, events: &[NoteEvent], out: &mut Vec<NoteEvent>) {
        out.clear();
        let stamp = tuned.map_or(0, |t| t.stamp);
        if std::mem::replace(&mut self.stamp, stamp) != stamp && self.claimed != 0 {
            self.retune(tuned, events.len(), out);
        }
        for (k, ev) in events.iter().enumerate() {
            let rest = events.len() - k;
            let mut ev = *ev;
            let mut told = None;
            match &mut ev {
                NoteEvent::On {
                    frame,
                    pitch,
                    velocity,
                    channel,
                } if *velocity > 0.0 && *pitch < KEYS as u8 => {
                    let key = *pitch;
                    *pitch = self.claim(key, tuned);
                    self.on[usize::from(key)] |= bit(*channel);
                    self.bent[usize::from(key)] = 0.0;
                    told = self.off(key, tuned).map(|value| NoteEvent::Expression {
                        frame: *frame,
                        pitch: *pitch,
                        which: NoteExpr::Tuning,
                        value,
                    });
                }
                NoteEvent::On { pitch, channel, .. } | NoteEvent::Off { pitch, channel, .. }
                    if *pitch < KEYS as u8 =>
                {
                    let key = *pitch;
                    *pitch = self.to[usize::from(key)];
                    let on = &mut self.on[usize::from(key)];
                    *on &= !bit(*channel);
                    if *on == 0 {
                        self.release(key);
                    }
                }
                NoteEvent::Lift { pitch, .. } if *pitch < KEYS as u8 => {
                    *pitch = self.to[usize::from(*pitch)];
                }
                // These come before the note they are about.
                NoteEvent::Mark { pitch, .. } | NoteEvent::Length { pitch, .. }
                    if *pitch < KEYS as u8 =>
                {
                    *pitch = self.claim(*pitch, tuned);
                }
                NoteEvent::Slur { pitch, from, .. }
                    if *pitch < KEYS as u8 && *from < KEYS as u8 =>
                {
                    *from = self.to[usize::from(*from)];
                    *pitch = self.claim(*pitch, tuned);
                    if *pitch == SILENT || *from == SILENT {
                        continue;
                    }
                }
                NoteEvent::Expression {
                    pitch,
                    which,
                    value,
                    ..
                } if *pitch < KEYS as u8 => {
                    let key = *pitch;
                    *pitch = self.to[usize::from(key)];
                    if *which == NoteExpr::Tuning && self.claimed >> key & 1 == 1 {
                        self.bent[usize::from(key)] = *value;
                        *value += self.off(key, tuned).unwrap_or(0.0);
                    }
                }
                _ => {}
            }
            if key_of(&ev) == Some(SILENT) || out.len() == out.capacity() {
                continue;
            }
            out.push(ev);
            if let Some(told) = told.filter(|_| out.len() + rest <= out.capacity()) {
                out.push(told);
            }
        }
    }

    /// The tuning is another while notes are down: they move to it where they
    /// are.
    fn retune(&mut self, tuned: Option<&Tuned>, rest: usize, out: &mut Vec<NoteEvent>) {
        for key in (0..KEYS as u8).filter(|k| self.claimed >> k & 1 == 1) {
            let Some(off) = self.off(key, tuned) else {
                continue;
            };
            if out.len() + rest < out.capacity() {
                out.push(NoteEvent::Expression {
                    frame: 0,
                    pitch: self.to[usize::from(key)],
                    which: NoteExpr::Tuning,
                    value: off + self.bent[usize::from(key)],
                });
            }
        }
    }
}

fn bit(channel: u8) -> u32 {
    1 << channel.min(16)
}

fn key_of(ev: &NoteEvent) -> Option<u8> {
    match ev {
        NoteEvent::On { pitch, .. }
        | NoteEvent::Off { pitch, .. }
        | NoteEvent::Lift { pitch, .. }
        | NoteEvent::Expression { pitch, .. }
        | NoteEvent::Mark { pitch, .. }
        | NoteEvent::Length { pitch, .. }
        | NoteEvent::Slur { pitch, .. } => Some(*pitch),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(pitch: u8) -> NoteEvent {
        NoteEvent::On {
            frame: 0,
            pitch,
            velocity: 0.8,
            channel: 0,
        }
    }

    fn off(pitch: u8) -> NoteEvent {
        NoteEvent::Off {
            frame: 0,
            pitch,
            channel: 0,
        }
    }

    fn bend(pitch: u8, value: f32) -> NoteEvent {
        NoteEvent::Expression {
            frame: 0,
            pitch,
            which: NoteExpr::Tuning,
            value,
        }
    }

    /// 31 equal steps, middle C where it is.
    fn many() -> Tuned {
        Tuned::new(|k| Some(60.0 + (f32::from(k) - 60.0) * 12.0 / 31.0))
    }

    fn run(tuner: &mut Tuner, tuned: Option<&Tuned>, events: &[NoteEvent]) -> Vec<NoteEvent> {
        let mut out = Vec::with_capacity(64);
        tuner.tune(tuned, events, &mut out);
        out
    }

    /// What is heard of a note, as a key: where it was begun and its bend.
    fn heard(out: &[NoteEvent]) -> Vec<f32> {
        out.iter()
            .filter_map(|e| match e {
                NoteEvent::Expression { pitch, value, .. } => Some(f32::from(*pitch) + value),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_key_plays_the_nearest_one_and_is_bent_to_where_it_sounds() {
        let (mut tuner, tuned) = (Tuner::new(), many());
        let out = run(&mut tuner, Some(&tuned), &[on(78)]);
        // 18 steps of 31 are a fifth, 697 cents.
        assert!(matches!(out[0], NoteEvent::On { pitch: 67, .. }));
        assert!((heard(&out)[0] - (60.0 + 18.0 * 12.0 / 31.0)).abs() < 1e-4);
        let out = run(&mut tuner, Some(&tuned), &[off(78)]);
        assert_eq!(out, [off(67)]);
    }

    #[test]
    fn keys_less_than_a_semitone_off_stay_themselves() {
        let tuned = Tuned::new(|k| Some(f32::from(k) + 0.7));
        let out = run(&mut Tuner::new(), Some(&tuned), &[on(60)]);
        assert!(matches!(out[0], NoteEvent::On { pitch: 60, .. }));
        assert!((heard(&out)[0] - 60.7).abs() < 1e-4);
    }

    #[test]
    fn two_notes_after_one_key_get_two_and_each_ends_its_own() {
        let (mut tuner, tuned) = (Tuner::new(), many());
        let out = run(&mut tuner, Some(&tuned), &[on(60), on(61)]);
        let struck = out.iter().filter_map(|e| match e {
            NoteEvent::On { pitch, .. } => Some(*pitch),
            _ => None,
        });
        let keys: Vec<u8> = struck.collect();
        assert_eq!(keys, [60, 61]);
        assert!((heard(&out)[1] - (60.0 + 12.0 / 31.0)).abs() < 1e-4);
        assert_eq!(run(&mut tuner, Some(&tuned), &[off(60)]), [off(60)]);
        assert_eq!(run(&mut tuner, Some(&tuned), &[off(61)]), [off(61)]);
        assert_eq!(tuner.claimed, 0);
    }

    #[test]
    fn a_bend_is_on_top_of_what_the_key_is_off() {
        let (mut tuner, tuned) = (Tuner::new(), many());
        run(&mut tuner, Some(&tuned), &[on(78)]);
        let out = run(&mut tuner, Some(&tuned), &[bend(78, 2.0)]);
        assert!((heard(&out)[0] - (62.0 + 18.0 * 12.0 / 31.0)).abs() < 1e-4);
    }

    #[test]
    fn a_key_with_nothing_to_play_is_not_heard_of() {
        let tuned = Tuned::new(|k| (k != 61).then_some(f32::from(k)));
        let out = run(&mut Tuner::new(), Some(&tuned), &[on(61), bend(61, 1.0), off(61), off(61)]);
        assert_eq!(out, []);
    }

    #[test]
    fn what_is_said_before_a_note_goes_where_the_note_does() {
        let (mut tuner, tuned) = (Tuner::new(), many());
        run(&mut tuner, Some(&tuned), &[on(60)]);
        let slur = NoteEvent::Slur { frame: 0, pitch: 78, from: 60 };
        let out = run(&mut tuner, Some(&tuned), &[slur, off(60), on(78)]);
        assert_eq!(out[0], NoteEvent::Slur { frame: 0, pitch: 67, from: 60 });
        assert!(matches!(out[2], NoteEvent::On { pitch: 67, .. }));
    }

    #[test]
    fn what_chooses_how_notes_are_played_is_left_where_it_is() {
        let low = Tuned::with_switches(|k| Some(f32::from(k) - 30.0), 0b11 << 24);
        let mut tuner = Tuner::new();
        let out = run(&mut tuner, Some(&low), &[on(24), on(54)]);
        assert!(matches!(out[0], NoteEvent::On { pitch: 24, .. }), "{out:?}");
        assert_eq!(heard(&out), [24.0, 24.0]);
        assert!(matches!(out[2], NoteEvent::On { pitch: 23, .. }), "{out:?}");
    }

    #[test]
    fn held_notes_follow_a_tuning_that_changes_and_still_end() {
        let (mut tuner, tuned) = (Tuner::new(), many());
        run(&mut tuner, Some(&tuned), &[on(78), bend(78, 0.5)]);
        let higher = Tuned::new(|k| Some(61.0 + (f32::from(k) - 60.0) * 12.0 / 31.0));
        let out = run(&mut tuner, Some(&higher), &[]);
        assert!((heard(&out)[0] - (61.5 + 18.0 * 12.0 / 31.0)).abs() < 1e-4);
        // And with none at all it is the key it was.
        assert!(!tuner.idle(None));
        assert!((heard(&run(&mut tuner, None, &[]))[0] - 78.5).abs() < 1e-4);
        assert_eq!(run(&mut tuner, None, &[off(78)]), [off(67)]);
        assert!(tuner.idle(None));
    }

    #[test]
    fn notes_begun_before_there_was_a_tuning_end_where_they_began() {
        let (mut tuner, tuned) = (Tuner::new(), many());
        run(&mut tuner, Some(&tuned), &[on(78), off(78)]);
        assert!(tuner.idle(None));
        assert_eq!(run(&mut tuner, Some(&tuned), &[off(78)]), [off(78)]);
    }

    #[test]
    fn with_no_room_left_every_end_is_still_told() {
        let (mut tuner, tuned) = (Tuner::new(), many());
        let mut out = Vec::with_capacity(4);
        let room = out.capacity();
        tuner.tune(Some(&tuned), &[on(70), on(80), off(70), off(80)], &mut out);
        assert!(out.len() <= room);
        let ends = out.iter().filter(|e| matches!(e, NoteEvent::Off { .. }));
        assert_eq!(ends.count(), 2);
        assert_eq!(tuner.claimed, 0);
    }
}
