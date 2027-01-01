//! **What is under the picture**: what is picked in it and where that is
//! played, what those zones have in common, and the sound of all of them, with
//! what moves by itself and how it is played.
//!
//! What does nothing as things are set is not there: a filter that is off has no
//! knobs, what is not looped no crossfade, and a group that has no envelope of
//! its own none to turn. What is counted or set once is a small number, so that
//! the knobs are the ones a hand goes to.

use applause_model::document::Command;
use applause_model::plugin::PluginCommand;
use applause_session::sampler::filter::Kind;
use applause_session::sampler::kernel::Care;
use applause_session::sampler::map::{Group, Looped, Map, Shape, Shown, Sieve, Zone};
use applause_session::sampler::matrix::Source;
use applause_session::sampler::params::{param as p, NOTE};
use applause_session::sampler::synth::watch as told;
use applause_session::ParamInfo;
use egui::{pos2, vec2, Align, Align2, Rect, RichText, Sense, Ui, UiBuilder};

use super::dial::{self, Look, Turned};
use super::{book, pictures, State};
use crate::faces::controls::{small, NAME};
use crate::faces::desk::{Desk, Unit};
use crate::faces::places::*;
use crate::faces::signal::Live;
use crate::faces::synth::pictures::lfo;
use crate::faces::wires::Wires;
use crate::intent::Intent;
use crate::theme;

/// How high a page is that is no more than what is picked: three lines.
pub const PICKED: f32 = 96.0;
/// And the two rows of the sound of it all.
pub const SHAPED: f32 = 178.0;
pub const PLAYED: f32 = 90.0;
/// And the line under them about how long it lasts.
pub const TIMED: f32 = 28.0;

/// The `k`th line of small things in a box.
pub fn line(inner: Rect, k: usize) -> Rect {
    let min = inner.min + vec2(0.0, 2.0 + k as f32 * 22.0);
    Rect::from_min_size(min, vec2(inner.width(), 18.0))
}

/// Room in a line for a small number.
pub fn number(ui: &mut Ui, wide: f32) -> Rect {
    ui.allocate_exact_size(vec2(wide, 17.0), Sense::hover()).0
}

/// A few words in a line.
pub fn words(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(NAME).color(theme::text_dim()));
}

/// What a page says in place of its settings when there is nothing to set.
fn nothing_picked(ui: &Ui, rect: Rect, shown: Shown) {
    let inner = panel(ui, rect, "");
    let said = match shown {
        Shown::Pads => "Pick a pad to set what is on it",
        Shown::Slices => "Pick a piece to set how it is played",
        _ => "Pick a zone to set what is on it. With Shift, several at once",
    };
    let at = pos2(inner.center().x, rect.center().y);
    let ink = theme::text_dim();
    small(ui.painter(), at, Align2::CENTER_CENTER, said, ink);
}

/// Of the zones that are picked.
struct Of<'a> {
    state: &'a State,
}

