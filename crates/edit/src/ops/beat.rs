//! **Recordings and the song in time with one another**, once it is known where the beats
//! of a recording are ([`applause_session::Session::beat_of`]).
//!
//! Either the clips go to the song: they are stretched to its tempo, and moved by less
//! than a beat, so that theirs are where the song's are. Or the song goes to the clips:
//! it gets their tempo, they last as many seconds as they did, and the first beat of
//! theirs begins a bar.
//!
//! Several clips are one recording here, as they are by a handle, and a loop that was cut
//! up is listened to as a whole. Where they are on several tracks it is
//! [one of those](listened_to) that is listened to.

use applause_model::clip::AudioClip;
use applause_model::document::{Command, Document};
use applause_model::tempo::TempoCommand;
use applause_session::Beat;
use applause_time::{MusicalTime, TempoMap};

use super::form::{self, Role};
use super::stretch::{changes, name_of, said_tempo, End, Placed, Pull, Together};

/// A beat this far before the song begins is one at its beginning, in seconds.
const NEARLY: f64 = 0.03;
/// What is as near as this is there already: nobody hears more exactly, in seconds.
const THERE: f64 = 0.005;
/// Hits further than this from an even beat are worth a word, in seconds.
const LOOSE: f64 = 0.015;
/// No more tracks than this are listened to for a beat.
const MOST: usize = 5;

/// The clips to listen to, first to last: those on the track that has most of them, and should
/// no beat be heard there, those on the next. Of tracks that have as much, as the parts of one
/// song have, the drums come first and the voice last.
pub fn listened_to(doc: &Document, all: &Together) -> Vec<Vec<Placed>> {
    let mut clips = all.clips().to_vec();
    clips.sort_by_key(|(track, c)| (*track, c.start));
    let mut tracks: Vec<Vec<Placed>> = clips.chunk_by(|a, b| a.0 == b.0).map(<[_]>::to_vec).collect();
    tracks.sort_by_cached_key(|on| {
        let long = on.iter().map(|(_, c)| c.len.0).sum::<i64>();
        let name = doc.track(on[0].0).map(|t| t.name.clone()).unwrap_or_default();
        let hard = match form::named(&name) {
            Some(Role::Drums) => 0,
            None | Some(Role::More) => 1,
            Some(Role::Voice) => 3,
            Some(_) => 2,
        };
        (std::cmp::Reverse(long), hard)
    });
    tracks.truncate(MOST);
    tracks
}

/// Twice as fast or half as fast is as true of a beat. What the clip's name says decides,
/// or else what is nearest to `near`, if anything.
fn times(clip: &AudioClip, bpm: f64, near: Option<f64>) -> f64 {
    as_many(&name_of(clip), bpm, near)
}

/// The tempo of a loop called `name`, of which this beat was heard: what the name says it
/// is where nothing was, and otherwise what is heard, twice or half as fast if that is
/// what the name says or else nearer to the `song`'s.
pub fn of_a_loop(beat: Option<&Beat>, name: &str, song: f64) -> Option<f64> {
    match beat {
        Some(beat) => Some(beat.bpm * as_many(name, beat.bpm, Some(song))),
        None => said_tempo(name),
    }
}

/// How many times as fast as `bpm` a recording of that name goes.
fn as_many(name: &str, bpm: f64, near: Option<f64>) -> f64 {
    let said = said_tempo(name);
    let all = [1.0, 2.0, 0.5];
    let named = |said: f64| all.into_iter().find(|t| (bpm * t / said - 1.0).abs() < 0.03);
    let far = |t: &f64, near: f64| (bpm * t / near).log2().abs();
    said.and_then(named)
        .or_else(|| {
            let near = near?;
            all.into_iter().min_by(|a, b| far(a, near).total_cmp(&far(b, near)))
        })
        .unwrap_or(1.0)
}

/// A tempo in words.
fn said(bpm: f64) -> String {
    format!("{} BPM", (bpm * 100.0).round() / 100.0)
}

/// What is worth knowing of a beat that is not an even one.
fn loosely(beat: &Beat) -> String {
    match beat.drift > LOOSE {
        true => format!(
            ". The playing is not even: about {:.0} ms to either side of the beat",
            beat.drift * 1000.0
        ),
        false => String::new(),
    }
}

