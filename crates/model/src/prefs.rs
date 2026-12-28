//! **Session preferences** — saved, but not part of the piece.
//!
//! The third state class. A metronome, a count-in length, the monitor section's
//! dim switch, the edit grid: all of these should survive closing the app, and
//! none of them belongs on the undo stack or in what a collaborator receives
//! with the music.
//!
//! What belongs here is anything the answer to "should undo revert this?" is no
//! for and "should it still be true tomorrow?" is yes for. View state — scroll
//! positions, zoom, which panel is open — is the client's business and stays in
//! the client.

use serde::{Deserialize, Serialize};

use applause_time::MusicalTime;

use crate::command::Commands;
use crate::looper::LooperPrefs;

/// Per-user session settings. Saved beside the document; never undoable.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct SessionPrefs {
    /// Click on playback.
    pub metronome: bool,
    /// Bars of count-in before recording starts. `0` = off.
    pub count_in_bars: u32,

    /// Fold the monitor output to mono, for checking a mix.
    pub monitor_mono: bool,
    /// Drop the monitor level by a fixed amount.
    pub monitor_dim: bool,
    pub monitor_mute: bool,

    /// The edit grid: positions snap to multiples of this.
    pub snap: MusicalTime,
    /// Whether snapping is on at all. Kept separate from `snap` so turning it
    /// off and on again returns to the grid the user chose.
    pub snap_on: bool,
    /// Where the playhead goes when the transport stops.
    pub on_stop: OnStop,

    /// What a quantize *rounds to*. A separate number from `snap`, which is
    /// where a **drag** lands.
    ///
    /// They are not the same question: arranging on a beat while tightening a
    /// hi-hat to a thirty-second is the ordinary case, not an exotic one.
    pub quantize: MusicalTime,

    /// The key the piano roll shows, or none. A help to the eye, not a rule:
    /// nothing is kept out of the scale.
    #[serde(default)]
    pub scale: Option<Scale>,

    /// Whether this project is saved with a few seconds of audio for a browser
    /// to play (see [`crate::glance`]), or `None` to do as the machine it is
    /// saved on does with every project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_preview: Option<bool>,

    /// How the looper records and launches.
    #[serde(default, skip_serializing_if = "LooperPrefs::is_default")]
    pub looper: LooperPrefs,

    /// Whether a clip moved along its track takes with it what its track's
    /// lanes hold under it. Off, a lane is the track's and stays where it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lanes_follow: bool,

    /// What a recording becomes that goes over what is on the track already.
    #[serde(default, skip_serializing_if = "Passes::is_default")]
    pub passes: Passes,

    /// Whether notes are put on the [`quantize`](Self::quantize) grid as they
    /// are recorded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quantize_recorded: bool,

    /// How loud the metronome and the count-in are, in decibels: `0` is as loud
    /// as they come.
    #[serde(default, skip_serializing_if = "nothing")]
    pub metronome_db: f32,
}

fn nothing(db: &f32) -> bool {
    *db == 0.0
}

/// The quietest and the loudest a metronome is, in decibels.
pub const METRONOME_DB: (f32, f32) = (-30.0, 6.0);

/// What a recording becomes that goes over what is on the track already: every
/// pass round a loop, and one made by itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Passes {
    /// Another take: the last is heard, and which one is can be chosen later.
    #[default]
    Takes,
    /// One more part, sounding together with what is there. Notes go into the
    /// clip they were played over, and sound onto a track of its own beside
    /// the one that is armed.
    Layers,
    /// What was there goes where something was played, and the rest of it stays.
    Replace,
}

impl Passes {
    pub const ALL: [Passes; 3] = [Passes::Takes, Passes::Layers, Passes::Replace];

    pub fn name(self) -> &'static str {
        match self {
            Passes::Takes => "Takes",
            Passes::Layers => "Layers",
            Passes::Replace => "Replace",
        }
    }

    fn is_default(&self) -> bool {
        *self == Passes::default()
    }
}

