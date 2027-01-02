//! **`tuning.*`** — what the keys of the song sound, and **`note.*`** for notes
//! that are at ratios to one another and not on any key.
//!
//! A scale is named, typed or read from a Scala file; what goes on beneath is in
//! [`crate::ops::tuned`].

use crate::many;
use std::path::PathBuf;

use applause_model::command::Category;
use applause_model::document::Command;
use applause_model::note::MOST_TUNE;
use applause_model::track::TrackCommand;
use applause_model::tuning::{named, Keys, Scale, Tuning, TuningCommand, MIDDLE_C};
use applause_music::tuning::{chord, cents_said, sounds, hz_of};

use super::*;
use crate::action::{Action, ActionParam, Ctx, Outcome, Picking, Registry, Request};
use crate::ops::notes::pitch_name;
use crate::ops::tuned;

/// The odd limit chords are made exact within where nothing is said.
pub const LIMIT: u32 = 9;

pub fn install(r: &mut Registry) {
    let m = Category::Marker;
    let n = Category::Note;
    r.extend([
        Action::new("tuning.set", "Tune the Song…", m, |c| {
            match scale(c.text().unwrap_or_default()) {
                Ok(scale) => set(c, scale),
                Err(why) => Outcome::refused(why),
            }
        })
        .asking(ActionParam::Text {
            prompt: "A scale: 31, 19 edo, 13 ed3, meantone, partch, none",
            default: Some(|c| {
                let tuning = c.doc.tuning.as_ref();
                tuning.map_or("none".into(), |t| match t.scale.name.split_once(" equal steps to the octave") {
                    Some((n, "")) => n.into(),
                    _ => t.scale.name.clone(),
                })
            }),
        }),
        Action::new("tuning.set-steps", "Type a Scale…", m, |c| {
            let name = c.doc.tuning.as_ref().map_or("My scale", |t| &t.scale.name).to_string();
            match Scale::typed(&name, c.text().unwrap_or_default()) {
                Ok(scale) => set(c, Some(scale)),
                Err(why) => Outcome::refused(why),
            }
        })
        .asking(ActionParam::Text {
            prompt: "Its steps up from 1/1, the last where it begins again: 9/8, 386.3, 3/2, 2/1",
            default: Some(|c| match &c.doc.tuning {
                Some(t) => steps_typed(&t.scale),
                None => "9/8, 5/4, 4/3, 3/2, 5/3, 15/8, 2/1".into(),
            }),
        }),
        Action::new("tuning.load", "Load Scala File…", m, |c| match c.text() {
            Some(path) => Outcome::request(Request::LoadTuning(PathBuf::from(path))),
            None => Outcome::refused("no file"),
        })
        .asking(ActionParam::Path {
            prompt: "A Scala scale (.scl) or keyboard mapping (.kbm)",
            default: None,
            picking: Picking::open("Load", &["scl", "kbm"]),
        }),
        Action::new("tuning.save-scale", "Save Scala Scale…", m, |c| {
            save(c, "scl", |t| t.scale.write())
        })
        .when(is_tuned)
        .or_say(|_| Some(ORDINARY))
        .asking(ActionParam::Path {
            prompt: "Save the scale for Scala and every synth that reads its files",
            default: None,
            picking: Picking::save("Save", &["scl"]),
        }),
        Action::new("tuning.save-keys", "Save Scala Keyboard Mapping…", m, |c| {
            save(c, "kbm", |t| t.keys.write(t.scale.len()))
        })
        .when(is_tuned)
        .or_say(|_| Some(ORDINARY))
        .asking(ActionParam::Path {
            prompt: "Save which key is 1/1, and the frequency",
            default: None,
            picking: Picking::save("Save", &["kbm"]),
        }),
        Action::new("tuning.set-root", "First Step of the Scale on Key…", m, |c| {
            let Some(mut t) = c.doc.tuning.clone() else {
                return Outcome::refused(ORDINARY);
            };
            match key(c.text().unwrap_or_default()) {
                Some(root) => {
                    t.keys.root = root;
                    tune(Some(t)).saying(format!("1/1 is on {}", pitch_name(root)))
                }
                None => Outcome::refused("that is not a key: try D4, or a number from 0 to 127"),
            }
        })
        .when(is_tuned)
        .or_say(|_| Some(ORDINARY))
        .asking(ActionParam::Text {
            prompt: "The key that plays 1/1 (C4, F#3, 62)",
            default: Some(|c| c.doc.tuning.as_ref().map_or("C4".into(), |t| pitch_name(t.keys.root))),
        }),
        Action::new("tuning.set-reference", "Tune a Key to a Frequency…", m, |c| {
            let Some(mut t) = c.doc.tuning.clone() else {
                return Outcome::refused(ORDINARY);
            };
            match reference(c.text().unwrap_or_default()) {
                Some((key, hz)) => {
                    (t.keys.reference, t.keys.hz) = (key, hz);
                    tune(Some(t)).saying(format!("{} is {hz} Hz", pitch_name(key)))
                }
                None => Outcome::refused("try a key and a frequency, like A4 = 432"),
            }
        })
        .when(is_tuned)
        .or_say(|_| Some(ORDINARY))
        .asking(ActionParam::Text {
            prompt: "A key and its frequency (A4 = 440, or C4 for where it always is)",
            default: Some(|c| {
                let keys = c.doc.tuning.as_ref().map_or_else(Keys::default, |t| t.keys.clone());
                reference_typed(&keys)
            }),
        }),
        Action::new("tuning.set-track-use", "Selected Tracks Go by the Tuning…", m, |c| {
            match super::harmony::usage(c.text().unwrap_or_default()) {
                Ok(usage) => Outcome::commands(
                    (tracks(c).into_iter())
                        .map(|id| TrackCommand::SetTuned { id, usage }.into())
                        .collect(),
                ),
                Err(why) => Outcome::refused(why),
            }
        })
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Text {
            prompt: "Play these tracks in the song's tuning: auto, always or never",
            default: Some(|c| {
                let track = c.track().and_then(|id| c.doc.track(id));
                super::harmony::usage_name(track.map_or(Default::default(), |t| t.tuned)).into()
            }),
        }),
        // Notes by themselves.
        Action::new("note.add-ratios", "Add Notes at Ratios…", n, |c| {
            let intervals = match chord(c.text().unwrap_or_default()) {
                Ok(intervals) => intervals,
                Err(why) => return Outcome::refused(why),
            };
            let (cmds, fresh) = tuned::add(c.doc, &notes(c), &intervals, c.ids);
            if cmds.is_empty() {
                return Outcome::refused("those notes are there already, or out of reach");
            }
            let n = fresh.len();
            let mut selection = c.edit.selection.clone();
            for (clip, id) in fresh {
                selection.add_note(clip, id);
            }
            let said = match intervals[..] {
                [one] => format!("{notes} added at {}", cents_said(one), notes = many(n, "note")),
                _ => format!("{} added", many(n, "note")),
            };
            Outcome::selecting(cmds, selection).saying(said)
        })
        .when(has_notes)
        .or_say(|_| Some("Select the notes to add others to"))
        .asking(ActionParam::Text {
            prompt: "From each selected note: 3/2, 7/4, -2/1, or 4:5:6:7 for a chord",
            default: Some(|_| "3/2".into()),
        }),
        Action::new("note.tune-to-ratios", "Make Chords Exact", n, |c| exact(c, LIMIT))
            .when(has_chord)
            .or_say(|_| Some(NO_CHORD)),
        Action::new("note.tune-to-ratios-within", "Make Chords Exact within a Limit…", n, |c| {
            match c.number() {
                Some(l) if (3.0..=31.0).contains(&l) => exact(c, l as u32),
                _ => Outcome::refused("the largest odd number of a ratio is from 3 to 31"),
            }
        })
        .when(has_chord)
        .or_say(|_| Some(NO_CHORD))
        .asking(ActionParam::Number {
            prompt: "The largest odd number in a ratio: 5 for plain chords, 7 for harmonic sevenths",
            default: Some(|_| f64::from(LIMIT)),
        }),
        Action::new("note.detune", "Notes off Their Keys…", n, |c| {
            let most = f64::from(MOST_TUNE);
            match c.number() {
                Some(cents) if cents.abs() <= most => Outcome::commands(
                    (notes(c).iter())
                        .flat_map(|g| g.notes.iter().flat_map(|n| tuned::tuned(g, n, cents as f32)))
                        .collect(),
                ),
                _ => Outcome::refused(format!("a note can be {most} cents off its key at most")),
            }
        })
        .needs(has_notes, "Select some notes first")
        .asking(ActionParam::Number {
            prompt: "Cents above its key, or below (100 is a semitone)",
            default: Some(|c| {
                let groups = notes(c);
                let first = groups.first().and_then(|g| g.notes.first());
                first.map_or(0.0, |n| (f64::from(n.expression.tune) * 100.0).round() / 100.0)
            }),
        }),
        Action::new("note.clear-detune", "Notes Back on Their Keys", n, |c| {
            Outcome::commands(on_keys(c))
        })
        .when(|c| !on_keys(c).is_empty())
        .or_say(|_| Some("None of the selected notes is off its key")),
    ]);
}

