//! **Writing the song to a file while the window goes on being drawn**: how far
//! it is can be seen, and it can be called off.
//!
//! It is the render a [`bounce`](Session::bounce) makes, by the same engine, on
//! a thread that has borrowed it as [`song_preview`](super::song_preview) does.
//! Nothing is heard meanwhile. Whoever needs the engine before it is done calls
//! the export off ([`Session::want_engine`]), so a client that shows one should
//! not let anybody do anything else until it is over.
//!
//! What is written goes to a file of another name until all of it is there
//! ([`applause_audio_file::SoundWriter`]), so one that is called off leaves what
//! was there before.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use applause_audio_file::{resample, About, Format, SoundWriter};
use applause_dsp::LoudnessMeter;
use applause_engine::{NodeId, Offline, ProbePoint, Tap};
use applause_model::transport::TransientCommand;
use applause_plugin::TakesState;
use applause_time::MusicalTime;

use crate::audio::EngineCell;

use super::daw_project::plain_name;
use super::{back_to_live, ready, settle_for_offline, stem_name, Session};

/// How loud a file is to be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HowLoud {
    /// As the mix is.
    AsItIs,
    /// Its highest peak at so many dB.
    Peak(f32),
    /// So many LUFS all in all, but no peak over [`CEILING`]: where that would
    /// be, it is as loud as it can be without. Nothing is squashed.
    Loudness(f32),
}

/// The highest a peak gets from [`HowLoud::Loudness`], in dB: under full scale by
/// what packing a file small may add to it.
pub const CEILING: f32 = -1.0;

/// Seconds after the end that a song is given to die away in.
const RING_OUT: u64 = 30;
/// It has once it has been under this for a while: −80 dBFS.
const GONE: f32 = 1e-4;

/// What is to be written, and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    pub from: MusicalTime,
    pub until: MusicalTime,
    /// The file, or where there are several the folder.
    pub to: PathBuf,
    pub each_track: bool,
    /// The mix cut into a file from each of these: what it is called, and where it begins. One
    /// goes on until the next, so that, played in a row, they are the mix without a gap. None
    /// is one file.
    pub sections: Vec<(String, MusicalTime)>,
    /// Or a file from each of these, wherever they are.
    pub sounds: Vec<OneSound>,
    pub format: Format,
    /// The project's, if it is not said. Of the mix only, as are the next two.
    pub rate: Option<u32>,
    pub level: HowLoud,
    /// Where there are several files, each is turned up by itself. Otherwise all by the same.
    pub level_each: bool,
    /// One channel, both sides together. Not for an MP3, which has two here.
    pub mono: bool,
    /// Go on after the end until it has died away.
    pub ring_out: bool,
    /// What the file says it is. Of several, the title is the track's or the section's name,
    /// and a section has its number.
    pub about: About,
}

/// One of several sounds that lie in a project, each to be a file.
#[derive(Clone, Debug, PartialEq)]
pub struct OneSound {
    /// What the file is called. Those of one name get a number each.
    pub name: String,
    pub from: MusicalTime,
    /// Where the last of its clips ends. With [`Export::ring_out`] the file is as long as it
    /// is heard instead: less where that ends in silence, and more where it rings on.
    pub until: MusicalTime,
    /// Where the next begins, which it never goes into.
    pub next: Option<MusicalTime>,
}

/// What came of one.
#[derive(Clone, Debug, PartialEq)]
pub struct Exported {
    pub paths: Vec<PathBuf>,
    pub seconds: f64,
    pub bytes: u64,
    /// Of the mix: how loud it is as written, in LUFS, and its highest peak in
    /// dB.
    pub measured: Option<(f32, f32)>,
    /// The same of every file, and its seconds, where the mix was cut into several.
    pub each: Vec<Measured>,
    /// How many dB it was turned up by.
    pub gain: f32,
    /// It would have been louder, but for its peaks.
    pub held_back: bool,
}

/// One of several files the mix was cut into.
#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    pub name: String,
    pub seconds: f64,
    /// In LUFS.
    pub loud: f32,
    /// In dB.
    pub peak: f32,
    /// How many dB it was turned up by, and whether its peaks kept it from more.
    pub gain: f32,
    pub held_back: bool,
}