/// A key: a root (0 = C … 11 = B) and which notes above it belong.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Scale {
    pub root: u8,
    pub kind: ScaleKind,
}

/// The shapes of scale a roll can show.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ScaleKind {
    Major,
    Minor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    HarmonicMinor,
    MajorPentatonic,
    MinorPentatonic,
    Blues,
}

impl ScaleKind {
    pub const ALL: [ScaleKind; 10] = [
        ScaleKind::Major,
        ScaleKind::Minor,
        ScaleKind::Dorian,
        ScaleKind::Phrygian,
        ScaleKind::Lydian,
        ScaleKind::Mixolydian,
        ScaleKind::HarmonicMinor,
        ScaleKind::MajorPentatonic,
        ScaleKind::MinorPentatonic,
        ScaleKind::Blues,
    ];

    /// Semitones above the root that belong.
    pub fn steps(self) -> &'static [u8] {
        match self {
            ScaleKind::Major => &[0, 2, 4, 5, 7, 9, 11],
            ScaleKind::Minor => &[0, 2, 3, 5, 7, 8, 10],
            ScaleKind::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            ScaleKind::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            ScaleKind::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            ScaleKind::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            ScaleKind::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            ScaleKind::MajorPentatonic => &[0, 2, 4, 7, 9],
            ScaleKind::MinorPentatonic => &[0, 3, 5, 7, 10],
            ScaleKind::Blues => &[0, 3, 5, 6, 7, 10],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ScaleKind::Major => "major",
            ScaleKind::Minor => "minor",
            ScaleKind::Dorian => "dorian",
            ScaleKind::Phrygian => "phrygian",
            ScaleKind::Lydian => "lydian",
            ScaleKind::Mixolydian => "mixolydian",
            ScaleKind::HarmonicMinor => "harmonic minor",
            ScaleKind::MajorPentatonic => "major pentatonic",
            ScaleKind::MinorPentatonic => "minor pentatonic",
            ScaleKind::Blues => "blues",
        }
    }
}

/// The names of the twelve roots, sharps rather than flats.
pub const ROOTS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

impl Scale {
    /// Whether `pitch` is in it.
    pub fn contains(self, pitch: u8) -> bool {
        let degree = (pitch as i32 - self.root as i32).rem_euclid(12) as u8;
        self.kind.steps().contains(&degree)
    }

    /// "D minor".
    pub fn name(self) -> String {
        format!("{} {}", ROOTS[(self.root % 12) as usize], self.kind.name())
    }

    /// A scale as a person writes one: "D minor", "f# dorian", "Bb major" —
    /// a root (with a sharp or a flat) and a kind; a root alone is major.
    pub fn parse(text: &str) -> Option<Scale> {
        let text = text.trim().to_ascii_lowercase();
        let (root, rest) = text.split_at(text.find(' ').unwrap_or(text.len()));
        let mut chars = root.chars();
        let letter = chars.next()?;
        let base: i32 = match letter {
            'c' => 0,
            'd' => 2,
            'e' => 4,
            'f' => 5,
            'g' => 7,
            'a' => 9,
            'b' => 11,
            _ => return None,
        };
        let shift: i32 = match chars.as_str() {
            "" => 0,
            "#" => 1,
            "b" => -1,
            _ => return None,
        };
        let rest = rest.trim();
        let kind = match rest {
            "" => ScaleKind::Major,
            _ => *ScaleKind::ALL.iter().find(|k| k.name() == rest)?,
        };
        Some(Scale {
            root: (base + shift).rem_euclid(12) as u8,
            kind,
        })
    }
}

