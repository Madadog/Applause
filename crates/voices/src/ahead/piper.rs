//! **Piper voices**: the most widely used of the small open ones, some forty
//! languages of them. A network of the kind called VITS in an `.onnx` file, and
//! beside it an `.onnx.json` that says what its letters are. Also the voices of
//! other programs that keep to the same form.
//!
//! VITS: J. Kim, J. Kong and J. Son, "Conditional Variational Autoencoder with
//! Adversarial Learning for End-to-End Text-to-Speech" (2021). What matters of
//! it here: the first part reads the phonemes and says for each how many frames
//! it lasts, rounding up; everything after that is worked out from those
//! numbers. So the network can be left at the step that rounds up, the only one
//! in it, and entered again with other numbers. That is how long a syllable is
//! sung. It has no say in the pitch, which is changed afterwards.
//!
//! The last and by far the longest part turns frames into samples and looks
//! only a little to either side. It is done a second or so at a time, which
//! keeps the memory down and lets a phrase be given up half way.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use applause_speech::{voice::OWN, Bank, Phone, Phoneme, Setting, Stress};
use rten::Value;
use rten_tensor::prelude::*;
use serde_json::Value as Json;

use super::letters::{lay_out, Spelled, AFTER, BEFORE};
use super::net::{decimals, floats, whole, Net, Partway};
use super::{About, Ahead, Noise, Phrase, Said, Says};
use crate::work::Wanted;

/// Frames of sound at a time, and how many on either side are worked out as
/// well and thrown away: more than the network looks.
const AT_ONCE: usize = 96;
const BESIDE: usize = 16;

struct Piper {
    net: Net,
    letters: Letters,
    rate: f32,
    speakers: usize,
    /// Samples to a frame.
    hop: usize,
    names: Names,
    length: f32,
}

/// What the places in the network are called.
struct Names {
    /// Going in: the letters, how many, the three scales, and who speaks.
    letters: String,
    count: String,
    scales: String,
    speaker: Option<String>,
    out: String,
    /// The frames for each letter, before and after they are rounded up.
    long: String,
    rounded: String,
    /// The noise the lengths and the sound are made from, and what the second
    /// is as large as.
    length_noise: Option<String>,
    noise: Option<(String, String)>,
    /// What goes into the last part.
    frames: Option<String>,
}

/// Where its settings are in `own`.
const VARIATION: usize = 0;
const RHYTHM: usize = 1;

pub(crate) fn open(path: &Path) -> Result<Arc<dyn Bank>, String> {
    let beside = path.with_file_name(format!("{}.json", crate::file_name(path)));
    let text = std::fs::read(&beside).map_err(|_| {
        format!(
            "{} needs the file that came with it, {}, in the same folder",
            crate::file_name(path),
            crate::file_name(&beside)
        )
    })?;
    let config: Json = serde_json::from_slice(&text)
        .map_err(|e| format!("{} is damaged: {e}", crate::file_name(&beside)))?;
    let letters = Letters::read(&config)?;
    let rate = config["audio"]["sample_rate"].as_f64().unwrap_or(22_050.0) as f32;
    if !(8000.0..=crate::grains::FASTEST).contains(&rate) {
        return Err(format!(
            "{} is at a sample rate that makes no sense",
            crate::file_name(path)
        ));
    }
    let net = Net::open(path)?;
    let names = Names::find(&net)?;
    let speakers = names.speaker.as_ref().map_or(1, |_| {
        config["num_speakers"]
            .as_u64()
            .unwrap_or(1)
            .clamp(1, 100_000) as usize
    });
    let scale = |name: &str, usual: f64| config["inference"][name].as_f64().unwrap_or(usual) as f32;
    let mut settings = Vec::new();
    if speakers > 1 {
        settings.push(Setting {
            name: "Speaker",
            least: 0.0,
            most: (speakers - 1) as f32,
            usual: 0.0,
            names: &[],
        });
    }
    settings.extend([
        super::from_0_to_1("Variation", scale("noise_scale", 0.667)),
        super::from_0_to_1("Rhythm variation", scale("noise_w", 0.8)),
        super::from_0_to_1("Own melody", 1.0),
    ]);
    let mut piper = Piper {
        net,
        letters,
        rate,
        speakers,
        hop: 256,
        names,
        length: scale("length_scale", 1.0).clamp(0.2, 5.0),
    };
    let mut own = [0.0; OWN];
    for (own, s) in own.iter_mut().zip(&settings) {
        *own = s.usual;
    }
    let hello = [Phoneme::HH, Phoneme::AH, Phoneme::L, Phoneme::O].map(Phone::new);
    let home = piper.try_out(hello.to_vec(), own)?;
    let about = About {
        name: name(&config, path),
        rate,
        own_melody: settings.len() - 1,
        settings: super::settings(settings),
        speakers: speaker_names(&config, speakers),
        pitch: Some(home).filter(|&hz| hz > 0.0),
    };
    Ahead::open(about, piper)
}