/// How far an export is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    /// From 0 to 1.
    pub part: f32,
    /// There is nothing left to render, only to write.
    pub writing: bool,
}

type Result<T> = std::result::Result<T, String>;

/// One under way.
pub(super) struct Exporting {
    stop: Arc<AtomicBool>,
    /// Frames rendered, and of how many.
    done: Arc<AtomicU64>,
    of: u64,
    made: Arc<Mutex<Option<Result<Exported>>>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Exporting {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

const CALLED_OFF: &str = "the export was called off";

impl Session {
    /// Begin to write what `export` says. [`exporting`](Self::exporting) says
    /// how far it is and [`take_exported`](Self::take_exported) what came of it.
    /// The song stops if it plays.
    pub fn begin_export(&mut self, export: Export) -> Result<()> {
        if self.exporting.is_some() {
            return Err("an export is under way already".into());
        }
        if export.until <= export.from {
            return Err("there is nothing to export yet".into());
        }
        if export.each_track && matches!(export.format, Format::Mp3(_) | Format::Opus(_)) {
            return Err("a file from each track is a WAV or a FLAC".into());
        }
        if self.transient.playing {
            self.transport(TransientCommand::Stop);
        }
        self.finish_recording();
        self.want_engine();
        self.plugins.exporting = true;
        self.sources.settle_warps(self.history.document());
        self.publish();
        self.catch_up();
        if let Some(why) = self.plugins.unfit() {
            self.after_writing();
            return Err(why);
        }

        let rate = self.cfg.sample_rate as u32;
        let (from, until) = (self.samples(export.from), self.samples(export.until));
        let stems: Vec<(NodeId, PathBuf, String)> = match export.each_track {
            false => Vec::new(),
            true => {
                let tracks = self.history.document().tracks.iter().enumerate();
                let ending = export.format.ending();
                let named = |(i, t): (usize, &applause_model::track::Track)| {
                    let name = stem_name(i, &t.name);
                    let path = export.to.join(name).with_extension(ending);
                    (NodeId(t.id.get()), path, t.name.to_string())
                };
                tracks.filter(|(_, t)| t.in_song()).map(named).collect()
            }
        };
        let work = Work {
            cell: Arc::clone(&self.cell),
            desks: self.plugins.desks(),
            // Whole blocks, so the pieces add up to the render one would be.
            chunk: (self.cfg.max_block * (24_000 / self.cfg.max_block.max(1)).max(1)) as u64,
            late: self.arrival.into(),
            stop: Arc::new(AtomicBool::new(false)),
            done: Arc::new(AtomicU64::new(0)),
            cuts: match export.sounds.is_empty() {
                true => (export.sections.iter().enumerate())
                    .map(|(i, (name, at))| Cut {
                        path: in_folder(&export, &stem_name(i, name).trim_end_matches(".wav")),
                        title: name.clone(),
                        from: self.samples(*at).clamp(from, until) - from,
                        to: None,
                        next: None,
                    })
                    .collect(),
                false => (export.sounds.iter().zip(told_apart(export.sounds.iter().map(|s| &*s.name))))
                    .map(|(s, name)| Cut {
                        path: in_folder(&export, &name),
                        title: name,
                        from: self.samples(s.from).clamp(from, until) - from,
                        to: Some(self.samples(s.until).clamp(from, until) - from),
                        next: s.next.map(|at| self.samples(at).max(from) - from),
                    })
                    .collect(),
            },
            from,
            len: until - from,
            rate,
            stems,
            export,
        };
        let made = Arc::new(Mutex::new(None));
        let (stop, done) = (Arc::clone(&work.stop), Arc::clone(&work.done));
        let of = work.len + work.late;
        let thread = {
            let made = Arc::clone(&made);
            let begun = std::thread::Builder::new()
                .name("applause-export".into())
                .spawn(move || {
                    let came = work.run();
                    *made.lock().unwrap_or_else(|e| e.into_inner()) = Some(came);
                });
            match begun {
                Ok(thread) => thread,
                Err(e) => {
                    self.after_writing();
                    return Err(format!("could not begin to export: {e}"));
                }
            }
        };
        self.exporting = Some(Exporting {
            stop,
            done,
            of: of.max(1),
            made,
            thread: Some(thread),
        });
        Ok(())
    }

    /// How far the export that is under way is.
    pub fn exporting(&self) -> Option<Progress> {
        self.exporting.as_ref().map(|e| {
            let part = e.done.load(Relaxed) as f32 / e.of as f32;
            Progress {
                part: part.min(1.0),
                writing: part >= 1.0,
            }
        })
    }

    /// What came of an export that is over, once.
    pub fn take_exported(&mut self) -> Option<Result<Exported>> {
        let over = |e: &Exporting| e.thread.as_ref().is_none_or(|t| t.is_finished());
        if !self.exporting.as_ref().is_some_and(over) {
            return None;
        }
        self.close_export()
    }

    /// Wait for it, for a client with nothing else to do.
    pub fn finish_export(&mut self) -> Option<Result<Exported>> {
        self.exporting.as_mut()?.thread.take().map(|t| t.join());
        self.close_export()
    }

    fn close_export(&mut self) -> Option<Result<Exported>> {
        let export = self.exporting.take()?;
        let made = export.made.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(export);
        self.after_writing();
        // A thread that fell over left nothing.
        Some(made.unwrap_or_else(|| Err("the export failed".into())))
    }

    /// Call it off. What was there before is there still.
    pub fn cancel_export(&mut self) {
        if self.exporting.take().is_some() {
            self.after_writing();
        }
    }
}

/// A part of the mix that is a file.
struct Cut {
    path: PathBuf,
    title: String,
    /// In frames from where the mix begins. Without an end it goes on until the next.
    from: u64,
    to: Option<u64>,
    next: Option<u64>,
}

fn in_folder(export: &Export, name: &str) -> PathBuf {
    // Not `with_extension`, which takes what is after a full stop in the name away.
    export.to.join(format!("{name}.{}", export.format.ending()))
}

/// These names as files can have them, and those that there are more of with a number each, in
/// the order they come.
fn told_apart<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let plain: Vec<String> = names.map(plain_name).collect();
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    for (i, name) in plain.iter().enumerate() {
        let of = plain.iter().filter(|n| same(n, name)).count();
        let nth = plain[..i].iter().filter(|n| same(n, name)).count() + 1;
        let mut said = if of > 1 { format!("{name}_{nth:02}") } else { name.clone() };
        // Somebody may have called one that already.
        while out.iter().any(|o| same(o, &said)) {
            said.push('_');
        }
        out.push(said);
    }
    out
}

/// What the thread has with it.
struct Work {
    cell: Arc<EngineCell>,
    desks: Vec<Arc<dyn TakesState>>,
    chunk: u64,
    late: u64,
    stop: Arc<AtomicBool>,
    done: Arc<AtomicU64>,
    from: u64,
    len: u64,
    rate: u32,
    stems: Vec<(NodeId, PathBuf, String)>,
    /// A file from each section or each sound.
    cuts: Vec<Cut>,
    export: Export,
}

impl Work {
    fn going(&self) -> Result<()> {
        match self.stop.load(Relaxed) {
            true => Err(CALLED_OFF.into()),
            false => Ok(()),
        }
    }

