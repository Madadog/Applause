//! **Sheet music**: notes drawn as notation, and edited there.
//!
//! One surface in two places. In a piano roll's place it shows the roll's own
//! clips, with the same selection, playhead and time axis, so that going from
//! one to the other and back loses nothing. On its own it is the whole song as
//! a score, a staff or two for every MIDI track.
//!
//! What the notes *say* is worked out in `applause_music::notation` and kept
//! by [`applause_edit::score::Score`]. Nothing here changes a note's timing to
//! draw it: what is on the page is a reading, and the performance is as it
//! was played. The parts:
//!
//! | | |
//! |---|---|
//! | [`font`] | the music font, and turning the notation's ink into shapes. |
//! | [`plan`] | where everything on the page is. |
//! | `paint` | staves, signs, names, chords, the playhead. |
//! | `hand` | the pointer: select, drag by step, rubber band, write. |
//! | [`write`] | writing notes, by the pointer or by the letter. |
//! | `tools` | the strip of buttons over the page. |

use std::collections::BTreeMap;
use std::sync::Arc;

use applause_edit::harmony::Analysis;
use applause_edit::ops::score::Length;
use applause_edit::score::{Look, Score, Want};
use applause_edit::{neck, Focus, GridOf, Selection};
use applause_model::document::Document;
use applause_model::ids::{ClipId, IdAlloc, TrackId};
use applause_model::prefs::Staff;
use applause_model::track::TrackKind;
use applause_model::transport::Transient;
use applause_session::Audition;
use egui::{pos2, Rect, Ui};

use crate::intent::Intent;
use crate::view::View;

pub mod font;
mod hand;
pub mod keys;
mod paint;
pub mod plan;
pub mod print;
mod tools;
pub use tools::LENGTHS;
pub mod write;

use plan::{Frame, Line, Plan};

/// How tall the strip of buttons is.
pub const TOOLS_H: f32 = 26.0;
/// How tall the strip of bar numbers is, and the one of chords under it: the
/// roll's own ruler and lane.
const RULER_H: f32 = crate::piano::RULER_H;
const CHORDS_H: f32 = crate::chord_lane::CHORDS_H;
/// The room over each system of a page, for markers and for chords.
const OVER_H: f32 = 32.0;
/// Page margins.
const MARGIN: f32 = 18.0;
/// How far a page's staves stand in, for the names of the tracks.
const NAMES_W: f32 = 104.0;

/// The sizes a staff can be, in points from one line to the next.
const SIZES: (f32, f32) = (4.0, 14.0);
const SIZE: f32 = 6.7;

/// What a project remembers about its sheet music while it is open.
pub struct State {
    /// The piano roll's place shows a sheet.
    pub on: bool,
    /// Lines down a page, rather than one that runs along the timeline.
    pub pages: bool,
    /// From one staff line to the next, in points.
    pub size: f32,
    /// What a PDF of it is for. The settings keep it.
    pub paper: crate::pdf::Paper,
    pub look: Look,
    /// Each track's clef, whether it has tablature, and whether it is left out
    /// of the whole score: the project's own, as it was last seen.
    pub staves: BTreeMap<TrackId, Staff>,
    /// Notes are being written: a click adds one, and so do the letters.
    pub writing: bool,
    pub length: Length,
    pub caret: Option<write::Caret>,
    /// The whole score's own time axis.
    pub view: View,
    pub roll: Spot,
    pub score: Spot,
    /// A note being sounded with nothing holding it down, and until when.
    shot: Option<(Audition, f64)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            on: false,
            pages: false,
            size: SIZE,
            paper: crate::pdf::Paper::default(),
            look: Look::default(),
            staves: BTreeMap::new(),
            writing: false,
            length: Length::default(),
            caret: None,
            view: View::default(),
            roll: Spot::default(),
            score: Spot::default(),
            shot: None,
        }
    }
}

impl State {
    /// The tracks of the whole score: every MIDI track not left out.
    pub fn everyone(&self, doc: &Document) -> Vec<Want> {
        neck::everyone(doc, |t| self.staff(t))
    }

    /// How a track is written.
    pub fn staff(&self, track: TrackId) -> Staff {
        self.staves.get(&track).copied().unwrap_or_default()
    }

