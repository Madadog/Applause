//! **Recordings put into the sampler**: files, folders and SFZ instruments
//! read as far as is needed to lay them out over the keys, and the patch that
//! comes of it.
//!
//! A project keeps where the recordings are and the map of them, never the
//! samples: those are read, shared and packed as a clip's are
//! ([`crate::sources`]). So what is read here is what a map is made from: the
//! note and the loop a file says it has, how long it is, and where neither it
//! nor its name says a note, the pitch that can be heard in it.
//!
//! An SFZ is a text file that names others, and may have come from anywhere.
//! Only recordings that can be read as such are taken from it, only from its
//! own folder and the one over that (where a library's samples often are), and
//! no more of them than there is room for.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use applause_audio_file::{marks, read_channels, WavReader};
use applause_dsp::sampler::map::{Map, Shown, Zone, MOST_SOUNDS};
use applause_dsp::sampler::names::{self, About, Lay, FIRST_PAD};
use applause_dsp::sampler::params::param as p;
use applause_dsp::sampler::pitch;
use applause_dsp::sampler::sfz::Sfz;
use applause_model::clip::AudioSource;
use applause_model::plugin::Patch;

/// What ends the names of recordings that can be read.
pub const ENDINGS: [&str; 3] = ["wav", "wave", "flac"];

/// The most samples one instrument is given, both sides of a stereo one
/// counted: a gigabyte of them in memory.
const MOST_SAMPLES: u64 = 256 * 1024 * 1024;
/// The longest SFZ that is read, in bytes.
const LONGEST_TEXT: u64 = 8 * 1024 * 1024;
/// How far down a folder is looked through.
const DEEPEST: usize = 4;
/// From how many files on only those whose names say no note are listened to.
const MANY: usize = 12;

/// Where new recordings go in a sampler that may have some.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In place of all it has.
    Anew,
    /// Beside what it has, where their names say.
    Beside,
    /// One to a key, whatever their names say, from this key up.
    Keys(u8),
}

/// The sampler's new patch, and what there is to be said about it.
#[derive(Clone, Debug)]
pub struct Put {
    pub patch: Patch,
    pub said: String,
}

/// Whether `path` is named as a recording is.
pub fn is_recording(path: &Path) -> bool {
    ends_with(path, &ENDINGS)
}

pub fn is_sfz(path: &Path) -> bool {
    ends_with(path, &["sfz"])
}

fn ends_with(path: &Path, any: &[&str]) -> bool {
    let end = path.extension().and_then(OsStr::to_str);
    end.is_some_and(|e| any.iter().any(|a| e.eq_ignore_ascii_case(a)))
}

/// `old` with what is at `paths` in it: recordings, folders of them, or one
/// SFZ, which is a whole instrument and takes the place of everything.
pub fn put(old: &Patch, paths: &[PathBuf], place: Place) -> Result<Put, String> {
    if let Some(sfz) = paths.iter().find(|p| is_sfz(p)) {
        return from_sfz(old, sfz);
    }
    let files = found(paths);
    if files.is_empty() {
        return Err("no recordings in there: a WAV or a FLAC is wanted".into());
    }
    if files.len() > MOST_SOUNDS {
        return Err(format!("{} files are too many", files.len()));
    }
    let listen = files.len() <= MANY;
    let mut room = Room::default();
    let mut abouts = Vec::new();
    let mut sounds = Vec::new();
    let mut wrong = Vec::new();
    for file in files {
        let about = room.take(&file).and_then(|()| about(&file, listen));
        match about {
            Ok(about) => {
                abouts.push(about);
                sounds.push(AudioSource::File(file));
            }
            Err(why) => wrong.push(why),
        }
    }
    if abouts.is_empty() {
        return Err(wrong.swap_remove(0));
    }
    let mut said = describe(&abouts);
    if let Some(first) = wrong.first() {
        said += &match wrong.len() {
            1 => format!("; left out: {first}"),
            n => format!("; left out {n}, the first: {first}"),
        };
    }
    let patch = with(old, &abouts, sounds, place)?;
    Ok(Put { patch, said })
}

