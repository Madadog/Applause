//! **Hearing a part without putting it in the song**: what a preview is given
//! to play.
//!
//! The whole song's worth is written, from its first bar to well past its last,
//! so that a preview goes on following the chords wherever the transport jumps
//! to. That can be thousands of bars of bass, so it is written by the preview's
//! own thread: [`band`] only says how.

use std::sync::Arc;

use applause_model::document::Document;
use applause_model::ids::TrackId;
use applause_model::track::{Track, TrackKind};
use applause_music::drums::{map, DrumMap};
use applause_session::{Band, BandPart, BandPlayer, PhraseNote, Through};
use applause_time::MusicalTime;

use super::sound::{voice, Sounds};
use super::touch::{is_for, touch, wheel};
use super::{recipe::total, Chair, Ground, Recipe};

/// How far past the end of the song there is something to hear, in bars.
const PAST: u32 = 64;

/// Who is heard, and through what.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Mix {
    pub muted: Vec<Chair>,
    /// If anybody is in this, nobody else is heard.
    pub solo: Vec<Chair>,
    /// The tracks whose instruments to play through, in place of an instrument
    /// of the preview's own.
    pub through: Vec<(Chair, TrackId)>,
}

impl Mix {
    pub fn hears(&self, chair: Chair) -> bool {
        match self.solo.is_empty() {
            true => !self.muted.contains(&chair),
            false => self.solo.contains(&chair),
        }
    }

    pub fn track(&self, chair: Chair) -> Option<TrackId> {
        self.through.iter().find(|(c, _)| *c == chair).map(|t| t.1)
    }
}

/// Where the last clip ends.
fn end_of(doc: &Document) -> MusicalTime {
    let clips = |t: &Track| {
        let notes = t.clips.iter().map(|c| c.start + c.len);
        let audio = t.audio_clips.iter().map(|c| c.start + c.len);
        notes.chain(audio).max()
    };
    (doc.tracks.iter())
        .filter_map(clips)
        .max()
        .unwrap_or_default()
}

/// What to hear for `recipe`, as if its first bar were at `at`.
///
/// `name` is what it goes by ([`Band::name`]). The players are always all of
/// the recipe's, and somebody muted is one who plays nothing: so that a mix, a
/// knob or a drum can be changed under a band that is playing.
pub fn band(
    name: &str,
    recipe: &Recipe,
    doc: &Document,
    ground: Ground,
    at: MusicalTime,
    sounds: &Sounds,
    mix: &Mix,
) -> Band {
    let mut everybody = recipe.clone();
    let chair = everybody.chair.take();
    let chairs = recipe.players().to_vec();
    let track = |c: Chair| {
        let t = doc.track(mix.track(c)?)?;
        (t.kind == TrackKind::Midi && t.instrument.is_some()).then_some(t)
    };
    let players = (chairs.iter())
        .map(|&c| {
            let own = voice(recipe, c, sounds);
            let (gain_db, pan) = (own.gain_db, own.pan);
            BandPlayer {
                drums: c == Chair::Drums,
                through: match track(c) {
                    Some(t) => Through::Track {
                        track: t.id,
                        alone: false,
                    },
                    None => own.through(),
                },
                gain_db,
                pan,
            }
        })
        .collect();
    let kit: Option<DrumMap> = track(Chair::Drums)
        .and_then(crate::drums::map_of)
        .map(|m| m.get().clone());
    let hears: Vec<bool> = (chairs.iter())
        .map(|&c| chair.is_none_or(|only| only == c) && mix.hears(c))
        .collect();
    // On a track of the song it is done to the notes if the part is played on
    // what it brought, and the wheel is left to the track.
    let own = *sounds == Sounds::Builtin;
    let touched: Vec<bool> = (chairs.iter())
        .map(|&c| track(c).map_or(own, |t| is_for(recipe, c, t, None)))
        .collect();
    let wheels: Vec<bool> = chairs.iter().map(|&c| own && track(c).is_none()).collect();
    let lap = ground.bars(at, total(&ground.lap(recipe, at)).max(1));
    let song = end_of(doc).max(at + lap);
    let end = song + ground.bars(song, PAST);
    let notes = move || {
        let mut written = ground.write(&everybody, at, MusicalTime::ZERO, end);
        let to = |pitch: u8| match &kit {
            Some(kit) => map::general().translate(pitch, kit).note(),
            None => pitch,
        };
        (chairs.iter().enumerate())
            .map(|(i, chair)| {
                let part = written.iter_mut().find(|(c, _)| c == chair);
                let Some((_, notes)) = part.filter(|_| hears[i]) else {
                    return BandPart::default();
                };
                let how = match touched[i] {
                    true => touch(&everybody, *chair, notes, &ground, at),
                    false => vec![],
                };
                let moves = match wheels[i] {
                    true => wheel(
                        &everybody,
                        *chair,
                        notes,
                        &ground,
                        at,
                        (MusicalTime::ZERO, end),
                    ),
                    false => vec![],
                };
                let note = |n: &super::PatternNote| PhraseNote {
                    pitch: if *chair == Chair::Drums {
                        to(n.pitch)
                    } else {
                        n.pitch
                    },
                    velocity: n.velocity,
                    start: n.at,
                    len: n.len,
                    channel: 0,
                };
                BandPart {
                    notes: notes.iter().map(note).collect(),
                    how,
                    wheel: moves,
                }
            })
            .collect()
    };
    Band {
        name: name.into(),
        players,
        lap: (at, lap),
        end,
        notes: Arc::new(notes),
    }
}