fn name(config: &Json, path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let language = config["language"]["name_english"].as_str().unwrap_or("");
    // `en_US-ljspeech-medium`
    let mut parts = stem.split('-');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(_), Some(name), Some(quality)) if !language.is_empty() => {
            format!("{name} ({language}, {quality})")
        }
        _ => stem.into_owned(),
    }
}

fn speaker_names(config: &Json, n: usize) -> Vec<String> {
    if n < 2 {
        return Vec::new();
    }
    let mut names: Vec<String> = (0..n).map(|i| format!("Speaker {}", i + 1)).collect();
    for (name, id) in config["speaker_id_map"].as_object().into_iter().flatten() {
        let id = id.as_u64().and_then(|i| usize::try_from(i).ok());
        if let Some(place) = id.and_then(|i| names.get_mut(i)) {
            *place = name.clone();
        }
    }
    names
}

impl Names {
    fn find(net: &Net) -> Result<Self, String> {
        let o = &net.outline;
        let strange = || "this is an ONNX network, but not a Piper voice".to_string();
        let [letters, count, scales, rest @ ..] = &o.inputs[..] else {
            return Err(strange());
        };
        let out = o.outputs.first().ok_or_else(strange)?;
        let round = o.only("Ceil").ok_or_else(strange)?;
        let (Some(long), Some(rounded)) = (round.from.first(), round.to.first()) else {
            return Err(strange());
        };
        let there = |name: &String| net.has(name).then(|| name.clone());
        let mut noises = o.all("RandomNormalLike").chain(o.all("RandomNormal"));
        let (first, second) = (noises.next(), noises.next());
        let pair = |s: &super::net::Step| Some((there(s.from.first()?)?, there(s.to.first()?)?));
        // The last part begins with the last plain filter before the first that
        // makes samples out of frames.
        let up = o.steps.iter().position(|s| s.does == "ConvTranspose");
        let before = up.and_then(|up| {
            let filters = o.steps[..up].iter().enumerate().rev();
            // With several speakers there are two: the frames', and who speaks.
            filters
                .filter(|(_, s)| s.does == "Conv")
                .take(2)
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
                .into()
        });
        let begins: Vec<usize> = before.unwrap_or_default();
        let speaker = rest.first().cloned();
        let frame_filter = match speaker {
            Some(_) => begins.iter().min(),
            None => begins.first(),
        };
        let frames = frame_filter.and_then(|&i| there(o.steps[i].from.first()?));
        Ok(Self {
            letters: letters.clone(),
            count: count.clone(),
            scales: scales.clone(),
            out: out.clone(),
            long: long.clone(),
            rounded: rounded.clone(),
            length_noise: first
                .filter(|_| second.is_some())
                .and_then(|s| there(s.to.first()?)),
            noise: second.or(first).and_then(pair),
            frames,
            speaker,
        })
    }
}

impl Piper {
    /// Say something, to find out whether it can be said and how much sound a
    /// frame is; and at what pitch.
    fn try_out(&mut self, phones: Vec<Phone>, own: [f32; OWN]) -> Result<f32, String> {
        let phrase = Phrase::of(phones, own);
        let letters = self.letters.spell(&phrase);
        let long = vec![4.0; letters.ids.len()];
        let mut run = self.begin(&letters.ids, &own);
        let samples = self.sound(&mut run, &long, &|| true)?;
        let samples = samples.unwrap_or_default().len();
        self.hop = samples / (4 * letters.ids.len());
        let frame = self.hop as f32 / self.rate;
        let even = samples == self.hop * 4 * letters.ids.len();
        if !even || !(0.002..0.1).contains(&frame) {
            return Err(
                "this network is not a voice that can be told how long to make each sound".into(),
            );
        }
        let said = self.phrase(&phrase, &|| true)?.ok_or("nothing was said")?;
        Ok(crate::sound::Sound::new(&said.samples, self.rate, None).usual_pitch())
    }

    fn own(&self, own: &[f32; OWN], which: usize) -> f32 {
        own[which + usize::from(self.speakers > 1)].clamp(0.0, 2.0)
    }

    /// What every part of it is told.
    fn told(&self, ids: &[i32], own: &[f32; OWN]) -> Vec<(&str, Value)> {
        let scales = [self.own(own, VARIATION), self.length, self.own(own, RHYTHM)];
        let mut out = vec![
            (
                self.names.letters.as_str(),
                whole(&[1, ids.len()], ids.to_vec()),
            ),
            (
                self.names.count.as_str(),
                whole(&[1], vec![ids.len() as i32]),
            ),
            (self.names.scales.as_str(), decimals(&[3], scales.to_vec())),
        ];
        if let Some(name) = &self.names.speaker {
            let who = (own[0].max(0.0) as usize).min(self.speakers - 1);
            out.push((name, whole(&[1], vec![who as i32])));
        }
        out
    }

