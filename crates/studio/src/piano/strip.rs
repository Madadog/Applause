//! The strip along the top of the roll: the notes' grid, what a note is held
//! to, whether the pencil writes chords and which, what the notes' colours say,
//! and what the selection is.
//!
//! These are the person's way of working and not the song's, as the tools
//! are, so they are kept with the tools in this machine's settings; and they
//! are every roll's at once, so a stack of rolls has the one strip.

use egui::{pos2, Align2, Color32, FontId, Rect, Ui};

use applause_edit::harmony::{Chord, PitchClass, Quality};
use applause_edit::action::Value;
use applause_edit::ops;
use applause_edit::ops::tonal::{Hold, Kind, Stamp, Voicing};
use applause_model::note::{Note, CHANNELS};

use super::{Part, Roll};
use crate::intent::Intent;
use crate::settings::{LineBy, NoteColour};
use crate::theme;

/// How tall the strip is.
pub const STRIP_H: f32 = 24.0;

/// A roll shorter than this keeps its rows and goes without the strip.
pub(super) const MIN_ROLL_H: f32 = 150.0;

/// More selected notes than this are not asked what chord they make: nobody
/// has that many fingers, and the asking is paid for every frame.
const MOST_NAMED: usize = 12;

/// What is on the strip, in the order it gives way: when the roll is too
/// narrow for all of it, the last of these go into the **More** menu at its end
/// rather than off the edge.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Item {
    Grid,
    Hold,
    Highlight,
    Chords,
    Type,
    Shape,
    Rows,
    Behind,
    Length,
    Channel,
    Colour,
    Velocities,
}

impl Item {
    const ALL: [Item; 12] = [
        Item::Grid,
        Item::Hold,
        Item::Highlight,
        Item::Chords,
        Item::Type,
        Item::Shape,
        Item::Rows,
        Item::Behind,
        Item::Length,
        Item::Channel,
        Item::Colour,
        Item::Velocities,
    ];
}

/// The narrowest note with its channel on it.
const CHANNEL_W: f32 = 44.0;

/// The room the **More** button wants.
const MORE_W: f32 = 46.0;