/// `old` with `sounds` in it, of which this is known.
pub fn with(
    old: &Patch,
    abouts: &[About],
    sounds: Vec<AudioSource>,
    place: Place,
) -> Result<Patch, String> {
    let had = old.state.as_deref().and_then(Map::from_bytes);
    let mut map = had.filter(|_| place != Place::Anew).unwrap_or_default();
    let mut all = old.sounds.clone();
    if place == Place::Anew {
        all.clear();
    }
    // A list and a map that do not agree would play one thing for another.
    all.truncate(map.sounds.len());
    map.sounds.truncate(all.len());
    let first = all.len();
    if first + sounds.len() > MOST_SOUNDS {
        return Err("there are too many recordings in it".into());
    }
    all.extend(sounds);
    map.sounds.extend(abouts.iter().map(About::info));
    lay_in(&mut map, abouts, first as u16, place);
    names::hats(&mut map);
    map.mend();
    let stay = map.tidy();
    Ok(Patch {
        params: old.params.clone(),
        state: Some(map.to_bytes().into()),
        sounds: stay.iter().filter_map(|n| all.get(*n).cloned()).collect(),
    })
}

/// Change every zone of a sampler's patch.
pub fn reshape(patch: &mut Patch, mut each: impl FnMut(&mut Zone)) {
    let Some(mut map) = patch.state.as_deref().and_then(Map::from_bytes) else {
        return;
    };
    map.zones.iter_mut().for_each(&mut each);
    map.mend();
    patch.state = Some(map.to_bytes().into());
}

/// Zones for `abouts`, the first of which is recording `first`.
fn lay_in(map: &mut Map, abouts: &[About], first: u16, place: Place) {
    if let Place::Keys(key) = place {
        let (zones, _) = names::lay_out(abouts, first, Lay::Pads);
        for mut zone in zones {
            let at = i32::from(key) + i32::from(zone.sound - first);
            let Ok(at) = u8::try_from(at).map(|k| k.min(127)) else {
                continue;
            };
            // What was on that key by itself makes way.
            map.zones.retain(|z| (z.low, z.high) != (at, at));
            (zone.low, zone.high, zone.root) = (at, at, at);
            map.add(zone);
        }
        if map.shown == Shown::Simple {
            map.shown = Shown::Pads;
        }
        return;
    }
    match map.zones.len() {
        0 => {
            let (zones, shown) = names::lay_out(abouts, first, Lay::Names);
            map.zones = zones;
            map.shown = shown;
        }
        // One by itself was over the whole keyboard because it was by itself.
        1 => {
            let old = map.zones[0].clone();
            let info = map.sounds.get(usize::from(old.sound)).cloned();
            let known = About {
                name: info.unwrap_or_default().name,
                root: Some((old.root, old.tune)),
                ..About::default()
            };
            let all: Vec<About> = [known].into_iter().chain(abouts.iter().cloned()).collect();
            // Told apart by the numbers given here: nought is the old one.
            let (zones, shown) = names::lay_out(&all, 0, Lay::Names);
            map.zones.clear();
            for mut zone in zones {
                if zone.sound == 0 {
                    let place = zone;
                    zone = old.clone();
                    (zone.low, zone.high) = (place.low, place.high);
                    (zone.soft, zone.hard, zone.turn) = (place.soft, place.hard, place.turn);
                    if shown == Shown::Pads {
                        zone.root = place.root;
                    }
                    map.zones.insert(0, zone);
                } else {
                    zone.sound = first + zone.sound - 1;
                    map.add(zone);
                }
            }
            map.shown = shown;
        }
        _ if map.shown == Shown::Pads => {
            let taken =
                |map: &Map, key: u8| map.zones.iter().any(|z| z.low <= key && key <= z.high);
            for (n, _) in abouts.iter().enumerate() {
                let free = (FIRST_PAD..128).find(|k| !taken(map, *k)).unwrap_or(127);
                lay_in(map, &abouts[n..=n], first + n as u16, Place::Keys(free));
            }
        }
        _ => {
            let (zones, _) = names::lay_out(abouts, first, Lay::Names);
            for mut zone in zones {
                if abouts.len() == 1 {
                    (zone.low, zone.high) = (zone.root, zone.root);
                }
                map.add(zone);
            }
        }
    }
}

/// How much there is still room for.
#[derive(Default)]
struct Room(u64);

impl Room {
    /// Count what is at `path`, unless there is no room for it.
    fn take(&mut self, path: &Path) -> Result<(), String> {
        let info = WavReader::open(path)
            .map_err(|e| format!("{}: {e}", called(path)))?
            .info();
        let samples = info.frames.saturating_mul(u64::from(info.channels));
        let now = self.0.saturating_add(samples);
        if now > MOST_SAMPLES {
            return Err(format!("{}: there is no room for more", called(path)));
        }
        self.0 = now;
        Ok(())
    }
}