/// Have `all` go at the song's tempo with their beats on the song's. `beat` is what was
/// heard of these clips, one of those [`listened_to`], and `rate` is that of their offsets. What does it,
/// and what to say about it.
pub fn to_the_song(
    doc: &Document,
    rate: u32,
    all: &Together,
    heard: &[Placed],
    beat: &Beat,
    keep: bool,
) -> Result<(Vec<Command>, String), String> {
    let tempo = &doc.tempo;
    let (_, clip) = heard.first().ok_or("there is no audio clip")?;
    let song = tempo.bpm_at_tick(clip.start);
    let bpm = beat.bpm * times(clip, beat.bpm, Some(song));
    let len = all.len_at_tempo(tempo, bpm).ok_or(
        "these clips are at different speeds: first bring them back to their own",
    )?;
    let same = (len.0 as f64 / all.len().0 as f64 - 1.0).abs() < 1e-4;
    let len = if same { all.len() } else { len };
    if let (_, Some(limit)) = all.within(tempo, End::Right, len) {
        let (bpm, why) = (said(bpm), limit.in_words());
        return Err(format!("It goes at {bpm}, and that cannot be done: {why}"));
    }
    let pull = Pull::new(End::Right, len, keep);
    let now = all.stretched(tempo, rate, &pull);

    let start = all.place(&pull, clip.start);
    let first = start + MusicalTime::from_beats(beat.first * bpm / 60.0);
    let mut by = first.quantize(MusicalTime::BEAT) - first;
    if same && by.beats().abs() * 60.0 / song < THERE {
        return Ok((Vec::new(), String::new()));
    }
    let before = tempo.seconds_at(MusicalTime::ZERO - (all.span().0 + by).min(MusicalTime::ZERO));
    if before > NEARLY {
        by = by + MusicalTime::BEAT;
    } else if before > 0.0 {
        by = MusicalTime::ZERO - all.span().0;
    }
    let cmds = all.moved(doc, &pull, &now, by);
    let (bpm, song, loose) = (said(bpm), said(song), loosely(beat));
    Ok((cmds, format!("It was played at {bpm} and goes with the song\'s {song} now{loose}")))
}

/// Have the song go at the tempo of `all`, as fast as they are played now, and begin a
/// bar with their first beat.
pub fn from_the_recording(
    doc: &Document,
    all: &Together,
    heard: &[Placed],
    beat: &Beat,
) -> Result<(Vec<Command>, String), String> {
    let was = &doc.tempo;
    let (from, to) = all.span();
    if !was.changes_in(&(from + MusicalTime(1)..to)).is_empty()
        || (was.bpm_at_tick(from) - was.bpm_at_tick(to - MusicalTime(1))).abs() > 1e-9
    {
        return Err("The song changes its tempo there: first have it keep one".into());
    }
    let (_, clip) = heard.first().ok_or("there is no audio clip")?;
    let faster = clip.read_rate();
    let bpm = beat.bpm * faster * times(clip, beat.bpm, None);
    // Where the tempo that is heard there was set.
    let at = (was.segments().iter().map(|s| MusicalTime::from_beats(s.start_beat)))
        .take_while(|at| *at <= from)
        .last()
        .unwrap_or(MusicalTime::ZERO);
    let mut now = was.clone();
    now.set_tempo_at(at, bpm);

    let since = |at| was.seconds_at(at) - was.seconds_at(from);
    let ticks = |seconds: f64| MusicalTime::from_beats(now.beat_at_seconds(seconds.max(0.0)));
    let first = since(clip.start) + beat.first / faster;
    let bar = nearest_bar(&now, ticks(now.seconds_at(from) + first));
    let mut begins = now.seconds_at(bar) - first;
    if begins < -NEARLY {
        begins = now.seconds_at(now.next_bar(bar)) - first;
    }
    // What was recorded to it, or is another track of the same song, stays with it, also what
    // begins before it does.
    let every = doc.tracks.iter().flat_map(|t| t.audio_clips.iter().map(|c| (t.id, c.clone())));
    let all = Together::new(every.collect()).ok_or("there is no audio clip")?;
    let mut at_bar = now.next_bar(bar);
    while begins + since(all.span().0) < -NEARLY {
        begins = now.seconds_at(at_bar) - first;
        at_bar = now.next_bar(at_bar);
    }
    let begins = begins.max(0.0);
    let same = (was.bpm_at_tick(from) - bpm).abs() < 1e-9;
    if same && (begins - was.seconds_at(from)).abs() < THERE {
        return Ok((Vec::new(), String::new()));
    }
    let placed = |c: &AudioClip| {
        let mut c = c.clone();
        let place = |at| ticks(begins + since(at));
        let (start, end) = (place(c.start), place(c.start + c.len));
        c.fade_in = place(c.start + c.fade_in) - start;
        c.fade_out = end - place(c.start + c.len - c.fade_out);
        (c.start, c.len) = (start, (end - start).max(MusicalTime(1)));
        c
    };
    let mut cmds: Vec<Command> = Vec::new();
    if !same {
        cmds.push(TempoCommand::SetSegment { at, bpm }.into());
    }
    let clips = all.clips().iter();
    cmds.extend(clips.flat_map(|(track, c)| changes(*track, c, &placed(c))));
    if !cmds.is_empty() {
        cmds.extend(all.takes(doc, placed));
    }
    let (bpm, loose) = (said(bpm), loosely(beat));
    Ok((cmds, format!("The song goes at {bpm} now, as the recording does{loose}")))
}

/// The bar line that is nearest to `at`.
fn nearest_bar(tempo: &TempoMap, at: MusicalTime) -> MusicalTime {
    let next = tempo.next_bar(at);
    let bar = tempo.start_of_bar(tempo.bar_beat_at(at).bar);
    match at - bar <= next - at {
        true => bar,
        false => next,
    }
}
