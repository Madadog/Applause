//! **Which files are sounds**, by what their names end in.
//!
//! One list for everybody: what a file dialog shows, what a browser lists, what
//! may be dropped on a window, what a sampler takes from a folder. Reading goes
//! by what is in a file and not by its name ([`WavReader`](crate::WavReader)),
//! so one that is wrongly named still opens.

use std::ffi::OsStr;
use std::path::Path;

/// A kind of file, as people name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Wav,
    Aiff,
    Flac,
    Caf,
    Mp3,
    Ogg,
    Opus,
    M4a,
}

/// Every ending there is a reader for, and the kind it stands for.
const ALL: [(&str, Kind); 17] = [
    ("wav", Kind::Wav),
    ("wave", Kind::Wav),
    ("bwf", Kind::Wav),
    ("rf64", Kind::Wav),
    ("w64", Kind::Wav),
    ("aif", Kind::Aiff),
    ("aiff", Kind::Aiff),
    ("aifc", Kind::Aiff),
    ("flac", Kind::Flac),
    ("caf", Kind::Caf),
    ("mp3", Kind::Mp3),
    ("ogg", Kind::Ogg),
    ("oga", Kind::Ogg),
    ("opus", Kind::Opus),
    ("m4a", Kind::M4a),
    ("m4b", Kind::M4a),
    ("mp4", Kind::M4a),
];

/// What the names of sounds end in, without the dot and in small letters.
pub const ENDINGS: [&str; ALL.len()] = {
    let mut endings = [""; ALL.len()];
    let mut n = 0;
    while n < ALL.len() {
        endings[n] = ALL[n].0;
        n += 1;
    }
    endings
};

/// The kinds in a sentence, for a prompt or for what is said when a file is
/// none of them.
pub const KINDS: &str = "WAV, AIFF, FLAC, CAF, MP3, OGG, Opus or M4A";

impl Kind {
    /// The kind a name says it is.
    pub fn of(path: &Path) -> Option<Self> {
        let end = path.extension().and_then(OsStr::to_str)?;
        let known = ALL.iter().find(|(e, _)| end.eq_ignore_ascii_case(e));
        known.map(|(_, kind)| *kind)
    }

    /// What it is called on a label.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Wav => "WAV",
            Kind::Aiff => "AIFF",
            Kind::Flac => "FLAC",
            Kind::Caf => "CAF",
            Kind::Mp3 => "MP3",
            Kind::Ogg => "OGG",
            Kind::Opus => "OPUS",
            Kind::M4a => "M4A",
        }
    }
}

/// Whether a file is named as a sound is.
pub fn is_sound(path: &Path) -> bool {
    Kind::of(path).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_what_kind_it_is_whatever_its_letters() {
        for (name, kind) in [
            ("a.wav", Some(Kind::Wav)),
            ("A LOOP.WAV", Some(Kind::Wav)),
            ("kick.Aif", Some(Kind::Aiff)),
            ("take.1.opus", Some(Kind::Opus)),
            ("notes.txt", None),
            ("wav", None),
            (".mp3", None),
        ] {
            assert_eq!(Kind::of(Path::new(name)), kind, "{name}");
            assert_eq!(is_sound(Path::new(name)), kind.is_some());
        }
    }

    #[test]
    fn every_kind_has_an_ending_and_a_place_in_the_sentence() {
        for (_, kind) in ALL {
            let said = KINDS.to_uppercase().contains(kind.label());
            assert!(said, "{kind:?}");
        }
        assert!(ENDINGS.iter().all(|e| !e.is_empty()));
    }
}
