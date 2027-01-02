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

use applause_model::clip::ClipCommand;
use applause_model::command::Category;
use applause_model::document::Command;
use applause_model::harmony::{Chord, HarmonyCommand, Key, Use};
use applause_model::note::NoteCommand;
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_music::harmony::parse_numerals;
use applause_music::theory::{Mode, PitchClass};
use applause_time::MusicalTime;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Outcome, Registry, Request};
use crate::ops::key::To;
use crate::Selection;

pub fn install(r: &mut Registry) {
    let m = Category::Marker;
    r.extend([
        Action::new("harmony.set-chord", "Set Chord…", m, |c| {
            let looped = stretch(c);
            let over = looped.unwrap_or_else(|| bar(c));
            match chords(c.text().unwrap_or_default(), c.doc, over, looped.is_some()) {
                Ok(pins) => Outcome::commands(pins.into_iter().map(Into::into).collect()),
                Err(why) => Outcome::refused(why),
            }
        })
        .asking(ActionParam::Text {
            prompt: "Chord in this bar, or the loop (Am7, D/F#, none), or several, one to a bar",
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
        Action::new("harmony.change-key", "Put the Song in Another Key…", m, |c| {
            another_key(c, c.edit.selection.span())
        })
        .when(has_music)
        .or_say(|_| Some("There is nothing in the song yet"))
        .asking(ActionParam::Text {
            prompt: "The new key (D, F# minor), or how many semitones (2, -3): of the selected time, or the whole song",
            default: Some(|c| key_over(c, c.edit.selection.span()).map_or(String::new(), |k| k.name())),
        }),
        Action::new("harmony.write-chords", "Write the Chords as Notes", m, write_chords)
            .when(|c| !c.doc.harmony.chords.is_empty() || c.doc.tracks.iter().any(|t| has_notes(t) && !t.is_kit()))
            .or_say(|_| Some("Double-click the Chords lane to write some chords first")),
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
        .needs(|c| !c.doc.harmony.is_empty(), "No chord or key has been set by hand"),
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
        .needs(has_track, "Select a track first")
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

/// What a person typed over the stretch `(at, len)`: one chord, for all of it; or several,
/// one to a bar from `at` on. Between bar lines (`C | Am F | G`) those in one bar share
/// it, and `%` is the chord before once more. Numerals (`I vi IV V7`) are read in the
/// song's key. Several go round until a loop is full, if the stretch is one.
pub fn chords(
    typed: &str,
    doc: &Document,
    (at, len): (MusicalTime, MusicalTime),
    looped: bool,
) -> Result<Vec<HarmonyCommand>, String> {
    let bars: Vec<Vec<&str>> = match typed.contains('|') {
        true => typed.split('|').map(|b| b.split_whitespace().collect::<Vec<_>>()).collect(),
        false => typed.split_whitespace().map(|w| vec![w]).collect(),
    };
    let bars: Vec<_> = bars.into_iter().filter(|b| !b.is_empty()).collect();
    let (tempo, set) = (&doc.tempo, doc.harmony.key_at(at).map(|p| p.key));
    // Looked for once, and only if a numeral asks.
    let mut heard = None;
    let mut read = |word: &str| {
        chord(word).or_else(|why| {
            let key = || crate::harmony::of(doc).key_at(at).map(|k| k.key);
            let key = *heard.get_or_insert_with(|| set.or_else(key));
            let key = key.unwrap_or(Key { tonic: PitchClass(0), mode: Mode::Major });
            let one = parse_numerals(word, key, (4, 4)).filter(|all| all.len() == 1);
            one.map(|all| Some(all[0].chord)).ok_or(why)
        })
    };
    if bars.len() < 2 && bars.first().is_none_or(|b| b.len() < 2) {
        let chord = read(typed.trim_matches(|c: char| c == '|' || c.is_whitespace()))?;
        return Ok(vec![HarmonyCommand::PinChord { at, len, chord }]);
    }
    let mut out: Vec<(MusicalTime, MusicalTime, Option<Chord>)> = Vec::new();
    let mut here = at;
    let end = at + len;
    loop {
        for words in &bars {
            let next = tempo.next_bar(here);
            let beats = usize::from(tempo.time_sig_at_tick(here).0);
            let beat = (next - here).0 / beats.max(1) as i64;
            let each = (beats / words.len()) as i64;
            let over = (beats % words.len()) as i64;
            let mut from = here;
            for (n, word) in words.iter().enumerate() {
                // Whole beats where there are enough of them, the first the longest.
                let long = match each {
                    0 => MusicalTime((next - here).0 / words.len() as i64),
                    _ => MusicalTime(beat * (each + i64::from((n as i64) < over))),
                };
                let to = if n + 1 == words.len() { next } else { from + long };
                let to = if looped { to.min(end) } else { to };
                let chord = match *word {
                    "%" => out.last().map(|o| o.2).ok_or("there is no chord before the first to play again")?,
                    word => read(word)?,
                };
                match out.last_mut() {
                    Some(last) if last.2 == chord && last.0 + last.1 == from => last.1 = to - last.0,
                    _ if to > from => out.push((from, to - from, chord)),
                    _ => {}
                }
                from = to;
            }
            here = next;
        }
        if !looped || here >= end {
            break;
        }
    }
    Ok(out.into_iter().map(|(at, len, chord)| HarmonyCommand::PinChord { at, len, chord }).collect())
}

fn has_notes(t: &Track) -> bool {
    t.clips.iter().any(|k| !k.notes.is_empty())
}

/// The chords of the song, or of the loop the playhead is in, as a clip of held notes:
/// each as near to the last as it goes, over its bass note. On the selected track, if it
/// is an instrument's with room for them, or else on a new one.
fn write_chords(c: &mut Ctx) -> Outcome {
    let heard = crate::harmony::of(c.doc);
    let (from, to) = match stretch(c) {
        Some((at, len)) => (at, at + len),
        None => (MusicalTime::ZERO, MusicalTime(i64::MAX / 4)),
    };
    let spans: Vec<(MusicalTime, MusicalTime, Chord)> = (heard.chords_in(from, to).iter())
        .map(|s| (s.at.max(from), (s.at + s.len).min(to), s.chord))
        .filter(|(at, end, _)| end > at)
        .collect();
    let (Some(first), Some(last)) = (spans.first(), spans.last()) else {
        return Outcome::refused("there are no chords yet: double-click the Chords lane to write some");
    };
    // Whole bars, so that what is written can be repeated.
    let start = c.doc.tempo.start_of_bar(c.doc.tempo.bar_beat_at(first.0).bar).max(from);
    let end = match c.doc.tempo.start_of_bar(c.doc.tempo.bar_beat_at(last.1).bar) {
        at if at == last.1 => at,
        at => c.doc.tempo.next_bar(at).min(to),
    };
    let free = |t: &&Track| {
        let plays = t.kind == TrackKind::Midi && !t.is_kit();
        plays && !t.clips.iter().any(|k| k.start < end && k.start + k.len > start)
    };
    let selected = c.track().and_then(|t| c.doc.track(t)).filter(free).map(|t| t.id);
    let mut cmds: Vec<Command> = Vec::new();
    let track = selected.unwrap_or_else(|| {
        let (id, kind, name) = (c.ids.track(), TrackKind::Midi, super::track::free_name(c, "Chords"));
        cmds.push(TrackCommand::Add { id, kind, name }.into());
        id
    });
    let (clip, len) = (c.ids.clip(), end - start);
    cmds.push(ClipCommand::AddMidi { track, clip, start, len }.into());
    let mut before = vec![60, 64, 67];
    for (at, end, chord) in spans {
        before = voiced(chord, &before);
        let low = 36 + (i32::from(chord.lowest().0) - 36).rem_euclid(12) as u8;
        for pitch in std::iter::once(low).chain(before.iter().copied()) {
            let note = c.ids.note();
            let (start, len) = (at - start, end - at);
            cmds.push(NoteCommand::Add { track, clip, note, pitch, start, len, velocity: 0.7 }.into());
        }
    }
    let mut held = Selection::new();
    held.add_clip(track, clip);
    Outcome::selecting(cmds, held).saying("Wrote the chords as notes")
}

/// The notes of a chord one above the other, turned over so that they are as near as can
/// be to those `before`, and about the middle of the keyboard.
fn voiced(chord: Chord, before: &[u8]) -> Vec<u8> {
    let tones: Vec<i32> = chord.tones().map(|t| i32::from(t.0)).collect();
    let stack = |lowest: i32| {
        let mut notes: Vec<i32> = tones.iter().map(|t| lowest + (t - lowest).rem_euclid(12)).collect();
        notes.sort_unstable();
        notes
    };
    let far = |notes: &Vec<i32>| -> i32 {
        let near = |n: &i32| before.iter().map(|b| (n - i32::from(*b)).abs()).min().unwrap_or(0);
        // And not further and further up or down.
        let middle = notes.iter().sum::<i32>() / notes.len().max(1) as i32;
        notes.iter().map(near).sum::<i32>() * 2 + (middle - 63).abs()
    };
    let all = (52..=67).filter(|low: &i32| tones.contains(&low.rem_euclid(12))).map(stack);
    all.min_by_key(far).unwrap_or_default().into_iter().map(|n| n as u8).collect()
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

/// What is typed put to that much of the song.
pub(super) fn another_key(c: &Ctx, over: crate::ops::key::Over) -> Outcome {
    let to = To::parse(c.text().unwrap_or_default());
    let now = key_over(c, over);
    match to.and_then(|to| to.from(now)) {
        Ok(by) => Outcome::request(Request::ChangeKey { by, now, over }),
        Err(why) => Outcome::refused(why),
    }
}

/// The key that most of the song is in, or most of a stretch of it: of two that have as
/// much of it, the one it begins in.
pub(super) fn key_over(c: &Ctx, over: crate::ops::key::Over) -> Option<Key> {
    let heard = crate::harmony::of(c.doc);
    let part = |k: &applause_music::theory::KeySpan| match over {
        Some((from, to)) => (k.at + k.len).min(to) - k.at.max(from),
        None => k.len,
    };
    let much = |key: Key| {
        let same = heard.keys.iter().filter(|k| k.key == key);
        same.map(|k| part(k).at_least_zero().0).sum::<i64>()
    };
    let here = heard.keys.iter().filter(|k| part(k) > MusicalTime::ZERO);
    here.rev().map(|k| k.key).max_by_key(|k| much(*k))
}

fn has_music(c: &Ctx) -> bool {
    let tracks = c.doc.tracks.iter();
    tracks.filter(|t| !t.reference).any(|t| !t.clips.is_empty() || !t.audio_clips.is_empty())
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

    #[test]
    fn several_chords_are_one_to_a_bar_and_bar_lines_share_one() {
        let doc = Document::default();
        let bar = MusicalTime::BEAT * 4;
        let read = |typed: &str, bars: i64, looped| -> Vec<(f64, f64, String)> {
            let all = chords(typed, &doc, (bar, bar * bars), looped).unwrap();
            let one = |p: HarmonyCommand| match p {
                HarmonyCommand::PinChord { at, len, chord } => {
                    (at.beats() / 4.0, len.beats() / 4.0, chord_name(chord))
                }
                _ => unreachable!(),
            };
            all.into_iter().map(one).collect()
        };
        let is = |at: f64, len: f64, name: &str| (at, len, name.to_string());
        assert_eq!(read("Am7", 2, false), [is(1.0, 2.0, "Am7")]);
        let four = [is(1.0, 1.0, "C"), is(2.0, 1.0, "Am"), is(3.0, 1.0, "F"), is(4.0, 1.0, "G7")];
        assert_eq!(read("C Am F G7", 1, false), four);
        assert_eq!(read(" I  vi IV V7 ", 1, false), four);
        assert_eq!(read("C | Am F | %", 1, false), [is(1.0, 1.0, "C"), is(2.0, 0.5, "Am"), is(2.5, 1.5, "F")]);
        assert_eq!(
            read("| C D E |", 1, false),
            [is(1.0, 0.5, "C"), is(1.5, 0.25, "D"), is(1.75, 0.25, "E")]
        );
        // Round and round in a loop, up to where that ends.
        assert_eq!(read("C G", 3, true), [is(1.0, 1.0, "C"), is(2.0, 1.0, "G"), is(3.0, 1.0, "C")]);
        assert!(chords("C Hm", &doc, (bar, bar), false).unwrap_err().contains("Hm"));
        assert!(chords("% C", &doc, (bar, bar), false).is_err());
    }

    #[test]
    fn chords_move_no_further_than_they_need_to() {
        let parse = |name| Chord::parse(name).unwrap();
        let mut now = vec![60, 64, 67];
        for name in ["Am", "F", "C", "G", "Em", "Dm7", "G7", "C"] {
            let next = voiced(parse(name), &now);
            assert_eq!(next.len(), parse(name).tones().count());
            assert!(next.iter().all(|n| parse(name).contains(PitchClass(n % 12))));
            assert!((52..=79).contains(&next[0]) && next.windows(2).all(|w| w[0] < w[1]));
            let moved: i32 = next.iter().map(|n| now.iter().map(|b| (*n as i32 - *b as i32).abs()).min().unwrap()).sum();
            assert!(moved <= 6, "{name}: {now:?} to {next:?}");
            now = next;
        }
    }
}