    fn begin(&self, ids: &[i32], own: &[f32; OWN]) -> Partway<'_> {
        let mut told = self.told(ids, own);
        if let Some(name) = &self.names.length_noise {
            let noise = Noise::new(11).some(2 * ids.len());
            told.push((name, decimals(&[1, 2, ids.len()], noise)));
        }
        Partway::new(&self.net, told)
    }

    /// How many frames it would itself give to each letter.
    fn lengths(&self, run: &mut Partway<'_>, letters: usize) -> Result<Vec<f32>, String> {
        let sane = |v: &f32| {
            if v.is_finite() {
                v.clamp(0.0, 400.0)
            } else {
                1.0
            }
        };
        let long = floats(run.to(&self.names.long)?)?;
        match long.len() == letters {
            true => Ok(long.iter().map(sane).collect()),
            false => Err("the network gives no length for each letter".into()),
        }
    }

    /// The sound of it, with so many frames to each letter.
    fn sound(
        &self,
        run: &mut Partway<'_>,
        long: &[f32],
        wanted: &dyn Fn() -> bool,
    ) -> Result<Option<Vec<f32>>, String> {
        let names = &self.names;
        run.put(&names.rounded, decimals(&[1, 1, long.len()], long.to_vec()));
        if let Some((as_large, noise)) = &names.noise {
            let like = floats(run.to(as_large)?)?;
            let some = Noise::new(29).some(like.len());
            run.put(noise, decimals(like.shape(), some));
            run.put(as_large, like.into());
        }
        if !wanted() {
            return Ok(None);
        }
        let Some(middle) = &names.frames else {
            return Ok(Some(floats(run.to(&names.out)?)?.to_vec()));
        };
        let z = floats(run.to(middle)?)?;
        let &[1, wide, n] = z.shape() else {
            return Err("the network works in a way not known here".into());
        };
        if n != long.iter().sum::<f32>() as usize {
            return Err("the network does not keep to the lengths it is told".into());
        }
        let z = z.to_vec();
        let mut out = Vec::with_capacity(n * self.hop);
        for from in (0..n).step_by(AT_ONCE) {
            if !wanted() {
                return Ok(None);
            }
            let to = (from + AT_ONCE).min(n);
            let (a, b) = (from.saturating_sub(BESIDE), (to + BESIDE).min(n));
            let part = (0..wide).flat_map(|row| &z[row * n + a..row * n + b]);
            run.put(middle, decimals(&[1, wide, b - a], part.copied().collect()));
            let piece = floats(run.to(&names.out)?)?.to_vec();
            let hop = piece.len() / (b - a);
            out.extend(&piece[(from - a) * hop..(to - a) * hop]);
        }
        Ok(Some(out))
    }

    fn phrase(&self, phrase: &Phrase, wanted: &dyn Fn() -> bool) -> Result<Option<Said>, String> {
        let spelled = self.letters.spell(phrase);
        let mut run = self.begin(&spelled.ids, &phrase.own);
        let natural = self.lengths(&mut run, spelled.ids.len())?;
        if !wanted() {
            return Ok(None);
        }
        let per_second = self.rate / self.hop as f32;
        let (long, starts) = lay_out(&spelled, &natural, phrase, per_second);
        let Some(samples) = self.sound(&mut run, &long, wanted)? else {
            return Ok(None);
        };
        let starts = starts
            .into_iter()
            .map(|f| (f * self.hop).min(samples.len()))
            .collect();
        Ok(Some(Said {
            samples,
            starts,
            pitch: None,
        }))
    }
}

impl Says for Piper {
    fn say(&mut self, phrase: &Phrase, wanted: &Wanted<'_>) -> Result<Option<Said>, String> {
        self.phrase(phrase, &|| wanted.still())
    }
}