const ORDINARY: &str = "The song is in twelve equal steps: choose a tuning first";
const NO_CHORD: &str = "Select two or more notes that sound together";

fn is_tuned(c: &Ctx) -> bool {
    c.doc.tuning.is_some()
}

fn tune(tuning: Option<Tuning>) -> Outcome {
    match tuning.as_ref().and_then(Tuning::trouble) {
        Some(why) => Outcome::refused(why),
        None => Outcome::command(TuningCommand::Set { tuning }),
    }
}

/// Another scale on the keys there are. A mapping was of the one before.
fn set(c: &Ctx, scale: Option<Scale>) -> Outcome {
    let said = match &scale {
        None => "The song is in twelve equal steps again".to_string(),
        Some(s) => format!("The song is tuned to {}", s.name),
    };
    tune(scale.map(|s| retuned(c.doc.tuning.as_ref(), s))).saying(said)
}

/// `scale` where the song's tuning has its root and its frequency.
pub fn retuned(was: Option<&Tuning>, scale: Scale) -> Tuning {
    let keys = was.map_or_else(Keys::default, |t| Keys {
        map: Vec::new(),
        octave: 0,
        ..t.keys.clone()
    });
    Tuning { scale, keys }
}

/// A scale as somebody asks for it: `None` for twelve equal steps.
pub fn scale(typed: &str) -> Result<Option<Scale>, String> {
    let typed = typed.trim();
    if ["", "none", "off", "12", "12 edo", "12edo", "12 equal"].contains(&typed.to_lowercase().as_str()) {
        return Ok(None);
    }
    named(typed).map(Some).ok_or_else(|| {
        format!("no scale is called `{typed}`: try a number of equal steps, like 31, or load a Scala file")
    })
}

