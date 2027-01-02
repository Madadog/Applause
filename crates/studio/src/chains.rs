//! **Chains of effects** — several effects put on a track at once.
//!
//! Some come with the program, one for each of the usual jobs: a lead voice, a
//! bass, the whole mix. Each is made of built-in effects with sounds of their own
//! that are in their preset lists too, so nothing in one is out of reach once it
//! is there. The others are the person's: what is on a track, kept by name on this
//! machine for other songs.
//!
//! A kept one is a JSON file in the folder `chains` beside the presets: the
//! effects as a song keeps them, with what is in the parts of a split. Left out is
//! what belongs to the song: which track a side-chain listens to.

use std::path::{Path, PathBuf};

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, PluginInstance, PluginRef};
use applause_model::split::Within;

use crate::faces::presets;
use crate::presets::clean;

/// One that comes with the program.
#[derive(Debug)]
pub struct Made {
    pub name: &'static str,
    /// What it is for and does, in a few words.
    pub says: &'static str,
    /// Each effect, and which of its sounds.
    of: &'static [(BuiltinId, &'static str)],
    /// What is made good at the end, in decibels, so that the track is about as loud
    /// as it was.
    level: f32,
}

use BuiltinId as B;

/// Those there are, by what they are for.
pub static MADE: &[(&str, &[Made])] = &[
    (
        "Voice",
        &[
            Made {
                name: "Lead Vocal",
                says: "clear and even, with a plate behind it",
                of: &[
                    (B::Eq, "Vocal"),
                    (B::Compressor, "Vocal"),
                    (B::DeEsser, "A touch"),
                    (B::Reverb, "Vocal Plate"),
                ],
                level: 0.0,
            },
            Made {
                name: "Tuned Pop Vocal",
                says: "in tune, close and bright, with throws of echo",
                of: &[
                    (B::VocalTune, "Lead vocal"),
                    (B::Eq, "Vocal"),
                    (B::Compressor, "Vocal"),
                    (B::DeEsser, "Firm, for a voice that is made loud"),
                    (B::Saturator, "Vocal Edge"),
                    (B::Delay, "Vocal Throw"),
                    (B::Reverb, "Vocal Plate"),
                ],
                level: 0.0,
            },
            Made {
                name: "Backing Vocals",
                says: "wide, soft on the esses and further away",
                of: &[
                    (B::Eq, "Vocal"),
                    (B::Compressor, "Vocal"),
                    (B::DeEsser, "A touch"),
                    (B::Delay, "Wide Double"),
                    (B::Reverb, "Dark Chamber"),
                ],
                level: 0.0,
            },
            Made {
                name: "Speech",
                says: "a podcast or a voice-over: no noise, one level",
                of: &[
                    (B::NoiseRemover, "A little, and nobody hears it"),
                    (B::Eq, "Vocal"),
                    (B::Compressor, "Vocal"),
                    (B::DeEsser, "Speech, all of it turned down"),
                    (B::Limiter, "Voice, never too loud"),
                ],
                level: 0.0,
            },
            Made {
                name: "Voice on the Telephone",
                says: "small and rough, for a line or a bridge",
                of: &[
                    (B::Compressor, "Vocal"),
                    (B::Eq, "Telephone"),
                    (B::Saturator, "Vocal Edge"),
                ],
                level: 0.0,
            },
        ],
    ),
    (
        "Drums",
        &[
            Made {
                name: "Drum Bus",
                says: "all the drums held together, with more snap",
                of: &[
                    (B::Eq, "Clean Low End"),
                    (B::Transient, "More snap"),
                    (B::Compressor, "Gentle Glue"),
                    (B::Saturator, "Warm Tape"),
                ],
                level: 0.0,
            },
            Made {
                name: "Smashed Drums",
                says: "loud, dirty and in a room",
                of: &[
                    (B::Compressor, "Parallel Crush"),
                    (B::Saturator, "Drum Smash"),
                    (B::Reverb, "Drum Room"),
                    (B::Limiter, "Drum peaks off"),
                ],
                level: 0.0,
            },
            Made {
                name: "Kick",
                says: "less mud, more front",
                of: &[
                    (B::Eq, "Kick"),
                    (B::Transient, "Kick with less boom"),
                    (B::Compressor, "Drum Punch"),
                ],
                level: -6.0,
            },
            Made {
                name: "Snare",
                says: "a crack, with a plate behind it",
                of: &[
                    (B::Eq, "Clean Low End"),
                    (B::Transient, "Snare crack"),
                    (B::Compressor, "Drum Punch"),
                    (B::Convolution, "Snare Plate"),
                ],
                level: -5.0,
            },
        ],
    ),
    (
        "Bass",
        &[
            Made {
                name: "Bass",
                says: "even, in the middle, and heard on small speakers",
                of: &[
                    (B::Eq, "Bass"),
                    (B::Compressor, "Bass"),
                    (B::Saturator, "Bass You Can Hear"),
                    (B::StereoUtil, "Mono Bass"),
                ],
                level: -3.0,
            },
            Made {
                name: "Bass through an Amplifier",
                says: "for a bass guitar plugged straight in",
                of: &[
                    (B::Compressor, "Bass"),
                    (B::GuitarAmp, "Bass"),
                    (B::Limiter, "Bass on one level"),
                ],
                level: 0.0,
            },
        ],
    ),
    (
        "Guitars and Keys",
        &[
            Made {
                name: "Acoustic Guitar",
                says: "no boom, some air, a small room",
                of: &[
                    (B::Eq, "Guitar Room"),
                    (B::Compressor, "Gentle Glue"),
                    (B::DeEsser, "Strings of a guitar under fingers"),
                    (B::Reverb, "Small Room"),
                ],
                level: 0.0,
            },
            Made {
                name: "Clean Guitar",
                says: "a clean amplifier with a spring in it",
                of: &[
                    (B::Compressor, "Gentle Glue"),
                    (B::GuitarAmp, "Clean"),
                    (B::Chorus, "Gentle"),
                    (B::Convolution, "Guitar Spring"),
                ],
                level: 9.0,
            },
            Made {
                name: "Rhythm Guitar",
                says: "a driven amplifier, quiet between chords",
                of: &[
                    (B::Gate, "Guitar Hum"),
                    (B::GuitarAmp, "Crunch"),
                    (B::Eq, "Clean Low End"),
                    (B::Reverb, "Small Room"),
                ],
                level: 4.0,
            },
            Made {
                name: "Lead Guitar",
                says: "it sings, with echoes in time",
                of: &[
                    (B::Gate, "Guitar Hum"),
                    (B::GuitarAmp, "Lead"),
                    (B::Delay, "Dotted Guitar"),
                    (B::Reverb, "Bright Plate"),
                ],
                level: 6.0,
            },
            Made {
                name: "Piano in a Hall",
                says: "a little held together, and far back",
                of: &[
                    (B::Eq, "Clean Low End"),
                    (B::Compressor, "Gentle Glue"),
                    (B::Reverb, "Concert Hall"),
                ],
                level: 0.0,
            },
            Made {
                name: "Wide Pad",
                says: "slow and broad, out of the way of the bass",
                of: &[
                    (B::Eq, "Clean Low End"),
                    (B::Chorus, "Wide and Slow"),
                    (B::Reverb, "Ambient Wash"),
                ],
                level: 5.0,
            },
        ],
    ),
    (
        "Effects",
        &[
            Made {
                name: "Old Tape",
                says: "worn, warm and not quite steady",
                of: &[
                    (B::Eq, "Warm Tilt"),
                    (B::Saturator, "Warm Tape"),
                    (B::Glitch, "Old tape"),
                    (B::Convolution, "Kitchen Radio"),
                ],
                level: -3.0,
            },
            Made {
                name: "Dub Echo",
                says: "echoes that go on, in a corridor",
                of: &[
                    (B::Delay, "Dub"),
                    (B::Saturator, "Tube Glow"),
                    (B::Reverb, "Bare Corridor"),
                ],
                level: 3.0,
            },
        ],
    ),
    (
        "Whole Mix",
        &[
            Made {
                name: "Mix Together",
                says: "on the master while mixing: glue, and no clipping",
                of: &[
                    (B::Eq, "Clean Low End"),
                    (B::Compressor, "Gentle Glue"),
                    (B::Limiter, "Safety net"),
                ],
                level: 0.0,
            },
            Made {
                name: "Ready to Publish",
                says: "even and a little louder, room left for MP3",
                of: &[
                    (B::Eq, "Clean Low End"),
                    (B::Multiband, "Master glue"),
                    (B::StereoUtil, "Mono Bass"),
                    (B::Limiter, "Before an MP3"),
                ],
                level: 0.0,
            },
            Made {
                name: "Loud Master",
                says: "dense and loud, with the drums kept",
                of: &[
                    (B::Eq, "Clean Low End"),
                    (B::Multiband, "Dense master"),
                    (B::Saturator, "Warm Tape"),
                    (B::StereoUtil, "Mono Bass"),
                    (B::Limiter, "Louder, drums kept"),
                ],
                level: 0.0,
            },
        ],
    ),
];

