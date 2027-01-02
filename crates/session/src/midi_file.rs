//! **MIDI files, in and out** — the document's MIDI as a Standard MIDI File,
//! and a file's notes as new tracks.
//!
//! Pure functions between a [`Document`] and an [`SmfSong`]; reading and
//! writing the file, and minting the ids, are the session's.

use applause_midi::smf::{SmfControl, SmfNote, SmfSong, SmfTempo, SmfTrack, SmfWhat};
use applause_model::automation::{AutomationCommand, AutomationLane, Message};
use applause_model::clip::ClipCommand;
use applause_model::curve::{Breakpoint, Interp};
use applause_model::ids::{ClipId, IdAlloc, NoteId, TrackId};
use applause_model::note::{Expr, ExprPoint, Expression, NoteCommand, MARK_MAX, MOST_TUNE};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, Document};
use applause_time::{MusicalTime, PPQN};

/// Ticks per quarter note in the files written: the model's own resolution, so
/// a note goes out and comes back on exactly the tick it left from.
pub const FILE_PPQ: u16 = PPQN as u16;

/// The song as a MIDI file sees it: every MIDI track's notes as they are
/// heard — stacked clips resolved, muted clips left out — and the tempo map. A
/// MIDI file knows no ramp: one goes out as the steps it is played in, and comes
/// back from them (`midi_ramps.rs`).
pub fn song_of(doc: &Document) -> SmfSong {
    let tracks = doc
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Midi)
        .filter_map(|t| {
            let heard = crate::compile::heard(&t.clips, &t.hushed);
            // A file knows nothing of phrases, so their notes go out as long as
            // they are played: up to the next.
            let places = crate::compile::places(&heard);
            let notes: Vec<SmfNote> = (heard.iter().zip(&places))
                .filter(|(_, place)| !place.passed_over)
                .map(|(h, place)| SmfNote {
                    pitch: h.pitch,
                    start_beats: h.start.beats(),
                    len_beats: (place.then.map_or(h.end, |n| heard[n].start) - h.start).beats(),
                    velocity: h.velocity,
                    channel: h.expression.channel,
                    release: h.expression.release,
                    pressed: pressed(h),
                    bent: leant(h, Expr::Pitch, 100.0),
                    slid: leant(h, Expr::Modulation, 127.0),
                })
                .collect();
            let lanes = t.lanes.iter().filter(|l| l.drives());
            (!notes.is_empty()).then(|| SmfTrack {
                name: t.name.clone(),
                notes,
                lyrics: words_of(&heard),
                controls: lanes.filter_map(turned).collect(),
            })
        })
        .collect();
    let tempo = doc
        .tempo
        .steps()
        .iter()
        .map(|s| SmfTempo {
            start_beats: s.start_beat,
            bpm: s.bpm,
            numer: s.numer,
            denom: s.denom,
        })
        .collect();
    SmfSong { tracks, tempo }
}

/// How far apart a line is written that moves, in a file that has only values.
const STEP: f64 = 1.0 / 48.0;

/// A line as the values it goes through, where they change: `at` reads it, and
/// it is steady but for the stretches of `moves`.
fn stepped(moves: &[(f64, f64)], whole: f64, at: impl Fn(f64) -> f64) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for &(from, to) in moves {
        let n = ((to - from) / STEP).ceil().max(1.0) as usize;
        for beat in (0..n).map(|k| from + k as f64 * STEP) {
            let value = (at(beat) * whole).round() / whole;
            if out.last().is_none_or(|(_, last)| *last != value) {
                out.push((beat, value));
            }
        }
    }
    out
}

/// How hard a note's key is pressed, from where it is heard.
fn pressed(h: &crate::compile::Heard) -> Vec<(f64, f32)> {
    if h.expression.get(Expr::Pressure).is_empty() {
        return Vec::new();
    }
    let read = |beat: f64| {
        let at = h.start + MusicalTime::from_beats(beat) - h.from;
        f64::from(h.expression.value(Expr::Pressure, at))
    };
    let all = stepped(&[(0.0, (h.end - h.start).beats())], 127.0, read).into_iter();
    // It is at rest until it is pressed.
    all.skip_while(|(_, v)| *v == 0.0).map(|(at, v)| (at, v as f32)).collect()
}

/// How a note is bent, off its key to begin with, or how its own modulation moves, from
/// where it is heard.
fn leant(h: &crate::compile::Heard, which: Expr, whole: f64) -> Vec<(f64, f32)> {
    let off = if which == Expr::Pitch { f64::from(h.expression.tune) / 100.0 } else { 0.0 };
    let line = h.expression.get(which);
    if line.is_empty() {
        return if off == 0.0 { Vec::new() } else { vec![(0.0, off as f32)] };
    }
    let read = |beat: f64| {
        let at = h.start + MusicalTime::from_beats(beat) - h.from;
        off + f64::from(h.expression.value(which, at))
    };
    let all = stepped(&[(0.0, (h.end - h.start).beats())], whole, read).into_iter();
    all.map(|(at, v)| (at, v as f32)).collect()
}

