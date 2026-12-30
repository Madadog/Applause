//! **The keys that choose how it is played**, which are on the keyboard every
//! instrument's window has: what each is for, which was pressed last, and which
//! notes there are to play beside them.

use applause_session::winds::params::{param as p, Values};
use applause_session::winds::ways::{kinds, switches, WAYS};
use egui::Ui;

use super::picture::Moving;
use super::{accent, WIDTH};
use crate::clavier::{self, Legend, Means};
use crate::faces::desk::Desk;
use crate::faces::ways;

fn chosen(v: &Values, moving: &Moving) -> usize {
    moving.way.unwrap_or(v.get(p::WAY) as usize)
}

/// Tell the keyboard what its keys mean.
pub fn tell(desk: &Desk<'_, '_>, ui: &Ui, v: &Values, moving: &Moving) {
    clavier::explain(ui.ctx(), desk.instance.id, legend(v, Some(chosen(v, moving))));
}

/// The same for somebody who has only what a document says of the instrument,
/// and does not know which was pressed last.
pub fn legend_for(params: &[(u32, f64)]) -> Legend {
    let mut v = Values::default();
    for &(id, x) in params {
        v.set(id, x as f32);
    }
    legend(&v, None)
}

fn legend(v: &Values, chosen: Option<usize>) -> Legend {
    let means = |(key, n, way): (u8, usize, &applause_session::winds::Way)| Means {
        key,
        word: way.word,
        says: way.says,
        on: Some(n) == chosen,
    };
    Legend {
        keys: switches(v).map(means).collect(),
        range: v.range(),
        colour: accent(),
    }
}

/// Say in a line how it is played now.
pub fn show(ui: &mut Ui, v: &Values, moving: &Moving) {
    let n = chosen(v, moving);
    let now = WAYS.get(n).map(|w| (n, w.word, w.says));
    let (on, any) = (v.get(p::SWITCHES) > 0.5, switches(v).next().is_some());
    ways::said(ui, WIDTH - 16.0, now, on, any);
}

/// Every way there is of playing this instrument, to choose from.
pub fn ways(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values, moving: &Moving) {
    let kinds = kinds(v);
    let all = WAYS.iter().enumerate();
    let all = all.filter(|(_, w)| w.kinds.meets(kinds));
    let all = all.map(|(n, w)| (n, w.word, w.says));
    ways::show(desk, ui, WIDTH - 20.0, p::WAY, all, chosen(v, moving));
}
