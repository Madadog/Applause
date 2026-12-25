//! **The generators**: which there are, and one voice's set of them.
//!
//! A generator's number is permanent, and so are the places of its settings: a
//! project stores both.

use applause_speech::Speaks;

use super::bands::Voder;
use super::chips::{Allophones, Phonemes};
use super::formant::{Formant, Tube};
use super::lpc::Chip;
use super::mea::Mea;
use super::params::{knob, Dial, Knob, SWITCH};
use super::people::way;
use super::playback::{Playback, Whistles};
use super::waves::{Grains, Home, Mozer};

/// One way of making a voice.
#[derive(Debug)]
pub struct Generator {
    /// **Permanent.**
    pub number: usize,
    pub name: &'static str,
    /// 0 for one that is of no year, but of now.
    pub year: u16,
    /// What it was, in a sentence.
    pub about: &'static str,
    pub knobs: &'static [Knob],
}

/// The number of the voice that comes from a file.
pub const FROM_FILE: usize = 32;

const LISTED: Dial = Dial::Pick(&["any number", "from its list"]);
const SLIDES: Dial = Dial::Pick(&["jumps", "slides"]);
const RATE: &str = "Samples a second";

/// In the order they are offered: by their years, and then
/// [people](super::people).
pub static GENERATORS: &[Generator] = &[
    Generator {
        number: 1,
        name: "Voder",
        year: 1939,
        about: "Bell Labs at the World's Fair: a buzz or a hiss through ten filters, each under a finger",
        knobs: &[
            knob("Fingers", 0.001, 0.2, 0.012, Dial::Log),
            knob("Depths of a key", 0.0, 24.0, 0.0, Dial::Whole),
            knob("Wrist", 0.0, 1.0, 1.0, Dial::Pick(&["buzz and hiss", "buzz or hiss"])),
            knob("Played by", 0.0, 1.0, 0.0, Dial::Pick(&["the words", "ten fingers"])),
        ],
    },
    Generator {
        number: 2,
        name: "Pattern Playback",
        year: 1950,
        about: "Haskins Laboratories: light through a painted spectrogram, fifty harmonics of one tone",
        knobs: &[
            knob("Wheel", 0.0, 1.0, 0.0, Dial::Pick(&["its own tone", "the note"])),
            knob("Its tone", 40.0, 400.0, 120.0, Dial::Log),
            knob("Harmonics", 5.0, 64.0, 50.0, Dial::Whole),
            knob("Painted", 0.0, 1.0, 0.0, Dial::Line),
            knob("Brush", 50.0, 1000.0, 300.0, Dial::Log),
            knob("Belt", 5.0, 400.0, 120.0, Dial::Log),
        ],
    },
    Generator {
        number: 3,
        name: "Tube",
        year: 1961,
        about: "Kelly and Lochbaum, Bell Labs: waves in a pipe of twenty pieces, the first to sing",
        knobs: &[
            knob("Pieces", 8.0, 28.0, 20.0, Dial::Whole),
            knob("Soft walls", 0.0, 1.0, 0.0, Dial::Line),
            knob("Lost in the folds", 0.0, 1.0, 0.25, Dial::Line),
            knob("Tongue", 0.0001, 0.3, 0.004, Dial::Log),
        ],
    },
    Generator {
        number: 10,
        name: "Vocoder",
        year: 1970,
        about: "Dudley's other idea, and the robots of every stage: bands of any buzz",
        knobs: &[
            knob("Bands", 4.0, 32.0, 20.0, Dial::Whole),
            knob("Carrier", 0.0, 3.0, 1.0, Dial::Pick(&["saw", "many saws", "square", "hiss"])),
            knob("Follow", 0.001, 0.5, 0.008, Dial::Log),
            knob("Width", 0.2, 3.0, 1.0, Dial::Log),
            knob("Moved", -24.0, 24.0, 0.0, Dial::Line),
            knob("Apart", 0.0, 2.0, 0.25, Dial::Line),
            knob("Hiss", 0.0, 3.0, 1.0, Dial::Line),
        ],
    },
    Generator {
        number: 8,
        name: "Half-silent waves",
        year: 1975,
        about: "Mozer's waves in the S14001A: two bits a sample, the same backwards, and half of it silence",
        knobs: &[
            knob(RATE, 5000.0, 32_000.0, 20_000.0, Dial::Log),
            knob("Times each is used", 1.0, 24.0, 2.0, Dial::Whole),
            knob("Silent part", 0.0, 0.9, 0.5, Dial::Line),
            knob("Two bits", 0.0, 1.0, 1.0, SWITCH),
        ],
    },
    Generator {
        number: 4,
        name: "Reflection chip",
        year: 1978,
        about: "TMS5100 and TMS5220: ten reflections and a chirp, forty frames a second",
        knobs: &[
            knob(RATE, 4000.0, 20_000.0, 8000.0, Dial::Log),
            knob("Frames a second", 5.0, 200.0, 40.0, Dial::Log),
            knob("Numbers", 0.0, 2.0, 1.0, Dial::Pick(&["from the list of 1978", "from the later list", "any"])),
            knob("From frame to frame", 0.0, 1.0, 1.0, SLIDES),
            knob("Chirp", 0.0, 2.0, 1.0, Dial::Pick(&["of 1978", "later", "a click"])),
            knob("Pitch", 0.0, 1.0, 0.0, LISTED),
            knob("Reflections", 2.0, 10.0, 10.0, Dial::Whole),
            knob("Bits out", 3.0, 16.0, 8.0, Dial::Whole),
        ],
    },
    Generator {
        number: 0,
        name: "Formant voice",
        year: 1980,
        about: "Klatt, MIT: resonances one after another, and the talking boxes after it",
        knobs: &[
            knob(RATE, 6000.0, 32_000.0, 22_050.0, Dial::Log),
            knob("Frames a second", 0.0, 400.0, 0.0, Dial::Line),
            knob("Plain pulses", 0.0, 1.0, 0.0, Dial::Line),
            knob("Singer's ring", 0.0, 1.0, 0.0, Dial::Line),
        ],
    },
    Generator {
        number: 6,
        name: "Phoneme chip",
        year: 1980,
        about: "Votrax SC-01: sixty-four sounds, analogue filters, and everything creeping to the next",
        knobs: &[
            knob(RATE, 8000.0, 40_000.0, 20_000.0, Dial::Log),
            knob("Creep", 0.1, 8.0, 1.0, Dial::Log),
            knob("Places", 0.0, 64.0, 16.0, Dial::Whole),
            knob("Pitches", 0.0, 1.0, 0.0, Dial::Pick(&["any", "four"])),
            knob("Length of a step", 0.2, 4.0, 1.0, Dial::Log),
        ],
    },
    Generator {
        number: 5,
        name: "Allophone chip",
        year: 1981,
        about: "SP0256-AL2: twelve poles and fifty-nine pieces of speech, joined as they come",
        knobs: &[
            knob(RATE, 5000.0, 20_000.0, 10_000.0, Dial::Log),
            knob("Joins", 0.0, 1.0, 0.5, Dial::Line),
            knob("Numbers", 0.0, 1.0, 1.0, LISTED),
            knob("Bits out", 3.0, 16.0, 7.0, Dial::Whole),
        ],
    },
    Generator {
        number: 12,
        name: "Three whistles",
        year: 1981,
        about: "Sine-wave speech: whistles where the resonances are, and nothing else",
        knobs: &[
            knob("Whistles", 1.0, 5.0, 3.0, Dial::Whole),
            knob("Wave", 0.0, 1.0, 0.0, Dial::Pick(&["sine", "folded"])),
            knob("Cut up by the voice", 0.0, 1.0, 0.0, Dial::Line),
            knob("Frames a second", 0.0, 100.0, 0.0, Dial::Line),
        ],
    },
    Generator {
        number: 7,
        name: "Four-formant chip",
        year: 1982,
        about: "Philips MEA8000: a sawtooth through four resonances off a short list",
        knobs: &[
            knob(RATE, 4000.0, 20_000.0, 8000.0, Dial::Log),
            knob("Frame", 0.0, 3.0, 0.0, Dial::Pick(&["8 ms", "16 ms", "32 ms", "64 ms"])),
            knob("Numbers", 0.0, 1.0, 1.0, LISTED),
            knob("From frame to frame", 0.0, 1.0, 1.0, SLIDES),
            knob("Teeth", 0.0, 1.0, 1.0, Dial::Pick(&["on the sample", "between samples"])),
        ],
    },
    Generator {
        number: 9,
        name: "Home computer",
        year: 1982,
        about: "Two sines and a square, sixteen loudnesses, four bits and no chip at all",
        knobs: &[
            knob(RATE, 4000.0, 32_000.0, 22_050.0, Dial::Log),
            knob("Frames a second", 5.0, 400.0, 90.0, Dial::Log),
            knob("Bits out", 2.0, 16.0, 4.0, Dial::Whole),
            knob("Third wave", 0.0, 1.0, 0.0, Dial::Pick(&["square", "sine"])),
            knob("Started over", 0.0, 1.0, 1.0, Dial::Pick(&["never", "every cycle"])),
            knob("Hiss", 0.0, 1.0, 1.0, Dial::Pick(&["smooth", "one bit"])),
        ],
    },
    Generator {
        number: 11,
        name: "Singing grains",
        year: 1984,
        about: "CHANT, IRCAM: a small dying wave for every resonance in every cycle",
        knobs: &[
            knob(RATE, 8000.0, 32_000.0, 28_000.0, Dial::Log),
            knob("Resonances", 1.0, 8.0, 5.0, Dial::Whole),
            knob("Foot", 0.0002, 0.01, 0.0015, Dial::Log),
            knob("Length", 0.1, 10.0, 1.0, Dial::Log),
            knob("Octave down", 0.0, 1.0, 0.0, Dial::Line),
            knob("Singer's ring", 0.0, 1.0, 0.6, Dial::Line),
        ],
    },
    Generator {
        number: way::PERSON,
        name: "Person",
        year: 0,
        about: "Somebody who could be real: folds that press and breathe, a throat with losses, and a pitch with a weight to it",
        knobs: way::PERSON_KNOBS,
    },
    Generator {
        number: way::VOCODED,
        name: "Vocoded",
        year: 0,
        about: "The same person speaking into a synthesiser of up to forty bands, or through its hose",
        knobs: way::VOCODED_KNOBS,
    },
    Generator {
        number: way::TUNED,
        name: "Tuned",
        year: 0,
        about: "The same person, not quite in tune, and a machine that pulls them to the notes or to a key",
        knobs: way::TUNED_KNOBS,
    },
    Generator {
        number: way::CHOIR,
        name: "Choir",
        year: 0,
        about: "Up to twenty-four on every note, all of them somebody, and each note sung by those who can reach it",
        knobs: way::CHOIR_KNOBS,
    },
    Generator {
        number: way::BACKING,
        name: "Backing vocals",
        year: 0,
        about: "One line, and a stack of harmonies in its key, each sung several times over",
        knobs: way::BACKING_KNOBS,
    },
];

