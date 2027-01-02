//! **`clip.*`**, as far as it is about how long a recording lasts.
//!
//! The work is in [`ops::stretch`](crate::ops::stretch), which the handles on a clip
//! go by as well. Here is what is to be stretched and to how long: to so many bars, to
//! the song's tempo, to its own speed, or by numbers.
//!
//! The selected clips are stretched as one, as they are by a handle. Where they are to
//! have a certain speed and do not have the same one now, each goes from its own
//! beginning instead.

use applause_model::clip::{ClipCommand, StretchAlgo};
use applause_model::command::Category;
use applause_model::ids::TrackId;
use applause_model::track::Track;
use applause_time::MusicalTime;

use super::clip::has_audio;
use super::clips;
use crate::action::{Action, ActionParam, Ctx, Edit, Outcome, Registry, Request, Value};
use crate::ops::clips::Kind;
use crate::ops::groove::{self, Put};
use crate::ops::notes::{self, Group};
use crate::ops::stretch::{self as ops, End, Placed, Pull, Together};
use crate::ops::tighten;
use crate::ops::tonal::Tones;
use crate::ops::voice;

pub fn install(r: &mut Registry) {
    let k = Category::Clip;
    r.extend([
        Action::new("clip.fit-to-bars", "Fit to Bars…", k, fit_to_bars)
            .needs(has_audio, "Select an audio clip first")
            .asking(ActionParam::Number {
                prompt: "How many bars it is to last",
                default: Some(bars_now),
            }),
        Action::new(
            "clip.match-tempo",
            "Match the Song's Tempo…",
            k,
            match_tempo,
        )
        .needs(has_audio, "Select an audio clip first")
        .asking(ActionParam::Number {
            prompt: "The recording's own tempo, in BPM",
            default: Some(tempo_now),
        }),
        Action::new("clip.match-tempo-heard", "Match the Song's Tempo by Ear", k, |c| {
            one_tempo(c, false)
        })
        .needs(has_audio, "Select an audio clip first"),
        Action::new("clip.tempo-from-recording", "Set the Song's Tempo from It", k, |c| {
            one_tempo(c, true)
        })
        .needs(has_audio, "Select an audio clip first"),
        Action::new("clip.own-speed", "Back to Its Own Speed", k, own_speed)
            .needs(is_changed, "Select an audio clip first")
            .or_say(|c| has_audio(c).then_some("It plays at its own speed already")),
        tighten::<1>("clip.tighten-beats", "Tighten to the Beats"),
        tighten::<2>("clip.tighten-eighths", "Tighten to Eighths"),
        tighten::<3>("clip.tighten-triplets", "Tighten to Eighth Triplets"),
        tighten::<4>("clip.tighten-sixteenths", "Tighten to Sixteenths"),
        Action::new("clip.line-up", "Line Up with Another Track…", k, line_up)
            .needs(|c| lead(c).is_some(), "Select an audio clip first")
            .or_say(|c| has_audio(c).then_some("No other track has a recording at the same time"))
            .asking(ActionParam::Text {
                prompt: "The track to be together with",
                default: Some(|c| lead(c).map_or_else(String::new, |t| t.name.clone())),
            }),
        Action::new("clip.remove-noise", "Take Out Steady Noise", k, remove_noise)
            .needs(|c| has_audio(c) || c.number().is_some(), "Select an audio clip first"),
        Action::new("clip.take-apart", "Split into Voice, Drums, Bass and Other", k, |c| {
            let audio = clips(c).into_iter().filter(|r| !r.is_midi());
            Outcome::request(Request::Unmix(audio.map(|r| (r.track, r.id)).collect()))
        })
        .needs(has_audio, "Select the recording of a song first"),
        Action::new("clip.copy-groove", "Copy the Groove", k, copy_groove)
            .needs(|c| has_audio(c) || !played(c).is_empty(), "Select an audio clip or notes first"),
        Action::new("clip.give-groove", "Play It in the Copied Groove", k, give_groove)
            .needs(|c| c.edit.groove.is_some() && (has_audio(c) || !played(c).is_empty()), "Select an audio clip or notes first")
            .or_say(|c| c.edit.groove.is_none().then_some("Copy the groove of a clip first")),
        Action::new("clip.loosen", "Half as Tight", k, |c| loosen(c, 0.5)).needs(is_retimed, "No selected recording has had its timing changed"),
        Action::new("clip.as-played", "As It Was Played", k, |c| loosen(c, 0.0))
            .needs(is_retimed, "Select an audio clip first")
            .or_say(|c| has_audio(c).then_some("Nothing in it was moved")),
        Action::new("clip.tune-voice", "Correct the Pitch of a Voice", k, tune).needs(has_audio, "Select an audio clip first"),
        Action::new("clip.steady-voice", "Hold the Notes of a Voice Steady…", k, steady)
            .needs(has_audio, "Select an audio clip first")
            .asking(ActionParam::Number {
                prompt: "How much of the wavering is taken out (%)",
                default: Some(|_| 50.0),
            }),
        Action::new("clip.as-sung", "Pitch as It Was Sung", k, as_sung)
            .needs(|c| clips(c).iter().any(|r| is_tuned(&r.kind)), "Select an audio clip first")
            .or_say(|c| has_audio(c).then_some("No note of it was changed")),
    ]);
}

