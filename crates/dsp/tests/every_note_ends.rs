//! **Every note ends.** Each instrument built in, with each sound it comes
//! with, falls silent once every key and the sustain pedal are up, whatever
//! order a keyboard, a sequencer or the engine says it in.
//!
//! The engine puts every live message on the first frame of the next block, so
//! a quick tap is a note-on and its note-off on one frame, and a key struck
//! again is an off and an on. A sequencer overlaps two notes of one pitch.
//! Stop, a locate and a panic end what sounds with `all_notes_off`, or a
//! controller, and send no offs at all. Each of those is played to each sound
//! here and then nothing: whatever is still sounding a release later than the
//! sound's own is a note left on. So is every knob turned while keys are down,
//! and every way of voicing (mono, legato, unison, how many voices) taken up
//! and put down again while they are.
//!
//! How long a release is is measured, not assumed: the same keys struck at
//! once, held and let go the plainest way, and the time until the output stays
//! under [`FLOOR`]. A pattern must be as quiet by that long after its last
//! event, and a [`margin`] more. A sound that does not fall quiet at all rings
//! on by design and is named in [`RINGS_ON`], so that a new one is noticed.
//!
//! The table is every [`BuiltinId`] that is an instrument, by a match with no
//! wildcard, and the SoundFont player; so an instrument added to the shelf does
//! not build until it says here what its sounds are, and
//! `every_instrument_is_played_here` fails until it has a test of its own.
//!
//! Hosts hand at most [`MAX_BLOCK`] frames to a plugin and split anything
//! longer (a 4096-frame period is eight blocks of 512), so the sizes played are
//! 1, 64 and [`MAX_BLOCK`], and in blocks of 512 every event is on a block's
//! last frame.
//!
//! `print_the_tails` and `print_the_margins` say what the numbers here rest on.

use applause_dsp_shared as _;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use applause_dsp::{
    drums, modular, retro, shelf, soundfont, spectral, speech, strings, synth, winds,
};
use applause_plugin::{BuiltinId, NoteEvent, ParamInfo, Plugin, PluginKind, MAX_BLOCK};

const RATE: f32 = 48_000.0;
/// Under this, in either channel, is silence: -80 dBFS.
const FLOOR: f32 = 1e-4;
/// The longest release looked for, in seconds; past it a sound rings on.
const LONGEST: f32 = 20.0;
/// Patterns are written in these: 64 ms, a whole number of blocks of every size.
const U: usize = 3072;

/// How much longer than its release a sound may take to fall quiet after a
/// pattern, in frames: a little, and more for a long release, where a level a
/// little higher crosses the floor a good deal later. See `print_the_margins`.
fn margin(tail: usize) -> usize {
    frames(1.0) + tail
}

/// Sounds that do not fall quiet within [`LONGEST`] of a note let go, by
/// design: instrument and sound.
const RINGS_ON: &[(&str, &str)] = &[
    // A drone: its amplifier is held open.
    ("Semi-Modular", "Fifths Drone"),
    // An LFO opens the envelopes, or a function generator loops, for as long
    // as the voice runs: patches that play themselves once a key wakes them.
    ("Semi-Modular", "Random Steps"),
    ("Semi-Modular", "Fifth Arpeggio"),
    ("Semi-Modular", "Bouncing Function"),
    // A harp in a hall that rings for longer than is looked for.
    ("Strings", "Cathedral Harp"),
];

/// Notes this finds left on that are not fixed yet: instrument, sound and
/// pattern. Each is to come off the list as it is.
const NOT_YET: &[(&str, &str, &str)] = &[];

// ---------------------------------------------------------------------------
// The table
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Instrument {
    Builtin(BuiltinId),
    SoundFont,
}

impl Instrument {
    fn all() -> Vec<Instrument> {
        let shelf = BuiltinId::ALL
            .into_iter()
            // What is outside the machine is not heard here.
            .filter(|id| id.kind() == PluginKind::Instrument && *id != BuiltinId::External);
        shelf
            .map(Instrument::Builtin)
            .chain([Instrument::SoundFont])
            .collect()
    }

