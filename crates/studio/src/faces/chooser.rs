//! **Which sound this is**: the box at the top of a window that lists the
//! sounds there are, the one before and the one after. The sounds somebody has
//! saved stand first in the list, before the ones that come with it.

use applause_model::plugin::PluginRef;
use egui::{RichText, Ui};

use super::controls::NAME;
use super::desk::Desk;
use crate::intent::{Intent, Preset};

/// The heading the saved ones are under.
pub const YOURS: &str = "Yours";

/// What comes with it, and how it is listed.
pub struct Listed<'a> {
    /// What one is called: a sound, an instrument.
    pub what: &'static str,
    /// The families, in the order they are listed.
    pub order: &'a [&'a str],
    /// Of each its family and its name.
    pub all: &'a [(&'a str, &'a str)],
    /// The one it is exactly.
    pub now: Option<usize>,
    /// The one it is nearest to, where that is worked out.
    pub near: Option<usize>,
    /// What is written where it is none of them. Left out, it is the one it was
    /// before something was turned.
    pub said: Option<String>,
    /// How many rows a column has, and how large the box and its list are.
    pub deep: usize,
    pub width: f32,
    pub height: f32,
}

/// Draw it, and ask for the one that is picked.
pub fn row(desk: &mut Desk<'_, '_>, ui: &mut Ui, of: &Listed<'_>) {
    let kept = desk.yours();
    let own = kept.iter().map(|(name, _)| (YOURS, name.as_str()));
    // A saved one is instead of the one of that name that comes with it.
    let hidden = |name: &str| kept.iter().any(|(n, _)| n == name);
    let made = of.all.iter().copied().filter(|(_, name)| !hidden(name));
    let all: Vec<(&str, &str)> = own.chain(made).collect();
    let place = |name: &str| all.iter().position(|(_, n)| *n == name);
    let made = |k: Option<usize>| k.and_then(|k| place(of.all[k].1));
    let is = |k: usize| match kept.get(k) {
        Some((_, patch)) => super::presets::is(desk.instance, patch),
        None => made(of.now) == Some(k),
    };
    let was = desk.was.as_deref().and_then(place);
    // Two can be the same. It is the one that was picked.
    let mut each = was.into_iter().chain(0..kept.len()).chain(made(of.now));
    let now = each.find(|k| is(*k));
    let was = now.or(was);
    desk.was = was.map(|k| all[k].1.to_string());

    let changed = |k: usize| format!("{}, changed", all[k].1);
    let said = match (now, was, &of.said) {
        (Some(k), ..) => all[k].1.to_string(),
        _ if super::presets::untouched(desk.instance) && of.said.is_none() => "as it starts".into(),
        (None, Some(k), _) if k < kept.len() => changed(k),
        (None, _, Some(said)) => said.clone(),
        (None, Some(k), None) => changed(k),
        (None, None, None) => "your own".into(),
    };
    let at = now.or(made(of.near)).or(was);
    let count = all.len();
    let mut to = None;
    let id = desk.id_of("last");
    let last = format!("Last {}", of.what);
    if desk.press(ui, id, "<", &last, false).clicked() {
        to = Some(at.map_or(count - 1, |k| (k + count - 1) % count));
    }
    let list = egui::ComboBox::from_id_salt(desk.id_of(of.what))
        .selected_text(RichText::new(&said).size(NAME + 0.5))
        .width(of.width)
        .height(of.height)
        .truncate()
        .show_ui(ui, |ui| {
            let yours = (!kept.is_empty()).then_some(YOURS);
            let order: Vec<&str> = yours.into_iter().chain(of.order.iter().copied()).collect();
            to = super::families::pick(ui, of.deep, &order, &all, now).or(to);
        });
    super::retro::named(&list.response, &format!("Which {}", of.what), &said);
    let id = desk.id_of("next");
    let next = format!("Next {}", of.what);
    if desk.press(ui, id, ">", &next, false).clicked() {
        to = Some(at.map_or(0, |k| (k + 1) % count));
    }
    if let Some(k) = to {
        let name = all[k].1.to_string();
        desk.was = Some(name.clone());
        desk.out.push(Intent::Preset(Preset::Load(desk.instance.id, name)));
    }
}

/// The button that turns every knob there is a use for a little, by chance.
/// `varied` is its own, for it to be another sound each time.
pub fn another(desk: &mut Desk<'_, '_>, ui: &mut Ui, varied: &mut u32) {
    let id = desk.id_of("vary");
    let resp = desk.press(ui, id, "Vary", "Another sound like this one", false);
    let mut much = None;
    // It stays open, for another and another.
    let list = egui::Popup::menu(&resp);
    let list = list.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    list.show(|ui| {
        for (name, by) in [("A little", 0.2), ("More", 0.5), ("A lot", 1.0)] {
            if ui.button(name).clicked() {
                much = Some(by);
            }
        }
    });
    resp.on_hover_text(
        "Another sound like this one: in tune, as loud, and with the same things in it. Undo goes back to the one before",
    );
    let (Some(much), PluginRef::Builtin(of)) = (much, &desk.instance.plugin) else {
        return;
    };
    // Another each time, and nothing depends on which.
    let time = ui.input(|i| i.time).to_bits();
    let seed = varied.wrapping_add((time ^ time >> 32) as u32);
    *varied = seed.wrapping_mul(0x9e37_79b9) | 1;
    let state = desk.instance.state.as_deref();
    let at = |id: u32| desk.value(id);
    let sets = applause_session::another::another(*of, state, &at, much, *varied);
    desk.set(&sets);
}

/// The saved ones alone, at the top of a list that is drawn some other way.
pub fn yours(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let kept = desk.yours();
    if kept.is_empty() {
        return;
    }
    let dim = |text: &str| RichText::new(text).size(NAME).color(crate::theme::text_dim());
    ui.label(dim(YOURS));
    for (name, patch) in kept.iter() {
        let on = super::presets::is(desk.instance, patch);
        if ui.selectable_label(on, name).clicked() {
            let load = Preset::Load(desk.instance.id, name.clone());
            desk.out.push(Intent::Preset(load));
        }
    }
}