    pub fn want(&self, doc: &Document, track: TrackId) -> Want {
        neck::want(doc, track, self.staff(track))
    }

    /// Sound a note with nothing holding it down, until `until` by egui's
    /// clock.
    pub fn strike(&mut self, sound: Audition, until: f64) {
        self.shot = Some((sound, until));
    }

    pub fn resize(&mut self, by: f32) {
        self.size = (self.size * by).clamp(SIZES.0, SIZES.1);
    }
}

/// One of the two places a sheet is drawn, and what it had on it last.
pub struct Spot {
    pub score: Score,
    pub plan: Plan,
    pub frame: Frame,
    /// How far down it is scrolled, in points.
    pub scroll: f32,
    /// The lines on show and the area they are in: what the pointer is read
    /// against, and what a test looks a note up in.
    pub lines: Vec<Line>,
    pub canvas: Rect,
    pub sp: f32,
    /// How tall all of it is.
    tall: f32,
    grab: hand::Grab,
    /// The playing bar was last seen on this line of the page.
    followed: Option<usize>,
    /// Show empty bars after the last one of a page.
    blank: bool,
    /// It is for a printer, which has no pixels to keep to.
    paper: bool,
}

impl Default for Spot {
    fn default() -> Self {
        Self {
            score: Score::default(),
            plan: Plan::default(),
            frame: Frame::default(),
            scroll: 0.0,
            lines: Vec::new(),
            canvas: Rect::NOTHING,
            sp: SIZE,
            tall: 0.0,
            grab: hand::Grab::default(),
            followed: None,
            blank: false,
            paper: false,
        }
    }
}

impl Spot {
    /// Where a note is drawn, on the screen. For tests and for the QA script.
    pub fn place_of(&self, note: applause_edit::score::NoteRef) -> Option<egui::Pos2> {
        self.heads()
            .find(|(_, _, h)| h.id == note && !h.tied_in)
            .map(|(at, _, _)| at)
    }

    /// The numbers of the tablature on a line of music: where the middle of each
    /// is, whose, and what it is of.
    fn numbers<'a>(&'a self, line: &'a Line) -> impl Iterator<Item = Number<'a>> + 'a {
        let groups = self.frame.groups.iter().filter_map(|g| g.tab.is_some().then_some(g));
        groups.flat_map(move |g| {
            line.bars.iter().flat_map(move |p| {
                let inks = &p.laid.staves[g.staves.clone()];
                let heads = inks.iter().flat_map(|i| &i.heads).filter(|h| !h.tied_in);
                heads.filter_map(move |head| {
                    let place = self.score.place(g.track, head.id)?;
                    // A chord's heads stand to both sides of its stem where they
                    // are close, and its numbers do not.
                    let x = if head.len > 0 { p.laid.x_of(head.at) } else { head.x };
                    let y = self.string(line, g, place.string as usize);
                    let at = pos2(self.canvas.min.x + p.x + x * self.sp, y);
                    Some(Number { at, group: g, bar: p.bar, head, place })
                })
            })
        })
    }

    /// Every number on show, as a test sees it: where, of which note, and what.
    pub fn frets(&self) -> Vec<(egui::Pos2, applause_edit::score::NoteRef, applause_edit::score::tab::Place)> {
        let all = self.lines.iter().flat_map(|l| self.numbers(l));
        all.map(|n| (n.at, n.head.id, n.place)).collect()
    }

    /// Every notehead on show: where, on which staff, and what.
    pub fn heads(
        &self,
    ) -> impl Iterator<Item = (egui::Pos2, usize, &applause_edit::score::engrave::HeadAt)> {
        self.lines.iter().flat_map(move |l| {
            l.bars.iter().flat_map(move |p| {
                (p.laid.staves.iter().enumerate()).flat_map(move |(s, ink)| {
                    let top = self.top(l, s);
                    ink.heads.iter().map(move |h| {
                        let x = self.canvas.min.x + p.x + h.x * self.sp;
                        (pos2(x, top + h.y * self.sp), s, h)
                    })
                })
            })
        })
    }

    /// The top line of a staff, on the screen, on a whole pixel.
    fn top(&self, line: &Line, staff: usize) -> f32 {
        let y = self.frame.staves.get(staff).map_or(0.0, |s| s.y);
        self.snap(self.canvas.min.y + line.y + y * self.sp)
    }

    /// The line of a string of a track's tablature, on the screen: any past the
    /// last is the highest line.
    fn string(&self, line: &Line, g: &plan::Group, string: usize) -> f32 {
        let y = g.tab.as_ref().map_or(0.0, |t| t.line(string));
        self.snap(self.canvas.min.y + line.y + y * self.sp)
    }

    /// The last line of what a track has on a line of music.
    fn foot(&self, line: &Line, g: &plan::Group) -> f32 {
        match g.tab {
            Some(_) => self.string(line, g, 0),
            None => self.top(line, g.staves.end - 1) + self.sp * 4.0,
        }
    }

    fn snap(&self, v: f32) -> f32 {
        if self.paper {
            v
        } else {
            v.round()
        }
    }
}