    fn name(self) -> &'static str {
        match self {
            Instrument::Builtin(id) => id.display_name(),
            Instrument::SoundFont => "SoundFont",
        }
    }

    fn make(self) -> Box<dyn Plugin> {
        match self {
            Instrument::Builtin(id) => applause_dsp::make(id),
            Instrument::SoundFont => Box::new(soundfont::SoundFontPlayer::new(bank())),
        }
    }

    /// The most notes it sounds at once, or near enough: the keys struck to
    /// be more than its voices are a dozen more than this.
    fn voices(self) -> usize {
        let id = match self {
            Instrument::Builtin(id) => id,
            Instrument::SoundFont => return 64,
        };
        match id {
            BuiltinId::PolySynth | BuiltinId::Retro | BuiltinId::Modular | BuiltinId::Spectral => {
                16
            }
            BuiltinId::Speech | BuiltinId::Strings | BuiltinId::Winds => 32,
            BuiltinId::DrumMachine => 40,
            BuiltinId::Fm
            | BuiltinId::Wavetable
            | BuiltinId::ElectricPiano
            | BuiltinId::Organ
            | BuiltinId::Machinery => 16,
            BuiltinId::Sampler => 32,
            BuiltinId::Gain
            | BuiltinId::LowPass
            | BuiltinId::Delay
            | BuiltinId::Filter
            | BuiltinId::Eq
            | BuiltinId::Compressor
            | BuiltinId::Gate
            | BuiltinId::Reverb
            | BuiltinId::Saturator
            | BuiltinId::Chorus
            | BuiltinId::Flanger
            | BuiltinId::StereoUtil
            | BuiltinId::Machine(_)
            | BuiltinId::Shaper(_)
            | BuiltinId::GuitarAmp
            | BuiltinId::Room
            | BuiltinId::DrumBus
            | BuiltinId::Section
            | BuiltinId::Limiter
            | BuiltinId::Multiband
            | BuiltinId::Transient
            | BuiltinId::Convolution
            | BuiltinId::Granular
            | BuiltinId::Glitch
            | BuiltinId::VocalTune
            | BuiltinId::Split
            | BuiltinId::Vocoder
            | BuiltinId::DeEsser
            | BuiltinId::NoiseRemover
            | BuiltinId::External => unreachable!("{id:?} makes no notes of its own"),
        }
    }

    /// More keys than it has voices, around the middle of the keyboard.
    fn crowd(self) -> std::ops::Range<u8> {
        let n = (self.voices() + 12).min(120) as u8;
        let from = 64 - n / 2;
        from..from + n
    }

    /// Every sound it comes with, as the parameters it sets; the first is how
    /// it starts.
    fn sounds(self) -> Vec<Sound> {
        let sound = |name: &str, sets: Vec<(u32, f32)>| Sound {
            instrument: self,
            name: name.to_string(),
            sets,
        };
        let id = match self {
            Instrument::Builtin(id) => id,
            Instrument::SoundFont => return chosen(self, 0),
        };
        let mut out = vec![sound("as it starts", Vec::new())];
        match id {
            BuiltinId::PolySynth => {
                let all = synth::presets::all().iter();
                out.extend(all.map(|p| sound(p.name, p.sets.clone())));
            }
            BuiltinId::DrumMachine => return chosen(self, drums::param::KIT),
            BuiltinId::Retro => {
                let all = retro::presets::SOUNDS.iter();
                out.extend(all.map(|s| sound(s.name, s.params())));
            }
            BuiltinId::Speech => {
                let all = speech::presets::SOUNDS.iter();
                out.extend(all.map(|s| sound(s.name, s.params())));
            }
            BuiltinId::Strings => {
                let all = strings::instruments::INSTRUMENTS.iter();
                out.extend(all.map(|i| sound(i.name, i.params())));
            }
            BuiltinId::Winds => {
                let all = winds::instruments::INSTRUMENTS.iter();
                out.extend(all.map(|i| sound(i.name, i.params())));
            }
            BuiltinId::Modular => {
                let all = modular::presets::all().iter();
                out.extend(all.map(|p| sound(p.name, p.sets.clone())));
            }
            BuiltinId::Spectral => {
                let all = spectral::presets::PRESETS.iter();
                out.extend(all.map(|p| sound(p.name, p.sets.clone())));
            }
            BuiltinId::Fm
            | BuiltinId::Wavetable
            | BuiltinId::Sampler
            | BuiltinId::ElectricPiano
            | BuiltinId::Organ
            | BuiltinId::Machinery => {
                let all = shelf::presets(id).iter();
                out.extend(all.map(|p| sound(p.name, p.sets.clone())));
            }
            BuiltinId::Gain
            | BuiltinId::LowPass
            | BuiltinId::Delay
            | BuiltinId::Filter
            | BuiltinId::Eq
            | BuiltinId::Compressor
            | BuiltinId::Gate
            | BuiltinId::Reverb
            | BuiltinId::Saturator
            | BuiltinId::Chorus
            | BuiltinId::Flanger
            | BuiltinId::StereoUtil
            | BuiltinId::Machine(_)
            | BuiltinId::Shaper(_)
            | BuiltinId::GuitarAmp
            | BuiltinId::Room
            | BuiltinId::DrumBus
            | BuiltinId::Section
            | BuiltinId::Limiter
            | BuiltinId::Multiband
            | BuiltinId::Transient
            | BuiltinId::Convolution
            | BuiltinId::Granular
            | BuiltinId::Glitch
            | BuiltinId::VocalTune
            | BuiltinId::Split
            | BuiltinId::Vocoder
            | BuiltinId::DeEsser
            | BuiltinId::NoiseRemover
            | BuiltinId::External => unreachable!("{id:?} makes no notes of its own"),
        }
        out
    }
}

/// One sound for each named value of parameter `id`.
fn chosen(instrument: Instrument, id: u32) -> Vec<Sound> {
    let infos = instrument.make().params();
    let info = infos
        .iter()
        .find(|i| i.id == id)
        .expect("the parameter is there");
    let each = info.choices.iter().map(|(v, name)| Sound {
        instrument,
        name: name.clone(),
        sets: vec![(id, *v)],
    });
    each.collect()
}

