//! **The plugin picker** — what goes in a slot.
//!
//! Opened by clicking an empty row in a [`crate::rack::Rack`], and it knows
//! which row it was opened from: the track and the slot travel with the window,
//! so choosing is one click and there is no second question.
//!
//! # Where the list comes from
//!
//! `applause_session::Catalogue`, the session's answer to "what can this
//! machine host" (this crate may not scan for itself — boundary law 2). The
//! scan loads third-party code and takes as long as the slowest plugin on the
//! disk, so it happens **once per session**, the first time this window opens,
//! in a child process and on a background thread. The built-ins are on screen
//! while it runs, the line under the filter box says how far it has got, and
//! the rows appear when it lands.
//!
//! # Why the window says what it could not load
//!
//! A plugin that crashes the scanner is left out of the list, so the ones that
//! misbehaved are named at the bottom of the window rather than silently
//! missing.
//!
//! # Why the filter is a substring and not the palette's fuzzy match
//!
//! The palette matches subsequences because its haystack is fifty verbs the
//! user has already read. A plugin list is hundreds of unfamiliar names, where
//! a subsequence match turns "dl" into thirty rows including "Dexed". Typing
//! what is written on the row is the only ranking that helps. See
//! `Offer::matches`.

use std::collections::BTreeMap;

use egui::{Align, Key, Layout, RichText, Ui};

use applause_model::ids::TrackId;
use applause_model::plugin::{BuiltinId, PluginRef, PluginSlot};
use applause_session::catalogue::{Catalogue, Offer};
use applause_session::{PluginKind, PluginScan};

use crate::chains::{Made, Pick, MADE};
use crate::faces::presets;
use crate::presets::Library;
use crate::theme;

/// A picker that is open, and what it is filling.
#[derive(Clone, PartialEq, Debug)]
pub struct Browsing {
    pub track: TrackId,
    pub slot: PluginSlot,
    /// The part of a split it is for, at the end of what is there.
    pub within: Option<applause_model::split::Within>,
    /// How many of those there come before it, where it is not for the end.
    pub nth: Option<usize>,
    pub filter: String,
    /// Which row Enter would take. An index into the *filtered* list, so it is
    /// reset whenever the filter changes rather than pointing at a row that is
    /// no longer there.
    pub cursor: usize,
    pub notes: Notes,
    /// Whether it lists the chains of effects rather than the effects.
    pub chains: bool,
    /// The person's own chains, by name, once they have been looked for.
    pub own: Option<Vec<String>>,
    /// The presets the person has saved, by the plugin's [`Library::key`], once they
    /// have been looked for.
    pub saved: Option<BTreeMap<String, Vec<String>>>,
}

impl Browsing {
    /// Whether the window of what is chosen can open. Not where it is put among others
    /// in the window of a split or of a graph, which would make way for it.
    pub fn opens(&self) -> bool {
        self.within.is_none() && self.nth.is_none()
    }
}

/// A sound in the list.
#[derive(Clone, PartialEq, Debug)]
pub struct Found {
    pub plugin: PluginRef,
    /// What makes it, by name.
    pub by: String,
    pub name: String,
    /// Whether the person saved it.
    pub yours: bool,
}

/// Which of the effects for notes there are in the list for an effect.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Notes {
    /// They come first, under a heading of their own.
    #[default]
    Among,
    /// There is nothing else.
    Only,
    /// None: the track has no notes for them.
    None,
}

impl Browsing {
    pub fn new(track: TrackId, slot: PluginSlot) -> Self {
        Self {
            track,
            slot,
            within: None,
            nth: None,
            filter: String::new(),
            cursor: 0,
            notes: Notes::default(),
            chains: false,
            own: None,
            saved: None,
        }
    }

