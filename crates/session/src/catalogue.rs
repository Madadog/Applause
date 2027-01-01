//! **What this machine can host** — the plugin list a picker offers.
//!
//! A [`PluginRef`] in a document is a *key*: it names a plugin without
//! describing one. Offering the user a choice needs the opposite — a name, a
//! vendor, whether it is an instrument — and that only exists after somebody
//! has gone and looked at the disk. `applause-hosts` is who looks, and this is
//! where the answer is kept so nobody looks twice.
//!
//! # Why a frontend cannot just call `scan_all` itself
//!
//! Boundary law 2 (`crates/boundaries`): tier 3 and above go *through* the
//! session, and `applause-hosts` is off-limits to them. That is not a
//! formality here. A picker that scanned for itself would hold host types, and
//! the moment it holds a `PluginKey` it is one convenience away from holding a
//! `PluginHandle` — which is the main-thread half of a live plugin, whose
//! lifetime the park owns. So the catalogue crosses as plain data, and the
//! only thing a frontend ever learns about a plugin it has not inserted is
//! what an [`Offer`] says.
//!
//! # Scanning is explicit
//!
//! [`Catalogue::builtins`] is free and always right. [`Catalogue::scan`] goes
//! and looks at the disk and is free to take seconds, so it is a method
//! somebody calls rather than something that happens on a startup path — the
//! first time a picker opens, once per session.
//!
//! # The looking happens in another process
//!
//! `applause-scan` does it: it enumerates bundles here (a directory walk, which
//! cannot crash) and loads them in a child, so a plugin that segfaults on load
//! costs its own row in [`Catalogue::skipped`] instead of costing the user
//! their session. That is invisible from this side — a catalogue is still a
//! list of offers — with one addition worth drawing: some plugins are
//! *installed and unusable*, and saying so is much kinder than a picker that
//! simply does not list them.

use applause_model::plugin::PluginRef;
use applause_plugin::{BuiltinId, PluginKind};
use applause_scan::{Report, Scanner};

/// Which hosting backend an offer came from. Shown as a tag, because two
/// plugins with the same name and different formats are a real thing and the
/// user is the one who has to tell them apart.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Format {
    Builtin,
    Clap,
    Lv2,
    Vst3,
    /// A SoundFont file, played by the built-in player.
    SoundFont,
}

impl Format {
    /// The short label a picker prints. Uppercase because these are the names
    /// of formats, not words.
    pub fn tag(self) -> &'static str {
        match self {
            Format::Builtin => "IN",
            Format::Clap => "CLAP",
            Format::Lv2 => "LV2",
            Format::Vst3 => "VST3",
            Format::SoundFont => "SF2",
        }
    }

    /// The format a key belongs to. Derived from the key rather than carried
    /// alongside it, so the two cannot disagree.
    pub fn of(plugin: &PluginRef) -> Self {
        match plugin {
            PluginRef::Builtin(_) => Format::Builtin,
            PluginRef::Clap { .. } => Format::Clap,
            PluginRef::Lv2 { .. } => Format::Lv2,
            PluginRef::Vst3 { .. } => Format::Vst3,
            PluginRef::SoundFont { .. } => Format::SoundFont,
        }
    }
}

/// One plugin a picker can offer, as plain data.
#[derive(Clone, PartialEq, Debug)]
pub struct Offer {
    /// What a [`PluginCommand::Insert`](applause_model::plugin::PluginCommand)
    /// carries. The whole reason an offer exists.
    pub plugin: PluginRef,
    pub name: String,
    pub vendor: String,
    pub kind: PluginKind,
    pub format: Format,
    /// The user has hidden this one (`applause_scan::Ignored`).
    ///
    /// A field on the offer rather than a list kept beside it, because every
    /// surface that draws plugins has to know: the picker leaves it out
    /// ([`Catalogue::matching`]) and the plugin manager greys it and offers it
    /// back. Two surfaces reading one flag cannot disagree; two surfaces each
    /// filtering their own copy of a list eventually do.
    ///
    /// Hiding is *not* uninstalling: a project that already names this plugin
    /// still opens and still plays it. See `applause_scan::ignore`.
    pub ignored: bool,
}