/// A number of the tablature.
struct Number<'a> {
    at: egui::Pos2,
    group: &'a plan::Group,
    bar: usize,
    head: &'a applause_edit::score::engrave::HeadAt,
    place: applause_edit::score::tab::Place,
}

/// A sheet, for the length of one frame.
pub struct Sheet<'a> {
    pub doc: &'a Document,
    /// Which document it is, and its revision.
    pub version: (u64, u64),
    pub heard: &'a Arc<Analysis>,
    pub sel: &'a Selection,
    pub focus: Focus,
    pub transient: &'a Transient,
    pub ids: &'a mut IdAlloc,
    pub state: &'a mut State,
    /// The time axis it runs along. `None` for the whole score, which has its
    /// own.
    pub view: Option<&'a mut View>,
    /// The tracks and the clips the roll would show; unused by the whole
    /// score.
    pub groups: &'a [(applause_edit::PianoTarget, Vec<ClipId>)],
    pub follow: bool,
    /// It is in a window of its own.
    pub detached: bool,
}

/// What one frame of a sheet works with, besides the document.
struct Page<'a> {
    doc: &'a Document,
    heard: &'a Arc<Analysis>,
    sel: &'a Selection,
    focus: Focus,
    playhead: i64,
    playing: bool,
    /// The whole score, rather than some clips.
    whole: bool,
    pages: bool,
    open: &'a [ClipId],
    /// Left of the music, in the running layout: names and clefs.
    gutter: Rect,
    /// Bar numbers and chords, in the running layout.
    ruler: Rect,
    chords: Rect,
    /// Where all of it is.
    body: Rect,
}

