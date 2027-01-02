//! **The mixer** — a strip per track, plus the master.
//!
//! Almost entirely *continuous*: a fader, a panner, a meter. So this is where the
//! gesture rule from [`crate::intent`] matters most — a drag opens with
//! [`Intent::Command`] and continues with [`Intent::Amend`], so the whole drag
//! is one undo entry while being audible the entire time.
//!
//! # Why a fader is not `ui.add(Slider::new(…))`
//!
//! 1. A fader's travel is not linear in dB: the top third covers −12…+6,
//!    because that is where mixing decisions are made.
//! 2. The meter is in the fader's own well: the level and the handle are read
//!    against one scale, and the handle's line goes across both.
//! 3. A stock slider reports "the value changed", which cannot distinguish the
//!    first frame of a drag from the fiftieth — and that distinction is what
//!    the undo grouping is made of.
//!
//! # A strip, top to bottom
//!
//! In signal order: the name; where it records from (an audio track's input
//! picker — see [`crate::device::Inputs`]); the input stage (trim and
//! polarity); the
//! processor box ([`crate::rack`]); the two shelves; the sends; the pan and the width; the
//! fader, with the meter in it;
//! mute, solo and arm; and where the output goes. The master strip ([`master`])
//! has a processor box like any other, and the monitor section where a channel
//! has its output.

mod master;

use std::collections::BTreeMap;

use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, Ui};

use applause_edit::action::Edit;
use applause_edit::ops::groups::Shown;
use applause_edit::Selection;
use applause_model::automation::AutomationTarget;
use applause_model::document::Document;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::prefs::SessionPrefs;
use applause_model::plugin::PluginSlot;
use applause_model::routing::{Route, RoutingCommand, Send};
use applause_model::track::{pair_name, LAST_PAIR, Shelf, Track, TrackCommand, TrackKind};

use crate::clicks::Twice as _;
use crate::intent::{self, Intent};
use crate::rack::Asked;
use crate::strip::{Along, Controls};
use crate::theme;

pub use master::master_id;

/// Where a track goes that is only there to compare the song with.
const REFERENCE: &str = "Reference, not in the song";

/// Where a track goes that is not in the song: a reference, or one that goes straight to
/// other outputs of the sound card.
pub(crate) fn past_the_song(t: &Track) -> Option<String> {
    match t.reference {
        true => Some(REFERENCE.to_string()),
        false => t.outputs.map(pair_name),
    }
}

/// What makes the track go to `route`, and be in the song if it was not.
pub(crate) fn into_song(t: &Track, route: Route) -> Vec<applause_model::Command> {
    let id = t.id;
    let mut cmds: Vec<applause_model::Command> = Vec::new();
    if t.reference {
        cmds.push(TrackCommand::SetReference { id, on: false }.into());
    }
    if t.outputs.is_some() {
        cmds.push(TrackCommand::SetOutputs { id, pair: None }.into());
    }
    if t.route != route {
        cmds.push(RoutingCommand::SetRoute { id, route }.into());
    }
    cmds
}

/// One strip's width in points at 1× zoom. Wide enough for a readable name at
/// the default font and for the gain and the peak to sit side by side.
pub const STRIP_W: f32 = 78.0;
/// The gap between two strips.
const GAP: f32 = 2.0;
/// What one strip costs along the console at 1× — the width the cull counts in.
const PITCH: f32 = STRIP_W + GAP;
/// The fader track's height at 1×.
const FADER_H: f32 = 132.0;
/// The mixer panel's default height: one strip with one send row, plus the
/// panel's own padding.
pub const PANEL_H: f32 = FADER_H + 136.0 + SHELF_H - 6.0 + PAN_H + SOURCE_H + 1.0;
/// The shortest the panel may be dragged.
///
/// **Derived, not chosen**: a strip with the smallest fader worth having, the
/// fewest chain rows worth showing, and room for the console's scrollbar. Any
/// shorter and the panel would be smaller than anything it can draw.
pub const MIN_PANEL_H: f32 = MIN_STRIP_H + SCROLLBAR;

/// The shortest a strip can be drawn: minimum fader, minimum chain, chrome.
const MIN_STRIP_H: f32 = PAD
    + NAME_H
    + 2.0
    + SOURCE_H
    + 1.0
    + INPUT_H
    + 2.0
    + (crate::rack::MIN_ROWS as f32 * crate::rack::ROW_H + crate::rack::PAD)
    + 2.0
    + MIN_SHELF_H
    + 2.0
    + SEND_H
    + 4.0
    + PAN_H
    + 6.0
    + MIN_FADER_H
    + (DB_H + TOGGLE_H + ROUTE_H + PAD);
/// How far the console may be zoomed **horizontally**. The vertical extent is
/// the panel's, dragged from its top edge. Below the floor a name is
/// unreadable; above the ceiling two strips fill the window.
pub const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.6..=2.2;

// The strip's vertical furniture, in points and **not** scaled by the zoom:
// height comes from the panel, so these are a fixed budget and the fader gets
// whatever is left.
const PAD: f32 = 3.0;
const NAME_H: f32 = 16.0;
/// The band of a track's colour along the top of its strip, in the padding
/// above the name.
const COLOUR_BAND_H: f32 = PAD;
/// Where an audio track records from: the input picker, at the top of the
/// strip because that is where the signal comes in.
const SOURCE_H: f32 = 12.0;
/// The input stage: trim and polarity, above the processor box because that is
/// where they sit in the signal.
const INPUT_H: f32 = 12.0;
/// The curve of the two shelves, under the processor box, since they come after
/// it: as tall as it gets, and as short.
const SHELF_H: f32 = 32.0;
const MIN_SHELF_H: f32 = 16.0;
/// One send, under those.
const SEND_H: f32 = 12.0;
/// The most send rows the console asks for, the last of them the one that
/// adds a send. A strip with more sends than fit says how many more.
const MAX_SEND_ROWS: usize = 4;
/// The pan and, under it, the width.
const PAN_H: f32 = 16.0;
const DB_H: f32 = 14.0;
/// How far in from the strip's edges the fader is.
const FADER_IN: f32 = 6.0;
const TOGGLE_H: f32 = 15.0;
/// Where the output goes, at the foot of the strip.
const ROUTE_H: f32 = 14.0;
/// How far an input trim reaches either way, which is what the verb allows.
const TRIM_DB: f32 = 24.0;
/// How wide the polarity and pre/post chips are.
const CHIP_W: f32 = 16.0;
/// Below this a fader is a line you cannot set a level on, so the strip stops
/// shrinking and the console scrolls instead.
const MIN_FADER_H: f32 = 36.0;
/// How wide the button after the last strip is, at 1×.
const ADD_W: f32 = 28.0;
/// What the line between the channels and the master takes.
const LINE_W: f32 = 6.0;
/// Room for the console's horizontal scrollbar, which lives inside the panel's
/// height. See the note in [`Mixer::show`].
const SCROLLBAR: f32 = 14.0;

/// A strip, or the add-track button, as somewhere to drop what the sidebar
/// is dragging: outlined while something it takes is over it, and the drop on
/// release. See [`crate::sidebar::accepts`].
fn drop_target(
    ui: &Ui,
    rect: Rect,
    onto: crate::sidebar::Onto,
    kind: Option<applause_model::track::TrackKind>,
) -> Option<Intent> {
    let what = crate::sidebar::dragging(ui.ctx())?;
    let over = ui
        .input(|i| i.pointer.latest_pos())
        .is_some_and(|p| rect.contains(p) && !crate::drops::covered(ui, p));
    if !over {
        return None;
    }
    if !crate::sidebar::accepts(&what, kind) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::NoDrop);
        return None;
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Copy);
    let p = ui.painter();
    p.rect_filled(rect, 3.0, theme::selected().gamma_multiply(0.12));
    p.rect_stroke(
        rect.shrink(1.0),
        3.0,
        Stroke::new(1.5, theme::selected()),
        egui::StrokeKind::Inside,
    );
    let what = crate::sidebar::released(ui.ctx())?;
    Some(Intent::Drop { what, onto })
}

/// A meter readout clicked: one strip's (`None` is the master), or all.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reset {
    One(Option<TrackId>),
    All,
}

/// Where everything in a strip goes, for one console width and height. One
/// place, so the master strip agrees with the channels beside it.
#[derive(Clone, Copy, Debug)]
struct Geometry {
    /// Painted width, and the width one strip costs along the console.
    w: f32,
    pitch: f32,
    /// The processor box, and how many rows fit.
    rack_rows: usize,
    rack_h: f32,
    /// How many send rows fit, the last of them the one that adds.
    send_rows: usize,
    /// Top-relative offsets.
    source_y: f32,
    input_y: f32,
    rack_y: f32,
    shelves_y: f32,
    shelves_h: f32,
    sends_y: f32,
    pan_y: f32,
    fader_y: f32,
    fader_h: f32,
    /// The whole strip.
    total: f32,
}