/// A SoundFont of a sine and a drum, made once for every test.
fn bank() -> Arc<soundfont::Bank> {
    static BANK: OnceLock<Arc<soundfont::Bank>> = OnceLock::new();
    let bank = BANK.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bank.sf2");
        soundfont::testing::basic(&path).unwrap();
        soundfont::load(&path).unwrap()
    });
    Arc::clone(bank)
}

#[derive(Clone, Debug)]
struct Sound {
    instrument: Instrument,
    name: String,
    sets: Vec<(u32, f32)>,
}

impl Sound {
    fn rings_on(&self) -> bool {
        RINGS_ON.contains(&(self.instrument.name(), self.name.as_str()))
    }
}

// ---------------------------------------------------------------------------
// Playing
// ---------------------------------------------------------------------------

/// Something done to the instrument, at a frame. A note event goes into the
/// block its frame falls in; anything else is done between blocks, before the
/// block its frame falls in, as a host does it.
#[derive(Clone, Debug)]
enum Do {
    Note(NoteEvent),
    AllOff,
    Prepare,
    Set(u32, f32),
    /// Another sound: what it names, and everything it does not name back
    /// where it rests, as the app puts a preset on.
    Load(Vec<(u32, f32)>),
}

#[derive(Clone, Debug, Default)]
struct Script {
    steps: Vec<(usize, Do)>,
}

impl Script {
    fn at(mut self, t: usize, what: impl IntoIterator<Item = Do>) -> Self {
        self.steps.extend(what.into_iter().map(|d| (t, d)));
        self
    }

    /// The frame of the last thing done.
    fn last(&self) -> usize {
        self.steps.iter().map(|(t, _)| *t).max().unwrap_or(0)
    }

    /// Everything `by` frames later.
    fn shifted(&self, by: usize) -> Script {
        let steps = self.steps.iter().map(|(t, d)| (t + by, d.clone()));
        Script {
            steps: steps.collect(),
        }
    }
}

fn on(pitch: u8) -> Do {
    Do::Note(NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 0.8,
        channel: 0,
    })
}

fn off(pitch: u8) -> Do {
    Do::Note(NoteEvent::Off { frame: 0, pitch, channel: 0 })
}

/// `pitch` going on from `from`, as a note of a phrase does: the slur, the end
/// of the one and the beginning of the other.
fn slur(from: u8, pitch: u8) -> [Do; 3] {
    let slur = NoteEvent::Slur { frame: 0, pitch, from };
    [Do::Note(slur), off(from), on(pitch)]
}

fn cc(controller: u8, value: u8) -> Do {
    Do::Note(NoteEvent::Cc {
        frame: 0,
        controller,
        value,
        channel: 0,
    })
}

fn pedal(down: bool) -> Do {
    cc(64, if down { 127 } else { 0 })
}

/// What came out: the louder channel's magnitude, a sample at a time.
struct Heard {
    out: Vec<f32>,
}

impl Heard {
    /// The last sample at or after `from` above `floor`.
    fn last_loud(&self, from: usize, floor: f32) -> Option<usize> {
        let from = from.min(self.out.len());
        (self.out[from..].iter().rposition(|v| *v > floor)).map(|k| from + k)
    }

    fn peak(&self, from: usize, to: usize) -> f32 {
        let to = to.min(self.out.len());
        let from = from.min(to);
        self.out[from..to].iter().fold(0.0, |a, v| a.max(*v))
    }
}

/// `sound`, prepared and set, played `script` in blocks of `block` for `len`
/// frames, or until it has been quiet for `quiet` frames after the script's
/// last step.
fn play(sound: &Sound, script: &Script, block: usize, len: usize, quiet: usize) -> Heard {
    let mut p = sound.instrument.make();
    p.prepare(RATE, MAX_BLOCK);
    let rest: Vec<(u32, f32)> = p.params().iter().map(|i| (i.id, i.value)).collect();
    for &(id, v) in &sound.sets {
        p.set_param(id, v);
    }
    let mut steps = script.steps.clone();
    steps.sort_by_key(|(t, _)| *t);
    let last = script.last();
    let (mut l, mut r) = (vec![0.0f32; block], vec![0.0f32; block]);
    let mut events = Vec::with_capacity(256);
    let mut out = Vec::with_capacity(len);
    let (mut t, mut k, mut loud) = (0, 0, 0);
    while t < len {
        let n = block.min(len - t);
        events.clear();
        while k < steps.len() && steps[k].0 < t + n {
            match &steps[k].1 {
                Do::Note(ev) => events.push(ev.on_frame((steps[k].0.max(t) - t) as u32)),
                Do::AllOff => p.all_notes_off(),
                Do::Prepare => p.prepare(RATE, MAX_BLOCK),
                Do::Set(id, v) => p.set_param(*id, *v),
                Do::Load(sets) => {
                    // What it names, and then what it does not, as the app
                    // moves them.
                    let unnamed = rest.iter().filter(|r| sets.iter().all(|s| s.0 != r.0));
                    sets.iter()
                        .chain(unnamed)
                        .for_each(|&(id, v)| p.set_param(id, v));
                }
            }
            k += 1;
        }
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        p.process(&mut l[..n], &mut r[..n], &events);
        for j in 0..n {
            let v = l[j].abs().max(r[j].abs());
            // Not a number is as loud as can be.
            let v = if v.is_finite() { v } else { f32::MAX };
            if v > FLOOR {
                loud = t + j;
            }
            out.push(v);
        }
        t += n;
        if t > last && t - last.max(loud) > quiet {
            break;
        }
    }
    Heard { out }
}

