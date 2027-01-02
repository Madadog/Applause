//! **From the looper to the timeline and back.**
//!
//! Everything written here is ordinary: clips with notes in them, clips on a
//! recording. Once a loop is on the timeline it has nothing more to do with the
//! looper, and the other way about.
//!
//! # A loop as clips
//!
//! A loop of notes is one clip, as long as it was going. A loop of audio is a
//! clip for every lap, so that any one of them can be moved, cut or taken out.
//! Where the lap is simply a recording, the clips are of that recording. Where
//! it is more than that — several layers, half speed, another tempo — a lap is
//! mixed down once and all the clips share it: two clips at the same place on
//! one track are not added together, the one on top is heard.
//!
//! # A performance on a track that had clips
//!
//! What was quiet under the loops is cut out of them ([`cut_out`]). Where they
//! were heard along with a loop, they are written into the clip that covers
//! them, for the same reason: only the one on top is heard. That is while a
//! loop was recorded the first time round, and under one that was fading out.
//!
//! Putting a loop down by hand is not that. It is a clip laid on the others,
//! which are there still, under it.
//!
//! [`cut_out`]: super::cut_out
//!
//! # A clip as a loop
//!
//! What a track's clips sound like between two places, before its effects: the
//! loop goes through those itself.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use applause_engine::looper::{tempo_of, LoopEvent, What};
use applause_engine::{Cells, Engine, NodeId, ProgramUpdate, Source, Tap};
use applause_model::clip::{recount, AudioSource, ClipCommand};
use applause_model::ids::{ClipId, LoopId, TrackId};
use applause_model::looper::{Layer, Loop, LoopCommand, Material, SLOTS};
use applause_model::note::{Note, NoteCommand};
use applause_model::routing::Route;
use applause_model::track::{Track, TrackKind};
use applause_model::{Command, Event};
use applause_time::MusicalTime;

use crate::compile::{compile, heard, Compile, Phrases};
use crate::loops::{mix_down, plain};
use crate::performance::{performed, Performance, Stretch};
use crate::preview::Phrase;

use super::cut_out::Span;
use super::{Parks, Session};

/// Laps mixed down that are kept to be used again.
const MIXES: usize = 64;
/// Where material has been cut out of something longer, how much of what came
/// after it is laid under its beginning, in seconds.
const SEAM: f64 = 0.005;
/// A jump between its end and its beginning that is not heard.
const SMOOTH: f32 = 0.01;

/// The most minutes of a track that are worked out to go round. Nobody waits for
/// an hour of it, and nobody hears it come round.
const LONGEST: u64 = 10;

/// A lap that was mixed down: the loop, which of its layers, the tempo, and the
/// recording it became.
pub(super) struct Mix {
    item: Loop,
    levels: Vec<(usize, f32)>,
    bpm: f64,
    take: u64,
    frames: u64,
}

/// Part of a loop's time on the timeline, with the same layers all through it.
struct Piece {
    from: MusicalTime,
    until: MusicalTime,
    levels: Vec<(usize, f32)>,
    /// The track's own clips were heard along with it.
    along: bool,
}

/// A loop to be written on the timeline.
struct Writing<'a> {
    item: &'a Loop,
    onto: TrackId,
    /// Where some lap begins, in beats: before the song, it may be, and between
    /// two ticks, if the loop was going before the song was.
    top: f64,
    pieces: Vec<Piece>,
    /// It dies away over so long after the last piece.
    fade: MusicalTime,
}

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

impl Session {
    // --- to the timeline ----------------------------------------------------

    /// Write `laps` of a loop at `at`, or of one layer of it.
    pub(super) fn put_loop(
        &mut self,
        (track, slot): (TrackId, usize),
        layer: Option<usize>,
        onto: Option<TrackId>,
        at: MusicalTime,
        laps: u32,
    ) -> Result<Vec<Event>, String> {
        let onto = onto.unwrap_or(track);
        let item = self.loop_track(track)?.loop_in(slot);
        let mut item = item.ok_or("there is no loop in that slot")?.clone();
        let t = self.loop_track(onto)?;
        if item.is_audio() != (t.kind == TrackKind::Audio) {
            return Err(match item.is_audio() {
                true => format!("{} plays notes, and that loop is audio", t.name),
                false => format!("{} plays audio, and that loop is notes", t.name),
            });
        }
        let levels = match layer {
            None => item.heard(),
            Some(i) => {
                let one = item.kept().get(i).ok_or("there is no such layer")?;
                let (len, gain) = (one.len, 10f32.powf(one.gain_db / 20.0));
                item.len = len;
                vec![(i, gain)]
            }
        };
        let until = at + item.len * i64::from(laps.max(1));
        let writing = Writing {
            item: &item,
            onto,
            top: at.beats(),
            pieces: vec![Piece {
                from: at,
                until,
                levels,
                along: false,
            }],
            fade: MusicalTime::ZERO,
        };
        self.ids.observe(self.history.document());
        let mut cmds = Vec::new();
        self.write_loop(&writing, &mut cmds)?;
        let events = self.history.edit_all(cmds);
        let doc = self.history.document();
        let (name, bar) = (item.label(), doc.tempo.bar_beat_at(at).bar);
        let onto = doc.track(onto).map_or("", |t| &t.name);
        let said = format!("{name} is on {onto}, from bar {bar}");
        self.looping.news = Some(said);
        Ok(self.after(events))
    }