impl Default for SessionPrefs {
    fn default() -> Self {
        Self {
            metronome: false,
            count_in_bars: 0,
            monitor_mono: false,
            monitor_dim: false,
            monitor_mute: false,
            snap: MusicalTime::note(16),
            snap_on: true,
            quantize: MusicalTime::note(16),
            scale: None,
            audio_preview: None,
            looper: LooperPrefs::default(),
            lanes_follow: false,
            passes: Passes::default(),
            quantize_recorded: false,
            metronome_db: 0.0,
            // Returning to where play began is what a musician working on a
            // passage wants — press play, listen, press stop, press play
            // again and hear the same thing. Staying put means every listen
            // starts a little later than the last.
            on_stop: OnStop::ReturnToPlayStart,
        }
    }
}

/// Where the playhead goes when the transport stops.
///
/// Three answers, and every DAW picks a different one — which is why it is a
/// preference rather than a decision.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum OnStop {
    /// Stay where you stopped.
    KeepGoing,
    /// Back to where **this pass** started — press play, listen, stop, play
    /// again and hear the same thing. The default.
    #[default]
    ReturnToPlayStart,
    /// Back to the beginning of the song, every time.
    ReturnToStart,
}

impl OnStop {
    /// Where a stop should land, given where this pass began. `None` means
    /// stay put.
    ///
    /// A method rather than a `match` at the call site because the *policy* is
    /// the whole content of this type, and a second copy of it somewhere else
    /// is how a preference comes to mean two things.
    pub fn target(self, played_from: Option<MusicalTime>) -> Option<MusicalTime> {
        match self {
            OnStop::KeepGoing => None,
            // No remembered start means nothing was playing — a stop pressed
            // when already stopped moves nothing.
            OnStop::ReturnToPlayStart => played_from,
            OnStop::ReturnToStart => Some(MusicalTime::ZERO),
        }
    }
}

/// Preference changes.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "prefs", category = Project)]
pub enum PrefsCommand {
    SetMetronome {
        on: bool,
    },
    SetCountIn {
        bars: u32,
    },
    SetMonitorMono {
        on: bool,
    },
    SetMonitorDim {
        on: bool,
    },
    SetMonitorMute {
        on: bool,
    },
    SetSnap {
        grid: MusicalTime,
    },
    SetSnapOn {
        on: bool,
    },
    SetQuantize {
        grid: MusicalTime,
    },
    SetOnStop {
        #[param(options("KeepGoing", "ReturnToPlayStart", "ReturnToStart"))]
        mode: OnStop,
    },
    SetScale {
        scale: Option<Scale>,
    },
    SetAudioPreview {
        on: Option<bool>,
    },
    #[cmd(title = "Set Up the Looper")]
    SetLooper {
        looper: LooperPrefs,
    },
    #[cmd(title = "Automation Follows Clips")]
    SetLanesFollow {
        on: bool,
    },
    #[cmd(title = "What Recording Over Makes")]
    SetPasses {
        #[param(options("Takes", "Layers", "Replace"))]
        passes: Passes,
    },
    #[cmd(title = "Quantize as It Is Recorded")]
    SetQuantizeRecorded {
        on: bool,
    },
    #[cmd(title = "Set Metronome Level")]
    SetMetronomeLevel {
        db: f32,
    },
}

/// What actually changed. One per command — preferences fan out into nothing.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum PrefsEvent {
    MetronomeChanged { on: bool },
    CountInChanged { bars: u32 },
    MonitorMonoChanged { on: bool },
    MonitorDimChanged { on: bool },
    MonitorMuteChanged { on: bool },
    SnapChanged { grid: MusicalTime },
    SnapOnChanged { on: bool },
    QuantizeChanged { grid: MusicalTime },
    OnStopChanged { mode: OnStop },
    ScaleChanged { scale: Option<Scale> },
    AudioPreviewChanged { on: Option<bool> },
    LooperChanged { looper: LooperPrefs },
    LanesFollowChanged { on: bool },
    PassesChanged { passes: Passes },
    QuantizeRecordedChanged { on: bool },
    MetronomeLevelChanged { db: f32 },
}

