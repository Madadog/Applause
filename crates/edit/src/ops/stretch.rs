//! **Stretching clips** — making what they play longer or shorter, by one end.
//!
//! The clips that are stretched together are stretched **as one**: the end that is not
//! pulled stays, every other place in them moves in proportion, and so do the gaps
//! between them. A loop that was cut into pieces is still a loop afterwards. Stretched
//! each from its own beginning instead, the pieces would lie over one another or come
//! apart.
//!
//! A clip plays the same piece of its recording as before, only faster or slower. What
//! belongs to it stays over the same sound: its fades are longer or shorter in
//! proportion, and so are the other takes of it. Its place in the recording does not
//! change, whichever end is pulled and whichever way round it is played.
//!
//! **Pieces that read on from one another** go on doing so. Where they meet is rounded
//! to a tick, which is several samples, so each is read from where the one before it
//! stops now and not from where it did.
//!
//! "Per cent" is how long a clip is of what it would be at its recording's own speed:
//! 200 is twice as long, at half the speed.

use applause_model::clip::{AudioClip, AudioSource, ClipCommand, StretchAlgo};
use applause_model::document::{Command, Document};
use applause_model::ids::TrackId;
use applause_model::lay::{AnyClip, Put};
use applause_model::takes::TakeCommand;
use applause_session::compile::reads_on;
use applause_time::{MusicalTime, TempoMap};

use super::clips::{Kind, Ref};

/// How short a recording can be made, in parts of its own length: a tenth.
pub const LEAST: f64 = 0.1;
/// And how long: ten times.
pub const MOST: f64 = 10.0;

/// Two speeds nearer to one another than this are one.
const SAME: f64 = 1e-6;

/// The end of a clip that is pulled.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    Left,
    Right,
}

/// What a stretch ran into.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Limit {
    /// [`LEAST`].
    Shortest,
    /// [`MOST`].
    Longest,
    /// The left end is where the song begins.
    Start,
}

/// How clips are to be stretched.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pull {
    pub end: End,
    /// How long they are to be, all together.
    pub len: MusicalTime,
    /// Whether those that have never been stretched keep their pitch. One that has been
    /// goes on in its own way.
    pub keep: bool,
    /// The stretch and the pitch they are to have, if that is what was asked for.
    /// Otherwise they are as much longer as `len` is, at the pitch they have.
    pub set: Option<(f64, f64)>,
}

impl Pull {
    pub fn new(end: End, len: MusicalTime, keep: bool) -> Self {
        let set = None;
        Self {
            end,
            len,
            keep,
            set,
        }
    }
}

/// One audio clip, and the track it is on.
pub type Placed = (TrackId, AudioClip);

/// Clips that are stretched as one, and where they are in the song.
#[derive(Clone, Debug, PartialEq)]
pub struct Together {
    clips: Vec<Placed>,
    from: MusicalTime,
    to: MusicalTime,
}

/// How long `clip` is, in per cent of what it is at its recording's own speed.
pub fn percent(clip: &AudioClip) -> f64 {
    100.0 / clip.read_rate()
}

/// Whether `clip` is played as it was recorded, by nobody's choice of a way to stretch
/// it.
pub fn untouched(clip: &AudioClip) -> bool {
    clip.algo == StretchAlgo::Resample && clip.stretch == 1.0 && clip.pitch_semitones == 0.0
}

/// Whether `clip` keeps its pitch when it is stretched, or would if `keep` is the way of
/// those that have not been.
pub fn keeps_pitch(clip: &AudioClip, keep: bool) -> bool {
    match untouched(clip) {
        true => keep,
        false => clip.algo != StretchAlgo::Resample,
    }
}

impl Limit {
    pub fn in_words(self) -> &'static str {
        match self {
            Limit::Shortest => "a tenth of its own length is as short as it goes",
            Limit::Longest => "ten times its own length is as long as it goes",
            Limit::Start => "the song begins here",
        }
    }
}

impl Together {
    /// The audio clips of `clips`. `None` if there are none, or nothing of them.
    pub fn of(clips: &[Ref]) -> Option<Self> {
        let audio = clips.iter().filter_map(|r| match &r.kind {
            Kind::Audio(c) => Some((r.track, c.clone())),
            Kind::Midi(_) => None,
        });
        let clips: Vec<Placed> = audio.filter(|(_, c)| c.len > MusicalTime::ZERO).collect();
        let from = clips.iter().map(|(_, c)| c.start).min()?;
        let to = clips.iter().map(|(_, c)| c.start + c.len).max()?;
        Some(Self { clips, from, to })
    }