    /// Write one lap of everything that is playing at `at`: of the longest, and
    /// as many of the others as fit in it.
    pub(super) fn put_playing(&mut self, at: MusicalTime) -> Result<Vec<Event>, String> {
        let doc = self.history.document();
        let playing: Vec<(TrackId, Loop)> = doc
            .tracks
            .iter()
            .filter(|t| !self.loop_now(t.id).muted)
            .filter_map(|t| Some((t.id, t.loop_by(self.loop_now(t.id).id?)?.clone())))
            .collect();
        let Some(whole) = playing.iter().map(|(_, l)| l.len).max() else {
            return Err("no loop is playing".into());
        };
        self.ids.observe(self.history.document());
        let mut cmds = Vec::new();
        for (track, item) in &playing {
            let pieces = vec![Piece {
                from: at,
                until: at + whole,
                levels: item.heard(),
                along: false,
            }];
            let writing = Writing {
                item,
                onto: *track,
                top: at.beats(),
                pieces,
                fade: MusicalTime::ZERO,
            };
            self.write_loop(&writing, &mut cmds)?;
        }
        let events = self.history.edit_all(cmds);
        self.looping.news = Some(format!(
            "{} put on the timeline",
            plural(playing.len(), "loop")
        ));
        Ok(self.after(events))
    }

    /// Whether the looper has been played with the song rolling, since it was
    /// last captured.
    pub fn performance_waiting(&self) -> bool {
        // The first may be only where the last capture ended.
        let nothing = |ev: &LoopEvent| matches!(ev.what, What::Song(true));
        !self.looping.log.iter().all(nothing)
    }

    /// Write everything the looper did while the song was rolling as clips
    /// where it did it, in one undo step.
    pub(super) fn capture_loops(&mut self) -> Result<Vec<Event>, String> {
        let mut events = self.tend_loops();
        self.follow_playhead();
        let rolling = self.transient.playing;
        let now = rolling.then(|| self.samples(self.transient.playhead) as i64);
        let what = performed(&self.looping.before, &self.looping.log, now);
        if what.stretches.is_empty() {
            return Err("nothing has been played on the looper with the song rolling".into());
        }
        self.ids.observe(self.history.document());
        let (mut cmds, mut tracks, mut gone) = (Vec::new(), HashSet::new(), 0);
        let mut lost = HashSet::new();
        for s in &what.stretches {
            let doc = self.history.document();
            let Some((track, item)) = doc.find_loop(s.id).map(|(t, l)| (t.id, l.clone())) else {
                gone += 1;
                lost.insert(s.id);
                continue;
            };
            let writing = self.written(s, &what, track, &item);
            // One whose audio is not here has nothing to write.
            match self.write_loop(&writing, &mut cmds) {
                Ok(()) => drop(tracks.insert(s.track)),
                Err(_) => {
                    gone += 1;
                    lost.insert(s.id);
                }
            }
        }
        if cmds.is_empty() {
            return Err("the loops that were played are not in the song any more".into());
        }
        let clips = |c: &&Command| {
            matches!(
                c,
                Command::Clip(ClipCommand::AddAudio { .. } | ClipCommand::AddMidi { .. })
            )
        };
        let clips = cmds.iter().filter(clips).count();
        let mut news = format!(
            "Captured: {} on {}",
            plural(clips, "clip"),
            plural(tracks.len(), "track")
        );
        // Before the new clips, so that those are on top.
        let (mut first, cut) = self.make_room(&what, &lost, &cmds);
        first.append(&mut cmds);
        let cmds = first;
        if cut > 0 {
            news += &format!(
                ", and {} cut where a loop was played instead",
                plural(cut, "clip")
            );
        }
        if gone > 0 {
            news += &format!("; {} had been deleted", plural(gone, "loop"));
        }
        let made = self.history.edit_all(cmds);
        events.extend(self.after(made));
        self.looping.news = Some(news);
        let on = now.and_then(|now| self.going_on(now));
        self.looping.captured(on, rolling);
        // It is in the song now, and would be heard twice.
        if !rolling && self.loops_running() {
            self.stop_loops();
        }
        Ok(events)
    }

    /// Where the looper is when the song is at `now`, as an event: what is
    /// played after a capture is counted from there.
    fn going_on(&self, now: i64) -> Option<LoopEvent> {
        let (tempo, rate) = (&self.history.document().tempo, self.cfg.sample_rate as u32);
        let beat = |sample: i64| tempo.samples_to_beats(sample.max(0) as u64, rate);
        let last = self.looping.log.iter().rev();
        let (last, song) = last.filter_map(|ev| Some((ev, ev.song?))).next()?;
        Some(LoopEvent {
            song: Some(now),
            at: last.at + now - song,
            beat: last.beat + beat(now) - beat(song),
            what: What::Song(true),
            ..*last
        })
    }

    /// Cut the tracks' own clips where loops went round in place of them, all
    /// but the loops in `lost`, which nothing is written for. `written` is what
    /// is about to be put there. Returns how many clips that was.
    fn make_room(
        &mut self,
        what: &Performance,
        lost: &HashSet<LoopId>,
        written: &[Command],
    ) -> (Vec<Command>, usize) {
        let mut heard: HashMap<TrackId, Vec<Span>> = HashMap::new();
        for c in written {
            if let Command::Clip(
                ClipCommand::AddAudio {
                    track, start, len, ..
                }
                | ClipCommand::AddMidi {
                    track, start, len, ..
                },
            ) = c
            {
                let spans = heard.entry(*track).or_default();
                spans.push((*start, *start + *len));
            }
        }
        let mut quiet: BTreeMap<TrackId, Vec<Span>> = BTreeMap::new();
        for q in what.quiet.iter().filter(|q| !lost.contains(&q.id)) {
            let spans = quiet.entry(q.track).or_default();
            spans.push((self.tick_of(q.from), self.tick_of(q.until)));
        }
        let (mut cmds, mut cut) = (Vec::new(), 0);
        for (track, quiet) in quiet {
            let heard = heard.get(&track).map_or(&[][..], Vec::as_slice);
            cut += self.cut_out(track, &quiet, heard, &mut cmds);
        }
        (cmds, cut)
    }

    fn tick_of(&self, sample: i64) -> MusicalTime {
        let rate = self.cfg.sample_rate as u32;
        let tempo = &self.history.document().tempo;
        tempo.samples_to_ticks(sample.max(0) as u64, rate)
    }

