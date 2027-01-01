//! **What a clip is played as while it is being stretched.**
//!
//! A clip that keeps its pitch is stretched on a thread beside the song, which takes
//! a moment. Until that is done it goes on as it was before it was changed, and so do
//! the clips that were changed with it: a loop in pieces that is stretched while it
//! plays is heard to change once, all of it together, and never at another pitch on
//! the way.
//!
//! A clip that was not heard before has nothing to go on as. What it is played as is
//! the compiler's to say.

use std::collections::{HashMap, HashSet};

use applause_model::clip::AudioClip;
use applause_model::ids::ClipId;
use applause_model::{Document, List};

/// How the clips of a song were last heard, and which of them wait to be heard as they
/// are now.
#[derive(Default)]
pub(crate) struct Meanwhile {
    /// Every clip as it is heard, or was when what is heard of it was last there.
    before: HashMap<ClipId, AudioClip>,
    waiting: HashMap<ClipId, Waits>,
    /// How many times the song has changed, for [`Waits::since`].
    changes: u64,
}

/// A clip that goes on as it was before it was changed.
struct Waits {
    /// The change of the song it was changed by. What was changed at once is heard to
    /// change at once.
    since: u64,
    /// As it is to be.
    clip: AudioClip,
}

impl Meanwhile {
    /// The song has changed: what is [noted](Self::note) from here on was changed at
    /// once.
    pub fn changed(&mut self) {
        self.changes += 1;
    }

    /// Note which of a track's clips are not as they were heard. `ready` says whether
    /// a clip can be played as it is to be heard.
    pub fn note(&mut self, clips: &List<AudioClip>, ready: impl Fn(&AudioClip) -> bool) {
        for clip in clips {
            let (id, since) = (clip.id, self.changes);
            let Some(was) = self.before.get_mut(&id) else {
                if ready(clip) {
                    self.before.insert(id, clip.clone());
                }
                continue;
            };
            let now = || Waits {
                since,
                clip: clip.clone(),
            };
            match self.waiting.get_mut(&id) {
                None if was != clip => drop(self.waiting.insert(id, now())),
                Some(waits) if waits.clip != *clip => {
                    // Moved, or turned up or down, while it waits: what is heard of it
                    // goes along.
                    was.gain_db = clip.gain_db;
                    was.levels = clip.levels.clone();
                    if waits.clip.len == clip.len {
                        let by = clip.start - waits.clip.start;
                        was.start = (was.start + by).at_least_zero();
                    }
                    *waits = now();
                }
                _ => {}
            }
        }
    }

    /// Have the clips heard as they are now that waited for one another, once each of
    /// them is `ready`. Whether there were any.
    pub fn end(&mut self, ready: impl Fn(&AudioClip) -> bool) -> bool {
        let not_yet = self.waiting.values().filter(|w| !ready(&w.clip));
        let not_yet: HashSet<u64> = not_yet.map(|w| w.since).collect();
        let all = std::mem::take(&mut self.waiting);
        let had = all.len();
        for (id, waits) in all {
            match not_yet.contains(&waits.since) {
                true => drop(self.waiting.insert(id, waits)),
                false => drop(self.before.insert(id, waits.clip)),
            }
        }
        self.waiting.len() != had
    }

    /// What `clip` goes on as while it, or one that was changed with it, waits: what it
    /// was before that. `None` if it does not wait.
    pub fn of(&self, clip: ClipId) -> Option<&AudioClip> {
        let waits = self.waiting.contains_key(&clip);
        self.before.get(&clip).filter(|_| waits)
    }

    /// Forget the clips that are gone from `document`.
    pub fn forget_gone(&mut self, document: &Document) {
        let clips = document.tracks.iter().flat_map(|t| t.audio_clips.iter());
        let there: HashSet<ClipId> = clips.map(|c| c.id).collect();
        self.waiting.retain(|id, _| there.contains(id));
        self.before.retain(|id, _| there.contains(id));
    }
}