/// The steps of a scale, as [`Scale::typed`] reads them.
pub fn steps_typed(scale: &Scale) -> String {
    let all: Vec<String> = scale.steps.iter().map(|s| s.written()).collect();
    all.join(", ")
}

/// A key as somebody writes it: `C4`, `F#3`, `Bb2`, or its number.
pub fn key(typed: &str) -> Option<u8> {
    let typed = typed.trim();
    if let Ok(n) = typed.parse::<u8>() {
        return Some(n).filter(|n| *n < 128);
    }
    let mut rest = typed.chars();
    let class = match rest.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = rest.as_str();
    let (by, octave) = match rest.chars().next()? {
        '#' | '♯' => (1, rest.trim_start_matches(['#', '♯'])),
        'b' | '♭' => (-1, rest.trim_start_matches(['b', '♭'])),
        _ => (0, rest),
    };
    let octave: i32 = octave.parse().ok()?;
    u8::try_from((octave + 1) * 12 + class + by).ok().filter(|k| *k < 128)
}

/// A key and its frequency; without one, what it is on an ordinary keyboard.
pub fn reference(typed: &str) -> Option<(u8, f64)> {
    let typed = typed.replace("Hz", "").replace("hz", "");
    let mut words = typed.split(['=', ' ', ',', ':']).filter(|w| !w.is_empty());
    let at = key(words.next()?)?;
    let hz = match words.next() {
        Some(hz) => hz.parse().ok().filter(|h: &f64| h.is_finite() && *h > 0.0)?,
        None if at == 60 => MIDDLE_C,
        None => hz_of(f64::from(at)),
    };
    words.next().is_none().then_some((at, hz))
}