    /// The chains there are to choose from, each under its heading: the person's
    /// own first. Of effects that were asked for, only what is called so.
    pub fn listed(&self) -> Vec<(&'static str, Row)> {
        let few = self.filter.trim().chars().count() < 3;
        if self.slot == PluginSlot::Instrument || self.notes == Notes::Only || !self.chains && few {
            return Vec::new();
        }
        let words: Vec<String> = self.filter.split_whitespace().map(str::to_lowercase).collect();
        let has = |text: String| {
            let text = text.to_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        };
        let own = self.own.iter().flatten().filter(|n| has((*n).clone())).cloned().map(Row::Own);
        let mut all: Vec<_> = own.map(|r| ("Yours", r)).collect();
        for (of, made) in MADE {
            let found = made.iter().filter(|m| has(format!("{of} {} {}", m.name, m.says)));
            all.extend(found.map(|m| (*of, Row::Made(m))));
        }
        all
    }

    /// What there is to choose from, as it is listed: the ones for notes first
    /// until something is typed, and then by how well they match.
    pub fn offers<'a>(&self, catalogue: &'a Catalogue) -> Vec<&'a Offer> {
        let mut all = catalogue.matching(&self.filter, self.wants());
        let for_notes = |o: &&Offer| o.plugin.shapes_notes();
        match self.notes {
            Notes::Among if self.filter.is_empty() => all.sort_by_key(|o| !for_notes(o)),
            Notes::Among => {}
            Notes::Only => all.retain(for_notes),
            Notes::None => all.retain(|o| !for_notes(o)),
        }
        all
    }

    /// The sounds that are called what is typed, or are under such a heading, once that
    /// is more than a letter or two: the saved ones first, and of those that come with
    /// the built-ins the ones called so. None of a plugin that is hidden.
    pub fn sounds(&self, catalogue: &Catalogue) -> Vec<Found> {
        let words: Vec<String> = self.filter.split_whitespace().map(str::to_lowercase).collect();
        if self.filter.trim().chars().count() < 3 || self.notes == Notes::Only {
            return Vec::new();
        }
        let mut open = catalogue.matching("", self.wants());
        open.retain(|o| self.notes != Notes::None || !o.plugin.shapes_notes());
        let has = |text: &str| {
            let text = text.to_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        };
        let (mut named, mut under) = (Vec::new(), Vec::new());
        for o in &open {
            let all = self.saved.as_ref().and_then(|all| all.get(&Library::key(&o.plugin)));
            // By the plugin's name too, and then it is all that were saved for it.
            let names = all.into_iter().flatten().filter(|n| has(&format!("{n} {}", o.name)));
            named.extend(names.map(|name| Found {
                plugin: o.plugin.clone(),
                by: o.name.clone(),
                name: name.clone(),
                yours: true,
            }));
        }
        for s in presets::sounds() {
            let plugin = PluginRef::Builtin(s.of);
            if !open.iter().any(|o| o.plugin == plugin) {
                continue;
            }
            let to = match (has(s.name), has(s.family)) {
                (true, _) => &mut named,
                (false, true) => &mut under,
                _ => continue,
            };
            let (by, name) = (s.of.display_name().to_string(), s.name.to_string());
            to.push(Found { plugin, by, name, yours: false });
        }
        named.extend(under);
        named.truncate(MOST);
        named
    }

    /// Type into the filter, moving the cursor back to the top if the text
    /// changed: [`Self::cursor`] indexes the *filtered* list, and Enter would
    /// otherwise take whatever is now at its old row.
    pub fn filter_to(&mut self, text: String) {
        if self.filter != text {
            self.filter = text;
            self.cursor = 0;
        }
    }

    /// Which plugins may fill this slot.
    ///
    /// An instrument slot is handed notes and nothing else, so an effect there
    /// would be silent; an insert is handed audio, which an instrument would
    /// ignore.
    pub fn wants(&self) -> Option<PluginKind> {
        match self.slot {
            PluginSlot::Instrument => Some(PluginKind::Instrument),
            PluginSlot::Fx(_) => Some(PluginKind::Effect),
        }
    }
}