/// A lane as the messages it sends, if those are what it is.
fn turned(lane: &AutomationLane) -> Option<SmfControl> {
    let (message, channel) = lane.target.midi()?;
    let points = lane.curve.points();
    let mut moves: Vec<(f64, f64)> = Vec::new();
    for (k, p) in points.iter().enumerate() {
        let from = p.at.beats();
        let still = p.interp == Interp::Hold || lane.target.is_stepped();
        let to = points.get(k + 1).filter(|_| !still);
        moves.push((from, to.map_or(from, |n| n.at.beats())));
    }
    let read = |beat: f64| lane.curve.value_at(MusicalTime::from_beats(beat));
    let moves = stepped(&moves, 1.0, read);
    let what = match message {
        Message::Cc { controller } => SmfWhat::Controller(controller),
        Message::PitchBend => SmfWhat::Bend,
        Message::Aftertouch => SmfWhat::Pressure,
        Message::Program => SmfWhat::Program,
    };
    (!moves.is_empty()).then_some(SmfControl {
        what,
        channel,
        moves,
    })
}

/// What is written on the notes, once for each moment a note begins: a chord
/// sings one syllable.
fn words_of(heard: &[crate::compile::Heard]) -> Vec<(f64, String)> {
    let written = heard.iter().filter(|h| !h.expression.mark.is_empty());
    let mut words: Vec<(MusicalTime, &str)> = written
        .filter(|h| h.start == h.from)
        .map(|h| (h.start, h.expression.mark.as_str()))
        .collect();
    words.sort_by_key(|(at, _)| *at);
    words.dedup_by_key(|(at, _)| *at);
    let words = words.into_iter();
    words.map(|(at, w)| (at.beats(), w.to_string())).collect()
}

/// The command that writes what a file says on a note, if it says anything.
fn written(t: &SmfTrack, n: &SmfNote, at: (TrackId, ClipId, NoteId)) -> Option<Command> {
    let text = t.lyric_at(n.start_beats)?;
    let mut fits = (0..=text.len().min(MARK_MAX)).rev();
    let end = fits.find(|&k| text.is_char_boundary(k))?;
    let (track, clip, note) = at;
    let mark = text[..end].to_string();
    Some(
        NoteCommand::SetMark {
            track,
            clip,
            note,
            mark,
        }
        .into(),
    )
}

/// The commands that give a note what the file says of it besides: its channel,
/// how its key was pressed, and how it came up.
fn as_played(n: &SmfNote, (track, clip, note): (TrackId, ClipId, NoteId)) -> Vec<Command> {
    let points = n.pressed.iter().map(|&(at, value)| (MusicalTime::from_beats(at), value));
    // As if it were played at 120, which is as good as any for what is a moment.
    let most = Expr::PITCH_RANGE;
    let line = |said: &[(f64, f32)], near: f32| -> Vec<ExprPoint> {
        let said: Vec<(u64, f32)> =
            (said.iter()).map(|&(at, v)| (MusicalTime::from_beats(at).0.max(0) as u64, v)).collect();
        let few = crate::notes::drawn(&said, 2.0 * PPQN as f32, near).into_iter();
        let mut points: Vec<ExprPoint> =
            few.map(|(at, v)| ExprPoint::new(MusicalTime(at as i64), v.clamp(-most, most))).collect();
        points.dedup_by_key(|p| p.at);
        points
    };
    // One that begins off its key and stays there is tuned, and not bent.
    let tuned = match n.bent[..] {
        [(at, by)] if at <= 0.0 => Some(by),
        _ => None,
    };
    let own = Expression {
        tune: tuned.map_or(0.0, |by| (by * 100.0).round().clamp(-MOST_TUNE, MOST_TUNE)),
        pitch: if tuned.is_some() { Vec::new() } else { line(&n.bent, 0.04) },
        modulation: line(&n.slid, 0.015),
        channel: n.channel,
        release: n.release,
        pressure: crate::notes::pressing(points),
        ..Expression::default()
    };
    own.commands(track, clip, note).collect()
}

/// The commands that put every note in a file into **one clip on an existing
/// track**, starting at `at` — what dropping a MIDI file on a MIDI track
/// means. The file's own tracks are merged: a drum loop in one file is one
/// clip, whatever the file's author split it into. The clip is a whole number
/// of bars long, and the file's tempo map is not adopted (the song already
/// has one).
pub fn commands_onto(
    song: &SmfSong,
    track: TrackId,
    at: MusicalTime,
    ids: &mut IdAlloc,
) -> Vec<Command> {
    let bar = MusicalTime::BEAT * 4;
    let notes = song
        .tracks
        .iter()
        .flat_map(|t| t.notes.iter().map(move |n| (t, n)));
    let end = notes
        .clone()
        .map(|(_, n)| MusicalTime::from_beats(n.start_beats + n.len_beats))
        .max()
        .unwrap_or(MusicalTime::ZERO);
    let bars = ((end.0 + bar.0 - 1) / bar.0).max(1);
    let clip = ids.clip();
    let mut cmds: Vec<Command> = vec![ClipCommand::AddMidi {
        track,
        clip,
        start: at,
        len: bar * bars,
    }
    .into()];
    for (t, n) in notes {
        let note = ids.note();
        cmds.push(
            NoteCommand::Add {
                track,
                clip,
                note,
                pitch: n.pitch,
                start: MusicalTime::from_beats(n.start_beats),
                len: MusicalTime::from_beats(n.len_beats).max(MusicalTime(1)),
                velocity: n.velocity,
            }
            .into(),
        );
        cmds.extend(as_played(n, (track, clip, note)));
        cmds.extend(written(t, n, (track, clip, note)));
    }
    cmds
}

