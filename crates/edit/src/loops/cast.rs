//! **Who plays what**: the instrument, and the preset of it, that each bass
//! line and each chord part of the library is played on when it brings its own.
//!
//! One row for each, by its id, and in the row how loud it is made. Nothing
//! else in the program says any of this, so a preset that is made louder or
//! softer is put right here and nowhere else.
//!
//! # How they are chosen
//!
//! What such a line is played on in the music it is from, out of what there
//! is: an upright bass walks, a tuba plays the polka. The instrument has to
//! have every note of the part in every key, and to speak in well under the
//! length of its notes. The bass is what is lowest: whoever plays the chords
//! has less than it below 120 Hz. Of two that suit, the one that costs less.
//! None is altered, so that the instrument's face says which preset it is.
//!
//! # How the levels are found
//!
//! Every preset is as loud as every other for the same chord held. A walking
//! bass and a chord every other bar are not the same chord held, so each part
//! is played by itself, over its own changes at its own tempo, measured with
//! the loudness meter, and moved to where its kind belongs: see
//! `tests/loops_library.rs`, which prints the numbers and complains about any
//! that are out. The drums are as loud as `KITS` says.

use applause_model::plugin::BuiltinId::{self, *};
use applause_session::{shelf, strings, synth, winds};

/// The id of an entry, the instrument, the name of its preset, and what the
/// fader of its track is set to, in dB.
pub type Row = (&'static str, BuiltinId, &'static str, f32);

