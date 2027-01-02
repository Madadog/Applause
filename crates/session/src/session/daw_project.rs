//! **Whole songs to and from other programs**: the files of a `.dawproject`, and the sound
//! in it. What is written in it is [`crate::interchange`]'s.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use applause_audio_file::{read_channels, write_f32, WavWriter};
use applause_engine::{NodeId, Source, Tap};
use applause_model::clip::{AudioClip, AudioSource};
use applause_model::document::Event;
use applause_model::ids::TrackId;
use applause_model::marker::MarkerCommand;
use applause_model::plugin::{PluginCommand, PluginInstance, PluginSlot};
use applause_model::routing::{Route, RoutingCommand};
use applause_model::tempo::TempoCommand;
use applause_model::track::{Track, TrackCommand};
use applause_model::{Command, Document};
use applause_plugin::PluginRef;
use applause_time::{MusicalTime, TempoMap};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::{Session, FREEZE_TAIL_MOST, FREEZE_TAIL_SECONDS, SILENT};
use crate::interchange::read::{self, Named, Outside};
use crate::interchange::write::{self, Media, Plan};
use crate::interchange::{presets, xml::Element};

/// The largest text and the largest plugin state that is read.
const MOST_TEXT: u64 = 512 << 20;

/// What came of a song from another program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brought {
    pub tracks: usize,
    /// What could not be had: plugins that are not installed, recordings that are not there.
    pub missing: Vec<String>,
}

/// A folder that goes when this does.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    /// One beside `path`, which is where there has to be room for it anyway.
    fn beside(path: &Path) -> std::io::Result<Folder> {
        static NTH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nth = NTH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".part-{}-{nth}", std::process::id()));
        let folder = Folder(name.into());
        std::fs::create_dir_all(&folder.0)?;
        Ok(folder)
    }
}

/// What goes into the archive, by the name it has there.
type Files = Vec<(String, Kept)>;

enum Kept {
    Here(Vec<u8>),
    At(PathBuf),
}

/// Something a file can be called, out of a name.
pub(super) fn plain_name(name: &str) -> String {
    let fine = |c: char| c.is_alphanumeric() || " -_".contains(c);
    let name: String = name.chars().map(|c| if fine(c) { c } else { '_' }).take(60).collect();
    match name.trim() {
        "" => "Sound".into(),
        name => name.into(),
    }
}

