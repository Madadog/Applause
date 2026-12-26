//! **The knobs under the picture**, a page at a time: what is picked in it, what
//! those zones have in common, the sound of all of them, what moves by itself,
//! and how it is played.

use applause_session::sampler::filter::Kind;
use applause_session::sampler::kernel::Care;
use applause_session::sampler::map::{Looped, Map, Shape, Sieve, Zone};
use applause_session::sampler::params::param as p;
use applause_session::ParamInfo;
use egui::{vec2, Rect, RichText, Sense, Ui};

use super::{book, dial, pictures, State, GAP, INNER};
use crate::faces::controls::NAME;
use crate::faces::desk::{Desk, Unit};
use crate::faces::signal::Live;
use crate::theme;

type Knob = (u32, &'static str, Unit);

fn knobs(desk: &mut Desk<'_, '_>, ui: &mut Ui, knobs: &[Knob]) {
    for (id, name, unit) in knobs {
        desk.knob(ui, *id, name, *unit);
    }
}

/// Of the zones that are picked.
struct Of<'a> {
    state: &'a State,
}

impl Of<'_> {
    fn knob(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &mut Ui,
        info: ParamInfo,
        named: (&str, Unit),
        get: fn(&Zone) -> f32,
        put: fn(&mut Zone, f32),
    ) {
        dial::zones(desk, ui, self.state, info, named, get, put);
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

    fn looped(&self, desk: &mut Desk<'_, '_>, ui: &mut Ui) {
        let now = self.state.zone().map_or(Looped::Off, |z| z.looped);
        let at = Looped::ALL.iter().position(|l| *l == now).unwrap_or(0);
        let to = pick(
            desk,
            ui,
            ("loop", "how it goes round"),
            104.0,
            &Looped::NAMES,
            at,
        );
        if let Some(n) = to {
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
    }

    fn sample(&self, desk: &mut Desk<'_, '_>, ui: &mut Ui) {
        self.looped(desk, ui);
        let rate = self.rate();
        let zone = self.state.zone();
        let most = zone.map_or(0, |z| z.most_cross(self.frames()));
        let info = ParamInfo::new(0, "crossfade of the loop", 0.0, 1.0, 0.0);
        let id = desk.id_of("cross");
        let was = desk.dim;
        desk.dim |= most == 0;
        let now = zone.map_or(0.0, |z| z.cross.min(most) as f32 / most.max(1) as f32);
        let ms = |v: f32| 1000.0 * v * most as f32 / rate as f32;
        let named = ("crossfade", Unit::Percent);
        let (resp, turned) = dial::dial(desk, ui, id, &info, named, now);
        let resp = resp.on_hover_text(format!("{:.1} ms", ms(now)));
        desk.dim = was;
        if let dial::Turned::To(v) | dial::Turned::Notch(v) | dial::Turned::Set(v) = turned {
            let map = self
                .state
                .book
                .with(|m| self.state.each(m, |z| z.cross = (v * most as f32) as u64));
            dial::give(desk, ui, &resp, id, turned, &map);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(4.0);
            let said = ("Backwards", "Play it from its end to its start");
            self.switch(desk, ui, said, |z| z.back, |z, on| z.back = on);
            let said = (
                "One shot",
                "Play it to its end, however short the key is held",
            );
            self.switch(
                desk,
                ui,
                said,
                |z| z.whole,
                |z, on| {
                    z.whole = on;
                    if on {
                        z.looped = Looped::Off;
                    }
                },
            );
        });
    }

    fn level(&self, desk: &mut Desk<'_, '_>, ui: &mut Ui) {
        self.knob(
            desk,
            ui,
            ParamInfo::new(0, "gain of the zone", -48.0, 24.0, 0.0),
            ("gain", Unit::Db),
            |z| z.gain,
            |z, v| z.gain = v,
        );
        self.knob(
            desk,
            ui,
            ParamInfo::new(0, "pan of the zone", -100.0, 100.0, 0.0),
            ("pan", Unit::Side),
            |z| z.pan * 100.0,
            |z, v| z.pan = v / 100.0,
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

    fn pitch(&self, desk: &mut Desk<'_, '_>, ui: &mut Ui) {
        let key = |name| ParamInfo::stepped(0, name, 0.0, 127.0, 60.0);
        self.knob(
            desk,
            ui,
            key("root key"),
            ("root", Unit::Key),
            |z| z.root.into(),
            |z, v| z.root = v as u8,
        );
        self.knob(
            desk,
            ui,
            ParamInfo::new(0, "fine tune", -100.0, 100.0, 0.0),
            ("fine", Unit::Cents),
            |z| z.tune,
            |z, v| z.tune = v,
        );
        let said = (
            "Follows",
            "The pitch goes with the key; without, it is a drum's",
        );
        ui.vertical(|ui| {
            ui.add_space(26.0);
            self.switch(
                desk,
                ui,
                said,
                |z| z.follow != 0.0,
                |z, on| {
                    z.follow = if on { 100.0 } else { 0.0 };
                },
            );
        });
    }
}

/// One of some names, from a list. Not a parameter's.
fn pick(
    desk: &Desk<'_, '_>,
    ui: &mut Ui,
    (name, long): (&str, &str),
    width: f32,
    names: &[&str],
    now: usize,
) -> Option<usize> {
    let mut to = None;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let label = RichText::new(name).size(NAME).color(theme::text_dim());
        ui.add_sized(
            vec2(width, 14.0),
            egui::Label::new(label).halign(egui::Align::Min),
        );
        ui.add_enabled_ui(!desk.dim, |ui| {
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
    });
    to
}

/// What is picked: where it is on the keys, and what is played there.
pub fn zone(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &State) {
    let of = Of { state };
    let key = |name| ParamInfo::stepped(0, name, 0.0, 127.0, 0.0);
    ui.horizontal_top(|ui| {
        desk.section(ui, "Keys", |desk, ui| {
            of.knob(
                desk,
                ui,
                key("lowest key"),
                ("from", Unit::Key),
                |z| z.low.into(),
                |z, v| z.low = (v as u8).min(z.high),
            );
            of.knob(
                desk,
                ui,
                key("highest key"),
                ("to", Unit::Key),
                |z| z.high.into(),
                |z, v| z.high = (v as u8).max(z.low),
            );
            of.pitch(desk, ui);
        });
        desk.section(ui, "Velocity", |desk, ui| {
            of.knob(
                desk,
                ui,
                key("softest"),
                ("from", Unit::Plain),
                |z| z.soft.into(),
                |z, v| z.soft = (v as u8).min(z.hard),
            );
            of.knob(
                desk,
                ui,
                key("hardest"),
                ("to", Unit::Plain),
                |z| z.hard.into(),
                |z, v| z.hard = (v as u8).max(z.soft),
            );
        });
        desk.section(ui, "Comes in over", |desk, ui| {
            let over = |name| ParamInfo::stepped(0, name, 0.0, 64.0, 0.0);
            let plain = Unit::Plain;
            of.knob(
                desk,
                ui,
                over("keys at the bottom"),
                ("low", plain),
                |z| z.fade[0].into(),
                |z, v| z.fade[0] = v as u8,
            );
            of.knob(
                desk,
                ui,
                over("keys at the top"),
                ("high", plain),
                |z| z.fade[1].into(),
                |z, v| z.fade[1] = v as u8,
            );
            of.knob(
                desk,
                ui,
                over("velocities at the bottom"),
                ("soft", plain),
                |z| z.vel_fade[0].into(),
                |z, v| z.vel_fade[0] = v as u8,
            );
            of.knob(
                desk,
                ui,
                over("velocities at the top"),
                ("hard", plain),
                |z| z.vel_fade[1].into(),
                |z, v| z.vel_fade[1] = v as u8,
            );
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Sample", |desk, ui| of.sample(desk, ui));
        desk.section(ui, "Level", |desk, ui| of.level(desk, ui));
        desk.section(ui, "Taking turns", |desk, ui| turns(desk, ui, &of));
    });
}

/// Which of how many, or by chance.
fn turns(desk: &mut Desk<'_, '_>, ui: &mut Ui, of: &Of<'_>) {
    let whole = |name, max| ParamInfo::stepped(0, name, 1.0, max, 1.0);
    of.knob(
        desk,
        ui,
        whole("turn", 16.0),
        ("turn", Unit::Plain),
        |z| z.turn[0].max(1).into(),
        |z, v| {
            z.turn = [v as u8, z.turn[1].max(v as u8).max(1)];
        },
    );
    of.knob(
        desk,
        ui,
        whole("of how many turns", 16.0),
        ("of", Unit::Plain),
        |z| z.turn[1].max(1).into(),
        |z, v| {
            z.turn = [z.turn[0].clamp(1, v as u8), v as u8];
        },
    );
    let part = |name| ParamInfo::new(0, name, 0.0, 1.0, 0.0);
    of.knob(
        desk,
        ui,
        part("chance from"),
        ("chance", Unit::Percent),
        |z| z.chance[0],
        |z, v| {
            z.chance[0] = v.min(z.chance[1]);
        },
    );
    of.knob(
        desk,
        ui,
        part("chance to"),
        ("to", Unit::Percent),
        |z| z.chance[1],
        |z, v| {
            z.chance[1] = v.max(z.chance[0]);
        },
    );
    ui.vertical(|ui| {
        ui.add_space(26.0);
        let said = (
            "On release",
            "Play it when the key comes up, and not when it goes down",
        );
        of.switch(desk, ui, said, |z| z.on_release, |z, on| z.on_release = on);
    });
}

/// One knob of the group that is picked.
fn group_knob(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    state: &State,
    info: ParamInfo,
    named: (&str, Unit),
    now: f32,
    put: impl FnOnce(&mut applause_session::sampler::map::Group, f32),
) {
    let id = desk.id_of(("group", info.name.clone()));
    let (resp, turned) = dial::dial(desk, ui, id, &info, named, now);
    if let dial::Turned::To(v) | dial::Turned::Notch(v) | dial::Turned::Set(v) = turned {
        let n = state.zone().map_or(0, |z| z.group);
        let map = state.book.with(|m| put(m.group_mut(n), v));
        dial::give(desk, ui, &resp, id, turned, &map);
    }
}

/// What the picked zones' group does its own way.
pub fn group(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &State) {
    let of = Of { state };
    let n = state.zone().map_or(0, |z| z.group);
    let g = state.book.map.group(n);
    desk.dim = state.zone().is_none();
    ui.horizontal_top(|ui| {
        desk.section(ui, "Group", |desk, ui| {
            let which = ParamInfo::stepped(0, "group", 0.0, 63.0, 0.0);
            of.knob(
                desk,
                ui,
                which,
                ("group", Unit::Plain),
                |z| z.group.into(),
                |z, v| z.group = v as u8,
            );
            let gain = ParamInfo::new(0, "gain of the group", -48.0, 24.0, 0.0);
            group_knob(desk, ui, state, gain, ("gain", Unit::Db), g.gain, |g, v| {
                g.gain = v
            });
            // Where everything else has it, until it is turned.
            let rest = desk.value(p::TOUCH);
            let touch = ParamInfo::new(0, "velocity of the group", 0.0, 1.0, rest);
            let now = g.touch.unwrap_or(rest);
            let named = ("velocity", Unit::Percent);
            group_knob(desk, ui, state, touch, named, now, |g, v| {
                g.touch = (v != rest).then_some(v)
            });
        });
        desk.section(ui, "Stopped by", |desk, ui| {
            let set = |name| ParamInfo::stepped(0, name, 0.0, 32.0, 0.0);
            let plain = Unit::Plain;
            let now = g.choke.into();
            group_knob(
                desk,
                ui,
                state,
                set("choke set"),
                ("is in set", plain),
                now,
                |g, v| g.choke = v as u8,
            );
            let now = g.choked_by.into();
            let named = ("stopped by", plain);
            group_knob(
                desk,
                ui,
                state,
                set("stopped by set"),
                named,
                now,
                |g, v| g.choked_by = v as u8,
            );
            ui.vertical(|ui| {
                ui.add_space(6.0);
                let id = desk.id_of("gently");
                let said = "Let it die as if its key came up, and not at once";
                if desk
                    .press(ui, id, "Gently", said, g.gently)
                    .on_hover_text(said)
                    .clicked()
                {
                    change(desk, state, |m| m.group_mut(n).gently ^= true);
                }
                let id = desk.id_of("one stops another");
                let on = g.choke > 0 && g.choke == g.choked_by;
                let said =
                    "Each note of this group stops the last, as an open hat and a closed one do";
                if desk
                    .press(ui, id, "One at a time", said, on)
                    .on_hover_text(said)
                    .clicked()
                {
                    change(desk, state, |m| {
                        let free = (1..=32u8)
                            .find(|c| m.groups.iter().all(|g| g.choke != *c && g.choked_by != *c));
                        let set = if on { 0 } else { free.unwrap_or(32) };
                        let g = m.group_mut(n);
                        (g.choke, g.choked_by) = (set, set);
                    });
                }
            });
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Its own envelope", |desk, ui| {
            own_shape(desk, ui, state, g.shape, n)
        });
        desk.section(ui, "Its own filter", |desk, ui| {
            own_sieve(desk, ui, state, g.sieve, n)
        });
    });
    desk.dim = false;
}

fn change(desk: &mut Desk<'_, '_>, state: &State, by: impl FnOnce(&mut Map)) {
    let map = state.book.with(by);
    book::put(desk, &map);
}

fn own_shape(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &State, shape: Option<Shape>, n: u8) {
    ui.vertical(|ui| {
        ui.add_space(26.0);
        let id = desk.id_of("own envelope");
        let said = "This group gets loud and dies its own way";
        if desk
            .press(ui, id, "Its own", said, shape.is_some())
            .clicked()
        {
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
    let was = desk.dim;
    desk.dim |= shape.is_none();
    let s = shape.unwrap_or_default();
    let time = |name, min, max| ParamInfo::new(0, name, min, max, min).log();
    let len = Unit::Length;
    type Put = fn(&mut Shape, f32);
    let rows: [(&str, f32, f32, f32, Put); 5] = [
        ("attack", 0.0005, 10.0, s.attack, |s, v| s.attack = v),
        ("hold", 0.0005, 10.0, s.hold, |s, v| s.hold = v),
        ("decay", 0.005, 30.0, s.decay, |s, v| s.decay = v),
        ("sustain", 0.0, 1.0, s.sustain, |s, v| s.sustain = v),
        ("release", 0.005, 30.0, s.release, |s, v| s.release = v),
    ];
    for (name, min, max, now, put) in rows {
        let long = format!("{name} of the group");
        let (info, unit) = match name {
            "sustain" => (ParamInfo::new(0, long, 0.0, 1.0, 1.0), Unit::Percent),
            _ => (time(long, min, max), len),
        };
        let now = now.max(info.min);
        group_knob(desk, ui, state, info, (name, unit), now, |g, v| {
            put(g.shape.get_or_insert_default(), v)
        });
    }
    desk.dim = was;
}

fn own_sieve(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &State, sieve: Option<Sieve>, n: u8) {
    // "Off" here is the filter everything else goes through.
    let mut names = Kind::NAMES;
    names[0] = "As the rest";
    let now = sieve.map_or(0, |s| usize::from(s.kind).min(names.len() - 1));
    if let Some(kind) = pick(
        desk,
        ui,
        ("filter", "filter of the group"),
        96.0,
        &names,
        now,
    ) {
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
    let was = desk.dim;
    desk.dim |= sieve.is_none();
    let s = sieve.unwrap_or(Sieve {
        kind: 0,
        cutoff: 2_000.0,
        resonance: 0.0,
    });
    let info = ParamInfo::new(0, "cutoff of the group", 20.0, 20_000.0, 2_000.0).log();
    group_knob(
        desk,
        ui,
        state,
        info,
        ("cutoff", Unit::Hz),
        s.cutoff,
        |g, v| {
            if let Some(s) = &mut g.sieve {
                s.cutoff = v;
            }
        },
    );
    let info = ParamInfo::new(0, "resonance of the group", 0.0, 30.0, 0.0);
    group_knob(
        desk,
        ui,
        state,
        info,
        ("resonance", Unit::Span),
        s.resonance,
        |g, v| {
            if let Some(s) = &mut g.sieve {
                s.resonance = v;
            }
        },
    );
    desk.dim = was;
}

/// The sound of all of it. With one zone, what there is to turn of that comes
/// first.
pub fn sound(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    state: &State,
    live: &Live,
    now: Option<&[f32]>,
    simple: bool,
) {
    let of = Of { state };
    ui.horizontal_top(|ui| {
        if simple {
            desk.section(ui, "Sample", |desk, ui| {
                of.pitch(desk, ui);
                of.sample(desk, ui);
            });
        }
        desk.section(ui, "All of it", |desk, ui| {
            let all: [Knob; 5] = [
                (p::PITCH, "pitch", Unit::Semis),
                (p::TUNE, "tune", Unit::Cents),
                (p::START, "start later", Unit::Percent),
                (p::PAN, "pan", Unit::Plain),
                (p::VOLUME, "volume", Unit::Db),
            ];
            knobs(desk, ui, &all);
            if !simple {
                desk.choice(ui, p::QUALITY, "quality", 72.0);
            }
        });
    });
    let (row, _) = ui.allocate_exact_size(vec2(INNER, 78.0), Sense::hover());
    let half = (row.width() - GAP) * 0.5;
    let left = Rect::from_min_size(row.min, vec2(half, row.height()));
    let right = left.translate(vec2(half + GAP, 0.0));
    pictures::filter(desk, ui, left, live, &state.top, now);
    pictures::envelope(desk, ui, right, p::ATTACK, "Loudness");
    ui.horizontal_top(|ui| {
        desk.section(ui, "Filter", |desk, ui| {
            desk.choice(ui, p::FILTER, "filter", 84.0);
            let was = desk.dim;
            desk.dim |= desk.value(p::FILTER) < 0.5;
            knobs(
                desk,
                ui,
                &[
                    (p::CUTOFF, "cutoff", Unit::Hz),
                    (p::RESONANCE, "resonance", Unit::Span),
                    (p::ENV_CUTOFF, "envelope 2", Unit::Octaves),
                    (p::KEY_CUTOFF, "key", Unit::Percent),
                    (p::TOUCH_CUTOFF, "velocity", Unit::Octaves),
                ],
            );
            desk.dim = was;
        });
        desk.section(ui, "Loudness", |desk, ui| {
            knobs(desk, ui, &five(p::ATTACK));
            knobs(desk, ui, &[(p::TOUCH, "velocity", Unit::Percent)]);
        });
    });
}

/// The five knobs of an envelope.
fn five(first: u32) -> [Knob; 5] {
    [
        (first, "attack", Unit::Length),
        (first + 1, "hold", Unit::Length),
        (first + 2, "decay", Unit::Seconds),
        (first + 3, "sustain", Unit::Percent),
        (first + 4, "release", Unit::Seconds),
    ]
}

/// What moves by itself, and what it moves.
pub fn moves(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(INNER - 336.0, 111.0), Sense::hover());
        pictures::envelope(desk, ui, rect, p::MOD_ENV, "Envelope 2");
        desk.section(ui, "Envelope 2", |desk, ui| {
            knobs(desk, ui, &five(p::MOD_ENV))
        });
    });
    ui.horizontal_top(|ui| {
        for n in 0..2 {
            desk.section(ui, ["LFO 1", "LFO 2"][n], |desk, ui| {
                desk.choice(ui, p::lfo(n, p::LFO_SHAPE), "shape", 84.0);
                desk.choice(ui, p::lfo(n, p::LFO_TIME), "in time", 72.0);
                let free = desk.value(p::lfo(n, p::LFO_TIME)) < 0.5;
                let was = desk.dim;
                desk.dim |= !free;
                knobs(desk, ui, &[(p::lfo(n, p::LFO_RATE), "rate", Unit::Hz)]);
                desk.dim = was;
                let id = p::lfo(n, p::LFO_DELAY);
                knobs(desk, ui, &[(id, "comes in", Unit::Seconds)]);
            });
        }
    });
    desk.section(ui, "What moves what", |desk, ui| {
        ui.vertical(|ui| {
            for row in 0..2 {
                ui.horizontal_top(|ui| {
                    for col in 0..4 {
                        let at = p::MATRIX + 3 * (row * 4 + col);
                        ui.vertical(|ui| {
                            desk.choice(ui, at, "from", 104.0);
                            desk.choice(ui, at + 1, "to", 104.0);
                        });
                        knobs(desk, ui, &[(at + 2, "by", Unit::Percent)]);
                        ui.add_space(GAP);
                    }
                });
            }
        });
    });
}

/// How it is played.
pub fn play(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        desk.section(ui, "Voices", |desk, ui| {
            desk.choice(ui, p::PLAY, "played", 72.0);
            desk.choice(ui, p::AGAIN, "same key again", 108.0);
            knobs(
                desk,
                ui,
                &[
                    (p::VOICES, "voices", Unit::Plain),
                    (p::GLIDE, "glide", Unit::Seconds),
                ],
            );
        });
        desk.section(ui, "Keys", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::TRANSPOSE, "transpose", Unit::Semis),
                    (p::BEND, "bend", Unit::Semis),
                ],
            );
        });
        desk.section(ui, "Old machine", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::BITS, "bits", Unit::Plain),
                    (p::HOLD_RATE, "rate", Unit::Hz),
                ],
            );
        });
        desk.section(ui, "Quality", |desk, ui| {
            desk.choice(ui, p::QUALITY, "quality", 84.0);
        });
    });
    let said = match Care::NAMES.get(desk.value(p::QUALITY) as usize) {
        Some(&"Eco") => {
            "Eco: the cheapest. What is far up is a little dull, and folds back a little"
        }
        Some(&"Good") => {
            "Good: nothing to be heard folds back, and the top octave is all but whole"
        }
        Some(&"Vintage") => "Vintage: no smoothing between samples, as the first machines had it",
        _ => "Best: whole to 22 kHz at any pitch, and what folds back is 83 dB under it",
    };
    ui.label(
        RichText::new(said)
            .size(NAME + 0.5)
            .color(theme::text_dim()),
    );
}

/// What is done to the pieces of a cut-up recording that are picked.
pub fn piece(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &State) {
    let of = Of { state };
    ui.horizontal_top(|ui| {
        desk.section(ui, "The picked piece", |desk, ui| {
            of.level(desk, ui);
            of.pitch(desk, ui);
            of.sample(desk, ui);
        });
    });
}
