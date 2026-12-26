//! **The settings of the vocoder**, their numbers, and what they come to.

use applause_plugin::ParamInfo;

use super::bank::MOST;
use crate::effects::common::db2lin;
use crate::tune::panel::Panel;

/// The numbers. They are for ever, and in groups with room in each.
pub mod param {
    pub const LAYOUT: u32 = 0;
    pub const WAIT: u32 = 1;

    pub const BANDS: u32 = 10;
    pub const LOW: u32 = 11;
    pub const HIGH: u32 = 12;
    pub const WIDE: u32 = 13;
    pub const KIND: u32 = 14;

    pub const ATTACK: u32 = 20;
    pub const RELEASE: u32 = 21;
    pub const FREEZE: u32 = 22;
    pub const EVEN: u32 = 23;
    pub const GATE: u32 = 24;

    pub const FORMANT: u32 = 30;
    pub const TILT: u32 = 31;
    pub const WHITE: u32 = 32;
    pub const SPREAD: u32 = 33;

    pub const HISS: u32 = 40;
    pub const OWN: u32 = 41;
    pub const SPLIT: u32 = 42;

    pub const WAVE: u32 = 50;
    pub const NOTE: u32 = 51;
    pub const CHORD: u32 = 52;
    pub const UNISON: u32 = 53;
    pub const DETUNE: u32 = 54;
    pub const UNPLAYED: u32 = 55;

    pub const MIX: u32 = 60;
    pub const VOICE: u32 = 61;
    pub const OUTPUT: u32 = 62;

    /// The first of forty: how loud the spectrum is let be from the bottom to
    /// the top, however many bands there are to share them.
    pub const GAIN: u32 = 100;
    pub const GAINS: usize = super::MOST;
}

/// Who speaks, and what is made to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// This track is the synth, and the side-chain the voice.
    #[default]
    Spoken,
    /// This track is the voice, and the side-chain the synth.
    Speaks,
    /// This track is the voice, and the synth is the one in here.
    Alone,
}

pub const LAYOUTS: [&str; 3] = ["Side-chain speaks", "Side-chain plays", "Built-in synth"];
/// How many bands there can be.
pub const COUNTS: [(&str, usize); 8] = [
    ("8", 8),
    ("10", 10),
    ("12", 12),
    ("16", 16),
    ("20", 20),
    ("24", 24),
    ("32", 32),
    ("40", 40),
];
pub const KINDS: [&str; 2] = ["Analogue", "Crisp"];
pub const WAVES: [&str; 4] = ["Saw", "Square", "Saw and noise", "Noise"];

/// What is played when nobody plays, in semitones over the note.
pub const CHORDS: [(&str, &[u8]); 9] = [
    ("One note", &[0]),
    ("Octaves", &[0, 12]),
    ("Fifth", &[0, 7, 12]),
    ("Major", &[0, 7, 12, 16]),
    ("Minor", &[0, 7, 12, 15]),
    ("Suspended", &[0, 7, 12, 17]),
    ("Major seventh", &[0, 7, 16, 23]),
    ("Minor seventh", &[0, 7, 15, 22]),
    ("Minor ninth", &[0, 10, 15, 19, 26]),
];

/// The least a band is turned down to before it is off.
pub const OFF: f32 = -36.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unplayed {
    #[default]
    Chord,
    Last,
    Nothing,
}

pub fn infos() -> Vec<ParamInfo> {
    use param::*;
    let bands: Vec<&str> = COUNTS.iter().map(|b| b.0).collect();
    let chords: Vec<&str> = CHORDS.iter().map(|c| c.0).collect();
    let mut all = Vec::new();
    let mut add = |section: &str, info: ParamInfo| all.push(info.in_section(section));
    let plain = ParamInfo::new;
    let choice = ParamInfo::choice;

    add("Routing", choice(LAYOUT, "layout", &LAYOUTS, 0.0));
    add(
        "Routing",
        plain(WAIT, "wait for side-chain ms", 0.0, 100.0, 0.0),
    );

    add("Bands", choice(BANDS, "bands", &bands, 4.0));
    add("Bands", choice(KIND, "kind", &KINDS, 0.0));
    add("Bands", plain(LOW, "lowest Hz", 50.0, 600.0, 90.0).log());
    add(
        "Bands",
        plain(HIGH, "highest Hz", 2_500.0, 16_000.0, 10_000.0).log(),
    );
    add(
        "Bands",
        plain(WIDE, "band width %", 40.0, 250.0, 100.0).log(),
    );

    add("Voice", plain(ATTACK, "attack ms", 0.5, 100.0, 4.0).log());
    add(
        "Voice",
        plain(RELEASE, "release ms", 5.0, 2_000.0, 35.0).log(),
    );
    add("Voice", choice(FREEZE, "freeze", &["Off", "On"], 0.0));
    add("Voice", plain(EVEN, "even out voice %", 0.0, 100.0, 60.0));
    add("Voice", plain(GATE, "gate dB", -80.0, -20.0, -80.0));

    add("Tone", plain(FORMANT, "formant", -24.0, 24.0, 0.0));
    add("Tone", plain(TILT, "tilt dB per octave", -6.0, 6.0, 0.0));
    add("Tone", plain(WHITE, "even out carrier %", 0.0, 100.0, 50.0));
    add("Tone", plain(SPREAD, "spread %", 0.0, 100.0, 0.0));

    add("Consonants", plain(HISS, "hiss %", 0.0, 100.0, 70.0));
    add("Consonants", plain(OWN, "voice's own %", 0.0, 100.0, 0.0));
    add(
        "Consonants",
        plain(SPLIT, "from Hz", 2_500.0, 10_000.0, 4_500.0).log(),
    );

    add("Built-in synth", choice(WAVE, "wave", &WAVES, 0.0));
    add(
        "Built-in synth",
        ParamInfo::stepped(NOTE, "note", 24.0, 72.0, 45.0),
    );
    add("Built-in synth", choice(CHORD, "chord", &chords, 2.0));
    add(
        "Built-in synth",
        ParamInfo::stepped(UNISON, "unison", 1.0, 5.0, 2.0),
    );
    add(
        "Built-in synth",
        plain(DETUNE, "detune cents", 0.0, 60.0, 12.0),
    );
    let none = ["The chord set here", "The last notes", "Nothing"];
    add(
        "Built-in synth",
        choice(UNPLAYED, "with none played", &none, 0.0),
    );

    add("Output", plain(MIX, "mix", 0.0, 1.0, 1.0));
    add("Output", plain(VOICE, "voice dB", -60.0, 6.0, -60.0));
    add("Output", plain(OUTPUT, "output dB", -24.0, 24.0, 0.0));

    for k in 0..GAINS as u32 {
        let name = format!("band {}", k + 1);
        add("Curve", ParamInfo::new(GAIN + k, name, OFF, 12.0, 0.0));
    }
    all
}

