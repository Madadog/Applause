//! **The two things about the loop that are not in the document.**
//!
//! The region itself is: it is saved, it is undoable, and every client looking
//! at the project sees the same one. These two are not.
//!
//! The **stash** is what makes the loop button a toggle rather than a switch
//! that forgets: turning the loop off and on again brings the same region back,
//! rather than re-deriving one from whatever is selected now. Two clients of
//! one session should not fight over it, and reloading a project should not
//! restore a region that was turned off, so it belongs to the cursor, next to
//! the clipboard.
//!
//! The **auto** flag is a mode this window is in: the loop follows the
//! selection until the user says otherwise, and saying otherwise is any manual
//! edit to the region. A second client should not be dragged along by the first
//! one's selection, which is the same argument.

use applause_time::MusicalTime;

/// The loop's client-side state: a mode, and a memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Looping {
    /// The region follows the selection. Cleared by any manual loop edit —
    /// dragging a bracket, clearing the loop, toggling it off.
    pub auto: bool,
    /// The last region that was set, so toggling off and on returns to it
    /// rather than deriving a new one.
    pub stash: Option<(MusicalTime, MusicalTime)>,
}

impl Looping {
    /// Remember `region` as the one to come back to.
    ///
    /// A no-op for a region with no length: the point of the stash is that
    /// turning the loop back on gives you a loop, and an empty one would be a
    /// button that appears to do nothing.
    pub fn remember(&mut self, region: (MusicalTime, MusicalTime)) {
        if region.1 > region.0 {
            self.stash = Some(region);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_time::PPQN;

    #[test]
    fn an_empty_region_is_not_worth_remembering() {
        let mut l = Looping::default();
        let beat = MusicalTime(PPQN);
        l.remember((beat, beat * 2));
        l.remember((beat, beat)); // a selection of nothing produces this
        assert_eq!(l.stash, Some((beat, beat * 2)), "the real one survived");
    }
}