impl Of<'_> {
    #[allow(clippy::too_many_arguments)]
    fn put(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &Ui,
        look: Look,
        info: ParamInfo,
        named: (&str, Unit),
        get: fn(&Zone) -> f32,
        put: fn(&mut Zone, f32),
    ) {
        dial::zones(desk, ui, self.state, look, info, named, get, put);
    }

    /// Yes or no, the same for all that are picked.
    fn switch(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &mut Ui,
        (text, name): (&str, &str),
        get: fn(&Zone) -> bool,
        put: fn(&mut Zone, bool),
    ) {
        let on = self.state.zone().is_some_and(get);
        let was = desk.dim;
        desk.dim |= self.state.zone().is_none();
        let id = desk.id_of(("zone switch", text));
        let resp = desk.press(ui, id, text, name, on).on_hover_text(name);
        if resp.clicked() {
            let map = (self.state.book).with(|m| self.state.each(m, |z| put(z, !on)));
            book::put(desk, &map);
        }
        desk.dim = was;
    }

    /// Which note it is of.
    fn pitch(&self, desk: &mut Desk<'_, '_>, ui: &mut Ui) {
        let root = Look::Field(number(ui, 58.0));
        self.put(
            desk,
            ui,
            root,
            ParamInfo::stepped(0, "root key", 0.0, 127.0, 60.0),
            ("root", Unit::Key),
            |z| z.root.into(),
            |z, v| z.root = v as u8,
        );
        let fine = Look::Field(number(ui, 62.0));
        self.put(
            desk,
            ui,
            fine,
            ParamInfo::new(0, "fine tune", -100.0, 100.0, 0.0),
            ("fine", Unit::Cents),
            |z| z.tune,
            |z, v| z.tune = v,
        );
        self.switch(
            desk,
            ui,
            (
                "Follows key",
                "The pitch goes with the key; without, it is a drum's",
            ),
            |z| z.follow != 0.0,
            |z, on| z.follow = if on { 100.0 } else { 0.0 },
        );
    }

    /// How it goes round, and how one time runs into the next.
    fn looped(&self, desk: &mut Desk<'_, '_>, ui: &mut Ui) {
        let now = self.state.zone().map_or(Looped::Off, |z| z.looped);
        let at = Looped::ALL.iter().position(|l| *l == now).unwrap_or(0);
        let named = ("loop", "how it goes round");
        if let Some(n) = pick(desk, ui, named, 92.0, &Looped::NAMES, at) {
            let to = Looped::ALL[n];
            let map = self.state.book.with(|m| {
                self.state.each(m, |z| {
                    z.looped = to;
                    // What goes round is not played to its end by itself.
                    z.whole &= to == Looped::Off;
                })
            });
            book::put(desk, &map);
        }
        let zone = self.state.zone();
        let most = zone.map_or(0, |z| z.most_cross(self.frames()));
        let look = Look::Field(number(ui, 84.0));
        if most == 0 {
            return;
        }
        let info = ParamInfo::new(0, "crossfade of the loop", 0.0, 1.0, 0.0);
        let id = desk.id_of("cross");
        let now = zone.map_or(0.0, |z| z.cross.min(most) as f32 / most as f32);
        let ms = 1000.0 * now * most as f32 / self.rate() as f32;
        let named = ("crossfade", Unit::Percent);
        let (resp, turned) = dial::dial(desk, ui, id, look, &info, named, now);
        let resp = resp.on_hover_text(format!(
            "How long the end of the loop runs into its beginning: {ms:.1} ms"
        ));
        if let Turned::To(v) | Turned::Notch(v) | Turned::Set(v) = turned {
            let map = self
                .state
                .book
                .with(|m| self.state.each(m, |z| z.cross = (v * most as f32) as u64));
            dial::give(desk, ui, &resp, id, turned, &map);
        }
    }

    /// Which way it is played, and how far.
    fn ways(&self, desk: &mut Desk<'_, '_>, ui: &mut Ui) {
        let said = ("Backwards", "Play it from its end to its start");
        self.switch(desk, ui, said, |z| z.back, |z, on| z.back = on);
        self.switch(
            desk,
            ui,
            (
                "One shot",
                "Play it to its end, however short the key is held",
            ),
            |z| z.whole,
            |z, on| {
                z.whole = on;
                if on {
                    z.looped = Looped::Off;
                }
            },
        );
    }

    fn rate(&self) -> u32 {
        let info = self.state.zone().map(|z| self.state.book.info(z.sound));
        info.map_or(48_000, |i| i.rate.max(1))
    }

    fn frames(&self) -> u64 {
        let info = self.state.zone().map(|z| self.state.book.info(z.sound));
        info.map_or(0, |i| i.frames)
    }

    /// The recording of what is picked, and how loud it is.
    fn sample(&self, desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, title: &str) {
        let inner = panel(ui, rect, title);
        row(ui, line(inner, 0), Align::Min, |ui| self.pitch(desk, ui));
        row(ui, line(inner, 1), Align::Min, |ui| self.looped(desk, ui));
        row(ui, line(inner, 2), Align::Min, |ui| {
            self.ways(desk, ui);
            self.switch(
                desk,
                ui,
                (
                    "On release",
                    "Play it when the key comes up, and not when it goes down",
                ),
                |z| z.on_release,
                |z, on| z.on_release = on,
            );
        });
        let knobs = inner.with_min_x(inner.max.x - 2.0 * CELL.x);
        self.put(
            desk,
            ui,
            Look::Knob(cell(knobs, 0, 2)),
            ParamInfo::new(0, "gain of the zone", -48.0, 24.0, 0.0),
            ("gain", Unit::Db),
            |z| z.gain,
            |z, v| z.gain = v,
        );
        self.put(
            desk,
            ui,
            Look::Knob(cell(knobs, 1, 2)),
            ParamInfo::new(0, "pan of the zone", -100.0, 100.0, 0.0),
            ("pan", Unit::Side),
            |z| z.pan * 100.0,
            |z, v| z.pan = v / 100.0,
        );
    }
}