impl Made {
    /// The effects it puts on a track.
    pub fn chain(&self) -> Vec<PluginInstance> {
        let each = self.of.iter().enumerate();
        let mut chain: Vec<PluginInstance> = each.map(|(k, (id, sound))| {
            let plugin = PluginRef::Builtin(*id);
            let patch = presets::patch(&plugin, sound).unwrap_or_default();
            let mut p = PluginInstance::new(ProcessorId(k as u64 + 1), plugin);
            (p.params, p.state, p.sounds) = (patch.params, patch.state, patch.sounds);
            p
        })
        .collect();
        if self.level != 0.0 {
            let id = ProcessorId(chain.len() as u64 + 1);
            let mut p = PluginInstance::new(id, PluginRef::Builtin(B::Gain));
            p.params = vec![(0, self.level.into())];
            chain.push(p);
        }
        chain
    }

    /// The effects in it, in words.
    pub fn list(&self) -> String {
        let each: Vec<String> = (self.of.iter())
            .map(|(id, sound)| format!("{}: {sound}", id.display_name()))
            .chain((self.level != 0.0).then(|| format!("{}: {:+} dB", B::Gain.display_name(), self.level)))
            .collect();
        each.join("\n")
    }
}

/// The chains kept on this machine.
#[derive(Clone, Debug)]
pub struct Library {
    root: PathBuf,
}