fn secs(frames: usize) -> f32 {
    frames as f32 / RATE
}

fn frames(secs: f32) -> usize {
    (secs * RATE) as usize
}

// ---------------------------------------------------------------------------
// How long a sound takes to fall quiet
// ---------------------------------------------------------------------------

/// The keys a script strikes, each once.
fn struck(script: &Script) -> Vec<u8> {
    let mut keys: Vec<u8> = (script.steps.iter())
        .filter_map(|(_, d)| match d {
            Do::Note(NoteEvent::On { pitch, .. }) => Some(*pitch),
            _ => None,
        })
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// How long `sound` takes to fall quiet after `keys` are struck at once, held
/// for a quarter of a second and let go, with `before` done first: in frames
/// from the release, or `None` if it does not within [`LONGEST`]. Done once
/// it has been quiet for `quiet` frames.
fn release(sound: &Sound, keys: &[u8], before: &[Do], quiet: usize) -> Option<usize> {
    let script = Script::default()
        .at(0, before.iter().cloned())
        .at(U, keys.iter().map(|&k| on(k)))
        .at(U + frames(0.25), keys.iter().map(|&k| off(k)));
    let last = script.last();
    let heard = play(sound, &script, MAX_BLOCK, last + frames(LONGEST), quiet);
    let tail = heard.last_loud(last, FLOOR).map_or(0, |at| at - last);
    (heard.out.len() < last + frames(LONGEST)).then_some(tail)
}

/// The releases of one sound, measured as they are wanted.
struct Tails<'a> {
    sound: &'a Sound,
    before: Vec<Do>,
    known: HashMap<Vec<u8>, Option<usize>>,
}

impl<'a> Tails<'a> {
    fn new(sound: &'a Sound, before: &[Do]) -> Self {
        Self {
            sound,
            before: before.to_vec(),
            known: HashMap::new(),
        }
    }

    /// How long the sound takes to fall quiet after `keys`: the longest of
    /// them struck at once and each struck alone. Voices taken from each
    /// other end sooner than one left to ring, and some keys of a piano or a
    /// kit ring far longer than others. Of many keys, every fourth is
    /// struck alone, and the highest, where a piano's strings have no
    /// dampers: neighbours ring alike, and a release measured short can only
    /// fail a test, not pass one.
    fn of(&mut self, keys: &[u8]) -> Option<usize> {
        let mut longest = self.measured(keys, frames(0.75))?;
        let step = if keys.len() > 8 { 4 } else { 1 };
        if keys.len() > 1 {
            for &k in keys.iter().step_by(step).chain(keys.last()) {
                longest = longest.max(self.measured(&[k], frames(0.4))?);
            }
        }
        Some(longest)
    }

    fn measured(&mut self, keys: &[u8], quiet: usize) -> Option<usize> {
        let (sound, before) = (self.sound, &self.before);
        *(self.known.entry(keys.to_vec())).or_insert_with(|| release(sound, keys, before, quiet))
    }
}

// ---------------------------------------------------------------------------
// The patterns
// ---------------------------------------------------------------------------

struct Pattern {
    name: &'static str,
    script: Script,
    /// A stretch, in frames, that must not be silent beside the stretch
    /// before it: a key struck again keeps sounding.
    sounds: Option<(usize, usize)>,
    /// Whether it puts on another sound, whose release is waited for too.
    other: bool,
}

const P: u8 = 60;
const CHORD: [u8; 3] = [60, 64, 67];

fn chord(each: fn(u8) -> Do) -> impl Iterator<Item = Do> {
    CHORD.into_iter().map(each)
}

fn pattern(name: &'static str, script: Script) -> Pattern {
    Pattern {
        name,
        script,
        sounds: None,
        other: false,
    }
}