/// What is known of the recording at `path`. Its pitch is listened for where
/// nothing says it, and with `listen` also to see how far off what is said it
/// is.
pub fn about(path: &Path, listen: bool) -> Result<About, String> {
    let wrong = |e: std::io::Error| format!("{}: {e}", called(path));
    let info = WavReader::open(path).map_err(wrong)?.info();
    if info.frames < 2 || info.sample_rate == 0 {
        return Err(format!("{}: there is nothing in it", called(path)));
    }
    // Only a WAV says such things.
    let marks = marks(path).unwrap_or_default();
    let mut about = About {
        name: path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
        rate: info.sample_rate,
        frames: info.frames,
        root: marks.root,
        heard: None,
        looped: marks
            .loops
            .first()
            .filter(|l| l.to <= info.frames)
            .map(|l| (l.from, l.to, l.both)),
    };
    let said = names::read(&about.name).key;
    // Middle C is what many programs write that do not know.
    if about.root == Some((60, 0.0)) && said.is_some_and(|k| k != 60) {
        about.root = None;
    }
    if about.root.is_none() && (listen || said.is_none()) {
        let (channels, rate) = read_channels(path).map_err(wrong)?;
        about.heard = heard(&channels, rate);
    }
    Ok(about)
}

/// The key that can be heard in a recording, and the cents that put it right:
/// whole ones, and none for so few that they are as likely to be the guess's.
pub fn heard(channels: &[Vec<f32>], rate: u32) -> Option<(u8, f32)> {
    let first = channels.first()?;
    let mixed: Vec<f32> = match channels.get(1) {
        Some(second) => first
            .iter()
            .zip(second)
            .map(|(a, b)| 0.5 * (a + b))
            .collect(),
        None => first.clone(),
    };
    let (key, cents) = pitch::key(pitch::guess(&mixed, rate as f32)?);
    let cents = cents.round();
    Some((key, if cents.abs() < 3.0 { 0.0 } else { cents }))
}

fn called(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// One line about what was put in.
fn describe(abouts: &[About]) -> String {
    let [about] = abouts else {
        return format!("{} recordings", abouts.len());
    };
    let zone = about.zone(0);
    let note = key_name(zone.root);
    let from = match (about.root, about.heard, names::read(&about.name).key) {
        (Some(_), _, _) => "as the file says",
        (_, _, Some(_)) => "from its name",
        (_, Some(_), _) => "by ear",
        _ => return about.name.clone(),
    };
    format!("{}: {note}, {from}", about.name)
}

/// A key's name, with middle C as C4.
fn key_name(key: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let octave = i32::from(key / 12) - 1;
    format!("{}{octave}", NAMES[usize::from(key % 12)])
}

/// The recordings among `paths`, with those in the folders among them, in the
/// order somebody counting would put them.
fn found(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in paths {
        match path.is_dir() {
            true => look_through(path, DEEPEST, &mut out),
            false => out.push(path.clone()),
        }
    }
    out
}

fn look_through(folder: &Path, deep: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut all: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    all.sort_by_key(|p| counted(&called(p)));
    for path in all {
        if out.len() > MOST_SOUNDS {
            return;
        }
        if path.is_dir() {
            if deep > 0 {
                look_through(&path, deep - 1, out);
            }
        } else if is_recording(&path) {
            out.push(path);
        }
    }
}

/// A name to sort by, in which 10 comes after 9.
fn counted(name: &str) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let mut rest = name;
    while !rest.is_empty() {
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let number = rest[..digits].parse().unwrap_or(u64::MAX);
        rest = &rest[digits..];
        let words = rest
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(rest.len());
        let number = if digits == 0 { 0 } else { number };
        out.push((number, rest[..words].to_lowercase()));
        rest = &rest[words..];
    }
    out
}