#[rustfmt::skip]
const BASSES: &[Row] = &[
    ("bass/two-beat", Strings, "Electric Bass, Fingers", -1.5),
    ("bass/country-fours", Strings, "Electric Bass, Fingers", -1.5),
    ("bass/country-loose", Strings, "Electric Bass, Fingers", -0.5),
    ("bass/country-walkup", Strings, "Upright Bass", 2.0),
    ("bass/bluegrass", Strings, "Upright Bass", 2.5),
    ("bass/rockabilly", Strings, "Upright Bass", 0.5),
    ("bass/western-swing", Strings, "Upright Bass", 2.5),
    ("bass/country-waltz", Strings, "Electric Bass, Fingers", -1.0),
    ("bass/travelling", Strings, "Electric Bass, Fingers", -0.5),
    ("bass/polka", Winds, "Tuba", 0.5),
    ("bass/celtic", Strings, "Upright Bass", 2.0),
    ("bass/stomp", Strings, "Upright Bass", 1.5),
    ("bass/blues-shuffle", Strings, "Electric Bass, Fingers", -1.5),
    ("bass/blues-box", Strings, "Electric Bass, Fingers", 0.0),
    ("bass/blues-walk", Strings, "Upright Bass", 0.0),
    ("bass/slow-blues", Strings, "Electric Bass, Fingers", -0.5),
    ("bass/rumba-blues", Strings, "Electric Bass, Fingers", -2.0),
    ("bass/boogie", Strings, "Upright Piano", -1.5),
    ("bass/boogie-octaves", Strings, "Upright Piano", -1.5),
    ("bass/boogie-rock", Strings, "Electric Bass, Pick", -2.5),
    ("bass/walking", Strings, "Upright Bass", -0.5),
    ("bass/walking-chromatic", Strings, "Upright Bass", -2.0),
    ("bass/walking-inside", Strings, "Upright Bass", -0.5),
    ("bass/two-feel", Strings, "Upright Bass", 2.5),
    ("bass/jazz-ballad", Strings, "Fretless Bass", 1.5),
    ("bass/jazz-waltz", Strings, "Upright Bass", -1.0),
    ("bass/fusion", Strings, "Fretless Bass", 0.5),
    ("bass/second-line", Winds, "Sousaphone", -2.0),
    ("bass/stride", Strings, "Small Grand", -2.5),
    ("bass/stride-double", Strings, "Small Grand", -2.0),
    ("bass/ragtime", Strings, "Honky-Tonk Piano", 0.5),
    ("bass/rock-eighths", Strings, "Electric Bass, Pick", -1.5),
    ("bass/rock-pedal", Strings, "Electric Bass, Pick", -1.5),
    ("bass/rock-ballad", Strings, "Electric Bass, Fingers", 0.0),
    ("bass/rock-riff", Strings, "Electric Bass, Pick", 0.0),
    ("bass/hard-rock", Strings, "Bass, Picked and Driven", -3.5),
    ("bass/grunge", Strings, "Bass, Clean and Driven", -3.0),
    ("bass/half-time", Strings, "Bass, Clean and Driven", -3.5),
    ("bass/surf", Strings, "Electric Bass, Pick", -2.5),
    ("bass/post-punk", Strings, "Electric Bass, Pick", 1.5),
    ("bass/motorik", Strings, "Electric Bass, Fingers", -1.5),
    ("bass/indie-octaves", Strings, "Electric Bass, Pick", -1.0),
    ("bass/garage", Strings, "Electric Bass, Pick", -1.0),
    ("bass/prog", Strings, "Bass, Clanky", -2.0),
    ("bass/punk", Strings, "Bass, Picked and Driven", -4.5),
    ("bass/gallop", Strings, "Bass, Clanky", -3.5),
    ("bass/thrash", Strings, "Bass, Clanky", -3.0),
    ("bass/breakdown", Strings, "Bass, Clean and Driven", -1.0),
    ("bass/blast", Strings, "Bass, Picked and Driven", -4.5),
    ("bass/doom", Strings, "Bass, Fuzz", -4.0),
    ("bass/pop-eighths", Fm, "Solid Bass", 0.5),
    ("bass/pop-roots", Fm, "Round Sub", -0.5),
    ("bass/pop-sixties", Strings, "Electric Bass, Fingers", -1.0),
    ("bass/pop-syncopated", Fm, "Solid Bass", 0.0),
    ("bass/motown", Strings, "Electric Bass, Fingers", -1.0),
    ("bass/memphis", Strings, "Electric Bass, Fingers", -1.0),
    ("bass/boogaloo", Strings, "Electric Bass, Fingers", 0.0),
    ("bass/soul-ballad", Strings, "Electric Bass, Fingers", -1.0),
    ("bass/funk-one", Strings, "Electric Bass, Fingers", 0.5),
    ("bass/funk-sixteenths", Strings, "Electric Bass, Fingers", 0.5),
    ("bass/go-go", Strings, "Electric Bass, Fingers", 0.5),
    ("bass/greasy", Strings, "Electric Bass, Fingers", 0.5),
    ("bass/slap", Strings, "Slap Bass", -2.5),
    ("bass/slap-octaves", Strings, "Slap Bass", -3.5),
    ("bass/linear", Strings, "Electric Bass, Fingers", 1.0),
    ("bass/disco", Strings, "Electric Bass, Fingers", -2.0),
    ("bass/disco-gallop", Strings, "Electric Bass, Fingers", -3.5),
    ("bass/nu-disco", Strings, "Electric Bass, Fingers", 0.0),
    ("bass/neo-soul", Strings, "Electric Bass, Fingers", -0.5),
    ("bass/new-jack", Fm, "Slap Bass", 1.5),
    ("bass/slow-jam", Strings, "Fretless Bass", 3.0),
    ("bass/gospel-shout", Strings, "Electric Bass, Fingers", -1.0),
    ("bass/gospel-pocket", Strings, "Electric Bass, Fingers", 0.0),
    ("bass/one-drop", Strings, "Electric Bass, Fingers", 0.5),
    ("bass/rockers", Strings, "Electric Bass, Fingers", -1.0),
    ("bass/dub", Fm, "Round Sub", 0.5),
    ("bass/steppers", Wavetable, "Round Bottom", 2.0),
    ("bass/ska", Strings, "Electric Bass, Fingers", -0.5),
    ("bass/dancehall", Fm, "Rubber Bass", 1.5),
    ("bass/tumbao", Strings, "Upright Bass", 2.0),
    ("bass/son", Strings, "Upright Bass", 1.5),
    ("bass/cha-cha", Strings, "Upright Bass", 2.0),
    ("bass/bolero", Strings, "Upright Bass", 3.5),
    ("bass/songo", Strings, "Electric Bass, Fingers", -0.5),
    ("bass/merengue", Strings, "Electric Bass, Fingers", -0.5),
    ("bass/cumbia", Strings, "Electric Bass, Fingers", -0.5),
    ("bass/bachata", Strings, "Electric Bass, Fingers", -1.5),
    ("bass/reggaeton", Fm, "Round Sub", 0.0),
    ("bass/tango", Strings, "Upright Bass", 2.0),
    ("bass/habanera", Strings, "Upright Bass", -1.0),
    ("bass/latin-trap", Fm, "Round Sub", -0.5),
    ("bass/bossa", Strings, "Upright Bass", 1.5),
    ("bass/samba", Strings, "Electric Bass, Fingers", -2.5),
    ("bass/partido-alto", Strings, "Electric Bass, Fingers", 1.0),
    ("bass/baiao", Strings, "Electric Bass, Fingers", -1.5),
    ("bass/afrobeat", Strings, "Electric Bass, Fingers", 1.0),
    ("bass/highlife", Strings, "Electric Bass, Fingers", -1.5),
    ("bass/soukous", Strings, "Electric Bass, Fingers", 0.0),
    ("bass/log-drum", Wavetable, "Hollow Log", 3.0),
    ("bass/bembe", Strings, "Upright Bass", 2.0),
    ("bass/boom-bap", Strings, "Upright Bass", 2.5),
    ("bass/lo-fi", Strings, "Fretless Bass", 3.0),
    ("bass/west-coast", PolySynth, "Ladder Bass", 1.5),
    ("bass/eight-oh-eight", Fm, "Round Sub", -0.5),
    ("bass/drill", Fm, "Round Sub", -1.0),
    ("bass/phonk", Wavetable, "Tar Pit", 1.0),
    ("bass/crunk", Wavetable, "Sixteen Below", 1.5),
    ("bass/house", Organ, "Dance bass", 4.5),
    ("bass/deep-house", Wavetable, "Round Bottom", 1.0),
    ("bass/tech-house", Wavetable, "Rubber Floor", 3.5),
    ("bass/jackin", PolySynth, "Round Bass", 0.5),
    ("bass/acid", PolySynth, "Acid", 1.0),
    ("bass/techno-rumble", Wavetable, "Undertow", 7.5),
    ("bass/techno-sixteenths", Wavetable, "Folded Steel", -1.0),
    ("bass/minimal", Fm, "Rubber Bass", 4.0),
    ("bass/dub-techno", Fm, "Round Sub", 0.0),
    ("bass/euclid", Wavetable, "Deep Coil", -1.0),
    ("bass/euclid-drift", Wavetable, "Rubber Floor", 0.0),
    ("bass/trance", PolySynth, "Wide Bass", 1.0),
    ("bass/psytrance", PolySynth, "Ladder Bass", 2.0),
    ("bass/hardstyle", Wavetable, "Wet Cement", 0.5),
    ("bass/big-beat", PolySynth, "Snarl Bass", 2.0),
    ("bass/synthwave", PolySynth, "Ladder Bass", 0.0),
    ("bass/synthwave-arp", Wavetable, "Sixteen Below", -1.0),
    ("bass/synthwave-octaves", PolySynth, "Wide Bass", -1.5),
    ("bass/ebm", Wavetable, "Folded Steel", -0.5),
    ("bass/electro", PolySynth, "FM Bass", 1.5),
    ("bass/trip-hop", Strings, "Upright Bass", 3.0),
    ("bass/ambient", Wavetable, "Undertow", -3.0),
    ("bass/uk-garage", Wavetable, "Rubber Floor", 2.5),
    ("bass/dubstep", PolySynth, "Wobble", 1.0),
    ("bass/grime", PolySynth, "Rubber Bass", 0.5),
    ("bass/footwork", Fm, "Round Sub", 0.0),
    ("bass/reese", PolySynth, "Reese", -0.5),
    ("bass/dnb-roller", Fm, "Reese Row", 0.5),
    ("bass/jungle", Fm, "Round Sub", 0.5),
    ("bass/liquid", Strings, "Electric Bass, Fingers", -1.5),
    ("bass/balkan", Winds, "Tuba", 1.0),
    ("bass/maqsum", Strings, "Fretless Bass", 1.0),
    ("bass/bhangra", PolySynth, "Round Bass", 0.5),
    ("bass/raga-drone", Strings, "Fretless Bass", 2.5),
    ("bass/flamenco", Strings, "Upright Bass", 1.5),
    ("bass/march", Winds, "Sousaphone", -0.5),
    ("bass/cinematic", Strings, "Double Basses", 0.5),
    ("bass/waltz", Strings, "Upright Bass", 2.0),
    ("bass/ballad", Strings, "Fretless Bass", 3.0),
    ("bass/doo-wop", Strings, "Upright Bass", 3.0),
];