/// One of some names, from a list, with its own name before it. Not a
/// parameter's.
fn pick(
    desk: &Desk<'_, '_>,
    ui: &mut Ui,
    (name, long): (&str, &str),
    width: f32,
    names: &[&str],
    now: usize,
) -> Option<usize> {
    let mut to = None;
    if !name.is_empty() {
        words(ui, name);
    }
    ui.add_enabled_ui(!desk.dim, |ui| {
        ui.spacing_mut().interact_size.y = 17.0;
        ui.spacing_mut().button_padding.y = 0.0;
        let list = egui::ComboBox::from_id_salt(desk.id_of(("pick", long)))
            .selected_text(RichText::new(names[now]).size(10.5))
            .width(width)
            .show_ui(ui, |ui| {
                for (n, name) in names.iter().enumerate() {
                    if ui.selectable_label(n == now, *name).clicked() && n != now {
                        to = Some(n);
                    }
                }
            });
        crate::faces::retro::named(&list.response, long, names[now]);
    });
    to
}

/// Everything there is to one sample that fills the whole of it, in the row
/// over its picture.
pub fn one_sample(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &State) {
    let of = Of { state };
    ui.spacing_mut().item_spacing.x = 4.0;
    of.pitch(desk, ui);
    ui.add_space(6.0);
    of.looped(desk, ui);
    ui.add_space(2.0);
    of.ways(desk, ui);
}

/// What is picked: where it is on the keys, and what is played there.
pub fn zone(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, state: &mut State) {
    let shown = state.book.map.shown;
    let [left, right] = split(rect, [388.0, 0.0]);
    let there = state.zone().is_some();
    if shown == Shown::Slices {
        super::slices::ways(desk, ui, left, state);
        match there {
            true => Of { state }.sample(desk, ui, right, "The picked piece"),
            false => nothing_picked(ui, right, shown),
        }
        return;
    }
    if !there {
        nothing_picked(ui, rect, shown);
        return;
    }
    let of = Of { state };
    where_it_is(desk, ui, left, &of);
    of.sample(desk, ui, right, "Sample");
}

/// For which keys, how hard they are struck, and in turn with which others: a
/// line for each.
fn where_it_is(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, of: &Of<'_>) {
    const NAMES: f32 = 72.0;
    const WIDE: f32 = 70.0;
    let inner = panel(ui, rect, "Plays for");
    let place = |row: usize, k: usize| {
        let line = line(inner, row);
        let x = line.min.x + NAMES + k as f32 * (WIDE + 6.0);
        Rect::from_min_size(pos2(x, line.min.y), vec2(WIDE, 17.0))
    };
    let ink = theme::text_dim();
    for (k, name) in ["from", "to", "fades in over", "fades out over"]
        .into_iter()
        .enumerate()
    {
        let at = pos2(place(0, k).center().x, rect.min.y + 0.5 * TITLE + 1.0);
        small(ui.painter(), at, Align2::CENTER_CENTER, name, ink);
    }
    for (k, name) in ["Keys", "Velocity", "Round robin"].into_iter().enumerate() {
        let at = line(inner, k).left_center() + vec2(0.0, -0.5);
        small(ui.painter(), at, Align2::LEFT_CENTER, name, theme::text());
    }
    let mut put = |look, info, named, get: fn(&Zone) -> f32, put: fn(&mut Zone, f32)| {
        of.put(desk, ui, Look::Field(look), info, named, get, put);
    };
    let key = |name, rest| ParamInfo::stepped(0, name, 0.0, 127.0, rest);
    let over = |name| ParamInfo::stepped(0, name, 0.0, 64.0, 0.0);
    let (note, plain) = (("", Unit::Key), ("", Unit::Plain));
    put(
        place(0, 0),
        key("lowest key", 0.0),
        note,
        |z| z.low.into(),
        |z, v| z.low = (v as u8).min(z.high),
    );
    put(
        place(0, 1),
        key("highest key", 127.0),
        note,
        |z| z.high.into(),
        |z, v| z.high = (v as u8).max(z.low),
    );
    put(
        place(0, 2),
        over("keys at the bottom"),
        plain,
        |z| z.fade[0].into(),
        |z, v| z.fade[0] = v as u8,
    );
    put(
        place(0, 3),
        over("keys at the top"),
        plain,
        |z| z.fade[1].into(),
        |z, v| z.fade[1] = v as u8,
    );
    put(
        place(1, 0),
        key("softest", 0.0),
        plain,
        |z| z.soft.into(),
        |z, v| z.soft = (v as u8).min(z.hard),
    );
    put(
        place(1, 1),
        key("hardest", 127.0),
        plain,
        |z| z.hard.into(),
        |z, v| z.hard = (v as u8).max(z.soft),
    );
    put(
        place(1, 2),
        over("velocities at the bottom"),
        plain,
        |z| z.vel_fade[0].into(),
        |z, v| z.vel_fade[0] = v as u8,
    );
    put(
        place(1, 3),
        over("velocities at the top"),
        plain,
        |z| z.vel_fade[1].into(),
        |z, v| z.vel_fade[1] = v as u8,
    );
    // Which of how many, or by chance.
    let whole = |name| ParamInfo::stepped(0, name, 1.0, 16.0, 1.0);
    put(
        place(2, 0),
        whole("turn"),
        ("turn", Unit::Plain),
        |z| z.turn[0].max(1).into(),
        |z, v| {
            z.turn = [v as u8, z.turn[1].max(v as u8).max(1)];
        },
    );
    put(
        place(2, 1),
        whole("of how many turns"),
        ("of", Unit::Plain),
        |z| z.turn[1].max(1).into(),
        |z, v| {
            z.turn = [z.turn[0].clamp(1, v as u8), v as u8];
        },
    );
    let part = |name| ParamInfo::new(0, name, 0.0, 1.0, 0.0);
    put(
        place(2, 2),
        part("chance from"),
        ("chance", Unit::Percent),
        |z| z.chance[0],
        |z, v| {
            z.chance[0] = v.min(z.chance[1]);
        },
    );
    put(
        place(2, 3),
        part("chance to"),
        ("to", Unit::Percent),
        |z| z.chance[1],
        |z, v| {
            z.chance[1] = v.max(z.chance[0]);
        },
    );
}

