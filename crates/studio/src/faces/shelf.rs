//! **The instruments on a shelf**: the box at the top of a window that lists
//! them, the one before and the one after, and which of them it is that the
//! parameters make, or made before somebody turned something.

use applause_session::ParamInfo;
use egui::{Align, Layout, RichText, Ui};

use super::controls::NAME;
use super::desk::Desk;
use crate::intent::{Intent, Preset};

/// An instrument by name, and what it sets.
pub type Set = (&'static str, Vec<(u32, f32)>);

/// All of them.
pub struct Shelf {
    /// The families, in the order they are listed.
    pub families: &'static [&'static str],
    /// Of each its family and its name.
    pub all: Vec<(&'static str, &'static str)>,
    /// Where every parameter stands for each.
    pub stands: Vec<Vec<f32>>,
    /// The parameters that do not make it another: how loud it is, and where.
    pub own: &'static [u32],
}

impl Shelf {
    /// What comes with a processor that lists it itself
    /// ([`applause_session::shelf`]); `params` is every parameter it has.
    pub fn of(
        presets: &'static [applause_session::shelf::Preset],
        families: &'static [&'static str],
        params: &[ParamInfo],
        own: &'static [u32],
    ) -> Self {
        let last = params.iter().map(|p| p.id as usize + 1).max().unwrap_or(0);
        let mut rest = vec![0.0; last];
        for p in params {
            rest[p.id as usize] = p.default;
        }
        let stand = |p: &applause_session::shelf::Preset| {
            let mut stand = rest.clone();
            for (id, v) in &p.sets {
                stand[*id as usize] = *v;
            }
            stand
        };
        Shelf {
            families,
            all: presets.iter().map(|p| (p.family, p.name)).collect(),
            stands: presets.iter().map(stand).collect(),
            own,
        }
    }

    /// The one with the fewest numbers that are other than in `now`, and
    /// whether there are any.
    pub fn nearest(&self, now: impl Fn(u32) -> f32) -> (usize, bool) {
        let count = self.stands.first().map_or(0, Vec::len) as u32;
        let ids = (0..count).filter(|id| !self.own.contains(id));
        let now: Vec<(usize, f32)> = ids.map(|id| (id as usize, now(id))).collect();
        let mut best = (0, usize::MAX);
        for (n, like) in self.stands.iter().enumerate() {
            let other = |(id, v): &&(usize, f32)| (v - like[*id]).abs() > 1e-4 * like[*id].abs();
            let off = now.iter().filter(other).count();
            if off < best.1 {
                best = (n, off);
            }
        }
        (best.0, best.1 > 0)
    }

    /// Which it is, the one before, the one after, and all of them in a list.
    pub fn row(&self, desk: &mut Desk<'_, '_>, ui: &mut Ui, now: impl Fn(u32) -> f32) {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let (now, changed) = self.nearest(now);
            let count = self.all.len();
            let mut to = None;
            let last = desk.id_of("last");
            if desk
                .press(ui, last, "<", "Last instrument", false)
                .clicked()
            {
                to = Some((now + count - 1) % count);
            }
            let name = self.all[now].1;
            let said = match changed {
                true => format!("{name}, changed"),
                false => name.into(),
            };
            let list = egui::ComboBox::from_id_salt(desk.id_of("instrument"))
                .selected_text(RichText::new(&said).size(NAME + 0.5))
                .width(210.0)
                .height(520.0)
                .show_ui(ui, |ui| {
                    let at = (!changed).then_some(now);
                    to = super::families::pick(ui, 25, self.families, &self.all, at).or(to);
                });
            super::retro::named(&list.response, "Which instrument", &said);
            let next = desk.id_of("next");
            if desk
                .press(ui, next, ">", "Next instrument", false)
                .clicked()
            {
                to = Some((now + 1) % count);
            }
            if let Some(n) = to {
                let name = self.all[n].1.into();
                desk.out
                    .push(Intent::Preset(Preset::Load(desk.instance.id, name)));
            }
        });
    }
}