/// One choice of several: a labelled box on the strip, a submenu in **More**.
#[allow(clippy::too_many_arguments)]
fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    inline: bool,
    id: egui::Id,
    (label, width): (&str, f32),
    tip: &str,
    value: &mut T,
    all: &[T],
    name: impl Fn(T) -> String,
    short: impl Fn(T) -> String,
) {
    match inline {
        true => {
            if !label.is_empty() {
                ui.label(egui::RichText::new(label).color(theme::text_dim()));
            }
            egui::ComboBox::from_id_salt(id)
                .selected_text(short(*value))
                .width(width)
                .height(420.0)
                .show_ui(ui, |ui| {
                    for v in all {
                        ui.selectable_value(value, *v, name(*v));
                    }
                })
                .response
                .on_hover_text(tip);
        }
        false => {
            let said = match label.is_empty() {
                true => short(*value),
                false => format!("{label}: {}", short(*value)),
            };
            ui.menu_button(said, |ui| {
                for v in all {
                    if ui.radio_value(value, *v, name(*v)).clicked() {
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(tip);
        }
    }
}

impl Roll<'_> {
    /// How wide an item is on the strip, near enough to decide whether the
    /// next one fits: a guess on the generous side, since an item that is in
    /// the menu is still there and one that is cut off is not.
    fn item_w(&self, item: Item) -> f32 {
        match item {
            Item::Hold => 152.0,
            Item::Chords if self.tools.chords => 310.0,
            Item::Chords => 58.0,
            Item::Highlight => 66.0,
            Item::Type => 44.0,
            Item::Grid => 124.0,
            Item::Shape => 58.0,
            Item::Rows => 152.0,
            Item::Behind => 66.0,
            Item::Length if self.tools.tool.line().is_some() => match self.tools.stroke {
                LineBy::Free => 136.0,
                LineBy::Slide => 188.0,
                LineBy::Wave => 256.0,
            },
            Item::Length => 150.0,
            Item::Channel => 54.0,
            Item::Colour => 144.0,
            Item::Velocities => 178.0,
        }
    }

    pub(super) fn switches(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        gutter_w: f32,
        parts: &[Part],
    ) -> Vec<Intent> {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::row());
        p.line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            egui::Stroke::new(1.0, theme::grid()),
        );
        let track = self.target.track;
        let inner = Rect::from_min_max(
            pos2(rect.min.x + gutter_w, rect.min.y + 2.0),
            pos2(rect.max.x - 6.0, rect.max.y - 2.0),
        );
        if inner.width() < 60.0 {
            return Vec::new();
        }
        // Which of it fits: in order, until one does not, and from there on
        // everything is in the menu (so the menu is the end of one list, and
        // not whichever items happened to be narrow).
        // A drum roll has what is about hits: where they land, their
        // reshaping, and how their stalks go together. Its tools and its
        // lanes are down its own column.
        let items: &[Item] = match self.kit {
            Some(_) => &[Item::Grid, Item::Shape, Item::Velocities, Item::Channel],
            None => &Item::ALL,
        };
        let mut left = inner.width();
        let all: f32 = items.iter().map(|i| self.item_w(*i)).sum();
        let room = |left: f32, w: f32, last: bool| match last {
            true => w <= left,
            false => w + MORE_W <= left,
        };
        let mut fits = 0;
        for (i, item) in items.iter().copied().enumerate() {
            let w = self.item_w(item);
            if !room(left, w, i + 1 == items.len() || all <= inner.width()) {
                break;
            }
            left -= w;
            fits += 1;
        }
        // What the selection is, at the right, where it does not move as
        // the switches come and go, if that leaves room for it.
        let said = self.selection_said(parts);
        if !said.is_empty() && fits == items.len() {
            let font = FontId::proportional(11.5);
            let galley = p.layout_no_wrap(said, font, theme::text());
            if galley.size().x + 16.0 < left {
                let at = pos2(
                    inner.max.x - galley.size().x,
                    inner.center().y - galley.size().y * 0.5,
                );
                p.galley(at, galley, theme::text());
            }
        }

        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::left_to_right(egui::Align::Center))
                .id_salt(("roll-strip", track)),
        );
        ui.set_clip_rect(inner.intersect(ui.clip_rect()));
        ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.spacing_mut().interact_size.y = inner.height();

        let mut out = Vec::new();
        for (i, item) in items[..fits].iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            self.item(&mut ui, *item, true, &mut out);
        }
        if fits < items.len() {
            if fits > 0 {
                ui.separator();
            }
            let more = ui.menu_button("More", |ui| {
                ui.style_mut().override_text_style = None;
                for item in &items[fits..] {
                    self.item(ui, *item, false, &mut out);
                }
            });
            crate::a11y::button(&more.response, "More of the strip");
            more.response
                .on_hover_text("The rest of the strip, which this roll is too narrow to show");
        }
        if self.shaping_now(&ui) {
            ui.label(egui::RichText::new("reshaping…").color(theme::selected()));
        }
        out
    }

    /// How the Bend and Modulation tools draw, and what goes with that.
    pub(super) fn strokes(&mut self, ui: &mut Ui, inline: bool) {
        let track = self.target.track;
        let id = |name: &'static str| crate::pane::id((name, track));
        choice(
            ui,
            inline,
            id("roll-stroke"),
            ("Draw", 78.0),
            "How the tool draws on a note: where the hand goes; one slide, on the grid and the \
             keys; or a wave over the stretch dragged along, as deep as the drag is high.  (the \
             tool's own key again)",
            &mut self.tools.stroke,
            &LineBy::ALL,
            |s| s.name().to_string(),
            |s| s.name().to_string(),
        );
        match self.tools.stroke {
            LineBy::Free => {}
            LineBy::Slide => {
                ui.checkbox(&mut self.tools.ease, "Ease").on_hover_text(
                    "A slide leaves and arrives gently, as a finger does, and not straight",
                );
            }
            LineBy::Wave => {
                let rates: Vec<_> = super::shape::rates().collect();
                choice(
                    ui,
                    inline,
                    id("roll-wave"),
                    ("Every", 86.0),
                    "How long one wave is. A whole number of them is fitted in",
                    &mut self.tools.wave,
                    &rates,
                    applause_edit::snap::label,
                    applause_edit::snap::label,
                );
            }
        }
    }

    /// One thing on the strip: as it is on the strip, or as a row of the
    /// menu the strip's end goes into.
    fn item(&mut self, ui: &mut Ui, item: Item, inline: bool, out: &mut Vec<Intent>) {
        let track = self.target.track;
        let id = |name: &'static str| crate::pane::id((name, track));
        match item {
            Item::Hold => choice(
                ui,
                inline,
                id("roll-hold"),
                ("Hold to", 70.0),
                "What a note being drawn or dragged up and down lands on: any pitch, \
                 the notes of the key, or the notes of the chord there. \
                 Hold Alt to go anywhere.  (H)",
                &mut self.tools.hold,
                &Hold::ALL,
                |h| h.name().to_string(),
                |h| hold_short(h).to_string(),
            ),
            Item::Highlight => {
                let on = &mut self.tools.highlight;
                let resp = match inline {
                    true => ui.selectable_label(*on, "Highlight"),
                    false => {
                        let mut on = *on;
                        ui.checkbox(&mut on, "Highlight the scale and chords")
                    }
                }
                .on_hover_text(super::HIGHLIGHT_SAID);
                crate::a11y::toggle(&resp, "Highlight the scale and chords", *on);
                if resp.clicked() {
                    *on = !*on;
                }
            }
            Item::Chords => {
                let tip = "The pencil and the repeat tool write a chord on the note pressed  (C)";
                let chords = match inline {
                    true => ui.selectable_label(self.tools.chords, "Chords"),
                    false => {
                        let mut on = self.tools.chords;
                        ui.checkbox(&mut on, "Write chords")
                    }
                }
                .on_hover_text(tip);
                crate::a11y::toggle(&chords, "Write chords", self.tools.chords);
                if chords.clicked() {
                    self.tools.chords = !self.tools.chords;
                }
                if self.tools.chords {
                    let kinds: Vec<Kind> = (3..=Stamp::MOST)
                        .map(Kind::Key)
                        .chain(Quality::ALL.into_iter().map(Kind::Of))
                        .collect();
                    let stamp = &mut self.tools.stamp;
                    choice(
                        ui,
                        inline,
                        id("roll-chord-kind"),
                        ("", 96.0),
                        "Which chord: the one the key has on that note, or one by name",
                        &mut stamp.kind,
                        &kinds,
                        kind_name,
                        kind_name,
                    );
                    choice(
                        ui,
                        inline,
                        id("roll-chord-inversion"),
                        ("", 64.0),
                        "Which of its notes is at the bottom",
                        &mut stamp.inversion,
                        &[0, 1, 2, 3],
                        |i| inversion_name(i).to_string(),
                        |i| inversion_name(i).to_string(),
                    );
                    choice(
                        ui,
                        inline,
                        id("roll-chord-voicing"),
                        ("", 64.0),
                        "How its notes are spread out",
                        &mut stamp.voicing,
                        &Voicing::ALL,
                        |v| v.name().to_string(),
                        |v| v.name().to_string(),
                    );
                }
            }
            Item::Type => {
                let tip = "Type notes at the playhead from the computer's keyboard: A S D F G H J K \
                    are the white notes from C and W E T Y U the black ones; hold one and press \
                    another for a chord; Z and X change octave, → leaves a rest, Backspace goes \
                    back. A MIDI keyboard writes them too, as hard as it is played  (N)";
                let typing = match inline {
                    true => ui.selectable_label(self.more.typing, "Type"),
                    false => {
                        let mut on = self.more.typing;
                        ui.checkbox(&mut on, "Type notes")
                    }
                }
                .on_hover_text(tip);
                crate::a11y::toggle(&typing, "Type notes from the keyboard", self.more.typing);
                if typing.clicked() {
                    out.push(Intent::act("roll.toggle-step"));
                    if !inline {
                        ui.close();
                    }
                }
            }
            Item::Grid => {
                if let Some(grid) = &self.more.grid {
                    crate::grids::on_a_strip(ui.ctx());
                    out.extend(crate::grids::button(ui, grid));
                }
            }
            Item::Shape => {
                let menu = ui.menu_button("Shape", |ui| {
                    for kind in super::shape::Kind::ALL {
                        if kind == super::shape::Kind::Slides {
                            ui.separator();
                        }
                        let key = format!("Shift+{}", kind.key().to_ascii_uppercase());
                        if ui
                            .add(egui::Button::new(kind.name()).shortcut_text(key))
                            .clicked()
                        {
                            out.push(Intent::act(kind.verb()));
                            ui.close();
                        }
                    }
                    ui.separator();
                    if crate::offer::row_on(ui, "Glue Notes", "note.glue") {
                        out.push(Intent::act("note.glue"));
                    }
                    if crate::offer::row_on(ui, "Play as One Phrase", "note.phrase") {
                        out.push(Intent::act("note.phrase"));
                    }
                    if crate::offer::row_on(ui, "Clear Bends and Modulation", "note.clear-bends") {
                        out.push(Intent::act("note.clear-bends"));
                    }
                });
                menu.response.on_hover_text(
                    "Reshape the selected notes, or the whole clip, with the result heard and \
                     seen as you set it; glue the notes of one pitch together; join them in one \
                     phrase, played as one legato line; or take their bends and \
                     modulation off",
                );
            }
            Item::Rows => choice(
                ui,
                inline,
                id("roll-fold"),
                ("Rows", 96.0),
                "Which rows the roll has: every note, only the notes of the key, or only the \
                 pitches that already have a note on them. A pitch with a note on it always \
                 has a row  (F)",
                &mut self.tools.fold,
                &crate::settings::Fold::ALL,
                |f| f.name().to_string(),
                |f| f.name().to_string(),
            ),
            Item::Behind => {
                let on = !self.more.behind.is_empty();
                let label = match (on, inline) {
                    (true, _) => format!("Behind · {}", self.more.behind.len()),
                    (false, _) => "Behind".to_string(),
                };
                let doc = self.doc;
                let own = self.key();
                let behind = self.more.behind.clone();
                let text = match on {
                    true => egui::RichText::new(label).color(theme::selected()),
                    false => egui::RichText::new(label),
                };
                let menu = ui.menu_button(text, |ui| {
                    let others: Vec<_> = (doc.tracks.iter())
                        .filter(|t| t.id != own && t.id != track && !t.clips.is_empty())
                        .collect();
                    if others.is_empty() {
                        ui.label("No other track has notes");
                        return;
                    }
                    let pick = |n: f64| {
                        Intent::Action("roll.behind".into(), Some(Value::Number(n)))
                    };
                    for t in &others {
                        let mut shown = behind.iter().any(|b| b.track == t.id);
                        if ui.checkbox(&mut shown, &t.name).clicked() {
                            out.push(pick(t.id.get() as f64));
                        }
                    }
                    ui.separator();
                    if ui.button("All of them").clicked() {
                        out.push(pick(-1.0));
                        ui.close();
                    }
                    if ui.add_enabled(on, egui::Button::new("None")).clicked() {
                        out.push(pick(0.0));
                        ui.close();
                    }
                });
                menu.response.on_hover_text(
                    "Other tracks' notes, drawn faintly behind this one's in their track's \
                     colour: what the part is written against. They cannot be pressed  (O)",
                );
            }
            Item::Length if self.tools.tool.line().is_some() => self.strokes(ui, inline),
            Item::Length => {
                use crate::settings::{NoteLen, Tool};
                let lens: Vec<Option<NoteLen>> = [None, Some(NoteLen::Last), Some(NoteLen::Grid)]
                    .into_iter()
                    .chain(NoteLen::FIXED.map(|t| Some(NoteLen::Ticks(t))))
                    .collect();
                let name = |l: Option<NoteLen>| match l {
                    None => "The drag sets it".to_string(),
                    Some(l) => l.name(),
                };
                let short = |l: Option<NoteLen>| match l {
                    None => "Drag".to_string(),
                    Some(l) => l.name(),
                };
                match self.tools.tool {
                    Tool::Repeat => {
                        let mut len = Some(self.tools.repeat);
                        choice(
                            ui,
                            inline,
                            id("roll-repeat-len"),
                            ("Length", 84.0),
                            "How long the notes the repeat tool paints are, which is also how \
                             far apart",
                            &mut len,
                            &lens[1..],
                            name,
                            short,
                        );
                        self.tools.repeat = len.unwrap_or(NoteLen::Grid);
                    }
                    _ => choice(
                        ui,
                        inline,
                        id("roll-pencil-len"),
                        ("Length", 84.0),
                        "How long a note the pencil writes is: as long as the drag, or one \
                         length every time, and then a drag moves the note just put down",
                        &mut self.tools.pencil,
                        &lens,
                        name,
                        short,
                    ),
                }
            }
            Item::Channel => self.channels(ui, out),
            Item::Colour => choice(
                ui,
                inline,
                id("roll-colour"),
                ("Colour", 78.0),
                "What a note's colour tells: how hard, which note, which line of the chords, or \
                 which MIDI channel it is on",
                &mut self.tools.colour,
                &NoteColour::ALL,
                |c| c.name().to_string(),
                |c| c.name().to_string(),
            ),
            Item::Velocities => {
                use crate::settings::VelocityEdit;
                choice(
                    ui,
                    inline,
                    id("roll-velocities"),
                    ("Vel", 128.0),
                    "What dragging one selected note's stalk in the velocity lane does to the \
                     rest of the selection: all by as much, all to one value, or only that one",
                    &mut self.tools.velocity,
                    &VelocityEdit::ALL,
                    |v| v.name().to_string(),
                    |v| v.name().to_string(),
                );
            }
        }
    }

    /// The MIDI channel: of the notes picked out, or of those written next.
    /// Choosing one is for both.
    fn channels(&mut self, ui: &mut Ui, out: &mut Vec<Intent>) {
        let picked = ops::notes::of(self.doc, self.sel);
        let mut held = picked.iter().flat_map(|g| &g.notes).map(|n| n.expression.channel);
        let first = held.next();
        let mixed = held.any(|c| Some(c) != first);
        let now = first.unwrap_or(self.tools.channel);
        let label = match mixed {
            true => "Ch …".to_string(),
            false => format!("Ch {}", now + 1),
        };
        let text = match mixed || now != 0 {
            true => egui::RichText::new(label).color(theme::selected()),
            false => egui::RichText::new(label),
        };
        let menu = ui.menu_button(text, |ui| {
            let mut many = [0usize; CHANNELS as usize];
            let track = self.doc.track(self.target.track);
            for c in track.iter().flat_map(|t| &t.clips).filter(|c| self.open.contains(&c.id)) {
                for n in &c.notes {
                    many[usize::from(n.expression.channel % CHANNELS)] += 1;
                }
            }
            ui.label(match first {
                Some(_) => "Put the selected notes on channel",
                None => "Write notes on channel",
            });
            let on = |channel: u8| Some(Value::Number(f64::from(channel) + 1.0));
            for (channel, many) in (0..).zip(many) {
                let name = match many {
                    0 => format!("{}", channel + 1),
                    1 => format!("{}  ·  1 note", channel + 1),
                    n => format!("{}  ·  {n} notes", channel + 1),
                };
                if ui.radio(!mixed && channel == now, name).clicked() {
                    self.tools.channel = channel;
                    if first.is_some() {
                        out.push(Intent::Action("note.set-channel".into(), on(channel)));
                    }
                    ui.close();
                }
            }
            ui.separator();
            ui.menu_button("Select the notes on", |ui| {
                for (channel, _) in (0..).zip(many).filter(|(_, n)| *n > 0) {
                    if ui.button(format!("Channel {}", channel + 1)).clicked() {
                        out.push(Intent::Action("note.select-channel".into(), on(channel)));
                        ui.close();
                    }
                }
            });
            let mut colours = self.tools.colour == NoteColour::Channel;
            if ui.checkbox(&mut colours, "Colour notes by channel").clicked() {
                self.tools.colour = match colours {
                    true => NoteColour::Channel,
                    false => NoteColour::Plain,
                };
            }
        });
        crate::a11y::button(&menu.response, "MIDI channel");
        menu.response.on_hover_text(
            "The MIDI channel of the selected notes, or with none selected of the notes written \
             next. A plugin with several parts plays each on its own channel, and MIDI files keep \
             them; the built-in instruments play every channel",
        );
    }

    /// What is selected, in a few words: the chord it makes, if it is one.
    fn selection_said(&self, parts: &[Part]) -> String {
        let held: usize = parts
            .iter()
            .filter_map(|p| self.sel.notes(p.clip))
            .map(|s| s.len())
            .sum();
        match held {
            0 => String::new(),
            1 => {
                let one = super::each(parts)
                    .find(|(p, n)| self.sel.notes(p.clip).is_some_and(|s| s.contains(n.id)));
                one.map(|(part, n)| self.describe(part, n))
                    .unwrap_or_default()
            }
            n if n <= MOST_NAMED => {
                let groups = ops::notes::of(self.doc, self.sel);
                let first = groups.first().and_then(|g| {
                    let at = g.notes.iter().map(|n| n.start).min()?;
                    Some(self.clip_start(g.clip) + at)
                });
                let key = first.and_then(|at| self.ground().key_at(at));
                match ops::chords::name(&groups, key) {
                    Some(name) => format!("{name}  ·  {n} notes"),
                    None => format!("{n} notes"),
                }
            }
            n => format!("{n} notes"),
        }
    }
}