    /// The same, all as one if they are at one speed and in one way, and each by itself
    /// if not. For what gives them all one speed, which takes each another length then.
    pub fn alike(clips: &[Ref], keep: bool) -> Vec<Self> {
        let Some(all) = Self::of(clips) else {
            return Vec::new();
        };
        let way = |(_, c): &Placed| keeps_pitch(c, keep);
        let one_way = all.clips.iter().all(|c| way(c) == way(&all.clips[0]));
        match one_way && all.percent().is_some() {
            true => vec![all],
            false => clips
                .iter()
                .filter_map(|c| Self::of(std::slice::from_ref(c)))
                .collect(),
        }
    }

    /// The clips, as they are.
    pub fn clips(&self) -> &[Placed] {
        &self.clips
    }

    /// Where the first of them begins and the last ends.
    pub fn span(&self) -> (MusicalTime, MusicalTime) {
        (self.from, self.to)
    }

    pub fn len(&self) -> MusicalTime {
        self.to - self.from
    }

    /// How long they are of their recordings' own length, in per cent. `None` if it is
    /// not the same for all of them.
    pub fn percent(&self) -> Option<f64> {
        let first = percent(&self.clips[0].1);
        let same = |(_, c): &Placed| (percent(c) / first - 1.0).abs() < SAME;
        self.clips.iter().all(same).then_some(first)
    }

    /// How long they are in seconds at their recordings' own speed.
    pub fn own_seconds(&self, tempo: &TempoMap) -> Option<f64> {
        let long = tempo.seconds_at(self.to) - tempo.seconds_at(self.from);
        Some(long * 100.0 / self.percent()?)
    }

    /// How long they are to be for their recordings to play at their own speed, with
    /// `end` pulled.
    pub fn own_len(&self, tempo: &TempoMap, end: End) -> Option<MusicalTime> {
        Some(self.lasting(tempo, end, self.own_seconds(tempo)?))
    }

    /// The length that lasts so many seconds, with `end` pulled.
    fn lasting(&self, tempo: &TempoMap, end: End, seconds: f64) -> MusicalTime {
        let at = |seconds| MusicalTime::from_beats(tempo.beat_at_seconds(seconds));
        match end {
            End::Right => at(tempo.seconds_at(self.from) + seconds) - self.from,
            End::Left => self.to - at(tempo.seconds_at(self.to) - seconds),
        }
    }

    /// The nearest length to `len` that they can have, and what is in the way of `len`
    /// itself.
    pub fn within(
        &self,
        tempo: &TempoMap,
        end: End,
        len: MusicalTime,
    ) -> (MusicalTime, Option<Limit>) {
        let long = tempo.seconds_at(self.to) - tempo.seconds_at(self.from);
        let warps = || self.clips.iter().map(|(_, c)| c.stretch);
        let least = warps().fold(0.0, |most: f64, w| most.max(LEAST / w));
        let most = warps().fold(f64::MAX, |least: f64, w| least.min(MOST / w));
        let least = self
            .lasting(tempo, end, long * least.min(1.0))
            .max(MusicalTime(1));
        let most = self.lasting(tempo, end, long * most.max(1.0));
        let room = match end {
            End::Left => self.to,
            End::Right => MusicalTime(i64::MAX),
        };
        match () {
            _ if len < least => (least, Some(Limit::Shortest)),
            _ if len > room && room <= most => (room, Some(Limit::Start)),
            _ if len > most => (most, Some(Limit::Longest)),
            _ => (len, None),
        }
    }

    /// What gives them this stretch and this pitch: how long they are for that, which
    /// for a tape goes by both. They are [alike](Self::alike).
    pub fn set(&self, tempo: &TempoMap, (stretch, pitch): (f64, f64), keep: bool) -> Option<Pull> {
        let mut like = self.clips[0].1.clone();
        if untouched(&like) && keep {
            like.algo = StretchAlgo::Spectral;
        }
        (like.stretch, like.pitch_semitones) = (stretch, pitch);
        let seconds = self.own_seconds(tempo)? * percent(&like) / 100.0;
        let len = self.lasting(tempo, End::Right, seconds).max(MusicalTime(1));
        let set = Some((stretch, pitch));
        Some(Pull {
            set,
            ..Pull::new(End::Right, len, keep)
        })
    }