/// What moves every hit of the selected clips to the nearest of `N` lines in a beat.
fn tighten<const N: i64>(id: &'static str, title: &'static str) -> Action {
    Action::new(id, title, Category::Clip, |c| match together(c) {
        Some(clips) => {
            let grid = MusicalTime(MusicalTime::BEAT.0 / N);
            Outcome::request(Request::Tighten { clips, grid })
        }
        None => Outcome::refused("no audio clip is selected"),
    })
    .needs(has_audio, "Select an audio clip first")
}

/// The track the selected recordings are most likely to be a double of.
fn lead<'a>(c: &Ctx<'a>) -> Option<&'a Track> {
    let clips = together(c)?;
    c.doc.track(*tighten::leads(c.doc, clips.clips()).first()?)
}

/// The selected recordings put together with what is on the track that is named, those of
/// each track by themselves: two doubles are two playings.
fn line_up(c: &mut Ctx) -> Outcome {
    let Some(name) = c.text().map(str::trim) else {
        return Outcome::refused("no track was named");
    };
    let all = clips(c);
    let Some(clips) = together(c) else {
        return Outcome::refused("no audio clip is selected");
    };
    // Two tracks can have one name: the one there is something on is meant.
    let leads = tighten::leads(c.doc, clips.clips());
    let named = leads.iter().filter_map(|id| c.doc.track(*id));
    let Some(lead) = named.clone().find(|t| t.name.eq_ignore_ascii_case(name)).map(|t| t.id) else {
        return Outcome::refused("no other track of that name has a recording at the same time");
    };
    let mut tracks: Vec<TrackId> = all.iter().map(|r| r.track).collect();
    tracks.sort_unstable();
    tracks.dedup();
    let of = |track: TrackId| {
        Together::of(&all.iter().filter(|r| r.track == track).cloned().collect::<Vec<_>>())
    };
    Outcome::request(Request::LineUp { lead, each: tracks.into_iter().filter_map(of).collect() })
}

/// The noise of the tracks that the selected recordings are on, or of the one that is given
/// by its number, as the window of a noise remover does.
fn remove_noise(c: &mut Ctx) -> Outcome {
    let named = c.number().map(|n| vec![TrackId(n as u64)]);
    let mut tracks = named.unwrap_or_else(|| clips(c).iter().map(|r| r.track).collect());
    tracks.sort_unstable();
    tracks.dedup();
    match tracks.is_empty() {
        true => Outcome::refused("no audio clip is selected"),
        false => Outcome::request(Request::RemoveNoise(tracks)),
    }
}

