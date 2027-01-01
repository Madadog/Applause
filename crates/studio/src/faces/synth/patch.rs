//! **The graph inside a note, and its short form**: what is PolySynth's own of it.
//! The picture is [`note_graph`]'s.
//!
//! [`strip`] is a row on the first page for what is done most: a sound sent past the
//! filter, and an effect before the filter, after it or after the amplifier. It is
//! drawn from the same knobs, so what one does the other shows.

use applause_session::synth::graph::{
    self, fx, fx_of, Kind, Plan, Sketch, AMP, FILTER, FX, NOISE, OSC_1, OSC_2, OUT, RING, SUB,
};
use applause_session::synth::matrix::{Dest, Source};
use applause_session::synth::param as p;
use applause_session::ParamInfo;
use egui::{pos2, vec2, Align2, Color32, Rect, Response, Ui};

use super::super::controls::small;
use super::super::desk::{Desk, Unit};
use super::super::note_graph::{commit, key, kinds, title, Instrument, Knob};
use super::cords::{self, Cords};
use super::EDGE;
use crate::{a11y, theme};

/// How high the row is.
pub const STRIP: f32 = 22.0;

/// The level of something that makes a sound, and its name where there is
/// little room.
const SOUNDS: [(u8, u32, &str, Dest); 5] = [
    (OSC_1, p::OSC_LEVEL, "osc 1", Dest::Level),
    (OSC_2, p::OSC_LEVEL_2, "osc 2", Dest::Level2),
    (SUB, p::SUB_LEVEL, "sub", Dest::Sub),
    (NOISE, p::NOISE, "noise", Dest::Noise),
    (RING, p::RING, "ring", Dest::Ring),
];

/// PolySynth, and what moves what in it.
pub struct Poly<'a>(pub &'a Cords);

/// What a knob in the picture is moved as.
fn moved(id: u32) -> Option<Dest> {
    let of = |n: usize| (id == p::fx_knob(n, 0), id == p::fx_knob(n, 3));
    for n in 0..FX {
        match of(n) {
            (true, _) => return Some(Dest::FX[n]),
            (_, true) => return Some(Dest::MIX[n]),
            _ => {}
        }
    }
    let sounds = SOUNDS.map(|(_, level, _, to)| (level, to));
    let rest = [
        (p::CUTOFF, Dest::Cutoff),
        (p::RESONANCE, Dest::Resonance),
        (p::DRIVE, Dest::Drive),
        (p::LEVEL, Dest::Volume),
    ];
    let mut all = sounds.into_iter().chain(rest);
    all.find(|k| k.0 == id).map(|k| k.1)
}

impl Instrument for Poly<'_> {
    fn sketch(&self, desk: &Desk<'_, '_>) -> Sketch {
        graph::sketch(|id| desk.value(id))
    }

    fn sources(&self) -> &[u8] {
        &[OSC_1, OSC_2, RING, SUB, NOISE]
    }

    fn heard(&self, desk: &Desk<'_, '_>, of: u8) -> bool {
        let of = SOUNDS.iter().find(|s| s.0 == of);
        of.is_some_and(|(_, level, _, to)| {
            desk.reads(*level).0 > 0.0 || self.0.on(*to).next().is_some()
        })
    }

    fn tint(&self, of: u8) -> Color32 {
        let from = match of {
            OSC_1 => Source::Osc1,
            OSC_2 => Source::Osc2,
            SUB => Source::Sub,
            NOISE => Source::Noise,
            _ => return theme::text_dim(),
        };
        cords::colour(from)
    }

    fn says(&self, _: &Desk<'_, '_>, of: u8) -> String {
        match of {
            FILTER => "The synth's own filter, with its drive and its low cut",
            AMP => {
                "As loud as the note is: its envelope, its velocity and where it stands. \
                 What comes after it rings on when the note is over"
            }
            OUT => "All notes together, and then the chorus",
            _ => "",
        }
        .into()
    }

    fn knobs(&self, _: &Desk<'_, '_>, of: u8) -> Vec<Knob> {
        match of {
            FILTER => vec![
                (p::CUTOFF, "cutoff", Unit::Hz),
                (p::RESONANCE, "peak", Unit::Plain),
                (p::DRIVE, "drive", Unit::Percent),
            ],
            OUT => vec![(p::LEVEL, "level", Unit::Percent)],
            _ => {
                let of = SOUNDS.iter().filter(|s| s.0 == of);
                of.map(|s| (s.1, "level", Unit::Percent)).collect()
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
        let say = |info: &ParamInfo, v: f32| say.map_or_else(|| unit.say(info, v), |say| say(v));
        match moved(id) {
            Some(to) => cords::knob_saying(desk, ui, rect, id, name, unit, &say, to, self.0),
            None => {
                let info = desk.info(id);
                desk.knob_saying(ui, rect, id, name, unit, &|v| say(info, v))
            }
        }
    }

    fn let_go(&self, desk: &Desk<'_, '_>, gone: &[bool; FX]) -> Vec<(u32, f32)> {
        let mut all = Vec::new();
        for n in 0..p::SLOTS {
            let from = Source::at(desk.value(p::source(n)));
            let to = Dest::at(desk.value(p::dest(n)));
            let of = |k: usize| gone[k] && (to == Dest::FX[k] || to == Dest::MIX[k]);
            if from != Source::Off && (0..FX).any(of) {
                all.extend([(p::source(n), 0.0), (p::dest(n), 0.0), (p::amount(n), 0.0)]);
            }
        }
        all
    }
}

/// What something that can be moved is called, an effect's knob by what the
/// effect is; nothing if there is no such effect.
pub fn called(desk: &Desk<'_, '_>, to: Dest) -> Option<String> {
    let of = |all: &[Dest; FX]| all.iter().position(|d| *d == to);
    let kinds = || std::array::from_fn(|n| Kind::at(desk.value(p::fx_kind(n))));
    let (n, mix) = match (of(&Dest::FX), of(&Dest::MIX)) {
        (Some(n), _) => (n, false),
        (_, Some(n)) => (n, true),
        _ => return Some(to.name().into()),
    };
    let kinds: [Kind; FX] = kinds();
    let knob = if mix { "mix" } else { kinds[n].knobs().0[0].name };
    (kinds[n] != Kind::None).then(|| format!("{} {knob}", title(&kinds, n)))
}

/// Where an effect can be put on the first page.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
    Before,
    After,
    Last,
}

