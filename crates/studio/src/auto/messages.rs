//! **What MIDI's messages are called**: each controller by its number, each of
//! the 128 sounds a program change asks for, and the lanes that send them.

use applause_model::automation::{AutomationTarget, Message};

/// The controllers worth offering first, by the names people know.
pub const CONTROLLERS: [(u8, &str); 9] = [
    (1, "Mod wheel"),
    (2, "Breath"),
    (4, "Foot"),
    (7, "Volume"),
    (10, "Pan"),
    (11, "Expression"),
    (64, "Sustain"),
    (71, "Resonance"),
    (74, "Brightness"),
];

/// The controllers there are: past these the numbers are commands, all notes off
/// and the like, and not places something can be put at.
pub const LAST_CONTROLLER: u8 = 119;

/// What MIDI calls a controller, or the short name everybody has for it.
pub fn controller(n: u8) -> Option<&'static str> {
    if let Some((_, name)) = CONTROLLERS.iter().find(|(c, _)| *c == n) {
        return Some(name);
    }
    Some(match n {
        0 => "Bank",
        5 => "Glide time",
        6 => "Data entry",
        8 => "Balance",
        12 => "Effect 1",
        13 => "Effect 2",
        16 => "General 1",
        17 => "General 2",
        18 => "General 3",
        19 => "General 4",
        32 => "Bank, fine",
        33 => "Mod wheel, fine",
        34 => "Breath, fine",
        36 => "Foot, fine",
        37 => "Glide time, fine",
        38 => "Data entry, fine",
        39 => "Volume, fine",
        40 => "Balance, fine",
        42 => "Pan, fine",
        43 => "Expression, fine",
        65 => "Glide on/off",
        66 => "Sostenuto",
        67 => "Soft pedal",
        68 => "Legato pedal",
        69 => "Hold 2",
        70 => "Sound variation",
        72 => "Release time",
        73 => "Attack time",
        75 => "Decay time",
        76 => "Vibrato rate",
        77 => "Vibrato depth",
        78 => "Vibrato delay",
        80 => "General 5",
        81 => "General 6",
        82 => "General 7",
        83 => "General 8",
        84 => "Glide from",
        88 => "Velocity, fine",
        91 => "Reverb",
        92 => "Tremolo",
        93 => "Chorus",
        94 => "Detune",
        95 => "Phaser",
        96 => "Data up",
        97 => "Data down",
        98 => "NRPN, fine",
        99 => "NRPN",
        100 => "RPN, fine",
        101 => "RPN",
        120 => "All sound off",
        121 => "Reset controllers",
        122 => "Local control",
        123 => "All notes off",
        124 => "Omni off",
        125 => "Omni on",
        126 => "Mono on",
        127 => "Poly on",
        _ => return None,
    })
}

/// What a message is called.
pub fn message(of: Message) -> String {
    match of {
        Message::Cc { controller: n } => match controller(n) {
            Some(name) => format!("{name} (CC {n})"),
            None => format!("CC {n}"),
        },
        Message::PitchBend => "Pitch bend".into(),
        Message::Aftertouch => "Aftertouch".into(),
        Message::Program => "Program".into(),
    }
}

/// What a lane of messages is called, with its channel if it is for one.
pub fn lane(target: AutomationTarget) -> Option<String> {
    let (of, channel) = target.midi()?;
    let name = message(of);
    Some(match channel {
        Some(channel) => format!("{name} · Ch {}", channel + 1),
        None => name,
    })
}

/// A program as people count them, and what General MIDI has there. On the tenth
/// channel those are drum kits, which it has no names for.
pub fn program(value: f64, channel: Option<u8>) -> String {
    let n = value.round().clamp(0.0, 127.0) as usize;
    match channel {
        Some(9) => format!("{}", n + 1),
        _ => format!("{} {}", n + 1, PROGRAMS[n]),
    }
}

/// The channel somebody asks for among other words: `ch 3`, `channel 3`, `ch3`.
/// Counted from 0.
pub fn asked_channel(text: &str) -> Option<u8> {
    let text = text.to_lowercase();
    let at = text.rfind("ch")?;
    let digits = text[at..].trim_start_matches(|c: char| !c.is_ascii_digit());
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    let n: u8 = digits[..end].parse().ok()?;
    (1..=16).contains(&n).then(|| n - 1)
}

