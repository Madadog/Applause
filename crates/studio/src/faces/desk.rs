//! **Everything a face can do to a parameter**, so that a knob, a node on a
//! curve and the generic slider are the same thing to undo, to an automation
//! pass, to MIDI learn and to the ear.
//!
//! A gesture is one undo step however many frames and parameters it has
//! ([`Desk::drag`], [`Desk::nudge`]); a click is one whatever it sets
//! ([`Desk::set`]); and every control has the same menu under the right button
//! ([`Desk::menu`]): its default, a number typed in, an automation lane, a MIDI
//! controller.

use applause_model::document::{Command, Document};
use applause_model::ids::TrackId;
use applause_model::plugin::{PluginCommand, PluginInstance, PluginSlot};
use applause_session::ParamInfo;
use egui::{Color32, Response, Ui};

use crate::inspector::{value_of, Inspector};
use crate::intent::{self, Intent};

/// What a number is a number of: how it is written, and how it is read when
/// somebody types one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Unit {
    /// As the generic editor shows it.
    #[default]
    Plain,
    Hz,
    /// A gain: up or down, so it always says which.
    Db,
    /// A distance between two levels, which has no direction.
    Span,
    Ms,
    /// Held in seconds and shown in whichever of the two reads better.
    Seconds,
    /// A share of one, shown out of a hundred.
    Percent,
    /// `4:1`.
    Ratio,
    /// So many times something else.
    Times,
    Degrees,
    Beats,
    Octaves,
    /// A share that is held out of a hundred as well as shown so.
    Share,
    /// As [`Unit::Seconds`], where the shortest there is means none at all.
    Length,
    Semis,
    Cents,
    /// Semitones that need not be whole.
    Tune,
    /// Left or right of the middle, out of a hundred.
    Side,
    /// A key by its name, `C4` for 60; none at all for 0.
    Key,
}

impl Unit {
    pub fn say(self, info: &ParamInfo, v: f32) -> String {
        use crate::inspector::{readout, sig3};
        let round = |v: f32| sig3(f64::from(v));
        match self {
            Unit::Share => return format!("{v:.0} %"),
            Unit::Semis => return format!("{v:+.0}"),
            Unit::Cents => return format!("{v:+.0} ct"),
            Unit::Tune if v.abs() < 0.005 => return "0".into(),
            Unit::Tune if (v - v.round()).abs() < 0.005 => return format!("{v:+.0}"),
            Unit::Tune => return format!("{v:+.2}"),
            Unit::Side if v.abs() < 0.5 => return "middle".into(),
            Unit::Side if v < 0.0 => return format!("{:.0} L", -v),
            Unit::Side => return format!("{v:.0} R"),
            Unit::Key if v < 0.5 => return "none".into(),
            Unit::Key => {
                const NAMES: [&str; 12] =
                    ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
                let key = v.round() as i32;
                return format!("{}{}", NAMES[key.rem_euclid(12) as usize], key.div_euclid(12) - 1);
            }
            _ => {}
        }
        if info.choice_at(v).is_some() || info.stepped {
            return readout(info, v.into());
        }
        match self {
            Unit::Hz => hz(v),
            // A whole turn of the knob passes through "-0.0".
            Unit::Db if v.abs() < 0.05 => "0 dB".into(),
            Unit::Db => format!("{v:+.1} dB"),
            Unit::Span => format!("{v:.1} dB"),
            Unit::Ms if v >= 1000.0 => format!("{:.2} s", v / 1000.0),
            Unit::Ms if v >= 100.0 => format!("{v:.0} ms"),
            Unit::Ms if v >= 10.0 => format!("{v:.1} ms"),
            Unit::Ms => format!("{v:.2} ms"),
            Unit::Seconds => Unit::Ms.say(info, v * 1000.0),
            Unit::Length if v <= info.min => "none".into(),
            Unit::Length => Unit::Ms.say(info, v * 1000.0),
            Unit::Percent => format!("{:.0} %", v * 100.0),
            Unit::Ratio if v >= 10.0 => format!("{v:.0}:1"),
            Unit::Ratio => format!("{v:.1}:1"),
            Unit::Times => format!("× {v:.2}"),
            Unit::Degrees => format!("{v:.0}°"),
            Unit::Octaves if info.min < 0.0 && v.abs() >= 0.005 => format!("{v:+.2} oct"),
            Unit::Octaves => format!("{:.2} oct", v.abs()),
            Unit::Beats => format!("{} beats", round(v)),
            _ => round(v),
        }
    }