impl Spot {
    const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Before, "before filter", "Effect before the filter"),
        (Self::After, "after filter", "Effect after the filter"),
        (Self::Last, "after amp", "Effect after the amp"),
    ];

    /// The effect that is there, if one is.
    fn holds(self, plan: &Plan) -> Option<usize> {
        let only = |to: u8| match plan.feeding(to) {
            [one] => fx_of(one.from),
            _ => None,
        };
        match self {
            Self::Before => only(FILTER),
            Self::Last => only(OUT),
            Self::After => {
                let mut from = plan.feeds().iter().filter(|f| f.from == FILTER);
                let first = from.next().filter(|_| from.next().is_none())?;
                fx_of(first.to).filter(|_| !plan.is_after(first.to))
            }
        }
    }

    fn put(self, s: &mut Sketch, kind: Kind) -> Option<usize> {
        match self {
            Self::Before => s.insert_before(FILTER, kind),
            Self::Last => s.insert_before(OUT, kind),
            Self::After => {
                let plan = s.plan();
                let on = plan.feeds().iter().find(|f| f.from == FILTER)?;
                s.insert(*on, kind)
            }
        }
    }
}

/// The row under the filter: what goes past it, and an effect in each of three
/// places.
pub fn strip(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, cords: &Cords) {
    let of_whom = Poly(cords);
    let mut drawn = of_whom.sketch(desk);
    let plan = drawn.plan();
    let quiet = |ui: &Ui, x: f32, text: &str| {
        let at = pos2(x, rect.center().y);
        small(ui.painter(), at, Align2::LEFT_CENTER, text, theme::text_dim());
    };
    let mut x = rect.min.x + EDGE;
    quiet(ui, x, "Past the filter");
    x += 78.0;
    let gate = match Spot::Before.holds(&plan) {
        Some(n) => fx(n),
        None => FILTER,
    };
    for (of, _, name, _) in SOUNDS {
        let goes = |to: u8| plan.feeds().iter().any(|f| f.from == of && f.to == to);
        let past = !goes(gate) && !goes(FILTER);
        let at = Rect::from_min_size(pos2(x, rect.min.y + 3.0), vec2(38.0, 16.0));
        let id = desk.id_of(("past", of));
        let resp = key(ui, desk, at, id, name, past);
        let whole = graph::SHAPE.names[of as usize];
        a11y::toggle(&resp, format!("{whole} past the filter"), past);
        if resp.clicked() {
            drawn.send(of, if past { gate } else { AMP });
            drawn.tidy();
        }
        resp.on_hover_text(format!("Whether {whole} leaves the filter out"));
        x += 41.0;
    }
    x += 12.0;
    let wide = (rect.max.x - x) / 3.0;
    for (spot, name, whole) in Spot::ALL {
        let holds = spot.holds(&plan);
        let words = match spot {
            Spot::Last => 54.0,
            Spot::After => 60.0,
            Spot::Before => 68.0,
        };
        quiet(ui, x, name);
        let at = Rect::from_min_size(pos2(x + words, rect.min.y + 3.0), vec2(62.0, 16.0));
        let says = holds.map_or("+", |n| plan.kinds[n].name());
        let id = desk.id_of(("spot", name));
        let resp = key(ui, desk, at, id, says, holds.is_some());
        a11y::button(&resp, whole);
        egui::Popup::menu(&resp).show(|ui| {
            let now = holds.map_or(Kind::None, |n| plan.kinds[n]);
            if let Some(kind) = kinds(ui, now) {
                match holds {
                    Some(n) => drawn.pick(n, kind),
                    None => drop(spot.put(&mut drawn, kind)),
                }
            }
            if let Some(n) = holds {
                ui.separator();
                if ui.button("Take it out").clicked() {
                    drawn.remove(n);
                    ui.close();
                }
            }
        });
        resp.on_hover_text("An effect that every note goes through by itself");
        if let Some(n) = holds {
            let kind = plan.kinds[n];
            let left = at.max.x + 4.0;
            let field = Rect::from_min_max(pos2(left, at.min.y), pos2(x + wide - 6.0, at.max.y));
            let say = move |_: &ParamInfo, v: f32| kind.say(0, v);
            let knob = p::fx_knob(n, 0);
            desk.field_at(ui, field, knob, "", &say, Unit::Percent)
                .on_hover_text(kind.knobs().0[0].about);
            cords::under(desk, ui, field, Dest::FX[n], cords);
        }
        x += wide;
    }
    commit(desk, &drawn, &of_whom);
}
