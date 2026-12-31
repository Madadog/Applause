//! **A lane drawn from a sound**: how loud a track is, how bright or how high,
//! written down as a curve on something else.
//!
//! What the sound does has been found out already
//! ([`Session::begin_hearing`](applause_session::Session::begin_hearing)). From
//! there it is four steps, each of them something a person can set:
//!
//! 1. one thing is read off it ([`Follows`]), in units a person knows: decibels,
//!    or notes counted as MIDI does and in between ([`trace`]);
//! 2. two places on that scale ([`Follow::between`]) are nothing and all of it,
//!    and what is outside them is held there;
//! 3. it is let go up and down only so fast ([`Follow::rise`], [`Follow::fall`]);
//! 4. and that is laid between two values of the lane ([`Follow::gives`]), which
//!    may be either way up, and drawn as the pencil draws: a few points and
//!    bends, to be dragged about afterwards like any others.
//!
//! What comes of it is ordinary automation. Nothing remembers where it is from.

use applause_model::automation::{AutomationLane, AutomationTarget, Message};
use applause_model::curve::{Breakpoint, Interp};
use applause_model::document::{Command, Document};
use applause_model::fit::{fit, Joins, Sight};
use applause_model::ids::TrackId;
use applause_session::{Overheard, Traces, TRACED_SILENCE};
use applause_time::{MusicalTime, TempoMap};

use crate::ops::points;
use crate::selection::LaneRange;

/// What about the sound is followed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Follows {
    #[default]
    Loudness,
    /// How loud what is under 150 Hz is, what is between, and what is over 4 kHz.
    Lows,
    Mids,
    Highs,
    Brightness,
    Pitch,
}

impl Follows {
    pub const ALL: [Follows; 6] = [
        Follows::Loudness,
        Follows::Lows,
        Follows::Mids,
        Follows::Highs,
        Follows::Brightness,
        Follows::Pitch,
    ];

    /// Whether it is counted in decibels. The others are in notes.
    pub fn is_level(self) -> bool {
        !matches!(self, Follows::Brightness | Follows::Pitch)
    }

    /// The ends of the scale it is on.
    pub fn scale(self) -> (f64, f64) {
        match self {
            Follows::Pitch => (24.0, 96.0),
            Follows::Brightness => (24.0, 132.0),
            _ => (-80.0, 0.0),
        }
    }
}

/// How a lane is made of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    pub follows: Follows,
    /// Where on its scale is nothing, and where is all of it.
    pub between: (f64, f64),
    /// What the lane reads at the one and at the other.
    pub gives: (f64, f64),
    /// Seconds it takes to go nearly all the way up, and down.
    pub rise: f64,
    pub fall: f64,
    /// How closely it is drawn: as if with a pencil on a lane where a beat is so
    /// many points of the screen wide.
    pub detail: f64,
}

/// A level that never gets over this, in dB, is silence.
const NOTHING: f64 = -80.0;
/// How much of what is heard is under the lower place by itself, and over the
/// upper one.
const UNDER: f64 = 0.1;
const OVER: f64 = 0.03;
/// The closest together the two are by themselves, in dB and in notes.
const LEVELS_APART: f64 = 6.0;
const NOTES_APART: f64 = 4.0;
/// And the furthest, in dB: more than that is a tail nobody hears.
const LEVELS_WIDE: f64 = 36.0;
/// How tall the lane is that it is drawn on.
const HEIGHT: f64 = 100.0;
/// A switch goes over when it is this far up, and back this far down.
const SWITCH: (f64, f64) = (0.4, 0.6);

/// `hz` as a note, counted as MIDI does.
pub fn note_of(hz: f64) -> f64 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// The frequency of a note.
pub fn hz_of(note: f64) -> f64 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