#[rustfmt::skip]
const CHORDS: &[Row] = &[
    ("comp/piano-quarters", Strings, "Grand Piano", 1.5),
    ("comp/piano-eighths", Strings, "Grand Piano", 1.0),
    ("comp/piano-pop", Strings, "Grand Piano", -2.0),
    ("comp/piano-ballad", Strings, "Grand Piano", 2.5),
    ("comp/piano-ballad-sixteenths", Strings, "Grand Piano", 1.5),
    ("comp/power-ballad", Strings, "Grand Piano", 0.5),
    ("comp/doo-wop", Strings, "Upright Piano", 4.5),
    ("comp/gospel", Strings, "Grand Piano", -1.0),
    ("comp/gospel-shout", Strings, "Upright Piano", -1.5),
    ("comp/stride", Strings, "Small Grand", -3.0),
    ("comp/stride-right", Strings, "Small Grand", 0.5),
    ("comp/boogie", Strings, "Upright Piano", -1.5),
    ("comp/blues-piano", Strings, "Upright Piano", 0.5),
    ("comp/slow-blues", Strings, "Upright Piano", 2.0),
    ("comp/rock-n-roll", Strings, "Upright Piano", 3.0),
    ("comp/jazz", Strings, "Small Grand", 1.5),
    ("comp/jazz-busy", Strings, "Small Grand", 1.5),
    ("comp/charleston", Strings, "Small Grand", 0.5),
    ("comp/jazz-ballad", Strings, "Small Grand", 3.5),
    ("comp/jazz-waltz", Strings, "Small Grand", 2.0),
    ("comp/bossa-piano", ElectricPiano, "Plain tines", -0.5),
    ("comp/neo-soul", ElectricPiano, "Tines from side to side", -1.0),
    ("comp/soul-keys", ElectricPiano, "Plain reeds", -2.0),
    ("comp/motown-piano", Strings, "Upright Piano", 4.0),
    ("comp/clav", ElectricPiano, "Strings, both against each other", -1.5),
    ("comp/new-jack", Fm, "Bright Tines", -2.0),
    ("comp/slow-jam", ElectricPiano, "Late at night", -1.0),
    ("comp/lo-fi", ElectricPiano, "Reeds that were left outside", -1.0),
    ("comp/boom-bap", ElectricPiano, "Tines through valves", -3.0),
    ("comp/trap-keys", Wavetable, "Frost Bells", -1.5),
    ("comp/west-coast", Strings, "Upright Piano", 2.0),
    ("comp/montuno", Strings, "Grand Piano", -4.0),
    ("comp/montuno-three-two", Strings, "Nylon Guitar", -5.5),
    ("comp/cha-cha", Strings, "Upright Piano", 1.5),
    ("comp/merengue", Wavetable, "Reed Box", -1.0),
    ("comp/cumbia", Wavetable, "Reed Box", 0.5),
    ("comp/bachata", Strings, "Electric, Neck Pickup", -1.5),
    ("comp/reggaeton", Wavetable, "Nylon Ghost", -1.0),
    ("comp/tango", Wavetable, "Reed Box", -0.5),
    ("comp/bolero", Strings, "Nylon, Fingertips", -2.0),
    ("comp/bossa-guitar", Strings, "Nylon, Fingertips", -6.5),
    ("comp/samba-cavaquinho", Strings, "Mandolin", -1.5),
    ("comp/baiao", Wavetable, "Reed Box", -0.5),
    ("comp/skank", Strings, "Electric, Bridge Pickup", -6.0),
    ("comp/skank-double", Strings, "Electric, Bridge Pickup", -4.5),
    ("comp/bubble", Organ, "The first three", -0.5),
    ("comp/ska", Strings, "Electric, Bridge Pickup", -5.5),
    ("comp/dub-stabs", Organ, "The first three", 0.0),
    ("comp/dancehall", Fm, "Toy Organ", 0.5),
    ("comp/highlife", Strings, "Electric, Neck Pickup", -2.5),
    ("comp/soukous", Strings, "Electric, Bridge Pickup", -2.0),
    ("comp/afrobeat", Strings, "Electric, Bridge Pickup", 3.5),
    ("comp/afrobeat-horns", Winds, "Horn Section", -1.5),
    ("comp/amapiano", ElectricPiano, "Plain tines", 0.0),
    ("comp/campfire", Strings, "Steel Guitar", -8.0),
    ("comp/folk-strum", Strings, "Steel Guitar", -9.5),
    ("comp/sixteenth-strum", Strings, "Steel Guitar", -8.0),
    ("comp/indie-strum", Strings, "Electric, Both", -8.5),
    ("comp/country-strum", Strings, "Steel Guitar", -5.0),
    ("comp/country-two-step", Strings, "Steel Guitar", -9.0),
    ("comp/country-waltz", Strings, "Steel Guitar", -9.0),
    ("comp/travis", Strings, "Steel, Fingers", -5.0),
    ("comp/folk-arpeggio", Strings, "Steel, Fingers", -4.0),
    ("comp/six-eight-pick", Strings, "Steel, Fingers", -5.0),
    ("comp/jig", Strings, "Steel Guitar", -9.5),
    ("comp/polka", Wavetable, "Reed Box", 0.5),
    ("comp/freddie", Strings, "Electric, Warm", -1.5),
    ("comp/blues-shuffle", Strings, "Electric, Driven", -1.0),
    ("comp/rockabilly", Strings, "Electric, Bridge Pickup", -0.5),
    ("comp/power-eighths", Strings, "Hard Rock Crunch", -1.5),
    ("comp/power-open", Strings, "Hard Rock Crunch", -3.5),
    ("comp/punk", Strings, "Punk, Downstrokes", -2.5),
    ("comp/gallop", Strings, "Classic Metal Rhythm", -1.5),
    ("comp/thrash", Strings, "Thrash Rhythm", -3.0),
    ("comp/breakdown", Strings, "Metalcore, Drop C", -2.0),
    ("comp/doom", Strings, "Doom, Fuzz", -6.0),
    ("comp/tremolo", Strings, "Black, Thin and Quick", -3.5),
    ("comp/sweep", PolySynth, "Dirty Lead", -1.5),
    ("comp/garage", Strings, "Electric, Driven", -4.0),
    ("comp/surf", Strings, "Electric, Bridge Pickup", -5.0),
    ("comp/post-punk", Strings, "Electric, Both", -0.5),
    ("comp/funk-scratch", Strings, "Electric, Both", -0.5),
    ("comp/disco-guitar", Strings, "Electric, Neck Pickup", -2.0),
    ("comp/go-go", Strings, "Electric, Both", -1.0),
    ("comp/flamenco", Strings, "Nylon Guitar", -8.5),
    ("comp/organ", Organ, "Ballad", -4.0),
    ("comp/rock-organ", Organ, "Into the valves", -3.0),
    ("comp/strings", Strings, "Chamber Orchestra", -3.5),
    ("comp/staccato", Strings, "String Quartet", 1.0),
    ("comp/disco-strings", Strings, "Violin Section", -6.0),
    ("comp/march", Winds, "French Horns, Four", 0.5),
    ("comp/waltz", Strings, "String Quartet", 1.5),
    ("comp/sleigh", Strings, "Grand Piano", -1.5),
    ("comp/ambient", Wavetable, "Slow Aurora", -0.5),
    ("comp/warm-pad", Wavetable, "Warm Snow", 2.5),
    ("comp/house-piano", Strings, "Grand Piano", -2.0),
    ("comp/house-organ", Organ, "Dance chords", -0.5),
    ("comp/deep-chords", ElectricPiano, "Phased tines", 2.5),
    ("comp/filter-chords", Wavetable, "Seven Suns", -3.0),
    ("comp/rave", PolySynth, "Wide Lead", -3.5),
    ("comp/dub-techno", Wavetable, "Church of Wire", 1.0),
    ("comp/techno-stab", Wavetable, "Fold Pluck", -1.0),
    ("comp/trance-gate", Wavetable, "Seven Suns", -3.5),
    ("comp/trance-arp", Wavetable, "Glint", 0.5),
    ("comp/synth-arp", Wavetable, "Even Steps", 2.5),
    ("comp/random-arp", Wavetable, "Quick Silver", 2.5),
    ("comp/euclid-arp", Wavetable, "Zip Tie", 2.0),
    ("comp/synth-stabs", Wavetable, "Tin Horns", -2.5),
    ("comp/big-chords", Wavetable, "Seven Suns", -8.5),
    ("comp/garage-organ", Organ, "Dance chords", 0.5),
    ("comp/dnb-pad", ElectricPiano, "Bells", -3.5),
    ("comp/dubstep-stab", Wavetable, "Bakelite", -0.5),
    ("comp/cinematic-pulse", Strings, "String Quartet", 1.0),
    ("comp/oud", Strings, "Oud", 3.5),
    ("comp/harmonium", Winds, "Reed Organ Without a Case", -8.5),
    ("comp/klezmer", Wavetable, "Reed Box", 0.0),
];

