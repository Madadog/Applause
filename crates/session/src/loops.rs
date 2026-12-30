//! **What the engine plays for a loop**, made from what the document says of
//! it.
//!
//! The document keeps a loop as it was recorded and how it has been changed
//! since. The engine wants one lap of every layer, ready to read. What is
//! between the two is here: reading a layer at its speed, and stretching one
//! that was played at another tempo.
//!
//! # A loop nobody touched is the same loop
//!
//! Every edit compiles the whole song again. A loop that comes out as it was is
//! handed over as the same `Arc`, which is how the audio thread knows to leave
//! it alone ([`applause_engine::looper::LoopPlan`]).
//!
//! # Stretched elsewhere
//!
//! Stretching a few seconds of audio takes longer than a frame, so it is done
//! on a thread of its own, one at a time, and the loop is played faster or
//! slower meanwhile: in time from the first beat and in tune a moment later.
//! What is wanted is asked afresh whenever one is finished, so dragging the
//! tempo does not leave a queue of tempos nobody stopped at.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

use applause_dsp::parts::read::SPAN;
use applause_engine::looper::{LoopAudio, LoopBody, LoopLayer, LoopNote, LoopPlan};
use applause_engine::{Source, StretchAlgo, Varispeed, Warp};
use applause_model::clip::{recount, AudioSource, Care};
use applause_model::ids::LoopId;
use applause_model::looper::{Layer, Loop, Material};
use applause_model::note::{Expr, Note};
use applause_model::Document;
use applause_plugin::NoteExpr;
use applause_time::{MusicalTime, TempoMap};

use crate::sources::SourcePark;

/// How many tempos of a song a loop is stretched for. In between two of them it
/// is played faster or slower.
const TEMPOS: usize = 8;

/// How much of the loop goes into the stretcher before and after the lap, so
/// that it has nothing to run up against at either end.
const AROUND: f64 = 0.1;

/// How often a note's bend is sampled, in beats.
const BEND_STEP: f64 = 1.0 / 64.0;

/// A stretched lap of a layer: which, and how much longer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    source: String,
    offset: u64,
    frames: u64,
    /// The frames it is to have.
    into: u64,
}

struct Job {
    key: Key,
    source: Arc<Source>,
}

struct Entry {
    item: Loop,
    /// What each layer was played from.
    made: Vec<Vec<LoopAudio>>,
    takes: Vec<u64>,
    plan: Arc<LoopPlan>,
}

#[derive(Default)]
pub(crate) struct LoopPark {
    plans: HashMap<LoopId, Entry>,
    stretched: HashMap<Key, Arc<Source>>,
    /// The recording a layer was made from, by its place in the loop: how the
    /// engine knows that what it is playing off the tape has arrived.
    takes: HashMap<(LoopId, usize), u64>,
    working: Option<(Key, Receiver<Arc<Source>>)>,
}

fn same(a: &LoopAudio, b: &LoopAudio) -> bool {
    Arc::ptr_eq(&a.source, &b.source)
        && (a.offset, a.frames) == (b.offset, b.frames)
        && a.natural == b.natural
}

/// How many samples of its source a layer is.
pub(crate) fn frames_of(layer: &Layer, rate: u32) -> u64 {
    match layer.material {
        Material::Audio { bpm, .. } => {
            (layer.made_len() * 60.0 / bpm * f64::from(rate)).round() as u64
        }
        Material::Notes(_) => 0,
    }
}

/// A layer of notes as the engine has them.
fn notes_of(notes: &[Note]) -> Vec<LoopNote> {
    let curve = |n: &Note| {
        let mut out = Vec::new();
        for which in Expr::ALL
            .into_iter()
            .filter(|w| !n.expression.get(*w).is_empty())
        {
            let kind = match which {
                Expr::Pitch => NoteExpr::Tuning,
                Expr::Modulation => NoteExpr::Modulation,
            };
            let mut last = None;
            let steps = (n.len.beats() / BEND_STEP).ceil() as usize;
            for at in (0..steps.max(1)).map(|i| i as f64 * BEND_STEP) {
                let value = n.expression.value(which, MusicalTime::from_beats(at));
                if last != Some(value) {
                    last = Some(value);
                    out.push((at, kind, value));
                }
            }
        }
        out
    };
    notes
        .iter()
        .map(|n| LoopNote {
            at: n.start.beats(),
            len: n.len.beats(),
            pitch: n.pitch,
            velocity: n.velocity,
            channel: n.expression.channel,
            curve: curve(n),
            mark: n.expression.mark.clone(),
            phrase: n.expression.phrase.map(|p| p.get()),
        })
        .collect()
}