/// How [`reference`] would be typed.
pub fn reference_typed(keys: &Keys) -> String {
    format!("{} = {}", pitch_name(keys.reference), crate::action::tidy((keys.hz * 1000.0).round() / 1000.0))
}

fn save(c: &Ctx, kind: &str, text: impl Fn(&Tuning) -> String) -> Outcome {
    match (c.text().map(PathBuf::from), &c.doc.tuning) {
        (Some(mut path), Some(t)) => {
            if path.extension().is_none() {
                path.set_extension(kind);
            }
            Outcome::request(Request::SaveTuning { path, text: text(t) })
        }
        (None, _) => Outcome::refused("no file"),
        (_, None) => Outcome::refused(ORDINARY),
    }
}

fn exact(c: &Ctx, limit: u32) -> Outcome {
    let cmds = tuned::to_ratios(c.doc, &notes(c), limit);
    match cmds.is_empty() {
        true => Outcome::refused("those chords are exact already"),
        false => Outcome::commands(cmds).saying("Made exact from the lowest note of each chord"),
    }
}

fn has_chord(c: &Ctx) -> bool {
    notes(c).iter().any(|g| crate::ops::chords::among(&g.notes).iter().any(|c| c.len() > 1))
}

fn on_keys(c: &Ctx) -> Vec<Command> {
    let groups = notes(c);
    let off = groups.iter().flat_map(|g| g.notes.iter().map(move |n| (g, n)));
    off.flat_map(|(g, n)| tuned::tuned(g, n, 0.0)).collect()
}

/// What a key sounds, for a line under the pointer: its step, its frequency, and
/// what it is from 1/1.
pub fn key_said(t: &Tuning, key: u8) -> String {
    let (Some(degree), Some(pitch)) = (t.degree(key), sounds(Some(t), key)) else {
        return format!("{}: nothing is mapped to this key", pitch_name(key));
    };
    let round = t.scale.len().max(1) as i32;
    let cents = t.scale.cents(degree.rem_euclid(round));
    let step = match degree.rem_euclid(round) {
        0 => "1/1".to_string(),
        k => match t.scale.steps.get(k as usize - 1) {
            Some(applause_model::tuning::Step::Ratio(n, d)) => format!("{n}/{d}, {cents:.1} cents"),
            _ => format!("{cents:.1} cents"),
        },
    };
    let (k, hz) = (degree.rem_euclid(round), hz_of(pitch));
    format!("Step {k} of {round}: {step}, {hz:.2} Hz. Key {key}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_written_by_name_or_number() {
        for (typed, want) in [("C4", 60), ("f#3", 54), ("Bb2", 46), ("62", 62), ("C-1", 0), ("G9", 127)] {
            assert_eq!(key(typed), Some(want), "{typed}");
        }
        for wrong in ["", "H4", "C", "128", "G#9"] {
            assert_eq!(key(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_frequency_is_given_with_its_key() {
        assert_eq!(reference("A4 = 432"), Some((69, 432.0)));
        assert_eq!(reference("69 441.5 Hz"), Some((69, 441.5)));
        assert_eq!(reference("A4"), Some((69, 440.0)));
        assert_eq!(reference("C4"), Some((60, MIDDLE_C)));
        assert_eq!(reference("A4 = -3"), None);
        assert_eq!(reference(&reference_typed(&Keys::default())), Some((60, 261.626)));
    }

    #[test]
    fn nothing_twelve_and_none_are_the_ordinary_tuning() {
        for typed in ["", "none", "12", "12 EDO"] {
            assert_eq!(scale(typed), Ok(None));
        }
        assert_eq!(scale("31").unwrap().unwrap().len(), 31);
        assert!(scale("wobbly").is_err());
    }
}
