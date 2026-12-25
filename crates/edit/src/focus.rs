//! **Focus** — which surface the keyboard is talking to.
//!
//! One value, so adding a surface does not mean re-deriving which keys go
//! where. Two mechanisms hang off it:
//!
//! * A keymap's bindings may be **scoped** to a focus,
//!   and a scoped binding shadows the global one. That is "the piano eats
//!   Delete", stated as data.
//! * [`Focus::claims`] says which action namespaces a surface *owns*, which is
//!   what lets one `edit.delete-selected` mean notes in the piano roll and
//!   clips in the arrangement, and what makes the palette offer a surface's own
//!   actions first while it has focus.

use applause_model::document::Document;
use applause_model::ids::{ClipId, TrackId};

/// A panel a frontend defines. `&'static str` so [`Focus`] stays `Copy` and
/// comparing focus is free; a frontend declares
/// `const ROUTING: PanelId = PanelId("routing");` next to the panel itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PanelId(pub &'static str);

/// The looper, which the standard keymap has rows for — see
/// [`crate::keymap::Where::Looper`].
pub const LOOPER: PanelId = PanelId("looper");

/// Which MIDI clip the piano roll is editing. The roll is always *of* something;
/// its placements differ in where they are drawn, not in what they edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PianoTarget {
    pub track: TrackId,
    pub clip: ClipId,
}

/// The surface keyboard operations target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Focus {
    #[default]
    Arrange,
    Piano(PianoTarget),
    Mixer,
    Panel(PanelId),
}

impl Focus {
    /// The scope a keymap lookup uses: the same surface without the target, so
    /// one binding covers the piano roll rather than one per clip.
    pub fn scope(self) -> Scope {
        match self {
            Focus::Arrange => Scope::Arrange,
            Focus::Piano(_) => Scope::Piano,
            Focus::Mixer => Scope::Mixer,
            Focus::Panel(id) => Scope::Panel(id),
        }
    }

    /// The action-id prefixes this surface owns.
    ///
    /// A generic action (`edit.delete-selected`, `edit.copy`) reads this to
    /// decide what "the selection" means right now, and the palette ranks
    /// matches in these namespaces first. A frontend panel claims nothing by
    /// default — it binds scoped chords instead, which is per-panel in a way a
    /// static list cannot be.
    pub fn claims(self) -> &'static [&'static str] {
        match self {
            Focus::Arrange => &["clip.", "track.", "marker."],
            Focus::Piano(_) => &["note.", "piano."],
            Focus::Mixer => &["track.", "master.", "plugin.", "scene."],
            Focus::Panel(LOOPER) => &["looper.", "track."],
            Focus::Panel(_) => &[],
        }
    }

    /// Whether this surface owns `action_id`.
    pub fn owns(self, action_id: &str) -> bool {
        self.claims().iter().any(|ns| action_id.starts_with(ns))
    }

    /// The clip the piano roll is on, if it is the focused surface.
    pub fn piano(self) -> Option<PianoTarget> {
        match self {
            Focus::Piano(t) => Some(t),
            _ => None,
        }
    }

    /// Fall back to the arrangement when the focused surface no longer has
    /// anything to edit. The focus half of [`Selection::prune`].
    ///
    /// [`Selection::prune`]: crate::Selection::prune
    pub fn prune(&mut self, doc: &Document) -> bool {
        let Focus::Piano(t) = *self else { return false };
        let alive = doc
            .track(t.track)
            .is_some_and(|track| track.clips.iter().any(|c| c.id == t.clip));
        if alive {
            return false;
        }
        *self = Focus::Arrange;
        true
    }
}

/// A focus with its target erased — what a keymap binding is scoped to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    Arrange,
    Piano,
    Mixer,
    Panel(PanelId),
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::clip::ClipCommand;
    use applause_model::track::{TrackCommand, TrackKind};

    fn doc_with_clip() -> (Document, TrackId, ClipId) {
        let mut doc = Document::default();
        let (track, clip) = (TrackId(1), ClipId(10));
        doc.apply(TrackCommand::Add {
            id: track,
            kind: TrackKind::Midi,
            name: "t".into(),
        });
        doc.apply(ClipCommand::AddMidi {
            track,
            clip,
            start: applause_time::MusicalTime::ZERO,
            len: applause_time::MusicalTime(1920),
        });
        (doc, track, clip)
    }

    #[test]
    fn a_surface_owns_its_namespaces() {
        assert!(Focus::Arrange.owns("clip.nudge-left"));
        assert!(!Focus::Arrange.owns("note.nudge-up"));
        let piano = Focus::Piano(PianoTarget {
            track: TrackId(1),
            clip: ClipId(2),
        });
        assert!(piano.owns("note.nudge-up"));
        assert!(
            !piano.owns("clip.nudge-left"),
            "the piano roll is not the arrangement"
        );
        // Undo belongs to nobody, which is why it survives every focus: "the
        // piano eats Delete but not Ctrl+Z", as a property rather than an
        // ordering.
        for f in [
            Focus::Arrange,
            piano,
            Focus::Mixer,
            Focus::Panel(PanelId("x")),
        ] {
            assert!(!f.owns("edit.undo"), "{f:?} must not claim undo");
        }
    }

    #[test]
    fn focus_falls_back_when_its_clip_is_deleted() {
        let (mut doc, track, clip) = doc_with_clip();
        let mut focus = Focus::Piano(PianoTarget { track, clip });
        assert!(!focus.prune(&doc), "nothing to do while the clip is there");
        doc.apply(ClipCommand::Remove { track, clip });
        assert!(focus.prune(&doc));
        assert_eq!(focus, Focus::Arrange);
        assert!(!focus.prune(&doc), "and pruning is idempotent");
    }

    #[test]
    fn a_scope_forgets_which_clip() {
        let a = Focus::Piano(PianoTarget {
            track: TrackId(1),
            clip: ClipId(2),
        });
        let b = Focus::Piano(PianoTarget {
            track: TrackId(9),
            clip: ClipId(9),
        });
        assert_ne!(a, b);
        assert_eq!(
            a.scope(),
            b.scope(),
            "one binding covers the roll, not one per clip"
        );
    }
}