/// Everything a keyboard, a sequencer and the engine are known to say, with
/// `crowd` the keys struck to be more than there are voices. The sound `next`
/// is put on in the middle of one of them.
fn patterns(next: Option<&Sound>, crowd: std::ops::Range<u8>) -> Vec<Pattern> {
    let s = Script::default;
    let crowd = || crowd.clone();
    let mut out = vec![
        pattern("a tap: on and off on one frame", s().at(U, [on(P), off(P)])),
        pattern(
            "on, off and on again on one frame, then off",
            s().at(U, [on(P), off(P), on(P)]).at(3 * U, [off(P)]),
        ),
        Pattern {
            sounds: Some((4 * U, 8 * U)),
            ..pattern(
                "a key struck again: off and on on one frame, then off",
                s().at(U, [on(P)])
                    .at(4 * U, [off(P), on(P)])
                    .at(8 * U, [off(P)]),
            )
        },
        pattern(
            "struck twice and let go once",
            s().at(U, [on(P)]).at(2 * U, [on(P)]).at(4 * U, [off(P)]),
        ),
        pattern(
            "struck twice on one frame and let go once",
            s().at(U, [on(P), on(P)]).at(3 * U, [off(P)]),
        ),
        pattern(
            "two notes of one pitch overlapping",
            s().at(U, [on(P)])
                .at(2 * U, [on(P)])
                .at(4 * U, [off(P)])
                .at(5 * U, [off(P)]),
        ),
        pattern(
            "an end nothing began, then a note",
            s().at(U, [off(P), on(P)]).at(3 * U, [off(P)]),
        ),
        pattern(
            "legato, the first key up first",
            s().at(U, [on(60)])
                .at(2 * U, [on(62)])
                .at(3 * U, [off(60)])
                .at(4 * U, [off(62)]),
        ),
        pattern(
            "legato, the last key up first",
            s().at(U, [on(60)])
                .at(2 * U, [on(62)])
                .at(3 * U, [off(62)])
                .at(4 * U, [off(60)]),
        ),
        pattern(
            "a trill",
            s().at(U, [on(60)])
                .at(2 * U, [on(62)])
                .at(3 * U, [off(62), on(62)])
                .at(4 * U, [off(60), off(62)]),
        ),
        pattern(
            "a phrase",
            s().at(U, [on(60)])
                .at(2 * U, slur(60, 62))
                .at(3 * U, slur(62, 67))
                .at(4 * U, slur(67, 60))
                .at(5 * U, [off(60)]),
        ),
        pattern(
            "a phrase over a chord that is held",
            s().at(U, chord(on).chain([on(72)]))
                .at(2 * U, slur(72, 74))
                .at(3 * U, slur(74, 67))
                .at(4 * U, [off(67)])
                .at(5 * U, chord(off)),
        ),
        pattern("two phrases that change places", {
            let ([a, b, c], [d, e, f]) = (slur(60, 64), slur(64, 60));
            s().at(U, [on(60), on(64)])
                .at(2 * U, [a, d, b, e, c, f])
                .at(4 * U, [off(60), off(64)])
        }),
        pattern(
            "a phrase whose first note was never begun",
            s().at(U, slur(60, 62)).at(3 * U, [off(62)]),
        ),
        pattern("a phrase stopped in the middle of a joint", {
            let [slurred, _, _] = slur(60, 62);
            s().at(U, [on(60)])
                .at(2 * U, [slurred, Do::AllOff])
                .at(3 * U, [on(62), on(60)])
                .at(4 * U, [off(60), off(62)])
        }),
        pattern(
            "a phrase under the pedal",
            s().at(U, [pedal(true), on(60)])
                .at(2 * U, slur(60, 62))
                .at(3 * U, [off(62)])
                .at(4 * U, [pedal(false)]),
        ),
        pattern(
            "more keys than voices, at once",
            s().at(U, crowd().map(on)).at(3 * U, crowd().map(off)),
        ),
        pattern("more keys than voices, one after another", {
            let mut script = s();
            for (k, p) in crowd().enumerate() {
                script = script.at(U + k * 97, [on(p)]);
            }
            for (k, p) in crowd().rev().enumerate() {
                script = script.at(5 * U + k * 89, [off(p)]);
            }
            script
        }),
        pattern(
            "more keys than voices, each a tap",
            s().at(U, crowd().flat_map(|p| [on(p), off(p)])),
        ),
        pattern(
            "the pedal holds, then comes up",
            s().at(U, [pedal(true)].into_iter().chain(chord(on)))
                .at(2 * U, chord(off))
                .at(4 * U, [pedal(false)]),
        ),
        pattern(
            "the pedal comes up on the frame a key does",
            s().at(U, [pedal(true), on(P)])
                .at(3 * U, [off(P), pedal(false)]),
        ),
        pattern(
            "the pedal comes up just before a key does, on one frame",
            s().at(U, [pedal(true), on(P)])
                .at(3 * U, [pedal(false), off(P)]),
        ),
        pattern(
            "a key struck again under the pedal",
            s().at(U, [pedal(true), on(P)])
                .at(2 * U, [off(P)])
                .at(3 * U, [on(P)])
                .at(4 * U, [pedal(false)])
                .at(5 * U, [off(P)]),
        ),
        pattern(
            "a tap under the pedal",
            s().at(U, [pedal(true), on(P), off(P)])
                .at(3 * U, [pedal(false)]),
        ),
        pattern(
            "all notes off with keys down",
            s().at(U, chord(on)).at(3 * U, [Do::AllOff]),
        ),
        pattern(
            "all notes off under the pedal",
            s().at(U, [pedal(true)].into_iter().chain(chord(on)))
                .at(2 * U, chord(off))
                .at(3 * U, [Do::AllOff]),
        ),
        pattern(
            "all notes off forgets a pedal whose release will not come",
            s().at(U, [pedal(true)].into_iter().chain(chord(on)))
                .at(3 * U, [Do::AllOff])
                .at(4 * U, [on(P)])
                .at(5 * U, [off(P)]),
        ),
        pattern(
            "all notes off between a key and its tap",
            s().at(U, [on(P)])
                .at(3 * U, [Do::AllOff])
                .at(3 * U + 1, [off(P), on(P), off(P)]),
        ),
        pattern(
            "controller 123, all notes off",
            s().at(U, chord(on)).at(3 * U, [cc(123, 0)]),
        ),
        pattern(
            "controller 120, all sound off",
            s().at(U, chord(on)).at(3 * U, [cc(120, 0)]),
        ),
        pattern(
            "prepared again while keys are down",
            s().at(U, chord(on))
                .at(3 * U, [Do::Prepare])
                .at(4 * U, chord(off)),
        ),
    ];
    if let Some(next) = next {
        out.push(Pattern {
            other: true,
            ..pattern(
                "another sound while keys are down",
                s().at(U, chord(on))
                    .at(2 * U, [Do::Load(next.sets.clone())])
                    .at(3 * U, chord(off)),
            )
        });
    }
    out
}

