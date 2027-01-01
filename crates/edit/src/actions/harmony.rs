//! **`harmony.*`** — correcting the chords and keys the analysis heard.
//!
//! The same corrections the chord lane's menu makes, from the keyboard. They
//! act on a stretch, and the stretch is the loop when the playhead is in it:
//! that is already how a person says "these bars". Otherwise a chord is the
//! playhead's bar, and a key runs from there to the end of the song or the next
//! key set by hand, because that is what changing key means.
//!
//! What a typed chord or key may be is decided here ([`chord`], [`key`]), so a
//! name the lane's field refuses is refused in the palette too.

use applause_model::command::Category;
use applause_model::harmony::{Chord, HarmonyCommand, Key, Use};
use applause_model::track::TrackCommand;
use applause_time::MusicalTime;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Outcome, Registry};

pub fn install(r: &mut Registry) {
    let m = Category::Marker;
    r.extend([
        Action::new("harmony.set-chord", "Set Chord…", m, |c| {
            match chord(c.text().unwrap_or_default()) {
                Ok(chord) => {
                    let (at, len) = stretch(c).unwrap_or_else(|| bar(c));
                    Outcome::command(HarmonyCommand::PinChord { at, len, chord })
                }
                Err(why) => Outcome::refused(why),
            }
        })
        .asking(ActionParam::Text {
            prompt: "Chord in this bar, or the loop (Am7, D/F#, none)",
            default: Some(|c| {
                let pin = c.doc.harmony.chord_at(c.playhead());
                pin.map_or(String::new(), |p| chord_name(p.chord))
            }),
        }),
        Action::new("harmony.set-key", "Set Key…", m, |c| {
            match key(c.text().unwrap_or_default()) {
                Ok(key) => {
                    let (at, len) = stretch(c).unwrap_or_else(|| from_here(c));
                    Outcome::command(HarmonyCommand::PinKey { at, len, key })
                }
                Err(why) => Outcome::refused(why),
            }
        })
        .asking(ActionParam::Text {
            prompt: "Key from this bar on, or in the loop (D minor, Bb major)",
            default: Some(|c| {
                let pin = c.doc.harmony.key_at(c.playhead());
                pin.map_or(String::new(), |p| p.key.name())
            }),
        }),
        Action::new(
            "harmony.clear",
            "Chords and Keys Back to Automatic",
            m,
            |c| {
                let mut cmds = Vec::new();
                let pins = &c.doc.harmony;
                for p in &pins.chords {
                    cmds.push(
                        HarmonyCommand::UnpinChords {
                            at: p.at,
                            len: p.len,
                        }
                        .into(),
                    );
                }
                for p in &pins.keys {
                    cmds.push(
                        HarmonyCommand::UnpinKeys {
                            at: p.at,
                            len: p.len,
                        }
                        .into(),
                    );
                }
                Outcome::commands(cmds)
            },
        )
        .when(|c| !c.doc.harmony.is_empty()),
        Action::new(
            "harmony.set-track-use",
            "Use Selected Tracks in Chords and Key…",
            m,
            |c| match usage(c.text().unwrap_or_default()) {
                Ok(usage) => Outcome::commands(
                    tracks(c)
                        .into_iter()
                        .map(|id| TrackCommand::SetHarmonyUse { id, usage }.into())
                        .collect(),
                ),
                Err(why) => Outcome::refused(why),
            },
        )
        .when(has_track)
        .asking(ActionParam::Text {
            prompt: "Read the chords from these tracks: auto, always or never",
            default: Some(|c| {
                let track = c.track().and_then(|id| c.doc.track(id));
                usage_name(track.map_or(Use::Auto, |t| t.harmony)).into()
            }),
        }),
    ]);
}

/// Whether a track is used, as it is typed and as a menu passes it.
pub fn usage_name(usage: Use) -> &'static str {
    match usage {
        Use::Auto => "auto",
        Use::Always => "always",
        Use::Never => "never",
    }
}

pub(super) fn usage(typed: &str) -> Result<Use, String> {
    let typed = typed.trim().to_lowercase();
    [Use::Auto, Use::Always, Use::Never]
        .into_iter()
        .find(|u| usage_name(*u) == typed)
        .ok_or_else(|| format!("`{typed}` is not one of auto, always and never"))
}

/// A chord a person typed. Nothing, or `none`, is no chord: `Ok(None)`.
pub fn chord(typed: &str) -> Result<Option<Chord>, String> {
    let typed = typed.trim();
    if typed.is_empty() || ["none", "n.c.", "nc", "-"].contains(&typed.to_lowercase().as_str()) {
        return Ok(None);
    }
    Chord::parse(typed).map(Some).ok_or_else(|| {
        format!("`{typed}` is not a chord: try one like Am7, Bbmaj7 or D/F#, or none")
    })
}

/// How [`chord`] would be typed.
pub fn chord_name(c: Option<Chord>) -> String {
    c.map_or("none".into(), |c| c.name(None))
}

/// A key a person typed.
pub fn key(typed: &str) -> Result<Key, String> {
    Key::parse(typed).ok_or_else(|| {
        let typed = typed.trim();
        format!("`{typed}` is not a key: a note and a mode, like D minor or Bb major")
    })
}

/// The loop, when the playhead is in it.
fn stretch(c: &Ctx) -> Option<(MusicalTime, MusicalTime)> {
    let at = c.playhead();
    (c.doc.loop_region)
        .filter(|(s, e)| (*s..*e).contains(&at))
        .map(|(s, e)| (s, e - s))
}

/// The playhead's bar.
fn bar(c: &Ctx) -> (MusicalTime, MusicalTime) {
    let tempo = &c.doc.tempo;
    let at = tempo.start_of_bar(tempo.bar_beat_at(c.playhead()).bar);
    (at, tempo.next_bar(at) - at)
}

/// From the playhead's bar to the next key set by hand, or the end of the song.
fn from_here(c: &Ctx) -> (MusicalTime, MusicalTime) {
    let (at, len) = bar(c);
    let next = (c.doc.harmony.keys.iter()).map(|p| p.at).find(|p| *p > at);
    let end = next.unwrap_or_else(|| song_end(c.doc)).max(at + len);
    (at, end - at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chord_is_typed_the_ways_people_write_one_and_nothing_is_none() {
        assert_eq!(chord(" Am7 "), Ok(Chord::parse("Am7")));
        assert_eq!(chord("D/F#"), Ok(Chord::parse("D/F#")));
        for none in ["", "none", "N.C."] {
            assert_eq!(chord(none), Ok(None));
        }
        assert!(chord("Hm").is_err());
        assert_eq!(chord(&chord_name(None)), Ok(None));
        assert!(key("D minor").is_ok() && key("sideways").is_err());
    }
}
