//! **The keys that choose how it is played**, which are on the keyboard every
//! instrument's window has: what each is for, which was pressed last, and which
//! notes there are to play above them.

use applause_session::strings::params::{param as p, Hands, Values};
use applause_session::strings::ways::{kinds, switches, WAYS};
use egui::Ui;

use super::picture::Moving;
use super::{accent, WIDTH};
use crate::clavier::{self, Legend, Means};
use crate::faces::desk::Desk;
use crate::faces::ways;

/// The lowest and the highest note there are on it.
fn range(v: &Values) -> (u8, u8) {
    match v.hands() {
        Hands::Neck => {
            let top = v.strings().played().iter().fold(0.0f32, |a, b| a.max(*b));
            (v.lowest(), (top + v.get(p::FRETS)).min(127.0) as u8)
        }
        _ => (v.get(p::LOWEST) as u8, v.get(p::HIGHEST) as u8),
    }
}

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
    let mut keys: Vec<Means> = switches(v)
        .map(|(key, n, way)| Means {
            key,
            word: way.word,
            says: way.says,
            on: Some(n) == chosen,
        })
        .collect();
    // The keys that are strokes of the hand that strums, if it is played so.
    if v.get(p::HAND) > 2.5 && super::strum::can(v) {
        let from = v.get(p::HAND_KEYS) as u8;
        let strokes = applause_session::strings::strum::KEYS.iter();
        keys.extend(strokes.filter(|k| from.checked_add(k.0).is_some_and(|k| k < 128)).map(
            |k| Means {
                key: from + k.0,
                word: k.2,
                says: k.3,
                on: false,
            },
        ));
    }
    Legend {
        keys,
        range: range(v),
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