impl Geometry {
    /// Lay a strip out for `available` points of height at `zoom` width.
    ///
    /// `want_rows` and `want_sends` are what the *document* wants; what comes
    /// back is what fits, because a panel dragged short must lose send and
    /// chain rows rather than the fader. Sends go first: the routing matrix
    /// shows every one of them, and nothing else shows the chain.
    fn new(zoom: f32, available: f32, want_rows: usize, want_sends: usize) -> Self {
        let chrome_below = DB_H + TOGGLE_H + ROUTE_H + PAD;
        let source_y = PAD + NAME_H + 2.0;
        let input_y = source_y + SOURCE_H + 1.0;
        let rack_y = input_y + INPUT_H + 2.0;
        // Above the fader: the name, the input, the box, the sends, the pan,
        // and the gaps between.
        let above = |rows: usize, sends: usize| {
            rack_y
                + crate::rack::height(rows)
                + 2.0
                + MIN_SHELF_H
                + 2.0
                + sends as f32 * SEND_H
                + 4.0
                + PAN_H
                + 6.0
        };

        // The height the *contents* may use. The console's horizontal scrollbar
        // lives inside the panel, so it comes off here rather than off the
        // allocation — see `total`.
        let usable = (available - SCROLLBAR).max(MIN_FADER_H + chrome_below);

        // Shed send rows and then chain rows until the fader has room, never
        // below the minimum either is worth having at all.
        let short = |rows, sends| usable - above(rows, sends) - chrome_below < MIN_FADER_H;
        let (mut rows, mut sends) = (want_rows, want_sends.max(1));
        while sends > 1 && short(rows, sends) {
            sends -= 1;
        }
        while rows > crate::rack::MIN_ROWS && short(rows, sends) {
            rows -= 1;
        }
        // What is over is the fader's, but for what the curve needs to be drawn
        // as tall as it likes, which it gets by and by.
        let over = (usable - above(rows, sends) - chrome_below - MIN_FADER_H).max(0.0);
        let shelves_h = (MIN_SHELF_H + over * 0.3).min(SHELF_H);
        let fader_y = above(rows, sends) + shelves_h - MIN_SHELF_H;
        let fader_h = (usable - fader_y - chrome_below).max(MIN_FADER_H);
        let shelves_y = rack_y + crate::rack::height(rows) + 2.0;
        let sends_y = shelves_y + shelves_h + 2.0;
        Geometry {
            w: STRIP_W * zoom,
            pitch: PITCH * zoom,
            rack_rows: rows,
            rack_h: crate::rack::height(rows),
            send_rows: sends,
            source_y,
            input_y,
            rack_y,
            shelves_y,
            shelves_h,
            sends_y,
            pan_y: sends_y + sends as f32 * SEND_H + 4.0,
            fader_y,
            fader_h,
            // **Exactly the height it was given**, not the height its contents
            // came to: a bottom panel shrinks to fit its content, so a strip
            // any shorter than the panel would shrink the panel frame after
            // frame.
            total: available.max(fader_y + fader_h + chrome_below),
        }
    }
}

/// The dB range a fader spans, and the curve it spans it with — both from the
/// **model**, so a fader and a gain lane agree. See
/// [`AutomationTarget::travel`].
const FADER: AutomationTarget = AutomationTarget::TrackGain;
/// A send's travel: shut at the foot, where a fader's now goes on down to
/// off. (Whichever track it goes to: the travel is the same.)
const SEND: AutomationTarget = AutomationTarget::SendLevel {
    dest: applause_model::ids::TrackId(0),
};
#[cfg(test)]
const DB_MIN: f32 = applause_model::automation::GAIN_MIN as f32;
#[cfg(test)]
const DB_MAX: f32 = applause_model::automation::GAIN_MAX as f32;

/// Everything the mixer reads.
pub struct Mixer<'a> {
    pub doc: &'a Document,
    pub sel: &'a Selection,
    /// How many insert slots every strip's processor box shows — one number for
    /// the whole console, so the faders line up. See [`crate::rack`].
    pub rack_rows: usize,
    /// Where each track's chain is scrolled to, for the few that are longer
    /// than the box.
    pub rack_scroll: &'a BTreeMap<TrackId, usize>,
    /// Processors this build could not load.
    pub marks: &'a crate::apart::Marks,
    /// Processors with an editor window open.
    pub editors: &'a [ProcessorId],
    /// Every strip's meter and the master's, already moved on to this frame —
    /// see [`crate::meter`]. An armed audio strip meters what it is about to
    /// record rather than what it is playing back, so "is the microphone
    /// plugged in" is answerable without pressing record; the meter draws it
    /// in the arm colour so the two readings cannot be confused.
    ///
    /// Mutable for one thing: clicking a strip's maximum-peak readout resets
    /// it, which is the meter's own business and not the project's.
    pub meters: &'a mut crate::meter::Meters,
    /// Momentary loudness of the master bus, LUFS — a third column beside the
    /// master's peak meter, read on its own scale.
    pub master_lufs: f32,
    /// The tracks another one's solo is silencing.
    silenced: Vec<TrackId>,
    /// A readout clicked this frame, applied once the strips are drawn.
    reset: std::cell::Cell<Option<Reset>>,
    /// How far the console is zoomed horizontally. Mutable because zoom is the
    /// view's own business, as with `Arrange::view`.
    pub zoom: &'a mut f32,
    /// A name being typed, if one is. See [`crate::rename`].
    pub renaming: &'a mut crate::rename::Renaming,
    /// This machine's presets, for the processor box's menu — `None` offers
    /// none. See [`crate::presets`].
    pub presets: Option<&'a crate::presets::Library>,
    /// The session's preferences, for the monitor section's switches.
    pub prefs: SessionPrefs,
    /// The tracks that have strips, and those that are folded into another's.
    shown: Shown,
    /// Where each audio track records from, for its input picker — `None`
    /// draws the row without one. See [`crate::device::Inputs`].
    pub inputs: Option<crate::device::Inputs<'a>>,
    /// Where the transport is, for the controls a lane has: they show what
    /// the lane reads there.
    pub playhead: applause_time::MusicalTime,
    /// What the reading of the song's chords made of its tracks, for a strip's
    /// menu to say.
    pub heard: Option<&'a applause_edit::harmony::Analysis>,
    /// Whether it is in a window of its own.
    detached: bool,

    /// The layout for this frame's panel height, filled in by
    /// [`Mixer::show`] before anything is drawn. Private because it is derived,
    /// not supplied.
    geom: Geometry,
    kits: Option<&'a crate::kits::Signs>,
}

impl<'a> Mixer<'a> {
    /// Everything a console needs, before it has been told how tall it is. A
    /// constructor rather than a struct literal so `geom`, which is derived
    /// from the panel, stays private.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        doc: &'a Document,
        sel: &'a Selection,
        rack_rows: usize,
        rack_scroll: &'a BTreeMap<TrackId, usize>,
        marks: &'a crate::apart::Marks,
        editors: &'a [ProcessorId],
        meters: &'a mut crate::meter::Meters,
        master_lufs: f32,
        zoom: &'a mut f32,
        renaming: &'a mut crate::rename::Renaming,
    ) -> Self {
        Self {
            doc,
            sel,
            rack_rows,
            rack_scroll,
            marks,
            editors,
            meters,
            master_lufs,
            silenced: doc.silenced_by_solo(),
            reset: std::cell::Cell::new(None),
            zoom,
            renaming,
            presets: None,
            prefs: SessionPrefs::default(),
            shown: Shown::of(doc, &Default::default()),
            inputs: None,
            heard: None,
            detached: false,
            playhead: applause_time::MusicalTime::ZERO,
            kits: None,
            geom: Geometry::new(1.0, PANEL_H, rack_rows, send_rows_for(doc)),
        }
    }

    /// Show these preferences in the monitor section.
    pub fn prefs(mut self, prefs: SessionPrefs) -> Self {
        self.shown = Shown::of(self.doc, &prefs.folded);
        self.prefs = prefs;
        self
    }

    /// Say whether it is in a window of its own.
    pub fn detached(mut self, on: bool) -> Self {
        self.detached = on;
        self
    }

    /// Where the transport is.
    pub fn playhead(mut self, at: applause_time::MusicalTime) -> Self {
        self.playhead = at;
        self
    }

    /// Offer this library's presets in the processor box.
    pub fn presets(mut self, library: Option<&'a crate::presets::Library>) -> Self {
        self.presets = library;
        self
    }

    /// Mark the tracks that share a drum kit.
    pub fn kits(mut self, kits: &'a crate::kits::Signs) -> Self {
        self.kits = Some(kits);
        self
    }

    /// Offer each audio track a choice of input.
    pub fn inputs(mut self, inputs: crate::device::Inputs<'a>) -> Self {
        self.inputs = Some(inputs);
        self
    }

    /// Say what was made of each track in reading the song's chords.
    pub fn heard(mut self, heard: &'a applause_edit::harmony::Analysis) -> Self {
        self.heard = Some(heard);
        self
    }
}

