//! **The two grids on screen**: the button that says what one is, the menu it
//! opens, and the small panel a key brings up.
//!
//! The timeline's button is on the transport bar and the notes' at the start
//! of the roll's strip, and everything about either is the same: one table of
//! sizes, which says every size there is, which is chosen, and the keys. So a
//! key pressed to find out what it does shows the whole of what there is to
//! find, and is put right with one click.

use applause_edit::action::Value;
use applause_edit::snap::{label, Feel, SIZES};
use applause_edit::{EditState, Focus, GridOf, PianoTarget, Snap};
use applause_model::ids::{ClipId, TrackId};
use applause_model::prefs::SessionPrefs;
use applause_time::MusicalTime;
use egui::{pos2, vec2, Align2, Button, Color32, Context, Id, Rect, RichText, Stroke, Ui};

use crate::intent::Intent;
use crate::theme;

/// The verbs of one grid.
struct Verbs {
    finer: &'static str,
    coarser: &'static str,
    triplet: &'static str,
    dotted: &'static str,
    toggle: &'static str,
    follow: &'static str,
    set: &'static str,
}

impl Verbs {
    /// The verb that puts a feel on the grid, or takes it off. Plain is what is
    /// left with neither, and has none.
    fn feel(&self, of: Feel) -> Option<&'static str> {
        match of {
            Feel::Straight => None,
            Feel::Triplet => Some(self.triplet),
            Feel::Dotted => Some(self.dotted),
        }
    }
}

const TIMELINE: Verbs = Verbs {
    finer: "edit.cycle-snap",
    coarser: "edit.cycle-snap-back",
    triplet: "edit.snap-triplet",
    dotted: "edit.snap-dotted",
    toggle: "edit.toggle-snap",
    follow: "edit.snap-follows-zoom",
    set: "edit.set-snap",
};

const NOTES: Verbs = Verbs {
    finer: "edit.cycle-quantize",
    coarser: "edit.cycle-quantize-back",
    triplet: "edit.note-grid-triplet",
    dotted: "edit.note-grid-dotted",
    toggle: "edit.toggle-note-grid",
    follow: "edit.note-grid-follows-zoom",
    set: "edit.set-quantize",
};

fn verbs(of: GridOf) -> &'static Verbs {
    match of {
        GridOf::Timeline => &TIMELINE,
        GridOf::Notes => &NOTES,
    }
}

/// Which grid a verb changes, for the keys that bring the panel up.
pub fn changed_by(verb: &str) -> Option<GridOf> {
    [GridOf::Timeline, GridOf::Notes].into_iter().find(|of| {
        let v = verbs(*of);
        [v.finer, v.coarser, v.triplet, v.dotted, v.toggle, v.follow].contains(&verb)
    })
}

/// One of the grids as it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub of: GridOf,
    pub snap: Snap,
    /// It is as fine as the zoom allows.
    pub follows: bool,
    /// What is chosen here is chosen for the other as well.
    pub linked: bool,
    /// What is dragged lands on a line, and does not go by whole steps from
    /// where it was.
    pub lines: bool,
    /// The size saved with the project, which is what a recording is put on.
    pub saved: MusicalTime,
}

impl Shown {
    pub fn of(edit: &EditState, prefs: &SessionPrefs, of: GridOf, lines: bool) -> Self {
        Self {
            of,
            snap: edit.grid(of),
            follows: edit.follows(of),
            linked: edit.linked,
            lines,
            saved: match of {
                GridOf::Timeline => prefs.snap,
                GridOf::Notes => prefs.quantize,
            },
        }
    }

    /// The size in the fewest words: "1/16", "Auto 1/16", "off".
    pub fn size(&self) -> String {
        match (self.snap.on, self.follows) {
            (false, _) => "off".into(),
            (true, true) => format!("Auto {}", self.snap.label()),
            (true, false) => self.snap.label(),
        }
    }