/// Every generator, for one voice. All of them are there from the beginning, so
/// that turning from one to another needs nothing from anybody.
pub struct Throat {
    formant: Formant,
    voder: Voder,
    playback: Playback,
    tube: Tube,
    chip: Chip,
    allophones: Allophones,
    phonemes: Phonemes,
    mea: Mea,
    mozer: Mozer,
    home: Home,
    vocoder: Voder,
    grains: Grains,
    whistles: Whistles,
}

impl Throat {
    pub fn new(seed: u32) -> Self {
        Self {
            formant: Formant::new(seed),
            voder: Voder::new(seed, false),
            playback: Playback::new(seed),
            tube: Tube::new(seed),
            chip: Chip::new(seed),
            allophones: Allophones::new(seed),
            phonemes: Phonemes::new(seed),
            mea: Mea::new(seed),
            mozer: Mozer::new(seed),
            home: Home::new(seed),
            vocoder: Voder::new(seed, true),
            grains: Grains::new(seed),
            whistles: Whistles::new(),
        }
    }

    pub fn speaks<'a>(
        &'a mut self,
        number: usize,
        file: Option<&'a mut Box<dyn Speaks>>,
    ) -> &'a mut dyn Speaks {
        if let (FROM_FILE, Some(file)) = (number, file) {
            return file.as_mut();
        }
        match number {
            1 => &mut self.voder,
            2 => &mut self.playback,
            3 => &mut self.tube,
            4 => &mut self.chip,
            5 => &mut self.allophones,
            6 => &mut self.phonemes,
            7 => &mut self.mea,
            8 => &mut self.mozer,
            9 => &mut self.home,
            10 => &mut self.vocoder,
            11 => &mut self.grains,
            12 => &mut self.whistles,
            _ => &mut self.formant,
        }
    }
}