impl Mixer<'_> {
    /// The split between a strip's processor box and everything under it,
    /// dragged up or down to show fewer or more slots — in every strip at
    /// once, so the faders still line up. Double-click goes back to fitting
    /// the longest chain.
    fn split(&self, ui: &Ui, t: &Track, rect: Rect) -> Option<Option<usize>> {
        let g = self.geom;
        let y = rect.min.y + g.rack_y + g.rack_h;
        let grip = Rect::from_center_size(pos2(rect.center().x, y), vec2(rect.width(), 6.0));
        let resp = ui
            .interact(
                grip,
                egui::Id::new(("mixer-split", t.id.get())),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeVertical)
            .on_hover_text("Drag for more or fewer plugin slots; double-click to fit the chains");
        crate::a11y::slider(&resp, format!("Plugin rows {}", t.name), g.rack_rows as f64);
        if resp.hovered() || resp.dragged() {
            ui.painter().line_segment(
                [pos2(grip.min.x + 2.0, y), pos2(grip.max.x - 2.0, y)],
                Stroke::new(2.0, theme::selected()),
            );
        }
        if resp.twice() {
            return Some(None);
        }
        let p = resp.interact_pointer_pos().filter(|_| resp.dragged())?;
        let top = rect.min.y + g.rack_y + crate::rack::PAD;
        let rows = ((p.y - top) / crate::rack::ROW_H).round().max(0.0) as usize;
        let rows = rows.clamp(crate::rack::MIN_ROWS, crate::rack::USER_MAX_ROWS);
        (rows != g.rack_rows).then_some(Some(rows))
    }

    /// Draw the console.
    ///
    /// **Only the strips on screen**, via `show_viewport`: every strip is a
    /// fixed `PITCH` wide, so which ones are visible is arithmetic, and the
    /// ones that are not become two calls to `add_space`. The scrollbar still
    /// measures the whole console, and the frame costs a windowful.
    pub fn show(mut self, ui: &mut Ui) -> Asked {
        let mut out = Asked::default();
        self.navigate(ui);
        // The height the panel is giving us — its **full** height, not one
        // scrollbar less (see `Geometry::new`). Everything lays out into it,
        // so dragging the panel's top edge is the vertical control.
        let g = Geometry::new(
            *self.zoom,
            ui.available_height(),
            self.rack_rows,
            send_rows_for(self.doc),
        );
        self.geom = g;
        // The master stays in sight at the end, however many strips there are:
        // where they do not all fit they scroll beside it. In a window with no
        // room for one strip as well it scrolls with them.
        let all = ui.available_rect_before_wrap();
        let n = self.shown.order().len();
        let (room, end) = (ui.available_width(), LINE_W + g.pitch);
        let channels = n as f32 * g.pitch + self.z(ADD_W);
        let pinned = room - end >= g.pitch;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let wide = match pinned {
                true => channels.min(room - end),
                false => room,
            };
            // Horizontal only: a strip is built to fit the height it was given.
            (egui::ScrollArea::horizontal().max_width(wide)).show_viewport(ui, |ui, viewport| {
                ui.horizontal(|ui| {
                    // Zero, because the gap is inside a strip's own allocation —
                    // that is what makes the pitch exact and the `add_space`
                    // below land the visible strips at the right x.
                    ui.spacing_mut().item_spacing.x = 0.0;
                    out.absorb(self.channels(ui, viewport));
                    if !pinned {
                        out.absorb(self.end(ui));
                    }
                });
            });
            if pinned {
                out.absorb(self.end(ui));
            }
        });
        if pinned && channels + end < room {
            // What is left beside the strips is for what is about all of them.
            let mut around = all;
            around.min.x += channels.min(room - end) + end;
            let around = ui.interact(around, crate::pane::id("mixer-around"), Sense::click());
            around.context_menu(|ui| {
                for (label, verb) in [
                    ("Set Rough Levels", "mixer.rough-levels"),
                    ("Save as a Mixer Scene…", "scene.save"),
                    ("Recall a Mixer Scene…", "scene.recall"),
                    ("Hear the Other Mix (A/B)", "scene.compare"),
                    ("Mixer in Its Own Window", "view.detach-mixer"),
                ] {
                    if crate::offer::row_on(ui, label, verb) {
                        out.intents.push(Intent::act(verb));
                    }
                }
            });
        }
        match self.reset.take() {
            Some(Reset::One(track)) => self.meters.reset(track),
            Some(Reset::All) => self.meters.reset_all(),
            None => {}
        }
        out
    }

    /// The strips that are in `viewport`, and the button after the last.
    fn channels(&mut self, ui: &mut Ui, viewport: Rect) -> Asked {
        let mut out = Asked::default();
        let (pitch, n) = (self.geom.pitch, self.shown.order().len());
        let first = ((viewport.min.x / pitch).floor().max(0.0) as usize).min(n);
        let last = ((viewport.max.x / pitch).ceil() as usize + 1).min(n);

        ui.add_space(first as f32 * pitch);
        let left = ui.cursor().min.x - first as f32 * pitch;
        // A track picked somewhere else is brought here too, by the least that shows it.
        let order = self.shown.order();
        let one = || self.sel.tracks().iter().next().filter(|_| self.sel.tracks().len() == 1);
        let (now, id) = (one(), egui::Id::new("mixer-picked"));
        let was = ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or(id, now), now));
        if let Some(at) = now.filter(|_| now != was).and_then(|t| order.iter().position(|o| *o == t)) {
            let min = pos2(left + at as f32 * pitch, ui.max_rect().min.y);
            ui.scroll_to_rect(Rect::from_min_size(min, vec2(pitch, 1.0)), None);
        }
        let shown = order[first..last].to_vec();
        for t in shown.into_iter().filter_map(|id| self.doc.track(id)) {
            out.absorb(self.strip(ui, t));
        }
        out.intents.extend(self.carry_strips(ui, left));
        ui.add_space((n - last) as f32 * pitch);
        // Outside the culled range on purpose: the arithmetic above assumes the
        // console is exactly `n * pitch` wide, and a strip inside it that is not
        // a track would put every cull decision one place out.
        out.intents.extend(self.add_track(ui));
        out
    }

    /// The line after the channels, and the master.
    fn end(&self, ui: &mut Ui) -> Asked {
        ui.add(egui::Separator::default().spacing(LINE_W));
        self.master(ui)
    }

    /// The maximum-peak readout under a meter, right-aligned to the strip's
    /// edge: dBFS to a tenth, red once it has clipped. Click resets this
    /// meter, Ctrl+click every meter. `None` is the master.
    fn max_readout(
        &self,
        ui: &Ui,
        track: Option<TrackId>,
        b: &crate::meter::Ballistics,
        right: f32,
        y: f32,
    ) {
        let font = FontId::monospace(self.z(9.0).clamp(7.0, 11.0));
        let colour = match b.clipped() {
            true => theme::meter_clip(),
            false => theme::text_dim(),
        };
        let galley = ui.painter().layout_no_wrap(b.max_label(), font, colour);
        let rect = Rect::from_min_size(pos2(right - galley.size().x, y), galley.size());
        let id = egui::Id::new(("mx-max", track.map_or(u64::MAX, |t| t.get())));
        let resp = ui
            .interact(rect.expand(2.0), id, Sense::click())
            .on_hover_text(
                "Highest peak since reset, dBFS\nClick to reset; Ctrl+click resets every meter",
            );
        let name = match track.and_then(|t| self.doc.track(t)) {
            Some(t) => t.name.clone(),
            None => "Master".into(),
        };
        crate::a11y::button(&resp, format!("Peak {name}"));
        ui.painter().galley(rect.min, galley, colour);
        if resp.clicked() {
            self.reset
                .set(Some(match ui.input(|i| i.modifiers.command) {
                    true => Reset::All,
                    false => Reset::One(track),
                }));
        }
    }

    /// Scale a 1× measurement to the current zoom.
    fn z(&self, at: f32) -> f32 {
        at * *self.zoom
    }

    /// Ctrl+wheel zooms the console, as it does the arrangement and the roll.
    fn navigate(&mut self, ui: &Ui) {
        let rect = ui.available_rect_before_wrap();
        if !ui.rect_contains_pointer(rect) {
            return;
        }
        let (scroll, zoom, mods) =
            ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers));
        let factor = match (zoom != 1.0, mods.command && scroll.y != 0.0) {
            (true, _) => zoom,
            (false, true) => 1.0015f32.powf(scroll.y),
            (false, false) => return,
        };
        *self.zoom = (*self.zoom * factor).clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
    }

    /// The "+" at the end of the console, as under the arrangement's headers.
    fn add_track(&self, ui: &mut Ui) -> Vec<Intent> {
        let mut out = Vec::new();
        let size = vec2(self.z(ADD_W), self.strip_h());
        let button = egui::Button::new("+").frame(false).min_size(size);
        let rect = egui::containers::menu::MenuButton::from_button(button)
            .ui(ui, |ui| {
                for (id, label) in [
                    ("track.add-midi", "MIDI Track"),
                    ("track.add-drums", "Drum Track"),
                    ("track.add-audio", "Audio Track"),
                    ("track.add-bus", "Bus"),
                    ("track.add-external", "External Instrument"),
                ] {
                    if ui.button(label).clicked() {
                        out.push(Intent::act(id));
                        ui.close();
                    }
                }
            })
            .0
            .on_hover_text("Add a track")
            .rect;
        out.extend(drop_target(
            ui,
            rect,
            crate::sidebar::Onto::NewTrack { at: None },
            None,
        ));
        out
    }

    /// A strip being dragged by its name: a line where the selected ones would
    /// go, and on release, there they are, in the mixer and in the arrangement
    /// alike, since it is one order. `left` is where the first strip begins.
    ///
    /// The pointer is asked and not the name that was taken hold of, because
    /// that one is not drawn any more once it has scrolled off.
    fn carry_strips(&self, ui: &mut Ui, left: f32) -> Vec<Intent> {
        let Some(held) = ui.data(|d| d.get_temp::<TrackId>(carried_key())) else {
            return Vec::new();
        };
        let (at, down, esc) = ui.input(|i| {
            let p = &i.pointer;
            let esc = i.key_pressed(egui::Key::Escape);
            (p.latest_pos(), p.primary_down(), esc)
        });
        let let_go = || ui.data_mut(|d| d.remove::<TrackId>(carried_key()));
        let Some((at, name)) = at.zip(self.doc.track(held).map(|t| &t.name)) else {
            let_go();
            return Vec::new();
        };
        if esc {
            let_go();
            return Vec::new();
        }
        let chosen: Vec<TrackId> = match self.sel.tracks().contains(held) {
            true => self.sel.tracks().iter().collect(),
            false => vec![held],
        };
        let pitch = self.geom.pitch;
        // The gap nearest the pointer.
        let gap = (((at.x - left) / pitch).round().max(0.0) as usize).min(self.shown.order().len());
        let cmds = self.shown.put(&chosen, gap);
        if !down {
            let_go();
            return match cmds.is_empty() {
                true => Vec::new(),
                false => vec![Intent::Command(cmds)],
            };
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        let seen = ui.clip_rect();
        // Nowhere new, no line.
        if !cmds.is_empty() {
            let x = left + gap as f32 * pitch - (pitch - self.geom.w) * 0.5;
            let y = ui.max_rect().min.y;
            ui.painter().line_segment(
                [pos2(x, y), pos2(x, y + self.strip_h())],
                egui::Stroke::new(2.0, theme::selected()),
            );
        }
        let words = match chosen.len() {
            1 => name.clone(),
            n => format!("{n} tracks"),
        };
        crate::beside::show(ui, seen, at, &words);
        let by = crate::edge::push(ui, seen);
        if by.x != 0.0 {
            ui.scroll_with_delta(vec2(-by.x, 0.0));
            ui.ctx().request_repaint();
        }
        Vec::new()
    }

    /// How tall a strip is. See [`Geometry`].
    fn strip_h(&self) -> f32 {
        self.geom.total
    }

    fn strip(&mut self, ui: &mut Ui, t: &Track) -> Asked {
        let mut out = Asked::default();
        let selected = self.sel.tracks().contains(t.id);
        // Allocated a whole `PITCH`, painted `STRIP_W` wide: the gap belongs to
        // the strip so the layout arithmetic the cull does stays exact.
        let g = self.geom;
        let (alloc, _) = ui.allocate_exact_size(vec2(g.pitch, g.total), Sense::hover());
        let rect = Rect::from_min_size(alloc.min, vec2(g.w, alloc.height()));
        let p = ui.painter_at(rect);
        p.rect_filled(
            rect,
            3.0,
            if selected {
                theme::row_focus()
            } else {
                theme::row_alt()
            },
        );

        if let Some(c) = t.colour {
            p.rect_filled(
                Rect::from_min_size(rect.min + vec2(2.0, 0.0), vec2(g.w - 4.0, COLOUR_BAND_H)),
                1.0,
                theme::rgb(c),
            );
        }

        // Name — clicking it selects the track, which is what every other
        // per-track verb then applies to; double-clicking renames it in place;
        // right-clicking is the track's own menu.
        let mut name = Rect::from_min_size(rect.min + vec2(3.0, PAD), vec2(g.w - 6.0, NAME_H));
        // What folds the strips that play into a bus away, after its name.
        if t.kind == TrackKind::Bus && self.doc.gathers(t.id) {
            let behind = self.shown.behind(t.id);
            let fold = name.with_min_x(name.max.x - self.z(14.0));
            name.max.x = fold.min.x;
            let resp = ui.interact(fold, ui.id().with(("mx-fold", t.id.get())), Sense::click());
            crate::a11y::toggle(&resp, format!("Fold {}", t.name), behind > 0);
            let ink = match (behind > 0, resp.hovered()) {
                (true, _) => theme::lane_curve(),
                (false, true) => theme::text(),
                (false, false) => theme::text_dim(),
            };
            let glyph = if behind > 0 { "▸" } else { "▾" };
            let font = FontId::monospace(self.z(12.0).clamp(8.0, 14.0));
            p.text(fold.center(), Align2::CENTER_CENTER, glyph, font, ink);
            if resp.on_hover_text(crate::arrange::fold_tip(behind)).clicked() {
                let mut sel = self.sel.clone();
                sel.select_track(t.id);
                out.intents.push(Intent::cursor(Edit::Selection(sel)));
                out.intents.push(Intent::act("track.toggle-fold-selected"));
            }
        }
        // `any`, not `is`: the arrangement may be the one editing this name,
        // and then the strip draws neither a field nor a click target.
        if self.renaming.any(t.id) {
            out.intents.extend(
                self.renaming
                    .field(ui, name, t.id, crate::rename::Surface::Mixer),
            );
        } else {
            let click = ui.interact(
                name,
                ui.id().with(("mx-name", t.id.get())),
                Sense::click_and_drag(),
            );
            if click.drag_started_by(egui::PointerButton::Primary) {
                ui.data_mut(|d| d.insert_temp(carried_key(), t.id));
                if !selected {
                    let mut sel = self.sel.clone();
                    sel.select_track(t.id);
                    out.intents.push(Intent::cursor(Edit::Selection(sel)));
                }
            }
            crate::a11y::toggle(&click, format!("Strip {}", t.name), selected);
            p.text(
                name.left_center() + vec2(2.0, 0.0),
                Align2::LEFT_CENTER,
                // Derived from the width, so a zoomed strip shows more of it.
                theme::elide(&t.name, (name.width() / self.z(6.0)).max(3.0) as usize),
                FontId::proportional(self.z(11.0).clamp(8.0, 14.0)),
                if selected {
                    theme::text()
                } else {
                    theme::text_dim()
                },
            );
            let heard = (self.heard).and_then(|h| crate::harmony::verdict(h, self.doc, t.id));
            let chosen = crate::track_menu::show(
                &click,
                self.doc,
                applause_edit::Focus::Mixer,
                t,
                self.sel,
                self.inputs,
                crate::rack::Slots {
                    marks: self.marks,
                    open: self.editors,
                    presets: self.presets,
                },
                heard,
            );
            out.intents.extend(chosen.intents);
            if click.twice() || chosen.rename {
                self.renaming
                    .begin(t.id, crate::rename::Surface::Mixer, &t.name);
            } else if click.on_hover_text(&t.name).clicked() {
                let controls = crate::strip::Controls {
                    doc: self.doc,
                    sel: self.sel,
                    playhead: self.playhead,
                    shown: Some(&self.shown),
                };
                out.intents.push(controls.picked(ui, t));
                // Give the mixer the keyboard, so the m/s/r chords in
                // `Scope::Mixer` apply.
                out.intents
                    .push(Intent::cursor(Edit::Focus(applause_edit::Focus::Mixer)));
            }
        }

        // Then down the strip in signal order: where it records from, the
        // input stage, the processor box, the sends, the pan, the fader.
        out.intents.extend(self.source(
            ui,
            t,
            Rect::from_min_size(rect.min + vec2(3.0, g.source_y), vec2(g.w - 6.0, SOURCE_H)),
        ));
        out.intents.extend(self.input(
            ui,
            t,
            Rect::from_min_size(rect.min + vec2(3.0, g.input_y), vec2(g.w - 6.0, INPUT_H)),
        ));
        out.absorb(self.rack(ui, t.id, rect));
        out.rows = self.split(ui, t, rect);
        out.intents.extend(self.shelves(ui, t, rect));
        out.intents.extend(self.sends(
            ui,
            t,
            Rect::from_min_size(
                rect.min + vec2(3.0, g.sends_y),
                vec2(g.w - 6.0, g.send_rows as f32 * SEND_H),
            ),
        ));

        // The panner, above the fader.
        let pan = Rect::from_min_size(rect.min + vec2(6.0, g.pan_y), vec2(g.w - 12.0, PAN_H));
        let id = ui.id().with(("pan", t.id.get()));
        out.intents
            .extend(self.controls().pan(ui, t, pan, id, "Pan"));

        // The fader, with the meter in it.
        let (top, fader_h) = (rect.min.y + g.fader_y, g.fader_h);
        let fader = Rect::from_min_size(
            pos2(rect.min.x + FADER_IN, top),
            vec2(g.w - 2.0 * FADER_IN, fader_h),
        );
        let id = ui.id().with(("fader", t.id.get()));
        let shown = self.meters.get(t.id).copied().unwrap_or_default();
        let moved = (self.controls()).gain(ui, t, fader, id, Along::Up, "Fader", Some(&shown));
        out.intents.extend(moved);

        // Under it the gain on the left and the highest peak on the right,
        // then the three toggles. In the lane's colour while a lane
        // has the fader, and then it is the lane's value that is read.
        let gain = applause_model::automation::AutomationTarget::TrackGain;
        let (heard_db, riding) = crate::strip::reads(t, gain, self.playhead);
        p.text(
            pos2(rect.min.x + 3.0, top + fader_h + 1.0),
            Align2::LEFT_TOP,
            applause_model::automation::db_text(f64::from(heard_db)),
            FontId::monospace(self.z(10.0).clamp(7.0, 12.0)),
            match riding {
                true => theme::lane_curve(),
                false => theme::text_dim(),
            },
        );
        self.max_readout(
            ui,
            Some(t.id),
            &shown,
            rect.max.x - 3.0,
            top + fader_h + 2.0,
        );
        out.intents
            .extend(self.toggles(ui, t, rect, top + fader_h + DB_H));
        out.intents
            .extend(self.route(ui, t, foot(rect, top + fader_h)));
        out.intents.extend(self.dropped_on(ui, rect, t));
        out
    }

    /// The processor box of the strip drawn at `strip`.
    fn rack(&self, ui: &mut Ui, track: TrackId, strip: Rect) -> Asked {
        let g = self.geom;
        let room =
            Rect::from_min_size(strip.min + vec2(3.0, g.rack_y), vec2(g.w - 6.0, g.rack_h));
        crate::rack::Rack {
            doc: self.doc,
            sel: self.sel,
            track,
            rows: g.rack_rows,
            scroll: self.rack_scroll.get(&track).copied().unwrap_or(0),
            marks: self.marks,
            open: self.editors,
            presets: self.presets,
        }
        .show(ui, room)
    }

    /// The shelves of the strip drawn at `strip`.
    fn shelves(&self, ui: &Ui, t: &Track, strip: Rect) -> Vec<Intent> {
        let well = Rect::from_min_size(
            strip.min + vec2(3.0, self.geom.shelves_y),
            vec2(self.geom.w - 6.0, self.geom.shelves_h),
        );
        (self.controls()).shelves(ui, t, well, |shelf| shelf_id(t.id, shelf))
    }

    /// Something from the sidebar let go over the strip drawn at `rect`.
    fn dropped_on(&self, ui: &Ui, rect: Rect, t: &Track) -> Option<Intent> {
        let (track, at) = (t.id, None);
        let onto = crate::sidebar::Onto::Track { track, at };
        drop_target(ui, rect, onto, Some(t.kind))
    }

    /// Where the track's signal comes from. An audio track's is a button
    /// naming its input channels — bracketed while it follows the default —
    /// that opens the picker. A MIDI track plays from every open MIDI input,
    /// which the row says rather than offering a choice there is not; a bus
    /// has no input of its own and leaves the row empty.
    fn source(&self, ui: &Ui, t: &Track, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(rect);
        let font = FontId::proportional(self.z(8.5).clamp(7.0, 10.0));
        match t.kind {
            TrackKind::Bus => {
                if let Some(says) = crate::outs::heard(self.doc, t) {
                    // The strip mostly has the name of the sound already.
                    let from = t.hears.and_then(|of| self.doc.track(of.track));
                    let short = from.map_or_else(String::new, |f| format!("from {}", f.name));
                    p.text(rect.center(), Align2::CENTER_CENTER, short, font, theme::text_dim());
                    ui.interact(rect, source_id(t.id), Sense::hover()).on_hover_text(says);
                }
            }
            TrackKind::Midi => {
                let mut rect = rect;
                if let Some((kits, n)) = self.kits.and_then(|k| Some((k, *k.get(&t.id)?))) {
                    let (rest, sign) = rect.split_left_right_at_fraction(0.6);
                    rect = rest;
                    let tag = p.text(
                        sign.center(),
                        Align2::CENTER_CENTER,
                        crate::kits::label(kits, n),
                        font.clone(),
                        theme::text_dim(),
                    );
                    let home = applause_edit::Focus::Mixer;
                    out.extend(crate::kits::sign(ui, tag, t, kits, home));
                }
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "in MIDI",
                    font,
                    theme::text_dim(),
                );
                ui.interact(rect, source_id(t.id), Sense::hover())
                    .on_hover_text("Plays from every open MIDI input (Audio Device)");
            }
            TrackKind::Audio => {
                let Some(inputs) = self.inputs else {
                    return out;
                };
                // The input on the left, and whether it is heard on the right.
                let (rect, chip) = split_chip(rect);
                out.extend(self.hearing(ui, t, chip, &inputs));
                // Armed, and so about to be played into: the tuner, on this
                // track's socket, a click away.
                let socket = inputs.plan.sockets_for(t.id).first().copied();
                let rect = match (t.arm, socket) {
                    (true, Some(socket)) if rect.width() > CHIP_W * 3.0 => {
                        let (rect, chip) = split_chip(rect);
                        let resp = ui
                            .interact(chip, source_id(t.id).with("tune"), Sense::click())
                            .on_hover_text(format!(
                                "Tune: the tuner on input {}, which this track records from. \
                                 Nothing is heard and nothing is recorded.",
                                inputs.label(&[socket])
                            ));
                        crate::a11y::button(&resp, format!("Tune {}", t.name));
                        p.rect_filled(chip, 2.0, chip_fill(false, resp.hovered()));
                        fork(&p, chip, theme::text_dim());
                        if resp.clicked() {
                            out.push(crate::device::tune(socket));
                        }
                        rect
                    }
                    _ => rect,
                };
                let resp = ui
                    .interact(rect, source_id(t.id), Sense::click())
                    .on_hover_text(inputs.describe(t.id));
                crate::a11y::button(&resp, format!("Input {}", t.name));
                let own = inputs.own(t.id).is_some();
                p.rect_filled(rect, 2.0, chip_fill(false, resp.hovered()));
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    format!("in {}", inputs.short(t.id)),
                    font,
                    match own {
                        true => theme::text(),
                        false => theme::text_dim(),
                    },
                );
                egui::Popup::menu(&resp).show(|ui| {
                    out.extend(inputs.menu(ui, t.id, true));
                });
            }
        }
        out
    }

    /// Whether the track's input is heard: a chip that is lit while it is,
    /// with the letter of the way it is — **M** while armed, **T** like a
    /// tape machine, **A** always. A click switches hearing on and off; the
    /// other ways are on its menu.
    fn hearing(
        &self,
        ui: &Ui,
        t: &Track,
        chip: Rect,
        inputs: &crate::device::Inputs<'_>,
    ) -> Option<Intent> {
        use applause_session::Monitoring;
        let (hear, _) = inputs.hears(t.id);
        let resp = ui
            .interact(chip, source_id(t.id).with("hear"), Sense::click())
            .on_hover_text(inputs.describe_hearing(t.id));
        let on = hear != Monitoring::Off;
        crate::a11y::toggle(&resp, format!("Monitor {}", t.name), on);
        let p = ui.painter_at(chip);
        p.rect_filled(chip, 2.0, chip_fill(on, resp.hovered()));
        p.text(
            chip.center(),
            Align2::CENTER_CENTER,
            match hear {
                Monitoring::Off | Monitoring::Armed => "M",
                Monitoring::Tape => "T",
                Monitoring::Always => "A",
            },
            FontId::proportional(self.z(8.5).clamp(7.0, 10.0)),
            match on {
                true => theme::text(),
                false => theme::text_dim(),
            },
        );
        let mut out = None;
        if resp.clicked() {
            let hear = match on {
                true => Monitoring::Off,
                false => Monitoring::Armed,
            };
            out = Some(Intent::Monitor {
                track: t.id,
                hear: Some(hear),
            });
        }
        egui::Popup::context_menu(&resp).show(|ui| {
            if let Some(asked) = inputs.hear_menu(ui, t.id) {
                out = Some(asked);
            }
        });
        out
    }

    /// The input stage: a trim bar centred on 0 dB, and the polarity chip.
    fn input(&self, ui: &Ui, t: &Track, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(rect);
        let (bar, chip) = split_chip(rect);

        let resp = ui
            .interact(chip, polarity_id(t.id), Sense::click())
            .on_hover_text(crate::abbrev::POLARITY.with("Click to flip it back"));
        crate::a11y::toggle(&resp, format!("Polarity {}", t.name), t.polarity);
        p.rect_filled(chip, 2.0, chip_fill(t.polarity, resp.hovered()));
        p.text(
            chip.center(),
            Align2::CENTER_CENTER,
            "Ø",
            FontId::proportional(10.0),
            chip_text(t.polarity),
        );
        if resp.clicked() {
            out.extend(self.controls().selecting(t));
            out.push(Intent::act("track.toggle-polarity-selected"));
        }

        let id = trim_id(t.id);
        let db = t.input_trim_db;
        let resp = ui
            .interact(bar, id, Sense::click_and_drag())
            .on_hover_text(format!(
                "Input trim {db:+.1} dB\nDrag to set, double-click for 0 dB"
            ));
        crate::a11y::slider(&resp, format!("Trim {}", t.name), f64::from(db));
        p.rect_filled(bar, 2.0, theme::void());
        let mid = bar.center().x;
        let x = mid + (db / TRIM_DB).clamp(-1.0, 1.0) * bar.width() * 0.5;
        p.rect_filled(
            Rect::from_min_max(pos2(mid.min(x), bar.min.y), pos2(mid.max(x), bar.max.y)),
            0.0,
            theme::trim(),
        );
        // The centre mark only once there is a trim to measure from it: at
        // rest it would strike through the label.
        if db != 0.0 {
            p.line_segment(
                [pos2(mid, bar.min.y), pos2(mid, bar.max.y)],
                Stroke::new(1.0, theme::grid_bar()),
            );
        }
        // The number on the half the fill is not, so the two never overlap.
        let (at, align) = match db {
            0.0 => (bar.center(), Align2::CENTER_CENTER),
            db if db > 0.0 => (bar.left_center() + vec2(3.0, 0.0), Align2::LEFT_CENTER),
            _ => (bar.right_center() - vec2(3.0, 0.0), Align2::RIGHT_CENTER),
        };
        p.text(
            at,
            align,
            match db {
                0.0 => "trim".to_string(),
                db => format!("{db:+.1}"),
            },
            FontId::proportional(8.5),
            theme::text_dim(),
        );
        if resp.twice() {
            out.push(Intent::Command(vec![TrackCommand::SetInputTrim {
                id: t.id,
                db: 0.0,
            }
            .into()]));
            intent::end_drag(ui, id);
            return out;
        }
        out.extend(intent::drag(ui, &resp, id, |pos| {
            let at = ((pos.x - mid) / (bar.width() * 0.5)).clamp(-1.0, 1.0);
            TrackCommand::SetInputTrim {
                id: t.id,
                db: (at * TRIM_DB * 10.0).round() / 10.0,
            }
            .into()
        }));
        out
    }

    /// The track's sends, a row each, and a last row that adds one — or, on a
    /// strip with more sends than rows, says how many more there are and opens
    /// the routing matrix, which shows them all.
    fn sends(&self, ui: &Ui, t: &Track, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let row = |i: usize| {
            Rect::from_min_size(
                rect.min + vec2(0.0, i as f32 * SEND_H),
                vec2(rect.width(), SEND_H - 1.0),
            )
        };
        let shown = t.sends.len().min(self.geom.send_rows - 1);
        for (i, s) in t.sends.iter().take(shown).enumerate() {
            out.extend(self.send(ui, t, s, row(i)));
        }

        let last = row(shown);
        let p = ui.painter_at(last);
        let resp = ui.interact(last, add_send_id(t.id), Sense::click());
        crate::a11y::button(&resp, format!("Add send {}", t.name));
        if resp.hovered() {
            p.rect_filled(last, 2.0, theme::row_focus());
        }
        let more = t.sends.len() - shown;
        if more > 0 {
            p.text(
                last.left_center() + vec2(3.0, 0.0),
                Align2::LEFT_CENTER,
                format!("+{more} more…"),
                FontId::proportional(8.5),
                theme::text_dim(),
            );
            if resp
                .on_hover_text("All of this track's sends are in the routing matrix")
                .clicked()
            {
                out.push(Intent::act("view.toggle-routing"));
            }
            return out;
        }
        p.text(
            last.left_center() + vec2(3.0, 0.0),
            Align2::LEFT_CENTER,
            "+ send",
            FontId::proportional(8.5),
            theme::text_dim(),
        );
        let resp = resp.on_hover_text("Send this track to another as well");
        egui::Popup::menu(&resp).show(|ui| {
            for (label, id) in [
                ("New Reverb", "track.send-to-new-reverb"),
                ("New Delay", "track.send-to-new-delay"),
                ("New Bus", "track.send-to-new-bus"),
            ] {
                if ui.button(label).clicked() {
                    out.extend(self.controls().selecting(t));
                    out.push(Intent::act(id));
                    ui.close();
                }
            }
            ui.separator();
            let mut any = false;
            // What sends are usually for, first.
            let (buses, others): (Vec<_>, Vec<_>) =
                self.doc.tracks.iter().partition(|d| d.kind == TrackKind::Bus);
            for d in buses.into_iter().chain(others) {
                let taken = t.sends.iter().any(|s| s.dest == d.id);
                if d.id == t.id || taken {
                    continue;
                }
                any = true;
                let can = crate::matrix::possible(self.doc, t.id, Route::Track(d.id));
                let button = ui
                    .add_enabled(can, egui::Button::new(&d.name))
                    .on_disabled_hover_text("it already feeds this track");
                if button.clicked() {
                    out.push(Intent::Command(vec![RoutingCommand::AddSend {
                        id: t.id,
                        dest: d.id,
                        level_db: 0.0,
                        pre: false,
                    }
                    .into()]));
                    ui.close();
                }
            }
            if !any {
                ui.label(egui::RichText::new("no other track to send to").weak());
            }
        });
        out
    }

    /// One send: its level as a bar with the destination named on it, and a
    /// pre/post chip. Dragging the bar sets the level, double-clicking it is
    /// unity, and right-clicking it is the rest.
    fn send(&self, ui: &Ui, t: &Track, s: &Send, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(rect);
        let (bar, chip) = split_chip(rect);
        let (src, dest) = (t.id, s.dest);
        let name = self.doc.track(dest).map_or("?", |d| d.name.as_str());

        let resp = ui
            .interact(chip, send_pre_id(src, dest), Sense::click())
            .on_hover_text(match s.pre {
                true => crate::abbrev::PRE.with("Click for post-fader"),
                false => crate::abbrev::POST.with("Click for pre-fader"),
            });
        crate::a11y::toggle(&resp, format!("Pre-fader {} to {name}", t.name), s.pre);
        p.rect_filled(chip, 2.0, chip_fill(s.pre, resp.hovered()));
        p.text(
            chip.center(),
            Align2::CENTER_CENTER,
            if s.pre { "pre" } else { "post" },
            FontId::proportional(7.5),
            chip_text(s.pre),
        );
        if resp.clicked() {
            out.push(Intent::Command(vec![RoutingCommand::SetSendPre {
                id: src,
                dest,
                pre: !s.pre,
            }
            .into()]));
        }

        let id = send_id(src, dest);
        let target = applause_model::automation::AutomationTarget::SendLevel { dest };
        let (level, thrown) = match t.reads(target, self.playhead) {
            Some((level, driven)) => (level as f32, driven),
            None => (s.level_db, false),
        };
        let resp = ui
            .interact(bar, id, Sense::click_and_drag())
            .on_hover_text(format!(
                "Send to {name}: {level:+.1} dB\nDrag to set, double-click for 0 dB"
            ));
        crate::a11y::slider(
            &resp,
            format!("Send {} to {name}", t.name),
            f64::from(level),
        );
        p.rect_filled(bar, 2.0, theme::void());
        p.rect_filled(
            Rect::from_min_max(
                bar.min,
                pos2(bar.min.x + SEND.travel(f64::from(level)) as f32 * bar.width(), bar.max.y),
            ),
            2.0,
            match thrown {
                true => theme::lane_curve().gamma_multiply(0.8),
                false => theme::send(),
            },
        );
        p.text(
            bar.left_center() + vec2(3.0, 0.0),
            Align2::LEFT_CENTER,
            theme::elide(name, (bar.width() / 5.0).max(3.0) as usize),
            FontId::proportional(8.5),
            theme::text(),
        );

        let mut menu = Vec::new();
        resp.context_menu(|ui| {
            let flip = match s.pre {
                true => "Post-fader",
                false => "Pre-fader",
            };
            for (label, cmd) in [
                (
                    flip,
                    RoutingCommand::SetSendPre {
                        id: src,
                        dest,
                        pre: !s.pre,
                    },
                ),
                (
                    "Unity",
                    RoutingCommand::SetSendLevel {
                        id: src,
                        dest,
                        level_db: 0.0,
                    },
                ),
                ("Remove", RoutingCommand::RemoveSend { id: src, dest }),
            ] {
                if ui.button(label).clicked() {
                    menu.push(Intent::Command(vec![cmd.into()]));
                    ui.close();
                }
            }
            // A throw: the send's level, drawn over the song.
            ui.separator();
            let target = applause_model::automation::AutomationTarget::SendLevel { dest };
            let automate = match applause_edit::ops::lanes::on(self.doc, src, target) {
                Some(_) => "Show Automation",
                None => "Automate",
            };
            if ui.button(automate).clicked() {
                menu.push(Intent::Automate(src, target));
                ui.close();
            }
            menu.extend(crate::modulation::menu(ui, self.doc, src, target));
            if ui.button("Follow a Sound…").clicked() {
                menu.push(Intent::Follow(src, target));
                ui.close();
            }
        });
        out.extend(menu);

        if resp.twice() {
            out.push(Intent::Command(vec![RoutingCommand::SetSendLevel {
                id: src,
                dest,
                level_db: 0.0,
            }
            .into()]));
            intent::end_drag(ui, id);
            return out;
        }
        out.extend(intent::drag(ui, &resp, id, |pos| {
            let travel = ((pos.x - bar.min.x) / bar.width()).clamp(0.0, 1.0);
            RoutingCommand::SetSendLevel {
                id: src,
                dest,
                level_db: SEND.value(f64::from(travel)) as f32,
            }
            .into()
        }));
        out
    }

    /// Where the output goes: a button naming it, whose menu is every place it
    /// could go instead. A destination that already feeds this track is in the
    /// list, greyed, so the entries never move.
    fn route(&self, ui: &Ui, t: &Track, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(rect);
        let name = |r: Route| match r {
            Route::Master => "Master".to_string(),
            Route::Track(id) => self
                .doc
                .track(id)
                .map_or_else(|| format!("track {id}"), |d| d.name.clone()),
        };
        let resp = ui
            .interact(rect, route_id(t.id), Sense::click())
            .on_hover_text(format!(
                "{}, out to {}\n{}",
                crate::abbrev::kind(t.kind).name,
                past_the_song(t).unwrap_or_else(|| name(t.route)),
                crate::abbrev::kind(t.kind).does,
            ));
        crate::a11y::button(&resp, format!("Output {}", t.name));
        p.rect_filled(rect, 2.0, chip_fill(false, resp.hovered()));
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            // Words, not an arrow: the bundled fonts have no arrow glyph.
            match (t.reference, t.outputs) {
                (true, _) => "reference".to_string(),
                (_, Some(pair)) => format!("out {} + {}", 2 * pair + 1, 2 * pair + 2),
                _ => format!(
                    "to {}",
                    theme::elide(&name(t.route), (rect.width() / 6.0).max(3.0) as usize)
                ),
            },
            FontId::proportional(self.z(9.0).clamp(7.0, 11.0)),
            theme::text_dim(),
        );
        egui::Popup::menu(&resp).show(|ui| {
            let dests = std::iter::once(Route::Master).chain(
                self.doc
                    .tracks
                    .iter()
                    .filter(|d| d.id != t.id)
                    .map(|d| Route::Track(d.id)),
            );
            for dest in dests {
                let here = t.route == dest && t.in_song();
                let can = !here && (t.route == dest || crate::matrix::possible(self.doc, t.id, dest));
                if ui
                    .add_enabled(can, egui::Button::selectable(here, name(dest)))
                    .clicked()
                {
                    out.push(Intent::Command(into_song(t, dest)));
                    ui.close();
                }
            }
            ui.separator();
            ui.menu_button("Straight to", |ui| {
                for pair in 1..=LAST_PAIR {
                    let here = t.outputs == Some(pair) && !t.reference;
                    if ui.selectable_label(here, pair_name(pair)).clicked() && !here {
                        let id = t.id;
                        let mut cmds = vec![TrackCommand::SetOutputs { id, pair: Some(pair) }.into()];
                        if t.reference {
                            cmds.push(TrackCommand::SetReference { id, on: false }.into());
                        }
                        out.push(Intent::Command(cmds));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(
                "Past the song, to other outputs of the sound card: a mix for headphones, or a \
                 track to be played through an amplifier",
            );
            if t.kind == TrackKind::Audio {
                let to = ui
                    .add_enabled(!t.reference, egui::Button::selectable(t.reference, REFERENCE))
                    .on_hover_text("Not in the song: heard instead of it with Ctrl+R, to compare");
                if to.clicked() {
                    let (id, on) = (t.id, true);
                    out.push(Intent::Command(vec![TrackCommand::SetReference { id, on }.into()]));
                    ui.close();
                }
            }
        });
        out
    }

    /// The gain and the pan, which a track's header in the arrangement has too
    /// — see [`crate::strip`].
    fn controls(&self) -> Controls<'_> {
        Controls {
            doc: self.doc,
            sel: self.sel,
            playhead: self.playhead,
            shown: Some(&self.shown),
        }
    }

    fn toggles(&self, ui: &Ui, t: &Track, rect: Rect, y: f32) -> Vec<Intent> {
        let mut out = Vec::new();
        let w = (self.geom.w - 14.0) / 3.0;
        let mute = applause_model::automation::AutomationTarget::TrackMute;
        let muted = crate::strip::reads(t, mute, self.playhead).0 >= 0.5;
        let silenced = !muted && self.silenced.contains(&t.id);
        let chips = [
            ("M", muted, theme::mute_on(), "track.toggle-mute-selected"),
            ("S", t.solo, theme::solo_on(), "track.toggle-solo-selected"),
            ("R", t.arm, theme::arm_on(), "track.toggle-arm-selected"),
        ];
        for (i, (glyph, on, color, action)) in chips.into_iter().enumerate() {
            // A bus records nothing, so it has no button that says it might.
            if glyph == "R" && t.kind == TrackKind::Bus {
                continue;
            }
            let r = Rect::from_min_size(
                pos2(rect.min.x + 5.0 + i as f32 * (w + 1.0), y),
                vec2(w, TOGGLE_H),
            );
            let (what, tip) = match glyph {
                "M" if silenced => ("Mute", crate::strip::SILENCED.into()),
                "M" => ("Mute", crate::abbrev::MUTE.text()),
                "S" => (
                    "Solo",
                    crate::abbrev::SOLO.with("Ctrl+click: solo only this"),
                ),
                _ => ("Arm", crate::abbrev::ARM.text()),
            };
            let resp = ui
                .interact(r, ui.id().with(("mx-chip", t.id.get(), i)), Sense::click())
                .on_hover_text(tip);
            crate::a11y::toggle(&resp, format!("{what} {}", t.name), on);
            let p = ui.painter_at(rect);
            p.rect_filled(
                r,
                2.0,
                if on {
                    color
                } else if resp.hovered() {
                    theme::row_focus()
                } else {
                    theme::row()
                },
            );
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                glyph,
                FontId::monospace(10.0),
                if on {
                    Color32::BLACK
                } else {
                    theme::text_dim()
                },
            );
            if glyph == "M" && silenced {
                crate::strip::silenced(&p, r);
            }
            if resp.clicked() {
                out.extend(self.controls().selecting(t));
                out.push(Intent::act(crate::arrange::exclusive(ui, glyph, action)));
            }
            if glyph == "M" {
                // Mutes drawn over the song: a drop, a stutter, a vocal cut.
                let target = applause_model::automation::AutomationTarget::TrackMute;
                let has = applause_edit::ops::lanes::on(self.doc, t.id, target).is_some();
                resp.context_menu(|ui| {
                    let automate = match has {
                        true => "Show Automation",
                        false => "Automate",
                    };
                    if ui.button(automate).clicked() {
                        out.push(Intent::Automate(t.id, target));
                        ui.close();
                    }
                    out.extend(crate::modulation::menu(ui, self.doc, t.id, target));
                    if ui.button("Follow a Sound…").clicked() {
                        out.push(Intent::Follow(t.id, target));
                        ui.close();
                    }
                });
            }
        }
        out
    }
}