    /// A stretch of a performance, with its layers where they were played.
    fn written<'a>(
        &self,
        s: &Stretch,
        what: &Performance,
        onto: TrackId,
        item: &'a Loop,
    ) -> Writing<'a> {
        let rate = self.cfg.sample_rate as u32;
        let tempo = &self.history.document().tempo;
        let tick = |sample: i64| self.tick_of(sample);
        let mark = tempo.samples_to_beats(s.mark.0.max(0) as u64, rate);
        let kept = item.kept().len();
        // When each layer that was recorded meanwhile came, and was whole.
        let mut came: Vec<(usize, MusicalTime, MusicalTime)> = Vec::new();
        for (id, i, take) in self.looping.park.recordings() {
            let of = |d: &&crate::performance::Dub| d.take == take;
            let Some(d) = what.dubs.iter().find(of) else {
                continue;
            };
            if id == s.id && i > 0 && i < kept {
                let end = d.until.map(|u| tick(u - s.clock));
                came.push((
                    i,
                    tick(d.from - s.clock),
                    end.unwrap_or(MusicalTime(i64::MAX)),
                ));
            }
        }
        came.sort_by_key(|c| c.0);
        let (from, until) = (tick(s.from), tick(s.until));
        let mut cuts: Vec<MusicalTime> = came.iter().map(|c| c.1).collect();
        let fades = came.iter().filter(|c| item.layers[c.0].left < 1.0);
        cuts.extend(fades.map(|c| c.2));
        // Where it took the place of the track's own clips.
        let of = what.quiet.iter().filter(|q| q.track == s.track);
        let quiet: Vec<Span> = of.map(|q| (tick(q.from), tick(q.until))).collect();
        cuts.extend(quiet.iter().map(|q| q.0));
        cuts.retain(|c| *c > from && *c < until);
        cuts.extend([from, until]);
        cuts.sort_unstable();
        cuts.dedup();
        let pieces = cuts.windows(2).map(|w| {
            let later = came.iter().find(|c| c.1 > w[0]).map_or(kept, |c| c.0);
            let whole = came.iter().find(|c| c.2 > w[0]).map_or(kept, |c| c.0);
            Piece {
                from: w[0],
                until: w[1],
                levels: levels(item, later, whole),
                along: onto == s.track && !quiet.iter().any(|q| q.0 < w[1] && q.1 > w[0]),
            }
        });
        Writing {
            item,
            onto,
            top: mark - s.mark.1,
            pieces: pieces.collect(),
            fade: MusicalTime::from_beats(s.fade),
        }
    }

    fn write_loop(&mut self, w: &Writing<'_>, cmds: &mut Vec<Command>) -> Result<(), String> {
        match w.item.is_audio() {
            true => self.write_audio(w, cmds),
            false => {
                self.write_notes(w, cmds);
                Ok(())
            }
        }
    }

    fn write_notes(&mut self, w: &Writing<'_>, cmds: &mut Vec<Command>) {
        let (Some(first), Some(last)) = (w.pieces.first(), w.pieces.last()) else {
            return;
        };
        let (from, until) = (first.from, last.until);
        let (track, clip) = (w.onto, self.ids.clip());
        let len = until - from;
        let start = from;
        cmds.push(
            ClipCommand::AddMidi {
                track,
                clip,
                start,
                len,
            }
            .into(),
        );
        let name = Some(w.item.label());
        cmds.push(ClipCommand::SetName { track, clip, name }.into());
        // A note played a hair early and put on the line belongs to it.
        let early = self.prefs.looper.quantize.unwrap_or_default().0 / 2;
        let gain = 10f32.powf(w.item.gain_db / 20.0);
        let mut phrases = Phrases::default();
        for (n, piece) in w.pieces.iter().enumerate() {
            let before = w.pieces[..n].last();
            for &(i, level) in &piece.levels {
                let new = before.is_some_and(|b| b.levels.iter().all(|l| l.0 != i));
                let since = piece.from - MusicalTime(if new { early } else { 0 });
                for (lap, mut note) in laps_of(
                    w.item,
                    i,
                    MusicalTime::from_beats(w.top),
                    since,
                    piece.until,
                ) {
                    note.start = note.start.max(from);
                    note.len = note.len.min(until - note.start).max(MusicalTime(1));
                    let phrase = note.expression.phrase;
                    note.expression.phrase = phrases.own((i, lap), phrase, &mut self.ids);
                    let id = self.ids.note();
                    cmds.push(
                        NoteCommand::Add {
                            track,
                            clip,
                            note: id,
                            pitch: note.pitch,
                            start: note.start - from,
                            len: note.len,
                            velocity: (note.velocity * level * gain).clamp(0.0, 1.0),
                        }
                        .into(),
                    );
                    cmds.extend(note.expression.commands(track, clip, id));
                }
            }
            if piece.along {
                self.notes_along((track, clip), from, (piece.from, piece.until), cmds);
            }
        }
    }

    /// Put into a new clip that begins at `top` what `track`'s own clips play
    /// in `span`, as they played it along with a loop that was recorded there.
    ///
    /// A note that was held when the recording began is struck again at the
    /// beginning of it, a note being in one clip or in another.
    fn notes_along(
        &mut self,
        (track, clip): (TrackId, ClipId),
        top: MusicalTime,
        (from, until): Span,
        cmds: &mut Vec<Command>,
    ) {
        let Some(t) = self.history.document().track(track) else {
            return;
        };
        let mut phrases = Phrases::default();
        for h in heard(&t.clips, &t.hushed) {
            let (start, end) = (h.start.max(from), h.end.min(until));
            if h.start >= until || h.end <= from || end <= start {
                continue;
            }
            let note = self.ids.note();
            cmds.push(
                NoteCommand::Add {
                    track,
                    clip,
                    note,
                    pitch: h.pitch,
                    start: start - top,
                    len: end - start,
                    velocity: h.velocity,
                }
                .into(),
            );
            let mut expression = h.expression.shifted(start - h.from);
            expression.phrase = phrases.own(h.window, expression.phrase, &mut self.ids);
            cmds.extend(expression.commands(track, clip, note));
        }
    }

    /// What `track`'s own audio clips sound like from `from` for `frames`, if
    /// there is anything of them there.
    fn audio_along(&mut self, track: TrackId, from: u64, frames: usize) -> Option<Vec<Vec<f32>>> {
        let t = self.history.document().track(track)?.clone();
        let until = from + frames as u64;
        let there = t.audio_clips.iter().any(|c| {
            let (a, b) = (self.samples(c.start), self.samples(c.start + c.len));
            !c.muted && a < until && b > from
        });
        let sides = there.then(|| self.sound_of(t, from, frames as u64))?.ok()?;
        let silent = |side: &Vec<f32>| side.iter().all(|s| *s == 0.0);
        (!sides.iter().all(silent)).then_some(sides)
    }

    /// A clip of a lap where the track's own clips were heard as well: of the
    /// two together. `None` where there was nothing but the lap.
    fn with_own(
        &mut self,
        track: TrackId,
        (source, offset, db): (&AudioSource, u64, f32),
        (a, b): Span,
    ) -> Option<AudioSource> {
        let from = self.samples(a);
        let frames = self.samples(b).saturating_sub(from) as usize;
        let own = self.audio_along(track, from, frames)?;
        let lap = self.sources.get(source)?;
        let gain = 10f32.powf(db / 20.0);
        let side = |c: usize| -> Vec<f32> {
            let own = &own[c.min(own.len() - 1)];
            let at = |f: usize| match lap.frame(offset as usize + f) {
                (l, _) if c == 0 => l,
                (_, r) => r,
            };
            (0..frames).map(|f| at(f) * gain + own[f]).collect()
        };
        let sides = (0..lap.channels().max(own.len()).min(2)).map(side);
        let both = Source::new(sides.collect());
        let take = self.mint_take();
        self.sources.add_take(take, both);
        Some(AudioSource::Take(take))
    }

    fn write_audio(&mut self, w: &Writing<'_>, cmds: &mut Vec<Command>) -> Result<(), String> {
        let (len, label) = (w.item.len, w.item.label());
        let (first, long) = (MusicalTime::from_beats(w.top), len.beats());
        let mut ends = None;
        for piece in w.pieces.iter().filter(|p| !p.levels.is_empty()) {
            let mut n = (piece.from - first).0.div_euclid(len.0);
            while first + len * n < piece.until {
                let tick = first + len * n;
                let top = self.sample_of(w.top + n as f64 * long);
                let (a, b) = (tick.max(piece.from), (tick + len).min(piece.until));
                let bpm = self.bpm_over(tick, len);
                let (source, offset, db) = self.lap(w.item, &piece.levels, bpm)?;
                let into = (self.sample_of(a.beats()) - top).max(0) as u64;
                let lap = (&source, offset + into, db);
                let both = match piece.along {
                    true => self.with_own(w.onto, lap, (a, b)),
                    false => None,
                };
                let (source, offset, db) = match both {
                    Some(both) => (both, 0, 0.0),
                    None => (source, offset + into, db),
                };
                self.add_clip(w.onto, source, (a, b - a), offset, (db, &label), cmds);
                ends = Some((tick, top, &piece.levels));
                n += 1;
            }
        }
        let Some((tick, top, levels)) = ends.filter(|_| w.fade > MusicalTime::ZERO) else {
            return Ok(());
        };
        // It dies away as it did: a recording of that, laps and all.
        let at = w.pieces.last().map_or(tick, |p| p.until);
        let bpm = self.bpm_over(tick, len);
        let Some(mix) = self.mixed(w.item, levels, bpm) else {
            return Ok(());
        };
        let Some(lap) = self.sources.get(&AudioSource::Take(mix.0)) else {
            return Ok(());
        };
        let (from, to) = (
            self.sample_of(at.beats()),
            self.sample_of((at + w.fade).beats()),
        );
        let into = (from - top).max(0) as u64;
        let frames = (to - from).max(1) as usize;
        // The track's own clips were back as soon as it began to.
        let own = self.audio_along(w.onto, from.max(0) as u64, frames);
        let side = |c: usize| -> Vec<f32> {
            let had = lap.channel(c.min(lap.channels() - 1));
            let at = |f: usize| had[((into + f as u64) % mix.1) as usize];
            let left = |f: usize| 1.0 - f as f32 / frames as f32;
            let own = own.as_ref().map(|own| &own[c.min(own.len() - 1)]);
            let own = |f: usize| own.map_or(0.0, |own| own[f]);
            (0..frames).map(|f| at(f) * left(f) + own(f)).collect()
        };
        let sides = lap.channels().max(own.as_ref().map_or(1, Vec::len));
        let faded = (0..sides).map(side).collect();
        let take = self.mint_take();
        self.sources.add_take(take, Source::new(faded));
        let source = AudioSource::Take(take);
        self.add_clip(w.onto, source, (at, w.fade), 0, (0.0, &label), cmds);
        Ok(())
    }

    fn add_clip(
        &mut self,
        track: TrackId,
        source: AudioSource,
        (start, len): (MusicalTime, MusicalTime),
        offset_samples: u64,
        (gain_db, label): (f32, &str),
        cmds: &mut Vec<Command>,
    ) {
        let clip = self.ids.clip();
        cmds.push(
            ClipCommand::AddAudio {
                track,
                clip,
                source,
                start,
                len,
                offset_samples: self.counted(offset_samples),
            }
            .into(),
        );
        let name = Some(label.to_owned());
        cmds.push(ClipCommand::SetName { track, clip, name }.into());
        if gain_db.abs() > 1e-4 {
            let (fade_in, fade_out) = (MusicalTime::ZERO, MusicalTime::ZERO);
            cmds.push(
                ClipCommand::SetAudioMix {
                    track,
                    clip,
                    gain_db,
                    fade_in,
                    fade_out,
                }
                .into(),
            );
        }
    }

    /// `item` with where its layers begin in their recordings counted at the
    /// rate it is played at.
    fn as_played(&self, item: &Loop) -> Loop {
        let (doc, rate) = (self.history.document(), self.cfg.sample_rate as u32);
        let mut item = item.clone();
        for layer in &mut item.layers {
            if let Material::Audio { offset_samples, .. } = &mut layer.material {
                *offset_samples = doc.offset_at(rate, *offset_samples as i64) as u64;
            }
        }
        item
    }

    /// The other way: a place in a recording as the document counts it.
    fn counted(&self, offset: u64) -> i64 {
        let rate = self.cfg.sample_rate as u32;
        recount(offset as i64, rate, self.history.document().rate(rate))
    }

    /// What a clip of one lap is a clip of, from where, and how loud.
    fn lap(
        &mut self,
        item: &Loop,
        levels: &[(usize, f32)],
        bpm: f64,
    ) -> Result<(AudioSource, u64, f32), String> {
        let rate = self.cfg.sample_rate;
        if let Some((source, offset, db)) = plain(&self.as_played(item), levels, bpm) {
            let there = self.sources.get(&source).map_or(0, |s| s.frames() as u64);
            // Some laps are a sample longer than others.
            let longest = (item.len.beats() * 60.0 / bpm * f64::from(rate) - 1e-3).ceil();
            if offset + longest as u64 <= there {
                return Ok((source, offset, db));
            }
        }
        let (take, _) = self
            .mixed(item, levels, bpm)
            .ok_or("that loop's audio is missing")?;
        Ok((AudioSource::Take(take), 0, 0.0))
    }

    /// The recording of one lap of `item`, and how long the lap is in it. There
    /// is a little more of it, which is its beginning again.
    fn mixed(&mut self, item: &Loop, levels: &[(usize, f32)], bpm: f64) -> Option<(u64, u64)> {
        let mut bare = item.clone();
        (bare.slot, bare.name) = (0, None);
        let same = |m: &&Mix| m.item == bare && m.levels == levels && m.bpm == bpm;
        if let Some(m) = self.looping.mixes.iter().find(same) {
            return Some((m.take, m.frames));
        }
        let rate = self.cfg.sample_rate as u32;
        let mut audio = mix_down(&self.as_played(item), levels, &self.sources, bpm, rate)?;
        let frames = audio[0].len();
        for side in &mut audio {
            side.extend_from_within(..frames.min(8));
        }
        let take = self.mint_take();
        self.sources.add_take(take, Source::new(audio));
        if self.looping.mixes.len() >= MIXES {
            self.looping.mixes.remove(0);
        }
        let frames = frames as u64;
        self.looping.mixes.push(Mix {
            item: bare,
            levels: levels.to_vec(),
            bpm,
            take,
            frames,
        });
        Some((take, frames))
    }

    /// How fast the song is for the lap from `top`: the tempo, or where that
    /// changes on the way, what it comes to.
    fn bpm_over(&self, top: MusicalTime, len: MusicalTime) -> f64 {
        let tempo = &self.history.document().tempo;
        let (a, b) = (top.max(MusicalTime::ZERO), top + len);
        match b > a && !tempo.changes_in(&(a..b)).is_empty() {
            true => {
                let samples = (self.sample_of(b.beats()) - self.sample_of(a.beats())).max(1);
                (b - a).beats() * 60.0 * f64::from(self.cfg.sample_rate) / samples as f64
            }
            false => tempo.bpm_at_tick(a),
        }
    }

    /// The sample a beat is on, which may be before the song.
    fn sample_of(&self, beat: f64) -> i64 {
        let (tempo, rate) = (&self.history.document().tempo, self.cfg.sample_rate);
        match beat >= 0.0 {
            true => tempo.beats_to_samples(beat, rate as u32) as i64,
            false => (beat * 60.0 / tempo.bpm_at(0.0) * f64::from(rate)).round() as i64,
        }
    }

    // --- to the looper ------------------------------------------------------

    /// Make a loop of these clips, or a scene of loops if they are on several
    /// tracks. They stay where they are.
    pub(super) fn clips_to_loops(
        &mut self,
        clips: &[(TrackId, ClipId)],
        to: Option<(TrackId, usize)>,
    ) -> Result<Vec<Event>, String> {
        let doc = self.history.document();
        let picked: HashSet<ClipId> = clips.iter().map(|c| c.1).collect();
        let mut spans: Vec<(TrackId, MusicalTime, MusicalTime)> = Vec::new();
        for t in &doc.tracks {
            let midi = t.clips.iter().map(|c| (c.id, c.start, c.len));
            let audio = t.audio_clips.iter().map(|c| (c.id, c.start, c.len));
            let of = midi.chain(audio).filter(|c| picked.contains(&c.0));
            let ends = of.map(|c| (c.1, c.1 + c.2));
            if let Some((a, b)) = ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) {
                // Whole beats, and a tail of a hair over one is not a beat.
                let long = b - a - MusicalTime::note(64);
                let long = long.ceil_to(MusicalTime::BEAT).max(MusicalTime::BEAT);
                spans.push((t.id, a, a + long));
            }
        }
        self.spans_to_loops(&spans, Some(&picked), to)
    }

    /// Make loops of everything on `tracks` from `from` to `until`.
    pub(super) fn range_to_loops(
        &mut self,
        tracks: &[TrackId],
        from: MusicalTime,
        until: MusicalTime,
    ) -> Result<Vec<Event>, String> {
        if until <= from {
            return Err("there is nothing between the two".into());
        }
        let doc = self.history.document();
        let there = |t: &&Track| {
            let midi = t.clips.iter().map(|c| (c.start, c.len, c.muted));
            let audio = t.audio_clips.iter().map(|c| (c.start, c.len, c.muted));
            let mut all = midi.chain(audio);
            all.any(|(start, len, muted)| !muted && start < until && start + len > from)
        };
        let of = doc.tracks.iter().filter(|t| tracks.contains(&t.id));
        let spans: Vec<_> = of.filter(there).map(|t| (t.id, from, until)).collect();
        self.spans_to_loops(&spans, None, None)
    }

    fn spans_to_loops(
        &mut self,
        spans: &[(TrackId, MusicalTime, MusicalTime)],
        only: Option<&HashSet<ClipId>>,
        to: Option<(TrackId, usize)>,
    ) -> Result<Vec<Event>, String> {
        if spans.is_empty() {
            return Err("there are no clips there to make a loop of".into());
        }
        // One scene for all of them, so that they can be started together.
        let free = |slot: &usize| {
            let there = |s: &(TrackId, MusicalTime, MusicalTime)| {
                let t = self.history.document().track(s.0);
                t.is_some_and(|t| t.loop_in(*slot).is_some())
            };
            !spans.iter().any(there)
        };
        let scene = match to {
            Some((_, slot)) => slot,
            None => (0..SLOTS).find(free).ok_or("the looper is full")?,
        };
        let mut cmds = Vec::new();
        self.ids.observe(self.history.document());
        for &(track, from, until) in spans {
            // Several stay each on its own track: they cannot all go in one slot.
            let one = to.filter(|_| spans.len() == 1);
            let (onto, slot) = one.unwrap_or((track, scene));
            let layer = self.layer_of(track, only, from, until)?;
            let name = self.history.document().track(track).map(|t| {
                let midi = t.clips.iter().map(|c| (c.id, &c.name));
                let audio = t.audio_clips.iter().map(|c| (c.id, &c.name));
                let mut named = midi
                    .chain(audio)
                    .filter(|c| only.is_some_and(|o| o.contains(&c.0)) && c.1.is_some());
                named.next().and_then(|c| c.1.clone())
            });
            self.fill_slot(onto, slot, layer, name.flatten(), &mut cmds)?;
        }
        self.looping.news = Some(match spans {
            [_] => "Sent to the looper".into(),
            _ => format!("{} sent to scene {} of the looper", spans.len(), scene + 1),
        });
        let events = self.history.edit_all(cmds);
        Ok(self.after(events))
    }

    /// Put a new loop in a slot, in place of one that is there.
    fn fill_slot(
        &mut self,
        track: TrackId,
        slot: usize,
        layer: Layer,
        name: Option<String>,
        cmds: &mut Vec<Command>,
    ) -> Result<(), String> {
        let t = self.loop_track(track)?;
        if layer.is_audio() != (t.kind == TrackKind::Audio) {
            return Err(match layer.is_audio() {
                true => format!("{} plays notes, and that is audio", t.name),
                false => format!("{} plays audio, and those are notes", t.name),
            });
        }
        if self
            .looping
            .making
            .iter()
            .any(|m| (m.track, m.slot) == (track, slot))
        {
            return Err("that slot is being recorded on".into());
        }
        if let Some(was) = t.loop_in(slot) {
            let id = was.id;
            cmds.push(LoopCommand::Remove { track, id }.into());
        }
        let mut item = Box::new(Loop::new(self.ids.looped(), slot, layer));
        item.name = name;
        cmds.push(LoopCommand::Put { track, item }.into());
        Ok(())
    }

    /// What `track`'s clips are from `from` to `until`, as a layer.
    fn layer_of(
        &mut self,
        track: TrackId,
        only: Option<&HashSet<ClipId>>,
        from: MusicalTime,
        until: MusicalTime,
    ) -> Result<Layer, String> {
        let len = until - from;
        let mut t = self.loop_track(track)?.clone();
        if let Some(only) = only {
            // One that was asked for by name is wanted, muted or not.
            t.clips.retain(|c| only.contains(&c.id));
            t.audio_clips.retain(|c| only.contains(&c.id));
            t.clips.iter_mut().for_each(|c| c.muted = false);
            t.audio_clips.iter_mut().for_each(|c| c.muted = false);
        }
        if t.kind == TrackKind::Midi {
            let mut notes = Vec::new();
            let mut phrases = Phrases::default();
            for h in heard(&t.clips, &t.hushed) {
                if h.start < from || h.start >= until {
                    continue;
                }
                let id = self.ids.note();
                let long = (h.end.min(until) - h.start).max(MusicalTime(1));
                let mut n = Note::plain(id, h.pitch, h.start - from, long, h.velocity);
                n.expression = h.expression.shifted(h.start - h.from);
                n.expression.phrase = phrases.own(h.window, n.expression.phrase, &mut self.ids);
                notes.push(n);
            }
            notes.sort_by_key(|n| (n.start, n.pitch));
            return Ok(Layer::new(len, Material::Notes(notes)));
        }
        let (a, b) = (self.samples(from), self.samples(until));
        let frames = b.saturating_sub(a).max(1);
        let bpm = len.beats() * 60.0 * f64::from(self.cfg.sample_rate) / frames as f64;
        // The one clip, just as it is: no need of another copy of it.
        let mut over = t
            .audio_clips
            .iter()
            .filter(|c| !c.muted && c.start < until && c.start + c.len > from);
        if let (Some(c), None) = (over.next(), over.next()) {
            let whole = c.start <= from && c.start + c.len >= until;
            let same = c.stretch == 1.0 && c.pitch_semitones == 0.0 && !c.reversed;
            let same = same && c.timing.is_plain() && c.levels.is_empty();
            let dry = c.fade_in == MusicalTime::ZERO && c.fade_out == MusicalTime::ZERO;
            let into = a - self.samples(c.start).min(a);
            let (source, gain_db) = (c.source.clone(), c.gain_db);
            // A layer has no silence before its sound: one that would is
            // bounced below like anything else.
            let offset = {
                let (doc, rate) = (self.history.document(), self.cfg.sample_rate as u32);
                let from = doc.offset_at(rate, c.offset_samples);
                u64::try_from(from.saturating_add_unsigned(into)).ok()
            };
            let offset = offset.filter(|_| whole && same && dry);
            let offset = offset.filter(|at| self.meets(&source, *at, frames));
            if let Some(offset) = offset {
                let offset_samples = self.counted(offset).max(0) as u64;
                let mut layer = Layer::new(
                    len,
                    Material::Audio {
                        source,
                        offset_samples,
                        bpm,
                    },
                );
                layer.gain_db = gain_db;
                return Ok(layer);
            }
        }
        if frames > LONGEST * 60 * self.cfg.sample_rate as u64 {
            return Err(format!(
                "that much of {} is too long to be a loop: it can be {LONGEST} minutes",
                t.name
            ));
        }
        let audio = self.bounce_dry(t, a, frames)?;
        let take = self.mint_take();
        self.sources.add_take(take, Source::new(audio));
        let material = Material::Audio {
            source: AudioSource::Take(take),
            offset_samples: 0,
            bpm,
        };
        Ok(Layer::new(len, material))
    }

    /// Whether these frames can go round as they are: the end runs into the
    /// beginning, or the beginning is the front of a sound anyway, or there is
    /// nothing after the end to carry over.
    fn meets(&mut self, source: &AudioSource, offset: u64, frames: u64) -> bool {
        self.sources.get(source).is_some_and(|s| {
            let (from, to) = (offset as usize, (offset + frames) as usize);
            let jump = |a: usize, b: usize| {
                let (a, b) = (s.frame(a), s.frame(b));
                (a.0 - b.0).abs().max((a.1 - b.1).abs())
            };
            let attack = from > 0 && jump(from - 1, from) >= SMOOTH;
            attack || jump(to - 1, from) < SMOOTH || to >= s.frames()
        })
    }

    /// What `track`'s clips sound like with nothing else on it, `frames` from
    /// `from`, made to go round.
    fn bounce_dry(&mut self, t: Track, from: u64, frames: u64) -> Result<Vec<Vec<f32>>, String> {
        let seam = ((SEAM * f64::from(self.cfg.sample_rate)) as u64).min(frames / 2);
        // One before it, to see whether the sound was going on already.
        let before = from.min(1);
        let mut sides = self.sound_of(t, from - before, before + frames + seam)?;
        for side in &mut sides {
            let (frames, seam) = (frames as usize, seam as usize);
            let was = match before {
                0 => 0.0,
                _ => side.remove(0),
            };
            let attack = (was - side[0]).abs() >= SMOOTH;
            if !attack && (side[frames - 1] - side[0]).abs() >= SMOOTH {
                for i in 0..seam {
                    let w = (i as f32 + 0.5) / seam as f32;
                    side[i] = side[i] * w + side[frames + i] * (1.0 - w);
                }
            }
            side.truncate(frames);
        }
        Ok(sides)
    }

    /// What `t`'s audio clips sound like before its effects, `frames` from
    /// `from`: one side if the two are the same.
    ///
    /// On an engine of its own, made for the purpose, so whatever is playing
    /// goes on playing.
    pub(super) fn sound_of(
        &mut self,
        t: Track,
        from: u64,
        frames: u64,
    ) -> Result<Vec<Vec<f32>>, String> {
        let mut bare = Track::new(t.id, t.kind, t.name);
        bare.audio_clips = t.audio_clips;
        self.sound_at(bare, Tap::PreFader, from, frames)
    }

    /// What is at `tap` of `t`, all by itself, likewise. It has to have no plugins.
    pub(super) fn sound_at(
        &mut self,
        mut t: Track,
        tap: Tap,
        from: u64,
        frames: u64,
    ) -> Result<Vec<Vec<f32>>, String> {
        let id = t.id;
        t.route = Route::Master;
        let mut master = applause_model::Document::default().master;
        master.pan_law = self.history.document().master.pan_law;
        let doc = applause_model::Document {
            master,
            tempo: self.history.document().tempo.clone(),
            sample_rate: self.history.document().sample_rate,
            resampling: self.history.document().resampling,
            tracks: vec![t].into(),
            ..Default::default()
        };
        // A clip that is stretched may not have been yet.
        self.sources.load(&doc);
        self.sources.render_warps(&doc);
        let parks = Parks {
            sources: &self.sources,
            plugins: &self.plugins,
            loops: &self.looping.park,
        };
        let ctx = Compile::new(self.cfg.sample_rate as u32, 1, &parks);
        let program = compile(&doc, &ctx).map_err(|e| e.to_string())?;
        let cells = Cells::for_program(&program, &self.cfg, |_| false, |_| None);
        let (mut engine, mut handle, _bin) = Engine::new(self.cfg);
        if handle.publish(ProgramUpdate { program, cells }).is_err() {
            return Err("there was no room to work it out in".into());
        }
        // Before it is told where to begin: an engine that is made goes at 120, and one
        // that is given another tempo moves to the same beat at that.
        engine.drain_updates();
        engine.drain_control();
        let (mut l, mut r) = (Vec::new(), Vec::new());
        let mut run = engine.offline(from);
        run.capture(tap, &[NodeId(id.get())]);
        run.render(frames, &mut l, &mut r);
        let Some(c) = run.captures().first_mut() else {
            return Err("there was nothing to work out".into());
        };
        let mut sides = vec![std::mem::take(&mut c.l), std::mem::take(&mut c.r)];
        if sides[0] == sides[1] {
            sides.pop();
        }
        Ok(sides)
    }

    /// Make a loop of an audio file, taking it to be one: whole bars, at
    /// whatever tempo makes it that.
    pub(super) fn file_to_loop(
        &mut self,
        track: TrackId,
        slot: usize,
        path: &Path,
    ) -> Result<Vec<Event>, String> {
        let path = applause_model::package::absolutize(path);
        let source = AudioSource::File(path.clone());
        let audio: Option<Arc<Source>> = self.sources.get(&source).filter(|a| a.frames() > 0);
        let Some(audio) = audio else {
            return Err(match self.sources.why(&path) {
                Some(why) => format!("could not read {}: {why}", path.display()),
                None => format!("{} has no audio in it", path.display()),
            });
        };
        let tempo = &self.history.document().tempo;
        let rate = f64::from(self.cfg.sample_rate);
        let (bar, song) = (tempo.beats_per_bar(0.0), tempo.bpm_at(0.0));
        let frames = audio.frames() as u64;
        let long = frames as f64 / rate * song / 60.0;
        // Already whole beats at the song's tempo, or too short to be a loop of
        // anything but itself; or else it has a tempo of its own.
        let near = long.round().max(1.0);
        let (beats, bpm) = match long < bar * 0.6 {
            _ if (long / near - 1.0).abs() < 0.002 => (near, song * near / long),
            true => (long.ceil(), song),
            false => tempo_of(frames, rate, bar),
        };
        let material = Material::Audio {
            source,
            offset_samples: 0,
            bpm,
        };
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
        let layer = Layer::new(MusicalTime::from_beats(beats), material);
        self.ids.observe(self.history.document());
        let mut cmds = Vec::new();
        self.fill_slot(track, slot, layer, name, &mut cmds)?;
        let events = self.history.edit_all(cmds);
        Ok(self.after(events))
    }

    /// Make a loop of notes from somewhere: the library, a MIDI file.
    pub(super) fn phrase_to_loop(
        &mut self,
        track: TrackId,
        slot: usize,
        phrase: &Phrase,
        name: Option<String>,
    ) -> Result<Vec<Event>, String> {
        self.ids.observe(self.history.document());
        let notes = phrase.notes.iter().filter(|n| n.start < phrase.len);
        let notes = notes
            .map(|n| {
                let mut note = Note::plain(self.ids.note(), n.pitch, n.start, n.len, n.velocity);
                note.expression.channel = n.channel;
                note
            })
            .collect();
        let layer = Layer::new(phrase.len, Material::Notes(notes));
        let mut cmds = Vec::new();
        self.fill_slot(track, slot, layer, name, &mut cmds)?;
        let events = self.history.edit_all(cmds);
        Ok(self.after(events))
    }

    /// Move a loop to another slot, or copy it there. What is in that one goes
    /// to where this came from, or for a copy, goes.
    pub(super) fn move_loop(
        &mut self,
        (track, slot): (TrackId, usize),
        (to, there): (TrackId, usize),
        copy: bool,
    ) -> Result<Vec<Event>, String> {
        let item = self.loop_track(track)?.loop_in(slot);
        let item = item.ok_or("there is no loop in that slot")?.clone();
        let other = self.loop_track(to)?;
        if item.is_audio() != (other.kind == TrackKind::Audio) {
            return Err(format!("{} cannot play that loop", other.name));
        }
        if (track, slot) == (to, there) {
            return Ok(Vec::new());
        }
        let was = other.loop_in(there).cloned();
        self.ids.observe(self.history.document());
        let mut cmds: Vec<Command> = Vec::new();
        if copy {
            if let Some(id) = was.map(|l| l.id) {
                cmds.push(LoopCommand::Remove { track: to, id }.into());
            }
            let mut item = Box::new(item);
            (item.id, item.slot) = (self.ids.looped(), there);
            for layer in &mut item.layers {
                if let Material::Notes(notes) = &mut layer.material {
                    notes.iter_mut().for_each(|n| n.id = self.ids.note());
                }
            }
            cmds.push(LoopCommand::Put { track: to, item }.into());
        } else {
            let id = item.id;
            match was {
                Some(mut swap) => {
                    let had = swap.id;
                    cmds.push(LoopCommand::Remove { track: to, id: had }.into());
                    cmds.push(
                        LoopCommand::Move {
                            track,
                            id,
                            to,
                            slot: there,
                        }
                        .into(),
                    );
                    swap.slot = slot;
                    let item = Box::new(swap);
                    cmds.push(LoopCommand::Put { track, item }.into());
                }
                _ => cmds.push(
                    LoopCommand::Move {
                        track,
                        id,
                        to,
                        slot: there,
                    }
                    .into(),
                ),
            }
        }
        let events = self.history.edit_all(cmds);
        Ok(self.after(events))
    }
}