    /// How long they are when they last so many beats at the tempo `bpm`, if that is
    /// how fast their recordings are, and are played at the song's.
    pub fn len_at_tempo(&self, tempo: &TempoMap, bpm: f64) -> Option<MusicalTime> {
        Some(MusicalTime::from_beats(
            self.own_seconds(tempo)? * bpm / 60.0,
        ))
    }

    /// Where `at`, a place in the song, is once they have been stretched by `pull`.
    pub fn place(&self, pull: &Pull, at: MusicalTime) -> MusicalTime {
        let still = match pull.end {
            End::Left => self.to,
            End::Right => self.from,
        };
        still + in_proportion(at - still, pull.len, self.len())
    }

    /// The clips as they are once they have been stretched by `pull`, whose length is
    /// [`within`](Self::within) what can be. `rate` is what their offsets are in samples
    /// of.
    pub fn stretched(&self, tempo: &TempoMap, rate: u32, pull: &Pull) -> Vec<Placed> {
        if pull.len == self.len() && pull.set.is_none() {
            return self.clips.clone();
        }
        let samples = |at| tempo.ticks_to_samples(at, rate);
        let mut order: Vec<&Placed> = self.clips.iter().collect();
        order.sort_by_key(|(track, c)| (*track, c.start));
        let mut out = Vec::with_capacity(order.len());
        let runs = order.chunk_by(|(t, a), (u, b)| {
            t == u && a.start + a.len == b.start && reads_on(a, b, samples)
        });
        let own = self.at_own_speed(tempo, pull);
        for run in runs {
            let (first, last) = (&run[0].1, &run[run.len() - 1].1);
            let by = self.factor(tempo, pull, (first.start, last.start + last.len));
            let mut now: Vec<Placed> = (run.iter())
                .map(|(track, c)| (*track, self.one(pull, c, by, own)))
                .collect();
            read_on(&mut now, samples);
            out.extend(now);
        }
        out
    }

    /// How many times as long the sound between two places is to last.
    ///
    /// At one tempo it is the same number for all of the clips, to the last digit: the
    /// pieces of a loop are stretched as one only if they are stretched alike.
    fn factor(&self, tempo: &TempoMap, pull: &Pull, span: (MusicalTime, MusicalTime)) -> f64 {
        let ends = [self.from, self.to].map(|at| [at, self.place(pull, at)]);
        let (lo, hi) = (ends[0][0].min(ends[0][1]), ends[1][0].max(ends[1][1]));
        if tempo.changes_in(&(lo..hi)).is_empty() {
            return pull.len.0 as f64 / self.len().0 as f64;
        }
        let lasts = |from, to| tempo.seconds_at(to) - tempo.seconds_at(from);
        let now = lasts(self.place(pull, span.0), self.place(pull, span.1));
        now / lasts(span.0, span.1).max(1e-9)
    }

    /// How long they are now, in per cent, if `pull` makes them as long as they are at
    /// their recordings' own speed.
    fn at_own_speed(&self, tempo: &TempoMap, pull: &Pull) -> Option<f64> {
        let own = self.own_len(tempo, pull.end)?;
        let there = (own - pull.len).0.abs() <= 1;
        self.percent().filter(|_| there)
    }

    /// `clip` stretched by `pull`, `by` times as long, reading from where it did. `own`
    /// is what [`at_own_speed`](Self::at_own_speed) says.
    fn one(&self, pull: &Pull, clip: &AudioClip, by: f64, own: Option<f64>) -> AudioClip {
        let mut now = clip.clone();
        now.start = self.place(pull, clip.start).at_least_zero();
        now.len = (self.place(pull, clip.start + clip.len) - now.start).max(MusicalTime(1));
        let fade = |f| in_proportion(f, now.len, clip.len);
        (now.fade_in, now.fade_out) = (fade(clip.fade_in), fade(clip.fade_out));
        if untouched(clip) && pull.keep && pull.set != Some((1.0, 0.0)) {
            now.algo = StretchAlgo::Spectral;
        }
        let own = own.is_some_and(|own| (percent(clip) / own - 1.0).abs() < SAME);
        match pull.set {
            Some((stretch, pitch)) => (now.stretch, now.pitch_semitones) = (stretch, pitch),
            None if own => set_own_speed(&mut now),
            None => now.stretch = (clip.stretch * by).clamp(LEAST, MOST),
        }
        now
    }