/// How many send rows the console asks for: room for the most sends any one
/// track has, plus the row that adds another — one number for every strip, so
/// the faders line up, as with the processor box.
pub fn send_rows_for(doc: &Document) -> usize {
    (doc.tracks.iter().map(|t| t.sends.len()).max().unwrap_or(0) + 1).min(MAX_SEND_ROWS)
}

// Widget ids, absolute like [`crate::rack::slot_id`], so a test can find a
// control by asking egui where it was drawn.

/// Where the track whose strip is being dragged is kept.
fn carried_key() -> egui::Id {
    egui::Id::new("mixer-strip-carried")
}

pub fn source_id(track: TrackId) -> egui::Id {
    egui::Id::new(("mx-source", track.get()))
}

pub fn shelf_id(track: TrackId, shelf: Shelf) -> egui::Id {
    egui::Id::new(("mx-shelf", track.get(), shelf))
}

pub fn trim_id(track: TrackId) -> egui::Id {
    egui::Id::new(("mx-trim", track.get()))
}

pub fn polarity_id(track: TrackId) -> egui::Id {
    egui::Id::new(("mx-polarity", track.get()))
}

pub fn send_id(track: TrackId, dest: TrackId) -> egui::Id {
    egui::Id::new(("mx-send", track.get(), dest.get()))
}