impl Sheet<'_> {
    pub fn show_in(self, ui: &mut Ui, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let whole = self.view.is_none();
        let want = match whole {
            true => self.state.everyone(self.doc),
            false => (self.groups.iter())
                .map(|(t, _)| self.state.want(self.doc, t.track))
                .collect(),
        };
        let (bar, body) = rect.split_top_bottom_at_y(rect.min.y + TOOLS_H.min(rect.height()));
        out.extend(tools::show(
            ui,
            bar,
            self.state,
            self.doc,
            whole,
            self.detached,
            &want,
        ));
        if want.is_empty() {
            let say = match self.doc.tracks.iter().any(|t| t.kind == TrackKind::Midi) {
                true => "every track is left out: choose some under Staves",
                false => "there are no MIDI tracks to write out",
            };
            ui.painter().text(
                body.center(),
                egui::Align2::CENTER_CENTER,
                say,
                egui::FontId::proportional(13.0),
                crate::theme::text_dim(),
            );
            return out;
        }

        crate::grids::spot(ui, GridOf::Notes, crate::grids::Spot::Canvas(body));
        let mut spot = std::mem::take(match whole {
            true => &mut self.state.score,
            false => &mut self.state.roll,
        });
        let mut own = self.state.view.clone();
        let view = self.view.unwrap_or(&mut own);
        let open: Vec<ClipId> = match whole {
            true => Vec::new(),
            false => self.groups.iter().flat_map(|(_, c)| c.clone()).collect(),
        };
        let pages = self.state.pages;

        let side = crate::arrange::HEADER_W.min(body.width() * 0.5);
        let (body, bar) = body.split_left_right_at_x(body.max.x - crate::piano::SCROLL_W);
        let mut page = Page {
            doc: self.doc,
            heard: self.heard,
            sel: self.sel,
            focus: self.focus,
            playhead: self.transient.playhead.0,
            playing: self.transient.playing,
            whole,
            pages,
            open: &open,
            gutter: Rect::NOTHING,
            ruler: Rect::NOTHING,
            chords: Rect::NOTHING,
            body,
        };
        spot.canvas = body;
        if !pages {
            let (_, right) = body.split_left_right_at_x(body.min.x + side);
            let (ruler, rest) = right.split_top_bottom_at_y(right.min.y + RULER_H);
            let (chords, canvas) = rest.split_top_bottom_at_y(rest.min.y + CHORDS_H);
            page.gutter = Rect::from_min_max(body.min, pos2(right.min.x, body.max.y));
            page.ruler = ruler;
            page.chords = chords;
            spot.canvas = canvas;
        }

        // A staff space is a whole number of pixels, or the lines would be
        // different distances apart.
        let ppp = ui.ctx().pixels_per_point();
        spot.sp = (self.state.size * ppp).round().max(3.0) / ppp;

        let keep = self.version;
        (spot.score).look(self.doc, keep, self.heard, &want, &open, self.state.look);
        let over = if pages { OVER_H / spot.sp } else { 0.5 };
        spot.frame = Frame::new(&mut spot.score, &want, self.doc, over);
        spot.plan.on(&spot.frame);

        // The wheel first, then everything is laid out where that left it, and
        // the pointer is read against what is drawn.
        let resp = ui.interact(
            spot.canvas,
            crate::pane::id(("sheet", whole)),
            egui::Sense::click_and_drag(),
        );
        crate::a11y::button(&resp, "Sheet");
        spot.navigate(ui, &page, view, &mut self.state.size, bar);
        if self.follow && page.playing {
            spot.follow(&page, view);
        }
        spot.blank = self.state.writing;
        spot.lay(&page, view);
        out.extend(page.locate(ui, &spot));
        page.paint(ui, &spot, self.state, bar);
        out.extend(page.hand(ui, &resp, &mut spot, self.state, self.ids));
        out.extend(page.shot(ui, self.state));

        if whole {
            self.state.view = own;
            self.state.score = spot;
        } else {
            self.state.roll = spot;
        }
        out
    }
}

impl Spot {
    /// Work out which lines are on show and lay them out.
    fn lay(&mut self, page: &Page, view: &View) {
        let (w, h) = (self.canvas.width(), self.canvas.height());
        self.lines.clear();
        if page.pages {
            let x = MARGIN
                + if self.frame.groups.len() > 1 {
                    NAMES_W
                } else {
                    10.0
                };
            let room = ((w - x - MARGIN) / self.sp).max(20.0);
            // Empty bars past the end only for somebody about to fill them.
            let more = if self.blank { 4 } else { 0 };
            let n = (self.plan)
                .lines(&mut self.score, &self.frame, room, more)
                .len();
            let each = self.frame.height * self.sp;
            self.tall = each * n as f32 + MARGIN * 2.0;
            self.scroll = self.scroll.clamp(0.0, (self.tall - h).max(0.0));
            let from = ((self.scroll - MARGIN) / each).floor().max(0.0) as usize;
            for i in from..n {
                let y = MARGIN + each * i as f32 - self.scroll;
                if y > h {
                    break;
                }
                let line = (self.plan).line(&mut self.score, &self.frame, i, (x, y), self.sp);
                self.lines.push(line);
            }
        } else {
            self.tall = self.frame.height * self.sp;
            self.scroll = self.scroll.clamp(0.0, (self.tall - h).max(0.0));
            // Less than a windowful stands a little above the middle.
            let y = ((h - self.tall) * 0.4).max(0.0) - self.scroll;
            let (origin, clock) = (view.origin.0, view.px_per_tick_at(view.origin));
            let mut line =
                (self.plan).running(&mut self.score, &self.frame, origin, clock, w, self.sp);
            line.y = y;
            self.lines.push(line);
        }
    }

