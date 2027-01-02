//! **A first balance of the faders**: each track as loud as what it does in a song is
//! usually mixed, from how loud it is before its fader.
//!
//! What is usual is in [`place`], in loudness units beside a voice in front. It is a place
//! to begin from, where everything is heard and the master has room, and no mix.

use applause_model::automation::{AutomationTarget, GAIN_MAX};
use applause_model::ids::TrackId;
use applause_model::track::{Track, TrackCommand};
use applause_model::{Command, Document};

use super::form::{self, Role};

/// How loud all of it is together, before the master's effects, in LUFS.
const TOGETHER: f32 = -18.0;
/// The least a fader is put at, in dB.
const LEAST: f32 = -40.0;
/// How much lower everything may go for a track whose fader cannot go far enough up.
const LOWER: f32 = 6.0;
/// What is under this is not listened to as a part of the song, in LUFS.
const NOTHING: f32 = -69.0;

/// What is set, and what is to be said of it.
#[derive(Debug, Default)]
pub struct Rough {
    pub cmds: Vec<Command>,
    /// How many tracks it is.
    pub set: usize,
    /// Whose volume is automated, and is left.
    pub automated: Vec<String>,
    /// Too quiet for what they are, with the fader at the top.
    pub too_quiet: Vec<String>,
    /// Muted, or with nothing to hear on them.
    pub silent: usize,
}

/// The words in a track's name.
fn has(name: &str, any: &[&str]) -> bool {
    let name = name.to_lowercase();
    name.split(|c: char| !c.is_alphanumeric()).any(|w| any.contains(&w))
}

/// How loud a track is beside a voice in front, in LU. Low sounds count for less in that
/// than they take room, so a bass at the same number would be far too loud.
fn place(role: Role, name: &str) -> f32 {
    let has = |any: &[&str]| has(name, any);
    match role {
        // Behind one in front, whatever it sings.
        Role::Voice if has(&["backing", "back", "bv", "bvs", "harmony", "harmonies", "double", "choir", "ad", "adlib", "adlibs"]) => -7.0,
        Role::Voice => 0.0,
        Role::Lead => -2.0,
        Role::Bass => -4.0,
        // The pieces of a kit come to about what a whole one is.
        Role::Drums if has(&["kick"]) || has(&["bass"]) => -5.0,
        Role::Drums if has(&["snare", "clap", "claps"]) => -4.0,
        Role::Drums if has(&["overheads", "oh", "room", "toms", "tom"]) => -8.0,
        Role::Drums if has(&["hat", "hats", "hihat", "hh", "ride", "crash", "cymbal", "cymbals", "shaker", "perc", "percussion", "conga", "congas"]) => -12.0,
        Role::Drums => -1.0,
        Role::Chords => -6.0,
        Role::More => -9.0,
    }
}

fn automated(t: &Track) -> bool {
    t.lanes.iter().any(|l| l.target == AutomationTarget::TrackGain)
}

/// The faders of the tracks in `loud`, which says how loud each is before its fader, in LUFS.
pub fn rough(doc: &Document, loud: &[(TrackId, f32)]) -> Rough {
    let mut out = Rough::default();
    let heard: Vec<(&Track, f32)> = (loud.iter().filter(|(_, l)| *l > NOTHING))
        .filter_map(|(id, l)| Some((doc.track(*id)?, *l)))
        .collect();
    out.silent = loud.len() - heard.len();
    let ids: Vec<TrackId> = heard.iter().map(|(t, _)| t.id).collect();
    let places = form::known(doc, &ids).into_iter().zip(&heard).map(|(r, (t, _))| place(r, &t.name));
    let places: Vec<f32> = places.collect();
    let sum: f32 = places.iter().map(|p| 10f32.powf(p / 10.0)).sum();
    let mut from = TOGETHER - 10.0 * sum.max(1e-9).log10();
    let most = GAIN_MAX as f32;
    let over = heard.iter().zip(&places).filter(|((t, _), _)| !automated(t));
    let over = over.map(|((_, l), p)| from + p - l - most).fold(0.0, f32::max);
    from -= over.min(LOWER);
    for ((t, l), p) in heard.iter().zip(&places) {
        if automated(t) {
            out.automated.push(t.name.clone());
            continue;
        }
        let to = from + p - l;
        if to > most + 0.5 {
            out.too_quiet.push(t.name.clone());
        }
        // A tenth of a decibel is as fine as a fader is read.
        let db = (to.clamp(LEAST, most) * 10.0).round() / 10.0;
        out.set += 1;
        if (db - t.gain_db).abs() > 0.05 {
            out.cmds.push(TrackCommand::SetGain { id: t.id, db }.into());
        }
    }
    out
}
