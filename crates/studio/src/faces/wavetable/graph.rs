//! **The graph inside a note**: what is this synthesiser's own of it. The picture is
//! [`note_graph`]'s.

use applause_session::wavetable::graph::{
    self, Plan, Sketch, AMP, FILTER_1, FILTER_2, FX, NOISE, OSC, OUT, SUB,
};
use applause_session::wavetable::params::{self, filter, hiss, knob, osc, side, sub};
use applause_session::wavetable::{board, source};
use egui::{Color32, Rect, Response, Ui};

use super::super::desk::{Desk, Unit};
use super::super::note_graph::{self, Instrument, Knob};
use super::super::wires::Wires;

pub struct Table<'a>(pub &'a Wires<'a>);

pub fn plan(desk: &Desk<'_, '_>) -> Plan {
    graph::plan(|id| desk.value(id))
}

/// The source in the slots that a box is, and the switch and the level of it.
fn sound(of: u8) -> Option<(usize, u32, u32)> {
    Some(match of {
        SUB => (source::SUB, params::SUB + sub::ON, params::SUB + sub::LEVEL),
        NOISE => (source::NOISE, params::NOISE + hiss::ON, params::NOISE + hiss::LEVEL),
        OSC..SUB => {
            let n = usize::from(of - OSC);
            (source::OSC + n, osc(n, knob::ON), osc(n, knob::LEVEL))
        }
        _ => return None,
    })
}

impl Instrument for Table<'_> {
    fn sketch(&self, desk: &Desk<'_, '_>) -> Sketch {
        graph::sketch(|id| desk.value(id))
    }

    fn sources(&self) -> &[u8] {
        &[OSC, OSC + 1, OSC + 2, SUB, NOISE]
    }

    fn heard(&self, desk: &Desk<'_, '_>, of: u8) -> bool {
        sound(of).is_some_and(|(_, switch, level)| {
            desk.is_on(switch) && (desk.reads(level).0 > 0.0 || self.0.moves(level))
        })
    }

    fn tint(&self, of: u8) -> Color32 {
        note_graph::tint(match of {
            FILTER_1 => Some(source::FILTER),
            FILTER_2 => Some(source::FILTER + 1),
            _ => sound(of).map(|s| s.0),
        })
    }

    fn says(&self, desk: &Desk<'_, '_>, of: u8) -> String {
        let text = match of {
            FILTER_1 | FILTER_2 => {
                let n = usize::from(of - FILTER_1);
                match desk.value(filter(n, side::KIND)) >= 0.5 {
                    true => "The synth's own filter, as it is set on the first page",
                    false => "It is off: what comes in goes out. Pick a kind on the first page",
                }
            }
            AMP => {
                "As loud as the note is: its envelope, its velocity and where it stands. \
                 What comes after it rings on when the note is over"
            }
            OUT => "All notes together, and then the effects at the end",
            _ => match sound(of).is_some_and(|s| !desk.is_on(s.1)) {
                true => "It is off: its switch is on the first page",
                false => "",
            },
        };
        text.into()
    }

    fn knobs(&self, desk: &Desk<'_, '_>, of: u8) -> Vec<Knob> {
        match of {
            FILTER_1 | FILTER_2 => {
                let n = usize::from(of - FILTER_1);
                if desk.value(filter(n, side::KIND)) < 0.5 {
                    return Vec::new();
                }
                vec![
                    (filter(n, side::CUTOFF), "cutoff", Unit::Hz),
                    (filter(n, side::RESONANCE), "peak", Unit::Percent),
                    (filter(n, side::DRIVE), "drive", Unit::Percent),
                ]
            }
            OUT => vec![(params::VOLUME, "volume", Unit::Db)],
            _ => {
                let level = sound(of).filter(|s| desk.is_on(s.1));
                level.map(|s| (s.2, "level", Unit::Percent)).into_iter().collect()
            }
        }
    }

    fn knob(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &mut Ui,
        rect: Rect,
        (id, name, unit): (u32, &str, Unit),
        say: Option<&dyn Fn(f32) -> String>,
    ) -> Response {
        match say {
            Some(say) => self.0.knob_saying(desk, ui, rect, id, name, unit, say),
            None => self.0.knob(desk, ui, rect, id, name, unit),
        }
    }

    fn let_go(&self, desk: &Desk<'_, '_>, gone: &[bool; FX]) -> Vec<(u32, f32)> {
        note_graph::emptied(desk, board(), &graph::SHAPE, gone)
    }
}