impl Offer {
    /// Whether this offer answers to `needle` — a case-insensitive substring
    /// of the name, the vendor or the format tag.
    ///
    /// Deliberately not a fuzzy match. A plugin list is hundreds long and
    /// mostly unfamiliar, so a filter that matched `dl` against "Dexed" as
    /// well as "Delay" would make the list *less* useful; a substring is what
    /// the user typed and nothing else.
    pub fn matches(&self, needle: &str) -> bool {
        if needle.is_empty() {
            return true;
        }
        let needle = needle.to_lowercase();
        self.name.to_lowercase().contains(&needle)
            || self.vendor.to_lowercase().contains(&needle)
            || self.format.tag().to_lowercase() == needle
            || self.is_for(&needle)
    }

    /// Whether `needle`, in small letters, begins one of the words for what it is used for.
    /// One or two letters are the beginning of too many.
    fn is_for(&self, needle: &str) -> bool {
        let PluginRef::Builtin(id) = self.plugin else { return false };
        needle.chars().count() > 2 && uses(id).split(", ").any(|word| word.starts_with(needle))
    }

    /// Where it goes among those that match `needle`: one that is called just
    /// that, then those whose name begins with it, then the rest. Enter takes
    /// the first, and whoever types all of "reverb" means Reverb and not Plate
    /// Reverb. With nothing typed they are all alike.
    pub fn rank(&self, needle: &str) -> u8 {
        let (name, needle) = (self.name.to_lowercase(), needle.to_lowercase());
        match name.strip_prefix(&needle) {
            _ if needle.is_empty() => 0,
            Some("") => 0,
            Some(_) => 1,
            None if name.contains(&needle) => 2,
            None => 3,
        }
    }
}

