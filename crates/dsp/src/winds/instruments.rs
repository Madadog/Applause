//! **The instruments**: where the parameters stand for each of them.
//!
//! An instrument is the ones that differ from where they rest, and from
//! another instrument's where it is a kind of that one. The numbers are from
//! what has been measured on real ones where that was to be had, and otherwise
//! from how long and how wide they are.
//!
//! * How long, and what is played on them: the lowest note is the tube with
//!   everything shut, and how far holes, valves or a slide bring it up is where
//!   the next partial begins.
//! * Where each is loud: Meyer, *Acoustics and the Performance of Music* (5th
//!   ed., 2009), chapter 3.
//! * What was cut off the cone of a saxophone, an oboe and a bassoon: from the
//!   length of the missing tip, mouthpiece and all (Benade and Lutgen 1988;
//!   Kergomard and others 2016).
//! * Where the holes let go: Benade (1976), chapter 21: about 1500 Hz for a
//!   clarinet, 1500 for an oboe, 400 to 600 for a bassoon.
//! * Vibrato: Prame (1994) for how fast; for what it consists of, Fletcher
//!   (1975) for the flute, whose pitch hardly moves.
//!
//! The level of each was measured and not chosen: see [`super::trims`].

use super::params::param as p;
use super::trims::TRIMS;

/// One of them.
pub struct Instrument {
    pub family: &'static str,
    pub name: &'static str,
    /// The instrument it is a kind of.
    like: Option<&'static str>,
    sets: &'static [(u32, f32)],
}

/// The families, in the order they are listed.
pub const FAMILIES: &[&str] = &[
    "Flutes",
    "Clarinets",
    "Double Reeds",
    "Saxophones",
    "Trumpets",
    "Horns and Low Brass",
    "Old and Far Away",
    "Never Built",
    "Sections",
    "Ensembles",
];

impl Instrument {
    /// Every parameter it sets, and how far it is turned up.
    pub fn params(&self) -> Vec<(u32, f32)> {
        let mut out = self.made();
        let n = INSTRUMENTS.iter().position(|i| i.name == self.name);
        if let Some(trim) = n.and_then(|n| TRIMS.get(n)) {
            out.insert(0, (p::VOLUME, *trim));
        }
        out
    }

    fn made(&self) -> Vec<(u32, f32)> {
        let mut out = match self.like.and_then(Instrument::named) {
            Some(other) => other.made(),
            None => Vec::new(),
        };
        for &(id, v) in self.sets {
            match out.iter_mut().find(|(i, _)| *i == id) {
                Some(had) => had.1 = v,
                None => out.push((id, v)),
            }
        }
        out
    }

    pub fn named(name: &str) -> Option<&'static Instrument> {
        INSTRUMENTS.iter().find(|i| i.name == name)
    }
}

/// Blown with.
const DOUBLE: f32 = 1.0;
const LIPS: f32 = 2.0;
const EDGE: f32 = 3.0;
/// The tube.
const CONE: f32 = 1.0;
const OPEN: f32 = 2.0;
const BRASS: f32 = 3.0;
const VESSEL: f32 = 4.0;
/// What makes it longer and shorter.
const HOLES: f32 = 0.0;
const VALVES: f32 = 2.0;
const SLIDE: f32 = 3.0;
const NOTHING: f32 = 4.0;
/// Notes that overlap are each somebody's.
const TOGETHER: f32 = 2.0;
/// What the wheel or the pressure moves.
const GROWLS: f32 = 3.0;
const THE_HAND: f32 = 5.0;
/// Mutes.
const STRAIGHT: f32 = 1.0;
const CUP: f32 = 2.0;
const HARMON: f32 = 3.0;
const STEM: f32 = 4.0;
const BUCKET: f32 = 5.0;
const PLUNGER: f32 = 6.0;
const STOPPED: f32 = 8.0;
/// Where players sit, besides side by side.
const DESKS: f32 = 2.0;
/// What an ensemble of several kinds is.
const QUINTET: f32 = 1.0;
const BRASS_QUINTET: f32 = 2.0;
const SAX_QUARTET: f32 = 3.0;
const BIG_BAND: f32 = 4.0;
const HORN_SECTION: f32 = 5.0;
const FLUTES: f32 = 6.0;
const RECORDERS: f32 = 7.0;
const CLARINETS: f32 = 8.0;
const WOODWINDS: f32 = 9.0;
const ALL_BRASS: f32 = 10.0;
const BRASS_BAND: f32 = 11.0;
const OLD_BRASS: f32 = 12.0;
const WIND_BAND: f32 = 13.0;

/// The hills, each by where it is and by how high.
const A: u32 = p::HILL;
const A_DB: u32 = p::HILL + 1;
const B: u32 = p::HILL + 2;
const B_DB: u32 = p::HILL + 3;
const C: u32 = p::HILL + 4;
const C_DB: u32 = p::HILL + 5;

macro_rules! instruments {
    ($( $family:literal { $( $name:literal $(like $like:literal)?: $($id:expr => $v:expr),* ; )* } )*) => {
        &[$($(Instrument {
            family: $family,
            name: $name,
            like: instruments!(@ $($like)?),
            sets: &[$(($id, $v as f32)),*],
        },)*)*]
    };
    (@) => { None };
    (@ $like:literal) => { Some($like) };
}