/// One number of the group that is picked.
#[allow(clippy::too_many_arguments)]
fn of_group(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    state: &State,
    look: Look,
    info: ParamInfo,
    named: (&str, Unit),
    now: f32,
    put: impl FnOnce(&mut Group, f32),
) {
    let id = desk.id_of(("group", info.name.clone()));
    let (resp, turned) = dial::dial(desk, ui, id, look, &info, named, now);
    if let Turned::To(v) | Turned::Notch(v) | Turned::Set(v) = turned {
        let n = state.zone().map_or(0, |z| z.group);
        let map = state.book.with(|m| put(m.group_mut(n), v));
        dial::give(desk, ui, &resp, id, turned, &map);
    }
}

/// What the picked zones' group does its own way.
pub fn group(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, state: &State) {
    let Some(n) = state.zone().map(|z| z.group) else {
        nothing_picked(ui, rect, state.book.map.shown);
        return;
    };
    let g = state.book.map.group(n);
    let [which, stops, shape, sieve] = split(rect, [172.0, 204.0, 292.0, 0.0]);

    let inner = panel(ui, which, "Group");
    let field = Rect::from_min_size(
        pos2(inner.max.x - 40.0, which.min.y + 4.0),
        vec2(40.0, 17.0),
    );
    Of { state }.put(
        desk,
        ui,
        Look::Field(field),
        ParamInfo::stepped(0, "group", 0.0, 63.0, 0.0),
        ("", Unit::Plain),
        |z| z.group.into(),
        |z, v| z.group = v as u8,
    );
    let gain = ParamInfo::new(0, "gain of the group", -48.0, 24.0, 0.0);
    let look = Look::Knob(cell(inner, 0, 2));
    let named = ("gain", Unit::Db);
    of_group(desk, ui, state, look, gain, named, g.gain, |g, v| {
        g.gain = v
    });
    // Where everything else has it, until it is turned.
    let rest = desk.value(p::TOUCH);
    let touch = ParamInfo::new(0, "velocity of the group", 0.0, 1.0, rest);
    let look = Look::Knob(cell(inner, 1, 2));
    let named = ("velocity", Unit::Percent);
    let now = g.touch.unwrap_or(rest);
    of_group(desk, ui, state, look, touch, named, now, |g, v| {
        g.touch = (v != rest).then_some(v)
    });

    chokes(desk, ui, stops, state, &g, n);
    own_shape(desk, ui, shape, state, g.shape, n);
    own_sieve(desk, ui, sieve, state, g.sieve, n);
}