/// Which of `bands` a point of the curve belongs to, and the points that belong
/// to a band: every point is one band's, and every band has one at least.
pub fn band_of(point: usize, bands: usize) -> usize {
    (2 * point + 1) * bands / (2 * param::GAINS)
}

/// The points of the curve that are band `band`'s, of `bands`.
pub fn points_of(band: usize, bands: usize) -> impl Iterator<Item = usize> {
    (0..param::GAINS).filter(move |p| band_of(*p, bands) == band)
}

/// What they come to, in the units they are used in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub layout: Layout,
    pub bands: usize,
    pub crisp: bool,
    pub range: [f32; 2],
    pub wide: f32,
    /// Seconds.
    pub attack: f32,
    pub release: f32,
    pub freeze: bool,
    pub even: f32,
    pub gate: f32,
    /// A factor on every resonance.
    pub formant: f32,
    pub tilt: f32,
    pub white: f32,
    pub spread: f32,
    pub hiss: f32,
    pub own: f32,
    pub split: f32,
    pub wave: usize,
    pub note: u8,
    pub chord: usize,
    pub unison: usize,
    pub detune: f32,
    pub unplayed: Unplayed,
    pub mix: f32,
    pub voice: f32,
    pub output: f32,
    /// By band.
    pub gains: [f32; MOST],
}

impl Settings {
    pub fn read(panel: &Panel) -> Self {
        use param::*;
        let v = |id| panel.get(id);
        let bands = COUNTS[v(BANDS) as usize].1;
        let gains = std::array::from_fn(|band| {
            let (mut sum, mut many) = (0.0, 0.0);
            for p in points_of(band, bands) {
                sum += v(GAIN + p as u32);
                many += 1.0;
            }
            let db = if many > 0.0 { sum / many } else { OFF };
            if db <= OFF + 0.5 {
                0.0
            } else {
                db2lin(db)
            }
        });
        let off = |db: f32, floor: f32| if db <= floor { 0.0 } else { db2lin(db) };
        Self {
            layout: match v(LAYOUT) as u32 {
                0 => Layout::Spoken,
                1 => Layout::Speaks,
                _ => Layout::Alone,
            },
            bands,
            crisp: v(KIND) >= 0.5,
            range: [v(LOW), v(HIGH)],
            wide: v(WIDE) * 0.01,
            attack: v(ATTACK) * 1e-3,
            release: v(RELEASE) * 1e-3,
            freeze: v(FREEZE) >= 0.5,
            even: v(EVEN) * 0.01,
            gate: off(v(GATE), -80.0),
            formant: 2f32.powf(v(FORMANT) / 12.0),
            tilt: v(TILT),
            white: v(WHITE) * 0.01,
            spread: v(SPREAD) * 0.01,
            hiss: v(HISS) * 0.01,
            own: v(OWN) * 0.01,
            split: v(SPLIT),
            wave: v(WAVE) as usize,
            note: v(NOTE) as u8,
            chord: v(CHORD) as usize,
            unison: v(UNISON) as usize,
            detune: v(DETUNE) * 0.01,
            unplayed: match v(UNPLAYED) as u32 {
                0 => Unplayed::Chord,
                1 => Unplayed::Last,
                _ => Unplayed::Nothing,
            },
            mix: v(MIX),
            voice: off(v(VOICE), -60.0),
            output: db2lin(v(OUTPUT)),
            gains,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_point_of_the_curve_is_one_bands_and_every_band_has_some() {
        for (_, bands) in COUNTS {
            let all: Vec<usize> = (0..bands).flat_map(|b| points_of(b, bands)).collect();
            assert_eq!(all, (0..param::GAINS).collect::<Vec<_>>());
            assert!((0..bands).all(|b| points_of(b, bands).count() > 0));
        }
    }
}
