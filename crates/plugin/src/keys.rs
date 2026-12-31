//! **Which keys are down**, on every channel.
//!
//! A key can be down on two channels at once and is let go of on one, so what
//! keeps count of notes by their pitch alone loses one of them. This is a bit
//! for each, fixed in size, for the audio thread.

use crate::NoteEvent;

/// How many channels MIDI has.
pub const CHANNELS: u8 = 16;

/// What a controller says for its channel when it is for all of them.
pub const EVERY_CHANNEL: u8 = 255;

/// How many keys there are to keep count of, over all channels.
pub const KEYS: usize = 128 * CHANNELS as usize;

/// Which of [`KEYS`] this one is.
#[inline]
pub fn key_of(channel: u8, pitch: u8) -> usize {
    usize::from(channel % CHANNELS) * 128 + usize::from(pitch & 127)
}

/// The channel and pitch of one of [`KEYS`].
#[inline]
pub fn of_key(key: usize) -> (u8, u8) {
    ((key / 128) as u8 % CHANNELS, (key % 128) as u8)
}

/// A set of keys, each on a channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys([u128; CHANNELS as usize]);

impl Keys {
    fn at(channel: u8, pitch: u8) -> (usize, u128) {
        (usize::from(channel % CHANNELS), 1 << (pitch & 127))
    }

    pub fn press(&mut self, channel: u8, pitch: u8) {
        let (row, bit) = Self::at(channel, pitch);
        self.0[row] |= bit;
    }

    /// Whether it was down.
    pub fn lift(&mut self, channel: u8, pitch: u8) -> bool {
        let (row, bit) = Self::at(channel, pitch);
        let was = self.0[row] & bit != 0;
        self.0[row] &= !bit;
        was
    }

    pub fn has(&self, channel: u8, pitch: u8) -> bool {
        let (row, bit) = Self::at(channel, pitch);
        self.0[row] & bit != 0
    }

    pub fn any(&self) -> bool {
        self.0.iter().any(|row| *row != 0)
    }

    /// Take in a note that begins or ends.
    pub fn hear(&mut self, event: &NoteEvent) {
        match *event {
            NoteEvent::On { pitch, channel, .. } => self.press(channel, pitch),
            NoteEvent::Off { pitch, channel, .. } => {
                self.lift(channel, pitch);
            }
            _ => {}
        }
    }

    /// These and those.
    pub fn add(&mut self, more: &Keys) {
        self.0.iter_mut().zip(&more.0).for_each(|(a, b)| *a |= b);
    }

    /// These without those.
    pub fn without(mut self, less: &Keys) -> Keys {
        self.0.iter_mut().zip(&less.0).for_each(|(a, b)| *a &= !b);
        self
    }

    /// `(channel, pitch)` of each, from the lowest channel up.
    pub fn each(self) -> impl Iterator<Item = (u8, u8)> {
        (0..CHANNELS).flat_map(move |channel| {
            let mut row = self.0[usize::from(channel)];
            std::iter::from_fn(move || {
                let pitch = (row != 0).then(|| row.trailing_zeros() as u8)?;
                row &= row - 1;
                Some((channel, pitch))
            })
        })
    }

    /// What ends each of them, on `frame`.
    pub fn ends(self, frame: u32) -> impl Iterator<Item = NoteEvent> {
        self.each().map(move |(channel, pitch)| NoteEvent::Off { frame, pitch, channel })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_on_two_channels_is_let_go_of_on_one() {
        let mut keys = Keys::default();
        keys.press(0, 60);
        keys.press(9, 60);
        keys.press(9, 127);
        assert!(keys.lift(0, 60));
        assert!(!keys.lift(0, 60));
        assert_eq!(keys.each().collect::<Vec<_>>(), [(9, 60), (9, 127)]);

        let mut fewer = Keys::default();
        fewer.press(9, 127);
        assert_eq!(keys.without(&fewer).each().collect::<Vec<_>>(), [(9, 60)]);
        fewer.add(&keys);
        assert_eq!(fewer, keys);
        assert!(keys.any() && !Keys::default().any());
    }
}