/// Which notes stop which.
fn chokes(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, state: &State, g: &Group, n: u8) {
    let inner = panel(ui, rect, "Choke");
    row(ui, line(inner, 0), Align::Min, |ui| {
        let id = desk.id_of("one stops another");
        let on = g.choke > 0 && g.choke == g.choked_by;
        let said = "Each note of this group stops the last, as an open hat and a closed one do";
        let resp = desk.press(ui, id, "One at a time", said, on);
        if resp.on_hover_text(said).clicked() {
            change(desk, state, |m| {
                let free = (1..=32u8)
                    .find(|c| m.groups.iter().all(|g| g.choke != *c && g.choked_by != *c));
                let set = if on { 0 } else { free.unwrap_or(32) };
                let g = m.group_mut(n);
                (g.choke, g.choked_by) = (set, set);
            });
        }
        if g.choked_by > 0 {
            let id = desk.id_of("gently");
            let said = "Let it die as if its key came up, and not at once";
            let resp = desk.press(ui, id, "Gently", said, g.gently);
            if resp.on_hover_text(said).clicked() {
                change(desk, state, |m| m.group_mut(n).gently ^= true);
            }
        }
    });
    let set = |name| ParamInfo::stepped(0, name, 0.0, 32.0, 0.0);
    row(ui, line(inner, 1), Align::Min, |ui| {
        let look = Look::Field(number(ui, 62.0));
        let (info, named) = (set("choke set"), ("in set", Unit::Plain));
        let now = g.choke.into();
        of_group(desk, ui, state, look, info, named, now, |g, v| {
            g.choke = v as u8
        });
        let look = Look::Field(number(ui, 104.0));
        let (info, named) = (set("stopped by set"), ("stopped by set", Unit::Plain));
        let now = g.choked_by.into();
        of_group(desk, ui, state, look, info, named, now, |g, v| {
            g.choked_by = v as u8
        });
    });
    let at = line(inner, 2).left_center();
    let said = "A set is any number they share; 0 is none";
    let ink = theme::text_dim();
    small(ui.painter(), at, Align2::LEFT_CENTER, said, ink);
}

fn change(desk: &mut Desk<'_, '_>, state: &State, by: impl FnOnce(&mut Map)) {
    let map = state.book.with(by);
    book::put(desk, &map);
}

/// What a box says that has nothing of its own.
fn as_the_rest(ui: &Ui, inner: Rect) {
    let ink = theme::text_dim();
    let at = cell(inner, 0, 1).center() - vec2(0.0, 4.0);
    let said = "as on the Sound page";
    small(ui.painter(), at, Align2::CENTER_CENTER, said, ink);
}

fn own_shape(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    state: &State,
    shape: Option<Shape>,
    n: u8,
) {
    let inner = panel(ui, rect, "Loudness");
    title(ui, rect, Align::Max, |ui| {
        let id = desk.id_of("own envelope");
        let said = "This group gets loud and dies its own way";
        let resp = desk.press(ui, id, "Its own", said, shape.is_some());
        if resp.on_hover_text(said).clicked() {
            // It begins as what everything else does.
            let [attack, hold, decay, sustain, release] =
                [p::ATTACK, p::HOLD, p::DECAY, p::SUSTAIN, p::RELEASE].map(|k| desk.value(k));
            let new = Shape {
                delay: 0.0,
                attack,
                hold,
                decay,
                sustain,
                release,
            };
            change(desk, state, |m| {
                m.group_mut(n).shape = shape.is_none().then_some(new);
            });
        }
    });
    let Some(s) = shape else {
        as_the_rest(ui, inner);
        return;
    };
    let time = |name, min, max| ParamInfo::new(0, name, min, max, min).log();
    let len = Unit::Length;
    type Put = fn(&mut Shape, f32);
    let all: [(&str, f32, f32, f32, Put); 5] = [
        ("attack", 0.0005, 10.0, s.attack, |s, v| s.attack = v),
        ("hold", 0.0005, 10.0, s.hold, |s, v| s.hold = v),
        ("decay", 0.005, 30.0, s.decay, |s, v| s.decay = v),
        ("sustain", 0.0, 1.0, s.sustain, |s, v| s.sustain = v),
        ("release", 0.005, 30.0, s.release, |s, v| s.release = v),
    ];
    for (k, (name, min, max, now, put)) in all.into_iter().enumerate() {
        let long = format!("{name} of the group");
        let (info, unit) = match name {
            "sustain" => (ParamInfo::new(0, long, 0.0, 1.0, 1.0), Unit::Percent),
            _ => (time(long, min, max), len),
        };
        let now = now.max(info.min);
        let look = Look::Knob(cell(inner, k, 5));
        of_group(desk, ui, state, look, info, (name, unit), now, |g, v| {
            put(g.shape.get_or_insert_default(), v)
        });
    }
}

