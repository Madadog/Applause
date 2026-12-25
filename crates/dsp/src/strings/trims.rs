//! **How much each instrument is turned up or down**, so that choosing another
//! changes the sound and not its place in the mix.
//!
//! They were **measured**, not chosen: each instrument plays at a
//! few places in its range, as it is usually played, and is turned to the same
//! loudness (`print_the_trims` measures them again, and
//! `the_trims_are_current` fails when an instrument has moved away from its
//! number).

/// What they are turned to, in LUFS over the loudest 400 ms: what the
/// synthesizer's sounds are, a chord of one that plays chords and a note of one
/// that does not.
pub const CHORD: f32 = -17.0;
pub const NOTE: f32 = -20.0;
/// And where the peak of as many notes as two hands strike has to stay under, as
/// hard as can be, in dB: some are turned down further for that.
pub const MOST: f32 = -1.0;

/// In the order of [`super::instruments::INSTRUMENTS`], in dB.
pub static TRIMS: &[f32] = &[
    -0.6,  // Nylon Guitar
    -0.2,  // Nylon, Fingertips
    -0.8,  // Nylon, Concert
    -4.9,  // Nylon Guitar, As It Was
    -2.5,  // Steel Guitar
    -3.7,  // Steel Guitar, As It Was
    -1.3,  // Steel, Fingers
    -0.3,  // Twelve-String
    -0.5,  // Dreadnought, Open G
    -9.8,  // Electric, Neck Pickup
    -7.0,  // Electric, Bridge Pickup
    -5.5,  // Electric, Both
    -8.4,  // Electric, Fingernail
    -5.7,  // Electric, Warm
    -1.5,  // Electric, Driven
    -4.7,  // Electric, Lead
    -5.1,  // Baritone
    3.2,   // Lap Steel
    -6.2,  // Electric Bass, Fingers
    -5.6,  // Electric Bass, Pick
    -10.5, // Slap Bass
    -1.9,  // Fretless Bass
    -3.0,  // Upright Bass
    -20.3, // Violin
    -20.3, // Viola
    -20.4, // Cello
    -21.6, // Double Bass
    -18.1, // Violin Section
    -17.2, // Cello Section
    -21.9, // Hardanger Fiddle
    -15.4, // Erhu
    -17.7, // Hurdy-Gurdy
    3.7,   // Lute
    0.1,   // Oud
    -1.7,  // Bluegrass Banjo
    -1.3,  // Mandolin
    -0.7,  // Bouzouki
    0.6,   // Ukulele
    -6.3,  // Harp
    -6.6,  // Kora
    0.7,   // Pipa
    1.9,   // Shamisen
    -3.0,  // Sitar
    -2.3,  // Tanpura
    -5.6,  // Koto
    -5.6,  // Guzheng
    1.3,   // Grand Piano
    0.8,   // Small Grand
    -2.7,  // Upright Piano
    3.6,   // Felt Piano
    2.7,   // Soft Piano
    -1.8,  // Honky-Tonk Piano
    -2.9,  // Tack Piano
    2.4,   // Fortepiano
    4.7,   // Prepared Piano
    -8.0,  // Grand Piano, As It Was
    -11.6, // Harpsichord
    -12.0, // Harpsichord, Two Choirs
    -0.1,  // Clavichord
    -2.8,  // Clavinet
    -7.7,  // Hammered Dulcimer
    -10.9, // Santur
    -10.4, // Cimbalom
    -4.7,  // Berimbau
    -5.6,  // Everlasting Guitar
    -21.3, // Bowed Piano
    -7.0,  // Cathedral Harp
    -0.6,  // Jawari Bass
    -5.0,  // Wire Gamelan
    -16.0, // First Violins
    -15.3, // Second Violins
    -13.8, // Violas
    -15.1, // Cellos
    -16.4, // Double Basses
    -14.3, // String Orchestra
    -13.4, // Chamber Orchestra
    -15.8, // String Quartet
    -0.9,  // Guitar Orchestra
    0.4,   // Guitars, Divided
    -5.0,  // Steel Guitar, Twice
    -4.6,  // Electric, Double-Tracked
    -4.6,  // Electric, Four Takes
    3.5,   // Ukulele Group
    -0.3,  // Bouzouki Band
    1.5,   // Mandolin Orchestra
    5.7,   // Balalaika Orchestra
    -8.3,  // Harps
    1.2,   // Kotos
    -1.1,  // Hard Rock Crunch
    -0.3,  // Classic Metal Rhythm
    -3.6,  // Classic Metal Lead
    -0.3,  // Thrash Rhythm
    -1.5,  // Death, Chainsaw
    -3.9,  // Black, Thin and Quick
    -0.2,  // Doom, Fuzz
    0.1,   // Sludge
    -0.6,  // Groove, Drop D
    -0.4,  // Nu, Seven Strings
    -0.5,  // Djent, Eight Strings
    -0.3,  // Metalcore, Drop C
    -2.5,  // Industrial
    -1.1,  // Punk, Downstrokes
    -4.3,  // Shred Lead
    -3.0,  // Neoclassical Lead
    -3.3,  // Harmony Leads, A Minor
    -1.4,  // Wah Lead
    -2.3,  // Slide, Overdriven
    -2.5,  // Feedback, Drifting
    -3.2,  // Thrash, Two Takes
    -3.3,  // Djent, Two Takes
    -2.9,  // Metalcore, Four Takes
    1.6,   // Bass, Picked and Driven
    -1.0,  // Bass, Clanky
    -0.2,  // Bass, Fuzz
    -1.6,  // Bass, Clean and Driven
];
