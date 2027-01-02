//! **`loop.*`** — what can be done to clips that came out of the library and
//! still know what they are. See [`crate::loops`].
//!
//! Putting one in the song is not here: which one, with which knobs turned, is
//! in a frontend's panel and not in a selection.

use applause_model::clip::ClipCommand;
use applause_model::command::Category;
use applause_model::ids::{ClipId, TrackId};
use applause_model::recipe::Made;

use crate::action::{Action, Ctx, Outcome, Registry};
use crate::loops::{place, Chair, Ground, Recipe};

pub fn install(r: &mut Registry) {
    let k = Category::Clip;
    r.extend([
        Action::new(
            "loop.follow-chords",
            "Follow the Chords Again",
            k,
            follow_chords,
        )
        .needs(|c| made(c).iter().any(|m| pitched(m.1)), "Select a clip made from a loop that has notes of the key"),
        Action::new("loop.another-take", "Another Take of the Loop", k, |c| {
            let seed = (c.rand()() * 1000.0) as u32;
            write_again(c, |r| {
                // Any that it is not already.
                r.reseed(if r.seed() == seed { seed + 1 } else { seed });
            })
        })
        .needs(has_made, "Select a clip that was made from a loop first"),
        Action::new("loop.forget", "Forget Which Loop It Was", k, |c| {
            let forget = made(c).into_iter().map(|((track, clip), _)| {
                let made = None;
                ClipCommand::SetRecipe { track, clip, made }.into()
            });
            Outcome::commands(forget.collect())
        })
        .needs(has_made, "Select a clip that was made from a loop first"),
    ]);
}

pub(crate) fn has_made(c: &Ctx) -> bool {
    !made(c).is_empty()
}

/// The selected clips that know what they were made from.
fn made<'a>(c: &'a Ctx) -> Vec<((TrackId, ClipId), &'a Made)> {
    let sel = c.edit.selection.clips();
    (c.doc.tracks.iter())
        .flat_map(|t| t.clips.iter().map(move |c| (t.id, c)))
        .filter(|(_, c)| sel.contains(c.id))
        .filter_map(|(t, c)| Some(((t, c.id), &**c.made.as_ref()?)))
        .collect()
}

fn pitched(m: &Made) -> bool {
    m.recipe.chairs().iter().any(|c| *c != Chair::Drums)
}

fn follow_chords(c: &mut Ctx) -> Outcome {
    let all: Vec<(TrackId, ClipId)> = (made(c).into_iter())
        .filter(|(_, m)| pitched(m))
        .map(|(at, _)| at)
        .collect();
    // What it follows is everything but itself.
    let ground = Ground::without(c.doc, &all);
    if !ground.has_chords() {
        return Outcome::refused("There are no chords here for it to follow");
    }
    again(c, &ground, &all, |r| r.changes = None)
}

fn write_again(c: &mut Ctx, change: impl Fn(&mut Recipe)) -> Outcome {
    let all: Vec<_> = made(c).into_iter().map(|(at, _)| at).collect();
    let ground = Ground::around(c.doc, &all);
    again(c, &ground, &all, change)
}

fn again(
    c: &mut Ctx,
    ground: &Ground,
    clips: &[(TrackId, ClipId)],
    change: impl Fn(&mut Recipe),
) -> Outcome {
    let mut cmds = Vec::new();
    let mut by_hand = 0;
    for &(track, clip) in clips {
        let Some(old) = place::find(c.doc, track, clip) else {
            continue;
        };
        let Some(made) = &old.made else { continue };
        by_hand += !made.is_as_written(old) as usize;
        let mut recipe = made.recipe.clone();
        change(&mut recipe);
        let own = [(track, clip)];
        cmds.extend(place::rewrite(c.doc, ground, &own, &recipe, c.ids));
    }
    let said = match (cmds.is_empty(), by_hand) {
        (true, _) => "It comes out the same".to_string(),
        (_, 0) => format!("Wrote {} again", clips_of(clips.len())),
        _ => format!(
            "Wrote {} again: what was changed by hand is gone, and Undo brings it back",
            clips_of(clips.len())
        ),
    };
    Outcome::commands(cmds).saying(said)
}

fn clips_of(n: usize) -> String {
    match n {
        1 => "the clip".into(),
        n => format!("{n} clips"),
    }
}