fn own_sieve(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    state: &State,
    sieve: Option<Sieve>,
    n: u8,
) {
    let inner = panel(ui, rect, "Filter");
    // "Off" here is the filter everything else goes through.
    let mut names = Kind::NAMES;
    names[0] = "As the rest";
    let now = sieve.map_or(0, |s| usize::from(s.kind).min(names.len() - 1));
    let mut to = None;
    title(ui, rect, Align::Max, |ui| {
        to = pick(desk, ui, ("", "filter of the group"), 78.0, &names, now);
    });
    if let Some(kind) = to {
        change(desk, state, |m| {
            let g = m.group_mut(n);
            let old = g.sieve.unwrap_or(Sieve {
                kind: 0,
                cutoff: 2_000.0,
                resonance: 0.0,
            });
            g.sieve = (kind > 0).then_some(Sieve {
                kind: kind as u8,
                ..old
            });
        });
    }
    let Some(s) = sieve else {
        as_the_rest(ui, inner);
        return;
    };
    let info = ParamInfo::new(0, "cutoff of the group", 20.0, 20_000.0, 2_000.0).log();
    let look = Look::Knob(cell(inner, 0, 2));
    let named = ("cutoff", Unit::Hz);
    of_group(desk, ui, state, look, info, named, s.cutoff, |g, v| {
        if let Some(s) = &mut g.sieve {
            s.cutoff = v;
        }
    });
    let info = ParamInfo::new(0, "resonance of the group", 0.0, 30.0, 0.0);
    let look = Look::Knob(cell(inner, 1, 2));
    let named = ("resonance", Unit::Span);
    of_group(desk, ui, state, look, info, named, s.resonance, |g, v| {
        if let Some(s) = &mut g.sieve {
            s.resonance = v;
        }
    });
}

/// The sound of all of it: the filter beside what moves by itself, and under
/// them its pitch, its level and how it is played.
pub fn sound(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &Live,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let half = (rect.width() - GAP) * 0.5;
    let high = Rect::from_min_size(rect.min, vec2(rect.width(), SHAPED));
    let [left, right] = split(high, [half, 0.0]);
    filter(desk, ui, left, live, now, state, wires);
    movers(desk, ui, right, now, state, wires);
    let low = pos2(rect.min.x, high.max.y + GAP);
    let low = Rect::from_min_size(low, vec2(rect.width(), PLAYED));
    let [left, right] = split(low, [half, 0.0]);
    level(desk, ui, left, wires);
    voices(desk, ui, right, wires);
    let last = pos2(rect.min.x, low.max.y + GAP);
    let last = Rect::from_min_size(last, vec2(rect.width(), TIMED));
    long(desk, ui, last, state, wires);
}

/// How long a recording lasts: as its pitch has it, or as it did, or in the song's time.
/// What is not a matter of that as it is set is not there.
fn long(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, state: &State, wires: &Wires<'_>) {
    const GOES: f32 = 0.0;
    const SONG: f32 = 2.0;
    panel(ui, rect, "");
    let inner = rect.shrink2(vec2(EDGE, 0.0));
    let (before, was) = (desk.out.len(), desk.value(p::LENGTH));
    row(ui, inner, Align::Min, |ui| {
        words(ui, "length");
        desk.pills(ui, p::LENGTH, &["Goes with the pitch", "Kept", "In time with the song"]);
        ui.add_space(8.0);
        let mut field = |ui: &mut Ui, wide, param, name, unit, about: &str| {
            let at = number(ui, wide);
            wires.field(desk, ui, at, param, name, unit).on_hover_text(about);
        };
        if was != GOES {
            let about = "How fast it goes by, whatever its pitch. At none it stands still";
            field(ui, 92.0, p::SPEED, "speed", Unit::Percent, about);
            let about = "How long the pieces are that it is laid out of: short for drums, \
                         long for what has low notes or many at once";
            field(ui, 92.0, p::GRAIN, "pieces", Unit::Seconds, about);
        }
        if was == SONG {
            let about = "The tempo it was recorded at, which the song's is measured by";
            field(ui, 124.0, p::RECORDED, "recorded BPM", Unit::Plain, about);
            let mine = !state.book.map.zones.is_empty();
            let about = "Have the tempo it was recorded at heard";
            if mine && desk.press(ui, desk.id_of("listen"), "Listen", about, false).clicked() {
                super::act(desk, IN_TIME);
            }
        }
    });
    // With the tempo never set, it is listened to first.
    let now = desk.out[before..].iter().any(|i| match i {
        Intent::Command(all) => all.iter().any(|c| sets(c, p::LENGTH, SONG)),
        _ => false,
    });
    let unset = desk.value(p::RECORDED) == desk.info(p::RECORDED).default;
    if now && unset && !state.book.map.zones.is_empty() {
        desk.out.truncate(before);
        super::act(desk, IN_TIME);
    }
}