impl Session {
    /// Write the song for another program to open, as a `.dawproject`, and say what of it
    /// stays behind. What only this program can play goes as the sound of it: see
    /// [`crate::interchange`].
    pub fn export_daw_project(&mut self, path: &Path) -> Result<Vec<String>, String> {
        let wrong = |e: std::io::Error| format!("could not write {}: {e}", path.display());
        self.capture_plugins();
        let doc = crate::moved::moved(self.history.document(), &mut Default::default());
        let doc = doc.into_owned();
        let folder = Folder::beside(path).map_err(wrong)?;
        let mut files: Files = Vec::new();
        let mut plan = Plan { rate: doc.rate(self.cfg.sample_rate as u32), ..Plan::default() };
        let mut said = write::stays_here(&doc);
        self.recordings_out(&doc, &folder.0, &mut plan, &mut files, &mut said)?;
        self.plugins_out(&doc, &mut plan, &mut files);
        self.printed_out(&doc, &folder.0, &mut plan, &mut files)?;
        let title = path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into());
        let text = write::project(&doc, &plan).into_bytes();
        files.insert(0, ("project.xml".into(), Kept::Here(text)));
        let about = write::metadata(&title, &doc.words).into_bytes();
        files.insert(0, ("metadata.xml".into(), Kept::Here(about)));
        // Whole, or what was there before.
        let whole = folder.0.join("whole");
        pack(&whole, files).map_err(wrong)?;
        std::fs::rename(&whole, path).map_err(wrong)?;
        Ok(said)
    }

    /// The recordings the clips play: as they are, or what is heard of a clip.
    fn recordings_out(
        &mut self,
        doc: &Document,
        folder: &Path,
        plan: &mut Plan,
        files: &mut Files,
        said: &mut Vec<String>,
    ) -> Result<(), String> {
        // What is the same but for where it is, is there once.
        let mut heard: HashMap<String, Media> = HashMap::new();
        for t in write::rows(doc) {
            for c in t.audio_clips.iter().filter(|c| c.len > MusicalTime::ZERO) {
                let number = files.len() + 1;
                let name = match (&c.name, &c.source) {
                    (Some(name), _) => name.clone(),
                    (None, AudioSource::File(p)) => {
                        p.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into())
                    }
                    (None, _) => t.name.clone(),
                };
                let called = format!("audio/{number:03} {}.wav", plain_name(&name));
                let at = folder.join(format!("{number}.wav"));
                let wrong = |e: std::io::Error| format!("could not write {name}: {e}");
                if write::is_plain(c) {
                    if plan.files.iter().any(|f| f.0 == c.source) {
                        continue;
                    }
                    let Some((rate, sound)) = self.as_recorded(&c.source) else {
                        let gone = format!("the recording of {name}");
                        if !said.contains(&gone) {
                            said.push(gone);
                        }
                        continue;
                    };
                    let sides: Vec<&[f32]> =
                        (0..sound.channels()).map(|k| sound.channel(k)).collect();
                    write_f32(&at, &sides, rate).map_err(wrong)?;
                    let media = Media {
                        path: called.clone(),
                        channels: sides.len(),
                        rate,
                        seconds: sound.frames() as f64 / f64::from(rate),
                    };
                    plan.files.push((c.source.clone(), media));
                } else {
                    let plain = AudioClip {
                        fade_in: MusicalTime::ZERO,
                        fade_out: MusicalTime::ZERO,
                        muted: false,
                        ..c.clone()
                    };
                    let long = self.samples(c.start + c.len) - self.samples(c.start);
                    let same = AudioClip {
                        id: applause_model::ids::ClipId(0),
                        start: MusicalTime::ZERO,
                        len: MusicalTime::ZERO,
                        name: None,
                        ..plain.clone()
                    };
                    let same = format!("{long} {same:?}");
                    if let Some(media) = heard.get(&same) {
                        plan.heard.insert(c.id, media.clone());
                        continue;
                    }
                    if self.sources.get(&c.source).is_none() {
                        said.push(format!("the recording of {name}"));
                        continue;
                    }
                    let sound = self.heard_together(t.id, vec![plain])?;
                    let sides: Vec<&[f32]> = sound.iter().map(Vec::as_slice).collect();
                    let rate = self.cfg.sample_rate as u32;
                    write_f32(&at, &sides, rate).map_err(wrong)?;
                    let media = Media {
                        path: called.clone(),
                        channels: sides.len(),
                        rate,
                        seconds: sides[0].len() as f64 / f64::from(rate),
                    };
                    heard.insert(same, media.clone());
                    plan.heard.insert(c.id, media);
                }
                files.push((called, Kept::At(at)));
            }
        }
        Ok(())
    }

    /// A recording at the rate it was made at.
    fn as_recorded(&mut self, source: &AudioSource) -> Option<(u32, std::sync::Arc<Source>)> {
        match source {
            AudioSource::Take(take) => self.sources.as_made(*take),
            AudioSource::File(path) => {
                let (sides, rate) = read_channels(path).ok()?;
                let frames = sides.first().map_or(0, Vec::len);
                (frames > 0).then(|| (rate, Source::new(sides)))
            }
        }
    }

    /// The state of the plugins that go along.
    fn plugins_out(&self, doc: &Document, plan: &mut Plan, files: &mut Files) {
        let strips = write::rows(doc).chain([&doc.master.strip]);
        for p in strips.flat_map(|t| t.instrument.iter().chain(&t.fx)) {
            let state = p.state.as_deref();
            let (end, bytes) = match &p.plugin {
                PluginRef::Clap { id, .. } => {
                    ("clap-preset", state.map(|s| presets::clap_to_file(id, s)))
                }
                PluginRef::Vst3 { uid, .. } => {
                    ("vstpreset", state.and_then(|s| presets::vst3_to_file(uid, s)))
                }
                _ => continue,
            };
            let path = bytes.map(|bytes| {
                let path = format!("plugins/{}.{end}", p.id.get());
                files.push((path.clone(), Kept::Here(bytes)));
                path
            });
            let offer = self.catalogue.offers().iter().find(|o| o.plugin == p.plugin);
            plan.plugins.insert(p.id, (path, offer.map_or_else(String::new, |o| o.name.clone())));
        }
    }

    /// What the tracks play that another program cannot: all of them in one go through the
    /// song, before their faders, and for as long after it as anything rings on.
    fn printed_out(
        &mut self,
        doc: &Document,
        folder: &Path,
        plan: &mut Plan,
        files: &mut Files,
    ) -> Result<(), String> {
        let tracks: Vec<&Track> = write::rows(doc).filter(|t| write::to_print(doc, t)).collect();
        if tracks.is_empty() {
            return Ok(());
        }
        if let Err(why) = self.before_writing() {
            self.after_writing();
            return Err(why);
        }
        let nodes: Vec<NodeId> = tracks.iter().map(|t| NodeId(t.id.get())).collect();
        let late: Vec<u64> = {
            let mut engine = self.cell.take();
            engine.drain_updates();
            let late = |n: &NodeId| engine.program().lateness_before_fader(*n).unwrap_or(0);
            nodes.iter().map(|n| u64::from(late(n))).collect()
        };
        let rate = self.cfg.sample_rate as u32;
        let wrong = |e: std::io::Error| format!("could not write the sound of the tracks: {e}");
        let paths: Vec<PathBuf> =
            tracks.iter().map(|t| folder.join(format!("track-{}.wav", t.id.get()))).collect();
        let open = |p: &PathBuf| WavWriter::create(p, 2, rate);
        let mut writers =
            paths.iter().map(open).collect::<std::io::Result<Vec<_>>>().map_err(wrong)?;
        let most_late = late.iter().max().copied().unwrap_or(0);
        let end = self.samples(self.end()) + most_late;
        let least = end + u64::from(rate) * FREEZE_TAIL_SECONDS;
        let until = end + u64::from(rate) * FREEZE_TAIL_MOST;
        // Up to where there is anything to hear, and how far each is written.
        let mut heard = vec![0u64; nodes.len()];
        let (mut at, mut rang_out) = (0u64, false);
        let done = self.render_captures(0, until, Tap::PreFader, &nodes, |captures| {
            let mut had = 0;
            for (k, c) in captures.iter_mut().enumerate() {
                had = c.l.len() as u64;
                let skip = late[k].saturating_sub(at).min(had) as usize;
                writers[k].write(&[&c.l[skip..], &c.r[skip..]])?;
                let loud = c.l.iter().zip(&c.r).rposition(|(l, r)| l.abs().max(r.abs()) > SILENT);
                if let Some(loud) = loud {
                    heard[k] = (at + loud as u64 + 1).saturating_sub(late[k]);
                }
                c.l.clear();
                c.r.clear();
            }
            at += had;
            let last = heard.iter().max().copied().unwrap_or(0) + most_late;
            rang_out = at >= least && at - last.min(at) >= u64::from(rate);
            match rang_out {
                true => Err(std::io::ErrorKind::Interrupted.into()),
                false => Ok(()),
            }
        });
        if !rang_out {
            done.map_err(|e| e.to_string())?;
        }
        for w in writers {
            w.finish().map_err(wrong)?;
        }
        for (k, t) in tracks.iter().enumerate() {
            let called = format!("audio/{:03} {}.wav", files.len() + 1, plain_name(&t.name));
            let seconds = heard[k] as f64 / f64::from(rate);
            let media = Media { path: called.clone(), channels: 2, rate, seconds };
            plan.printed.insert(t.id, media);
            files.push((called, Kept::At(paths[k].clone())));
        }
        Ok(())
    }

    /// Bring in a song another program wrote: its tracks behind those that are here, and in
    /// an empty project its tempo, markers and master as well. One undo step.
    pub fn import_daw_project(&mut self, path: &Path) -> Result<(Vec<Event>, Brought), String> {
        let called = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into());
        let wrong = |e: String| format!("could not read {called}: {e}");
        let file = File::open(path).map_err(|e| wrong(e.to_string()))?;
        let mut zip = ZipArchive::new(file)
            .map_err(|_| wrong("it is not a song from another program".into()))?;
        let text = entry(&mut zip, "project.xml", MOST_TEXT)
            .ok_or_else(|| wrong("there is no song in it".into()))?;
        let root = Element::read(&words(&text)).map_err(wrong)?;
        let empty = self.history.document().tracks.is_empty();
        let rate = self.history.document().rate(self.cfg.sample_rate as u32);
        self.ids.observe(self.history.document());
        let (catalogue, ids) = (&self.catalogue, &mut self.ids);
        let installed = |n: &Named<'_>| {
            let is = |p: &PluginRef| match p {
                PluginRef::Clap { id, .. } => !n.vst3 && id == n.id,
                PluginRef::Vst3 { uid, .. } => {
                    let given = n.id.chars().filter(char::is_ascii_hexdigit);
                    n.vst3 && given.collect::<String>().eq_ignore_ascii_case(uid)
                }
                _ => false,
            };
            catalogue.offers().iter().map(|o| &o.plugin).find(|p| is(p)).cloned()
        };
        let tempo = (!empty).then(|| self.history.document().tempo.clone());
        let mut found = read::song(
            &root,
            ids,
            Outside {
                installed: &installed,
                file: &mut |name| entry(&mut zip, name, MOST_TEXT),
                rate,
                into: tempo.as_ref(),
            },
        )
        .map_err(wrong)?;
        let takes = self.recordings_in(path, &mut zip, &found.audio, &mut found.missing)?;
        for t in &mut found.tracks {
            t.audio_clips.retain(|c| match c.source {
                AudioSource::Take(k) => takes.contains_key(&k),
                AudioSource::File(_) => true,
            });
            for c in t.audio_clips.iter_mut() {
                if let AudioSource::Take(k) = c.source {
                    c.source = AudioSource::Take(takes[&k]);
                }
            }
        }
        let brought = Brought { tracks: found.tracks.len(), missing: found.missing };
        let mut cmds = Vec::new();
        if empty {
            cmds.extend(tempo_of(&found.tempo));
            for (at, name) in found.markers {
                cmds.push(MarkerCommand::Add { id: self.ids.marker(), at, name }.into());
            }
        }
        cmds.extend(tracks_in(found.tracks, self.history.document().tracks.len()));
        if let Some(master) = found.master.filter(|_| empty) {
            cmds.extend(master_in(master));
        }
        Ok((self.edit_all(cmds), brought))
    }

    /// The recordings, each a take of this session's, by its number there.
    fn recordings_in(
        &mut self,
        path: &Path,
        zip: &mut ZipArchive<File>,
        audio: &[(String, bool)],
        missing: &mut Vec<String>,
    ) -> Result<BTreeMap<u64, u64>, String> {
        let beside = path.parent().unwrap_or(Path::new("."));
        let folder = Folder::beside(&self.takes_dir.join("incoming"))
            .map_err(|e| format!("there is no room for the recordings: {e}"))?;
        let mut out = BTreeMap::new();
        for (k, (name, external)) in audio.iter().enumerate() {
            let ending = Path::new(name).extension().unwrap_or_default();
            let here = folder.0.join(k.to_string()).with_extension(ending);
            let from = match external {
                true => Some(beside.join(name)),
                false => zip.by_name(name).ok().and_then(|mut entry| {
                    std::io::copy(&mut entry, &mut File::create(&here).ok()?).ok()?;
                    Some(here.clone())
                }),
            };
            let read = from.and_then(|p| read_channels(&p).ok());
            let _ = std::fs::remove_file(&here);
            match read.filter(|(sides, rate)| *rate > 0 && sides.iter().any(|s| !s.is_empty())) {
                Some((sides, rate)) => {
                    let take = self.mint_take();
                    self.sources.add_take_made_at(take, rate, Source::new(sides));
                    out.insert(k as u64, take);
                }
                None => missing.push(format!("the recording {name}")),
            }
        }
        Ok(out)
    }
}

