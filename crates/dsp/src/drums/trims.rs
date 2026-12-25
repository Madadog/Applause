//! **How much each recipe is turned up or down**, so that choosing another
//! model changes the sound of a drum and not its place in the mix.
//!
//! The recipes in [`super::models`] are written by ear-shaped arithmetic and
//! come out at whatever level they come out at. These numbers are the
//! correction, in dB, and they were **measured**, not chosen: each recipe was
//! rendered plain at full velocity, and turned half by its peak and half by
//! its loudness towards the slot's own (see `the_trims_are_current`, which
//! fails when a recipe has moved away from its number, and
//! `print_the_trims`, which measures them again).

/// Row `n` is note `35 + n`; column `m` is model `m + 1`.
static TRIMS: [&[f32]; 48] = [
    &[
        0.1, -1.4, -0.2, -0.3, -4.1, 0.3, -2.9, -2.2, 2.2, -0.7, 6.3, 7.3, 4.7, 4.6,
    ], // Acoustic Kick
    &[
        0.2, -1.3, -0.1, -0.2, -4.0, 0.5, -2.3, -2.1, 2.4, -0.6, 6.4, 7.3, 4.7, 4.4,
    ], // Kick
    &[-5.1, -5.4, -1.7, -1.0, 1.1, -3.1], // Side Stick
    &[
        0.0, -0.2, -1.3, -0.9, 2.2, -0.6, -2.6, 2.6, -2.9, 1.3, 0.7, 1.5, 1.0, 0.6, -1.0, 0.6, -1.8,
    ], // Snare
    &[3.2, 0.4, 3.2, 0.3, -4.3, 2.3],     // Clap
    &[
        0.1, -0.1, -1.3, -0.6, 2.4, -0.5, -2.6, 4.2, -2.8, 1.4, 0.3, 1.8, -0.1, -0.2, -2.4, -0.3,
        -2.1,
    ], // Electric Snare
    &[-0.2, 0.5, -0.5, 0.5, -0.4, -0.4, 2.3, 1.5, 2.2, 3.6], // Low Floor Tom
    &[7.9, 6.6, 6.5, 9.0, 6.4, 0.2, 0.2, 8.2, -4.5, -4.3], // Closed Hat
    &[-0.4, 0.4, -0.7, 0.5, -0.3, -0.8, 3.2, 1.2, 3.3, 4.3], // High Floor Tom
    &[2.4, 3.2, 5.5, 7.1, 2.7, -0.4, -1.2, 6.7, -0.3, -0.3], // Pedal Hat
    &[-0.5, 0.2, -1.0, 0.4, -0.8, -0.8, 4.0, 0.9, 4.2, 5.0], // Low Tom
    &[4.1, 4.8, 5.5, 4.5, 2.5, -1.7, -3.6, 5.9, -0.0, -0.1], // Open Hat
    &[-0.6, 0.3, -1.1, 0.3, -0.5, -1.0, 2.8, 1.9, 3.3, 4.1], // Low-Mid Tom
    &[-0.5, 0.5, -1.0, 0.3, -0.3, -0.9, 3.9, 3.6, 3.8, 4.9], // High-Mid Tom
    &[4.0, 2.1, -0.5, -3.6, -0.4, 1.9, 0.7, 0.6], // Crash
    &[-0.4, 0.3, -1.0, 0.0, -0.3, -0.8, 4.2, 1.9, 3.6, 4.9], // High Tom
    &[4.9, 2.9, 5.0, -1.1, 5.9, -3.0, -3.2], // Ride
    &[1.6, 0.4, -0.9, -3.9, -0.3, -1.1, 1.4, 3.4], // China
    &[-3.6, -4.2, -4.2, -6.1, -1.2, -1.2, -2.0], // Ride Bell
    &[-0.3, 1.6, -2.3, 5.3, -3.2],        // Tambourine
    &[4.0, 4.0, 1.4, -2.3, 1.4, 3.2, 0.8, 3.4], // Splash
    &[6.5, 0.0, -1.3, 0.0, 2.2],          // Cowbell
    &[3.8, 2.6, -0.5, -3.0, 0.3, 2.4, 0.4, -0.4], // Crash 2
    &[9.8, 2.8, 4.6, 9.0],                // Vibraslap
    &[7.7, 3.2, 5.5, -0.7, 6.6, -1.4, -1.4], // Ride 2
    &[0.3, 0.8, 1.3, 2.8, -0.7],          // High Bongo
    &[-0.1, 0.1, 0.9, 2.0, 0.6],          // Low Bongo
    &[1.8, 1.4, 2.9, 2.0, -2.8],          // Mute Conga
    &[-0.9, -0.5, 0.1, 1.3, 4.4],         // High Conga
    &[-1.1, -0.7, -0.3, 1.0, 4.0],        // Low Conga
    &[-1.5, -1.4, -1.0, 0.6, -0.0],       // High Timbale
    &[-1.6, -1.5, -1.2, 0.6, 0.2],        // Low Timbale
    &[5.5, -1.2, -1.6, -0.5, -3.3],       // High Agogo
    &[6.2, -1.0, -1.8, -0.5, 0.5],        // Low Agogo
    &[8.9, 10.0, 7.7, 11.1, -2.2],        // Cabasa
    &[6.9, 7.0, 6.5, 8.8, -1.8],          // Maracas
    &[-1.4, -3.5, -3.3, -2.4],            // Short Whistle
    &[-1.6, -3.6, -3.5, -2.4],            // Long Whistle
    &[11.0, 4.3, 3.9, 8.5],               // Short Guiro
    &[9.2, 3.0, 2.6, 7.4],                // Long Guiro
    &[0.8, 1.8, 1.8, 3.7],                // Claves
    &[1.8, 1.6, 2.4, 4.5],                // High Woodblock
    &[1.8, 1.2, 2.2, 4.2],                // Low Woodblock
    &[-0.5, -0.7, -1.7, -0.9],            // Mute Cuica
    &[-1.1, -1.5, -2.4, -1.4],            // Open Cuica
    &[9.0, 1.0, 0.4, 1.3, -2.1],          // Mute Triangle
    &[6.6, -3.6, -3.8, -2.0, -0.9],       // Open Triangle
    &[12.8, 10.8, 8.0, 14.5, -1.4],       // Shaker
];

/// The correction for a note played by a model (1-based).
pub fn db(note: u8, model: u8) -> f32 {
    let row = TRIMS.get((note as usize).wrapping_sub(35));
    row.and_then(|r| r.get((model as usize).wrapping_sub(1)))
        .copied()
        .unwrap_or(0.0)
}