/// The notes a groove is taken from or put on: the selected ones in the piano roll, and
/// otherwise all those of the selected clips.
fn played(c: &Ctx) -> Vec<Group> {
    if matches!(super::edit::what(c), super::edit::What::Notes) {
        return super::notes(c);
    }
    let all = clips(c).into_iter().filter(|r| r.is_midi());
    let all = all.filter_map(|r| notes::all_in(c.doc, r.track, r.id));
    all.filter(|g| !g.notes.is_empty()).collect()
}

/// The recordings, unless it is notes that are selected.
fn recorded(c: &Ctx) -> Option<Together> {
    let notes = matches!(super::edit::what(c), super::edit::What::Notes);
    together(c).filter(|_| !notes)
}

fn copy_groove(c: &mut Ctx) -> Outcome {
    // What is written says exactly how it is played, and is not listened for.
    let hits = groove::struck(&played(c));
    match (hits.first(), recorded(c)) {
        (Some(first), _) => match groove::of(&c.doc.tempo, &hits) {
            Some(g) => Outcome::edit(Edit::Groove(g)).saying(g.said(&c.doc.tempo, first.at, hits.len())),
            None => Outcome::refused("it has too few notes for a groove"),
        },
        (None, Some(all)) => {
            let clips = all.clips().iter().map(|(track, c)| (*track, c.id)).collect();
            Outcome::request(Request::HearGroove { clips })
        }
        (None, None) => Outcome::refused("nothing is selected that has a groove"),
    }
}

/// All of the groove's timing, and half the way to how loud it is: a part's own accents
/// are still there. The panel in the piano roll has both by the slider.
fn give_groove(c: &mut Ctx) -> Outcome {
    let Some(groove) = c.edit.groove else {
        return Outcome::refused("no groove was copied");
    };
    let mut now = played(c);
    let mut next = groove::put(&c.doc.tempo, &now, Put { groove, time: 1.0, loud: 0.5 });
    let mut cmds = notes::room_before(c.doc, &mut next, |clip, by| notes::later(&mut now, clip, by));
    cmds.extend(crate::ops::phrase::diff(&now, &next));
    match recorded(c) {
        Some(clips) => Outcome::request(Request::GiveGroove { before: cmds, clips, groove }),
        None => {
            let count: usize = now.iter().map(|g| g.notes.len()).sum();
            Outcome::commands(cmds).saying(format!("{count} notes are in the groove now"))
        }
    }
}

/// Whether something in one of the selected clips is heard at another moment than it was
/// played.
fn is_retimed(c: &Ctx) -> bool {
    let moved = |kind: &Kind| matches!(kind, Kind::Audio(a) if !a.timing.in_time());
    clips(c).iter().any(|r| moved(&r.kind))
}

fn is_tuned(kind: &Kind) -> bool {
    matches!(kind, Kind::Audio(a) if !a.timing.sung().is_empty())
}

/// Every note of the selected recordings onto the nearest of the song's scale, or the
/// nearest there is where it has none.
fn tune(c: &mut Ctx) -> Outcome {
    let Some(all) = together(c) else {
        return Outcome::refused("no audio clip is selected");
    };
    let tones = c.prefs.scale.map_or(Tones::ALL, Tones::of_scale);
    let clips = all.clips().iter().map(|(track, c)| (*track, c.id)).collect();
    Outcome::request(Request::TuneVoice { clips, tones })
}

fn steady(c: &mut Ctx) -> Outcome {
    let (Some(all), Some(much)) = (together(c), c.number()) else {
        return Outcome::refused("no audio clip is selected");
    };
    let clips = all.clips().iter().map(|(track, c)| (*track, c.id)).collect();
    Outcome::request(Request::SteadyVoice { clips, much: (much / 100.0).clamp(0.0, 1.0) as f32 })
}