/// The patterns played again under each way of voicing a sound.
const KEYS_ONLY: &[&str] = &[
    "a tap: on and off on one frame",
    "a key struck again: off and on on one frame, then off",
    "struck twice and let go once",
    "two notes of one pitch overlapping",
    "legato, the first key up first",
    "legato, the last key up first",
    "a trill",
    "a phrase",
    "a phrase over a chord that is held",
    "two phrases that change places",
    "more keys than voices, one after another",
    "the pedal holds, then comes up",
    "all notes off with keys down",
];

// ---------------------------------------------------------------------------
// Playing the patterns
// ---------------------------------------------------------------------------

/// What a pattern did: what went wrong, if anything; the release it was held
/// to; and how much longer than that the sound took to fall quiet.
struct Outcome {
    wrong: Option<String>,
    over: usize,
    tail: usize,
}

/// How a pattern is played: in blocks of a size, and from which frame of one.
type Way = (usize, usize);
const PLAIN: Way = (64, 0);
const LAST_FRAME: Way = (MAX_BLOCK, MAX_BLOCK - 1);
const SAMPLE_AT_A_TIME: Way = (1, 0);
/// For what does not turn on where in a block an event is.
const BIG: Way = (MAX_BLOCK, 0);

/// `p` played to `sound`, the way given, after `before`: whatever still
/// sounds `tail` and then `slack` after its last event is left on.
fn check(
    sound: &Sound,
    before: &[Do],
    tail: usize,
    p: &Pattern,
    (block, shift): Way,
    slack: usize,
) -> Outcome {
    let first = before.iter().map(|d| (0, d.clone()));
    let script = Script {
        steps: first.chain(p.script.shifted(shift).steps).collect(),
    };
    let last = script.last();
    // Done once it has been quiet for a while: what is left on does not
    // stop and start again.
    let len = last + tail + slack + frames(0.1);
    let heard = play(sound, &script, block, len, frames(0.4));
    let mut wrong = Vec::new();
    // The rings of many keys add up: of N, to about the square root of N
    // times one's.
    let floor = FLOOR * (struck(&p.script).len().max(1) as f32).sqrt();
    let at = heard.last_loud(last, floor).unwrap_or(last);
    if let Some(loud) = heard.last_loud(last + tail + slack, floor) {
        wrong.push(format!(
            "still sounding {:.2} s after its last event (its release is {:.2} s), {:.1e}",
            secs(at - last),
            secs(tail),
            heard.out[loud],
        ));
    }
    if let Some((from, to)) = p.sounds {
        let before = heard.peak(shift, from + shift);
        let after = heard.peak(from + shift + frames(0.005), (from + to) / 2 + shift);
        if after < before * 0.01 {
            wrong.push(format!(
                "silent once struck again ({after:.1e} after {before:.1e})"
            ));
        }
    }
    let known = (sound.instrument.name(), sound.name.as_str(), p.name);
    if NOT_YET.contains(&known) {
        wrong.clear();
    }
    let wrong = (!wrong.is_empty()).then(|| {
        let set = match before {
            [Do::Set(id, v)] => format!(" with {id} at {v}"),
            _ => String::new(),
        };
        format!(
            "{} / {}{set}, blocks of {block} from frame {shift}, \"{}\": {}",
            sound.instrument.name(),
            sound.name,
            p.name,
            wrong.join("; ")
        )
    });
    Outcome {
        wrong,
        over: (at - last).saturating_sub(tail),
        tail,
    }
}

/// `one` for each of `items`, several at a time.
fn shared<T: Sync>(items: &[T], one: impl Fn(&T) -> Vec<Outcome> + Sync) -> Vec<Outcome> {
    // As many as there are cores: the instruments that take longest are the
    // last ones running.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        let one = &one;
        let shares: Vec<_> = (0..threads)
            .map(|t| {
                let mine = items.iter().skip(t).step_by(threads);
                s.spawn(move || mine.flat_map(one).collect::<Vec<_>>())
            })
            .collect();
        shares.into_iter().flat_map(|h| h.join().unwrap()).collect()
    })
}

