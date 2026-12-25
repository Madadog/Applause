//! **Kokoro**: one small network (82 million numbers, Apache 2.0) with fifty
//! voices in nine languages, the open voice most used in 2025 and 2026. After
//! Y. A. Li and others, "StyleTTS 2" (2023).
//!
//! Who speaks is a table of numbers apart from the network, one row for each
//! length of sentence, so two voices can be mixed. The network says how long
//! each letter is and then how high each moment of it, and both can be told it
//! instead: it can be given the note, not only moved to it afterwards.
//!
//! Comes in two shapes: a folder with `onnx/model.onnx` and `voices/*.bin`, as
//! the makers of the ONNX version have it; or `kokoro-v1.0.onnx` next to
//! `voices-v1.0.bin`, which is a NumPy archive, as the Python package has it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use applause_speech::{voice::OWN, Bank, Phone, Phoneme, Setting, Stress};
use rten_tensor::prelude::*;

use super::letters::{lay_out, Spelled, AFTER, BEFORE};
use super::net::{decimals, floats, whole, Net, Partway};
use super::{About, Ahead, Phrase, Said, Says};
use crate::bytes::Bytes;
use crate::work::Wanted;
use rten::Value;

const RATE: f32 = 24_000.0;
/// Samples to a frame, and places to a frame where the pitch is told.
const HOP: usize = 600;
const PITCHES: usize = 2;
/// Numbers to a row of a voice.
const STYLE: usize = 256;
/// The most letters it reads at once, with one at either end that says nothing.
const MOST_LETTERS: usize = 510;

/// Its letters, each in the place that is its number, as its makers'
/// `config.json` has them. The dots are numbers without one.
const LETTERS: &str = "$;:,.!?··—…\"()“” \u{303}ʣʥʦʨᵝꭧAI·····O·Q·ST··W·Yᵊabcdef·hij\
    klmnopqrstuvwxyzɑɐɒæ··βɔɕç·ɖðʤə·ɚɛɜ··ɟ·ɡ······ɥ·ɨɪʝ······ɯɰŋ\
    ɳɲɴø·ɸθœ··ɹ·ɾɻ·ʁɽʂʃʈʧ·ʊʋ·ʌɣɤ·χʎ···ʒʔ·······ˈˌː···ʰ·ʲ····↓·→↗\
    ↘···ᵻ";

struct Kokoro {
    net: Net,
    /// Each a row of [`STYLE`] for every number of letters.
    voices: Vec<Voice>,
    names: Names,
}

struct Voice {
    name: String,
    rows: Vec<f32>,
}

struct Names {
    letters: String,
    style: String,
    speed: String,
    /// Some exports want the speed as a whole number.
    speed_is_whole: bool,
    out: String,
    /// The frames for each letter as it would have them, and as they are used.
    long: String,
    used: String,
    /// The pitch, twice a frame.
    pitch: Option<String>,
    /// Where it divides one part of a wave by the other, to have its angle. In
    /// silence both are nothing, and the answer is not a number. It was taught
    /// with a transform that is never quite silent.
    ratios: Vec<String>,
}

const WHO: usize = 0;
const OTHER: usize = 1;
const BLEND: usize = 2;
const MELODY: usize = 3;

/// The network itself in a folder that has it: the most exact of those there.
pub(crate) fn in_folder(folder: &Path) -> Option<PathBuf> {
    let mut found: Vec<(u64, PathBuf)> = Vec::new();
    for sub in [folder.join("onnx"), folder.to_path_buf()] {
        for entry in std::fs::read_dir(sub).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "onnx") {
                found.push((entry.metadata().map_or(0, |m| m.len()), path));
            }
        }
    }
    voices_by(&found.first()?.1)?;
    found.into_iter().max().map(|(_, path)| path)
}