/// The instrument an SFZ is.
fn from_sfz(old: &Patch, path: &Path) -> Result<Put, String> {
    let name = called(path);
    let wrong = |e: std::io::Error| format!("{name}: {e}");
    let long = std::fs::metadata(path).map_err(wrong)?.len();
    if long > LONGEST_TEXT {
        return Err(format!("{name}: too long to be an SFZ"));
    }
    let text = String::from_utf8_lossy(&std::fs::read(path).map_err(wrong)?).into_owned();
    let folder = Folder::of(path).map_err(wrong)?;
    let mut fetch = |said: &str| {
        let path = folder.find(said)?;
        let long = std::fs::metadata(&path).ok()?.len();
        let read = (long <= LONGEST_TEXT).then(|| std::fs::read(&path).ok())??;
        Some(String::from_utf8_lossy(&read).into_owned())
    };
    let sfz = Sfz::read(&text, &mut fetch);
    if sfz.regions() == 0 {
        return Err(format!("{name}: there is no instrument in it"));
    }
    let mut room = Room::default();
    let mut missing = Vec::new();
    let mut abouts = Vec::new();
    let mut sounds = Vec::new();
    for file in sfz.files() {
        let found = folder.find(&file);
        let read = match &found {
            None => Err(format!("{file} is not there")),
            Some(path) => room.take(path).and_then(|()| known(path)),
        };
        // One that is missing keeps its place, so that the project can say so
        // and find it again.
        let place = found.unwrap_or_else(|| folder.here.join(plain(&file)));
        sounds.push(AudioSource::File(place));
        abouts.push(read.map_err(|why| missing.push(why)).ok());
    }
    if abouts.iter().all(Option::is_none) {
        return Err(format!("{name}: {}", missing.swap_remove(0)));
    }
    let made = sfz.build(&abouts);
    // The knobs an SFZ has nothing to say about stay where they are.
    let own = |id: u32| [p::VOLUME, p::PAN, p::QUALITY, p::VOICES].contains(&id);
    let mut params: Vec<(u32, f64)> = old.params.clone();
    params.retain(|(id, _)| own(*id));
    params.extend(made.sets.iter().map(|(id, v)| (*id, f64::from(*v))));
    let patch = Patch {
        params,
        state: Some(made.map.to_bytes().into()),
        sounds,
    };
    let said = sfz_said(&name, &sfz, made.map.zones.len(), &missing);
    Ok(Put { patch, said })
}

/// What is known of a recording that somebody else lays out.
fn known(path: &Path) -> Result<About, String> {
    let info = WavReader::open(path).map_err(|e| format!("{}: {e}", called(path)))?;
    let info = info.info();
    let marks = marks(path).unwrap_or_default();
    Ok(About {
        name: path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
        rate: info.sample_rate,
        frames: info.frames,
        root: marks.root,
        heard: None,
        looped: marks.loops.first().map(|l| (l.from, l.to, l.both)),
    })
}

/// One line about what an SFZ was, and what was not done of it.
fn sfz_said(name: &str, sfz: &Sfz, zones: usize, missing: &[String]) -> String {
    let mut said = format!("{name}: {zones} zones");
    if let Some(first) = missing.first() {
        said += &match missing.len() {
            1 => format!("; {first}"),
            n => format!("; {n} recordings could not be read, the first: {first}"),
        };
    }
    if !sfz.ignored.is_empty() {
        let mut most: Vec<(&String, &usize)> = sfz.ignored.iter().collect();
        most.sort_by_key(|(name, n)| (std::cmp::Reverse(**n), name.as_str()));
        let names: Vec<&str> = most.iter().take(6).map(|(name, _)| name.as_str()).collect();
        let more = match most.len().saturating_sub(names.len()) {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        said += &format!("; not done: {}{more}", names.join(", "));
    }
    if let Some(note) = sfz.notes.first() {
        said += &format!("; {note}");
    }
    said
}

/// Where an SFZ is, and how far from there it may look.
struct Folder {
    /// Its own folder.
    here: PathBuf,
    /// What everything it names has to be under.
    within: PathBuf,
}

impl Folder {
    fn of(sfz: &Path) -> std::io::Result<Self> {
        let here = sfz.canonicalize()?;
        let here = here.parent().unwrap_or(Path::new("/")).to_path_buf();
        // Not the root of everything, which a file beside it is under.
        let over = here.parent().filter(|p| p.parent().is_some());
        let within = over.unwrap_or(&here).to_path_buf();
        Ok(Self { here, within })
    }

    /// The file an SFZ calls `said`, if it is there and may be read. Most were
    /// written where capital letters make no difference.
    fn find(&self, said: &str) -> Option<PathBuf> {
        let said = plain(said);
        let mut at = self.here.clone();
        for part in said.components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => at = at.parent()?.to_path_buf(),
                Component::Normal(name) => at = in_folder(&at, name)?,
                Component::RootDir | Component::Prefix(_) => return None,
            }
        }
        // Wherever a link leads.
        let real = at.canonicalize().ok()?;
        (real.starts_with(&self.within) && real.is_file()).then_some(real)
    }
}

/// A path as an SFZ writes it, as one here.
fn plain(said: &str) -> PathBuf {
    PathBuf::from(said.trim().replace('\\', "/"))
}

fn in_folder(folder: &Path, name: &OsStr) -> Option<PathBuf> {
    let exact = folder.join(name);
    if exact.exists() {
        return Some(exact);
    }
    let name = name.to_str()?.to_lowercase();
    let mut entries = std::fs::read_dir(folder).ok()?.flatten();
    let same = |e: &std::fs::DirEntry| {
        e.file_name()
            .to_str()
            .is_some_and(|n| n.to_lowercase() == name)
    };
    entries.find(same).map(|e| e.path())
}