/// The text of a file, which some write with two bytes to a letter.
fn words(bytes: &[u8]) -> String {
    let pair = |big: bool| {
        let one = |b: &[u8]| {
            let pair = [b[0], b[1]];
            if big { u16::from_be_bytes(pair) } else { u16::from_le_bytes(pair) }
        };
        let all: Vec<u16> = bytes[2..].chunks_exact(2).map(one).collect();
        String::from_utf16_lossy(&all)
    };
    match bytes {
        [0xff, 0xfe, ..] => pair(false),
        [0xfe, 0xff, ..] => pair(true),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn entry(zip: &mut ZipArchive<File>, name: &str, most: u64) -> Option<Vec<u8>> {
    let entry = zip.by_name(name).ok()?;
    let mut out = Vec::new();
    entry.take(most).read_to_end(&mut out).ok()?;
    Some(out)
}

fn pack(path: &Path, files: Files) -> std::io::Result<()> {
    let mut zip = ZipWriter::new(std::io::BufWriter::new(File::create(path)?));
    for (name, kept) in files {
        let with = SimpleFileOptions::default();
        match kept {
            Kept::Here(bytes) => {
                zip.start_file(name, with.compression_method(CompressionMethod::Deflated))?;
                zip.write_all(&bytes)?;
            }
            Kept::At(at) => {
                // Not every program reads the kind for large files, which has to be said
                // before it is written.
                let large = std::fs::metadata(&at)?.len() >= u64::from(u32::MAX);
                let with = with.compression_method(CompressionMethod::Stored).large_file(large);
                zip.start_file(name, with)?;
                std::io::copy(&mut File::open(&at)?, &mut zip)?;
                let _ = std::fs::remove_file(&at);
            }
        }
    }
    let mut out = zip.finish()?;
    out.flush()?;
    out.get_ref().sync_all()
}

/// The commands that make a project's tempo this.
fn tempo_of(map: &TempoMap) -> Vec<Command> {
    let all = map.segments();
    let mut cmds: Vec<Command> = vec![TempoCommand::Set { bpm: all[0].bpm }.into()];
    let mut meter = None;
    for s in all {
        let at = MusicalTime::from_beats(s.start_beat);
        if at > MusicalTime::ZERO {
            cmds.push(TempoCommand::SetSegment { at, bpm: s.bpm }.into());
        }
        if meter.replace((s.numer, s.denom)) != Some((s.numer, s.denom)) {
            let (numer, denom) = (s.numer, s.denom);
            cmds.push(TempoCommand::SetTimeSignature { at, numer, denom }.into());
        }
    }
    for s in all.iter().filter(|s| s.ramp) {
        let at = MusicalTime::from_beats(s.start_beat);
        cmds.push(TempoCommand::SetRamp { at, on: true }.into());
    }
    cmds
}

/// The commands that put these tracks behind the `behind` that are there. What one of them
/// goes to can be after it, so that is said once they all are there.
fn tracks_in(tracks: Vec<Track>, behind: usize) -> Vec<Command> {
    let (mut put, mut join): (Vec<Command>, Vec<Command>) = Default::default();
    for (i, mut t) in tracks.into_iter().enumerate() {
        let id = t.id;
        let route = std::mem::take(&mut t.route);
        for s in std::mem::take(&mut t.sends) {
            let (dest, level_db, pre) = (s.dest, s.level_db, s.pre);
            join.push(RoutingCommand::AddSend { id, dest, level_db, pre }.into());
        }
        if route != Route::Master {
            join.push(RoutingCommand::SetRoute { id, route }.into());
        }
        put.push(TrackCommand::Insert { track: Box::new(t), index: behind + i }.into());
    }
    put.extend(join);
    put
}

/// The commands that give the master channel what it had there.
fn master_in(from: Track) -> Vec<Command> {
    use applause_model::automation::AutomationCommand;
    let track = TrackId::MASTER;
    let mut cmds: Vec<Command> = vec![
        TrackCommand::SetGain { id: track, db: from.gain_db }.into(),
        TrackCommand::SetPan { id: track, pan: from.pan }.into(),
        TrackCommand::SetMute { id: track, mute: from.mute }.into(),
    ];
    for (i, p) in from.fx.into_iter().enumerate() {
        let slot = PluginSlot::Fx(i);
        let PluginInstance { id, plugin, bypass, state, .. } = p;
        cmds.push(PluginCommand::Insert { track, slot, id, plugin }.into());
        let patch = applause_model::plugin::Patch { state, ..Default::default() };
        cmds.push(PluginCommand::SetPatch { track, slot, patch }.into());
        cmds.push(PluginCommand::SetBypass { track, slot, bypass }.into());
    }
    for l in &from.lanes {
        let (lane, target, default, scale) = (l.id, l.target, l.default, l.scale);
        cmds.push(AutomationCommand::AddLane { track, lane, target, default, scale }.into());
        let points = l.curve.points().to_vec();
        let to = points.last().map_or(MusicalTime::ZERO, |p| p.at);
        let from = MusicalTime::ZERO;
        cmds.push(AutomationCommand::Replace { track, lane, from, to, points }.into());
    }
    cmds
}