fn hold_short(h: Hold) -> &'static str {
    match h {
        Hold::Off => "Any note",
        Hold::Key => "The key",
        Hold::Chord => "The chord",
    }
}

fn kind_name(k: Kind) -> String {
    match k {
        Kind::Key(3) => "Triad of the key".into(),
        Kind::Key(4) => "Seventh of the key".into(),
        Kind::Key(5) => "Ninth of the key".into(),
        Kind::Key(n) => format!("{n} notes of the key"),
        // On C, so the list reads as chords and not as suffixes.
        Kind::Of(q) => Chord::new(PitchClass(0), q).name(None),
    }
}

fn inversion_name(i: u8) -> &'static str {
    match i {
        0 => "Root",
        1 => "1st inv.",
        2 => "2nd inv.",
        _ => "3rd inv.",
    }
}

/// A note's body colour, unselected, as the colour switch has it. `voice` is
/// which line of its chord the note is, where that has been worked out.
pub(super) fn body(colour: NoteColour, n: &Note, voice: Option<u8>) -> Color32 {
    let shade = 0.45 + 0.55 * n.velocity.clamp(0.0, 1.0);
    match colour {
        NoteColour::Plain => theme::roll_note().gamma_multiply(shade),
        NoteColour::Velocity => heat(n.velocity),
        // Round the circle of fifths, so notes a fifth apart are neighbours
        // in colour as they are in sound.
        NoteColour::Note => wheel((n.pitch % 12) as f32 * 7.0 % 12.0 / 12.0).gamma_multiply(shade),
        NoteColour::Voice => {
            const LINES: [f32; 5] = [0.07, 0.52, 0.78, 0.33, 0.62];
            let hue = LINES[(voice.unwrap_or(0) as usize).min(LINES.len() - 1)];
            wheel(hue).gamma_multiply(shade)
        }
        // Neighbours far apart, and no two of the sixteen the same.
        NoteColour::Channel => {
            let hue = f32::from(n.expression.channel) * 7.0 % 16.0 / 16.0;
            wheel((hue + 0.55).fract()).gamma_multiply(shade)
        }
    }
}