/// The tempos a song is played at: the ones it is set to, and as many as there
/// is room for of those its ramps come through, evenly apart.
fn tempos(tempo: &TempoMap) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    let segments = tempo.segments();
    for seg in segments {
        if out.len() < TEMPOS && !out.contains(&seg.bpm) {
            out.push(seg.bpm);
        }
    }
    let pairs = segments.windows(2).filter(|w| w[0].ramp);
    let ramps: Vec<_> = pairs.map(|w| (w[0].bpm, w[1].bpm)).collect();
    let each = (TEMPOS - out.len()) / ramps.len().max(1);
    for (from, to) in ramps {
        let part = (to - from) / (each + 1) as f64;
        out.extend((1..=each).map(|k| from + part * k as f64));
    }
    out
}

impl LoopPark {
    /// Layer `index` of `id` is recording `take`.
    pub fn filed(&mut self, id: LoopId, index: usize, take: u64) {
        self.takes.insert((id, index), take);
    }

    pub fn recordings(&self) -> impl Iterator<Item = (LoopId, usize, u64)> + '_ {
        self.takes.iter().map(|((id, i), take)| (*id, *i, *take))
    }

    /// The audio is at another rate now.
    pub fn retune(&mut self) {
        self.plans.clear();
        self.stretched.clear();
        self.working = None;
    }

    pub fn plan(&self, id: LoopId) -> Option<Arc<LoopPlan>> {
        self.plans.get(&id).map(|e| Arc::clone(&e.plan))
    }

    /// Work out every loop in `document`, and start on what has to be
    /// stretched. `sources` has the audio already.
    pub fn prepare(&mut self, document: &Document, sources: &SourcePark, rate: u32) {
        let none = document.tracks.iter().all(|t| t.loops.is_empty());
        if none && self.plans.is_empty() {
            return;
        }
        let tempos = tempos(&document.tempo);
        let mut wanted: Vec<Job> = Vec::new();
        let mut used: HashSet<Key> = HashSet::new();
        let mut had = std::mem::take(&mut self.plans);
        for item in document.tracks.iter().flat_map(|t| &t.loops) {
            let made: Vec<Vec<LoopAudio>> = item
                .kept()
                .iter()
                .map(|l| {
                    let rates = (rate, document.rate(rate));
                    self.made(l, sources, &tempos, rates, &mut wanted, &mut used)
                })
                .collect();
            let takes: Vec<u64> = (0..item.kept().len())
                .map(|i| self.takes.get(&(item.id, i)).copied().unwrap_or(0))
                .collect();
            let entry = match had.remove(&item.id) {
                Some(e) if e.item == *item && e.takes == takes && all_same(&e.made, &made) => e,
                _ => Entry {
                    plan: plan(item, &made, &takes),
                    item: item.clone(),
                    made,
                    takes,
                },
            };
            self.plans.insert(item.id, entry);
        }
        self.stretched.retain(|k, _| used.contains(k));
        if self.working.is_none() {
            if let Some(job) = wanted.into_iter().next() {
                self.start(job, rate);
            }
        }
    }

    /// What a layer is played from: itself, and itself stretched for each tempo
    /// it was not played at.
    fn made(
        &self,
        layer: &Layer,
        sources: &SourcePark,
        tempos: &[f64],
        (rate, counted): (u32, u32),
        wanted: &mut Vec<Job>,
        used: &mut HashSet<Key>,
    ) -> Vec<LoopAudio> {
        let Material::Audio {
            source: name,
            offset_samples,
            ..
        } = &layer.material
        else {
            return Vec::new();
        };
        let frames = frames_of(layer, rate);
        let Some(source) = sources.peek(name).filter(|_| frames > 0) else {
            return Vec::new();
        };
        let offset = recount(*offset_samples as i64, counted, rate) as u64;
        let mut out = vec![LoopAudio {
            source: Arc::clone(&source),
            offset,
            frames,
            natural: frames as f64 / layer.speed,
        }];
        for bpm in tempos {
            // A lap at this tempo, and what would fill it at the layer's speed.
            let natural = layer.len.beats() * 60.0 / bpm * f64::from(rate);
            let into = (natural * layer.speed).round();
            let ratio = into / frames as f64;
            if (into - frames as f64).abs() <= 2.0 || !(0.25..=4.0).contains(&ratio) {
                continue;
            }
            let key = Key {
                source: format!("{name:?}"),
                offset,
                frames,
                into: into as u64,
            };
            used.insert(key.clone());
            match self.stretched.get(&key) {
                Some(done) => out.push(LoopAudio {
                    source: Arc::clone(done),
                    offset: 0,
                    frames: key.into,
                    natural,
                }),
                None if wanted.iter().any(|j| j.key == key) => {}
                None => wanted.push(Job {
                    key,
                    source: Arc::clone(&source),
                }),
            }
        }
        out
    }

    fn start(&mut self, job: Job, rate: u32) {
        let (tx, rx) = std::sync::mpsc::channel();
        let key = job.key.clone();
        let work = move || {
            let _ = tx.send(stretch(&job.source, &job.key, rate));
        };
        // No thread to be had, no stretch: it is played faster or slower.
        let named = std::thread::Builder::new().name("loop-stretch".into());
        if named.spawn(work).is_ok() {
            self.working = Some((key, rx));
        }
    }

    /// Whether a stretch has finished, in which case the song has to be
    /// [prepared](Self::prepare) again to use it.
    pub fn landed(&mut self) -> bool {
        let Some((key, rx)) = &self.working else {
            return false;
        };
        match rx.try_recv() {
            Ok(source) => {
                self.stretched.insert(key.clone(), source);
                self.working = None;
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.working = None;
                false
            }
        }
    }

    pub fn is_working(&self) -> bool {
        self.working.is_some()
    }
}

