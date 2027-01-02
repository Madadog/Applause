//! **`tempo.*`** — the map, from the keyboard.
//!
//! The verbs act at the playhead, which is where a keyboard user is. *Set*
//! changes the tempo or meter **in force** there — the change the playhead is
//! under, which for a song with one tempo is the whole song — and never adds
//! a change; *Add* puts a new one exactly at the playhead, and so does a gradual
//! one, with another where it has arrived.
//!
//! In a ramp the change in force is where that began, so it is the tempo there
//! that *Set* asks for and changes.

use applause_model::command::Category;
use applause_model::tempo::TempoCommand;
use applause_time::{MusicalTime, TempoMap, TempoSegment};

use crate::action::{tidy, Action, ActionParam, Ctx, Outcome, Registry};
use crate::ops::tempo::gradually;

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
            default: Some(|c| segment(&c.doc.tempo, c.playhead()).0.bpm),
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
            "tempo.add-ramp-at-playhead",
            "Add Gradual Tempo Change at Playhead…",
            t,
            ramp,
        )
        .asking(ActionParam::Text {
            prompt: "From, to, and over how long",
            default: Some(|c| gradual_here(&c.doc.tempo, c.playhead())),
        }),
        Action::new(
            "tempo.toggle-ramp",
            "Gradual Change to the Next Tempo",
            t,
            |c| {
                let (s, _) = segment(&c.doc.tempo, c.playhead());
                Outcome::command(TempoCommand::SetRamp {
                    at: MusicalTime::from_beats(s.start_beat),
                    on: !s.ramp,
                })
            },
        )
        .switch(|c| segment(&c.doc.tempo, c.playhead()).0.ramp)
        .when(|c| segment(&c.doc.tempo, c.playhead()).1.is_some())
        .or_say(|_| Some("There is no tempo after the playhead to go to")),
        Action::new(
            "tempo.remove-segment-nearest",
            "Remove Nearest Tempo Change",
            t,
            remove_nearest,
        )
        .needs(|c| nearest_segment(c).is_some(), "The tempo does not change anywhere"),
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

fn ramp(c: &mut Ctx) -> Outcome {
    let Some(text) = c.text() else {
        return Outcome::refused("no tempo given");
    };
    match gradual_at(&c.doc.tempo, c.playhead(), text) {
        Ok(cmds) => Outcome::commands(cmds.into_iter().map(Into::into).collect()),
        Err(why) => Outcome::refused(why),
    }
}

/// What a gradual change typed as `text` comes to if it begins at `at`.
pub fn gradual_at(
    map: &TempoMap,
    at: MusicalTime,
    text: &str,
) -> Result<Vec<TempoCommand>, String> {
    let asked = gradual(text)?;
    let from = asked.from.unwrap_or(map.bpm_at_tick(at));
    Ok(gradually(map, at..asked.end(map, at), from, asked.to))
}

/// What there is to write over when one is typed at `at`: the tempo there is.
pub fn gradual_here(map: &TempoMap, at: MusicalTime) -> String {
    let bpm = tidy(map.bpm_at_tick(at));
    format!("{bpm} -> {bpm} over 4 bars")
}

/// A gradual change of tempo as a person types it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gradual {
    /// Where they did not say, it is the tempo there is.
    pub from: Option<f64>,
    pub to: f64,
    /// How many bars it takes, or beats.
    pub count: u32,
    pub bars: bool,
}

impl Gradual {
    /// Where it has arrived if it begins at `start`: a bar is a bar of the meter
    /// it is in, and as far into the last as it began in the first.
    fn end(&self, map: &TempoMap, start: MusicalTime) -> MusicalTime {
        if !self.bars {
            let (_, denom) = map.time_sig_at_tick(start);
            return start + MusicalTime::note(u32::from(denom)) * i64::from(self.count);
        }
        let bar = map.bar_beat_at(start).bar;
        let into = start - map.start_of_bar(bar);
        map.start_of_bar(bar + self.count) + into
    }
}