/// What `follows` reads at each reading, on its [scale](Follows::scale). Where
/// there is no pitch, or nothing to be bright, it stays where it was. `None` if
/// there never is one.
pub fn trace(heard: &Traces, follows: Follows) -> Option<Vec<f64>> {
    let level = |of: &[f32]| {
        let loud = of.iter().any(|l| *l > NOTHING as f32);
        loud.then(|| of.iter().map(|l| f64::from(*l).max(f64::from(TRACED_SILENCE))).collect())
    };
    let note = |of: &[f32]| {
        let mut now = f64::from(*of.iter().find(|hz| **hz > 0.0)?);
        let each = of.iter().map(|hz| {
            if *hz > 0.0 {
                now = f64::from(*hz);
            }
            note_of(now)
        });
        Some(each.collect())
    };
    match follows {
        Follows::Loudness => level(&heard.loud[0]),
        Follows::Lows => level(&heard.loud[1]),
        Follows::Mids => level(&heard.loud[2]),
        Follows::Highs => level(&heard.loud[3]),
        Follows::Brightness => note(&heard.bright),
        Follows::Pitch => note(&heard.pitch),
    }
}

/// Where nothing and where all of it are likely meant to be, so that the whole of
/// the lane is used.
pub fn likely(trace: &[f64], follows: Follows) -> (f64, f64) {
    let mut sorted: Vec<f64> = trace.to_vec();
    sorted.sort_by(f64::total_cmp);
    let at = |part: f64| {
        let i = (sorted.len().saturating_sub(1)) as f64 * part;
        sorted.get(i.round() as usize).copied().unwrap_or(0.0)
    };
    let (low, high) = (at(UNDER), at(1.0 - OVER));
    let (low, high) = match follows.is_level() {
        // A hit now and then is a small part of it, and is what is meant.
        true => {
            let high = high.max(at(1.0) - 6.0);
            (low.clamp(high - LEVELS_WIDE, high - LEVELS_APART), high)
        }
        false => {
            let short = (NOTES_APART - (high - low)).max(0.0) / 2.0;
            (low - short, high + short)
        }
    };
    let tidy = |v: f64| match follows.is_level() {
        true => v.round(),
        false => (v * 10.0).round() / 10.0,
    };
    (tidy(low), tidy(high))
}

/// What a lane is likely meant to do: a fader is drawn down when the sound comes,
/// to make room for it, and anything else goes up from where its control is now,
/// or down if it is up already.
pub fn likely_values(doc: &Document, track: TrackId, lane: &AutomationLane) -> (f64, f64) {
    let (low, high) = lane.range();
    let rest = doc.track(track).map_or(lane.default, |t| t.rest(lane));
    let rest = lane.clamp(rest);
    match lane.target {
        AutomationTarget::TrackGain => (rest, (rest - 12.0).max(low)),
        AutomationTarget::SendLevel { .. } => (low, if rest > low + 1.0 { rest } else { 0.0 }),
        AutomationTarget::TrackPan => (-1.0, 1.0),
        t if t.is_switch() => (0.0, 1.0),
        _ if lane.travel(rest) > 0.6 => (rest, low),
        _ => (rest, high),
    }
}

/// Whether a lane can be drawn from a sound at all: which of its instruments a
/// synthesiser plays is not more or less of anything.
pub fn can_follow(target: AutomationTarget) -> bool {
    !matches!(target.midi(), Some((Message::Program, _)))
}

/// How far up it is at each reading, 0 to 1, as slowly as it is let.
pub fn position(trace: &[f64], hop: f64, follow: &Follow) -> Vec<f64> {
    let (low, high) = follow.between;
    let wide = high - low;
    // Nine tenths of the way in the time that is said.
    let pace = |seconds: f64| match seconds > 0.0 {
        true => 1.0 - (-hop * std::f64::consts::LN_10 / seconds).exp(),
        false => 1.0,
    };
    let (up, down) = (pace(follow.rise), pace(follow.fall));
    let mut now = None;
    let each = trace.iter().map(|v| {
        let to = match wide.abs() < 1e-9 {
            true => f64::from(*v >= low),
            false => ((v - low) / wide).clamp(0.0, 1.0),
        };
        let was = now.unwrap_or(to);
        let is = was + (to - was) * if to > was { up } else { down };
        now = Some(is);
        is
    });
    each.collect()
}