/// The layers below `later`, each as loud as it is under those of them below
/// `whole`: one still being recorded has taken nothing from the others yet.
fn levels(item: &Loop, later: usize, whole: usize) -> Vec<(usize, f32)> {
    let mut left = 1.0;
    let mut out = Vec::new();
    for (i, layer) in item.kept().iter().enumerate().take(later).rev() {
        if !layer.muted {
            out.push((i, left * 10f32.powf(layer.gain_db / 20.0)));
        }
        if i < whole {
            left *= layer.left.clamp(0.0, 1.0);
        }
    }
    out.reverse();
    out
}

/// The notes of one layer that begin from `from` and before `until`, where they
/// are in the song, when a lap of the loop begins at `top`: each with where the
/// round of the layer began that it is of.
fn laps_of(
    item: &Loop,
    layer: usize,
    top: MusicalTime,
    from: MusicalTime,
    until: MusicalTime,
) -> Vec<(MusicalTime, Note)> {
    let layer = &item.layers[layer];
    let notes = layer.notes();
    let mut out = Vec::new();
    let mut lap = top + item.len * (from - top).0.div_euclid(item.len.0);
    while lap < until {
        let mut turn = MusicalTime::ZERO;
        while turn < item.len {
            for n in &notes {
                let at = lap + turn + n.start;
                if turn + n.start < item.len && at >= from && at < until {
                    let mut n = n.clone();
                    n.start = at;
                    out.push((lap + turn, n));
                }
            }
            turn += layer.len;
        }
        lap += item.len;
    }
    out
}
