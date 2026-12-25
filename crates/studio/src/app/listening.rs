//! **What the app listens to, once a frame** — see [`crate::ears`] and
//! [`crate::clavier`].

use super::App;
use crate::ears::Ear;
use applause_model::document::Document;
use applause_model::ids::{ProcessorId, TrackId};
use applause_session::Block;

/// The track `processor` is the instrument of.
pub(super) fn instrument_of(doc: &Document, processor: ProcessorId) -> Option<TrackId> {
    let mut tracks = doc.tracks.iter();
    let on = tracks.find(|t| t.instrument.as_ref().is_some_and(|i| i.id == processor));
    on.map(|t| t.id)
}

impl App {
    /// Say what everything on screen wants to hear, and hand round what came.
    /// Before anything that shows it is drawn.
    pub(super) fn listen(&mut self, now: f64) {
        let open = self.windows();
        let (doc, ears) = (self.session.document(), &mut self.ears);
        self.gauges
            .keep(doc, open, |who, sides| ears.want(Ear::Window(who), sides));
        if self.visualising.open {
            let points = self.visualiser.listen(&self.session);
            self.ears.want(Ear::Visualiser, points);
        }
        self.faces.listen(&self.session);
        self.hand_round(now, true);
        let ears = &self.ears;
        self.visualiser.unheard(|p| ears.deaf(p));
    }

    /// The same between two frames, when nothing has been drawn and so nobody
    /// has said again what they want: what came for those who asked in the last
    /// one, and nobody is let go of.
    pub(super) fn overhear(&mut self, now: f64) {
        self.hand_round(now, false);
    }

    fn hand_round(&mut self, now: f64, asked: bool) {
        let rate = self.session.config().sample_rate;
        let (visualiser, gauges) = (&mut self.visualiser, &mut self.gauges);
        let faces = &mut self.faces;
        let each = |block: Block<'_>| {
            visualiser.take(&block);
            gauges.hear(&block, rate, now);
            faces.take(&block);
        };
        match asked {
            true => self.ears.listen(&mut self.session, each),
            false => self.ears.again(&mut self.session, each),
        }
        if !self.freeze_meters {
            self.gauges.update(&self.ears, now);
        }
        let doc = self.session.document();
        let played: Vec<ProcessorId> = match self.settings.window_keys {
            true => { self.windows().into_iter() }
                .filter(|p| instrument_of(doc, *p).is_some())
                .collect(),
            false => Vec::new(),
        };
        self.boards.keep(&mut self.session, &played, now);
    }

    /// The processors with a window of either kind.
    fn windows(&self) -> Vec<ProcessorId> {
        let mut open: Vec<ProcessorId> = self.editors.clone();
        open.extend(self.under_strips());
        open.sort();
        open.dedup();
        open
    }
}