/// Where the voices of a network are: in a folder of their own, or all in one
/// file.
fn voices_by(network: &Path) -> Option<PathBuf> {
    let here = network.parent()?;
    let mut places = vec![here];
    places.extend(here.parent());
    for place in places {
        if place.join("voices").is_dir() {
            return Some(place.join("voices"));
        }
        let mut all: Vec<PathBuf> = std::fs::read_dir(place)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .collect();
        all.sort();
        let is_voices = |p: &PathBuf| {
            let name = crate::file_name(p).to_lowercase();
            name.starts_with("voices") && (name.ends_with(".bin") || name.ends_with(".npz"))
        };
        if let Some(found) = all.into_iter().find(is_voices) {
            return Some(found);
        }
    }
    None
}

pub(crate) fn open(path: &Path) -> Result<Arc<dyn Bank>, String> {
    let name = crate::file_name(path);
    let Some(place) = voices_by(path) else {
        return Err(format!(
            "{name} came with another file that has to be in the same folder: {name}.json for a \
             Piper voice, or the voices for Kokoro"
        ));
    };
    let voices = read_voices(&place)?;
    let net = Net::open(path)?;
    let names =
        Names::find(&net).ok_or_else(|| format!("{name} is an ONNX network, but not Kokoro"))?;
    let usual = voices
        .iter()
        .position(|v| v.name == "af_heart")
        .unwrap_or(0) as f32;
    let who = |name, usual| Setting {
        name,
        least: 0.0,
        most: (voices.len() - 1) as f32,
        usual,
        names: &[],
    };
    let settings = vec![
        who("Speaker", usual),
        who("Second speaker", usual),
        super::from_0_to_1("Blend", 0.0),
        super::from_0_to_1("Own melody", 1.0),
    ];
    let speakers = voices.iter().map(|v| v.name.clone()).collect();
    let kokoro = Kokoro { net, voices, names };
    let mut own = [0.0; OWN];
    own[WHO] = usual;
    let hello = [Phoneme::HH, Phoneme::AH, Phoneme::L, Phoneme::OW].map(Phone::new);
    let said = kokoro.phrase(&Phrase::of(hello.to_vec(), own), &|| true)?;
    let said = said.ok_or("nothing was said")?;
    let hz = crate::sound::Sound::new(&said.samples, RATE, None).usual_pitch();
    let about = About {
        name: "Kokoro".into(),
        rate: RATE,
        settings: super::settings(settings),
        speakers,
        own_melody: MELODY,
        pitch: Some(hz).filter(|&hz| hz > 0.0),
    };
    Ahead::open(about, kokoro)
}

