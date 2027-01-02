//! **How carefully recordings are read** at a speed or a pitch that is not their
//! own: for the project, and for the selected clips where they are to differ.
//!
//! One verb for each [`Care`] there is, as switches of which one is on, so that a
//! menu shows which it is and the palette finds "vintage". What each is like is
//! beside its title ([`Action::line`]).

use applause_model::clip::{AudioClip, Care, ClipCommand};
use applause_model::command::Category;

use super::*;
use crate::action::{Action, Ctx, Outcome, Registry};
use crate::ops::clips::Kind;
use crate::ops::stretch::keeps_pitch;

const VINTAGE: usize = Care::Vintage as usize;
const LO_FI: usize = Care::LoFi as usize;
const DULL: usize = Care::Dull as usize;
const ECO: usize = Care::Eco as usize;
const GOOD: usize = Care::Good as usize;
const BEST: usize = Care::Best as usize;

/// No [`Care`] of its own: the project's.
const PROJECT: usize = usize::MAX;

pub fn install(r: &mut Registry) {
    r.extend([
        project::<VINTAGE>("project.resample-vintage", "Project Resampling: Vintage"),
        project::<LO_FI>("project.resample-lo-fi", "Project Resampling: Lo-fi"),
        project::<DULL>("project.resample-dull", "Project Resampling: Dull"),
        project::<ECO>("project.resample-eco", "Project Resampling: Eco"),
        project::<GOOD>("project.resample-good", "Project Resampling: Good"),
        project::<BEST>("project.resample-best", "Project Resampling: Best"),
        clip::<PROJECT>("clip.resample-project", "Clip Resampling: As the Project"),
        clip::<VINTAGE>("clip.resample-vintage", "Clip Resampling: Vintage"),
        clip::<LO_FI>("clip.resample-lo-fi", "Clip Resampling: Lo-fi"),
        clip::<DULL>("clip.resample-dull", "Clip Resampling: Dull"),
        clip::<ECO>("clip.resample-eco", "Clip Resampling: Eco"),
        clip::<GOOD>("clip.resample-good", "Clip Resampling: Good"),
        clip::<BEST>("clip.resample-best", "Clip Resampling: Best"),
    ]);
}

/// The one numbered `N`, or none of them.
fn care<const N: usize>() -> Option<Care> {
    Care::ALL.get(N).copied()
}

fn project<const N: usize>(id: &'static str, title: &'static str) -> Action {
    let set = |_: &mut Ctx| {
        let care = care::<N>().unwrap_or_default();
        Outcome::command(ClipCommand::SetResampling { care })
    };
    Action::new(id, title, Category::Project, set)
        .switch(|c| Some(c.doc.resampling) == care::<N>())
        .like(care::<N>().map_or("", Care::line))
}

fn clip<const N: usize>(id: &'static str, title: &'static str) -> Action {
    Action::new(id, title, Category::Clip, set::<N>)
        .needs(|c| !audio(c).is_empty(), "Select an audio clip first")
        .switch(|c| {
            audio(c)
                .first()
                .is_some_and(|(_, a)| a.resampling == care::<N>())
        })
        .like(care::<N>().map_or("", Care::line))
}

fn set<const N: usize>(c: &mut Ctx) -> Outcome {
    let (all, care) = (audio(c), care::<N>());
    let to = |(track, a): &(TrackId, AudioClip)| {
        let (track, clip) = (*track, a.id);
        ClipCommand::SetAudioResampling { track, clip, care }.into()
    };
    let done = Outcome::commands(all.iter().map(to).collect());
    let tape = |a: &AudioClip| !keeps_pitch(a, c.edit.keep_pitch);
    if all.iter().any(|(_, a)| a.is_resampled()) {
        done
    } else if all.iter().any(|(_, a)| tape(a)) {
        done.saying("Heard once it is stretched or its pitch is changed")
    } else {
        done.saying("Heard once its pitch is changed")
    }
}

/// The selected audio clips.
fn audio(c: &Ctx) -> Vec<(TrackId, AudioClip)> {
    let those = clips(c).into_iter();
    let each = those.filter_map(|r| match r.kind {
        Kind::Audio(a) => Some((r.track, a)),
        Kind::Midi(_) => None,
    });
    each.collect()
}