    fn name(&self) -> &'static str {
        match (self.linked, self.of) {
            (true, _) => "Timeline and notes",
            (false, GridOf::Timeline) => "Timeline grid",
            (false, GridOf::Notes) => "Note grid",
        }
    }

    /// Where the keys of this grid are read, whichever place has them now.
    fn place(&self) -> Focus {
        match self.of {
            GridOf::Timeline => Focus::Arrange,
            GridOf::Notes => Focus::Piano(PianoTarget {
                track: TrackId(0),
                clip: ClipId(0),
            }),
        }
    }

    /// The key of a verb of this grid, as a menu writes it.
    fn key(&self, ctx: &Context, verb: &str) -> Option<String> {
        crate::offer::key_in(ctx, verb, self.place())
    }

    fn choose(&self, size: MusicalTime) -> Intent {
        Intent::act_with(verbs(self.of).set, Value::Text(label(size)))
    }

    fn feel(&self) -> Feel {
        Feel::of(self.snap.grid)
    }
}

/// The button of a grid, and the menu it opens. It says whose grid it is where
/// that is the notes' and not the one for everything.
pub fn button(ui: &mut Ui, grid: &Shown) -> Vec<Intent> {
    let mut out = Vec::new();
    let word = match grid.of {
        GridOf::Notes if !grid.linked => "Note grid",
        _ => "Grid",
    };
    let button = Button::selectable(grid.snap.on, format!("{word} {} ▾", grid.size()))
        .frame_when_inactive(true);
    let (resp, _) = egui::containers::menu::MenuButton::from_button(button)
        .ui(ui, |ui| menu(ui, grid, &mut out));
    crate::a11y::button(&resp, format!("{}: {}", grid.name(), grid.size()));
    spot(ui, grid.of, Spot::Button(resp.rect));
    let v = verbs(grid.of);
    let keys = [
        (v.finer, "finer"),
        (v.coarser, "coarser"),
        (v.toggle, "on or off"),
    ];
    let keys = keys.map(|(verb, does)| {
        let key = grid.key(ui.ctx(), verb);
        key.map(|key| format!("{key}: {does}"))
    });
    let keys: Vec<String> = keys.into_iter().flatten().collect();
    let what = match (grid.linked, grid.of) {
        (true, _) => "Where clips and notes land, and what notes are quantized to",
        (false, GridOf::Timeline) => "Where clips, markers and automation land",
        (false, GridOf::Notes) => "Where notes land, and what they are quantized to",
    };
    resp.on_hover_text(format!("{what}\n{}", keys.join(" · ")));
    out
}

/// How big a size is in the table, and what the feels are named in.
const CELL: egui::Vec2 = vec2(40.0, 20.0);
const NAMED: f32 = 62.0;

