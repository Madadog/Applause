//! **Auditioning something that is not in the project** — see
//! [`crate::preview`] for what can be, and how.

use applause_engine::NodeId;
use applause_model::track::TrackKind;

use crate::preview::{Preview, Previewing, Sound, Through};

use super::Session;

impl Session {
    /// Play `preview` instead of whatever was being previewed, whether or not
    /// the transport is rolling. Returns at once; what becomes of it is
    /// [`previewing`](Self::previewing).
    ///
    /// Nothing about it is the project: it is not recorded, not bounced, not
    /// undoable, and not in the master's meter.
    pub fn preview(&mut self, preview: Preview) {
        self.want_engine();
        let sent = self.preview_or_revise(preview, false);
        debug_assert!(sent);
    }

    /// Have the band that is playing play this instead, from the next
    /// sixteenth on, with the same instruments and from the same place: for a
    /// knob that has been turned. `false`, and nothing done, if what is playing
    /// is not a band of the same name.
    pub fn revise_preview(&mut self, preview: Preview) -> bool {
        match self.previewing() {
            Some(now) if now.sound == preview.sound => {}
            _ => return false,
        }
        self.preview_or_revise(preview, true)
    }

    fn preview_or_revise(&mut self, preview: Preview, revises: bool) -> bool {
        let doc = self.history.document();
        let node = |through: &Through| match through {
            Through::Track { track, .. } => doc
                .track(*track)
                .filter(|t| t.kind == TrackKind::Midi && t.instrument.is_some())
                .map(|t| (t.id, NodeId(t.id.get()))),
            _ => None,
        };
        let nodes = match &preview.sound {
            Sound::Band(band) => band
                .players
                .iter()
                .filter_map(|p| node(&p.through))
                .collect(),
            _ if revises => return false,
            _ => node(&preview.through).into_iter().collect(),
        };
        // Follows the engine by a frame while it rolls, and is the only one
        // who knows while it does not.
        let playhead = self.transient.playhead;
        let end = self.end();
        self.previewer.play(
            preview,
            nodes,
            self.cfg,
            self.history.document(),
            playhead,
            end,
            &self.shared,
            revises,
        );
        true
    }

    /// Stop it, with a short fade. Nothing to stop is fine.
    pub fn stop_preview(&mut self) {
        self.previewer.stop();
    }

    /// What is being previewed and how far it has got — or `None` once it has
    /// played itself out, been stopped, or never been asked for. One that
    /// could not be played says why until the next.
    pub fn previewing(&self) -> Option<Previewing> {
        self.previewer.now()
    }

    /// How loud the preview playing now is. Later ones say for themselves
    /// ([`Preview::gain_db`]).
    pub fn set_preview_gain(&mut self, db: f32) {
        self.previewer.set_gain(db);
    }

    /// The previewer's share of [`poll`](Self::poll).
    pub(super) fn tend_preview(&mut self) {
        if self.previewer.is_used() {
            let end = self.end();
            let doc = self.history.document();
            self.previewer.tend(self.cfg, doc, end);
        }
    }

    /// Wait until whatever was asked for has been read and handed over. For a
    /// test that drives the engine itself; an app has a device to do that.
    pub fn settle_preview(&self) {
        self.previewer.settle();
    }
}