/// `120 -> 140 over 4 bars`, `90 to 80 in 6 beats`, `140 over 4 bars`.
pub fn gradual(typed: &str) -> Result<Gradual, String> {
    let how = "write it as 120 -> 140 over 4 bars";
    let text = typed
        .to_lowercase()
        .replace("->", " to ")
        .replace(['→', '–', '-'], " to ");
    let words: Vec<&str> = text.split_whitespace().filter(|w| *w != "bpm").collect();
    let (from, to, count, unit) = match words[..] {
        [from, "to", to, "over" | "in", count, unit] => (Some(from), to, count, unit),
        [to, "over" | "in", count, unit] | ["to", to, "over" | "in", count, unit] => {
            (None, to, count, unit)
        }
        _ => return Err(how.into()),
    };
    let tempo = |word: &str| match word.parse::<f64>() {
        Ok(n) => bpm(n),
        Err(_) => Err(format!("`{word}` is not a tempo")),
    };
    let bars = match unit {
        "bar" | "bars" => true,
        "beat" | "beats" => false,
        _ => return Err(how.into()),
    };
    let long = 1..=9999;
    let count = count.parse::<u32>().ok().filter(|n| long.contains(n));
    Ok(Gradual {
        from: from.map(tempo).transpose()?,
        to: tempo(to)?,
        count: count.ok_or("it takes a whole number of bars or beats")?,
        bars,
    })
}

/// The change in force at `at`, and the one after it.
pub fn segment(tempo: &TempoMap, at: MusicalTime) -> (&TempoSegment, Option<&TempoSegment>) {
    let segments = tempo.segments();
    let begun = |s: &&TempoSegment| MusicalTime::from_beats(s.start_beat) <= at;
    let i = segments.iter().take_while(begun).count().max(1) - 1;
    (&segments[i], segments.get(i + 1))
}

/// Where the change in force at `at` starts: the one a *Set* edits.
pub fn in_force(tempo: &TempoMap, at: MusicalTime) -> MusicalTime {
    MusicalTime::from_beats(segment(tempo, at).0.start_beat)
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
    fn a_gradual_change_begins_at_the_playhead_and_is_as_many_bars_as_were_typed() {
        use crate::action::Value;
        use crate::EditState;
        use applause_model::document::Document;
        use applause_model::ids::IdAlloc;

        // A song in 4/4 that goes on in 3/4 from bar 3.
        let mut doc = Document::default();
        let beat = MusicalTime::BEAT;
        doc.apply(TempoCommand::SetTimeSignature {
            at: beat * 8,
            numer: 3,
            denom: 4,
        });
        let registry = Registry::standard();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let mut run = |doc: &mut Document, id: &str, at: MusicalTime, value| {
            let mut c = Ctx::new(&edit, doc, &mut ids);
            c.transient.playhead = at;
            c.value = value;
            let out = registry.resolve(id, &mut c).expect("registered");
            for cmd in out.commands {
                doc.apply(cmd);
            }
        };
        let typed = Some(Value::Text("90 over 3 bars".into()));
        run(&mut doc, "tempo.add-ramp-at-playhead", beat * 5, typed);
        let all = doc.tempo.segments().iter();
        let read: Vec<_> = all
            .map(|s| (s.start_beat, s.bpm, s.numer, s.ramp))
            .collect();
        assert_eq!(
            read,
            [
                (0.0, 120.0, 4, false),
                (5.0, 120.0, 4, true),
                (8.0, 111.0, 3, true),
                (15.0, 90.0, 3, false)
            ],
            "from beat 2 of bar 2 to beat 2 of bar 5, and the meter still changes"
        );
        run(&mut doc, "tempo.toggle-ramp", beat * 6, None);
        assert!(!doc.tempo.segments()[1].ramp);
        run(&mut doc, "tempo.toggle-ramp", beat * 6, None);
        assert!(doc.tempo.segments()[1].ramp);
    }

    #[test]
    fn a_gradual_change_is_read_as_people_write_one() {
        let asked = |from, to, count, bars| {
            Ok(Gradual {
                from,
                to,
                count,
                bars,
            })
        };
        for typed in [
            "120 -> 140 over 4 bars",
            "120→140 over 4 bars",
            "120-140 in 4 bars",
            " 120 bpm to 140 BPM over 4 Bars ",
        ] {
            assert_eq!(
                gradual(typed),
                asked(Some(120.0), 140.0, 4, true),
                "{typed}"
            );
        }
        assert_eq!(gradual("92.5 over 1 bar"), asked(None, 92.5, 1, true));
        assert_eq!(gradual("-> 80 over 6 beats"), asked(None, 80.0, 6, false));
        for typed in [
            "",
            "140",
            "120 -> 140",
            "120 -> 140 over 4",
            "120 -> 140 over 4 seconds",
            "120 -> 140 over 0 bars",
            "120 -> 140 over 2.5 bars",
            "120 -> 0 over 4 bars",
            "fast -> 140 over 4 bars",
        ] {
            assert!(gradual(typed).is_err(), "{typed}");
        }
    }

    #[test]
    fn a_typed_tempo_is_refused_outside_what_plays() {
        assert_eq!(bpm(120.0), Ok(120.0));
        assert_eq!(bpm(0.5), Err("0.5 bpm is outside 1–999".into()));
    }
}
