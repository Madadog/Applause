//! **What was drawn**: the tables, the LFOs and the key curve as they are in the
//! processor's state. It is read when it is another one, and not in every
//! frame: a big table takes a while.

use std::sync::Arc;

use applause_model::document::Command;
use applause_model::plugin::{Patch, PluginCommand, State};
use applause_session::wavetable::own::Own;

use super::super::desk::Desk;

#[derive(Default)]
pub struct Kept {
    /// The state it was read from. It is shared with the document, so whether
    /// it is the same is whether it is in the same place.
    from: Option<State>,
    own: Option<Arc<Own>>,
}

impl Kept {
    /// What there is now.
    pub fn read(&mut self, desk: &Desk<'_, '_>) -> Arc<Own> {
        let now = &desk.instance.state;
        let same = match (&self.from, now) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        match &self.own {
            Some(own) if same => Arc::clone(own),
            _ => {
                let own = Arc::new(Own::of(now.as_deref()));
                self.from.clone_from(now);
                self.own = Some(Arc::clone(&own));
                own
            }
        }
    }

    /// The command that makes it `own`, with some knobs turned as well, since
    /// the two are one thing to undo.
    pub fn put(&mut self, desk: &Desk<'_, '_>, own: Own, turned: &[(u32, f32)]) -> Command {
        let state: Option<State> = (own != Own::default()).then(|| own.to_bytes().into());
        let mut params = desk.instance.params.clone();
        for (id, v) in turned {
            let value = f64::from(*v);
            match params.iter_mut().find(|p| p.0 == *id) {
                Some(p) => p.1 = value,
                None => params.push((*id, value)),
            }
        }
        // It need not be read again.
        self.from.clone_from(&state);
        self.own = Some(Arc::new(own));
        PluginCommand::SetPatch {
            track: desk.track,
            slot: desk.slot,
            patch: Patch {
                params,
                state,
                ..Patch::default()
            },
        }
        .into()
    }
}