fn as_sung(c: &mut Ctx) -> Outcome {
    let all = together(c).map(|all| all.clips().to_vec()).unwrap_or_default();
    let back = |(track, c): &Placed| {
        let one = std::slice::from_ref(&(*track, c.clone())).to_vec();
        voice::set(&one, &c.timing.clone().singing(Vec::new()))
    };
    Outcome::commands(all.iter().flat_map(back).collect())
}

/// Have what was moved in the selected clips go only so much of the way.
fn loosen(c: &mut Ctx, by: f64) -> Outcome {
    match together(c) {
        Some(all) => Outcome::commands(crate::ops::tighten::loosened(&all, by)),
        None => Outcome::refused("no audio clip is selected"),
    }
}

/// The selected audio clips, as one.
fn together(c: &Ctx) -> Option<Together> {
    Together::of(&clips(c))
}

/// Whether one of the selected clips is longer or shorter than it was recorded.
fn is_changed(c: &Ctx) -> bool {
    clips(c).iter().any(|r| match &r.kind {
        Kind::Audio(a) => (a.read_rate() - 1.0).abs() > 1e-9,
        Kind::Midi(_) => false,
    })
}

/// The nearest whole number of bars to what they last.
fn bars_now(c: &Ctx) -> f64 {
    let Some(all) = together(c) else {
        return 1.0;
    };
    let bar = c.doc.tempo.ticks_per_bar(all.span().0).0.max(1);
    (all.len().0 as f64 / bar as f64).round().max(1.0)
}

/// A tempo the recording may have. See [`ops::tempo_guess`].
pub fn tempo_now(c: &Ctx) -> f64 {
    let song = c
        .doc
        .tempo
        .bpm_at_tick(together(c).map_or(MusicalTime::ZERO, |a| a.span().0));
    let guess = || {
        let all = together(c)?;
        let name = ops::name_of(&all.clips()[0].1);
        Some(ops::tempo_guess(
            &name,
            all.own_seconds(&c.doc.tempo)?,
            song,
        ))
    };
    guess().unwrap_or(song)
}

/// Stretch each of `these` by its pull, as one step. The selected stretch of the song
/// goes along if they are stretched as one.
fn pulled(c: &Ctx, these: Vec<(Together, Pull)>) -> Outcome {
    let (tempo, rate) = (&c.doc.tempo, c.sample_rate);
    let mut cmds = Vec::new();
    for (all, pull) in &these {
        cmds.extend(all.commands(c.doc, pull, &all.stretched(tempo, rate, pull)));
    }
    if cmds.is_empty() {
        return Outcome::refused("It is like that already");
    }
    let ([(all, pull)], Some((from, to))) = (&these[..], c.edit.selection.span()) else {
        return Outcome::commands(cmds);
    };
    let mut selection = c.edit.selection.clone();
    selection.set_span(Some((all.place(pull, from), all.place(pull, to))));
    Outcome::selecting(cmds, selection)
}

/// Have the selected clips last `len`, all together.
fn made(c: &Ctx, all: Together, len: MusicalTime) -> Outcome {
    match all.within(&c.doc.tempo, End::Right, len) {
        (_, Some(limit)) => Outcome::refused(format!("That cannot be done: {}", limit.in_words())),
        (len, None) if len == all.len() => Outcome::refused("It lasts that long already"),
        (len, None) => pulled(
            c,
            vec![(all, Pull::new(End::Right, len, c.edit.keep_pitch))],
        ),
    }
}

fn fit_to_bars(c: &mut Ctx) -> Outcome {
    let (Some(all), Some(bars)) = (together(c), c.number()) else {
        return Outcome::refused("no number of bars given");
    };
    if !(bars > 0.0 && bars <= 10_000.0) {
        return Outcome::refused("a clip lasts more than no bars at all");
    }
    let bar = c.doc.tempo.ticks_per_bar(all.span().0);
    let len = MusicalTime((bar.0 as f64 * bars).round() as i64);
    made(c, all, len)
}