/// A chain in the list.
#[derive(Clone, Debug)]
pub enum Row {
    Made(&'static Made),
    Own(String),
}

impl Row {
    fn pick(&self) -> Chosen {
        Chosen::Chain(match self {
            Row::Made(m) => Pick::Made(m.name),
            Row::Own(name) => Pick::Own(name.clone()),
        })
    }
}

/// The most sounds that are listed.
const MOST: usize = 60;

/// What the picker decided this frame.
#[derive(Clone, PartialEq, Debug)]
pub enum Chosen {
    /// Still open, nothing picked.
    Nothing,
    /// Closed without picking.
    Closed,
    /// Put this in the slot the window was opened for, sounding like this one of its own
    /// sounds if one was picked.
    Insert(PluginRef, Option<String>),
    /// Ask for a SoundFont file, and play it in the slot the window was
    /// opened for — for a bank that is not in one of the folders the scan
    /// looks in.
    SoundFontFile,
    /// Put this chain of effects there.
    Chain(Pick),
    /// Keep the effects on the track as a chain.
    KeepChain,
    /// Throw one of the person's own away.
    ForgetChain(String),
}

/// Draw the picker. Returns what it decided; the caller owns the window's
/// existence, as with every other surface here.
pub fn show(
    ui: &mut Ui,
    browsing: &mut Browsing,
    // What the track it goes on is called.
    on: &str,
    catalogue: &Catalogue,
    scan: &PluginScan,
    // Whether the window of what is chosen opens.
    opens: &mut bool,
) -> Chosen {
    let mut out = Chosen::Nothing;
    let mut open = true;

    let screen = ui.ctx().viewport_rect();
    let what = match browsing.slot {
        PluginSlot::Instrument => "Instrument",
        PluginSlot::Fx(_) if browsing.notes == Notes::Only => "Effect for Notes",
        PluginSlot::Fx(_) => "Insert",
    };
    // A name as long as a line would make the window as wide as that.
    let on = match on.char_indices().nth(28) {
        Some((end, _)) => format!("{}…", &on[..end]),
        None => on.to_string(),
    };
    egui::Window::new(format!("{what} on {on}"))
    .id(egui::Id::new(("plugin-picker", what)))
    .open(&mut open)
    .collapsible(false)
    .resizable(true)
    .default_width(320.0)
    // Centred and above the middle, rather than at egui's default top-left
    // corner, which is over the menu bar.
    .pivot(egui::Align2::CENTER_TOP)
    .default_pos(screen.center() - egui::vec2(0.0, screen.height() * 0.3))
    .show(ui.ctx(), |ui| {
        let mut typed = browsing.filter.clone();
        let field = ui.add(
            egui::TextEdit::singleline(&mut typed)
                .hint_text(match browsing.slot {
                    PluginSlot::Instrument => "a name or a use: piano, bass, voice…",
                    _ => "a name or a use: echo, warm, width…",
                })
                .desired_width(f32::INFINITY),
        );
        // Focus is requested every frame the field lacks it: a window that
        // opened under the pointer can lose focus to a click meant for it.
        if !field.has_focus() {
            field.request_focus();
        }
        browsing.filter_to(typed);
        if matches!(browsing.slot, PluginSlot::Fx(_)) && browsing.notes != Notes::Only {
            ui.horizontal(|ui| {
                for (chains, name, says) in [
                    (false, "Effects", "One effect"),
                    (true, "Chains", "Several effects at once, for a voice, a bass, a whole mix…"),
                ] {
                    let on = browsing.chains == chains;
                    if ui.selectable_label(on, name).on_hover_text(says).clicked() && !on {
                        (browsing.chains, browsing.cursor) = (chains, 0);
                    }
                }
            });
        }

        let (matches, sounds) = match browsing.chains {
            true => (Vec::new(), Vec::new()),
            false => (browsing.offers(catalogue), browsing.sounds(catalogue)),
        };
        let chains = browsing.listed();
        let before = matches.len() + chains.len();
        let count = before + sounds.len();
        let (up, down, enter, esc) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Escape),
            )
        });
        if esc {
            out = Chosen::Closed;
            return;
        }
        if down && count > 0 {
            browsing.cursor = (browsing.cursor + 1).min(count - 1);
        }
        if up {
            browsing.cursor = browsing.cursor.saturating_sub(1);
        }
        let cursor = browsing.cursor.min(count.saturating_sub(1));

        if !catalogue.is_scanned() && !browsing.chains {
            ui.label(
                RichText::new(looking(scan))
                    .small()
                    .color(theme::text_dim()),
            );
        }

        ui.separator();
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .show(ui, |ui| {
                let kind = |i: usize| matches.get(i).map(|o| o.plugin.shapes_notes());
                let headed = browsing.filter.is_empty()
                    && browsing.notes == Notes::Among
                    && kind(0) == Some(true);
                for (i, offer) in matches.iter().enumerate() {
                    if headed && (i == 0 || kind(i) != kind(i - 1)) {
                        heading(ui, i == 0);
                    }
                    let top = ui.cursor().min;
                    if row(ui, offer, i == cursor) {
                        out = Chosen::Insert(offer.plugin.clone(), None);
                    }
                    // The arrows keep the one they are on in view.
                    if i == cursor && (up || down) {
                        let end = egui::pos2(ui.max_rect().max.x, ui.cursor().min.y);
                        ui.scroll_to_rect(egui::Rect::from_min_max(top, end), None);
                    }
                }
                for (k, (of, chain)) in chains.iter().enumerate() {
                    let i = matches.len() + k;
                    let over = k.checked_sub(1).map(|k| chains[k].0);
                    if browsing.chains && over != Some(*of) {
                        title(ui, of, i > 0);
                    } else if k == 0 {
                        title(ui, "Chains", i > 0);
                    }
                    let top = ui.cursor().min;
                    if let Some(did) = chain_row(ui, chain, i == cursor) {
                        out = did;
                    }
                    if i == cursor && (up || down) {
                        let end = egui::pos2(ui.max_rect().max.x, ui.cursor().min.y);
                        ui.scroll_to_rect(egui::Rect::from_min_max(top, end), None);
                    }
                }
                if !sounds.is_empty() {
                    title(ui, "Sounds", before > 0);
                }
                for (i, sound) in sounds.iter().enumerate().map(|(i, s)| (before + i, s)) {
                    let top = ui.cursor().min;
                    if sound_row(ui, sound, i == cursor) {
                        out = Chosen::Insert(sound.plugin.clone(), Some(sound.name.clone()));
                    }
                    if i == cursor && (up || down) {
                        let end = egui::pos2(ui.max_rect().max.x, ui.cursor().min.y);
                        ui.scroll_to_rect(egui::Rect::from_min_max(top, end), None);
                    }
                }
                if count == 0 {
                    ui.label(RichText::new("nothing matches").color(theme::text_dim()));
                }
            });

        if enter {
            if let Some(offer) = matches.get(cursor) {
                out = Chosen::Insert(offer.plugin.clone(), None);
            } else if let Some((_, chain)) = chains.get(cursor - matches.len()) {
                out = chain.pick();
            } else if let Some(sound) = sounds.get(cursor - before) {
                out = Chosen::Insert(sound.plugin.clone(), Some(sound.name.clone()));
            }
        }

        if browsing.chains {
            ui.separator();
            if ui
                .button("Keep This Track's Effects as a Chain…")
                .on_hover_text("They are listed here in every song")
                .clicked()
            {
                out = Chosen::KeepChain;
            }
        }

        if !browsing.chains && browsing.opens() {
            ui.separator();
            ui.checkbox(opens, "Open Its Window")
                .on_hover_text("Show the knobs of what is chosen here as soon as it is in its place");
        }

        // An instrument can also be a file the scan did not find.
        if browsing.slot == PluginSlot::Instrument {
            if ui
                .button("SoundFont file…")
                .on_hover_text("Play a SoundFont (.sf2, .sf3) from anywhere on disk")
                .clicked()
            {
                out = Chosen::SoundFontFile;
            }
        }

        // Last, under the list: plugins that are installed and could not be
        // loaded.
        if !catalogue.skipped().is_empty() {
            ui.separator();
            for s in catalogue.skipped() {
                ui.label(
                    RichText::new(format!("{} — {}", s.name, s.why))
                        .small()
                        .color(theme::text_dim()),
                );
            }
        }
    });

    match (out, open) {
        (Chosen::Nothing, false) => Chosen::Closed,
        (out, _) => out,
    }
}