    /// What was typed, as the parameter holds it: `3k`, `-6 dB`, `30 %`,
    /// `1.5 s`, a note for a frequency, or one of a choice's names.
    pub fn read(self, info: &ParamInfo, text: &str) -> Option<f32> {
        let text = text.trim().to_lowercase();
        let named = |(_, name): &&(f32, String)| name.to_lowercase() == text;
        if let Some((v, _)) = info.choices.iter().find(named) {
            return Some(*v);
        }
        let end = text
            .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+')))
            .unwrap_or(text.len());
        let Ok(n) = text[..end].replace(',', ".").parse::<f32>() else {
            return match self {
                Unit::Hz => note(&text).map(|hz| hz.clamp(info.min, info.max)),
                Unit::Length if text == "none" => Some(info.min),
                Unit::Side if text == "middle" => Some(0.0),
                Unit::Key if text == "none" => Some(info.min),
                Unit::Key => key(&text).map(|k| k.clamp(info.min, info.max)),
                _ => None,
            };
        };
        let rest = text[end..].trim();
        let v = match (self, rest) {
            (_, "k" | "khz") => n * 1000.0,
            (Unit::Hz, "m" | "mhz") => n * 1e6,
            (Unit::Ms, "s") => n * 1000.0,
            (Unit::Seconds | Unit::Length, "s") => n,
            (Unit::Seconds | Unit::Length, _) => n / 1000.0,
            (Unit::Percent, _) => n / 100.0,
            (Unit::Side, "l") => -n,
            _ => n,
        };
        Some(v.clamp(info.min, info.max))
    }
}