/// What a built-in is looked for as, by whoever does not know what it is called here.
fn uses(id: BuiltinId) -> &'static str {
    use applause_plugin::{MachineId as M, ShaperId as S};
    match id {
        BuiltinId::PolySynth => "synthesizer, synthesiser, analog, analogue, subtractive, pad, lead, bass",
        BuiltinId::Gain => "volume, level, loudness, polarity, phase, invert",
        BuiltinId::LowPass => "cutoff, high cut, muffle",
        BuiltinId::Delay => "echo",
        BuiltinId::Filter => "low pass, lowpass, high pass, highpass, band pass, cutoff, wah, sweep",
        BuiltinId::Eq => "equaliser, equalizer, tone, bass, treble, shelf, low cut, high pass",
        BuiltinId::Compressor => "dynamics, squash, sidechain, side-chain, ducking, glue, punch",
        BuiltinId::Gate => "noise gate, expander, dynamics",
        BuiltinId::Reverb => "hall, space, ambience, echo",
        BuiltinId::Saturator => "distortion, overdrive, warmth, tape, tube, clipper",
        BuiltinId::Chorus => "doubler, width, thicken, modulation",
        BuiltinId::Flanger => "jet, modulation",
        BuiltinId::StereoUtil => "width, widener, mono, pan, balance, mid, side",
        BuiltinId::DrumMachine => "beat, kit, percussion, kick, snare, hi-hat, cymbal, 808, 909",
        BuiltinId::Retro => "chiptune, 8-bit, 8 bit, game boy, gameboy, nes, c64, sid",
        BuiltinId::Speech => "voice, vocal, vocals, vocaloid, sing, singer, singing, lyrics, words, choir, talk",
        BuiltinId::Strings => "guitar, acoustic guitar, electric guitar, bass, piano, grand piano, upright piano, violin, viola, cello, harp, harpsichord, orchestra, mandolin, banjo, ukulele, sitar",
        BuiltinId::Winds => "flute, recorder, clarinet, oboe, bassoon, saxophone, sax, trumpet, trombone, horn, tuba, brass, woodwind, orchestra, whistle",
        BuiltinId::Modular => "synthesizer, synthesiser, patch, cables, analog, analogue, drone",
        BuiltinId::Spectral => "additive, resynthesis, pad, texture, synthesizer, synthesiser",
        BuiltinId::Machine(m) => match m {
            M::JunoChorus | M::Dimension => "width, thicken, doubler, modulation",
            M::StringEnsemble => "chorus, solina, modulation",
            M::BbdFlanger => "jet, modulation, analog, analogue",
            M::BbdDelay => "echo, analog, analogue",
            M::TapeEcho => "delay, space echo",
            M::SpringReverb => "surf, guitar amp, dub",
            M::PlateReverb => "vocal reverb, space",
            M::Phaser => "modulation, sweep",
            M::Rotary => "leslie, organ, modulation, vibrato",
            M::RingMod => "robot, metallic, bell",
            M::Shifter => "detune, barber pole",
            M::Drive => "distortion, overdrive, fuzz, guitar pedal",
        },
        BuiltinId::GuitarAmp => "distortion, overdrive, cabinet, speaker, metal",
        BuiltinId::Room => "reverb, space, ambience",
        BuiltinId::DrumBus => "punch, glue, kit, compressor",
        BuiltinId::Section => "ensemble, unison, orchestra, doubler",
        BuiltinId::Fm => "bell, electric piano, dx7, operator, digital, bass, synthesizer, synthesiser",
        BuiltinId::Wavetable => "dubstep, growl, wobble, edm, supersaw, synthesizer, synthesiser, serum",
        BuiltinId::Sampler => "sample, sfz, pads, slicer, kit, mpc, recording",
        BuiltinId::ElectricPiano => "rhodes, wurlitzer, keys, keyboard, tine, reed",
        BuiltinId::Organ => "hammond, drawbar, church, gospel, keys, keyboard, leslie",
        BuiltinId::Limiter => "maximiser, maximizer, loudness, mastering, ceiling, clipper",
        BuiltinId::Multiband => "mastering, ott, dynamics",
        BuiltinId::Transient => "attack, punch, sustain, drums",
        BuiltinId::Convolution => "impulse response, hall, church, space, cabinet",
        BuiltinId::Granular => "grains, cloud, texture, freeze, ambient",
        BuiltinId::Glitch => "stutter, beat repeat, chop, reverse, tape stop",
        BuiltinId::VocalTune => "autotune, auto-tune, pitch correction, voice, harmony, harmoniser, harmonizer, formant",
        BuiltinId::Vocoder => "robot, voice, vocal, talkbox",
        BuiltinId::Machinery => "industrial, factory, engine, metal, noise, sound effects",
        BuiltinId::Shaper(s) => match s {
            S::Arpeggiator => "arp, pattern, sequencer",
            S::Chord => "harmony, strum",
            S::Scale => "key, quantise, quantize, harmony",
            S::NoteEcho => "delay, repeat",
            S::Velocity => "dynamics, humanise, humanize, random",
            S::KeyRange => "split, transpose, octave, zone",
        },
        BuiltinId::Split => "multiband, crossover, mid, side, parallel, bands",
        BuiltinId::External => "hardware, outboard, midi out",
        BuiltinId::DeEsser => "sibilance, voice, vocal",
        BuiltinId::NoiseRemover => "denoise, hiss, hum, restoration",
    }
}

/// A plugin that is installed on this machine and could not be looked at.
///
/// It crashed the scanner, or hung it. Kept in the catalogue and shown by the
/// picker because the alternative — quietly leaving it out — is the DAW's
/// oldest unanswerable support question: "why isn't my plugin in the list?"
#[derive(Clone, PartialEq, Debug)]
pub struct Skipped {
    /// The bundle's name, as it is written on disk.
    pub name: String,
    /// What it did, in a few words.
    pub why: String,
}

/// Every plugin this build can instantiate.
#[derive(Clone, Default, Debug)]
pub struct Catalogue {
    offers: Vec<Offer>,
    scanned: bool,
    skipped: Vec<Skipped>,
}

