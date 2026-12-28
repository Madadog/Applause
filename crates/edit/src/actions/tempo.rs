//! **`tempo.*`** — the map, from the keyboard.
//!
//! The verbs act at the playhead, which is where a keyboard user is. *Set*
//! changes the tempo or meter **in force** there — the change the playhead is
//! under, which for a song with one tempo is the whole song — and never adds
//! a change; *Add* puts a new one exactly at the playhead.

use applause_model::command::Category;
use applause_model::tempo::TempoCommand;
use applause_time::{MusicalTime, TempoMap};

use crate::action::{tidy, Action, ActionParam, Ctx, Outcome, Registry};

/// The slowest and the fastest tempo a person can ask for, in bpm.
pub const SLOWEST: f64 = 1.0;
pub const FASTEST: f64 = 999.0;

pub fn install(r: &mut Registry) {
    let t = Category::Tempo;
    r.extend([
        Action::new("tempo.set", "Set Tempo…", t, |c| {
            match c.number().ok_or("no tempo given".into()).and_then(bpm) {
                Ok(bpm) => Outcome::command(TempoCommand::SetSegment {
                    at: in_force(&c.doc.tempo, c.playhead()),
                    bpm,
                }),
                Err(why) => Outcome::refused(why),
            }
        })
        .asking(ActionParam::Number {
            prompt: "Tempo (bpm)",
            default: Some(|c| c.doc.tempo.bpm_at_tick(c.playhead())),
        }),
        Action::new(
            "tempo.add-segment-at-playhead",
            "Add Tempo Change at Playhead…",
            t,
            |c| match c.number().ok_or("no tempo given".into()).and_then(bpm) {
                Ok(bpm) => Outcome::command(TempoCommand::SetSegment {
                    at: c.playhead(),
                    bpm,
                }),
                Err(why) => Outcome::refused(why),
            },
        )
        .asking(ActionParam::Number {
            prompt: "Tempo (bpm)",
            default: Some(|c| c.doc.tempo.bpm_at_tick(c.playhead())),
        }),
        Action::new(
            "tempo.remove-segment-nearest",
            "Remove Nearest Tempo Change",
            t,
            remove_nearest,
        )
        .when(|c| nearest_segment(c).is_some()),
        Action::new(
            "tempo.set-time-signature",
            "Set Time Signature…",
            t,
            |c| time_signature(c, in_force(&c.doc.tempo, c.playhead())),
        )
        .asking(ActionParam::Text {
            prompt: "Time signature (e.g. 3/4)",
            default: Some(meter_here),
        }),
        Action::new(
            "tempo.add-time-signature-at-playhead",
            "Add Time Signature Change at Playhead…",
            t,
            |c| time_signature(c, c.playhead()),
        )
        .asking(ActionParam::Text {
            prompt: "Time signature (e.g. 3/4)",
            default: Some(meter_here),
        }),
    ]);
}

/// The meter in force at the playhead, as a prompt shows it.
fn meter_here(c: &Ctx) -> String {
    let (n, d) = c.doc.tempo.time_sig_at_tick(c.playhead());
    format!("{n}/{d}")
}

/// A tempo a person typed, if it is one this program will play: 1–999 bpm.
///
/// Shared with any surface that takes a typed tempo, so a value refused from
/// the palette is refused everywhere.
pub fn bpm(typed: f64) -> Result<f64, String> {
    match (SLOWEST..=FASTEST).contains(&typed) {
        true => Ok(typed),
        false => Err(format!(
            "{} bpm is outside {SLOWEST}–{FASTEST}",
            tidy(typed)
        )),
    }
}

/// A time signature a person typed, as `numerator/denominator`: `6/8`, ` 3 / 4 `.
/// Each part 1–32, which is what the model accepts.
pub fn meter(typed: &str) -> Result<(u8, u8), String> {
    let Some((n, d)) = typed.split_once('/') else {
        return Err("write it as numerator/denominator, e.g. 6/8".into());
    };
    let (Ok(numer), Ok(denom)) = (n.trim().parse::<u8>(), d.trim().parse::<u8>()) else {
        return Err(format!("`{}` is not a time signature", typed.trim()));
    };
    match (1..=32).contains(&numer) && (1..=32).contains(&denom) {
        true => Ok((numer, denom)),
        false => Err(format!("{numer}/{denom} is outside 1–32")),
    }
}