    fn run(&self) -> Result<Exported> {
        self.wait_for_voices()?;
        let mut engine = self.cell.take();
        // Called off between the beginning of this thread and here, so that
        // somebody else has been at it.
        self.going()?;
        let live = settle_for_offline(&mut engine, self.from);
        let stems = match self.export.each_track {
            true => {
                let program = engine.program();
                let late = |(node, ..): &(NodeId, PathBuf, String)| {
                    let late = program.lateness(ProbePoint::Output(*node)).unwrap_or(0);
                    u64::from(late)
                };
                Some(self.stems.iter().map(late).collect::<Vec<u64>>())
            }
            false => None,
        };
        let mut keep_up = || ready::catch_up(&self.desks, ready::PATIENCE);
        let mut run = engine.offline(self.from);
        run.after_each_block(&mut keep_up);
        let came = match &stems {
            Some(late) => self.each(&mut run, late),
            None => self.mix(&mut run),
        };
        drop(run);
        back_to_live(&mut engine, live);
        // Given back before anything is packed, which can take a while.
        drop(engine);
        came.and_then(|made| made.write(self))
    }

    fn wait_for_voices(&self) -> Result<()> {
        let (mut since, mut last) = (Instant::now(), usize::MAX);
        loop {
            self.going()?;
            let left = self.desks.iter().map(|d| d.waiting()).sum();
            match left {
                0 => return Ok(()),
                _ if left != last => (since, last) = (Instant::now(), left),
                _ if since.elapsed() > ready::PATIENCE => {
                    return Err("a voice never got ready, and would be silent".into())
                }
                _ => {}
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    /// The mix. Written as it comes where nothing has to be known of all of it
    /// first.
    fn mix(&self, run: &mut Offline<'_>) -> Result<Made> {
        let to = &self.export;
        let rate = to.format.rate(to.rate.unwrap_or(self.rate));
        let whole = self.cuts.is_empty();
        let straight = whole && !self.mono() && to.level == HowLoud::AsItIs && rate == self.rate;
        let mut file = match straight {
            true => Some(self.create(&to.to, rate, &to.about.title, None)?),
            false => None,
        };
        let mut heard = Heard::new(self.rate);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        let (mut skip, mut left) = (self.late as usize, self.len);
        let quiet_for = u64::from(self.rate) / 2;
        let most = if to.ring_out {
            RING_OUT * u64::from(self.rate)
        } else {
            0
        };
        // How long it has gone on after the end, and been quiet for.
        let (mut after, mut quiet, mut frames) = (0u64, 0u64, 0u64);
        while left > 0 || (after < most && quiet < quiet_for) {
            self.going()?;
            let at = l.len();
            run.render(self.chunk, &mut l, &mut r);
            let late = skip.min(l.len() - at);
            skip -= late;
            l.drain(at..at + late);
            r.drain(at..at + late);
            let mut new = (l.len() - at) as u64;
            if new >= left {
                // The end is in this piece.
                let over = new - left;
                match to.ring_out {
                    true => {
                        let tail = l.len() - over as usize;
                        for i in tail..l.len() {
                            let loud = l[i].abs().max(r[i].abs()) > GONE;
                            quiet = if loud { 0 } else { quiet + 1 };
                        }
                        after += over;
                    }
                    false => {
                        l.truncate(at + left as usize);
                        r.truncate(at + left as usize);
                        new = left;
                    }
                }
                left = 0;
            } else {
                left -= new;
            }
            frames += new;
            heard.push(&l[at..], &r[at..]);
            if let Some(file) = &mut file {
                file.write(&[&l, &r]).map_err(|e| self.unwritten(e))?;
                l.clear();
                r.clear();
            }
            self.done.fetch_add(self.chunk, Relaxed);
        }
        Ok(match file {
            Some(file) => Made::Written {
                files: vec![(file, to.to.clone())],
                frames,
                measured: Some(heard.said()),
            },
            None => Made::Held { l, r, rate, heard },
        })
    }

    /// What each track puts out, each beginning where the song does.
    fn each(&self, run: &mut Offline<'_>, late: &[u64]) -> Result<Made> {
        let mut files = self
            .stems
            .iter()
            .map(|(_, path, name)| Ok((self.create(path, self.rate, name, None)?, path.clone())))
            .collect::<Result<Vec<_>>>()?;
        let nodes: Vec<NodeId> = self.stems.iter().map(|(node, ..)| *node).collect();
        run.capture(Tap::PostFader, &nodes);
        let total = self.len + late.iter().max().copied().unwrap_or(0);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        let mut at = 0;
        while at < total {
            self.going()?;
            let n = self.chunk.min(total - at);
            run.render(n, &mut l, &mut r);
            l.clear();
            r.clear();
            for ((c, (file, _)), late) in run.captures().iter_mut().zip(&mut files).zip(late) {
                let within = |t: u64| (t.clamp(at, at + n) - at) as usize;
                let ours = within(*late)..within(late + self.len);
                file.write(&[&c.l[ours.clone()], &c.r[ours]])
                    .map_err(|e| self.unwritten(e))?;
                c.l.clear();
                c.r.clear();
            }
            at += n;
            self.done.fetch_add(n, Relaxed);
        }
        Ok(Made::Written {
            files,
            frames: self.len,
            measured: None,
        })
    }

    /// The files the mix goes into, and the part of these frames at `rate` that is in each.
    /// One with nothing in it is left out.
    fn pieces(&self, rate: u32, l: &[f32], r: &[f32]) -> Vec<(&PathBuf, &str, std::ops::Range<usize>)> {
        let len = l.len();
        if self.cuts.is_empty() {
            return vec![(&self.export.to, self.export.about.title.as_str(), 0..len)];
        }
        let at = |t: u64| ((t as f64 * f64::from(rate) / f64::from(self.rate)).round() as usize).min(len);
        let pieces = self.cuts.iter().enumerate().map(|(i, cut)| {
            let end = match cut.to {
                None => self.cuts.get(i + 1).map_or(len, |next| at(next.from)),
                Some(to) if !self.export.ring_out => at(to),
                Some(to) => {
                    let (from, to) = (at(cut.from), at(to));
                    let free = cut.next.map_or(len, at).max(to);
                    match rings_for(&l[to..free], &r[to..free], rate) {
                        // It was over before its clips were.
                        0 => {
                            let heard = |i: &usize| l[*i].abs().max(r[*i].abs()) > GONE;
                            (from..to).rev().find(heard).map_or(to, |i| i + 1)
                        }
                        more => to + more,
                    }
                }
            };
            (&cut.path, cut.title.as_str(), at(cut.from)..end)
        });
        pieces.filter(|(.., piece)| !piece.is_empty()).collect()
    }

    fn mono(&self) -> bool {
        self.export.mono && !matches!(self.export.format, Format::Mp3(_))
    }

    fn create(&self, path: &Path, rate: u32, title: &str, number: Option<(u32, u32)>) -> Result<SoundWriter> {
        let about = About {
            title: title.into(),
            number,
            ..self.export.about.clone()
        };
        let channels = if self.mono() { 1 } else { 2 };
        SoundWriter::create_about(path, channels, rate, self.export.format, about)
            .map_err(|e| self.unwritten(e))
    }

    fn unwritten(&self, e: std::io::Error) -> String {
        format!("could not write {}: {e}", self.export.to.display())
    }
}

/// What a render left to be done once the engine has been given back.
enum Made {
    Written {
        files: Vec<(SoundWriter, PathBuf)>,
        frames: u64,
        measured: Option<(f32, f32)>,
    },
    Held {
        l: Vec<f32>,
        r: Vec<f32>,
        rate: u32,
        heard: Heard,
    },
}

impl Made {
    fn write(self, work: &Work) -> Result<Exported> {
        work.going()?;
        let mut each = Vec::new();
        let (files, frames, rate, measured, gain, held_back) = match self {
            Made::Written {
                files,
                frames,
                measured,
            } => (files, frames, work.rate, measured, 0.0, false),
            Made::Held {
                mut l,
                mut r,
                rate,
                heard,
            } => {
                if rate != work.rate {
                    l = resample(&l, work.rate, rate);
                    r = resample(&r, work.rate, rate);
                }
                work.going()?;
                let mono = work.mono();
                if mono {
                    for (l, r) in l.iter_mut().zip(&mut r) {
                        *l = (*l + *r) * 0.5;
                        *r = *l;
                    }
                }
                let to = &work.export;
                let several = !work.cuts.is_empty();
                let apart = several && to.level_each;
                let (loud, _) = match mono || !to.sounds.is_empty() {
                    // Not what went by: another sum, or not all that is between them.
                    true => {
                        let mut heard = Heard::new(rate);
                        work.pieces(rate, &l, &r).into_iter().for_each(|(.., p)| heard.push(&l[p.clone()], &r[p]));
                        heard.said()
                    }
                    false => heard.said(),
                };
                let peak = decibels(between(&l).max(between(&r)));
                let (gain, held_back) = match apart {
                    true => (0.0, false),
                    false => turned_up(to.level, loud, peak),
                };
                let by = 10f32.powf(gain / 20.0);
                l.iter_mut().chain(&mut r).for_each(|s| *s *= by);
                let mut files = Vec::new();
                let pieces: Vec<_> = work.pieces(rate, &l, &r);
                let of = pieces.len() as u32;
                for (n, (path, title, piece)) in (1..).zip(pieces) {
                    // Sounds are no songs of a record.
                    let number = (several && to.sounds.is_empty()).then_some((n, of));
                    let mut file = work.create(path, rate, title, number)?;
                    let (mut l, mut r) = (l[piece.clone()].to_vec(), r[piece.clone()].to_vec());
                    if !to.sounds.is_empty() {
                        soften(&mut l, rate);
                        soften(&mut r, rate);
                    }
                    if several {
                        let mut heard = Heard::new(rate);
                        // Loudness is measured over stretches longer than most sounds: such a
                        // one is heard several times.
                        for _ in 0..(rate as usize * 2 / l.len().max(1)).clamp(1, 100) {
                            heard.push(&l, &r);
                        }
                        let (loud, peak) = (heard.said().0, decibels(between(&l).max(between(&r))));
                        let (own, held_back) = match apart {
                            true => turned_up(to.level, loud, peak),
                            false => (gain, held_back),
                        };
                        if apart {
                            let by = 10f32.powf(own / 20.0);
                            l.iter_mut().chain(&mut r).for_each(|s| *s *= by);
                        }
                        let on = if apart { own } else { 0.0 };
                        each.push(Measured {
                            name: title.into(),
                            seconds: l.len() as f64 / f64::from(rate),
                            loud: loud + on,
                            peak: peak + on,
                            gain: own,
                            held_back,
                        });
                    }
                    // A second at a time, as packing it takes longer than rendering it may have.
                    let second = rate as usize;
                    for (l, r) in l.chunks(second).zip(r.chunks(second)) {
                        work.going()?;
                        let sides: &[&[f32]] = if mono { &[l] } else { &[l, r] };
                        file.write(sides).map_err(|e| work.unwritten(e))?;
                    }
                    files.push((file, path.clone()));
                }
                let (loud, peak, held_back) = match apart {
                    false => (loud, peak, held_back),
                    // Of all of them the loudest, and the highest.
                    true => (
                        each.iter().map(|m| m.loud).fold(-70.0, f32::max),
                        each.iter().map(|m| m.peak).fold(-200.0, f32::max),
                        each.iter().any(|m| m.held_back),
                    ),
                };
                let said = Some((loud + gain, peak + gain));
                let frames = match to.sounds.is_empty() {
                    true => l.len() as u64,
                    false => (each.iter().map(|m| m.seconds).sum::<f64>() * f64::from(rate)).round() as u64,
                };
                (files, frames, rate, said, gain, held_back)
            }
        };
        let mut paths = Vec::new();
        let mut bytes = 0;
        for (file, path) in files {
            work.going()?;
            file.finish().map_err(|e| work.unwritten(e))?;
            bytes += std::fs::metadata(&path).map_or(0, |m| m.len());
            paths.push(path);
        }
        Ok(Exported {
            paths,
            seconds: frames as f64 / f64::from(rate),
            bytes,
            measured,
            each,
            gain,
            held_back,
        })
    }
}

/// By how many dB what is `loud` LUFS with a peak of `peak` dB is turned up, and
/// whether its peaks were in the way of more. Silence stays as it is.
fn turned_up(level: HowLoud, loud: f32, peak: f32) -> (f32, bool) {
    if peak < -90.0 {
        return (0.0, false);
    }
    match level {
        HowLoud::AsItIs => (0.0, false),
        HowLoud::Peak(to) => (to - peak, false),
        // Too short or too quiet to be said how loud it is.
        HowLoud::Loudness(_) if loud <= -69.9 => (0.0, false),
        HowLoud::Loudness(to) => {
            let (want, room) = (to - loud, CEILING - peak);
            (want.min(room), want > room + 0.05)
        }
    }
}

fn decibels(x: f32) -> f32 {
    20.0 * x.max(1e-10).log10()
}

/// For how many frames something goes on until it has died away. `l` and `r` begin where it
/// should be over.
fn rings_for(l: &[f32], r: &[f32], rate: u32) -> usize {
    let (mut last, quiet) = (0, rate as usize / 2);
    for (i, (l, r)) in l.iter().zip(r).enumerate() {
        if l.abs().max(r.abs()) > GONE {
            last = i + 1;
        } else if i - last > quiet {
            break;
        }
    }
    last
}

/// A sound that ends in the middle of something does so over three milliseconds.
fn soften(s: &mut [f32], rate: u32) {
    let over = (rate as usize * 3 / 1000).min(s.len() / 2);
    let from = s.len() - over;
    for (i, s) in s[from..].iter_mut().enumerate() {
        *s *= 1.0 - (i + 1) as f32 / over as f32;
    }
}

/// What is measured of a mix as it goes by.
pub(super) struct Heard {
    meter: LoudnessMeter,
    peak: f32,
}

impl Heard {
    pub(super) fn new(rate: u32) -> Self {
        let mut meter = LoudnessMeter::new();
        meter.prepare(rate as f32);
        Self { meter, peak: 0.0 }
    }

    pub(super) fn push(&mut self, l: &[f32], r: &[f32]) {
        for (l, r) in l.iter().zip(r) {
            self.meter.push(*l, *r);
            self.peak = self.peak.max(l.abs()).max(r.abs());
        }
    }

    pub(super) fn said(&self) -> (f32, f32) {
        (self.meter.lufs_integrated(), decibels(self.peak))
    }
}

/// The highest that a line through these samples goes, which can be between two
/// of them: looked for at four places a sample.
fn between(s: &[f32]) -> f32 {
    const REACH: usize = 8;
    let taps: Vec<[f32; 2 * REACH]> = (1..4)
        .map(|q| {
            let t = q as f32 / 4.0;
            let mut tap = std::array::from_fn(|i| {
                let x = i as f32 - (REACH as f32 - 1.0) - t;
                let sinc = (std::f32::consts::PI * x).sin() / (std::f32::consts::PI * x);
                let window = (std::f32::consts::FRAC_PI_2 * x / REACH as f32)
                    .cos()
                    .powi(2);
                sinc * window
            });
            let sum: f32 = tap.iter().sum();
            tap.iter_mut().for_each(|w| *w /= sum);
            tap
        })
        .collect();
    let mut most = s.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let top = most;
    for w in s.windows(2 * REACH) {
        // Nothing gets far over samples that are themselves low.
        if w[REACH - 1].abs().max(w[REACH].abs()) < 0.4 * top {
            continue;
        }
        for tap in &taps {
            let at: f32 = w.iter().zip(tap).map(|(s, t)| s * t).sum();
            most = most.max(at.abs());
        }
    }
    most
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peak_between_two_samples_is_found() {
        // A quarter of the rate, sampled on either side of its top.
        let s: Vec<f32> = (0..400)
            .map(|i| (std::f32::consts::FRAC_PI_2 * i as f32 + std::f32::consts::FRAC_PI_4).sin())
            .collect();
        assert!((s.iter().fold(0.0f32, |m, s| m.max(s.abs())) - 0.707).abs() < 1e-3);
        assert!((between(&s) - 1.0).abs() < 0.02, "{}", between(&s));
    }

    #[test]
    fn it_is_turned_up_as_far_as_its_peaks_let_it() {
        assert_eq!(
            turned_up(HowLoud::Loudness(-14.0), -20.0, -12.0),
            (6.0, false)
        );
        assert_eq!(
            turned_up(HowLoud::Loudness(-14.0), -20.0, -3.0),
            (2.0, true)
        );
        assert_eq!(
            turned_up(HowLoud::Loudness(-14.0), -9.0, -0.1),
            (-5.0, false)
        );
        assert_eq!(turned_up(HowLoud::Peak(-1.0), -20.0, -7.0), (6.0, false));
        assert_eq!(turned_up(HowLoud::Peak(-1.0), -70.0, -200.0), (0.0, false));
    }
}