    /// What makes the clips of `doc` into `now`, which is what [`stretched`] gave for
    /// `pull`, and stretches their other takes with them.
    ///
    /// [`stretched`]: Self::stretched
    pub fn commands(&self, doc: &Document, pull: &Pull, now: &[Placed]) -> Vec<Command> {
        self.moved(doc, pull, now, MusicalTime::ZERO)
    }

    /// The same, and all of it `by` later in the song.
    pub(super) fn moved(
        &self,
        doc: &Document,
        pull: &Pull,
        now: &[Placed],
        by: MusicalTime,
    ) -> Vec<Command> {
        let mut cmds = Vec::new();
        for (track, now) in now {
            let mut all = self.clips.iter();
            let Some((_, was)) = all.find(|(_, c)| c.id == now.id) else {
                continue;
            };
            let mut now = now.clone();
            now.start = (now.start + by).at_least_zero();
            cmds.extend(changes(*track, was, &now));
        }
        if !cmds.is_empty() {
            let own = self.at_own_speed(&doc.tempo, pull);
            let same = pull.len == self.len() && pull.set.is_none();
            cmds.extend(self.takes(doc, |c| {
                let by_far = self.factor(&doc.tempo, pull, (c.start, c.start + c.len));
                let mut now = match same {
                    true => c.clone(),
                    false => self.one(pull, c, by_far, own),
                };
                now.start = (now.start + by).at_least_zero();
                now
            }));
        }
        cmds
    }

    /// The other takes of the clips, each as `now` has it.
    pub(super) fn takes(
        &self,
        doc: &Document,
        now: impl Fn(&AudioClip) -> AudioClip,
    ) -> Vec<Command> {
        let mut cmds = Vec::new();
        for t in &doc.tracks {
            let groups: Vec<_> = (self.clips.iter())
                .filter(|(track, _)| *track == t.id)
                .filter_map(|(_, c)| c.comp)
                .collect();
            let theirs = t
                .takes
                .iter()
                .filter(|c| c.comp.is_some_and(|g| groups.contains(&g)));
            let put = theirs.filter(|c| c.len > MusicalTime::ZERO).map(|c| Put {
                clip: AnyClip::Audio(Box::new(now(c))),
                live: false,
            });
            let (track, gone, put) = (t.id, Vec::new(), put.collect::<Vec<_>>());
            if !put.is_empty() {
                cmds.push(TakeCommand::Replace { track, gone, put }.into());
            }
        }
        cmds
    }
}

/// `part` of `was`, of `now` instead.
pub(super) fn in_proportion(part: MusicalTime, now: MusicalTime, was: MusicalTime) -> MusicalTime {
    let (n, d) = (
        i128::from(part.0) * i128::from(now.0),
        i128::from(was.0.max(1)),
    );
    let half = if n < 0 { -d / 2 } else { d / 2 };
    MusicalTime(((n + half) / d) as i64)
}

/// Have `clip` play its recording at its own speed. A tape at its own speed is at its
/// own pitch as well.
fn set_own_speed(clip: &mut AudioClip) {
    clip.stretch = 1.0;
    if clip.algo == StretchAlgo::Resample {
        clip.pitch_semitones = 0.0;
    }
}

/// Have each of `run`, which read on from one another before they were stretched, begin
/// where the one before it stops. The first to be read stays where it is: the last of
/// them, if they are played backwards.
fn read_on(run: &mut [Placed], samples: impl Fn(MusicalTime) -> u64) {
    let ends = |c: &AudioClip| (samples(c.start), samples(c.start + c.len));
    let backwards = run[0].1.reversed;
    let head = &run[if backwards { run.len() - 1 } else { 0 }].1;
    let (offset, rate, (start, end)) = (head.offset_samples, head.read_rate(), ends(head));
    for (_, c) in run {
        let further = match backwards {
            true => end - ends(c).1,
            false => ends(c).0 - start,
        };
        c.offset_samples = offset + (further as f64 * rate).round() as i64;
    }
}

