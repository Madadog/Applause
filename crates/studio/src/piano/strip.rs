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
use applause_edit::ops::tuned::LIMITS;
use applause_model::clip::Clip;
use applause_model::note::{Note, CHANNELS};

use super::{Part, Roll};
use crate::intent::Intent;
use crate::settings::{LineBy, NoteColour, Tool};
use crate::theme;
use crate::transport::switch;

/// How tall the strip is.
pub const STRIP_H: f32 = 24.0;

/// A roll shorter than this keeps its rows and goes without the strip.
pub(super) const MIN_ROLL_H: f32 = 150.0;

/// More selected notes than this are not asked what chord they make: nobody
/// has that many fingers, and the asking is paid for every frame.
const MOST_NAMED: usize = 12;

/// What is on the strip, in the order it is drawn: what a new note is like,
/// what is done to the notes there are, and what is seen of them, with a line
/// between the three.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Item {
    Grid,
    Length,
    Hold,
    Chords,
    /// Which chord, while they are written. Apart from the switch, so that what turned
    /// them on stays where it is to turn them off.
    Chord,
    Tuning,
    Type,
    Channel,
    Shape,
    Velocities,
    Hear,
    Show,
}

impl Item {
    const ALL: [Item; 12] = [
        Item::Grid,
        Item::Length,
        Item::Hold,
        Item::Chords,
        Item::Chord,
        Item::Tuning,
        Item::Type,
        Item::Channel,
        Item::Shape,
        Item::Velocities,
        Item::Hear,
        Item::Show,
    ];

    /// The most wanted first. Where the roll is too narrow for all of it, the
    /// last of these go into the **More** menu at its end rather than off the
    /// edge.
    const WANTED: [Item; 12] = [
        Item::Grid,
        Item::Show,
        Item::Shape,
        Item::Hold,
        Item::Chords,
        Item::Chord,
        Item::Length,
        Item::Tuning,
        Item::Hear,
        Item::Type,
        Item::Channel,
        Item::Velocities,
    ];

    /// Which of the three it is about.
    fn group(self) -> u8 {
        match self {
            Item::Shape | Item::Velocities | Item::Hear => 1,
            Item::Show => 2,
            _ => 0,
        }
    }
}

/// The narrowest note with its channel on it.
const CHANNEL_W: f32 = 44.0;

/// The room the **More** button wants, and what the selection is, where the
/// roll is wide enough to have both that and most of the strip.
const MORE_W: f32 = 56.0;
/// The choice of which line the Modulation tool draws.
const WHICH_W: f32 = 122.0;
/// The choice of how far ratios go.
const LIMIT_W: f32 = 92.0;
const SAID_W: f32 = 150.0;
const WIDE: f32 = 760.0;

/// The line between two groups, and the space after it.
const LINE_W: f32 = 11.0;