fn read_voices(place: &Path) -> Result<Vec<Voice>, String> {
    let wrong = |p: &Path| format!("{} does not hold voices for Kokoro", crate::file_name(p));
    let mut out = Vec::new();
    if place.is_dir() {
        let all = std::fs::read_dir(place).map_err(|_| wrong(place))?;
        let mut files: Vec<PathBuf> = all.flatten().map(|e| e.path()).collect();
        files.sort();
        for file in files
            .iter()
            .filter(|f| f.extension().is_some_and(|e| e == "bin"))
            .take(500)
        {
            let size = std::fs::metadata(file).map_or(0, |m| m.len());
            let Some(data) = (size < 16 << 20)
                .then(|| std::fs::read(file).ok())
                .flatten()
            else {
                continue;
            };
            let name = file
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            out.extend(rows(&data).map(|rows| Voice { name, rows }));
        }
    } else {
        let size = std::fs::metadata(place).map_or(0, |m| m.len());
        if size > 1 << 30 {
            return Err(wrong(place));
        }
        let data = std::fs::read(place).map_err(|_| wrong(place))?;
        for (name, file) in archive(&data).ok_or_else(|| wrong(place))? {
            let numbers = file.and_then(array).and_then(rows);
            let name = name.trim_end_matches(".npy").to_string();
            out.extend(numbers.map(|rows| Voice { name, rows }));
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
    }
    match out.is_empty() {
        true => Err(wrong(place)),
        false => Ok(out),
    }
}

/// Bytes as a whole number of rows.
fn rows(data: &[u8]) -> Option<Vec<f32>> {
    let whole = !data.is_empty() && data.len().is_multiple_of(4 * STYLE);
    let numbers = data.as_chunks::<4>().0.iter();
    let numbers = numbers.map(|b| f32::from_le_bytes(*b));
    whole.then(|| {
        numbers
            .map(|v| if v.is_finite() { v } else { 0.0 })
            .collect()
    })
}

/// The files in a NumPy archive, which is a zip of files that are not squeezed;
/// `None` for one that is.
#[allow(clippy::type_complexity)]
fn archive(data: &[u8]) -> Option<Vec<(String, Option<&[u8]>)>> {
    // The list is at the end, and the end of that says where it begins.
    let tail = data.len().saturating_sub(66_000);
    let end = data[tail..].windows(4).rposition(|w| w == b"PK\x05\x06")? + tail;
    let mut b = Bytes::new(data.get(end + 10..)?);
    let (n, _) = (b.u16()?, b.u32()?);
    let mut list = Bytes::new(data.get(b.u32()? as usize..end)?);
    let mut out = Vec::new();
    for _ in 0..n {
        if list.take(4)? != b"PK\x01\x02" {
            return None;
        }
        list.take(6)?;
        let method = list.u16()?;
        list.take(8)?;
        let (mut size, _) = (u64::from(list.u32()?), list.u32()?);
        let (name, extra, comment) = (list.u16()?, list.u16()?, list.u16()?);
        list.take(8)?;
        let mut from = u64::from(list.u32()?);
        let name = String::from_utf8_lossy(list.take(name.into())?).into_owned();
        // Sizes too large for four bytes, or that might have been.
        let mut extra = Bytes::new(list.take(extra.into())?);
        while let (Some(id), Some(n)) = (extra.u16(), extra.u16()) {
            let mut body = Bytes::new(extra.take(n.into())?);
            if id == 1 {
                let mut long = || Some(u64::from(body.u32()?) | u64::from(body.u32()?) << 32);
                for v in [&mut size, &mut from] {
                    if *v == 0xffff_ffff {
                        *v = long()?;
                    }
                }
            }
        }
        list.take(comment.into())?;
        let mut file = Bytes::new(data.get(usize::try_from(from).ok()?..)?);
        file.take(26)?;
        let (a, b) = (file.u16()?, file.u16()?);
        file.take(usize::from(a) + usize::from(b))?;
        let body = file.take(usize::try_from(size).ok()?);
        out.push((name, body.filter(|_| method == 0)));
    }
    Some(out)
}

/// What is in a NumPy array, if it is of decimals in four bytes.
fn array(data: &[u8]) -> Option<&[u8]> {
    let mut b = Bytes::new(data);
    if b.take(6)? != b"\x93NUMPY" {
        return None;
    }
    let version = b.u8()?;
    b.u8()?;
    let n = if version == 1 {
        u32::from(b.u16()?)
    } else {
        b.u32()?
    };
    let head = std::str::from_utf8(b.take(n as usize)?).ok()?;
    if !head.contains("'<f4'") || head.contains("'fortran_order': True") {
        return None;
    }
    b.take(b.left())
}

impl Names {
    fn find(net: &Net) -> Option<Self> {
        let o = &net.outline;
        let input = |ways: &[&str]| {
            let found = o.inputs.iter().find(|i| ways.contains(&i.as_str()));
            found.cloned()
        };
        let round = o.only("Round")?;
        // What comes of rounding goes through one more step, that there be no
        // letter without a frame. That is where it is told.
        let rounded = round.to.first()?;
        let clip = o
            .steps
            .iter()
            .find(|s| s.does == "Clip" && s.from.first() == Some(rounded));
        let used = clip.map_or(rounded, |c| c.to.first().unwrap_or(rounded));
        let values = || o.steps.iter().flat_map(|s| &s.to);
        let pitch = values().rfind(|v| v.contains("F0_proj"));
        net.has(used).then_some(())?;
        let angles = o.all("Atan").filter_map(|s| s.from.first());
        Some(Self {
            letters: input(&["input_ids", "tokens"])?,
            style: input(&["style", "ref_s"])?,
            speed: input(&["speed"])?,
            speed_is_whole: net.is_whole("speed"),
            out: o.outputs.first()?.clone(),
            long: round.from.first()?.clone(),
            used: used.clone(),
            pitch: pitch.filter(|v| net.has(v)).cloned(),
            ratios: angles.cloned().collect(),
        })
    }
}

impl Kokoro {
    /// Who speaks, for so many letters.
    fn style(&self, own: &[f32; OWN], letters: usize) -> Vec<f32> {
        let voice = |which: usize| {
            let i = (own[which].max(0.0) as usize).min(self.voices.len() - 1);
            let rows = &self.voices[i].rows;
            let row = letters.min(rows.len() / STYLE - 1);
            &rows[row * STYLE..(row + 1) * STYLE]
        };
        let blend = own[BLEND].clamp(0.0, 1.0);
        let both = voice(WHO).iter().zip(voice(OTHER));
        both.map(|(a, b)| a + (b - a) * blend).collect()
    }

    fn british(&self, own: &[f32; OWN]) -> bool {
        let i = (own[WHO].max(0.0) as usize).min(self.voices.len() - 1);
        self.voices[i].name.starts_with('b')
    }

    fn spell(&self, phrase: &Phrase) -> Spelled {
        let mut out = Spelled {
            ids: vec![0],
            of: vec![BEFORE],
        };
        let number = |c: char| {
            let at = LETTERS.chars().position(|l| l == c && l != '·');
            at.map(|n| n as i32)
        };
        let mut put = |c: char, of: usize| {
            if let Some(id) = number(c).filter(|_| out.ids.len() < MOST_LETTERS) {
                out.ids.push(id);
                out.of.push(of);
            }
        };
        let british = self.british(&phrase.own);
        let phones = &phrase.phones;
        for (i, p) in phones.iter().enumerate() {
            if p.what.is_pause() {
                put(',', i);
                put(' ', i);
                continue;
            }
            if i > 0 && p.is_start_of(Phone::WORD) && !phones[i - 1].what.is_pause() {
                put(' ', i);
            }
            if p.what.is_vowel() {
                match p.stress {
                    Stress::First => put('ˈ', i),
                    Stress::Second => put('ˌ', i),
                    Stress::None => {}
                }
            }
            let known = |w: &&str| w.chars().all(|c| number(c).is_some());
            let ways = [
                written(p.what, british),
                p.what.ipa(),
                written(p.what.nearest(), british),
            ];
            for c in ways.iter().find(|w| known(w)).unwrap_or(&"").chars() {
                put(c, i);
            }
        }
        put(if phrase.asks() { '?' } else { '.' }, AFTER);
        out.ids.push(0);
        out.of.push(AFTER);
        out
    }

    fn told(&self, ids: &[i32], own: &[f32; OWN]) -> Vec<(&str, Value)> {
        let speed = match self.names.speed_is_whole {
            true => whole(&[1], vec![1]),
            false => decimals(&[1], vec![1.0]),
        };
        let style = self.style(own, ids.len() - 2);
        vec![
            (
                self.names.letters.as_str(),
                whole(&[1, ids.len()], ids.to_vec()),
            ),
            (self.names.style.as_str(), decimals(&[1, STYLE], style)),
            (self.names.speed.as_str(), speed),
        ]
    }

    fn phrase(&self, phrase: &Phrase, wanted: &dyn Fn() -> bool) -> Result<Option<Said>, String> {
        let spelled = self.spell(phrase);
        let (ids, names) = (&spelled.ids, &self.names);
        let mut run = Partway::new(&self.net, self.told(ids, &phrase.own));
        let long = floats(run.to(&names.long)?)?;
        let sane = |v: &f32| {
            if v.is_finite() {
                v.clamp(0.0, 200.0)
            } else {
                1.0
            }
        };
        let shape = long.shape().to_vec();
        let long: Vec<f32> = long.iter().map(sane).collect();
        if long.len() != ids.len() {
            return Err("the network gives no length for each letter".into());
        }
        let per_second = RATE / HOP as f32;
        let (frames, starts) = lay_out(&spelled, &long, phrase, per_second);
        let n = frames.iter().sum::<f32>() as usize;
        if n == 0 || !wanted() {
            return Ok(None);
        }
        let used = match self.net.is_whole(&names.used) {
            true => whole(&shape, frames.iter().map(|&f| f as i32).collect()),
            false => decimals(&shape, frames),
        };
        run.put(&names.used, used);
        let mut pitch = None;
        if let Some(name) = &names.pitch {
            let found = floats(run.to(name)?)?;
            let mut hz = found.to_vec();
            if hz.len() == n * PITCHES {
                if !phrase.free {
                    tell(&mut hz, phrase, &starts);
                }
                pitch = Some(every_hop(&hz, per_second * PITCHES as f32));
            }
            run.put(name, decimals(found.shape(), hz));
        }
        for name in &names.ratios {
            if !wanted() {
                return Ok(None);
            }
            let mut found = floats(run.to(name)?)?;
            found.apply(|v| if v.is_finite() { *v } else { 0.0 });
            run.put(name, found.into());
        }
        if !wanted() {
            return Ok(None);
        }
        let samples = floats(run.to(&names.out)?)?.to_vec();
        let starts = starts.into_iter().map(|f| (f * HOP).min(samples.len()));
        Ok(Some(Said {
            starts: starts.collect(),
            samples,
            pitch,
        }))
    }
}

impl Says for Kokoro {
    fn say(&mut self, phrase: &Phrase, wanted: &Wanted<'_>) -> Result<Option<Said>, String> {
        self.phrase(phrase, &|| wanted.still())
    }
}

/// Under this the network does not voice a moment at all.
const VOICED: f32 = 10.0;

/// Put the notes in the place of its own melody. Not further from that than a
/// voice can go and still be itself: the rest of the way is moved afterwards.
fn tell(hz: &mut [f32], phrase: &Phrase, starts: &[usize]) {
    let mut voiced: Vec<f32> = hz.iter().copied().filter(|&h| h > 40.0).collect();
    if voiced.is_empty() {
        return;
    }
    voiced.sort_unstable_by(f32::total_cmp);
    let home = voiced[voiced.len() / 2];
    for (k, (p, notes)) in phrase.phones.iter().zip(&phrase.hz).enumerate() {
        let (from, to) = (starts[k] * PITCHES, (starts[k + 1] * PITCHES).min(hz.len()));
        let sung = p.what.is_vowel() || p.what.is_sonorant() && p.what.is_voiced();
        let its = hz.get_mut(from..to).unwrap_or_default();
        let n = its.len() as f32;
        for (f, hz) in its.iter_mut().enumerate() {
            if sung || *hz > VOICED {
                let note = notes[0] + (notes[1] - notes[0]) * f as f32 / n;
                *hz = note.clamp(home * 0.55, home * 2.0);
            }
        }
    }
}

/// A pitch every so often as one every [`HOP`](crate::sound::HOP).
fn every_hop(hz: &[f32], per_second: f32) -> Vec<f32> {
    let n = (hz.len() as f32 / per_second / crate::sound::HOP) as usize;
    let at = |f: usize| {
        let i = ((f as f32 * crate::sound::HOP * per_second) as usize).min(hz.len() - 1);
        Some(hz[i]).filter(|&h| h > 40.0).unwrap_or(0.0)
    };
    (0..n).map(at).collect()
}

/// One of our sounds as its makers' own dictionary writes it, in which some
/// pairs of letters are one capital.
fn written(p: Phoneme, british: bool) -> &'static str {
    use Phoneme as P;
    match p {
        P::EY => "A",
        P::AY => "I",
        P::AW => "W",
        P::OY => "Y",
        P::OW if british => "Q",
        P::OW => "O",
        P::ER if british => "ɜː",
        P::ER => "ɜɹ",
        P::AXR if british => "ə",
        P::AXR => "əɹ",
        P::AA if british => "ɑː",
        P::AO if british => "ɔː",
        P::IX => "ᵻ",
        P::CH => "ʧ",
        P::JH => "ʤ",
        P::TS => "ʦ",
        P::DZ => "ʣ",
        P::TJ => "ʨ",
        P::DJ => "ʥ",
        P::LX => "l",
        p => p.ipa(),
    }
}

#[cfg(test)]
mod tests;