/// The tempo change nearest the playhead, **excluding the one at position 0** —
/// that segment is structural (every position needs a defined tempo) and
/// removing it is refused by the map anyway.
fn nearest_segment(c: &Ctx) -> Option<MusicalTime> {
    let at = c.playhead();
    c.doc
        .tempo
        .segments()
        .iter()
        .skip(1)
        .map(|s| MusicalTime::from_beats(s.start_beat))
        .min_by_key(|t| (*t - at).0.abs())
}

fn remove_nearest(c: &mut Ctx) -> Outcome {
    match nearest_segment(c) {
        Some(at) => Outcome::command(TempoCommand::RemoveSegment { at }),
        None => Outcome::refused("the only tempo is the one at the start"),
    }
}

fn time_signature(c: &Ctx, at: MusicalTime) -> Outcome {
    let Some(text) = c.text() else {
        return Outcome::refused("no time signature given");
    };
    match meter(text) {
        Ok((numer, denom)) => Outcome::command(TempoCommand::SetTimeSignature { at, numer, denom }),
        Err(why) => Outcome::refused(why),
    }
}

/// Where the change in force at `at` starts: the one a *Set* edits.
pub fn in_force(tempo: &TempoMap, at: MusicalTime) -> MusicalTime {
    tempo
        .segments()
        .iter()
        .map(|s| MusicalTime::from_beats(s.start_beat))
        .take_while(|start| *start <= at)
        .last()
        .unwrap_or(MusicalTime::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_meter_is_read_loosely_and_checked_strictly() {
        assert_eq!(meter("6/8"), Ok((6, 8)));
        assert_eq!(meter(" 3 / 4 "), Ok((3, 4)));
        assert!(meter("6").is_err());
        assert!(meter("a/4").is_err());
        assert!(meter("0/4").is_err(), "the model would refuse it");
        assert!(meter("4/64").is_err());
    }

    #[test]
    fn set_edits_the_change_in_force_and_keeps_the_meter() {
        use crate::action::Value;
        use crate::EditState;
        use applause_model::document::Document;
        use applause_model::ids::IdAlloc;

        // A song in 3/4 that speeds up at beat 12.
        let mut doc = Document::default();
        doc.apply(TempoCommand::SetTimeSignature {
            at: MusicalTime::ZERO,
            numer: 3,
            denom: 4,
        });
        doc.apply(TempoCommand::SetSegment {
            at: MusicalTime::BEAT * 12,
            bpm: 140.0,
        });
        let registry = Registry::standard();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let mut run = |id: &str, at: MusicalTime, value: Value| {
            let mut c = Ctx::new(&edit, &doc, &mut ids);
            c.transient.playhead = at;
            c.value = Some(value);
            registry.resolve(id, &mut c).expect("registered").commands
        };

        assert_eq!(
            run("tempo.set", MusicalTime::BEAT * 5, Value::Number(90.0)),
            [TempoCommand::SetSegment {
                at: MusicalTime::ZERO,
                bpm: 90.0
            }
            .into()],
            "before the change: the opening tempo, not a new change at beat 5"
        );
        assert_eq!(
            run(
                "tempo.set-time-signature",
                MusicalTime::BEAT * 13,
                Value::Text("6/8".into())
            ),
            [TempoCommand::SetTimeSignature {
                at: MusicalTime::BEAT * 12,
                numer: 6,
                denom: 8
            }
            .into()],
            "after it: the change at beat 12"
        );
    }

    #[test]
    fn a_typed_tempo_is_refused_outside_what_plays() {
        assert_eq!(bpm(120.0), Ok(120.0));
        assert_eq!(bpm(0.5), Err("0.5 bpm is outside 1–999".into()));
    }
}