/// What the rows under it change: the notes, or the sound.
fn heading(ui: &mut Ui, notes: bool) {
    let text = match notes {
        true => "For the notes, before the instrument",
        false => "For the sound",
    };
    title(ui, text, !notes);
}

/// A heading in the list, `below` other rows or at its top.
fn title(ui: &mut Ui, text: &str, below: bool) {
    if below {
        ui.add_space(6.0);
    }
    ui.label(RichText::new(text).small().strong().color(theme::text_dim()));
}

/// The line under the filter box while the disk is being read. It names the
/// plugin being loaded: a slow scan is nearly always slow on *one* plugin.
pub(crate) fn looking(scan: &PluginScan) -> String {
    match scan {
        PluginScan::Scanning { done, total, now } if !now.is_empty() => {
            format!("looking at {now} — {done} of {total}")
        }
        _ => "looking for installed plugins…".to_string(),
    }
}

/// One offer: the format tag, the name, and the vendor pushed right. The tag
/// comes first, so the list can be scanned by format.
fn row(ui: &mut Ui, offer: &Offer, highlighted: bool) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(&offer.vendor)
                    .small()
                    .color(theme::text_dim()),
            );
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(
                    RichText::new(offer.format.tag())
                        .monospace()
                        .small()
                        .color(theme::text_dim()),
                );
                let resp = ui.selectable_label(highlighted, &offer.name);
                clicked = resp.clicked();
                if let PluginRef::Builtin(BuiltinId::Shaper(s)) = &offer.plugin {
                    resp.on_hover_text(s.says());
                }
            });
        });
    });
    clicked
}