/// Every pattern played each way to the sounds of `instrument` that `which`
/// picks by their place in its list.
fn every_pattern(
    instrument: Instrument,
    ways: &[Way],
    which: impl Fn(usize) -> bool,
) -> Vec<Outcome> {
    let all = instrument.sounds();
    let picked: Vec<usize> = (0..all.len()).filter(|k| which(*k)).collect();
    shared(&picked, |&k| {
        let sound = &all[k];
        let mut tails = Tails::new(sound, &[]);
        let name = format!("{} / {}", instrument.name(), sound.name);
        let wrong = match (tails.of(&[P]), sound.rings_on()) {
            (None, false) => Some(format!("{name} never falls quiet")),
            (Some(_), true) => Some(format!("{name} falls quiet: take it off RINGS_ON")),
            (None, true) => None,
            (Some(_), false) => None,
        };
        if wrong.is_some() || sound.rings_on() {
            return vec![Outcome {
                wrong,
                over: 0,
                tail: 0,
            }];
        }
        // The next on the list that falls quiet.
        let next = (1..all.len())
            .map(|d| &all[(k + d) % all.len()])
            .find(|s| !s.rings_on());
        let mut theirs = next.map(|next| Tails::new(next, &[]));
        let mut out = Vec::new();
        for p in patterns(next, instrument.crowd()) {
            let keys = struck(&p.script);
            let mut tail = tails.of(&keys).unwrap_or(frames(LONGEST));
            if let (true, Some(theirs)) = (p.other, &mut theirs) {
                tail = tail.max(theirs.of(&keys).unwrap_or(frames(LONGEST)));
            }
            for &way in ways {
                out.push(check(sound, &[], tail, &p, way, margin(tail)));
            }
        }
        out
    })
}

// ---------------------------------------------------------------------------
// Knobs and ways of voicing
// ---------------------------------------------------------------------------

/// Whether a parameter says how keys become voices, by its name.
fn voices_keys(info: &ParamInfo) -> bool {
    const WORDS: &[&str] = &[
        "voice",
        "play",
        "mono",
        "poly",
        "legato",
        "glide",
        "unison",
        "keys",
        "which key",
        "channels",
        "one key",
        "transpose",
    ];
    let name = info.name.to_lowercase();
    WORDS.iter().any(|w| name.contains(w))
}

/// Every value a parameter can be set to, or its two ends.
fn values(info: &ParamInfo) -> Vec<f32> {
    if !info.choices.is_empty() {
        return info.choices.iter().map(|(v, _)| *v).collect();
    }
    match info.stepped && info.max - info.min <= 64.0 {
        true => (info.min as i32..=info.max as i32)
            .map(|v| v as f32)
            .collect(),
        false => vec![info.min, info.max],
    }
}

/// Each way of voicing `instrument`'s first sound: the patterns a keyboard
/// plays, played under it, and it taken up and put down while keys are down.
fn every_voicing(instrument: Instrument) -> Vec<Outcome> {
    let sound = &instrument.sounds()[0];
    let mut p = instrument.make();
    for &(id, v) in &sound.sets {
        p.set_param(id, v);
    }
    let mut each = Vec::new();
    for info in p.params().into_iter().filter(voices_keys) {
        each.extend(values(&info).into_iter().map(|v| (info.id, info.value, v)));
    }
    let s = Script::default;
    shared(&each, |&(id, was, v)| {
        let set = [Do::Set(id, v)];
        let (mut plain, mut under) = (Tails::new(sound, &[]), Tails::new(sound, &set));
        let Some(_) = under.of(&[P]) else {
            // It rings on this way, as a sound might.
            return Vec::new();
        };
        let mut out = Vec::new();
        let all = patterns(None, instrument.crowd());
        for p in all.iter().filter(|p| KEYS_ONLY.contains(&p.name)) {
            let tail = under.of(&struck(&p.script)).unwrap_or(frames(LONGEST));
            out.push(check(sound, &set, tail, p, PLAIN, margin(tail)));
        }
        let both = plain.of(&CHORD).max(under.of(&CHORD));
        let tail = both.unwrap_or(frames(LONGEST));
        let taken_up = pattern(
            "taken up while keys are down",
            s().at(U, chord(on))
                .at(2 * U, [Do::Set(id, v)])
                .at(3 * U, chord(off)),
        );
        out.push(check(sound, &[], tail, &taken_up, PLAIN, margin(tail)));
        let put_down = pattern(
            "put down while keys are down",
            s().at(U, chord(on))
                .at(2 * U, [Do::Set(id, was)])
                .at(3 * U, chord(off)),
        );
        out.push(check(sound, &set, tail, &put_down, PLAIN, margin(tail)));
        for o in &mut out {
            if let Some(wrong) = &mut o.wrong {
                *wrong = format!("parameter {id} from {was} to {v}: {wrong}");
            }
        }
        out
    })
}

