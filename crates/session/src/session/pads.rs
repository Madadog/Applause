//! **Keys, pads and foot switches that press something in the program** rather
//! than being played.
//!
//! What each of them does is the client's to know, and to keep: a foot switch
//! is this machine's and not the song's. The session only says which were
//! pressed, and has the engine keep those that are buttons away from the
//! instruments.

use applause_engine::Trigger;

use super::Session;

#[derive(Default)]
pub(super) struct Pads {
    buttons: Vec<Trigger>,
    /// How often each had been pressed when last asked.
    seen: Vec<u32>,
    /// The same for the keys alone, as [`Session::keys_struck`] last saw them.
    keys_seen: Vec<u32>,
}

impl Session {
    /// Say which keys and controllers are buttons. Cheap to say again.
    pub fn set_buttons(&mut self, all: &[Trigger]) {
        if self.pads.buttons != all {
            self.pads.buttons = all.to_vec();
            self.shared.set_buttons(all);
        }
    }

    pub fn buttons(&self) -> &[Trigger] {
        &self.pads.buttons
    }

    /// Everything that has been pressed since this was last asked, once for
    /// each time it was. Not only the buttons: one that is about to become a
    /// button is found by pressing it.
    pub fn presses(&mut self) -> Vec<Trigger> {
        if self.pads.seen.is_empty() {
            self.pads.seen = Trigger::all().map(|t| self.shared.presses(t)).collect();
            return Vec::new();
        }
        let mut out = Vec::new();
        for (t, seen) in Trigger::all().zip(&mut self.pads.seen) {
            let now = self.shared.presses(t);
            let more = now.wrapping_sub(std::mem::replace(seen, now));
            // A frame is not long enough for more, so neither is a hitch.
            out.extend(std::iter::repeat_n(t, more.min(4) as usize));
        }
        out
    }

    /// The keys of the live keyboard pressed since this was last asked, and
    /// how hard each is held (`0..=1`): what writing notes a step at a time
    /// from a keyboard is made of. A key pressed and let go of between two
    /// looks is still said, as hard as a pencilled note. Asked for the first
    /// time it says nothing, and begins to watch.
    pub fn keys_struck(&mut self) -> Vec<(u8, f32)> {
        let count = |p: u8| self.shared.presses(Trigger::Note(p));
        if self.pads.keys_seen.is_empty() {
            self.pads.keys_seen = (0..128).map(count).collect();
            return Vec::new();
        }
        let mut out = Vec::new();
        for pitch in 0..128u8 {
            let now = self.shared.presses(Trigger::Note(pitch));
            let seen = std::mem::replace(&mut self.pads.keys_seen[usize::from(pitch)], now);
            if now != seen {
                out.push((pitch, self.shared.key_held(pitch).unwrap_or(0.8)));
            }
        }
        out
    }

    /// Stop watching for [`keys_struck`](Self::keys_struck): what is played
    /// from here on is not said when it is next asked.
    pub fn keys_unwatched(&mut self) {
        self.pads.keys_seen.clear();
    }

    /// Whether a key of the live keyboard is down now.
    pub fn key_is_held(&self, pitch: u8) -> bool {
        self.shared.key_held(pitch).is_some()
    }

    /// Whether a button has been pressed. Reading this does not consume it.
    pub fn button_pressed(&self) -> bool {
        let seen = |t: Trigger| {
            let at = Trigger::all().position(|o| o == t);
            at.and_then(|i| self.pads.seen.get(i)).copied()
        };
        let mut all = self.pads.buttons.iter();
        all.any(|t| seen(*t).is_some_and(|n| n != self.shared.presses(*t)))
    }
}