impl SessionPrefs {
    /// Apply a preference change.
    ///
    /// No `Rejected`: there is nothing here to reject against — no ids to
    /// resolve, no invariants between fields. The one guard is that a
    /// non-positive grid would make snapping a division by zero, and that is
    /// clamped rather than refused.
    pub fn apply(&mut self, cmd: PrefsCommand) -> Vec<PrefsEvent> {
        let ev = match cmd {
            PrefsCommand::SetMetronome { on } => {
                self.metronome = on;
                PrefsEvent::MetronomeChanged { on }
            }
            PrefsCommand::SetCountIn { bars } => {
                self.count_in_bars = bars;
                PrefsEvent::CountInChanged { bars }
            }
            PrefsCommand::SetLooper { looper } => {
                let looper = looper.sane();
                self.looper = looper;
                PrefsEvent::LooperChanged { looper }
            }
            PrefsCommand::SetMonitorMono { on } => {
                self.monitor_mono = on;
                PrefsEvent::MonitorMonoChanged { on }
            }
            PrefsCommand::SetMonitorDim { on } => {
                self.monitor_dim = on;
                PrefsEvent::MonitorDimChanged { on }
            }
            PrefsCommand::SetMonitorMute { on } => {
                self.monitor_mute = on;
                PrefsEvent::MonitorMuteChanged { on }
            }
            PrefsCommand::SetSnap { grid } => {
                let grid = if grid > MusicalTime::ZERO {
                    grid
                } else {
                    MusicalTime::note(16)
                };
                self.snap = grid;
                PrefsEvent::SnapChanged { grid }
            }
            PrefsCommand::SetSnapOn { on } => {
                self.snap_on = on;
                PrefsEvent::SnapOnChanged { on }
            }
            PrefsCommand::SetOnStop { mode } => {
                self.on_stop = mode;
                PrefsEvent::OnStopChanged { mode }
            }
            PrefsCommand::SetScale { scale } => {
                self.scale = scale;
                PrefsEvent::ScaleChanged { scale }
            }
            PrefsCommand::SetLanesFollow { on } => {
                self.lanes_follow = on;
                PrefsEvent::LanesFollowChanged { on }
            }
            PrefsCommand::SetPasses { passes } => {
                self.passes = passes;
                PrefsEvent::PassesChanged { passes }
            }
            PrefsCommand::SetQuantizeRecorded { on } => {
                self.quantize_recorded = on;
                PrefsEvent::QuantizeRecordedChanged { on }
            }
            PrefsCommand::SetMetronomeLevel { db } => {
                let (least, most) = METRONOME_DB;
                let db = if db.is_nan() { 0.0 } else { db.clamp(least, most) };
                self.metronome_db = db;
                PrefsEvent::MetronomeLevelChanged { db }
            }
            PrefsCommand::SetAudioPreview { on } => {
                self.audio_preview = on;
                PrefsEvent::AudioPreviewChanged { on }
            }
            PrefsCommand::SetQuantize { grid } => {
                // Clamped rather than refused, exactly as `SetSnap` is: a
                // quantize of zero is a division by zero at the point of use.
                let grid = if grid > MusicalTime::ZERO {
                    grid
                } else {
                    MusicalTime::note(16)
                };
                self.quantize = grid;
                PrefsEvent::QuantizeChanged { grid }
            }
        };
        vec![ev]
    }

    pub fn fold(&mut self, ev: &PrefsEvent) {
        match *ev {
            PrefsEvent::MetronomeChanged { on } => self.metronome = on,
            PrefsEvent::CountInChanged { bars } => self.count_in_bars = bars,
            PrefsEvent::LooperChanged { looper } => self.looper = looper,
            PrefsEvent::MonitorMonoChanged { on } => self.monitor_mono = on,
            PrefsEvent::MonitorDimChanged { on } => self.monitor_dim = on,
            PrefsEvent::MonitorMuteChanged { on } => self.monitor_mute = on,
            PrefsEvent::SnapChanged { grid } => self.snap = grid,
            PrefsEvent::SnapOnChanged { on } => self.snap_on = on,
            PrefsEvent::QuantizeChanged { grid } => self.quantize = grid,
            PrefsEvent::OnStopChanged { mode } => self.on_stop = mode,
            PrefsEvent::AudioPreviewChanged { on } => self.audio_preview = on,
            PrefsEvent::ScaleChanged { scale } => self.scale = scale,
            PrefsEvent::LanesFollowChanged { on } => self.lanes_follow = on,
            PrefsEvent::PassesChanged { passes } => self.passes = passes,
            PrefsEvent::QuantizeRecordedChanged { on } => self.quantize_recorded = on,
            PrefsEvent::MetronomeLevelChanged { db } => self.metronome_db = db,
        }
    }