/// The commands that add a file's notes to `doc` as new MIDI tracks, one clip
/// each from the start of the song, a whole number of bars long. A track the
/// file did not name is called `name` and numbered.
///
/// Positions are musical, so the notes land on the same bars at whatever tempo.
/// The file's tempo map is adopted only by a document with no tracks yet,
/// where changing the tempo cannot move anything already there.
pub fn commands_for(song: &SmfSong, doc: &Document, ids: &mut IdAlloc, name: &str) -> Vec<Command> {
    let mut cmds: Vec<Command> = Vec::new();
    if doc.tracks.is_empty() {
        let tempo = crate::midi_ramps::read(&song.tempo);
        if let Some(first) = tempo.first() {
            cmds.push(TempoCommand::Set { bpm: first.bpm }.into());
            let (mut meter, mut ramp) = (None, false);
            for t in &tempo {
                let at = MusicalTime::from_beats(t.start_beat);
                if at > MusicalTime::ZERO {
                    cmds.push(TempoCommand::SetSegment { at, bpm: t.bpm }.into());
                }
                if meter != Some((t.numer, t.denom)) {
                    meter = Some((t.numer, t.denom));
                    cmds.push(
                        TempoCommand::SetTimeSignature {
                            at,
                            numer: t.numer,
                            denom: t.denom,
                        }
                        .into(),
                    );
                }
                if t.ramp || ramp {
                    ramp = t.ramp;
                    cmds.push(TempoCommand::SetRamp { at, on: ramp }.into());
                }
            }
        }
    }

    let bar = MusicalTime::BEAT * 4;
    for (i, t) in song.tracks.iter().enumerate() {
        let track = ids.track();
        let clip = ids.clip();
        let named = match t.name.trim() {
            "" if song.tracks.len() == 1 => name.to_string(),
            "" => format!("{name} {}", i + 1),
            given => given.to_string(),
        };
        cmds.push(
            TrackCommand::Add {
                id: track,
                kind: TrackKind::Midi,
                name: named,
            }
            .into(),
        );
        let end = t
            .notes
            .iter()
            .map(|n| MusicalTime::from_beats(n.start_beats + n.len_beats))
            .max()
            .unwrap_or(MusicalTime::ZERO);
        let bars = ((end.0 + bar.0 - 1) / bar.0).max(1);
        cmds.push(
            ClipCommand::AddMidi {
                track,
                clip,
                start: MusicalTime::ZERO,
                len: bar * bars,
            }
            .into(),
        );
        for n in &t.notes {
            let note = ids.note();
            cmds.push(
                NoteCommand::Add {
                    track,
                    clip,
                    note,
                    pitch: n.pitch,
                    start: MusicalTime::from_beats(n.start_beats),
                    len: MusicalTime::from_beats(n.len_beats).max(MusicalTime(1)),
                    velocity: n.velocity,
                }
                .into(),
            );
            cmds.extend(as_played(n, (track, clip, note)));
            cmds.extend(written(t, n, (track, clip, note)));
        }
        for control in &t.controls {
            cmds.extend(moved(control, track, bar * bars, ids));
        }
    }
    cmds
}

/// A pedal or a wheel, as a lane of `track`. Each value is held until the next,
/// as in a recording, and before the first it is where that puts it.
fn moved(c: &SmfControl, track: TrackId, end: MusicalTime, ids: &mut IdAlloc) -> Vec<Command> {
    let Some(&(_, first)) = c.moves.first() else {
        return Vec::new();
    };
    let lane = ids.lane();
    let message = match c.what {
        SmfWhat::Controller(controller) => Message::Cc { controller },
        SmfWhat::Bend => Message::PitchBend,
        SmfWhat::Pressure => Message::Aftertouch,
        SmfWhat::Program => Message::Program,
    };
    let point = |&(at, value): &(f64, f64)| {
        Breakpoint::new(MusicalTime::from_beats(at), value, Interp::Hold)
    };
    let points: Vec<Breakpoint> = c.moves.iter().map(point).collect();
    let end = points.last().map_or(end, |p| end.max(p.at));
    vec![
        AutomationCommand::AddLane {
            track,
            lane,
            target: message.on(c.channel),
            default: first,
            scale: None,
        }
        .into(),
        AutomationCommand::WritePass {
            track,
            lane,
            start: MusicalTime::ZERO,
            end,
            points,
            rest: None,
        }
        .into(),
    ]
}