/// The space after an item.
const BETWEEN: f32 = 5.0;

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
    /// next one fits: a button by what it says, and a choice by a guess on the
    /// generous side, since an item that is in the menu is still there and one
    /// that is cut off is not.
    fn item_w(&self, ui: &Ui, item: Item) -> f32 {
        let font = egui::TextStyle::Small.resolve(ui.style());
        let button = |says: &str| {
            let says = ui.painter().layout_no_wrap(says.into(), font.clone(), theme::text());
            says.size().x + 2.0 * ui.spacing().button_padding.x + BETWEEN
        };
        match item {
            Item::Hold if self.tools.hold == Hold::Ratio => 152.0 + LIMIT_W,
            Item::Hold => 152.0,
            Item::Tuning => button(&format!("{} ▾", self.tuned_said())),
            Item::Chords => button("Chords"),
            Item::Chord => 256.0,
            Item::Type => button("Type notes"),
            Item::Grid => match &self.more.grid {
                Some(grid) => button(&format!("Note grid {} ▾", grid.size())),
                None => 0.0,
            },
            Item::Shape => button("Shape ▾"),
            Item::Hear => button("Hear"),
            Item::Show => button(&format!("{} ▾", self.shown())),
            Item::Length if self.tools.line().is_some() => {
                let which = if self.tools.tool == Tool::Modulation { WHICH_W } else { 0.0 };
                which
                    + match self.tools.stroke {
                        LineBy::Free => 136.0,
                        LineBy::Slide => 188.0,
                        LineBy::Wave => 256.0,
                    }
            }
            Item::Length => 150.0,
            Item::Channel => match self.unseen() {
                0 => button("Channel 16 ▾"),
                n => button(&format!("Channel 16 · {n} hidden ▾")),
            },
            Item::Velocities => 206.0,
        }
    }

    /// The **Show** button: with what is not as it is at first, so that rows
    /// that are gone and notes that are another track's are accounted for.
    fn shown(&self) -> String {
        use crate::settings::Fold;
        let mut said = "Show".to_string();
        match self.tools.fold {
            Fold::Off => {}
            Fold::Key => said += " · key's rows",
            Fold::Used => said += " · used rows",
        }
        match self.more.behind.len() {
            0 => {}
            n => said += &format!(" · {n} behind"),
        }
        said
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
            pos2(rect.min.x + gutter_w + 6.0, rect.min.y + 2.0),
            pos2(rect.max.x - 6.0, rect.max.y - 2.0),
        );
        if inner.width() < 60.0 {
            return Vec::new();
        }
        // Which of it fits: the most wanted first, until one does not, and
        // from there on everything is in the menu (so the menu is the end of
        // one list, and not whichever items happened to be narrow).
        // A drum roll has what is about hits: where they land, their
        // reshaping, and how their stalks go together. Its tools and its
        // lanes are down its own column.
        let mut items: Vec<Item> = match self.kit {
            Some(_) => vec![Item::Grid, Item::Channel, Item::Shape, Item::Velocities, Item::Hear],
            None => Item::ALL.to_vec(),
        };
        items.retain(|i| *i != Item::Chord || self.tools.chords);
        // Nothing of these is done to drums.
        if self.on_drums() {
            items.retain(|i| !matches!(i, Item::Hold | Item::Chords | Item::Chord));
        }
        let wanted = Item::WANTED.into_iter().filter(|i| items.contains(i));
        let lines = items.windows(2).filter(|w| w[0].group() != w[1].group()).count();
        // A row of the timeline is for writing: what is selected is said where that leaves room.
        let said_w = if inner.width() > WIDE && !self.more.in_row { SAID_W } else { 0.0 };
        let mut left = inner.width() - LINE_W * lines as f32 - said_w;
        let whole = left;
        let all: f32 = items.iter().map(|i| self.item_w(ui, *i)).sum();
        let room = |left: f32, w: f32, last: bool| match last {
            true => w <= left,
            false => w + MORE_W <= left,
        };
        let mut here = Vec::with_capacity(items.len());
        for (i, item) in wanted.enumerate() {
            let w = self.item_w(ui, item);
            if !room(left, w, i + 1 == items.len() || all <= whole) {
                break;
            }
            left -= w;
            here.push(item);
        }
        let rest = here.len() < items.len();
        left += said_w - if rest { MORE_W } else { 0.0 };
        // What the selection is, at the right, where it does not move as
        // the switches come and go, if that leaves room for it.
        let said = self.selection_said(parts);
        if !said.is_empty() {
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
        ui.spacing_mut().item_spacing.x = BETWEEN;
        ui.spacing_mut().interact_size.y = inner.height();

        let mut out = Vec::new();
        let mut group = None;
        for item in items.iter().filter(|i| here.contains(i)) {
            if group.replace(item.group()).is_some_and(|g| g != item.group()) {
                ui.separator();
            }
            self.item(&mut ui, *item, true, &mut out);
        }
        if rest {
            let more = ui.menu_button("More ▾", |ui| {
                ui.style_mut().override_text_style = None;
                for item in items.iter().filter(|i| !here.contains(i)) {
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
        if self.tools.tool == Tool::Modulation {
            choice(
                ui,
                inline,
                id("roll-line-of"),
                ("Line", 88.0),
                "Which line the tool draws in a note: its own modulation, or how hard its key is \
                 pressed, which goes to plugins as that key's own aftertouch",
                &mut self.tools.pressure,
                &[false, true],
                |p| line_of(p).to_string(),
                |p| line_of(p).to_string(),
            );
        }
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
            Item::Hold => {
                choice(
                    ui,
                    inline,
                    id("roll-hold"),
                    ("Hold to", 70.0),
                    "What a note being drawn or dragged up and down lands on: any pitch, \
                     the notes of the key, the notes of the chord there, or exact ratios \
                     from the lowest note that sounds there. \
                     Hold Alt to go anywhere.  (H)",
                    &mut self.tools.hold,
                    &Hold::ALL,
                    |h| h.name().to_string(),
                    |h| hold_short(h).to_string(),
                );
                if self.tools.hold == Hold::Ratio {
                    let limits: Vec<u8> = LIMITS.iter().map(|l| l.0 as u8).collect();
                    choice(
                        ui,
                        inline,
                        id("roll-limit"),
                        ("", 76.0),
                        "How far the ratios go: the largest odd number in one",
                        &mut self.tools.limit,
                        &limits,
                        |l| match LIMITS.iter().find(|x| x.0 == u32::from(l)) {
                            Some((_, about)) => format!("Up to {l}: {about}"),
                            None => format!("Up to {l}"),
                        },
                        |l| format!("up to {l}"),
                    );
                }
            }
            Item::Tuning => self.tunings(ui, inline, out),
            Item::Hear => {
                let tip = "Notes are heard as they are pressed, written and moved: of many moved \
                    together, the first note or chord. Off, only the keyboard beside them is";
                let on = &mut self.tools.hear;
                let resp = match inline {
                    true => switch(ui, *on, "Hear"),
                    false => {
                        let mut on = *on;
                        ui.checkbox(&mut on, "Hear notes as they are written and moved")
                    }
                }
                .on_hover_text(tip);
                crate::a11y::toggle(&resp, "Hear notes", *on);
                if resp.clicked() {
                    *on = !*on;
                }
            }
            Item::Show => {
                let said = self.shown();
                let text = match said == "Show" {
                    true => egui::RichText::new(format!("{said} ▾")),
                    false => egui::RichText::new(format!("{said} ▾")).color(theme::selected()),
                };
                let (menu, _) = crate::transport::staying(text).ui(ui, |ui| {
                    ui.style_mut().override_text_style = None;
                    self.shows(ui, out);
                });
                crate::a11y::button(&menu, "Show in the roll");
                menu.on_hover_text(
                    "What is seen of the notes: which rows there are, the key and the chords \
                     behind them, other tracks' notes, and what the colours tell",
                );
            }
            Item::Chords => {
                let tip = "The pencil and the repeat tool write a chord on the note pressed  (C)";
                let chords = match inline {
                    true => switch(ui, self.tools.chords, "Chords"),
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
            }
            Item::Chord => {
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
            Item::Type => {
                let tip = "Type notes at the playhead from the computer's keyboard: Z X C V B N M \
                    are the white notes from C with the black ones above them, Q W E R T Y U the \
                    octave over that; hold one and press another for a chord; [ and ] change octave, → leaves a rest, Backspace goes \
                    back. A MIDI keyboard writes them too, as hard as it is played  (N)";
                let typing = match inline {
                    true => switch(ui, self.more.typing, "Type notes"),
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
                let menu = ui.menu_button("Shape ▾", |ui| {
                    ui.style_mut().override_text_style = None;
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
                    if crate::offer::row_on(ui, "Copy the Groove", "clip.copy-groove") {
                        out.push(Intent::act("clip.copy-groove"));
                    }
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
                crate::a11y::button(&menu.response, "Shape");
                menu.response.on_hover_text(
                    "Reshape the selected notes, or the whole clip, with the result heard and \
                     seen as you set it; glue the notes of one pitch together; join them in one \
                     phrase, played as one legato line; or take their bends and \
                     modulation off",
                );
            }
            Item::Length if self.tools.line().is_some() => self.strokes(ui, inline),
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
            Item::Velocities => {
                use crate::settings::VelocityEdit;
                choice(
                    ui,
                    inline,
                    id("roll-velocities"),
                    ("Velocities", 128.0),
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

    /// What the **Show** menu has in it.
    fn shows(&mut self, ui: &mut Ui, out: &mut Vec<Intent>) {
        let track = self.target.track;
        let id = |name: &'static str| crate::pane::id((name, track));
        choice(
            ui,
            false,
            id("roll-fold"),
            ("Rows", 96.0),
            "Which rows the roll has: every note, only the notes of the key, or only the \
             pitches that already have a note on them. A pitch with a note on it always \
             has a row  (F)",
            &mut self.tools.fold,
            &crate::settings::Fold::ALL,
            |f| f.name().to_string(),
            |f| f.name().to_string(),
        );
        let on = !self.more.behind.is_empty();
        let label = match on {
            true => format!("Other tracks behind: {}", self.more.behind.len()),
            false => "Other tracks behind".to_string(),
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
        let unseen = self.unseen();
        let text = match unseen {
            0 => egui::RichText::new("MIDI channels"),
            n => egui::RichText::new(format!("MIDI channels: {n} hidden")).color(theme::selected()),
        };
        let (menu, _) = crate::transport::staying_under(text).ui(ui, |ui| {
            let many = self.on_channels();
            for channel in (0..CHANNELS).filter(|c| many[usize::from(*c)] > 0) {
                let mut shown = self.hidden() & 1 << channel == 0;
                if ui.checkbox(&mut shown, format!("Channel {}", channel + 1)).clicked() {
                    self.show_channel(channel, shown, &many);
                }
            }
            ui.separator();
            if ui.add_enabled(unseen > 0, egui::Button::new("All of them")).clicked() {
                self.state.hidden = 0;
                ui.close();
            }
        });
        menu.on_hover_text(
            "Which MIDI channels' notes are shown. Those that are not still play, and nothing \
             done to the selection touches them",
        );
        choice(
            ui,
            false,
            id("roll-colour"),
            ("Colour", 78.0),
            "What a note's colour tells: how hard, which note, which line of the chords, or \
             which MIDI channel it is on",
            &mut self.tools.colour,
            &NoteColour::ALL,
            |c| c.name().to_string(),
            |c| c.name().to_string(),
        );
        let mut on = self.tools.highlight;
        let resp = ui.checkbox(&mut on, "Highlight the scale and chords");
        if resp.on_hover_text(super::HIGHLIGHT_SAID).clicked() {
            self.tools.highlight = on;
        }
    }

    /// How many of the notes in the clips that are open are on each channel.
    fn on_channels(&self) -> [usize; CHANNELS as usize] {
        let mut many = [0; CHANNELS as usize];
        let kit = self.kit.into_iter().flat_map(|k| k.tracks());
        let mut tracks: Vec<_> = kit.chain([self.target.track]).collect();
        tracks.sort_unstable();
        tracks.dedup();
        let tracks = tracks.into_iter().filter_map(|id| self.doc.track(id));
        let open = |c: &&Clip| c.id == self.target.clip || self.open.contains(&c.id);
        for n in tracks.flat_map(|t| &t.clips).filter(open).flat_map(|c| &c.notes) {
            many[usize::from(n.expression.channel % CHANNELS)] += 1;
        }
        many
    }

    /// How many channels have notes here that are not shown.
    fn unseen(&self) -> usize {
        match self.hidden() {
            0 => 0,
            hidden => {
                let many = self.on_channels();
                (0..CHANNELS).filter(|c| hidden & 1 << c != 0 && many[usize::from(*c)] > 0).count()
            }
        }
    }

    /// Show a channel's notes, or do not. The one that is written on is always
    /// shown: hiding it, the next with notes that is shown is written on.
    fn show_channel(&mut self, channel: u8, shown: bool, many: &[usize; CHANNELS as usize]) {
        let bit = 1 << channel;
        if shown {
            self.state.hidden &= !bit;
            return;
        }
        // It may have been there only for being written on.
        self.state.hidden = self.hidden() | bit;
        if self.tools.channel == channel {
            let seen = |c: &u8| self.state.hidden & 1 << c == 0;
            let with = (0..CHANNELS).filter(seen).find(|c| many[usize::from(*c)] > 0);
            match with.or((0..CHANNELS).find(seen)) {
                Some(next) => self.tools.channel = next,
                // Not the last of them.
                None => self.state.hidden &= !bit,
            }
        }
    }

    /// The channel of what is selected, looked up when that or the song has changed
    /// and not in every frame.
    fn on_channel(&mut self) -> super::OnChannel {
        let sets = self.sel.notes_by_clip();
        let mark = sets.fold(0, |h: u64, (clip, set)| h ^ super::mark(set).wrapping_add(clip.get()));
        let seen = Some((self.more.revision, mark));
        if self.state.picked.channel.seen != seen {
            let picked = ops::notes::of(self.doc, self.sel);
            let mut held = picked.iter().flat_map(|g| &g.notes).map(|n| n.expression.channel);
            let first = held.next();
            let mixed = held.any(|c| Some(c) != first);
            self.state.picked.channel = super::OnChannel { seen, first, mixed };
        }
        self.state.picked.channel
    }

    /// The MIDI channel: of the notes picked out, or of those written next.
    /// Choosing one is for both.
    fn channels(&mut self, ui: &mut Ui, out: &mut Vec<Intent>) {
        let super::OnChannel { first, mixed, .. } = self.on_channel();
        let now = first.unwrap_or(self.tools.channel);
        let away = match self.unseen() {
            0 => String::new(),
            n => format!(" · {n} hidden"),
        };
        let label = match mixed {
            true => format!("Channel …{away} ▾"),
            false => format!("Channel {}{away} ▾", now + 1),
        };
        let text = match mixed || now != 0 || !away.is_empty() {
            true => egui::RichText::new(label).color(theme::selected()),
            false => egui::RichText::new(label),
        };
        // It stays, for several channels to be ticked.
        let (menu, _) = crate::transport::staying(text).ui(ui, |ui| {
            ui.style_mut().override_text_style = None;
            // The ticks stand at the far side of it.
            ui.set_max_width(240.0);
            let many = self.on_channels();
            ui.label(match first {
                Some(_) => "Put the selected notes on channel",
                None => "Write notes on channel",
            });
            let on = |channel: u8| Some(Value::Number(f64::from(channel) + 1.0));
            for (channel, here) in (0..).zip(many) {
                let name = match here {
                    0 => format!("{}", channel + 1),
                    1 => format!("{}  ·  1 note", channel + 1),
                    n => format!("{}  ·  {n} notes", channel + 1),
                };
                ui.horizontal(|ui| {
                    if ui.radio(!mixed && channel == now, name).clicked() {
                        self.tools.channel = channel;
                        // What is put on it is to be seen there.
                        self.state.hidden &= !(1 << channel);
                        if first.is_some() {
                            out.push(Intent::Action("note.set-channel".into(), on(channel)));
                        }
                        ui.close();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut shown = self.hidden() & 1 << channel == 0;
                        let r = ui.checkbox(&mut shown, "");
                        crate::a11y::toggle(&r, &format!("Show channel {}", channel + 1), shown);
                        if r.on_hover_text("Show the notes on this channel. Hidden, they still play")
                            .clicked()
                        {
                            self.show_channel(channel, shown, &many);
                        }
                    });
                });
            }
            ui.separator();
            let all = egui::Button::new("Show every channel");
            if ui.add_enabled(self.hidden() != 0, all).clicked() {
                self.state.hidden = 0;
                ui.close();
            }
            let only = egui::Button::new(format!("Show channel {} alone", now + 1));
            if ui.add_enabled(!mixed, only).clicked() {
                self.tools.channel = now;
                self.state.hidden = !(1 << now);
                ui.close();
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
        crate::a11y::button(&menu, "MIDI channel");
        menu.on_hover_text(
            "The MIDI channel of the selected notes, or with none selected of the notes written \
             next. A plugin with several parts plays each on its own channel, and MIDI files keep \
             them; the built-in instruments play every channel. The ticks show and hide a \
             channel's notes, which play either way",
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
                let all = one.map(|(part, n)| self.describe(part, n)).unwrap_or_default();
                // There is room for two lines. What is written on the note is beside it,
                // and the whole of it is said where the pointer is over the note.
                let lines = all.lines().filter(|l| !l.starts_with('“'));
                lines.take(2).collect::<Vec<_>>().join("\n")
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

fn line_of(pressure: bool) -> &'static str {
    match pressure {
        true => "Pressure",
        false => "Modulation",
    }
}

fn hold_short(h: Hold) -> &'static str {
    match h {
        Hold::Off => "Any note",
        Hold::Key => "The key",
        Hold::Chord => "The chord",
        Hold::Ratio => "Ratios",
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