/// Everything there is to choose about a grid.
pub fn menu(ui: &mut Ui, grid: &Shown, out: &mut Vec<Intent>) {
    let v = verbs(grid.of);
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
    ui.set_min_width(NAMED + SIZES.len() as f32 * (CELL.x + 2.0));
    ui.label(RichText::new(grid.name()).color(theme::text_dim()));
    let asked = table(ui, grid);
    if let Some(size) = asked {
        out.push(grid.choose(size));
        ui.close();
    }
    let mut row = |ui: &mut Ui, on: bool, text: &str, asks: Intent, tip: &str| {
        let mut button = Button::selectable(on, text);
        if let Intent::Action(verb, _) = &asks {
            if let Some(key) = grid.key(ui.ctx(), verb) {
                button = button.shortcut_text(key);
            }
        }
        let resp = ui.add(button).on_hover_text(tip);
        crate::a11y::toggle(&resp, text, on);
        if resp.clicked() {
            out.push(asks);
            ui.close();
        }
    };
    let act = |verb: &'static str| Intent::act(verb);
    let tip = "Things land wherever they are let go of";
    row(ui, !grid.snap.on, "Off", act(v.toggle), tip);
    let fine = match grid.follows {
        true => format!("Follows the zoom: {} now", grid.snap.label()),
        false => "Follows the zoom".to_string(),
    };
    let tip = "As fine as can still be aimed at, however far this is zoomed";
    row(ui, grid.follows, &fine, act(v.follow), tip);
    let of = match grid.of {
        GridOf::Timeline => "timeline",
        GridOf::Notes => "notes",
    };
    let link = Intent::act_with("edit.link-grids", Value::Text(of.into()));
    let tip = "What is chosen for one is chosen for the other as well";
    row(
        ui,
        grid.linked,
        "Same in the timeline and the notes",
        link,
        tip,
    );
    ui.separator();
    let tip = "On, what is dragged lands on a line of the grid. Off, it goes by whole steps from \
        where it was, and stays as far off the line as it is";
    let lines = act("roll.snap-to-lines");
    row(ui, grid.lines, "Drags land on a line", lines, tip);
    match grid.of {
        GridOf::Timeline => {
            let tip = "Each selected clip to the line nearest its beginning";
            let now = act("clip.snap-to-grid");
            row(ui, false, "Put Clips on the Grid Now", now, tip);
        }
        GridOf::Notes => {
            let tip = "The selected notes to the lines nearest them";
            row(ui, false, "Quantize Now", act("note.quantize"), tip);
            let tip = "How much of the way, with how much swing, and to what";
            let panel = act("roll.shape-quantize");
            row(ui, false, "Quantize by Strength and Swing…", panel, tip);
        }
    }
    let other = match SIZES.contains(&grid.feel().straight(grid.snap.grid)) {
        true => "Other…".to_string(),
        false => format!("Other… ({})", grid.snap.label()),
    };
    let tip = "Any size, as 1/8t or as a number of ticks";
    row(ui, false, &other, act(v.set), tip);
}

/// Every size there is, plain, in triplets and dotted. The one clicked.
fn table(ui: &mut Ui, grid: &Shown) -> Option<MusicalTime> {
    let v = verbs(grid.of);
    let mut asked = None;
    ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
    for feel in Feel::ALL {
        ui.horizontal(|ui| {
            let key = v.feel(feel).and_then(|verb| grid.key(ui.ctx(), verb));
            let named = match key {
                Some(key) => format!("{}  {key}", feel.name()),
                None => feel.name().to_string(),
            };
            let (r, _) = ui.allocate_exact_size(vec2(NAMED, CELL.y), egui::Sense::hover());
            let font = egui::TextStyle::Small.resolve(ui.style());
            let left = pos2(r.min.x, r.center().y);
            ui.painter()
                .text(left, Align2::LEFT_CENTER, named, font, theme::text_dim());
            for plain in SIZES {
                let size = feel.of_straight(*plain);
                if feel != Feel::Straight && size == *plain {
                    ui.allocate_space(CELL);
                    continue;
                }
                if cell(ui, CELL, &label(size), chosen(grid, size)) {
                    asked = Some(size);
                }
            }
        });
    }
    asked
}

/// How a size is marked.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mark {
    No,
    /// It is the grid.
    Yes,
    /// It is what the grid is when it is on again.
    Kept,
}

fn chosen(grid: &Shown, size: MusicalTime) -> Mark {
    match (grid.snap.grid == size, grid.snap.on) {
        (false, _) => Mark::No,
        (true, true) => Mark::Yes,
        (true, false) => Mark::Kept,
    }
}

/// One size, or one of the other things to choose. Whether it was clicked.
fn cell(ui: &mut Ui, size: egui::Vec2, text: &str, mark: Mark) -> bool {
    let button = Button::selectable(mark == Mark::Yes, RichText::new(text).small());
    let resp = ui.add_sized(size, button);
    if mark == Mark::Kept {
        let line = Stroke::new(1.0, theme::text_dim());
        let r = resp.rect.shrink(1.0);
        ui.painter()
            .rect_stroke(r, 3.0, line, egui::StrokeKind::Inside);
    }
    crate::a11y::toggle(&resp, text, mark == Mark::Yes);
    resp.clicked()
}

// -- the panel ----------------------------------------------------------

/// How long the panel stays after a key, and after the pointer has left it.
const STAYS: f64 = 1.8;
const LEFT: f64 = 0.6;