    /// The wheel and the scroll bar. The modifiers are the roll's: Shift for
    /// time, Ctrl to zoom it, Alt for the size of the staff.
    fn navigate(&mut self, ui: &Ui, page: &Page, view: &mut View, size: &mut f32, bar: Rect) {
        let id = crate::pane::id(("sheet-scroll", page.whole));
        let resp = ui.interact(bar, id, egui::Sense::click_and_drag());
        let per = self.tall.max(1.0) / bar.height().max(1.0);
        if resp.dragged() {
            self.scroll += resp.drag_delta().y * per;
        } else if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
            self.scroll = (p.y - bar.min.y) * per - self.canvas.height() * 0.5;
        }

        let over = ui.rect_contains_pointer(page.body);
        let middle = ui.input(|i| i.pointer.middle_down());
        if !over {
            return;
        }
        let (wheel, zoom, mods, at, moved) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.modifiers,
                i.pointer.hover_pos(),
                i.pointer.delta(),
            )
        });
        let w = self.canvas.width();
        let ax = at.map_or(w * 0.5, |p| (p.x - self.canvas.min.x).max(0.0));
        let pages = page.pages;
        // Along a line its notes may have spread, points are worth less time
        // than the timeline's.
        let spread = self
            .lines
            .first()
            .and_then(|l| l.bars.first())
            .map_or(1.0, |p| {
                let b = &self.score.bars()[p.bar];
                let clock = (b.len as f64 * view.px_per_tick_at(view.origin)) as f32;
                (clock / (p.laid.w * self.sp).max(1.0)).min(1.0)
            });
        let by = match zoom != 1.0 {
            true => zoom,
            false if mods.command => 1.0015f32.powf(wheel.y),
            false => 1.0,
        };
        if by != 1.0 && pages || mods.alt && wheel.y != 0.0 {
            let by = if mods.alt {
                1.0015f32.powf(wheel.y)
            } else {
                by
            };
            *size = (*size * by).clamp(SIZES.0, SIZES.1);
        } else if by != 1.0 {
            view.zoom_at(ax, by, w);
        } else if mods.shift && !pages {
            view.pan(-(wheel.x + wheel.y) * spread);
        } else if !mods.command {
            self.scroll -= wheel.y;
            if !pages {
                view.pan(-wheel.x * spread);
            }
        }
        if middle {
            self.scroll -= moved.y;
            if !pages {
                view.pan(-moved.x * spread);
            }
        }
    }

    /// Keep the playhead on show. Down a page, only when it comes to a new
    /// line, so that a hand on the scroll bar is not fought.
    fn follow(&mut self, page: &Page, view: &mut View) {
        if page.pages {
            let line = self.line_of(page.playhead);
            if line == self.followed {
                return;
            }
            self.followed = line;
        }
        self.reveal(page.playhead, page.pages, view);
    }

    /// Which line of the page a time is on.
    fn line_of(&self, at: i64) -> Option<usize> {
        let bars = self.score.bars();
        (!bars.is_empty())
            .then(|| applause_edit::score::metre::bar_at(bars, at))
            .and_then(|b| self.plan.line_of(b))
    }

    /// Scroll so that a time is on show, if it was not in the last frame.
    pub fn reveal(&mut self, at: i64, pages: bool, view: &mut View) {
        if pages {
            let Some(n) = self.line_of(at) else {
                return;
            };
            let each = self.frame.height * self.sp;
            let (top, h) = (MARGIN + each * n as f32, self.canvas.height());
            if top < self.scroll || top + each > self.scroll + h {
                self.scroll = top - MARGIN;
            }
            return;
        }
        // By what was drawn, since a bar is as wide as its notes are.
        let bars = self.score.bars();
        let Some(line) = self.lines.first().filter(|_| !bars.is_empty()) else {
            return;
        };
        let shown = 0.0..self.canvas.width() * 0.92;
        if (line.x_of(at, bars, self.sp)).is_none_or(|x| !shown.contains(&x)) {
            let b = applause_edit::score::metre::bar_at(bars, at);
            view.origin = applause_time::MusicalTime(bars[b].at);
        }
    }
}