impl Catalogue {
    /// The built-ins alone — no `dlopen`, no filesystem, always available.
    ///
    /// What a session starts with, so a picker opened before the scan finishes
    /// is still a usable picker rather than an empty box.
    pub fn builtins() -> Self {
        Self {
            offers: offers(applause_hosts::builtins()),
            scanned: false,
            skipped: Vec::new(),
        }
    }

    /// The built-ins, and the disk will not be looked at: [`scan`](Self::scan)
    /// is already done.
    ///
    /// For a caller whose plugin list must be a fact about the *program* rather
    /// than about the machine — a fixture, a test, a headless render. Without
    /// it, opening a picker in a test `dlopen`s whatever the author of the test
    /// happens to have installed, which is both slow and somebody else's
    /// segfault.
    pub fn builtins_only() -> Self {
        Self {
            scanned: true,
            ..Self::builtins()
        }
    }

    /// Look at the disk, and wait for the answer. **Not cheap** — see the
    /// module docs; a frontend wants
    /// [`Session::begin_plugin_scan`](crate::Session::begin_plugin_scan)
    /// instead, and this is for a CLI, a test, and anything else that has
    /// nothing else to be doing.
    ///
    /// Idempotent: a second call is free, so a caller may call it every time it
    /// needs the list without deciding whether it has already been called.
    pub fn scan(&mut self) {
        if self.scanned {
            return;
        }
        self.adopt(&Scanner::new().scan());
    }

    /// Take the findings of a scan that happened elsewhere — the background
    /// one, or a shared one an app ran once for several sessions.
    ///
    /// The built-ins are re-added here rather than being left over from
    /// before: a report is *only* about the disk, so building the list from
    /// both halves every time is what keeps a second scan from dropping the
    /// shelf or listing it twice.
    pub fn adopt(&mut self, report: &Report) {
        let mut descs = applause_hosts::builtins();
        descs.extend(report.descs.iter().cloned());
        self.offers = offers(descs);
        self.skipped = report
            .skipped
            .iter()
            .map(|s| Skipped {
                name: s.label.clone(),
                why: s.why.clone(),
            })
            .collect();
        self.scanned = true;
    }

    /// Whether the disk has been looked at. A picker says "built-ins only" on
    /// the strength of this rather than on an empty result, because a machine
    /// with no third-party plugins is a different fact from a scan not yet run.
    pub fn is_scanned(&self) -> bool {
        self.scanned
    }

    /// Forget that the disk was ever looked at, so the next scan looks again.
    /// What "rescan plugins" is, from here.
    pub fn forget_scan(&mut self) {
        *self = Catalogue::builtins();
    }

    pub fn offers(&self) -> &[Offer] {
        &self.offers
    }

    /// Plugins that are installed and could not be loaded — see [`Skipped`].
    pub fn skipped(&self) -> &[Skipped] {
        &self.skipped
    }

    /// Mark the offers the user has hidden.
    ///
    /// A predicate rather than a list, so the list itself stays in one place
    /// (`applause_scan::Ignored`, which is what gets written to disk) and this
    /// only ever holds a derived flag. Called whenever either side changes: a
    /// scan lands, or the user hides something.
    pub fn hide(&mut self, ignored: impl Fn(&PluginRef) -> bool) {
        for o in &mut self.offers {
            o.ignored = ignored(&o.plugin);
        }
    }

    /// How many offers are hidden — what a manager's "N hidden" line says, and
    /// how a picker knows to mention that a filter is not the whole story.
    pub fn ignored(&self) -> usize {
        self.offers.iter().filter(|o| o.ignored).count()
    }