fn all_same(a: &[Vec<LoopAudio>], b: &[Vec<LoopAudio>]) -> bool {
    let each = |a: &Vec<LoopAudio>, b: &Vec<LoopAudio>| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
    };
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| each(a, b))
}

fn plan(item: &Loop, made: &[Vec<LoopAudio>], takes: &[u64]) -> Arc<LoopPlan> {
    let whole = item.len.beats();
    let layers = item.heard().into_iter().map(|(i, gain)| {
        let layer = &item.layers[i];
        let len = layer.len.beats();
        let body = match &layer.material {
            Material::Audio { .. } => LoopBody::Audio {
                made: made[i].clone().into(),
                reversed: layer.reversed,
            },
            Material::Notes(_) => LoopBody::notes(len, whole, &notes_of(&layer.notes())),
        };
        LoopLayer {
            take: takes[i],
            len,
            gain,
            body,
        }
    });
    let gain = 10f32.powf(item.gain_db / 20.0);
    LoopPlan::new(item.id.get(), whole, gain, layers.collect())
}

/// One lap of `source`, stretched round: what comes before its top is its own
/// end, and the other way about.
fn stretch(source: &Source, key: &Key, rate: u32) -> Arc<Source> {
    let around = ((AROUND * f64::from(rate)) as u64).min(key.frames) as i64;
    let ratio = key.into as f64 / key.frames as f64;
    let lap = |c: usize| -> Vec<f32> {
        let samples = source.channel(c);
        let read = |i: i64| {
            let at = key.offset + i.rem_euclid(key.frames as i64) as u64;
            samples.get(at as usize).copied().unwrap_or(0.0)
        };
        (-around..key.frames as i64 + around).map(read).collect()
    };
    let fed = Source::new((0..source.channels()).map(lap).collect());
    let warp = Warp {
        stretch: ratio,
        pitch_semitones: 0.0,
    };
    let out = fed.warped(warp, (StretchAlgo::Wsola, Care::Best), rate as f32);
    let from = (around as f64 * ratio).round() as usize;
    let cut = |c: usize| -> Vec<f32> {
        let samples = out.channel(c);
        (from..from + key.into as usize)
            .map(|i| samples.get(i).copied().unwrap_or(0.0))
            .collect()
    };
    Source::new((0..out.channels()).map(cut).collect())
}