pub static INSTRUMENTS: &[Instrument] = instruments! {
    "Flutes" {
        "Flute":
            p::BALANCE => -1,
            p::BLOWN => EDGE, p::BORE => OPEN, p::TUBE => 60, p::SPAN => 13,
            p::LOWEST => 60, p::HIGHEST => 98, p::CUTOFF => 2000, p::KEEPS => 90,
            p::OPENING => 46, p::EDGE => 42, p::AIR => 22, p::HISS => 20, p::ATTACK => 32,
            p::TONGUE => 25, p::CHIFF => 6, p::BELOW => 18, p::SHARP => 5, p::RELEASE => 60,
            p::VIBRATO => 7, p::VIBRATO_LOUD => 4, p::VIBRATO_RATE => 5.2, p::VIBRATO_WAIT => 0.25,
            p::CLICKS => 12,
            A => 800, A_DB => 3, B => 1700, B_DB => 2, C => 4500, C_DB => -2;
        "Piccolo" like "Flute":
            p::BALANCE => 0,
            p::TUBE => 74, p::SPAN => 11, p::LOWEST => 74, p::HIGHEST => 108, p::CUTOFF => 3500,
            p::KEEPS => 88, p::ATTACK => 20, p::AIR => 16, p::HISS => 14,
            p::VIBRATO_RATE => 5.8, A => 1600, B => 3400;
        "Alto Flute" like "Flute":
            p::TUBE => 55, p::LOWEST => 55, p::HIGHEST => 91, p::CUTOFF => 1400, p::OPENING => 40,
            p::AIR => 30, p::HISS => 30, p::ATTACK => 42, A => 500, A_DB => 4, B => 1200,
            p::TONE => -12, p::VIBRATO_RATE => 4.9;
        "Bass Flute" like "Flute":
            p::TUBE => 48, p::LOWEST => 48, p::HIGHEST => 84, p::CUTOFF => 1000, p::OPENING => 40,
            p::AIR => 38, p::HISS => 38, p::ATTACK => 55, p::RELEASE => 80, A => 350, A_DB => 4,
            B => 900, p::TONE => -20, p::VIBRATO_RATE => 4.6, p::CLICKS => 22;
        "Wooden Flute" like "Flute":
            p::BALANCE => 0,
            p::TUBE => 62, p::SPAN => 11, p::LOWEST => 62, p::HIGHEST => 95, p::MOVES => HOLES,
            p::OPENING => 58, p::EDGE => 55, p::VIBRATO => 3, p::VIBRATO_LOUD => 1.5, p::CHIFF => 14,
            p::CUTOFF => 1700, p::SLUR => 8, p::TONGUE => 15, C_DB => -5;
        "Soprano Recorder":
            p::BALANCE => -1.5,
            p::BLOWN => EDGE, p::BORE => OPEN, p::TUBE => 72, p::SPAN => 13, p::MOVES => HOLES,
            p::LOWEST => 72, p::HIGHEST => 98, p::CUTOFF => 3000, p::KEEPS => 90,
            p::OPENING => 26, p::EDGE => 18, p::AIR => 12, p::HISS => 9, p::ATTACK => 12,
            p::TONGUE => 40, p::CHIFF => 34, p::BELOW => 22, p::SHARP => 16, p::RELEASE => 30,
            p::DYNAMICS => 30, p::TOUCH => 40, p::VIBRATO => 5, p::VIBRATO_LOUD => 1.5,
            p::VIBRATO_WAIT => 0.45, p::SLUR => 6;
        "Alto Recorder" like "Soprano Recorder":
            p::TUBE => 65, p::LOWEST => 65, p::HIGHEST => 91, p::CUTOFF => 2200, p::ATTACK => 15;
        "Tenor Recorder" like "Soprano Recorder":
            p::TUBE => 60, p::LOWEST => 60, p::HIGHEST => 86, p::CUTOFF => 1700, p::ATTACK => 18,
            p::HISS => 13;
        "Bass Recorder" like "Soprano Recorder":
            p::TUBE => 53, p::LOWEST => 53, p::HIGHEST => 79, p::CUTOFF => 1200, p::ATTACK => 24,
            p::HISS => 17, p::AIR => 16;
        "Tin Whistle" like "Soprano Recorder":
            p::BALANCE => -2.5,
            p::TUBE => 74, p::SPAN => 11, p::LOWEST => 74, p::HIGHEST => 98, p::OPENING => 42,
            p::EDGE => 30, p::AIR => 24, p::HISS => 22, p::CHIFF => 48, p::VIBRATO => 9,
            p::VIBRATO_RATE => 6, p::TONE => 20;
        "Ocarina" like "Alto Recorder":
            p::BALANCE => 3,
            p::BORE => VESSEL, p::TUBE => 69, p::SPAN => 24, p::LOWEST => 69, p::HIGHEST => 89,
            p::KEEPS => 80, p::OPENING => 22, p::EDGE => 8, p::CHIFF => 6, p::SHARP => 25,
            p::HISS => 16, p::BELOW => 45;
        "Pan Pipes" like "Flute":
            p::BALANCE => -3.5,
            p::BORE => 0, p::TUBE => 48, p::SPAN => 48, p::LOWEST => 55, p::HIGHEST => 91,
            p::MOVES => NOTHING, p::OPENING => 38, p::EDGE => 20, p::AIR => 48, p::HISS => 45,
            p::CHIFF => 60, p::ATTACK => 14, p::RELEASE => 90, p::VIBRATO => 14, p::VIBRATO_LOUD => 3,
            p::BELOW => 60, p::TONGUE => 45, p::OVERLAP => 1, p::KEEPS => 93;
        "Slide Whistle" like "Tin Whistle":
            p::BORE => 0, p::MOVES => SLIDE, p::TUBE => 62, p::SPAN => 30, p::LOWEST => 65,
            p::HIGHEST => 91, p::SLUR => 60, p::SLIDE => 0.22, p::WAY => 16, p::VIBRATO => 30,
            p::VIBRATO_RATE => 6.4, p::BEND_RANGE => 12;
        "Shakuhachi" like "Flute":
            p::BALANCE => 0.5,
            p::TUBE => 62, p::SPAN => 12, p::LOWEST => 62, p::HIGHEST => 92, p::MOVES => HOLES,
            p::OPENING => 60, p::EDGE => 60, p::AIR => 62, p::HISS => 48, p::CHIFF => 42,
            p::ATTACK => 40, p::BELOW => 90, p::VIBRATO => 38, p::VIBRATO_LOUD => 5,
            p::VIBRATO_RATE => 4.3, p::VIBRATO_WAIT => 0.6, p::VIBRATO_GROW => 1.2, p::SLUR => 28,
            p::RELEASE => 140, p::CUTOFF => 1500, A => 600, A_DB => 4;
        "Bansuri" like "Shakuhachi":
            p::BALANCE => -0.5,
            p::TUBE => 57, p::LOWEST => 57, p::HIGHEST => 88, p::OPENING => 44, p::EDGE => 38,
            p::AIR => 38, p::HISS => 34, p::CHIFF => 10, p::BELOW => 40, p::VIBRATO => 24,
            p::SLUR => 45, p::CUTOFF => 1100, p::TONE => -14;
        "Dizi" like "Flute":
            p::BALANCE => -2,
            p::TUBE => 69, p::SPAN => 12, p::LOWEST => 69, p::HIGHEST => 100, p::MOVES => HOLES,
            p::OPENING => 62, p::BUZZ => 42, p::AIR => 18, p::VIBRATO => 12, p::VIBRATO_RATE => 5.8,
            p::SLUR => 9, p::TONE => 20, B => 2800, B_DB => 4;
        "Ney" like "Shakuhachi":
            p::TUBE => 57, p::LOWEST => 57, p::HIGHEST => 86, p::OPENING => 38, p::AIR => 78,
            p::HISS => 62, p::VIBRATO => 22, p::CHIFF => 26, p::TONE => -10, p::EDGE => 72;
    }
    "Clarinets" {
        "Clarinet":
            p::BALANCE => -2,
            p::BLOWN => 0, p::BORE => 0, p::TUBE => 50, p::SPAN => 18, p::LOWEST => 50,
            p::HIGHEST => 94, p::CUTOFF => 1500, p::KEEPS => 95, p::OPENING => 45, p::STIFF => 2700,
            p::AIR => 8, p::HISS => 7, p::ATTACK => 16, p::TONGUE => 22, p::SHARP => -8,
            p::BELOW => 6, p::RELEASE => 40, p::VIBRATO => 0, p::VIBRATO_LOUD => 0, p::CLICKS => 12,
            A => 1500, A_DB => 2, B => 3500, B_DB => 3, C => 6500, C_DB => -4;
        "Little Clarinet" like "Clarinet":
            p::TUBE => 55, p::LOWEST => 55, p::HIGHEST => 98, p::CUTOFF => 1900, p::STIFF => 3400,
            p::TONE => 16, B => 4200;
        "Basset Horn" like "Clarinet":
            p::TUBE => 41, p::SPAN => 20, p::LOWEST => 41, p::HIGHEST => 86, p::CUTOFF => 1150,
            p::STIFF => 2200, p::TONE => -14, A => 900, p::ATTACK => 20;
        "Bass Clarinet" like "Clarinet":
            p::TUBE => 34, p::LOWEST => 34, p::HIGHEST => 82, p::CUTOFF => 950, p::STIFF => 1900,
            p::ATTACK => 22, p::TONE => -10, p::CLICKS => 20, p::HISS => 10, A => 600, A_DB => 2,
            B => 2400;
        "Contrabass Clarinet" like "Clarinet":
            p::TUBE => 22, p::LOWEST => 22, p::HIGHEST => 70, p::CUTOFF => 600, p::STIFF => 1300,
            p::ATTACK => 32, p::TONE => -14, p::CLICKS => 28, p::HISS => 14, A => 350, A_DB => 2,
            B => 1500, p::OPENING => 55;
        "Clarinet, Klezmer" like "Little Clarinet":
            p::TUBE => 50, p::LOWEST => 50, p::HIGHEST => 95, p::VIBRATO => 26, p::VIBRATO_RATE => 6,
            p::VIBRATO_WAIT => 0.12, p::OPENING => 62, p::GROWL => 14, p::BELOW => 70, p::SLUR => 26,
            p::TONE => 24, p::BEND_RANGE => 4;
        "Clarinet, Dance Band" like "Clarinet":
            p::VIBRATO => 18, p::VIBRATO_LOUD => 1.5, p::VIBRATO_RATE => 5.6, p::VIBRATO_WAIT => 0.2,
            p::SUBTONE => 22, p::BELOW => 30, p::HISS => 14, p::BEND_RANGE => 4;
        "Chalumeau" like "Clarinet":
            p::BALANCE => -3,
            p::TUBE => 53, p::SPAN => 24, p::LOWEST => 53, p::HIGHEST => 74, p::MOVES => HOLES,
            p::CUTOFF => 1900, p::STIFF => 2000, p::OPENING => 60, p::CLICKS => 5, B_DB => 0,
            p::TONE => -6, p::DYNAMICS => 40;
    }
    "Double Reeds" {
        "Oboe":
            p::BALANCE => -3.5,
            p::BLOWN => DOUBLE, p::BORE => CONE, p::CONE => 1050, p::TUBE => 58, p::SPAN => 14,
            p::LOWEST => 58, p::HIGHEST => 93, p::CUTOFF => 1500, p::KEEPS => 95, p::OPENING => 34,
            p::STIFF => 4200, p::AIR => 6, p::HISS => 4, p::ATTACK => 13, p::TONGUE => 30,
            p::SHARP => 3, p::BELOW => 8, p::RELEASE => 35, p::VIBRATO => 9, p::VIBRATO_LOUD => 2.5,
            p::VIBRATO_RATE => 5.4, p::VIBRATO_WAIT => 0.3, p::DYNAMICS => 45, p::CLICKS => 10,
            A => 1100, A_DB => 6, B => 2800, B_DB => 5, C => 550, C_DB => -3;
        "English Horn" like "Oboe":
            p::CONE => 780, p::TUBE => 52, p::LOWEST => 52, p::HIGHEST => 86, p::CUTOFF => 1200,
            p::STIFF => 3400, A => 930, A_DB => 7, B => 2300, B_DB => 3, C => 5000, C_DB => -6,
            p::VIBRATO_RATE => 5, p::ATTACK => 16;
        "Bassoon" like "Oboe":
            p::CONE => 430, p::TUBE => 34, p::SPAN => 19, p::LOWEST => 34, p::HIGHEST => 77,
            p::CUTOFF => 600, p::STIFF => 2300, p::OPENING => 42, p::ATTACK => 18, p::CLICKS => 18,
            p::VIBRATO => 8, p::VIBRATO_LOUD => 2, p::VIBRATO_RATE => 5, p::DYNAMICS => 50,
            A => 490, A_DB => 8, B => 1180, B_DB => 5, C => 2900, C_DB => -4, p::NARROW => 1.8;
        "Contrabassoon" like "Bassoon":
            p::CONE => 240, p::TUBE => 22, p::LOWEST => 22, p::HIGHEST => 60, p::CUTOFF => 380,
            p::STIFF => 1500, p::OPENING => 52, p::ATTACK => 26, p::VIBRATO => 0,
            p::VIBRATO_LOUD => 0, A => 250, A_DB => 6, B => 600, B_DB => 3, C => 2000, C_DB => -5,
            p::CLICKS => 24;
        "Oboe d'Amore" like "Oboe":
            p::CONE => 900, p::TUBE => 56, p::LOWEST => 56, p::HIGHEST => 88, p::CUTOFF => 1350,
            p::STIFF => 3800, A => 1000, A_DB => 6, B => 2500, B_DB => 3, C => 5000, C_DB => -5;
        "Shawm" like "Oboe":
            p::MOVES => HOLES, p::CONE => 1000, p::TUBE => 62, p::LOWEST => 62, p::HIGHEST => 88,
            p::OPENING => 85, p::BLOWS => 18, p::DYNAMICS => 20, p::TOUCH => 30, p::VIBRATO => 4,
            p::VIBRATO_LOUD => 0.5, p::CUTOFF => 1800, A => 1250, A_DB => 9, B => 2600, B_DB => 8,
            C => 4000, C_DB => 4, p::CLICKS => 4;
        "Suona" like "Shawm":
            p::TUBE => 69, p::LOWEST => 69, p::HIGHEST => 93, p::CONE => 1300, p::VIBRATO => 26,
            p::VIBRATO_RATE => 6.2, p::VIBRATO_WAIT => 0.1, p::BELOW => 60, p::SLUR => 30,
            A => 1600, B => 3300, p::BEND_RANGE => 4;
        "Duduk" like "Clarinet":
            p::BALANCE => -5.5,
            p::BLOWN => DOUBLE, p::MOVES => HOLES, p::TUBE => 54, p::SPAN => 24, p::LOWEST => 54,
            p::HIGHEST => 74, p::CUTOFF => 1200, p::STIFF => 1500, p::OPENING => 70, p::HOLD => 100,
            p::AIR => 24, p::HISS => 24, p::ATTACK => 45, p::TONGUE => 8, p::BELOW => 80,
            p::RELEASE => 90, p::VIBRATO => 30, p::VIBRATO_LOUD => 3, p::VIBRATO_RATE => 5,
            p::VIBRATO_WAIT => 0.45, p::VIBRATO_GROW => 0.9, p::SLUR => 40, p::DYNAMICS => 45,
            A => 500, A_DB => 6, B => 1300, B_DB => 3, C => 3000, C_DB => -8, p::TONE => -24,
            p::CLICKS => 3;
        "Crumhorn" like "Clarinet":
            p::BALANCE => -3.5,
            p::BLOWN => DOUBLE, p::MOVES => HOLES, p::TUBE => 53, p::SPAN => 24, p::LOWEST => 53,
            p::HIGHEST => 72, p::CUTOFF => 2600, p::STIFF => 4500, p::OPENING => 80, p::BLOWS => 20,
            p::DYNAMICS => 5, p::TOUCH => 5, p::ATTACK => 6, p::RELEASE => 15, p::TONGUE => 45,
            A => 900, A_DB => 3, B => 2600, B_DB => 7, C => 4500, C_DB => 4, p::CLICKS => 3;
        "Highland Chanter" like "Shawm":
            p::TUBE => 67, p::SPAN => 15, p::LOWEST => 67, p::HIGHEST => 81, p::DYNAMICS => 0,
            p::TOUCH => 0, p::VIBRATO => 0, p::VIBRATO_LOUD => 0, p::HUMAN => 5, p::TONGUE => 0,
            p::ATTACK => 5, p::BELOW => 0, p::SLUR => 4, p::CONE => 900, p::BLOWS => 24;
    }
    "Saxophones" {
        "Alto Saxophone":
            p::BALANCE => -1.5,
            p::BLOWN => 0, p::BORE => CONE, p::CONE => 660, p::TUBE => 49, p::SPAN => 15,
            p::LOWEST => 49, p::HIGHEST => 87, p::CUTOFF => 1100, p::KEEPS => 95, p::OPENING => 55,
            p::STIFF => 2600, p::AIR => 12, p::HISS => 10, p::ATTACK => 14, p::TONGUE => 30,
            p::BELOW => 14, p::SHARP => -3, p::RELEASE => 45, p::VIBRATO => 13, p::VIBRATO_LOUD => 1.2,
            p::VIBRATO_RATE => 5.4, p::VIBRATO_WAIT => 0.28, p::CLICKS => 16,
            A => 700, A_DB => 3, B => 1500, B_DB => 3, C => 3200, C_DB => 2;
        "Soprano Saxophone" like "Alto Saxophone":
            p::CONE => 920, p::TUBE => 56, p::LOWEST => 56, p::HIGHEST => 91, p::CUTOFF => 1500,
            p::STIFF => 3200, A => 1000, B => 2200, C => 3800, p::OPENING => 48;
        "Tenor Saxophone" like "Alto Saxophone":
            p::CONE => 500, p::TUBE => 44, p::LOWEST => 44, p::HIGHEST => 82, p::CUTOFF => 850,
            p::STIFF => 2200, p::ATTACK => 16, A => 540, B => 1250, C => 2800, p::CLICKS => 20;
        "Baritone Saxophone" like "Alto Saxophone":
            p::CONE => 330, p::TUBE => 36, p::SPAN => 16, p::LOWEST => 36, p::HIGHEST => 74,
            p::CUTOFF => 600, p::STIFF => 1700, p::ATTACK => 20, p::OPENING => 62, A => 370,
            B => 900, C => 2300, p::CLICKS => 26, p::VIBRATO => 9;
        "Alto, Jazz" like "Alto Saxophone":
            p::OPENING => 74, p::BLOWS => 5, p::AIR => 20, p::HISS => 16, p::VIBRATO => 24,
            p::VIBRATO_WAIT => 0.38, p::VIBRATO_RATE => 5, p::BELOW => 60, p::TONE => 18, C_DB => 5,
            p::BEND_RANGE => 3, p::PRESSURE => GROWLS;
        "Tenor, Jazz" like "Tenor Saxophone":
            p::OPENING => 78, p::BLOWS => 4, p::AIR => 24, p::HISS => 22, p::VIBRATO => 26,
            p::VIBRATO_WAIT => 0.45, p::VIBRATO_RATE => 4.7, p::BELOW => 65, p::TONE => 12,
            C_DB => 5, p::BEND_RANGE => 3, p::PRESSURE => GROWLS;
        "Tenor, Ballad" like "Tenor, Jazz":
            p::BALANCE => -0.5,
            p::SUBTONE => 55, p::HISS => 34, p::AIR => 32, p::VIBRATO => 34, p::VIBRATO_RATE => 4.4,
            p::VIBRATO_WAIT => 0.55, p::ATTACK => 34, p::TONGUE => 12, p::RELEASE => 110,
            p::BLOWS => -8, p::SLUR => 22, p::TONE => -6;
        "Tenor, Rock" like "Tenor, Jazz":
            p::GROWL => 55, p::BLOWS => 24, p::OPENING => 92, p::TONE => 34, p::DYNAMICS => 35,
            p::VIBRATO => 34, p::VIBRATO_WAIT => 0.2, p::BELOW => 110, B_DB => 6, C_DB => 7,
            p::HISS => 14;
        "Soprano, Smooth" like "Soprano Saxophone":
            p::VIBRATO => 26, p::VIBRATO_WAIT => 0.4, p::VIBRATO_RATE => 5, p::AIR => 18,
            p::HISS => 20, p::BELOW => 50, p::SLUR => 24, p::TONE => -8, p::ROOM => 3,
            p::ROOM_AMOUNT => 45, p::BEND_RANGE => 3;
        "Baritone, Funk" like "Baritone Saxophone":
            p::OPENING => 88, p::BLOWS => 14, p::TONGUE => 60, p::GROWL => 16, p::TONE => 22,
            p::SHORT => 95, p::VIBRATO => 0, B_DB => 6, p::RELEASE => 28;
    }
    "Trumpets" {
        "Trumpet":
            p::BALANCE => -3.5,
            p::BLOWN => LIPS, p::BORE => BRASS, p::TUBE => 40, p::SPAN => 6, p::MOVES => VALVES,
            p::LOWEST => 52, p::HIGHEST => 87, p::CUTOFF => 1300, p::KEEPS => 90, p::OPENING => 40,
            p::BRASSY => 85, p::AIR => 6, p::HISS => 4, p::ATTACK => 14, p::TONGUE => 40,
            p::BELOW => 24, p::SHARP => 2, p::RELEASE => 45, p::VIBRATO => 9, p::VIBRATO_LOUD => 1,
            p::VIBRATO_RATE => 5.4, p::VIBRATO_WAIT => 0.35, p::SLUR => 16, p::CLICKS => 8,
            A => 1250, A_DB => 5, B => 2500, B_DB => 3, C => 6000, C_DB => -3;
        "Cornet" like "Trumpet":
            p::HIGHEST => 85, p::BRASSY => 48, p::CUTOFF => 1150, A => 1050, A_DB => 4, B_DB => 0,
            p::TONE => -14, p::VIBRATO => 13;
        "Flugelhorn" like "Trumpet":
            p::HIGHEST => 82, p::BRASSY => 16, p::CUTOFF => 950, p::OPENING => 28, A => 650,
            A_DB => 4, B => 1800, B_DB => -4, C_DB => -8, p::TONE => -30, p::AIR => 12, p::HISS => 9,
            p::ATTACK => 20, p::TONGUE => 26, p::VIBRATO => 11;
        "Piccolo Trumpet" like "Trumpet":
            p::TUBE => 52, p::LOWEST => 62, p::HIGHEST => 93, p::BRASSY => 55, p::CUTOFF => 1900,
            A => 1700, B => 3300, p::ATTACK => 10, p::VIBRATO => 7;
        "Trumpet, Lead" like "Trumpet":
            p::BALANCE => -2.5,
            p::HIGHEST => 93, p::BRASSY => 130, p::BLOWS => 14, p::TONE => 16, p::VIBRATO => 22,
            p::VIBRATO_WAIT => 0.3, p::VIBRATO_RATE => 5.8, B_DB => 5;
        "Trumpet, Straight Mute" like "Trumpet":
            p::MUTE => STRAIGHT;
        "Trumpet, Cup Mute" like "Trumpet":
            p::BALANCE => -4.5,
            p::MUTE => CUP, p::HISS => 6;
        "Trumpet, Harmon Mute" like "Trumpet":
            p::BALANCE => -2.5,
            p::MUTE => HARMON, p::HISS => 9, p::VIBRATO => 5, p::BELOW => 40, p::SLUR => 22;
        "Trumpet, Wah" like "Trumpet":
            p::MUTE => STEM, p::HAND => 25, p::WHEEL => THE_HAND, p::BELOW => 60, p::GROWL => 10;
        "Flugelhorn, Ballad" like "Flugelhorn":
            p::HISS => 20, p::AIR => 20, p::ATTACK => 36, p::TONGUE => 10, p::RELEASE => 110,
            p::VIBRATO => 18, p::VIBRATO_RATE => 4.6, p::VIBRATO_WAIT => 0.6, p::SLUR => 24;
    }
    "Horns and Low Brass" {
        "French Horn" like "Trumpet":
            p::TUBE => 23, p::SPAN => 11, p::LOWEST => 35, p::HIGHEST => 77, p::CUTOFF => 700,
            p::KEEPS => 88, p::OPENING => 32, p::BRASSY => 42, p::ATTACK => 24, p::TONGUE => 24,
            p::RELEASE => 70, p::VIBRATO => 0, p::VIBRATO_LOUD => 0, p::SLUR => 22,
            A => 360, A_DB => 6, B => 760, B_DB => 3, C => 2600, C_DB => -9, p::TONE => -26,
            p::NARROW => 1.1, p::CLICKS => 5;
        "Horn, Cuivré" like "French Horn":
            p::BRASSY => 170, p::BLOWS => 20, C_DB => -2, p::TONE => 0, p::ATTACK => 16;
        "Horn, Stopped" like "French Horn":
            p::BALANCE => -5.5,
            p::MUTE => STOPPED, p::BRASSY => 90, p::OPENING => 26;
        "Tenor Horn" like "Flugelhorn":
            p::TUBE => 33, p::LOWEST => 45, p::HIGHEST => 77, p::CUTOFF => 780, A => 520,
            B => 1400, p::BRASSY => 18;
        "Trombone" like "Trumpet":
            p::TUBE => 28, p::SPAN => 6, p::MOVES => SLIDE, p::LOWEST => 34, p::HIGHEST => 77,
            p::CUTOFF => 780, p::BRASSY => 100, p::ATTACK => 18, p::SLUR => 26,
            p::VIBRATO => 10, p::VIBRATO_RATE => 5, p::VIBRATO_WAIT => 0.4, A => 560, A_DB => 5,
            B => 1500, B_DB => 3, C => 5000, C_DB => -4, p::CLICKS => 0, p::BEND_RANGE => 6;
        "Bass Trombone" like "Trombone":
            p::BALANCE => -4.5,
            p::TUBE => 22, p::SPAN => 12, p::LOWEST => 26, p::HIGHEST => 70, p::CUTOFF => 640,
            p::OPENING => 50, p::ATTACK => 22, A => 430, B => 1200, p::VIBRATO => 5;
        "Trombone, Plunger" like "Trombone":
            p::BALANCE => -4.5,
            p::MUTE => PLUNGER, p::HAND => 30, p::WHEEL => THE_HAND, p::GROWL => 24, p::BELOW => 80,
            p::VIBRATO => 26;
        "Trombone, Cup Mute" like "Trombone":
            p::BALANCE => -4.5,
            p::MUTE => CUP, p::HISS => 7;
        "Trombone, Bucket" like "Trombone":
            p::MUTE => BUCKET, p::HISS => 8, p::ATTACK => 24;
        "Euphonium" like "Flugelhorn":
            p::TUBE => 28, p::LOWEST => 34, p::HIGHEST => 75, p::CUTOFF => 560, p::BRASSY => 22,
            p::ATTACK => 26, A => 420, A_DB => 3, B => 1100, B_DB => 0, p::VIBRATO => 13,
            p::VIBRATO_RATE => 5.2;
        "Tuba" like "Euphonium":
            p::TUBE => 16, p::SPAN => 6, p::LOWEST => 22, p::HIGHEST => 65, p::CUTOFF => 380,
            p::ATTACK => 32, p::RELEASE => 70, p::VIBRATO => 0, p::VIBRATO_LOUD => 0, A => 230,
            A_DB => 4, B => 480, B_DB => 2, C => 2500, C_DB => -8, p::TONE => -34, p::SLUR => 28,
            p::HISS => 8;
        "Sousaphone" like "Tuba":
            p::BRASSY => 90, p::TONE => -8, p::TONGUE => 55, p::ATTACK => 22, C_DB => -2,
            p::BLOWS => 10, p::BELOW => 40;
    }
    "Old and Far Away" {
        "Natural Trumpet" like "Trumpet":
            p::TUBE => 38, p::SPAN => 0, p::MOVES => NOTHING, p::LOWEST => 50, p::HIGHEST => 86,
            p::CUTOFF => 1500, p::BRASSY => 60, p::OPENING => 30, p::VIBRATO => 0, p::TONE => -6;
        "Cornett" like "Trumpet":
            p::BALANCE => -5,
            p::BORE => CONE, p::MOVES => HOLES, p::TUBE => 55, p::SPAN => 14, p::LOWEST => 55,
            p::HIGHEST => 86, p::BRASSY => 0, p::CUTOFF => 1700, p::OPENING => 34, p::SLUR => 10,
            p::AIR => 14, p::HISS => 12, A => 1100, A_DB => 6, B => 2200, B_DB => -2, C_DB => -10,
            p::TONE => -14, p::VIBRATO => 6, p::ATTACK => 16;
        "Sackbut" like "Trombone":
            p::BRASSY => 48, p::CUTOFF => 950, p::OPENING => 30, p::LOWEST => 40, p::VIBRATO => 4,
            p::DYNAMICS => 42, A_DB => 3, p::TONE => -10;
        "Serpent" like "Cornett":
            p::TUBE => 36, p::LOWEST => 36, p::HIGHEST => 70, p::CUTOFF => 620, A => 420,
            B => 1100, p::OPENING => 60, p::AIR => 26, p::HISS => 18, p::ATTACK => 34, p::BELOW => 60;
        "Alphorn" like "French Horn":
            p::TUBE => 29, p::SPAN => 0, p::MOVES => NOTHING, p::LOWEST => 41, p::HIGHEST => 77,
            p::BRASSY => 12, p::BORE => CONE, A => 420, A_DB => 5, p::TONE => -30, p::ROOM => 4,
            p::ROOM_AMOUNT => 45, p::BELOW => 45;
        "Shofar" like "Cornett":
            p::TUBE => 57, p::SPAN => 0, p::MOVES => NOTHING, p::LOWEST => 57, p::HIGHEST => 81,
            p::OPENING => 80, p::AIR => 40, p::HISS => 24, p::BELOW => 160, p::ATTACK => 30,
            p::HUMAN => 70, A => 900, A_DB => 8, B => 1900, B_DB => 6, p::TONE => 0;
        "Conch" like "Serpent":
            p::BALANCE => -6,
            p::TUBE => 45, p::SPAN => 24, p::LOWEST => 50, p::HIGHEST => 70, p::MOVES => NOTHING,
            p::OPENING => 44, A => 480, A_DB => 6, C_DB => -14, p::BELOW => 120, p::ATTACK => 60,
            p::RELEASE => 160, p::KEEPS => 94;
        "Didgeridoo" like "Serpent":
            p::BORE => 0, p::TUBE => 24, p::SPAN => 24, p::LOWEST => 26, p::HIGHEST => 48,
            p::MOVES => NOTHING, p::OPENING => 85, p::KEEPS => 93, p::CUTOFF => 520, p::AIR => 30,
            p::HISS => 16, A => 620, A_DB => 12, B => 1650, B_DB => 11, C => 3000, C_DB => 0,
            p::NARROW => 3.2, p::GROWL => 18, p::VIBRATO => 0, p::VIBRATO_LOUD => 4,
            p::VIBRATO_RATE => 2.6, p::VIBRATO_WAIT => 0, p::TONE => 0, p::ATTACK => 40,
            p::RELEASE => 120;
    }
    "Never Built" {
        "Reed on a Trombone" like "Trombone":
            p::BLOWN => 0, p::STIFF => 1800, p::CONE => 420, p::OPENING => 80, p::HOLD => 80,
            p::BEND_RANGE => 12, p::SLIDE => 0.2;
        "Lips on a Clarinet" like "Clarinet":
            p::BALANCE => -4,
            p::BLOWN => LIPS, p::OPENING => 60, p::TONE => -10, p::VIBRATO => 12;
        "Glass Flute" like "Flute":
            p::BALANCE => -5,
            p::OPENING => 16, p::EDGE => 4, p::KEEPS => 98, p::AIR => 9, p::HISS => 4,
            p::ATTACK => 180, p::RELEASE => 700, p::OVERLAP => TOGETHER, p::VIBRATO => 5,
            p::VIBRATO_LOUD => 2, p::VIBRATO_RATE => 3.8, p::TONGUE => 0, p::CLICKS => 0,
            p::ROOM => 4, p::ROOM_AMOUNT => 60, p::LOWEST => 48, p::TUBE => 48, p::SPAN => 48;
        "Fog Horn" like "Tuba":
            p::BALANCE => -6,
            p::TUBE => 4, p::SPAN => 24, p::LOWEST => 12, p::HIGHEST => 48, p::OPENING => 100,
            p::BRASSY => 160, p::KEEPS => 96, p::ATTACK => 220, p::RELEASE => 420, p::BELOW => 200,
            p::ROOM => 4, p::ROOM_AMOUNT => 65, p::ROOM_RING => 180, p::TONE => 0, C_DB => 0;
        "Everlasting Breath" like "Bass Clarinet":
            p::OVERLAP => TOGETHER, p::ATTACK => 420, p::RELEASE => 900, p::SUBTONE => 35, p::BLOWS => 12,
            p::VIBRATO => 9, p::VIBRATO_LOUD => 3, p::VIBRATO_RATE => 0.8, p::VIBRATO_WAIT => 0,
            p::CLICKS => 0, p::TONGUE => 0, p::EACH => 2, p::ROOM => 3, p::HIGHEST => 96;
        "Reed Organ Without a Case" like "Chalumeau":
            p::OVERLAP => TOGETHER, p::HUMAN => 0, p::DYNAMICS => 0, p::TOUCH => 0, p::ATTACK => 26,
            p::RELEASE => 40, p::LOWEST => 24, p::HIGHEST => 96, p::TUBE => 12, p::SPAN => 48,
            p::BELOW => 0, p::TONGUE => 0, p::OPENING => 80, p::TONE => 6, p::EACH => 2;
        "Wind in the Wires" like "Ney":
            p::BALANCE => -4.5,
            p::AIR => 100, p::HISS => 40, p::KEEPS => 98, p::OPENING => 14, p::OVERLAP => TOGETHER,
            p::ATTACK => 500, p::RELEASE => 1200, p::VIBRATO => 8, p::VIBRATO_LOUD => 8,
            p::VIBRATO_RATE => 0.6, p::VIBRATO_WAIT => 0, p::BELOW => 0, p::CHIFF => 0,
            p::TONGUE => 0, p::ROOM => 4, p::ROOM_AMOUNT => 55, p::TUBE => 36, p::SPAN => 48,
            p::LOWEST => 36, p::HIGHEST => 96;
        "Swarm" like "Suona":
            p::PLAYERS => 8, p::APART => 45, p::LOOSE => 100, p::BUZZ => 55, p::GROWL => 40,
            p::VIBRATO => 55, p::VIBRATO_RATE => 7.5, p::HUMAN => 80;
    }
    "Sections" {
        "Flutes, Three" like "Flute":
            p::PLAYERS => 3;
        "Oboes, Two" like "Oboe":
            p::PLAYERS => 2;
        "Clarinets, Three" like "Clarinet":
            p::PLAYERS => 3;
        "Bassoons, Two" like "Bassoon":
            p::PLAYERS => 2;
        "Trumpets, Three" like "Trumpet":
            p::PLAYERS => 3;
        "Trumpets, Big Band" like "Trumpet, Lead":
            p::PLAYERS => 4, p::LOOSE => 38, p::WIDTH => 70;
        "French Horns, Four" like "French Horn":
            p::PLAYERS => 4, p::SEATING => DESKS;
        "French Horns, Eight" like "French Horn":
            p::PLAYERS => 8, p::SEATING => DESKS, p::BRASSY => 70;
        "Trombones, Three" like "Trombone":
            p::PLAYERS => 3;
        "Trombones, Big Band" like "Trombone":
            p::PLAYERS => 4, p::BRASSY => 120, p::BLOWS => 8, p::VIBRATO => 16, p::WIDTH => 70;
        "Low Brass" like "Bass Trombone":
            p::PLAYERS => 6, p::BLOWS => 12, p::WIDTH => 80, p::LOOSE => 40;
        "Clarinets, Sixteen" like "Clarinet":
            p::PLAYERS => 16, p::SEATING => DESKS, p::LOOSE => 55;
        "Saxophones, Unison" like "Tenor, Jazz":
            p::PLAYERS => 4, p::WIDTH => 75, p::LOOSE => 50;
    }
    "Ensembles" {
        "Woodwind Quintet" like "Flute":
            p::PLAYERS => 5, p::KIND => QUINTET;
        "Brass Quintet" like "Trumpet":
            p::PLAYERS => 5, p::KIND => BRASS_QUINTET;
        "Saxophone Quartet" like "Soprano Saxophone":
            p::PLAYERS => 4, p::KIND => SAX_QUARTET, p::WIDTH => 70;
        "Big-Band Saxophones" like "Alto, Jazz":
            p::PLAYERS => 5, p::KIND => BIG_BAND, p::WIDTH => 75, p::LOOSE => 40;
        "Horn Section" like "Trumpet, Lead":
            p::PLAYERS => 4, p::KIND => HORN_SECTION, p::WIDTH => 70, p::LOOSE => 32,
            p::TONGUE => 50;
        "Flutes of Every Size" like "Piccolo":
            p::PLAYERS => 10, p::KIND => FLUTES, p::WIDTH => 80;
        "Recorder Consort" like "Soprano Recorder":
            p::PLAYERS => 4, p::KIND => RECORDERS, p::LOOSE => 40;
        "Clarinet Choir" like "Little Clarinet":
            p::PLAYERS => 12, p::KIND => CLARINETS, p::WIDTH => 80;
        "Orchestral Woodwinds" like "Flute":
            p::PLAYERS => 8, p::KIND => WOODWINDS, p::ROOM => 4, p::ROOM_AMOUNT => 25;
        "Orchestral Brass" like "Trumpet":
            p::PLAYERS => 11, p::KIND => ALL_BRASS, p::WIDTH => 85, p::ROOM => 4,
            p::ROOM_AMOUNT => 25;
        "Brass Band" like "Cornet":
            p::PLAYERS => 16, p::KIND => BRASS_BAND, p::WIDTH => 85;
        "Cornetts and Sackbuts" like "Cornett":
            p::PLAYERS => 5, p::KIND => OLD_BRASS, p::ROOM => 4, p::ROOM_AMOUNT => 40,
            p::LOOSE => 38;
        "Wind Band" like "Flute":
            p::PLAYERS => 16, p::KIND => WIND_BAND, p::WIDTH => 90;
    }
};