/// Every knob of `instrument`'s first sound turned to one end and the other
/// and back while keys are down, and the keys let go.
fn every_knob(instrument: Instrument) -> Vec<Outcome> {
    let sound = &instrument.sounds()[0];
    let mut p = instrument.make();
    for &(id, v) in &sound.sets {
        p.set_param(id, v);
    }
    let infos: Vec<ParamInfo> = (p.params().into_iter()).filter(|i| i.max > i.min).collect();
    let tail = Tails::new(sound, &[]).of(&CHORD).unwrap_or(frames(LONGEST));
    let s = Script::default;
    shared(&infos, |info| {
        let turned = pattern(
            "a knob turned while keys are down",
            s().at(U, chord(on))
                .at(2 * U, [Do::Set(info.id, info.min)])
                .at(3 * U, [Do::Set(info.id, info.max)])
                .at(4 * U, [Do::Set(info.id, info.value)])
                .at(5 * U, chord(off)),
        );
        let mut o = check(sound, &[], tail, &turned, BIG, margin(tail));
        if let Some(wrong) = &mut o.wrong {
            *wrong = format!("{} ({}): {wrong}", info.name, info.id);
        }
        vec![o]
    })
}

fn assert_none(outcomes: Vec<Outcome>) {
    let wrong: Vec<String> = outcomes.into_iter().filter_map(|o| o.wrong).collect();
    assert!(
        wrong.is_empty(),
        "{} left sounding:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

// ---------------------------------------------------------------------------
// The tests
// ---------------------------------------------------------------------------

/// Every pattern to every sound, as a keyboard and a sequencer play it, and
/// a sample at a time to the first; in the largest blocks, with every event on
/// a block's last frame, to every eighth.
fn lets_every_note_go(instrument: Instrument) {
    let mut all = every_pattern(instrument, &[PLAIN], |_| true);
    all.extend(every_pattern(instrument, &[LAST_FRAME], |k| k % 8 == 0));
    all.extend(every_pattern(instrument, &[SAMPLE_AT_A_TIME], |k| k == 0));
    assert_none(all);
}

/// Every knob turned, and every way of voicing taken up and put down, while
/// keys are down.
fn whatever_its_knobs_do(instrument: Instrument) {
    let mut all = every_voicing(instrument);
    all.extend(every_knob(instrument));
    assert_none(all);
}

macro_rules! instruments {
    ($($name:ident: $instrument:expr;)*) => {
        const PLAYED: &[Instrument] = &[$($instrument),*];

        mod lets_every_note_go {
            use super::*;
            $(#[test]
            fn $name() {
                lets_every_note_go($instrument);
            })*
        }

        mod whatever_its_knobs_do {
            use super::*;
            $(#[test]
            fn $name() {
                whatever_its_knobs_do($instrument);
            })*
        }
    };
}

instruments! {
    the_synth: Instrument::Builtin(BuiltinId::PolySynth);
    the_drum_machine: Instrument::Builtin(BuiltinId::DrumMachine);
    the_chip_synth: Instrument::Builtin(BuiltinId::Retro);
    the_speech_synth: Instrument::Builtin(BuiltinId::Speech);
    strings: Instrument::Builtin(BuiltinId::Strings);
    winds: Instrument::Builtin(BuiltinId::Winds);
    the_semi_modular: Instrument::Builtin(BuiltinId::Modular);
    the_spectral_synth: Instrument::Builtin(BuiltinId::Spectral);
    the_fm_synth: Instrument::Builtin(BuiltinId::Fm);
    the_wavetable_synth: Instrument::Builtin(BuiltinId::Wavetable);
    the_sampler: Instrument::Builtin(BuiltinId::Sampler);
    the_electric_piano: Instrument::Builtin(BuiltinId::ElectricPiano);
    the_organ: Instrument::Builtin(BuiltinId::Organ);
    the_machinery: Instrument::Builtin(BuiltinId::Machinery);
    the_soundfont_player: Instrument::SoundFont;
}

#[test]
fn every_instrument_is_played_here() {
    assert_eq!(Instrument::all(), PLAYED);
}

#[test]
#[ignore = "prints a table; run it after changing a sound"]
fn print_the_tails() {
    for instrument in Instrument::all() {
        for sound in instrument.sounds() {
            let tail = release(&sound, &[P], &[], frames(2.0));
            let tail = tail.map_or("rings on".into(), |t| format!("{:.2} s", secs(t)));
            println!("{:16} {:40} {tail}", instrument.name(), sound.name);
        }
    }
}

/// How much longer than its release each instrument takes to fall quiet
/// after the worst of the patterns: what [`margin`] has to cover.
#[test]
#[ignore = "prints a table; run it after changing a sound"]
fn print_the_margins() {
    for instrument in Instrument::all() {
        let outcomes = every_pattern(instrument, &[PLAIN], |_| true);
        let worst = (outcomes.iter())
            .filter(|o| o.wrong.is_none())
            .max_by_key(|o| o.over * 1000 / margin(o.tail).max(1));
        if let Some(o) = worst {
            println!(
                "{:16} worst {:.2} s over a release of {:.2} s, {:.0}% of the margin",
                instrument.name(),
                secs(o.over),
                secs(o.tail),
                100.0 * o.over as f32 / margin(o.tail) as f32
            );
        }
        for o in outcomes.iter().filter_map(|o| o.wrong.as_ref()) {
            println!("  {o}");
        }
    }
}