/// The channel of a note that is not on the first, at its end, where there is
/// room for it past its name.
pub(super) fn channel_mark(p: &egui::Painter, r: Rect, n: &Note) {
    if n.expression.channel == 0 || r.width() < CHANNEL_W || r.height() < super::NOTE_LABEL_H {
        return;
    }
    p.text(
        pos2(r.max.x - 3.0, r.center().y),
        Align2::RIGHT_CENTER,
        n.expression.channel + 1,
        FontId::proportional((r.height() - 3.0).clamp(7.0, 9.0)),
        theme::note_ink().gamma_multiply(0.75),
    );
}

/// A hue as a note's colour: bright enough for the dark ink written on notes,
/// in any theme.
pub(super) fn wheel(hue: f32) -> Color32 {
    egui::ecolor::Hsva::new(hue, 0.5, 0.88, 1.0).into()
}

/// Soft to hard as blue through green to red.
fn heat(velocity: f32) -> Color32 {
    let v = velocity.clamp(0.0, 1.0);
    // Two thirds of the way round the wheel at nothing, none at full.
    egui::ecolor::Hsva::new(0.62 * (1.0 - v), 0.45 + 0.25 * v, 0.9, 1.0).into()
}

/// A stalk or a legend's sample of the same, for anything else that shows a
/// note by its colour.
#[allow(dead_code)]
pub(super) fn swatch(p: &egui::Painter, at: egui::Pos2, c: Color32) {
    p.text(at, Align2::LEFT_CENTER, "■", FontId::proportional(10.0), c);
}