fn match_tempo(c: &mut Ctx) -> Outcome {
    let (Some(all), Some(bpm)) = (together(c), c.number()) else {
        return Outcome::refused("no tempo given");
    };
    if !(10.0..=1000.0).contains(&bpm) {
        return Outcome::refused("a tempo is between 10 and 1000 BPM");
    }
    match all.len_at_tempo(&c.doc.tempo, bpm) {
        Some(len) => made(c, all, len),
        None => Outcome::refused(
            "these clips are at different speeds: first bring them back to their own",
        ),
    }
}

/// The selected clips and the song at one tempo, by listening: the `song` at theirs, or
/// they at the song's.
fn one_tempo(c: &mut Ctx, song: bool) -> Outcome {
    let keep = c.edit.keep_pitch;
    match together(c) {
        Some(clips) => Outcome::request(Request::OneTempo { clips, song, keep }),
        None => Outcome::refused("no audio clip is selected"),
    }
}

fn own_speed(c: &mut Ctx) -> Outcome {
    let keep = c.edit.keep_pitch;
    let these = Together::alike(&clips(c), keep)
        .into_iter()
        .filter_map(|all| {
            let len = all.own_len(&c.doc.tempo, End::Right)?;
            Some((all, Pull::new(End::Right, len, keep)))
        });
    pulled(c, these.collect())
}

/// Have the selected clips as many times as long as they were recorded, and as many
/// semitones higher, as is typed. They play what they played.
///
/// **compound**: two numbers, since for a tape one is not to be had without the other.
pub(super) fn set(c: &mut Ctx) -> Outcome {
    let value = c
        .value
        .clone()
        .unwrap_or_else(|| Value::Text(String::new()));
    let fields = value.fields();
    let [stretch, pitch] = fields.as_slice() else {
        return Outcome::refused("write it as two numbers: 1.5, 0");
    };
    let (Ok(stretch), Ok(pitch)) = (stretch.parse::<f64>(), pitch.parse::<f64>()) else {
        return Outcome::refused("write it as two numbers: 1.5, 0");
    };
    if !(ops::LEAST..=ops::MOST).contains(&stretch) {
        return Outcome::refused(
            "a clip can be between a tenth of its own length and ten times it",
        );
    }
    if !(-24.0..=24.0).contains(&pitch) {
        return Outcome::refused("a clip can be up to 24 semitones higher or lower");
    }
    let keep = c.edit.keep_pitch;
    let these = Together::alike(&clips(c), keep)
        .into_iter()
        .filter_map(|all| {
            let pull = all.set(&c.doc.tempo, (stretch, pitch), keep)?;
            Some((all, pull))
        });
    pulled(c, these.collect())
}

/// Whether the first selected audio clip keeps its pitch when it is stretched. One that
/// has never been goes by the way that was chosen last.
pub fn keeps_pitch(c: &Ctx) -> bool {
    let first = clips(c).into_iter().find_map(|r| match r.kind {
        Kind::Audio(a) => Some(a),
        Kind::Midi(_) => None,
    });
    first.is_some_and(|a| ops::keeps_pitch(&a, c.edit.keep_pitch))
}

/// Have the selected audio clips stretched this way from now on, and those that are
/// stretched for the first time after them.
pub(super) fn set_way(c: &mut Ctx, algo: StretchAlgo) -> Outcome {
    let others = clips(c).into_iter().filter_map(|r| match r.kind {
        Kind::Audio(a) if a.algo != algo => Some((r.track, r.id)),
        _ => None,
    });
    let set = |(track, clip)| ClipCommand::SetAudioStretchAlgo { track, clip, algo }.into();
    let keep = algo != StretchAlgo::Resample;
    Outcome::commands(others.map(set).collect()).with(Edit::KeepPitch(keep))
}