/// One lap of `item` at `bpm` as it is heard, with `levels` for its layers
/// ([`Loop::heard`]) and their offsets counted at `rate`, for a clip of it on the timeline. `None` if there is
/// nothing to hear, or it is not here.
pub(crate) fn mix_down(
    item: &Loop,
    levels: &[(usize, f32)],
    sources: &SourcePark,
    bpm: f64,
    rate: u32,
) -> Option<Vec<Vec<f32>>> {
    let per = 60.0 / bpm * f64::from(rate);
    let frames = (item.len.beats() * per).round().max(1.0) as usize;
    let (mut l, mut r) = (vec![0.0f32; frames], vec![0.0f32; frames]);
    let (mut any, mut wide) = (false, false);
    let gain = 10f32.powf(item.gain_db / 20.0);
    for &(i, level) in levels {
        let layer = &item.layers[i];
        let Some(source) = layer.source().and_then(|s| sources.peek(s)) else {
            continue;
        };
        let Material::Audio { offset_samples, .. } = layer.material else {
            continue;
        };
        let had = frames_of(layer, rate).max(1);
        let lap = (layer.len.beats() * per).round().max(1.0);
        // As the engine would have it: stretched to the tempo, and then read at
        // the layer's speed.
        let into = (lap * layer.speed).round().max(1.0) as u64;
        let (source, offset, had) = match into.abs_diff(had) <= 2 {
            true => (source, offset_samples, had),
            false => {
                let key = Key {
                    source: String::new(),
                    offset: offset_samples,
                    frames: had,
                    into,
                };
                (stretch(&source, &key, rate), 0, into)
            }
        };
        let pace = match (lap - had as f64).abs() <= 2.0 {
            true => 1.0,
            false => had as f64 / lap,
        };
        (any, wide) = (true, wide || source.channels() > 1);
        let (g, varispeed) = (level * gain, Varispeed::new(pace, Care::Best));
        let mut between = [[0.0; SPAN]; 2];
        for f in 0..frames {
            let mut at = (f as f64 % lap) * pace;
            if layer.reversed {
                at = (had as f64 - 1.0 - at).max(0.0);
            }
            let (a, b) = match at.fract() == 0.0 {
                true => source.frame(offset as usize + at as usize),
                false => {
                    varispeed.frames(&source, 1, |_| offset as f64 + at, &mut between);
                    (between[0][0], between[1][0])
                }
            };
            l[f] += a * g;
            r[f] += b * g;
        }
    }
    any.then(|| match wide {
        true => vec![l, r],
        false => vec![l],
    })
}

/// Whether a lap of `item` is one stretch of one recording, untouched, so that
/// a clip can be it and nothing has to be made.
pub(crate) fn plain(
    item: &Loop,
    levels: &[(usize, f32)],
    bpm: f64,
) -> Option<(AudioSource, u64, f32)> {
    let [(i, level)] = levels else { return None };
    let layer = &item.layers[*i];
    let Material::Audio {
        source,
        offset_samples,
        bpm: made_at,
    } = &layer.material
    else {
        return None;
    };
    let as_it_was = layer.speed == 1.0
        && !layer.reversed
        && layer.len == item.len
        && (made_at / bpm - 1.0).abs() < 1e-5;
    as_it_was.then(|| {
        let db = 20.0 * level.max(1e-6).log10() + item.gain_db;
        (source.clone(), *offset_samples, db)
    })
}