/// Has the sampler hear what tempo its recording is at, and play it at the song's.
const IN_TIME: &str = "plugin.tempo-in-sampler";

/// Whether this sets `param` to `to`.
fn sets(command: &Command, param: u32, to: f32) -> bool {
    matches!(command, Command::Plugin(PluginCommand::SetParam { param: p, value, .. })
        if *p == param && *value == f64::from(to))
}

/// How many places for a knob there are in a row.
const ACROSS: usize = 8;

fn filter(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &Live,
    now: Option<&[f32]>,
    state: &State,
    wires: &Wires<'_>,
) {
    let inner = panel(ui, rect, "Filter");
    title(ui, rect, Align::Max, |ui| {
        list(desk, ui, p::FILTER, "", 104.0);
    });
    let on = desk.value(p::FILTER) >= 0.5;
    let picture = if on { over(inner) } else { inner };
    pictures::filter(desk, ui, picture, live, &state.top, now, wires);
    if !on {
        return;
    }
    divide(ui, inner, cell(inner, 2, 6).min.x);
    for (k, one) in [
        (p::CUTOFF, "cutoff", Unit::Hz, ""),
        (p::RESONANCE, "resonance", Unit::Span, ""),
        (
            p::ENV_CUTOFF,
            "envelope 2",
            Unit::Octaves,
            "How far the second envelope opens it",
        ),
        (
            p::TOUCH_CUTOFF,
            "velocity",
            Unit::Octaves,
            "How much less a soft note opens it",
        ),
        (
            p::KEY_CUTOFF,
            "keys",
            Unit::Percent,
            "How far it follows the keyboard",
        ),
    ]
    .iter()
    .enumerate()
    {
        knob(desk, ui, cell(inner, k, 6), one, wires);
    }
}

/// The tabs of what moves by itself.
const MADE: [usize; 4] = [
    Source::Amp as usize,
    Source::Envelope as usize,
    Source::Lfo1 as usize,
    Source::Lfo2 as usize,
];

/// The two envelopes and the two LFOs: a tab for each, and what the one that is
/// open is set with.
fn movers(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let inner = panel(ui, rect, "");
    let tabs = Rect::from_min_max(
        rect.min + vec2(EDGE, 3.0),
        pos2(rect.max.x - EDGE, rect.min.y + TITLE),
    );
    state.mover = wires.tabs(desk, ui, tabs, &MADE, state.mover.min(MADE.len() - 1));
    let picture = over(inner);
    let from = MADE[state.mover];
    if let Some(n) = state.mover.checked_sub(2) {
        let at = |what| p::lfo(n, what);
        lfo(
            desk,
            ui,
            picture,
            at(p::LFO_SHAPE),
            now.map(|r| r[told::SOURCES + from]),
        );
        let mut all = vec![(1.7, Item::List(at(p::LFO_TIME), "in time"))];
        let time = desk.value(at(p::LFO_TIME)) as usize;
        let mut rest = 5.3;
        if time == NOTE {
            all.push((1.4, Item::List(at(p::LFO_RATIO), "times the note")));
            rest -= 1.4;
        }
        if time == 0 || wires.moves(at(p::LFO_RATE)) {
            let about = "How often it goes round: from forty times a second it is a tone, and what it moves follows every bit of it";
            let rate = (at(p::LFO_RATE), "rate", Unit::Hz, about);
            all.push((1.0, Item::Knob(rate)));
            rest -= 1.0;
        } else if time != NOTE {
            all.push((1.0, Item::Gap));
            rest -= 1.0;
        }
        let about = "How long after a note begins it is all there";
        let fade = (at(p::LFO_DELAY), "fade in", Unit::Length, about);
        all.extend([(1.0, Item::Knob(fade)), (rest, Item::Gap)]);
        items(desk, ui, inner, &all, wires);
    } else {
        let (first, name) = [(p::ATTACK, "Loudness"), (p::MOD_ENV, "Envelope 2")][state.mover];
        pictures::envelope(desk, ui, picture, first, name);
        let mut all = five(first).to_vec();
        if first == p::ATTACK {
            let about = "How much softer a soft note is";
            all.push((p::TOUCH, "velocity", Unit::Percent, about));
        }
        for (k, one) in all.iter().enumerate() {
            knob(desk, ui, cell(inner, k, ACROSS), one, wires);
        }
    }
    let mut corner = inner;
    corner.min.y = inner.max.y - CELL.y + 16.0;
    let layout = egui::Layout::right_to_left(Align::Min);
    let mut corner = ui.new_child(UiBuilder::new().max_rect(corner).layout(layout));
    wires.adder(desk, &mut corner, from);
}