    /// The offers a picker should show: those matching `needle`, and — when
    /// `kind` is given — only those that can fill that slot. **Hidden plugins
    /// are not offered** — that is what hiding one means, and the plugin
    /// manager is the surface that shows them anyway.
    ///
    /// An instrument slot really cannot take an effect: the model's
    /// `PluginSlot::Instrument` is the head of a MIDI track and an effect there
    /// would receive notes it has no way to sound. Filtering is the honest
    /// presentation; refusing after the click is not.
    pub fn matching(&self, needle: &str, kind: Option<PluginKind>) -> Vec<&Offer> {
        let offers = self.offers.iter().filter(|o| !o.ignored);
        let offers = offers.filter(|o| kind.is_none_or(|k| o.kind == k));
        let mut found: Vec<&Offer> = offers.filter(|o| o.matches(needle)).collect();
        found.sort_by_key(|o| o.rank(needle));
        found
    }
}

/// Host descriptors to offers, in one place. Sorted by format then name, so a
/// picker's list is stable across scans and the built-ins — the ones that are
/// always there — come first.
fn offers(descs: Vec<applause_hosts::PluginDesc>) -> Vec<Offer> {
    let mut out: Vec<Offer> = descs
        .into_iter()
        .map(|d| Offer {
            plugin: d.key.plugin_ref(),
            name: d.name,
            vendor: d.vendor,
            kind: d.kind,
            format: Format::of(&d.key.plugin_ref()),
            // Set afterwards, by whoever holds the user's list — see
            // [`Catalogue::hide`].
            ignored: false,
        })
        .collect();
    out.sort_by(|a, b| a.format.cmp(&b.format).then_with(|| a.name.cmp(&b.name)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_catalogue_offers_the_builtins_and_says_it_has_not_looked() {
        let c = Catalogue::builtins();
        assert!(!c.is_scanned(), "nothing was scanned yet");
        assert!(!c.offers().is_empty(), "the built-ins are always there");
        assert!(
            c.offers().iter().all(|o| o.format == Format::Builtin),
            "a catalogue that has not scanned cannot know about a third-party plugin"
        );
    }

    #[test]
    fn every_offer_names_a_plugin_the_document_can_hold() {
        // The point of the type. An offer whose `plugin` were wrong would
        // insert *something else*, which no later check would catch.
        for o in Catalogue::builtins().offers() {
            assert_eq!(
                Format::of(&o.plugin),
                o.format,
                "{} disagrees about its format",
                o.name
            );
        }
    }

    #[test]
    fn a_hidden_plugin_is_not_offered_but_is_still_listed() {
        // The two halves of hiding. A picker must not offer it — that is what
        // the user asked for — and the manager must still be able to show it,
        // or there is no way to change their mind.
        let mut c = Catalogue::builtins();
        let reverb = PluginRef::Builtin(applause_plugin::BuiltinId::Reverb);
        c.hide(|p| *p == reverb);

        assert_eq!(c.ignored(), 1);
        assert!(
            c.offers().iter().any(|o| o.plugin == reverb && o.ignored),
            "the manager cannot find it to un-hide it"
        );
        assert!(
            !c.matching("", None).iter().any(|o| o.plugin == reverb),
            "the picker offered a plugin the user hid"
        );
        assert!(
            !c.matching("reverb", None)
                .iter()
                .any(|o| o.plugin == reverb),
            "searching for it by name got around the hiding"
        );

        // And it comes back.
        c.hide(|_| false);
        assert_eq!(c.ignored(), 0);
        assert!(c
            .matching("reverb", None)
            .iter()
            .any(|o| o.plugin == reverb));
    }

    #[test]
    fn an_instrument_slot_is_not_offered_an_effect() {
        let c = Catalogue::builtins();
        let heads = c.matching("", Some(PluginKind::Instrument));
        assert!(
            !heads.is_empty(),
            "there is at least one built-in instrument"
        );
        assert!(heads.iter().all(|o| o.kind == PluginKind::Instrument));
        assert!(
            heads.len() < c.offers().len(),
            "the built-in shelf is mostly effects, so the filter must remove some"
        );
    }

    #[test]
    fn the_filter_is_a_substring_of_what_is_written_on_the_row() {
        let c = Catalogue::builtins();
        let delay = c.matching("del", None);
        assert!(
            delay.iter().any(|o| o.name == "Delay"),
            "got {:?}",
            delay.iter().map(|o| &o.name).collect::<Vec<_>>()
        );
        assert!(
            !c.matching("", None).is_empty(),
            "an empty filter hides nothing"
        );
        assert!(c.matching("zzzznotaplugin", None).is_empty());
        assert_eq!(
            c.matching("in", None).len(),
            c.offers().len(),
            "the format tag is one of the things a row says, so it filters too"
        );
    }

    #[test]
    fn what_is_called_just_that_comes_first() {
        let c = Catalogue::builtins();
        let names = |typed: &str| -> Vec<&str> {
            let found = c.matching(typed, None);
            found.iter().map(|o| o.name.as_str()).collect()
        };
        let reverbs = names("Reverb");
        assert_eq!(reverbs[0], "Reverb");
        assert!(reverbs.contains(&"Plate Reverb") && reverbs.contains(&"Convolution Reverb"));
        assert_eq!(names("dr")[..3], ["Drive", "Drum Bus", "Drum Machine"]);
        for typed in ["chorus", "delay", "flanger"] {
            assert!(names(typed)[0].eq_ignore_ascii_case(typed) && names(typed).len() > 1);
        }
    }

    #[test]
    fn the_order_is_the_same_every_time() {
        // A picker whose rows moved between openings would be one where muscle
        // memory is a liability. Cheap to guarantee, expensive to retrofit.
        let a = Catalogue::builtins();
        let b = Catalogue::builtins();
        let names: Vec<_> = a.offers().iter().map(|o| &o.name).collect();
        let again: Vec<_> = b.offers().iter().map(|o| &o.name).collect();
        assert_eq!(names, again);
    }

    #[test]
    fn the_built_ins_come_first_and_each_format_is_alphabetical() {
        // The *sort*, which the determinism test above cannot see: two
        // catalogues built from the same list agree however they were ordered.
        // It matters once a real scan is in the mix, because a filesystem walk
        // hands back whatever order the directory was in — so the assertion has
        // to be on the ordering itself, over a list deliberately given to this
        // in the wrong one.
        let scrambled = vec![
            applause_hosts::PluginDesc {
                key: applause_hosts::PluginKey::Lv2 {
                    uri: "urn:a".into(),
                },
                name: "Amp".into(),
                vendor: "v".into(),
                kind: PluginKind::Effect,
            },
            applause_hosts::PluginDesc {
                key: applause_hosts::PluginKey::Builtin(applause_plugin::BuiltinId::Reverb),
                name: "Reverb".into(),
                vendor: "Applause".into(),
                kind: PluginKind::Effect,
            },
            applause_hosts::PluginDesc {
                key: applause_hosts::PluginKey::Lv2 {
                    uri: "urn:z".into(),
                },
                name: "Zither".into(),
                vendor: "v".into(),
                kind: PluginKind::Effect,
            },
        ];
        // The input is neither sorted nor reverse-sorted, so neither "left it
        // alone" nor "flipped it" can pass by accident.
        let sorted: Vec<_> = offers(scrambled).into_iter().map(|o| o.name).collect();
        assert_eq!(sorted, vec!["Reverb", "Amp", "Zither"]);
    }
    #[test]
    fn a_catalogue_that_was_told_the_answer_does_not_go_looking() {
        // What a fixture relies on. Without the `scanned` flag being *already*
        // set, the first picker a test opens `dlopen`s the machine it happens
        // to be running on — seconds of load time, a plugin list that differs
        // per developer, and somebody else's teardown bug in our test run.
        let mut c = Catalogue::builtins_only();
        assert!(
            c.is_scanned(),
            "a sealed catalogue has already looked, by definition"
        );
        let before = c.offers().len();
        c.scan();
        assert_eq!(c.offers().len(), before, "the scan was not a no-op");
        assert!(
            c.offers().iter().all(|o| o.format == Format::Builtin),
            "something from the disk got in"
        );
    }
}