impl Library {
    /// Those beside the presets that are in `presets`.
    pub fn beside(presets: &Path) -> Self {
        Self { root: presets.with_file_name("chains") }
    }

    /// Their names, in order.
    pub fn names(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let files = entries.flatten().map(|e| e.path());
        let mut names: Vec<String> = files
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    }

    /// Keep `chain` as `name`, in place of one of that name. The name it got.
    pub fn save(&self, name: &str, chain: &[PluginInstance]) -> std::io::Result<String> {
        let name = clean(name);
        if name.is_empty() {
            let kind = std::io::ErrorKind::InvalidInput;
            return Err(std::io::Error::new(kind, "a chain needs a name"));
        }
        std::fs::create_dir_all(&self.root)?;
        // Numbered from 1, so that the same chain is the same file.
        let now = |id: ProcessorId| {
            let at = chain.iter().position(|p| p.id == id);
            at.map(|n| ProcessorId(n as u64 + 1))
        };
        let kept: Vec<PluginInstance> = (chain.iter().enumerate())
            .map(|(n, p)| PluginInstance {
                id: ProcessorId(n as u64 + 1),
                sidechain: None,
                within: p.within.and_then(|w| Some(Within { split: now(w.split)?, ..w })),
                ..p.clone()
            })
            .collect();
        std::fs::write(self.file(&name), serde_json::to_vec_pretty(&kept)?)?;
        Ok(name)
    }

    pub fn load(&self, name: &str) -> std::io::Result<Vec<PluginInstance>> {
        let bytes = std::fs::read(self.file(name))?;
        serde_json::from_slice(&bytes).map_err(std::io::Error::other)
    }

    pub fn delete(&self, name: &str) -> std::io::Result<()> {
        std::fs::remove_file(self.file(name))
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root.join(format!("{name}.json"))
    }
}

/// A chain that was picked.
#[derive(Clone, PartialEq, Debug)]
pub enum Pick {
    /// One that comes with the program, by name.
    Made(&'static str),
    /// One of the person's.
    Own(String),
}

/// The one that comes with the program called `name`.
pub fn made(name: &str) -> Option<&'static Made> {
    MADE.iter().flat_map(|(_, all)| *all).find(|m| m.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_in_a_chain_is_one_its_effect_has() {
        let mut names = std::collections::BTreeSet::new();
        for m in MADE.iter().flat_map(|(_, all)| *all) {
            assert!(names.insert(m.name), "{} twice", m.name);
            for (id, sound) in m.of {
                let there = presets::patch(&PluginRef::Builtin(*id), sound);
                assert!(there.is_some(), "{}: {id:?} has no {sound}", m.name);
            }
        }
    }

    #[test]
    fn a_kept_chain_comes_back_without_what_is_the_songs() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::beside(&dir.path().join("presets"));
        assert!(lib.names().is_empty());
        let mut chain = made("Lead Vocal").unwrap().chain();
        for (n, p) in chain.iter_mut().enumerate() {
            p.id = ProcessorId(70 + n as u64);
        }
        chain[0].plugin = PluginRef::Builtin(BuiltinId::Split);
        chain[1].within = Some(Within { split: ProcessorId(70), part: 1 });
        chain[2].sidechain = Some(applause_model::ids::TrackId(4));
        chain[3].bypass = true;
        assert_eq!(lib.save("My/voice", &chain).unwrap(), "My_voice");
        assert_eq!(lib.names(), ["My_voice"]);
        let back = lib.load("My_voice").unwrap();
        assert_eq!(back[1].within, Some(Within { split: ProcessorId(1), part: 1 }));
        assert_eq!((back[2].sidechain, back[3].bypass), (None, true));
        assert_eq!(back[1].params, chain[1].params);
        lib.delete("My_voice").unwrap();
        assert!(lib.names().is_empty());
        assert!(lib.save(" ", &chain).is_err());
    }
}
