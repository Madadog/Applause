//! **Cutting a track's own clips out of where a loop was heard instead.**
//!
//! While a loop goes round, the track's clips are quiet. When a performance
//! becomes clips, what was quiet has to stay so. Most of it would be hidden
//! under the new clips, the top one being the one that is heard. But a muted
//! loop leaves nothing to hide it, and a note that began under a loop would be
//! heard from where the loop ends. So the clips are cut there, and what is left
//! of each is as it was.
//!
//! # What a piece keeps
//!
//! Everything a split keeps, and what one does not:
//!
//! - **Its place in the stack.** The first piece is the clip itself, cut
//!   shorter, so it is still under or over its neighbours and still the take of
//!   its comp group that is heard. The rest are new clips, and new clips go on
//!   top: they are made only of what was not hidden.
//! - **The level on either side of a cut through a fade.** A clip can only fade
//!   from nothing or to it, so a piece with part of a fade in it is a recording
//!   of the clip instead, with the fade played into it.
//! - **Which part of a clip that is reversed, or stretched without its pitch.**
//!
//! # Edges
//!
//! Where a piece runs up to a new clip, the one is followed by the next with
//! nothing between. Where it runs into silence it gets the few milliseconds of
//! fade that the engine gave it, so that it does not click.

use applause_model::clip::{AudioClip, AudioSource, Clip, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::note::{Note, NoteCommand};
use applause_model::track::Track;
use applause_model::Command;
use applause_time::MusicalTime;

use applause_engine::Source;

use crate::compile::uncovered;

use super::Session;

/// From here to there in the song.
pub(super) type Span = (MusicalTime, MusicalTime);

/// What the engine takes to let the clips go and to bring them back.
const EDGE: f64 = 0.005;
/// A place that was worked out in samples is right to a tick, so a piece no
/// longer than this is not one.
const SLIVER: MusicalTime = MusicalTime(2);

/// The fades of a piece, and whether it has part of another in it.
struct Fades {
    into: MusicalTime,
    out: MusicalTime,
    torn: bool,
}

/// What is left of a clip from `start` to `end` with `quiet` cut out of it, or
/// `None` if that is all of it.
pub(super) fn pieces((start, end): Span, quiet: &[Span]) -> Option<Vec<Span>> {
    if !quiet.iter().any(|q| q.0 < end && q.1 > start) {
        return None;
    }
    let mut left = uncovered((start, end), quiet.iter().copied());
    left.retain(|(a, b)| *b - *a > SLIVER);
    // An edge that is a tick from the clip's own is the clip's own.
    for (a, b) in &mut left {
        if *a - start <= SLIVER {
            *a = start;
        }
        if end - *b <= SLIVER {
            *b = end;
        }
    }
    (left != [(start, end)]).then_some(left)
}

/// The clips later in the list: where they are heard, what is before them is
/// not.
fn over(all: impl Iterator<Item = (bool, Span)>) -> Vec<Span> {
    all.filter(|(muted, (a, b))| !muted && b > a)
        .map(|c| c.1)
        .collect()
}

impl Session {
    /// Cut `track`'s own clips out of `quiet`. `heard` is where the performance
    /// is about to put something. Returns how many clips were cut.
    ///
    /// Muted clips are left alone: they were quiet already, and for a reason.
    pub(super) fn cut_out(
        &mut self,
        track: TrackId,
        quiet: &[Span],
        heard: &[Span],
        cmds: &mut Vec<Command>,
    ) -> usize {
        let Some(t) = self.history.document().track(track).cloned() else {
            return 0;
        };
        let mut cut = 0;
        for (i, c) in t.clips.iter().enumerate().filter(|(_, c)| !c.muted) {
            let Some(left) = pieces((c.start, c.start + c.len), quiet) else {
                continue;
            };
            cut += 1;
            let above = t.clips.iter().skip(i + 1);
            let above = over(above.map(|c| (c.muted, (c.start, c.start + c.len))));
            self.cut_notes(track, c, &left, &above, cmds);
        }
        for (i, c) in t.audio_clips.iter().enumerate().filter(|(_, c)| !c.muted) {
            let Some(left) = pieces((c.start, c.start + c.len), quiet) else {
                continue;
            };
            cut += 1;
            let above = t.audio_clips.iter().skip(i + 1);
            let above = over(above.map(|c| (c.muted, (c.start, c.start + c.len))));
            self.cut_audio(&t, c, &left, (&above, heard), cmds);
        }
        cut
    }

    /// Take the whole of a clip away. One that has other takes behind it is
    /// muted instead, because they go with it.
    fn cut_whole(track: TrackId, clip: ClipId, takes: bool, cmds: &mut Vec<Command>) {
        let muted = true;
        cmds.push(match takes {
            true => ClipCommand::SetMuted { track, clip, muted }.into(),
            false => ClipCommand::Remove { track, clip }.into(),
        });
    }

    /// A note belongs to the piece it begins in and is ended by the end of it,
    /// as the engine ended it. One that began in the quiet is gone: it was not
    /// struck, so there was nothing to hear when the quiet was over.
    fn cut_notes(
        &mut self,
        track: TrackId,
        c: &Clip,
        left: &[Span],
        above: &[Span],
        cmds: &mut Vec<Command>,
    ) {
        let Some((&(start, until), rest)) = left.split_first() else {
            return Self::cut_whole(track, c.id, c.comp.is_some(), cmds);
        };
        let ends = c.start + c.len;
        // What is past the end of the clip is not heard, and goes with the end.
        let last = |until: MusicalTime| until == ends;
        let within = |n: &Note, (a, b): Span| {
            let at = c.start + n.start;
            at >= a && (at < b || last(b))
        };
        let recipe = |clip: ClipId, from: MusicalTime, notes: &[Note], cmds: &mut Vec<Command>| {
            if let Some(made) = &c.made {
                let made = Some(Box::new(made.part(c, from - c.start, notes)));
                cmds.push(ClipCommand::SetRecipe { track, clip, made }.into());
            }
        };
        // The clip itself is the first of them.
        let (clip, by) = (c.id, start - c.start);
        if start != c.start {
            cmds.push(ClipCommand::Move { track, clip, start }.into());
        }
        let len = until - start;
        if len != c.len {
            cmds.push(ClipCommand::Resize { track, clip, len }.into());
        }
        let mut kept = Vec::new();
        for n in &c.notes {
            let note = n.id;
            if !within(n, (start, until)) {
                cmds.push(NoteCommand::Remove { track, clip, note }.into());
                continue;
            }
            kept.push(Note {
                start: n.start - by,
                ..n.clone()
            });
            if by > MusicalTime::ZERO {
                let (pitch, start) = (n.pitch, n.start - by);
                let to = NoteCommand::Move {
                    track,
                    clip,
                    note,
                    pitch,
                    start,
                };
                cmds.push(to.into());
            }
        }
        recipe(clip, start, &kept, cmds);
        for &piece in rest {
            for (from, to) in uncovered(piece, above.iter().copied()) {
                let clip = self.ids.clip();
                cmds.push(
                    ClipCommand::AddMidi {
                        track,
                        clip,
                        start: from,
                        len: to - from,
                    }
                    .into(),
                );
                if let Some(name) = c.name.clone() {
                    let name = Some(name);
                    cmds.push(ClipCommand::SetName { track, clip, name }.into());
                }
                let mut kept = Vec::new();
                for n in c.notes.iter().filter(|n| within(n, piece)) {
                    let (at, off) = (c.start + n.start, c.start + n.start + n.len);
                    // Out from under a clip on top of it, it goes on.
                    let hidden = from - at;
                    let goes_on = hidden > MusicalTime::ZERO && off > from;
                    if !goes_on && !(at >= from && (at < to || last(to))) {
                        continue;
                    }
                    let mut n = n.clone();
                    if goes_on {
                        n.id = self.ids.note();
                        (n.len, n.expression) = (off - from, n.expression.shifted(hidden));
                    }
                    n.start = at.max(from) - from;
                    cmds.push(
                        NoteCommand::Add {
                            track,
                            clip,
                            note: n.id,
                            pitch: n.pitch,
                            start: n.start,
                            len: n.len,
                            velocity: n.velocity,
                        }
                        .into(),
                    );
                    cmds.extend(n.expression.commands(track, clip, n.id));
                    kept.push(n);
                }
                recipe(clip, from, &kept, cmds);
            }
        }
    }

    pub(super) fn cut_audio(
        &mut self,
        t: &Track,
        c: &AudioClip,
        left: &[Span],
        (above, heard): (&[Span], &[Span]),
        cmds: &mut Vec<Command>,
    ) {
        let (track, grouped) = (t.id, c.comp.is_some());
        let fades: Vec<Fades> = left.iter().map(|p| self.fades(c, *p, heard)).collect();
        // The clip itself is the first piece that can be it. One with other
        // takes behind it stays in its group, whatever its fades.
        let itself = fades.iter().position(|f| !f.torn || grouped);
        if itself.is_none() {
            Self::cut_whole(track, c.id, grouped, cmds);
        }
        for (i, (&piece, f)) in left.iter().zip(&fades).enumerate() {
            let (start, until) = piece;
            if itself == Some(i) {
                let clip = c.id;
                if start != c.start {
                    cmds.push(ClipCommand::Move { track, clip, start }.into());
                }
                let offset_samples = self.offset_of(c, piece);
                if offset_samples != c.offset_samples {
                    cmds.push(
                        ClipCommand::SetAudioOffset {
                            track,
                            clip,
                            offset_samples,
                        }
                        .into(),
                    );
                }
                let len = until - start;
                cmds.push(ClipCommand::Resize { track, clip, len }.into());
                if (f.into, f.out) != (c.fade_in, c.fade_out) {
                    cmds.push(
                        ClipCommand::SetAudioMix {
                            track,
                            clip,
                            gain_db: c.gain_db,
                            fade_in: f.into,
                            fade_out: f.out,
                        }
                        .into(),
                    );
                }
                continue;
            }
            for part in uncovered(piece, above.iter().copied()) {
                let mut f = self.fades(c, part, heard);
                // An edge another clip makes is as it was.
                if part.0 != piece.0 {
                    f.into = MusicalTime::ZERO;
                }
                if part.1 != piece.1 {
                    f.out = MusicalTime::ZERO;
                }
                self.piece_of(t, c, part, &f, cmds);
            }
        }
    }

    /// A new clip that is `part` of another.
    fn piece_of(
        &mut self,
        t: &Track,
        c: &AudioClip,
        (start, until): Span,
        f: &Fades,
        cmds: &mut Vec<Command>,
    ) {
        let (track, clip) = (t.id, self.ids.clip());
        let torn = match f.torn {
            true => self.as_heard(t, c, (start, until)),
            false => None,
        };
        let written = torn.is_some();
        // What is in the recording already is not done to it again.
        let own = |edge: bool, fade: MusicalTime| match written && edge {
            true => MusicalTime::ZERO,
            false => fade,
        };
        let (fade_in, fade_out) = (
            own(start == c.start, f.into),
            own(until == c.start + c.len, f.out),
        );
        let (source, offset_samples) = match torn {
            Some(source) => (source, 0),
            None => (c.source.clone(), self.offset_of(c, (start, until))),
        };
        cmds.push(
            ClipCommand::AddAudio {
                track,
                clip,
                source,
                start,
                len: until - start,
                offset_samples,
            }
            .into(),
        );
        cmds.push(
            ClipCommand::SetAudioMix {
                track,
                clip,
                gain_db: c.gain_db,
                fade_in,
                fade_out,
            }
            .into(),
        );
        if !written {
            let (stretch, pitch_semitones) = (c.stretch, c.pitch_semitones);
            cmds.extend([
                Command::from(ClipCommand::SetAudioWarp {
                    track,
                    clip,
                    stretch,
                    pitch_semitones,
                }),
                ClipCommand::SetAudioReverse {
                    track,
                    clip,
                    reversed: c.reversed,
                }
                .into(),
                ClipCommand::SetAudioSoft { track, clip, soft: c.soft }.into(),
                ClipCommand::SetAudioStretchAlgo {
                    track,
                    clip,
                    algo: c.algo,
                }
                .into(),
                ClipCommand::SetAudioResampling {
                    track,
                    clip,
                    care: c.resampling,
                }
                .into(),
                ClipCommand::SetAudioTiming { track, clip, timing: c.timing.clone() }.into(),
                ClipCommand::SetAudioLevels { track, clip, levels: c.levels.clone() }.into(),
            ]);
        }
        if let Some(name) = c.name.clone() {
            let name = Some(name);
            cmds.push(ClipCommand::SetName { track, clip, name }.into());
        }
    }

    /// Where in the recording a piece of a clip begins to read.
    fn offset_of(&self, c: &AudioClip, (start, until): Span) -> i64 {
        let doc = self.history.document();
        let rate = doc.rate(self.cfg.sample_rate as u32);
        c.offset_of(start, until, |t| doc.tempo.ticks_to_samples(t, rate))
    }

    fn fades(&self, c: &AudioClip, (start, until): Span, heard: &[Span]) -> Fades {
        let zero = MusicalTime::ZERO;
        let whole = c.start + c.len;
        // As the engine has them: the one in comes first.
        let into = c.fade_in.min(c.len);
        let out = c.fade_out.min(c.len - into);
        let (in_until, out_from) = (c.start + into, whole - out);
        let all_in = start == c.start && until >= in_until;
        let all_out = until == whole && start <= out_from;
        let torn = into > zero && start < in_until && !all_in
            || out > zero && until > out_from && !all_out;
        let short = |from: MusicalTime, to: MusicalTime| {
            let rate = self.cfg.sample_rate as u32;
            let frames = (EDGE * f64::from(self.cfg.sample_rate)) as u64;
            let tempo = &self.history.document().tempo;
            let over = tempo.samples_to_ticks(self.samples(from) + frames, rate) - from;
            over.min((to - from) / 2)
        };
        let met = |at: MusicalTime| heard.iter().any(|(a, b)| *a <= at && at <= *b);
        Fades {
            into: match start == c.start {
                true => c.fade_in,
                false if met(start) => zero,
                false => short(start, until),
            },
            out: match until == whole {
                true => c.fade_out,
                false if met(until) => zero,
                false => short(start, until),
            },
            torn,
        }
    }

    /// A recording of part of a clip, with everything but its gain in it.
    fn as_heard(&mut self, t: &Track, c: &AudioClip, (from, until): Span) -> Option<AudioSource> {
        let mut only = Track::new(t.id, t.kind, t.name.clone());
        only.audio_clips.push(AudioClip {
            gain_db: 0.0,
            ..c.clone()
        });
        let (a, b) = (self.samples(from), self.samples(until));
        let audio = self.sound_of(only, a, b.saturating_sub(a).max(1)).ok()?;
        let take = self.mint_take();
        self.sources.add_take(take, Source::new(audio));
        Some(AudioSource::Take(take))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(clip: (i64, i64), quiet: &[(i64, i64)]) -> Option<Vec<(i64, i64)>> {
        let t = |(a, b): (i64, i64)| (MusicalTime(a), MusicalTime(b));
        let quiet: Vec<Span> = quiet.iter().copied().map(t).collect();
        let left = pieces(t(clip), &quiet)?;
        Some(left.iter().map(|(a, b)| (a.0, b.0)).collect())
    }

    #[test]
    fn what_is_left_of_a_clip() {
        let quiet = [(100, 200), (300, 400)];
        assert_eq!(cut((0, 100), &quiet), None, "up to it is not in it");
        assert_eq!(cut((210, 211), &quiet), None, "however short it is");
        assert_eq!(cut((120, 180), &quiet), Some(vec![]));
        let both = vec![(50, 100), (200, 300), (400, 450)];
        assert_eq!(cut((50, 450), &quiet), Some(both));
    }

    #[test]
    fn a_place_worked_out_in_samples_is_a_tick_out_and_nothing_is_left_over() {
        assert_eq!(cut((100, 200), &[(101, 199)]), Some(vec![]));
        assert_eq!(cut((99, 300), &[(100, 200)]), Some(vec![(200, 300)]));
        assert_eq!(cut((100, 300), &[(200, 299)]), Some(vec![(100, 200)]));
        assert_eq!(cut((0, 100), &[(99, 200)]), None, "and this is all of it");
    }
}