/// One chain: its name, and pushed right what it does, or what throws it away.
fn chain_row(ui: &mut Ui, chain: &Row, highlighted: bool) -> Option<Chosen> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let name = match chain {
                Row::Made(m) => {
                    ui.label(RichText::new(m.says).small().color(theme::text_dim()));
                    m.name
                }
                Row::Own(name) => {
                    if ui.small_button("Delete").clicked() {
                        out = Some(Chosen::ForgetChain(name.clone()));
                    }
                    name.as_str()
                }
            };
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let mut resp = ui.selectable_label(highlighted, name);
                if let Row::Made(m) = chain {
                    resp = resp.on_hover_text(m.list());
                }
                if resp.clicked() {
                    out = Some(chain.pick());
                }
            });
        });
    });
    out
}

/// One sound: its name, and pushed right what makes it.
fn sound_row(ui: &mut Ui, sound: &Found, highlighted: bool) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let by = match sound.yours {
                true => format!("saved for {}", sound.by),
                false => sound.by.clone(),
            };
            ui.label(RichText::new(by).small().color(theme::text_dim()));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                clicked = ui.selectable_label(highlighted, &sound.name).clicked();
            });
        });
    });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_something_is_for_finds_it_and_so_do_the_sounds_there_are() {
        let c = Catalogue::builtins();
        let mut b = Browsing::new(TrackId(1), PluginSlot::Instrument);
        let mut first = |typed: &str| {
            b.filter_to(typed.into());
            (b.offers(&c).first().map(|o| o.name.clone()), b.sounds(&c))
        };
        for (typed, name) in [
            ("sing", "Speech Synth"),
            ("vocal", "Speech Synth"),
            ("grand piano", "Strings"),
            ("trumpet", "Winds"),
            ("rhodes", "Electric Piano"),
            ("808", "Drum Machine"),
            ("organ", "Tonewheel Organ"),
        ] {
            assert_eq!(first(typed).0.as_deref(), Some(name), "{typed}");
        }
        let (_, sounds) = first("violin");
        assert!(sounds.iter().any(|s| s.plugin == PluginRef::Builtin(BuiltinId::Strings)), "{sounds:?}");
        assert!(first("vi").1.is_empty(), "too little to go by");
        assert!(first("").1.is_empty());
        // And none of an effect's in an instrument's place.
        let fx = |p: &PluginRef| c.offers().iter().any(|o| o.plugin == *p && o.kind == PluginKind::Effect);
        assert!(!first("warm").1.iter().any(|s| fx(&s.plugin)));
    }

    #[test]
    fn a_slot_only_offers_what_can_fill_it() {
        let inst = Browsing::new(TrackId(1), PluginSlot::Instrument);
        assert_eq!(inst.wants(), Some(PluginKind::Instrument));
        let fx = Browsing::new(TrackId(1), PluginSlot::Fx(2));
        assert_eq!(fx.wants(), Some(PluginKind::Effect));

        // And the catalogue really does narrow: the built-in shelf is one synth
        // and twelve effects.
        let c = Catalogue::builtins();
        let heads = c.matching("", inst.wants()).len();
        let inserts = c.matching("", fx.wants()).len();
        assert!(heads > 0 && inserts > 0);
        assert_eq!(
            heads + inserts,
            c.offers().len(),
            "every offer is one or the other"
        );
    }

    #[test]
    fn the_effects_for_notes_come_first_until_something_is_typed() {
        let c = Catalogue::builtins();
        let mut b = Browsing::new(TrackId(1), PluginSlot::Fx(0));
        let notes = |b: &Browsing| -> Vec<bool> {
            let all = b.offers(&c);
            all.iter().map(|o| o.plugin.shapes_notes()).collect()
        };
        let all = notes(&b);
        let many = all.iter().filter(|n| **n).count();
        assert!(many > 0 && all[..many].iter().all(|n| *n));
        b.filter_to("chor".into());
        let names: Vec<_> = b.offers(&c).iter().map(|o| o.name.clone()).collect();
        assert!(names.contains(&"Chord".into()) && names.contains(&"Chorus".into()));

        b.filter_to(String::new());
        b.notes = Notes::Only;
        assert_eq!(notes(&b), vec![true; many]);
        b.notes = Notes::None;
        assert_eq!(notes(&b), vec![false; all.len() - many]);
    }

    #[test]
    fn the_waiting_line_names_the_plugin_it_is_waiting_for() {
        assert_eq!(
            looking(&PluginScan::Scanning {
                done: 3,
                total: 40,
                now: "Surge XT".into()
            }),
            "looking at Surge XT — 3 of 40"
        );
        // Before the first answer arrives there is no name or count to show.
        assert_eq!(
            looking(&PluginScan::Scanning {
                done: 0,
                total: 0,
                now: String::new()
            }),
            "looking for installed plugins…"
        );
        assert_eq!(looking(&PluginScan::Idle), "looking for installed plugins…");
    }

    #[test]
    fn the_cursor_goes_back_to_the_top_when_the_filter_changes() {
        // Otherwise Enter picks whatever is at index 7 of a replaced list.
        let mut b = Browsing::new(TrackId(1), PluginSlot::Fx(0));
        b.cursor = 7;
        b.filter_to("rev".into());
        assert_eq!(b.cursor, 0);

        // And a frame in which nothing was typed must leave it alone: the text
        // field hands its whole contents back every frame.
        b.cursor = 3;
        b.filter_to("rev".into());
        assert_eq!(b.cursor, 3, "an unchanged filter moved the cursor");
    }
}