/// The letters a voice knows, and how its language writes our sounds in them.
struct Letters {
    ids: HashMap<String, Vec<i32>>,
    accent: Accent,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Accent {
    American,
    British,
    /// One that tells long vowels from short, and one that does not.
    Long,
    Plain,
}

impl Letters {
    fn read(config: &Json) -> Result<Self, String> {
        let map = config["phoneme_id_map"].as_object();
        let map = map.ok_or(
            "the file beside the voice does not say what its letters are: is it a Piper voice?",
        )?;
        if config["phoneme_type"].as_str() == Some("text") {
            return Err(
                "this voice reads letters, not sounds, so it cannot be told what to say here"
                    .into(),
            );
        }
        let mut ids = HashMap::new();
        for (letter, list) in map {
            let one = |v: &Json| {
                v.as_i64()
                    .and_then(|v| i32::try_from(v).ok())
                    .filter(|v| *v >= 0)
            };
            let list: Option<Vec<i32>> = list.as_array().into_iter().flatten().map(one).collect();
            if let Some(list) = list.filter(|l| !l.is_empty()) {
                ids.insert(letter.clone(), list);
            }
        }
        let voice = config["espeak"]["voice"].as_str().unwrap_or("");
        let family = config["language"]["family"].as_str().unwrap_or(voice);
        let accent = match (family.get(..2).unwrap_or(""), voice) {
            ("en", "en-gb" | "en-gb-x-rp" | "en-gb-scotland") => Accent::British,
            ("en", _) => Accent::American,
            (
                "de" | "nl" | "sv" | "da" | "no" | "nb" | "fi" | "hu" | "cs" | "sk" | "is" | "lv"
                | "lb" | "ar" | "hi" | "fa",
                _,
            ) => Accent::Long,
            _ => Accent::Plain,
        };
        let out = Self { ids, accent };
        match ["a", "i", "s", "t", "n"]
            .iter()
            .all(|l| out.ids.contains_key(*l))
        {
            true => Ok(out),
            false => Err("the letters of this voice are of a kind not known here".into()),
        }
    }

    fn spell(&self, phrase: &Phrase) -> Spelled {
        let phones = &phrase.phones;
        let mut out = Spelled {
            ids: Vec::new(),
            of: Vec::new(),
        };
        self.put("^", BEFORE, &mut out);
        for (i, p) in phones.iter().enumerate() {
            if p.what.is_pause() {
                self.put(",", i, &mut out);
                self.put(" ", i, &mut out);
                continue;
            }
            if i > 0 && p.is_start_of(Phone::WORD) && !phones[i - 1].what.is_pause() {
                self.put(" ", i, &mut out);
            }
            if p.what.is_vowel() {
                match p.stress {
                    Stress::First => self.put("ˈ", i, &mut out),
                    Stress::Second => self.put("ˌ", i, &mut out),
                    Stress::None => true,
                };
            }
            let written = |p: &Phone| self.accent.written(p);
            let near = Phone {
                what: p.what.nearest(),
                ..*p
            };
            let known = |w: &String| {
                w.chars()
                    .all(|c| self.ids.contains_key(c.encode_utf8(&mut [0; 4]) as &str))
            };
            let ways = [
                written(p),
                p.what.ipa().to_string(),
                written(&near),
                near.what.ipa().to_string(),
            ];
            for c in ways.into_iter().find(known).unwrap_or_default().chars() {
                self.put(c.encode_utf8(&mut [0; 4]), i, &mut out);
            }
        }
        self.put(if phrase.asks() { "?" } else { "." }, AFTER, &mut out);
        if let Some(end) = self.ids.get("$") {
            out.ids.push(end[0]);
            out.of.push(AFTER);
        }
        out
    }

    /// A letter, and the nothing that goes between letters.
    fn put(&self, letter: &str, of: usize, to: &mut Spelled) -> bool {
        let Some(ids) = self.ids.get(letter) else {
            return false;
        };
        for id in ids.iter().chain(self.ids.get("_").into_iter().flatten()) {
            to.ids.push(*id);
            to.of.push(of);
        }
        true
    }
}

impl Accent {
    /// One of our sounds as these voices were taught to read it, which is as
    /// the espeak program writes that language.
    fn written(self, p: &Phone) -> String {
        use Phoneme as P;
        let leaned = p.stress != Stress::None;
        let english = matches!(self, Accent::American | Accent::British);
        let fixed = match (self, p.what) {
            (_, P::IX) if english => "ᵻ",
            (_, P::AA) if english => "ɑː",
            (_, P::AO) if english => "ɔː",
            (_, P::UW) if english => "uː",
            (_, P::IY) if english => return if leaned { "iː" } else { "i" }.into(),
            (Accent::American, P::ER) => return if leaned { "ɜː" } else { "ɚ" }.into(),
            (Accent::British, P::ER) => "ɜː",
            (Accent::British, P::AXR) => "ə",
            (Accent::British, P::OW) => "əʊ",
            (_, P::LX) => "l",
            (Accent::Long, P::IY | P::UW | P::E | P::O | P::YY | P::OE) if leaned => {
                return format!("{}ː", p.what.ipa());
            }
            // Short and long are two sounds there, and only the length tells
            // which was meant.
            (Accent::Long, P::A) if p.long > 0.24 => "aː",
            _ => p.what.ipa(),
        };
        fixed.to_string()
    }
}

#[cfg(test)]
mod tests;
