//! **Trying sounds in the place of one**: with that switch on in the browser, the sound
//! clicked or stepped to is put where the selected clips have theirs, or the pads picked in
//! a sampler, and heard there in the song.
//! What is tried one after another is one undo step, and each is counted from what was
//! there to begin with ([`applause_session::Session::in_place_of`]).

use std::path::{Path, PathBuf};

use applause_model::clip::{AudioClip, AudioSource};
use applause_model::ids::TrackId;
use applause_model::plugin::Patch;
use applause_session::thumbs::Which;
use applause_session::Preview;

use super::App;
use crate::intent::Intent;
use crate::sidebar::Tab;

/// Where sounds are tried, as it was before the first of them.
enum Where {
    Clips(Vec<(TrackId, AudioClip)>),
    /// These zones of the sampler on a track, or its only one.
    Pads(TrackId, Vec<u16>, Patch),
}

impl Where {
    /// Whether it is the same place, whatever is in it.
    fn is(&self, other: &Self) -> bool {
        let ids = |clips: &[(TrackId, AudioClip)]| clips.iter().map(|(_, c)| c.id).collect::<Vec<_>>();
        match (self, other) {
            (Where::Clips(a), Where::Clips(b)) => ids(a) == ids(b),
            (Where::Pads(a, x, _), Where::Pads(b, y, _)) => (a, x) == (b, y),
            _ => false,
        }
    }
}

/// What is being tried.
pub(super) struct InPlace {
    was: Where,
    /// The document as the last one left it: changed since, trying begins anew.
    revision: u64,
}

impl App {
    /// What is selected that has a sound to be changed for another: audio clips, or else
    /// what is picked in the sampler of the selected track.
    fn place_of_sounds(&self) -> Option<Where> {
        let doc = self.session.document();
        let clips: Vec<_> = applause_edit::ops::clips::of(doc, &self.driver.edit.selection)
            .into_iter()
            .filter_map(|r| {
                let clips = &doc.track(r.track)?.audio_clips;
                Some((r.track, clips.iter().find(|c| c.id == r.id)?.clone()))
            })
            .collect();
        if !clips.is_empty() {
            return Some(Where::Clips(clips));
        }
        let track = self.driver.edit.selection.track()?;
        let patch = self.session.sampler_patch(track)?;
        let sampler = doc.track(track)?.instrument.as_ref()?.id;
        let picked = self.faces.picked_in(sampler);
        Some(Where::Pads(track, picked, patch))
    }

    /// Put the sound at `path` in the place of what is selected, and let it be heard by
    /// itself too where the song does not play it.
    pub(super) fn try_in_place(&mut self, path: &Path, preview: Preview) {
        let Some(now) = self.place_of_sounds() else {
            self.hear(Some(preview));
            self.status = "Select an audio clip, or a sampler's track, to hear sounds in its place".into();
            return;
        };
        // First, since it has things of its own to say below the song.
        let fit = preview.fit;
        match self.session.transient().playing {
            true => self.session.stop_preview(),
            false => self.hear(Some(preview)),
        }
        let revision = self.session.history().revision();
        let going = self.in_place.take().filter(|t| t.revision == revision && t.was.is(&now));
        let on = going.is_some();
        let was = going.map_or(now, |t| t.was);
        let made = match &was {
            Where::Clips(clips) => self.session.in_place_of(clips, path, fit),
            Where::Pads(track, picked, patch) => {
                (self.session.in_sampler_place(*track, patch, picked, path)).map(|cmds| (cmds, None))
            }
        };
        match made {
            Ok((cmds, brought)) => {
                self.dispatch(vec![match on {
                    true => Intent::Amend(cmds),
                    false => Intent::Command(cmds),
                }]);
                let name = crate::shelves::called(path);
                self.status = match brought {
                    Some(own) => format!("{name} in place, {:.0} bpm at the song's", own.bpm),
                    None => format!("{name} in place"),
                };
                let revision = self.session.history().revision();
                self.in_place = Some(InPlace { was, revision });
            }
            Err(why) => {
                self.status = why;
                // The next one still goes on from the one before.
                self.in_place = on.then_some(InPlace { was, revision });
            }
        }
    }

    /// Open the browser at the sounds most like the selected one, to be tried in its place.
    pub(super) fn sounds_like_this(&mut self) {
        let path = self.place_of_sounds().and_then(|at| match at {
            Where::Clips(clips) => match clips.into_iter().next()?.1.source {
                AudioSource::File(path) => Some(path),
                AudioSource::Take(_) => None,
            },
            Where::Pads(_, picked, patch) => applause_session::Session::file_of_zone(&patch, &picked),
        });
        let Some(path) = path else {
            self.status = "Select an audio clip, or pick a pad in a sampler, with a sound file in \
                           it: a recording that has not been saved is none yet"
                .into();
            return;
        };
        let shelf = applause_session::library::Shelf::Samples;
        let (home, _) = self.shelf_home(shelf);
        let browsers = &mut self.settings.browsers;
        let place = browsers.place_mut(shelf);
        let here = place.dir.clone().unwrap_or_else(|| home.clone());
        // One of the song's own copies says nothing about where its like are.
        let own = self.session.path().is_some_and(|p| path.starts_with(p));
        if !own && !path.starts_with(&here) {
            place.dir = path.parent().map(PathBuf::from);
        }
        browsers.in_place = true;
        self.sidebar.open = true;
        self.sidebar.turn_to(Tab::Samples);
        self.sidebar.look_like(Which::of(&path), crate::shelves::called(&path));
    }
}