pub fn send_pre_id(track: TrackId, dest: TrackId) -> egui::Id {
    egui::Id::new(("mx-send-pre", track.get(), dest.get()))
}

pub fn add_send_id(track: TrackId) -> egui::Id {
    egui::Id::new(("mx-add-send", track.get()))
}

pub fn route_id(track: TrackId) -> egui::Id {
    egui::Id::new(("mx-route", track.get()))
}

/// The monitor section's switches: 0 mono, 1 dim, 2 cut.
pub fn monitor_id(which: usize) -> egui::Id {
    egui::Id::new(("mx-monitor", which))
}

/// The row at the foot of a strip, under the toggles, for a strip whose fader
/// ends at `fader_end`.
fn foot(strip: Rect, fader_end: f32) -> Rect {
    Rect::from_min_size(
        pos2(strip.min.x + 5.0, fader_end + DB_H + TOGGLE_H + 2.0),
        vec2(strip.width() - 10.0, ROUTE_H - 2.0),
    )
}

/// A tuning fork, for the chip that opens the tuner: two prongs and a stem.
fn fork(p: &egui::Painter, chip: Rect, ink: Color32) {
    let c = chip.center();
    let h = (chip.height() * 0.5 - 2.0).max(2.0);
    let w = (chip.width() * 0.18).clamp(1.5, 3.0);
    let stroke = egui::Stroke::new(1.2, ink);
    for dx in [-w, w] {
        p.line_segment([pos2(c.x + dx, c.y - h), pos2(c.x + dx, c.y)], stroke);
    }
    p.line_segment([pos2(c.x - w, c.y), pos2(c.x + w, c.y)], stroke);
    p.line_segment([pos2(c.x, c.y), pos2(c.x, c.y + h)], stroke);
}