/// What a surface says of where it is, for the panel to be put by.
#[derive(Clone, Copy, Debug)]
pub enum Spot {
    /// The grid's button.
    Button(Rect),
    /// What is edited, which the panel is never over.
    Canvas(Rect),
}

#[derive(Clone, Copy, Default)]
struct Spots {
    pass: u64,
    button: Option<Rect>,
    canvas: Option<Rect>,
}

fn spots_id(ctx: &Context, of: GridOf) -> Id {
    Id::new(("grid-spots", of, ctx.viewport_id()))
}

/// What of the notes was drawn since this was last asked.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Seen {
    /// Notes to edit, as a roll or as a sheet.
    pub notes: bool,
    /// A strip with their grid on it.
    pub strip: bool,
}

impl Seen {
    fn id() -> Id {
        Id::new("note-grid-seen")
    }

    /// Notes were drawn with nowhere of their own to say their grid.
    pub fn bare(self) -> bool {
        self.notes && !self.strip
    }
}

/// What was drawn since the last time this was called, in any window.
pub fn seen(ctx: &Context) -> Seen {
    ctx.data_mut(|d| std::mem::take(d.get_temp_mut_or_default(Seen::id())))
}

/// Say that the notes' grid is on a strip over them.
pub fn on_a_strip(ctx: &Context) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Seen>(Seen::id()).strip = true);
}

/// Ask for one more frame if what was drawn since [`seen`] is not what it said,
/// for the bar at the top to come to say it.
pub fn settle(ctx: &Context, was: Seen) {
    let now: Seen = ctx.data(|d| d.get_temp(Seen::id())).unwrap_or_default();
    if now.bare() != was.bare() {
        ctx.request_repaint();
    }
}

/// Say where the button of a grid is this frame, or what it is the grid of. The
/// first to say so is the one gone by: a stack of rolls has one strip.
pub fn spot(ui: &Ui, of: GridOf, at: Spot) {
    let ctx = ui.ctx();
    if let (GridOf::Notes, Spot::Canvas(_)) = (of, at) {
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Seen>(Seen::id()).notes = true);
    }
    let (id, pass) = (spots_id(ctx, of), ctx.cumulative_pass_nr());
    ctx.data_mut(|d| {
        let spots = d.get_temp_mut_or_default::<Spots>(id);
        if spots.pass != pass {
            *spots = Spots {
                pass,
                ..Spots::default()
            };
        }
        match at {
            Spot::Button(r) => spots.button.get_or_insert(r),
            Spot::Canvas(r) => spots.canvas.get_or_insert(r),
        };
    });
}

/// Where the panel's lower left corner is: over the top edge of what is being
/// edited, under the button it is about.
fn corner(ctx: &Context, of: GridOf) -> (egui::Pos2, Align2) {
    let spots: Spots = ctx
        .data(|d| d.get_temp(spots_id(ctx, of)))
        .unwrap_or_default();
    let screen = ctx.content_rect();
    let shown = spots.pass == ctx.cumulative_pass_nr();
    match (spots.canvas, spots.button) {
        (Some(canvas), button) if shown => {
            let x = button.map_or(canvas.min.x, |b| b.min.x);
            (pos2(x, canvas.min.y - 1.0), Align2::LEFT_BOTTOM)
        }
        (None, Some(button)) if shown => (button.left_bottom(), Align2::LEFT_TOP),
        // Nothing of it is on screen: by the bar at the foot, out of the way.
        _ => {
            let foot = pos2(screen.center().x, screen.max.y - 34.0);
            (foot, Align2::CENTER_BOTTOM)
        }
    }
}

/// The panel that a key about a grid brings up for a moment.
#[derive(Default)]
pub struct Panel {
    up: Option<Up>,
}

struct Up {
    of: GridOf,
    until: f64,
    /// The window the key was pressed in.
    window: egui::ViewportId,
}