    /// Snap `at` to the grid, or return it unchanged while snapping is off.
    pub fn snap_time(&self, at: MusicalTime) -> MusicalTime {
        if self.snap_on {
            at.quantize(self.snap)
        } else {
            at
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_is_read_as_written_and_knows_its_notes() {
        let d_minor = Scale::parse(" D minor ").unwrap();
        assert_eq!(d_minor.name(), "D minor");
        assert!(d_minor.contains(62) && d_minor.contains(65) && !d_minor.contains(66));
        assert_eq!(
            Scale::parse("bb").unwrap().name(),
            "A# major",
            "flats read too"
        );
        assert_eq!(
            Scale::parse("f# harmonic minor").unwrap().kind,
            ScaleKind::HarmonicMinor
        );
        assert!(Scale::parse("h major").is_none());
        assert!(Scale::parse("c lumpy").is_none());
    }

    #[test]
    fn an_older_prefs_file_without_a_scale_still_reads() {
        let mut json = serde_json::to_value(SessionPrefs::default()).unwrap();
        json.as_object_mut().unwrap().remove("scale");
        let p: SessionPrefs = serde_json::from_value(json).unwrap();
        assert_eq!(p.scale, None);
    }

    #[test]
    fn turning_snap_off_and_on_returns_to_the_chosen_grid() {
        // Why `snap` and `snap_on` are separate fields rather than an Option.
        let mut p = SessionPrefs::default();
        p.apply(PrefsCommand::SetSnap {
            grid: MusicalTime::triplet(8),
        });
        p.apply(PrefsCommand::SetSnapOn { on: false });
        p.apply(PrefsCommand::SetSnapOn { on: true });
        assert_eq!(p.snap, MusicalTime::triplet(8));
    }

    #[test]
    fn a_zero_grid_falls_back_instead_of_dividing_by_zero() {
        let mut p = SessionPrefs::default();
        p.apply(PrefsCommand::SetSnap {
            grid: MusicalTime::ZERO,
        });
        assert!(p.snap > MusicalTime::ZERO);
        assert_eq!(p.snap_time(MusicalTime(37)), MusicalTime::ZERO);
    }

    #[test]
    fn snapping_off_returns_the_raw_position() {
        let mut p = SessionPrefs::default();
        p.apply(PrefsCommand::SetSnapOn { on: false });
        assert_eq!(p.snap_time(MusicalTime(37)), MusicalTime(37));
    }

    #[test]
    fn an_older_prefs_file_records_takes() {
        let json = serde_json::to_value(SessionPrefs::default()).unwrap();
        for of in ["passes", "quantize_recorded", "metronome_db"] {
            assert!(json.get(of).is_none(), "{of} is written, and nobody chose it");
        }
        let mut p: SessionPrefs = serde_json::from_value(json).unwrap();
        assert_eq!(p.passes, Passes::Takes);
        p.apply(PrefsCommand::SetPasses { passes: Passes::Layers });
        let back: SessionPrefs = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(back.passes, Passes::Layers);
    }

    #[test]
    fn prefs_round_trip_through_json() {
        // They are saved, which is the whole difference from Transient.
        let mut p = SessionPrefs::default();
        p.apply(PrefsCommand::SetMetronome { on: true });
        p.apply(PrefsCommand::SetCountIn { bars: 2 });
        let back: SessionPrefs = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(back, p);
    }
}