/// A row split into a bar and a chip at its right-hand end.
fn split_chip(row: Rect) -> (Rect, Rect) {
    let bar = Rect::from_min_max(row.min, pos2(row.max.x - CHIP_W - 2.0, row.max.y));
    let chip = Rect::from_min_max(pos2(bar.max.x + 2.0, row.min.y), row.max);
    (bar, chip)
}

/// A small switch's fill: lit when on, raised under the pointer.
fn chip_fill(on: bool, hovered: bool) -> Color32 {
    match (on, hovered) {
        (true, _) => theme::mute_on(),
        (false, true) => theme::row_focus(),
        (false, false) => theme::row(),
    }
}

fn chip_text(on: bool) -> Color32 {
    match on {
        true => Color32::BLACK,
        false => theme::text_dim(),
    }
}

/// Where a dB value sits on a fader, as a fraction of its travel.
///
/// **Not** linear in dB, and not the other way round either — getting the
/// curvature backwards is easy and looks almost right:
///
/// | dB | travel |
/// |---|---|
/// | +6 | 1.00 |
/// | 0 | 0.83 |
/// | −6 | 0.67 |
/// | −12 | 0.53 |
/// | −24 | 0.30 |
/// | −60 | 0.00 |
///
/// The curve itself lives on [`AutomationTarget`], because a gain *lane* needs
/// the identical answer; this is its `f32` face for painting.
pub fn db_to_travel(db: f32) -> f32 {
    FADER.travel(db as f64) as f32
}

