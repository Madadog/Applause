//! **Trying sounds in a clip's place**: with *In place* on in the browser, the sound clicked
//! or stepped to is put where the selected clips have theirs, and heard there in the song.
//! What is tried one after another is one undo step, and each is counted from what was
//! there to begin with ([`applause_session::Session::in_place_of`]).

use std::path::{Path, PathBuf};

use applause_model::clip::{AudioClip, AudioSource};
use applause_model::ids::TrackId;
use applause_session::thumbs::Which;
use applause_session::Preview;

use super::App;
use crate::intent::Intent;
use crate::sidebar::Tab;

/// What is being tried.
pub(super) struct InPlace {
    /// The clips as they were before the first.
    was: Vec<(TrackId, AudioClip)>,
    /// The document as the last one left it: changed since, trying begins anew.
    revision: u64,
}

impl App {
    /// The audio clips that are selected, as they are.
    fn clips_heard(&self) -> Vec<(TrackId, AudioClip)> {
        let doc = self.session.document();
        applause_edit::ops::clips::of(doc, &self.driver.edit.selection)
            .into_iter()
            .filter_map(|r| {
                let clips = &doc.track(r.track)?.audio_clips;
                Some((r.track, clips.iter().find(|c| c.id == r.id)?.clone()))
            })
            .collect()
    }

    /// Put the sound at `path` in the place of the selected clips' own, and let it be heard
    /// by itself too where the song does not play it.
    pub(super) fn try_in_place(&mut self, path: &Path, preview: Preview) {
        let now = self.clips_heard();
        if now.is_empty() {
            self.hear(Some(preview));
            self.status = "Select an audio clip to hear sounds in its place".into();
            return;
        }
        let revision = self.session.history().revision();
        let ids = |clips: &[(TrackId, AudioClip)]| clips.iter().map(|(_, c)| c.id).collect::<Vec<_>>();
        let going = self.in_place.take().filter(|t| t.revision == revision && ids(&t.was) == ids(&now));
        let on = going.is_some();
        let was = going.map_or(now, |t| t.was);
        match self.session.in_place_of(&was, path, preview.fit) {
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
            }
            Err(why) => self.status = why,
        }
        let revision = self.session.history().revision();
        self.in_place = Some(InPlace { was, revision });
        match self.session.transient().playing {
            true => self.session.stop_preview(),
            false => self.hear(Some(preview)),
        }
    }

    /// Open the browser at the sounds most like the selected clip's, to be tried in its place.
    pub(super) fn sounds_like_clip(&mut self) {
        let first = self.clips_heard().into_iter().next();
        let Some(AudioSource::File(path)) = first.map(|(_, c)| c.source) else {
            self.status = "Select an audio clip with a sound file in it: a recording that has not \
                           been saved is none yet"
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