/// The curve `follow` makes of what was heard, as points for `lane`, from the
/// beginning of what was listened to until its end. `None` if there is nothing
/// to follow.
///
/// Four minutes of drums are worked at for a tenth of a second, so a window has
/// this done beside it.
pub fn curve(
    tempo: &TempoMap,
    lane: &AutomationLane,
    heard: &Overheard,
    follow: &Follow,
) -> Option<Vec<Breakpoint>> {
    let read = trace(&heard.traces, follow.follows)?;
    let up = position(&read, heard.traces.hop, follow);
    let (from, until) = (heard.of.from, heard.of.until);
    let frames = heard.traces.hop * f64::from(heard.rate);
    let at = |i: usize| {
        let sample = heard.begins + ((i as f64 + 0.5) * frames) as u64;
        tempo.samples_to_ticks(sample, heard.rate).clamp(from, until)
    };
    if lane.target.is_switch() {
        return Some(switched(&up, at, follow.gives, (from, until)));
    }
    let (low, high) = (lane.travel(follow.gives.0), lane.travel(follow.gives.1));
    let travel = |up: f64| low + (high - low) * up;
    let mut stroke: Vec<(MusicalTime, f64)> = Vec::with_capacity(up.len() + 2);
    stroke.push((from, travel(*up.first()?)));
    stroke.extend(up.iter().enumerate().map(|(i, up)| (at(i), travel(*up))));
    stroke.push((until, travel(*up.last()?)));
    let sight = Sight {
        beat: follow.detail,
        height: HEIGHT,
    };
    Some(fit(&stroke, sight, Joins::Any, |t| lane.value(t), |v| lane.travel(v)))
}

/// On and off, with room between the two so that it does not flutter.
fn switched(
    up: &[f64],
    at: impl Fn(usize) -> MusicalTime,
    gives: (f64, f64),
    (from, until): (MusicalTime, MusicalTime),
) -> Vec<Breakpoint> {
    let value = |on: bool| if on { gives.1 } else { gives.0 };
    let mut on = up.first().is_some_and(|u| *u >= 0.5);
    let mut out = vec![Breakpoint::new(from, value(on), Interp::Hold)];
    for (i, u) in up.iter().enumerate() {
        let now = if on { *u > SWITCH.0 } else { *u >= SWITCH.1 };
        if now != on {
            on = now;
            // Two on one tick, where the tempo is very slow: the later counts.
            if out.last().is_some_and(|p| p.at == at(i)) {
                out.pop();
            }
            out.push(Breakpoint::new(at(i), value(on), Interp::Hold));
        }
    }
    if out.last().is_some_and(|p| p.at < until) {
        out.push(Breakpoint::new(until, value(on), Interp::Hold));
    }
    out
}