/// The inverse, so a fader put down where it was picked up reads the same
/// number.
pub fn travel_to_db(travel: f32) -> f32 {
    FADER.value(travel as f64) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fader_put_back_where_it_was_reads_the_same_number() {
        for db in [-60.0f32, -48.0, -24.0, -12.0, -6.0, -3.0, 0.0, 3.0, 6.0] {
            let back = travel_to_db(db_to_travel(db));
            assert!((back - db).abs() < 0.01, "{db} dB came back as {back}");
        }
    }

    #[test]
    fn the_useful_part_of_the_range_gets_most_of_the_fader() {
        // Catches the curvature backwards, which puts unity at 95% of the
        // travel.
        assert!(
            db_to_travel(-12.0) > 0.5,
            "−12 dB sat at {}",
            db_to_travel(-12.0)
        );
        assert!(
            (0.75..0.87).contains(&db_to_travel(0.0)),
            "unity sat at {} — a fader has it around four fifths up",
            db_to_travel(0.0)
        );
        assert_eq!(db_to_travel(applause_model::automation::GAIN_OFF as f32), 0.0);
        assert_eq!(db_to_travel(DB_MAX), 1.0);
        // And it is monotonic, or dragging up would sometimes turn it down.
        let mut last = -1.0;
        for i in 0..=120 {
            let t = db_to_travel(DB_MIN + i as f32 * 0.55);
            assert!(t >= last, "travel went backwards at step {i}");
            last = t;
        }
    }

    #[test]
    fn a_short_console_squeezes_the_fader_before_it_loses_anything_else() {
        // The fader is the only part with slack, so it is the part that gives.
        let tall = Geometry::new(1.0, 400.0, 3, 1);
        let short = Geometry::new(1.0, MIN_PANEL_H, 3, 1);
        assert!(short.fader_h < tall.fader_h, "the fader is what shrinks");
        assert_eq!(
            short.rack_rows, tall.rack_rows,
            "and three rows is the floor"
        );
        assert!(
            short.fader_h >= MIN_FADER_H,
            "but never past the point of being usable"
        );
    }

    #[test]
    fn a_short_console_sheds_chain_rows_rather_than_the_fader() {
        // Below that, the box gives before the fader does: a chain you have to
        // scroll is a nuisance, a fader you cannot set is useless.
        let eight = Geometry::new(1.0, 400.0, 8, 1);
        assert_eq!(eight.rack_rows, 8, "a tall console shows the whole chain");

        let squeezed = Geometry::new(1.0, 200.0, 8, 1);
        assert!(squeezed.rack_rows < 8, "a short one sheds rows");
        assert!(
            squeezed.rack_rows >= crate::rack::MIN_ROWS,
            "down to the floor and no further"
        );
        assert!(squeezed.fader_h >= MIN_FADER_H);
    }

    #[test]
    fn a_strip_always_fills_exactly_what_it_was_given() {
        // A bottom panel sizes to its content, so a strip that allocated less
        // than the panel would shrink the panel, and then itself, frame after
        // frame. Including the height where the contents no longer fit.
        for h in [MIN_PANEL_H, MIN_PANEL_H + 8.0, PANEL_H, 600.0] {
            assert_eq!(Geometry::new(1.0, h, 5, 2).total, h, "at {h} points");
        }
        // Except when the panel is shorter than a strip can possibly be, where
        // the console scrolls instead of drawing something illegible.
        let tiny = Geometry::new(1.0, 40.0, 3, 1);
        assert!(tiny.total > 40.0);
    }

    #[test]
    fn a_short_console_sheds_send_rows_before_chain_rows() {
        let roomy = Geometry::new(1.0, 500.0, 5, 4);
        assert_eq!((roomy.rack_rows, roomy.send_rows), (5, 4));

        let squeezed = Geometry::new(1.0, MIN_PANEL_H + 30.0, 5, 4);
        assert_eq!(squeezed.send_rows, 1, "the sends give first");
        assert!(squeezed.rack_rows >= crate::rack::MIN_ROWS);
        assert!(squeezed.fader_h >= MIN_FADER_H);
    }

    #[test]
    fn the_zoom_is_horizontal_only() {
        let (narrow, wide) = (
            Geometry::new(0.6, 300.0, 3, 1),
            Geometry::new(2.2, 300.0, 3, 1),
        );
        assert!(wide.w > narrow.w, "width follows the zoom");
        assert_eq!(wide.fader_h, narrow.fader_h, "height does not");
        assert_eq!(wide.total, narrow.total);
    }
}
