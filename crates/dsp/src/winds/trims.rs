//! **How much each instrument is turned up or down**, so that choosing another
//! changes the sound and not its place in the mix.
//!
//! They were **measured**, not chosen, as the [strings'](crate::strings::trims)
//! were and to the same loudness: what plays a line by the notes of one, what
//! plays chords by a chord. `print_the_trims` measures them again, and
//! `the_trims_are_current` fails when an instrument has moved away from its
//! number.

/// In the order of [`super::instruments::INSTRUMENTS`], in dB.
pub static TRIMS: &[f32] = &[
    -15.2, // Flute
    -14.9, // Piccolo
    -15.7, // Alto Flute
    -15.6, // Bass Flute
    -14.5, // Wooden Flute
    -13.5, // Soprano Recorder
    -13.1, // Alto Recorder
    -13.2, // Tenor Recorder
    -13.2, // Bass Recorder
    -15.4, // Tin Whistle
    -10.0, // Ocarina
    -17.0, // Pan Pipes
    -12.5, // Slide Whistle
    -15.9, // Shakuhachi
    -16.7, // Bansuri
    -20.7, // Dizi
    -10.9, // Ney
    -1.7,  // Clarinet
    -2.7,  // Little Clarinet
    -0.7,  // Basset Horn
    -0.1,  // Bass Clarinet
    0.9,   // Contrabass Clarinet
    -2.6,  // Clarinet, Klezmer
    -1.3,  // Clarinet, Dance Band
    0.8,   // Chalumeau
    -8.4,  // Oboe
    -8.5,  // English Horn
    -8.1,  // Bassoon
    -5.7,  // Contrabassoon
    -8.8,  // Oboe d'Amore
    -18.3, // Shawm
    -19.3, // Suona
    -4.4,  // Duduk
    -7.5,  // Crumhorn
    -19.3, // Highland Chanter
    -7.0,  // Alto Saxophone
    -6.9,  // Soprano Saxophone
    -6.7,  // Tenor Saxophone
    -6.6,  // Baritone Saxophone
    -8.4,  // Alto, Jazz
    -8.1,  // Tenor, Jazz
    -6.6,  // Tenor, Ballad
    -11.2, // Tenor, Rock
    -7.3,  // Soprano, Smooth
    -8.7,  // Baritone, Funk
    -2.8,  // Trumpet
    -2.0,  // Cornet
    -2.4,  // Flugelhorn
    -4.1,  // Piccolo Trumpet
    -7.5,  // Trumpet, Lead
    -5.8,  // Trumpet, Straight Mute
    -3.5,  // Trumpet, Cup Mute
    -2.5,  // Trumpet, Harmon Mute
    3.7,   // Trumpet, Wah
    -2.3,  // Flugelhorn, Ballad
    -1.7,  // French Horn
    -2.9,  // Horn, Cuivré
    8.2,   // Horn, Stopped
    -0.9,  // Tenor Horn
    0.3,   // Trombone
    1.8,   // Bass Trombone
    1.5,   // Trombone, Plunger
    1.2,   // Trombone, Cup Mute
    -0.1,  // Trombone, Bucket
    -0.1,  // Euphonium
    1.4,   // Tuba
    0.8,   // Sousaphone
    -0.8,  // Natural Trumpet
    -1.7,  // Cornett
    -0.5,  // Sackbut
    -1.6,  // Serpent
    -3.0,  // Alphorn
    -6.3,  // Shofar
    -5.4,  // Conch
    -2.2,  // Didgeridoo
    -4.5,  // Reed on a Trombone
    -3.5,  // Lips on a Clarinet
    -26.3, // Glass Flute
    2.4,   // Fog Horn
    -7.1,  // Everlasting Breath
    -3.6,  // Reed Organ Without a Case
    -28.3, // Wind in the Wires
    -18.9, // Swarm
    -18.1, // Flutes, Three
    -11.0, // Oboes, Two
    -3.5,  // Clarinets, Three
    -11.5, // Bassoons, Two
    -7.7,  // Trumpets, Three
    -9.5,  // Trumpets, Big Band
    -3.7,  // French Horns, Four
    -2.2,  // French Horns, Eight
    -2.0,  // Trombones, Three
    -4.1,  // Trombones, Big Band
    -1.4,  // Low Brass
    -1.4,  // Clarinets, Sixteen
    -10.2, // Saxophones, Unison
    -4.5,  // Woodwind Quintet
    -1.1,  // Brass Quintet
    -6.9,  // Saxophone Quartet
    -7.8,  // Big-Band Saxophones
    -5.1,  // Horn Section
    -15.7, // Flutes of Every Size
    -14.1, // Recorder Consort
    -0.1,  // Clarinet Choir
    -3.5,  // Orchestral Woodwinds
    -0.1,  // Orchestral Brass
    1.4,   // Brass Band
    1.2,   // Cornetts and Sackbuts
    -0.6,  // Wind Band
];