/// What writes `points` over the stretch that was listened to. What the lane
/// reads either side of it stays, as it does under a recorded ride.
pub fn write(
    doc: &Document,
    track: TrackId,
    lane: &AutomationLane,
    heard: &Overheard,
    points: Vec<Breakpoint>,
) -> Option<Command> {
    let range = LaneRange::new(track, lane.id, heard.of.from, heard.of.until);
    points::write(doc, range, points)
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::automation::Scale;
    use applause_model::ids::{LaneId, ProcessorId};
    use applause_session::Listen;

    /// Four seconds in which the sound goes on and off every half second, at 120
    /// beats a minute: on in the first half of every beat.
    fn pulses() -> Overheard {
        let level = |i: usize| if (i / 50) % 2 == 0 { -10.0 } else { -60.0 };
        Overheard {
            of: Listen {
                to: None,
                from: MusicalTime::ZERO,
                until: MusicalTime::BEAT * 8,
            },
            revision: 0,
            begins: 0,
            rate: 48_000,
            traces: Traces {
                hop: 0.005,
                loud: std::array::from_fn(|_| (0..800).map(level).collect()),
                bright: vec![0.0; 800],
                pitch: vec![0.0; 800],
            },
        }
    }

    fn follow(gives: (f64, f64)) -> Follow {
        Follow {
            follows: Follows::Loudness,
            between: (-50.0, -20.0),
            gives,
            rise: 0.01,
            fall: 0.05,
            detail: 160.0,
        }
    }

    fn reads(lane: &AutomationLane, points: Vec<Breakpoint>, beat: f64) -> f64 {
        let mut lane = lane.clone();
        for p in points {
            lane.curve.put(p);
        }
        lane.curve.value_at(MusicalTime::from_beats(beat))
    }

    #[test]
    fn a_fader_is_down_where_the_sound_is_and_up_where_it_is_not() {
        let doc = Document::default();
        let lane = AutomationLane::new(LaneId(1), AutomationTarget::TrackGain, 0.0);
        let points = curve(&doc.tempo, &lane, &pulses(), &follow((0.0, -12.0))).unwrap();
        // Sixteen moves, each a couple of points: something to be edited.
        assert!(points.len() < 60, "{}", points.len());
        for beat in 0..8 {
            let down = reads(&lane, points.clone(), f64::from(beat) + 0.3);
            let up = reads(&lane, points.clone(), f64::from(beat) + 0.9);
            assert!((down + 12.0).abs() < 0.7, "{beat}: {down}");
            assert!(up.abs() < 0.7, "{beat}: {up}");
        }
    }

    #[test]
    fn a_knob_goes_along_its_own_travel() {
        let doc = Document::default();
        let target = AutomationTarget::PluginParam {
            processor: ProcessorId(1),
            param: 0,
        };
        let cutoff = Scale {
            min: 20.0,
            max: 20_000.0,
            logarithmic: true,
        };
        let lane = AutomationLane::new(LaneId(1), target, 200.0).scaled(cutoff);
        let mut slow = follow((200.0, 2_000.0));
        slow.between = (-60.0, 40.0);
        let points = curve(&doc.tempo, &lane, &pulses(), &slow).unwrap();
        // Half way up is an octave and two thirds, not 1100.
        let half = reads(&lane, points, 0.4);
        assert!((560.0..720.0).contains(&half), "{half}");
    }

    #[test]
    fn a_switch_goes_over_once_for_each_sound() {
        let doc = Document::default();
        let lane = AutomationLane::new(LaneId(1), AutomationTarget::TrackMute, 0.0);
        let points = curve(&doc.tempo, &lane, &pulses(), &follow((0.0, 1.0))).unwrap();
        assert!(points.iter().all(|p| p.interp == Interp::Hold));
        assert_eq!(points.len(), 17, "sixteen halves of a beat and the end");
        assert_eq!(reads(&lane, points.clone(), 1.3), 1.0);
        assert_eq!(reads(&lane, points, 1.9), 0.0);
    }

    #[test]
    fn it_goes_up_and_down_as_slowly_as_it_is_let() {
        let mut f = follow((0.0, 1.0));
        (f.rise, f.fall) = (0.0, 0.25);
        let up = position(&trace(&pulses().traces, Follows::Loudness).unwrap(), 0.005, &f);
        assert_eq!(up[0], 1.0, "at once");
        assert!((up[99] - 0.1).abs() < 0.02, "a tenth of it is left: {}", up[99]);
        assert_eq!(up[100], 1.0);
    }

    #[test]
    fn where_there_is_no_pitch_it_stays_and_where_there_never_is_there_is_nothing() {
        let mut heard = pulses().traces;
        assert_eq!(trace(&heard, Follows::Pitch), None);
        heard.pitch[10] = 440.0;
        heard.pitch[20] = 880.0;
        let notes = trace(&heard, Follows::Pitch).unwrap();
        assert_eq!((notes[0], notes[15], notes[500]), (69.0, 69.0, 81.0));
        heard.loud = Default::default();
        assert_eq!(trace(&heard, Follows::Loudness), None);
    }

    #[test]
    fn what_is_likely_uses_all_of_the_lane() {
        let (low, high) = likely(&trace(&pulses().traces, Follows::Loudness).unwrap(), Follows::Loudness);
        assert_eq!((low, high), (-46.0, -10.0));
        // A steady tone is not made to tremble.
        let (low, high) = likely(&[-20.1, -20.0, -19.9], Follows::Loudness);
        assert!(high - low >= 6.0);
        // One hit in a long silence counts.
        let mut hit = vec![-120.0; 1000];
        hit[500] = -6.0;
        assert!(likely(&hit, Follows::Loudness).1 >= -12.0);
    }
}