impl Panel {
    /// Bring it up, or keep it up, for this grid.
    pub fn raise(&mut self, ctx: &Context, of: GridOf) {
        self.up = Some(Up {
            of,
            until: ctx.input(|i| i.time) + STAYS,
            window: ctx.viewport_id(),
        });
        ctx.request_repaint();
    }

    /// Which grid it is up for.
    pub fn is_up(&self) -> Option<GridOf> {
        self.up.as_ref().map(|up| up.of)
    }

    /// Draw it, if it is up in this window. `grid` says what the grid it is
    /// about is now.
    pub fn show(&mut self, ctx: &Context, grid: impl Fn(GridOf) -> Shown) -> Vec<Intent> {
        let now = ctx.input(|i| i.time);
        let mut out = Vec::new();
        let Some(up) = (self.up.as_mut()).filter(|up| up.window == ctx.viewport_id()) else {
            return out;
        };
        if now > up.until {
            self.up = None;
            return out;
        }
        let grid = grid(up.of);
        let (at, pivot) = corner(ctx, up.of);
        let area = egui::Area::new(Id::new("grid-panel"))
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(at)
            .constrain_to(ctx.content_rect().shrink(2.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .show(ui, |ui| face(ui, &grid, &mut out));
            });
        let over = ctx.input(|i| i.pointer.latest_pos());
        if over.is_some_and(|p| area.response.rect.contains(p)) || !out.is_empty() {
            up.until = up.until.max(now + LEFT);
        }
        let left = std::time::Duration::from_secs_f64((up.until - now).max(0.0) + 0.02);
        ctx.request_repaint_after(left);
        out
    }
}

/// The panel's two rows: every size with the keys that go along them at its
/// ends, and under them what else there is.
fn face(ui: &mut Ui, grid: &Shown, out: &mut Vec<Intent>) {
    let v = verbs(grid.of);
    let feel = grid.feel();
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
    ui.spacing_mut().item_spacing = vec2(2.0, 3.0);
    let dim = |text: String| RichText::new(text).small().color(theme::text_dim());
    let key = |ui: &Ui, verb: &str| grid.key(ui.ctx(), verb).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(dim(format!("{} ◀", key(ui, v.coarser))));
        let known = SIZES.contains(&feel.straight(grid.snap.grid));
        for plain in SIZES {
            let size = feel.of_straight(*plain);
            if cell(ui, CELL, &label(size), chosen(grid, size)) {
                out.push(grid.choose(size));
            }
        }
        if !known {
            cell(
                ui,
                vec2(60.0, CELL.y),
                &grid.snap.label(),
                chosen(grid, grid.snap.grid),
            );
        }
        ui.label(dim(format!("▶ {}", key(ui, v.finer))));
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new(grid.name()).small().color(name_ink(grid)));
        ui.add_space(8.0);
        let choice = |ui: &mut Ui, on: bool, text: &str, verb: Option<&'static str>| {
            let said = verb.and_then(|verb| grid.key(ui.ctx(), verb));
            let mut button = Button::selectable(on, RichText::new(text).small());
            if let Some(key) = said {
                button = button.shortcut_text(RichText::new(key).small());
            }
            let resp = ui.add(button.min_size(vec2(0.0, CELL.y)));
            crate::a11y::toggle(&resp, text, on);
            resp.clicked()
        };
        for of in Feel::ALL {
            let verb = v.feel(of);
            if choice(ui, feel == of, of.name(), verb) && feel != of {
                // Plain is what the feel there is comes off to.
                out.extend(verb.or(v.feel(feel)).map(Intent::act));
            }
        }
        ui.add_space(8.0);
        if choice(ui, !grid.snap.on, "Off", Some(v.toggle)) {
            out.push(Intent::act(v.toggle));
        }
        if choice(ui, grid.follows, "Follows the zoom", Some(v.follow)) {
            out.push(Intent::act(v.follow));
        }
    });
}

/// The grid's name, dimmer while it is off.
fn name_ink(grid: &Shown) -> Color32 {
    match grid.snap.on {
        true => theme::text(),
        false => theme::text_dim(),
    }
}