/// The five knobs of an envelope.
fn five(first: u32) -> [Knob<'static>; 5] {
    [
        (first, "attack", Unit::Length, ""),
        (
            first + 1,
            "hold",
            Unit::Length,
            "How long it stays at the top",
        ),
        (first + 2, "decay", Unit::Seconds, ""),
        (first + 3, "sustain", Unit::Percent, ""),
        (first + 4, "release", Unit::Seconds, ""),
    ]
}

/// The pitch and the level of all of it, and how an old machine would have it.
fn level(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, wires: &Wires<'_>) {
    let inner = panel(ui, rect, "Pitch and level");
    let all = [
        (p::PITCH, "pitch", Unit::Semis, ""),
        (p::TUNE, "tune", Unit::Cents, ""),
        (
            p::START,
            "start",
            Unit::Percent,
            "How far into the recording a note begins",
        ),
        (
            p::BITS,
            "bits",
            Unit::Plain,
            "How finely it is measured: few, and it is as rough as an old machine",
        ),
        (
            p::HOLD_RATE,
            "sample rate",
            Unit::Hz,
            "How often it is measured: seldom, and it rings as an old machine does",
        ),
        (p::PAN, "pan", Unit::Percent, ""),
        (p::VOLUME, "volume", Unit::Db, ""),
    ];
    for k in [3, 5] {
        divide(ui, inner, cell(inner, k, all.len()).min.x);
    }
    knobs(desk, ui, inner, &all, wires);
}

/// How it is played.
fn voices(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, wires: &Wires<'_>) {
    let inner = panel(ui, rect, "Voices");
    title(ui, rect, Align::Max, |ui| {
        desk.pills(ui, p::PLAY, &["Poly", "Mono", "Legato"]);
    });
    let place = |x: f32, k: usize, wide: f32| {
        let top = inner.max.y - CELL.y + 12.0 + k as f32 * 22.0;
        Rect::from_min_size(pos2(inner.min.x + x, top), vec2(wide, 17.0))
    };
    let mut field = |at, param, name, unit, about: &str| {
        wires
            .field(desk, ui, at, param, name, unit)
            .on_hover_text(about);
    };
    let about = "How many notes there can be at once";
    field(place(0.0, 0, 76.0), p::VOICES, "voices", Unit::Plain, about);
    let about = "How far the wheel bends a note";
    field(place(0.0, 1, 76.0), p::BEND, "bend", Unit::Semis, about);
    let about = "The keys moved, and the zones with them left where they are";
    let at = place(84.0, 0, 108.0);
    field(at, p::TRANSPOSE, "transpose", Unit::Semis, about);
    let care = Care::at(desk.value(p::QUALITY));
    let said = format!(
        "How a key that is not a sound's own is read. {}: {}",
        care.name(),
        care.line()
    );
    desk.picked_at(ui, place(84.0, 1, 108.0), p::QUALITY, "quality", &|s| {
        s.to_lowercase()
    })
    .on_hover_text(said);
    let at = place(200.0, 0, 134.0);
    desk.picked_at(ui, at, p::AGAIN, "same key", &str::to_lowercase)
        .on_hover_text("What a key that is struck again does to the note it had before");
    let glide = (
        p::GLIDE,
        "glide",
        Unit::Length,
        "How long it takes from one note to the next",
    );
    let at = Rect::from_min_max(pos2(inner.max.x - CELL.x, inner.min.y), inner.max);
    knob(desk, ui, cell(at, 0, 1), &glide, wires);
}