/// What makes `was` into `now`.
pub(super) fn changes(track: TrackId, was: &AudioClip, now: &AudioClip) -> Vec<Command> {
    let clip = was.id;
    let mut cmds: Vec<ClipCommand> = Vec::new();
    if now.start != was.start {
        let start = now.start;
        cmds.push(ClipCommand::Move { track, clip, start });
    }
    if now.len != was.len {
        let len = now.len;
        cmds.push(ClipCommand::Resize { track, clip, len });
    }
    if now.offset_samples != was.offset_samples {
        cmds.push(ClipCommand::SetAudioOffset {
            track,
            clip,
            offset_samples: now.offset_samples,
        });
    }
    if (now.fade_in, now.fade_out) != (was.fade_in, was.fade_out) {
        cmds.push(ClipCommand::SetAudioMix {
            track,
            clip,
            gain_db: now.gain_db,
            fade_in: now.fade_in,
            fade_out: now.fade_out,
        });
    }
    if now.algo != was.algo {
        let algo = now.algo;
        cmds.push(ClipCommand::SetAudioStretchAlgo { track, clip, algo });
    }
    if (now.stretch, now.pitch_semitones) != (was.stretch, was.pitch_semitones) {
        cmds.push(ClipCommand::SetAudioWarp {
            track,
            clip,
            stretch: now.stretch,
            pitch_semitones: now.pitch_semitones,
        });
    }
    cmds.into_iter().map(Command::from).collect()
}

/// The numbers of bars that `len`, at `at` in the song, is nearest to: up to three, the
/// nearest first, each twice another of 1, 2, 4, 8 and so on.
pub fn bars_near(tempo: &TempoMap, at: MusicalTime, len: MusicalTime) -> Vec<u32> {
    let bar = tempo.ticks_per_bar(at).0.max(1) as f64;
    let bars = (len.0 as f64 / bar).max(1.0 / 64.0);
    let mut all: Vec<u32> = (0..8).map(|k| 1 << k).collect();
    all.sort_by(|a, b| {
        let far = |n: &u32| (f64::from(*n) / bars).log2().abs();
        far(a).total_cmp(&far(b))
    });
    all.truncate(3);
    all.sort_unstable();
    all
}

/// A tempo that a recording of `seconds` may have, if it is a loop: the one nearest to
/// `song` at which it is one beat, two, four, eight and so on. What its `name` says, if
/// that has "bpm" with a number beside it, goes before.
pub fn tempo_guess(name: &str, seconds: f64, song: f64) -> f64 {
    if let Some(said) = said_tempo(name) {
        return said;
    }
    let far = |bpm: &f64| (bpm / song).log2().abs();
    let all = (0..12).map(|k| f64::from(1 << k) * 60.0 / seconds.max(1e-3));
    let near = all.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(song);
    (near * 100.0).round() / 100.0
}

/// What a clip and its recording are called, for [`tempo_guess`].
pub fn name_of(clip: &AudioClip) -> String {
    let own = clip.name.as_deref().unwrap_or_default();
    let file = match &clip.source {
        AudioSource::File(path) => path.file_stem().map(|s| s.to_string_lossy()),
        AudioSource::Take(_) => None,
    };
    format!("{own} {}", file.unwrap_or_default())
}

/// The tempo that a name like "Funk Loop 98bpm" or "bpm_124_drums" says.
pub fn said_tempo(name: &str) -> Option<f64> {
    let name = name.to_lowercase();
    let at = name.find("bpm")?;
    let gap = |c: char| matches!(c, ' ' | '_' | '-' | '=' | ':');
    let digits = |c: char| c.is_ascii_digit() || c == '.';
    let before = name[..at].trim_end_matches(gap);
    let before = &before[before.trim_end_matches(digits).len()..];
    let after = name[at + 3..].trim_start_matches(gap);
    let after = &after[..after.len() - after.trim_start_matches(digits).len()];
    let sane = |s: &str| {
        s.trim_matches('.')
            .parse()
            .ok()
            .filter(|bpm| (20.0..=400.0).contains(bpm))
    };
    sane(before).or_else(|| sane(after))
}
