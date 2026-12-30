//! **What the app listens to, once a frame** — see [`crate::ears`] and
//! [`crate::clavier`].

use std::collections::BTreeMap;
use std::sync::Arc;

use super::App;
use crate::clavier::Boards;
use crate::ears::Ear;
use crate::piano::Lit;
use applause_edit::drums::Kit;
use applause_model::document::Document;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::PluginRef;
use applause_session::{Block, Session};

/// The track `processor` is the instrument of.
pub(super) fn instrument_of(doc: &Document, processor: ProcessorId) -> Option<TrackId> {
    let mut tracks = doc.tracks.iter();
    let on = tracks.find(|t| t.instrument.as_ref().is_some_and(|i| i.id == processor));
    on.map(|t| t.id)
}

/// The keys down the side of the rolls on screen: whose they are, and what
/// hosted plugins have said of theirs.
#[derive(Default)]
pub(super) struct RollKeys {
    /// The instruments of the tracks the rolls showed in the last frame. A roll
    /// says so as it is drawn, so it is a frame late in lighting up.
    on: Vec<ProcessorId>,
    /// What a plugin calls its notes. Asked when a roll on it comes up and not
    /// again while it is there, since asking waits for the plugin.
    said: BTreeMap<ProcessorId, Arc<[(u8, String)]>>,
}

impl RollKeys {
    /// How brightly each key of `track`, or of every track of its kit, is lit.
    pub fn lit(
        &mut self,
        doc: &Document,
        boards: &Boards,
        track: TrackId,
        kit: Option<&Kit>,
    ) -> Lit {
        let tracks: Vec<TrackId> = match kit {
            Some(kit) => kit.tracks().collect(),
            None => vec![track],
        };
        let mut lit = Lit::default();
        for id in tracks {
            let Some(i) = doc.track(id).and_then(|t| t.instrument.as_ref()) else {
                continue;
            };
            self.on.push(i.id);
            lit.extend(boards.lights(i.id).map(|l| (id, l)));
        }
        lit
    }

    /// What the plugin on `track` calls its notes, as far as it has said.
    pub fn named(&self, doc: &Document, track: TrackId) -> Option<Arc<[(u8, String)]>> {
        let i = doc.track(track)?.instrument.as_ref()?;
        self.said.get(&i.id).cloned()
    }

    /// Ask the plugins that have come on screen what they call their notes, and
    /// forget the ones that have gone.
    fn ask(&mut self, session: &mut Session) {
        self.said.retain(|p, _| self.on.contains(p));
        for p in &self.on {
            // One still being opened has no parameters, and nothing to say yet.
            if self.said.contains_key(p) || session.params(*p).is_empty() {
                continue;
            }
            let doc = session.document();
            let site = instrument_of(doc, *p).and_then(|t| doc.track(t)?.instrument.as_ref());
            let hosted = site.is_some_and(|i| matches!(i.plugin, PluginRef::Clap { .. }));
            let said = match hosted {
                true => session.note_names(*p),
                false => Vec::new(),
            };
            self.said.insert(*p, said.into());
        }
    }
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
        self.roll_keys.ask(&mut self.session);
        self.hand_round(now, true);
        // The rolls say again which they are as they are drawn.
        self.roll_keys.on.clear();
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
        let mut played: Vec<ProcessorId> = match self.settings.window_keys {
            true => { self.windows().into_iter() }
                .filter(|p| instrument_of(doc, *p).is_some())
                .collect(),
            false => Vec::new(),
        };
        for p in &self.roll_keys.on {
            if !played.contains(p) {
                played.push(*p);
            }
        }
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