/// What the fader of a drum track is set to for a kit of the drum machine, by
/// its number, in dB. The kits that are not here are at rest.
///
/// How loud a groove is depends on how much is struck in it, which is as it
/// should be, so what is evened out is only what a kit does to all of its own:
/// brushes are not lost under an upright bass, and an 808 leaves the room to
/// the sub that is written for it.
const KITS: &[(u8, f32)] = &[
    (23, 4.0),
    (24, 2.5),
    (32, -1.5),
    (34, -3.0),
    (35, -3.0),
    (36, -1.5),
    (37, -2.0),
    (38, -4.0),
    (39, -4.0),
    (50, 5.0),
    (51, 1.0),
];

/// How loud the drum machine's kit `kit` is made.
pub fn kit_level(kit: u8) -> f32 {
    let row = KITS.iter().find(|(k, _)| *k == kit);
    row.map_or(0.0, |(_, db)| *db)
}

/// Where a chord part stands between left and right, by the General MIDI
/// program that suits it. A bass and drums are in the middle, and so is
/// whatever is wide by itself: strings, brass, pads and driven guitars. A
/// guitar is a little to the left and a keyboard a little to the right, which
/// is out of the way of a singer and of each other.
pub fn side(program: u8) -> f32 {
    match program {
        0..=23 => 0.15,
        24..=28 => -0.2,
        _ => 0.0,
    }
}

/// Everybody's.
pub fn rows() -> impl Iterator<Item = &'static Row> {
    BASSES.iter().chain(CHORDS)
}

/// What `entry` is played on, and how loud.
pub fn cast(entry: &str) -> Option<(BuiltinId, &'static str, f32)> {
    let row = rows().find(|(id, ..)| *id == entry)?;
    Some((row.1, row.2, row.3))
}

/// A preset's parameters, and what it has beyond them.
pub type Preset = (Vec<(u32, f32)>, Option<Vec<u8>>);

/// The preset of `instrument` that is called `name`.
pub fn preset(instrument: BuiltinId, name: &str) -> Option<Preset> {
    let sets = match instrument {
        Strings => strings::instruments::Instrument::named(name)?.params(),
        Winds => winds::instruments::Instrument::named(name)?.params(),
        PolySynth => {
            let all = synth::presets::all();
            all.iter().find(|p| p.name == name)?.sets.clone()
        }
        _ => {
            let all = shelf::presets(instrument);
            let found = all.iter().find(|p| p.name == name)?;
            return Some((found.sets.clone(), found.state.clone()));
        }
    };
    Some((sets, None))
}