/// The sounds of General MIDI, which most things that know programs have in this
/// order.
#[rustfmt::skip]
pub const PROGRAMS: [&str; 128] = [
    "Grand Piano", "Bright Piano", "Electric Grand", "Honky-tonk Piano",
    "Electric Piano 1", "Electric Piano 2", "Harpsichord", "Clavinet",
    "Celesta", "Glockenspiel", "Music Box", "Vibraphone",
    "Marimba", "Xylophone", "Tubular Bells", "Dulcimer",
    "Drawbar Organ", "Percussive Organ", "Rock Organ", "Church Organ",
    "Reed Organ", "Accordion", "Harmonica", "Tango Accordion",
    "Nylon Guitar", "Steel Guitar", "Jazz Guitar", "Clean Guitar",
    "Muted Guitar", "Overdriven Guitar", "Distorted Guitar", "Guitar Harmonics",
    "Acoustic Bass", "Fingered Bass", "Picked Bass", "Fretless Bass",
    "Slap Bass 1", "Slap Bass 2", "Synth Bass 1", "Synth Bass 2",
    "Violin", "Viola", "Cello", "Contrabass",
    "Tremolo Strings", "Pizzicato Strings", "Harp", "Timpani",
    "Strings 1", "Strings 2", "Synth Strings 1", "Synth Strings 2",
    "Choir Aahs", "Voice Oohs", "Synth Voice", "Orchestra Hit",
    "Trumpet", "Trombone", "Tuba", "Muted Trumpet",
    "French Horn", "Brass Section", "Synth Brass 1", "Synth Brass 2",
    "Soprano Sax", "Alto Sax", "Tenor Sax", "Baritone Sax",
    "Oboe", "English Horn", "Bassoon", "Clarinet",
    "Piccolo", "Flute", "Recorder", "Pan Flute",
    "Blown Bottle", "Shakuhachi", "Whistle", "Ocarina",
    "Square Lead", "Saw Lead", "Calliope Lead", "Chiff Lead",
    "Charang Lead", "Voice Lead", "Fifths Lead", "Bass and Lead",
    "New Age Pad", "Warm Pad", "Polysynth Pad", "Choir Pad",
    "Bowed Pad", "Metallic Pad", "Halo Pad", "Sweep Pad",
    "Rain", "Soundtrack", "Crystal", "Atmosphere",
    "Brightness", "Goblins", "Echoes", "Sci-fi",
    "Sitar", "Banjo", "Shamisen", "Koto",
    "Kalimba", "Bagpipe", "Fiddle", "Shanai",
    "Tinkle Bell", "Agogo", "Steel Drums", "Woodblock",
    "Taiko", "Melodic Tom", "Synth Drum", "Reverse Cymbal",
    "Fret Noise", "Breath Noise", "Seashore", "Bird Tweet",
    "Telephone", "Helicopter", "Applause", "Gunshot",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lane_says_its_message_and_its_channel() {
        let said = |m: Message, c| lane(m.on(c)).unwrap();
        assert_eq!(said(Message::Cc { controller: 74 }, None), "Brightness (CC 74)");
        assert_eq!(said(Message::Cc { controller: 91 }, Some(2)), "Reverb (CC 91) · Ch 3");
        assert_eq!(said(Message::Cc { controller: 20 }, None), "CC 20");
        assert_eq!(said(Message::Program, None), "Program · Ch 1");
        assert_eq!(lane(AutomationTarget::TrackPan), None);
    }

    #[test]
    fn a_program_is_counted_from_one_and_named() {
        assert_eq!(program(0.0, Some(0)), "1 Grand Piano");
        assert_eq!(program(127.0, Some(0)), "128 Gunshot");
        assert_eq!(program(8.0, Some(9)), "9");
    }

    #[test]
    fn a_channel_is_found_among_other_words() {
        assert_eq!(asked_channel("cc 74 ch 3"), Some(2));
        assert_eq!(asked_channel("Volume Channel 16"), Some(15));
        assert_eq!(asked_channel("ch3"), Some(2));
        assert_eq!(asked_channel("chorus"), None);
        assert_eq!(asked_channel("ch 17"), None);
        assert_eq!(asked_channel("volume"), None);
    }
}