/// The key a name is: `c4` is 60, `f#2` 42, `bb-1` 10.
fn key(text: &str) -> Option<f32> {
    let mut letters = text.chars();
    let step = match letters.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let rest = letters.as_str();
    let (bent, rest) = match rest.chars().next()? {
        '#' => (1, &rest[1..]),
        'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let octave: i32 = rest.trim().parse().ok()?;
    Some(((octave + 1) * 12 + step + bent) as f32)
}

pub fn hz(v: f32) -> String {
    match v {
        v if v >= 1e6 => format!("{:.3} MHz", v / 1e6),
        v if v >= 10_000.0 => format!("{:.1} kHz", v / 1000.0),
        v if v >= 1_000.0 => format!("{:.2} kHz", v / 1000.0),
        v if v >= 100.0 => format!("{v:.0} Hz"),
        v => format!("{v:.1} Hz"),
    }
}

/// The frequency of a note written out: `a4`, `c#2`, `eb3`.
fn note(text: &str) -> Option<f32> {
    let mut at = text.chars();
    let step = match at.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let rest = at.as_str();
    let (bend, octave) = match rest.chars().next()? {
        '#' => (1, &rest[1..]),
        'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let octave: i32 = octave.parse().ok()?;
    let pitch = (octave + 1) * 12 + step + bend;
    Some(440.0 * 2f32.powf((pitch - 69) as f32 / 12.0))
}

/// The processor on the desk, and what has been done to it this frame.
pub struct Desk<'d, 'i> {
    pub(crate) ins: &'d mut Inspector<'i>,
    pub track: TrackId,
    pub slot: PluginSlot,
    pub instance: &'d PluginInstance,
    pub accent: Color32,
    /// What follows is out of use as things are set: drawn faintly, and not to
    /// be turned.
    pub dim: bool,
    /// What follows is on the face a second time, and has ids of its own.
    pub twice: bool,
    /// There are dozens of knobs on this face, so each is drawn with less.
    pub many: bool,
    /// The sound that was last put on it by name, changed since or not.
    pub was: Option<String>,
    pub out: Vec<Intent>,
}

impl<'d, 'i> Desk<'d, 'i> {
    pub(crate) fn new(
        ins: &'d mut Inspector<'i>,
        track: TrackId,
        slot: PluginSlot,
        instance: &'d PluginInstance,
        accent: Color32,
    ) -> Self {
        Self {
            ins,
            track,
            slot,
            instance,
            accent,
            dim: false,
            twice: false,
            many: false,
            was: None,
            out: Vec::new(),
        }
    }

    /// The sounds of this plugin that were saved on this machine, by name.
    pub fn yours(&self) -> crate::presets::Kept {
        let library = self.ins.trim.presets;
        library.map(|l| l.kept(&self.instance.plugin)).unwrap_or_default()
    }

    pub fn doc(&self) -> &'i Document {
        self.ins.doc
    }

    pub fn remembered(&mut self) -> &mut super::Remembered {
        self.ins.given.remembered
    }

    /// What a parameter is: its name, its range, where it rests.
    ///
    /// # Panics
    ///
    /// If the processor has no such parameter, which is the face and the
    /// processor disagreeing about a number.
    pub fn info(&self, param: u32) -> &'i ParamInfo {
        let infos: &'i [ParamInfo] = self.ins.params;
        let found = infos.iter().find(|p| p.id == param);
        found.unwrap_or_else(|| panic!("there is no parameter {param} here"))
    }

    /// Where it is now.
    ///
    /// What is heard: where a lane has the parameter, what the lane reads
    /// where the transport is, so a knob turns as the song plays under it.
    pub fn value(&self, param: u32) -> f32 {
        self.reads(param).0
    }

    /// [`value`](Self::value), and whether a lane is what says so.
    pub fn reads(&self, param: u32) -> (f32, bool) {
        // Almost every track: no lanes, and nothing to look through.
        let bare = (self.doc().track(self.track)).is_none_or(|t| t.lanes.is_empty());
        if bare {
            return (value_of(self.instance, self.info(param)) as f32, false);
        }
        let (v, driven) = crate::inspector::reads(
            self.doc(),
            self.track,
            self.instance,
            self.info(param),
            self.ins.now,
        );
        (v as f32, driven)
    }

    pub fn is_on(&self, param: u32) -> bool {
        self.value(param) >= 0.5
    }

    /// The widget id of a parameter's control: the same one as its slider's,
    /// so that whatever finds one finds the other.
    pub fn id(&self, param: u32) -> egui::Id {
        let id = crate::inspector::param_id(self.instance.id, param);
        match self.twice {
            true => id.with("again"),
            false => id,
        }
    }

    /// An id for something on the face that is not one parameter.
    pub fn id_of(&self, what: impl std::hash::Hash + std::fmt::Debug) -> egui::Id {
        egui::Id::new(("face", self.instance.id.get(), what))
    }

    fn commands(&self, values: &[(u32, f32)]) -> Vec<Command> {
        values
            .iter()
            .map(|&(param, value)| {
                PluginCommand::SetParam {
                    track: self.track,
                    slot: self.slot,
                    param,
                    value: value.into(),
                }
                .into()
            })
            .collect()
    }

    /// Set these, as one thing to undo.
    pub fn set(&mut self, values: &[(u32, f32)]) {
        let commands = self.commands(values);
        self.out.push(Intent::Command(commands));
    }

    /// Set these too, as the same thing to undo, if a hand has begun to turn
    /// something since there were `before` in `out`.
    pub fn along(&mut self, before: usize, values: &[(u32, f32)]) {
        let more = self.commands(values);
        let since = self.out.iter_mut().skip(before);
        let mut begun = since.filter_map(|i| match i {
            Intent::Command(all) => Some(all),
            _ => None,
        });
        if let Some(all) = begun.next() {
            all.extend(more);
        }
    }

    /// One frame of dragging `resp`, which is all one thing to undo. `id` is
    /// the gesture's; `values` what the parameters are now.
    pub fn drag(&mut self, ui: &Ui, resp: &Response, id: egui::Id, values: &[(u32, f32)]) {
        let commands = self.commands(values);
        self.out.extend(intent::gesture(ui, resp, id, |_| commands));
    }

    /// One notch of the wheel over something. Notches that follow one another
    /// are one thing to undo, as a drag is.
    pub fn nudge(&mut self, ui: &Ui, id: egui::Id, values: &[(u32, f32)]) {
        let commands = self.commands(values);
        self.nudge_by(ui, id, commands);
    }

    /// [`nudge`](Self::nudge) for what is not a parameter.
    pub fn nudge_by(&mut self, ui: &Ui, id: egui::Id, commands: Vec<Command>) {
        /// Longer than this between two and they are two things, in seconds.
        const APART: f64 = 0.8;
        let id = id.with("nudge");
        let now = ui.input(|i| i.time);
        let last: Option<f64> = ui.data(|d| d.get_temp(id));
        ui.data_mut(|d| d.insert_temp(id, now));
        self.out.push(match last {
            Some(last) if now - last < APART => Intent::Amend(commands),
            _ => Intent::Command(commands),
        });
    }

    /// Back to where it rests.
    pub fn reset(&mut self, ui: &Ui, param: u32) {
        self.set(&[(param, self.info(param).default)]);
        intent::end_drag(ui, self.id(param));
    }

    /// What is under the right button of every control: the generic row's own
    /// menu. Call it once a frame for each, because it draws what the menu
    /// opened too.
    pub fn menu(&mut self, resp: &Response, param: u32, unit: Unit) {
        let info = self.info(param);
        let value = f64::from(self.value(param));
        let asked = self
            .ins
            .automation_menu(resp, self.track, self.slot, info, value, unit);
        self.out.extend(asked);
    }

    /// Whether the playing song moves this parameter by itself.
    pub fn automated(&self, param: u32) -> bool {
        let target = applause_model::automation::AutomationTarget::PluginParam {
            processor: self.instance.id,
            param,
        };
        applause_edit::ops::lanes::on(self.doc(), self.track, target).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_read_as_it_is_written() {
        let freq = ParamInfo::new(0, "freq", 20.0, 20_000.0, 1_000.0);
        for (text, hz) in [
            ("440", 440.0),
            ("3k", 3_000.0),
            ("2.5 kHz", 2_500.0),
            ("2,5k", 2_500.0),
            ("a4", 440.0),
            ("C2", 65.406),
            ("eb3", 155.563),
            ("99k", 20_000.0),
        ] {
            let read = Unit::Hz.read(&freq, text).unwrap();
            assert!((read - hz).abs() < 0.01, "{text}: {read}");
        }
        assert_eq!(Unit::Hz.read(&freq, "loud"), None);
        let mix = ParamInfo::new(0, "mix", 0.0, 1.0, 0.3);
        assert_eq!(Unit::Percent.read(&mix, "45 %"), Some(0.45));
        let gain = ParamInfo::new(0, "gain", -24.0, 24.0, 0.0);
        assert_eq!(Unit::Db.read(&gain, "-6 dB"), Some(-6.0));
        let time = ParamInfo::new(0, "time", 0.001, 2.0, 0.3);
        assert_eq!(Unit::Seconds.read(&time, "250"), Some(0.25));
        assert_eq!(Unit::Seconds.read(&time, "1.5 s"), Some(1.5));
        let kind = ParamInfo::choice(0, "shape", &["Bell", "Notch"], 0.0);
        assert_eq!(Unit::Plain.read(&kind, "notch"), Some(1.0));
    }

    #[test]
    fn a_key_is_said_by_its_name_and_read_by_it() {
        let string = ParamInfo::new(0, "string 1", 0.0, 127.0, 40.0);
        assert_eq!(Unit::Key.say(&string, 40.0), "E2");
        assert_eq!(Unit::Key.say(&string, 60.0), "C4");
        assert_eq!(Unit::Key.say(&string, 0.0), "none");
        for key in 1..=127 {
            let said = Unit::Key.say(&string, key as f32);
            assert_eq!(Unit::Key.read(&string, &said), Some(key as f32), "{said}");
        }
        assert_eq!(Unit::Key.read(&string, "Bb1"), Some(34.0));
        assert_eq!(Unit::Key.read(&string, "none"), Some(0.0));
        // And a number is still the number of a key.
        assert_eq!(Unit::Key.read(&string, "45"), Some(45.0));
    }

    #[test]
    fn what_is_written_can_be_typed_back() {
        let time = ParamInfo::new(0, "time", 0.001, 5.0, 0.3);
        for v in [0.004, 0.0123, 0.25, 1.75] {
            let said = Unit::Seconds.say(&time, v);
            let read = Unit::Seconds.read(&time, &said).unwrap();
            assert!((read - v).abs() < 0.01 * v, "{said} is {read}");
        }
        let hold = ParamInfo::new(0, "hold", 0.0, 5.0, 0.0);
        for v in [0.0, 0.016, 2.5] {
            let said = Unit::Length.say(&hold, v);
            assert_eq!(Unit::Length.read(&hold, &said), Some(v), "{said}");
        }
        let clock = ParamInfo::new(0, "clock", 1e3, 2e7, 1e6);
        let read = |text: &str| Unit::Hz.read(&clock, text);
        assert_eq!(Unit::Hz.say(&clock, 1_789_773.0), "1.790 MHz");
        assert_eq!(
            (read("1.79 MHz"), read("4m")),
            (Some(1_790_000.0), Some(4e6))
        );
        let part = ParamInfo::new(0, "sustain", 0.0, 100.0, 50.0);
        assert_eq!(
            Unit::Share.read(&part, &Unit::Share.say(&part, 30.0)),
            Some(30.0)
        );
        let side = ParamInfo::new(0, "pan", -100.0, 100.0, 0.0);
        for v in [-70.0, 0.0, 30.0] {
            let said = Unit::Side.say(&side, v);
            assert_eq!(Unit::Side.read(&side, &said), Some(v), "{said}");
        }
        let tune = ParamInfo::new(0, "tune", -24.0, 24.0, 0.0);
        for (v, said) in [(0.0, "0"), (-2.0, "-2"), (3.25, "+3.25")] {
            assert_eq!(Unit::Tune.say(&tune, v), said);
            assert_eq!(Unit::Tune.read(&tune, said), Some(v));
        }
        let ratio = ParamInfo::new(0, "ratio", 1.0, 20.0, 4.0);
        assert_eq!(
            Unit::Ratio.read(&ratio, &Unit::Ratio.say(&ratio, 4.0)),
            Some(4.0)
        );
    }
}
