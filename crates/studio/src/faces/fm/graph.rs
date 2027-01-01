//! **The graph inside a note**: what is this synthesiser's own of it. The picture is
//! [`note_graph`]'s, and the matrix is not in it: a box is what is heard of an
//! operator, whoever pushes that.

use applause_session::fm::graph::{self, Plan, Sketch, FILTER, FX, OP, OUT};
use applause_session::fm::params::{self, knob, op};
use applause_session::fm::{board, source};
use egui::{Color32, Rect, Response, Ui};

use super::super::desk::{Desk, Unit};
use super::super::note_graph::{self, Instrument, Knob};
use super::super::wires::Wires;

pub struct Matrix<'a>(pub &'a Wires<'a>);

pub fn plan(desk: &Desk<'_, '_>) -> Plan {
    graph::plan(|id| desk.value(id))
}

/// Which operator a box is.
pub fn operator(of: u8) -> Option<usize> {
    (OP..FILTER).contains(&of).then(|| usize::from(of - OP))
}

impl Instrument for Matrix<'_> {
    fn sketch(&self, desk: &Desk<'_, '_>) -> Sketch {
        graph::sketch(|id| desk.value(id))
    }

    fn sources(&self) -> &[u8] {
        &[OP, OP + 1, OP + 2, OP + 3, OP + 4, OP + 5, OP + 6, OP + 7]
    }

    fn heard(&self, desk: &Desk<'_, '_>, of: u8) -> bool {
        operator(of).is_some_and(|n| {
            let output = op(n, knob::OUTPUT);
            desk.is_on(op(n, knob::ON)) && (desk.reads(output).0 > 0.0 || self.0.moves(output))
        })
    }

    fn tint(&self, of: u8) -> Color32 {
        note_graph::tint(match of {
            FILTER => Some(source::FILTER),
            _ => operator(of).map(|n| source::OP + n),
        })
    }

    fn says(&self, desk: &Desk<'_, '_>, of: u8) -> String {
        match (of, operator(of)) {
            (_, Some(n)) if !desk.is_on(op(n, knob::ON)) => "It is off: switch it on in the matrix",
            (_, Some(_)) => "What is heard of it. What it does to the others stays in the matrix",
            (FILTER, _) if desk.value(params::FILTER) < 0.5 => {
                "It is off: what comes in goes out. Pick a kind under the matrix"
            }
            (FILTER, _) => "The synth's own filter, with its drive",
            (OUT, _) => "All notes together. An effect rings on when its note is over",
            _ => "",
        }
        .into()
    }

    fn knobs(&self, desk: &Desk<'_, '_>, of: u8) -> Vec<Knob> {
        match (of, operator(of)) {
            (_, Some(n)) if desk.is_on(op(n, knob::ON)) => {
                vec![(op(n, knob::OUTPUT), "output", Unit::Percent)]
            }
            (FILTER, _) if desk.value(params::FILTER) >= 0.5 => vec![
                (params::CUTOFF, "cutoff", Unit::Hz),
                (params::RESONANCE, "peak", Unit::Plain),
                (params::DRIVE, "drive", Unit::Percent),
            ],
            (OUT, _) => vec![(params::VOLUME, "volume", Unit::Db)],
            _ => Vec::new(),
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