/// What a setting of a voice from a file is like, whatever it turns out to be:
/// see [`turned`](super::bank::turned).
const fn its(name: &'static str) -> Knob {
    knob(name, -1.0, 1.0, -1.0, Dial::Line)
}

/// The one that is not in the list, for it is whatever the file is. Until there
/// is one the formant voice stands in for it.
pub static FILE: Generator = Generator {
    number: FROM_FILE,
    name: "A voice from a file",
    year: 0,
    about: "Recordings or a neural network, from a file or a folder",
    knobs: &[
        its("File's 1"),
        its("File's 2"),
        its("File's 3"),
        its("File's 4"),
        its("File's 5"),
        its("File's 6"),
        its("File's 7"),
        its("File's 8"),
        its("File's 9"),
        its("File's 10"),
        its("File's 11"),
        its("File's 12"),
        its("File's 13"),
        its("File's 14"),
        its("File's 15"),
        its("File's 16"),
    ],
};

/// Every one there is.
pub fn all() -> impl Iterator<Item = &'static Generator> {
    GENERATORS.iter().chain(std::iter::once(&FILE))
}

/// The generator of that number, or the formant voice.
pub fn generator(number: usize) -> &'static Generator {
    let find = |n| all().find(|g| g.number == n);
    find(number).or_else(|| find(0)).expect("the formant voice")
}
