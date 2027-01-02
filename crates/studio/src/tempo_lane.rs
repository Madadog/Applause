//! **The tempo lane** — the tempo map, drawn under the ruler and edited there.
//!
//! Each segment of the map is a chip where it starts, reading its tempo, and
//! its meter where the meter changes. A chip can be dragged along the
//! timeline, or up and down, which is its tempo ([`tempo_drag`]): whichever way
//! it is taken first. It can be retyped (double-click it, or its menu) or
//! removed; a double-click on the empty lane adds a tempo change there, and its
//! menu adds either kind. Each is ordinary `TempoCommand`s and one undo entry.
//!
//! Between a change that goes gradually to the next and that one there is a
//! slope, up where it gets faster and down where it gets slower: as high as the
//! lane whatever the tempos are, since it says that and not how much. The menu of
//! the chip, or of the lane where the slope would be, has the switch for it, and
//! the lane's also a field for one typed whole (`120 -> 140 over 4 bars`).
//!
//! The first segment is the map's anchor — every position needs a tempo — so
//! its tempo can be changed but it is never moved or removed.
//!
//! # Typed where it goes, not at the playhead
//!
//! The palette has the same verbs, and they act at the playhead. The lane does
//! not go through them: a value typed while the transport rolls would land
//! wherever the playhead had got to by the time Enter was pressed. The field
//! opens on the chip and holds the position it was opened for. What it accepts
//! is decided by the palette's own rules ([`tempo::bpm`], [`tempo::meter`]),
//! so a value refused there is refused here.

use egui::{pos2, vec2, CursorIcon, FontId, Rect, Sense, Stroke, Ui};

use applause_edit::action::tidy;
use applause_edit::actions::tempo;
use applause_edit::Snap;
use applause_model::tempo::TempoCommand;
use applause_model::transport::TransientCommand;
use applause_time::{MusicalTime, TempoMap, TempoSegment};

use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::tempo_drag;
use crate::theme;
use crate::view::View;

/// How tall the lane is.
pub const TEMPO_H: f32 = 18.0;

/// A chip squeezed by its neighbour shows no text, but stays this wide so it
/// can still be grabbed.
const SQUEEZED_W: f32 = 6.0;

/// Everything the lane reads.
pub struct TempoLane<'a> {
    pub map: &'a TempoMap,
    pub view: &'a View,
    pub snap: Snap,
    pub playhead: MusicalTime,
    /// Whether a take is running, which is filed by the tempo it was begun at:
    /// no tempo is taken hold of until it ends.
    pub recording: bool,
}

/// Which way a chip is dragged, settled as the drag begins.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    /// Along the timeline.
    Along,
    /// Up and down: its tempo.
    Up,
}

/// What a typed value changes.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Field {
    Tempo,
    Meter,
    /// A tempo, the one it goes to and how long that takes.
    Gradual,
}

/// The switch for a change that goes gradually to the next, on either menu.
const GRADUAL: &str = "Gradual Change to the Next Tempo";

/// A value being typed, held in egui's temp store while its field is open.
#[derive(Clone, Debug)]
struct Typing {
    at: MusicalTime,
    field: Field,
    text: String,
    /// Why the last Enter was refused, if it was.
    refused: Option<String>,
    /// Whether the field has taken the keyboard yet. It is given it once, with
    /// the suggested value selected so typing replaces it.
    focused: bool,
}

/// How near to the line of a bar, in points, a press is meant for the bar.
pub(crate) const BAR_NEAR: f32 = 9.0;

impl Typing {
    /// A field for `field` at `at`, suggesting what is in force there.
    fn open(map: &TempoMap, at: MusicalTime, field: Field) -> Self {
        let text = match field {
            Field::Tempo => tidy(map.bpm_at_tick(at)),
            Field::Meter => {
                let (n, d) = map.time_sig_at_tick(at);
                format!("{n}/{d}")
            }
            Field::Gradual => tempo::gradual_here(map, at),
        };
        Self {
            at,
            field,
            text,
            refused: None,
            focused: false,
        }
    }

    /// The commands the typed text means on `map`, or why it means none.
    fn commands(&self, map: &TempoMap) -> Result<Vec<TempoCommand>, String> {
        let at = self.at;
        let one = match self.field {
            Field::Gradual => return tempo::gradual_at(map, at, &self.text),
            Field::Tempo => {
                let typed = self.text.trim();
                let n = typed
                    .parse::<f64>()
                    .map_err(|_| format!("`{typed}` is not a tempo"))?;
                TempoCommand::SetSegment {
                    at,
                    bpm: tempo::bpm(n)?,
                }
            }
            Field::Meter => {
                let (numer, denom) = tempo::meter(&self.text)?;
                TempoCommand::SetTimeSignature { at, numer, denom }
            }
        };
        Ok(vec![one])
    }
}

impl TempoLane<'_> {
    pub fn show(&self, ui: &Ui, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::lane());
        p.line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0, theme::grid()),
        );
        let x_of = |t: MusicalTime| rect.min.x + self.view.x_of(t);
        // A tempo or a meter is nearly always for a bar: near the line of one, it is that.
        let tick = |x: f32| {
            let at = self.view.tick_at(x - rect.min.x);
            let bar = self.map.start_of_bar(self.map.bar_beat_at(at).bar);
            let near = |bar: &MusicalTime| (x_of(*bar) - x).abs() < BAR_NEAR;
            let bar = [bar, self.map.next_bar(at)].into_iter().filter(near);
            let bar = bar.min_by_key(|bar| (*bar - at).0.abs());
            bar.filter(|_| self.snap.active()).unwrap_or_else(|| self.snap.nearest(at))
        };
        let typing_key = ui.id().with("tempo-typing");
        let menu_key = ui.id().with("tempo-menu-at");

        // The lane's own strip first, so the chips drawn on it are on top: a
        // later widget wins an overlap.
        let lane = ui.interact(rect, ui.id().with("tempo-lane"), Sense::click());
        if let Some(pos) = lane.interact_pointer_pos() {
            if lane.twice() {
                let typing = Typing::open(self.map, tick(pos.x), Field::Tempo);
                ui.data_mut(|d| d.insert_temp(typing_key, typing));
            } else if lane.clicked() {
                let at = self.view.tick_at(pos.x - rect.min.x);
                out.push(Intent::Live(TransientCommand::Locate { at }));
            }
            if lane.secondary_clicked() {
                ui.data_mut(|d| d.insert_temp(menu_key, tick(pos.x).0));
            }
        }
        lane.context_menu(|ui| {
            let at = MusicalTime(ui.data(|d| d.get_temp(menu_key)).unwrap_or_default());
            for (field, label) in [
                (Field::Tempo, "Add Tempo Change Here…"),
                (Field::Gradual, "Add Gradual Tempo Change Here…"),
                (Field::Meter, "Add Time Signature Change Here…"),
            ] {
                if ui.button(label).clicked() {
                    let typing = Typing::open(self.map, at, field);
                    ui.data_mut(|d| d.insert_temp(typing_key, typing));
                    ui.close();
                }
            }
            ui.separator();
            out.extend(gradual(ui, self.map, at));
            ui.separator();
            if crate::offer::row(ui, "Hide the Tempo Lane", "view.toggle-tempo") {
                out.push(Intent::act("view.toggle-tempo"));
            }
        });

        let segments = self.map.segments();
        for (s, next) in segments.iter().zip(&segments[1..]) {
            if s.ramp {
                self.slope(&p, rect, s, next);
            }
        }
        let mut last_right = f32::NEG_INFINITY;
        for (i, s) in segments.iter().enumerate() {
            let start = MusicalTime::from_beats(s.start_beat);
            let x = x_of(start);
            if x > rect.max.x {
                break;
            }
            if x < rect.min.x {
                continue;
            }
            p.line_segment(
                [pos2(x, rect.min.y), pos2(x, rect.max.y)],
                Stroke::new(1.0, theme::tempo()),
            );

            // A chip that would overprint its neighbour keeps a sliver, which
            // can still be grabbed and right-clicked.
            let held = tempo_drag::held(ui, chip_id(ui, start));
            let shown = TempoSegment {
                bpm: held.unwrap_or(s.bpm),
                ..*s
            };
            let text = reads(before(segments, i), &shown);
            let g = p.layout_no_wrap(text, FontId::proportional(10.0), theme::void());
            let top = pos2(x + 1.0, rect.min.y + 2.0);
            let h = rect.height() - 4.0;
            let full = Rect::from_min_size(top, vec2(g.size().x + 6.0, h));
            let squeezed = segments
                .get(i + 1)
                .is_some_and(|n| x_of(MusicalTime::from_beats(n.start_beat)) < full.max.x + 2.0);
            let chip = match squeezed || top.x < last_right {
                true => Rect::from_min_size(top, vec2(SQUEEZED_W, h)),
                false => full,
            };
            p.rect_filled(chip, 2.0, theme::tempo());
            if chip == full {
                p.galley(
                    pos2(chip.min.x + 3.0, chip.center().y - g.size().y * 0.5),
                    g,
                    theme::void(),
                );
            }
            last_right = chip.max.x;
            out.extend(self.chip(ui, rect, chip, i, s, start));
        }

        let x = x_of(self.playhead);
        if rect.x_range().contains(x) {
            p.line_segment(
                [pos2(x, rect.min.y), pos2(x, rect.max.y)],
                Stroke::new(1.5, theme::playhead()),
            );
        }

        out.extend(self.typing(ui, rect));
        out
    }

    /// The way from `s` to `next`, where the one goes gradually to the other.
    fn slope(&self, p: &egui::Painter, rect: Rect, s: &TempoSegment, next: &TempoSegment) {
        let [from, to] = [s, next].map(|s| MusicalTime::from_beats(s.start_beat));
        let x_of = |t: MusicalTime| rect.min.x + self.view.x_of(t);
        let (left, right) = (x_of(from).max(rect.min.x), x_of(to).min(rect.max.x));
        if right <= left {
            return;
        }
        let low = s.bpm.min(next.bpm);
        let high = s.bpm.max(next.bpm);
        let y = |x: f32| {
            let bpm = self.map.bpm_at_tick(self.view.tick_at(x - rect.min.x));
            let part = match high > low {
                true => ((bpm - low) / (high - low)).clamp(0.0, 1.0),
                false => 0.5,
            };
            egui::lerp(rect.max.y - 2.5..=rect.min.y + 2.5, part as f32)
        };
        // One line where the timeline is even in beats, as the ramp is.
        let pieces = match self.view.is_even(from, to) {
            true => 1,
            false => ((right - left) / 6.0).ceil() as usize,
        };
        let xs = (0..=pieces).map(|k| egui::lerp(left..=right, k as f32 / pieces as f32));
        let line = xs.map(|x| pos2(x, y(x))).collect();
        p.add(egui::Shape::line(line, Stroke::new(1.5, theme::tempo())));
    }

    /// One segment's chip: click to go there, double-click to retype its
    /// tempo, drag to move it, right-click for the rest.
    fn chip(
        &self,
        ui: &Ui,
        rect: Rect,
        chip: Rect,
        i: usize,
        s: &TempoSegment,
        start: MusicalTime,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let anchor = i == 0;
        let typing_key = ui.id().with("tempo-typing");
        let bar = self.map.bar_beat_at(start).bar;
        let next = self.map.segments().get(i + 1).filter(|_| s.ramp);
        let to = next.map_or(String::new(), |n| {
            format!(", gradually to {} bpm", tidy(n.bpm))
        });
        let says = label(self.map.segments(), i);
        let resp = ui
            .interact(chip, chip_id(ui, start), Sense::click_and_drag())
            .on_hover_text(match self.recording {
                true => format!("{says} from bar {bar}{to}"),
                false => format!("{says} from bar {bar}{to}\nDrag up or down for the tempo"),
            });
        crate::a11y::button(&resp, format!("Tempo {says}{to}"));
        let resp = resp.on_hover_cursor(match anchor {
            true => CursorIcon::ResizeVertical,
            false => CursorIcon::Grab,
        });

        if resp.twice() {
            let typing = Typing::open(self.map, start, Field::Tempo);
            ui.data_mut(|d| d.insert_temp(typing_key, typing));
        } else if resp.clicked() {
            out.push(Intent::Live(TransientCommand::Locate { at: start }));
        }

        let way = self.way(ui, &resp, i);
        if way == Way::Up && !self.recording {
            let up = -resp.drag_delta().y;
            let (_, moved) = tempo_drag::drag(ui, &resp, start, s.bpm, up);
            out.extend(moved);
        }

        // Moving previews and commits once, like a marker: anchored on the
        // tick the press started at, so a chip grabbed by its far end does not
        // jump.
        if !anchor && way == Way::Along {
            let key = ui.id().with(("tempo-from", start.0));
            let tick = |x: f32| self.snap.nearest(self.view.tick_at(x - rect.min.x));
            if resp.drag_started() {
                if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                    let from = self.view.tick_at(origin.x - rect.min.x);
                    ui.data_mut(|d| d.insert_temp(key, from.0));
                }
            }
            let from: Option<i64> = ui.data(|d| d.get_temp(key));
            if let (Some(pos), Some(from)) = (resp.interact_pointer_pos(), from) {
                let from = self.snap.nearest(MusicalTime(from));
                let to = (start + tick(pos.x) - from).max(MusicalTime::ZERO);
                if resp.dragged() {
                    crate::hold::say(ui, rect, &[crate::hold::FREE]);
                    let x = rect.min.x + self.view.x_of(to);
                    ui.painter_at(rect).line_segment(
                        [pos2(x, rect.min.y), pos2(x, rect.max.y)],
                        Stroke::new(1.5, theme::selected()),
                    );
                }
                if resp.drag_stopped() {
                    ui.data_mut(|d| d.remove_temp::<i64>(key));
                    let kept = !crate::keys::abandoned(ui.ctx());
                    if let Some(cmds) = moved(self.map, s, start, to).filter(|_| kept) {
                        out.push(Intent::Command(cmds.into_iter().map(Into::into).collect()));
                    }
                }
            }
        }

        resp.context_menu(|ui| {
            for (field, label) in [
                (Field::Tempo, "Change Tempo…"),
                (Field::Meter, "Change Time Signature…"),
            ] {
                if ui.button(label).clicked() {
                    let typing = Typing::open(self.map, start, field);
                    ui.data_mut(|d| d.insert_temp(typing_key, typing));
                    ui.close();
                }
            }
            out.extend(gradual(ui, self.map, start));
            ui.separator();
            let remove = ui
                .add_enabled(!anchor, egui::Button::new("Remove"))
                .on_disabled_hover_text("The tempo at the start is the one the rest change from");
            if remove.clicked() {
                out.push(Intent::Command(vec![TempoCommand::RemoveSegment {
                    at: start,
                }
                .into()]));
                ui.close();
            }
        });
        out
    }

    /// Which way the chip of segment `i` is being dragged. The one at the start
    /// of the song goes nowhere but up and down, and one that reads a meter and
    /// no tempo nowhere but along.
    fn way(&self, ui: &Ui, resp: &egui::Response, i: usize) -> Way {
        let segments = self.map.segments();
        let Some(prev) = before(segments, i) else {
            return Way::Up;
        };
        let key = resp.id.with("way");
        if resp.drag_started() {
            let went = ui.input(|i| {
                let (from, to) = (i.pointer.press_origin(), i.pointer.latest_pos());
                to.zip(from)
                    .map_or(egui::Vec2::ZERO, |(to, from)| to - from)
            });
            let tempo = changes(prev, &segments[i]) != (false, true);
            let way = match tempo && went.y.abs() > went.x.abs() {
                true => Way::Up,
                false => Way::Along,
            };
            ui.data_mut(|d| d.insert_temp(key, way));
        }
        ui.data(|d| d.get_temp(key)).unwrap_or(Way::Along)
    }

    /// The field a value is being typed into, if one is open: Enter commits,
    /// Escape or a click elsewhere puts it away, and a refused value stays to
    /// be corrected with the reason under it.
    fn typing(&self, ui: &Ui, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let key = ui.id().with("tempo-typing");
        let Some(mut typing) = ui.data(|d| d.get_temp::<Typing>(key)) else {
            return out;
        };
        let x = (rect.min.x + self.view.x_of(typing.at)).clamp(rect.min.x, rect.max.x);
        let mut open = true;
        egui::Area::new(key.with("area"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(x, rect.max.y + 2.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(match typing.field {
                            Field::Tempo => "Tempo (bpm)",
                            Field::Meter => "Time signature",
                            Field::Gradual => "From, to, and over how long",
                        });
                        let place = crate::punch::place(self.map, typing.at);
                        ui.label(egui::RichText::new(place).color(theme::text_dim()));
                        let wide = match typing.field {
                            Field::Gradual => 156.0,
                            _ => 56.0,
                        };
                        let field = egui::TextEdit::singleline(&mut typing.text)
                            .desired_width(wide)
                            .show(ui);
                        let resp = field.response;
                        if !typing.focused {
                            typing.focused = true;
                            resp.request_focus();
                            let all = egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(typing.text.chars().count()),
                            );
                            let mut state = field.state;
                            state.cursor.set_char_range(Some(all));
                            state.store(ui.ctx(), resp.id);
                        }
                        if resp.lost_focus() {
                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                match typing.commands(self.map) {
                                    Ok(cmds) => {
                                        let cmds = cmds.into_iter().map(Into::into);
                                        out.push(Intent::Command(cmds.collect()));
                                        open = false;
                                    }
                                    Err(why) => {
                                        typing.refused = Some(why);
                                        typing.focused = false;
                                    }
                                }
                            } else {
                                open = false;
                            }
                        }
                    });
                    if let Some(why) = &typing.refused {
                        ui.label(egui::RichText::new(why).small().color(theme::playhead()));
                    }
                });
            });
        ui.data_mut(|d| match open {
            true => {
                d.insert_temp(key, typing);
            }
            false => d.remove::<Typing>(key),
        });
        out
    }
}

/// The switch, on a menu, for whether the change in force at `at` goes gradually
/// to the next.
fn gradual(ui: &mut Ui, map: &TempoMap, at: MusicalTime) -> Option<Intent> {
    let (s, next) = tempo::segment(map, at);
    let row = egui::Button::selectable(s.ramp, GRADUAL);
    let resp = ui
        .add_enabled(next.is_some(), row)
        .on_disabled_hover_text("There is no tempo after this one to go to");
    if !resp.clicked() {
        return None;
    }
    ui.close();
    let at = MusicalTime::from_beats(s.start_beat);
    let cmd = TempoCommand::SetRamp { at, on: !s.ramp };
    Some(Intent::Command(vec![cmd.into()]))
}

/// A chip's widget id, by where its segment starts — stable for as long as
/// the segment stays put, which is the life of any gesture on it.
pub fn chip_id(ui: &Ui, start: MusicalTime) -> egui::Id {
    ui.id().with(("tempo-chip", start.0))
}

/// What a chip reads: the tempo, and the meter where it changes. The first
/// segment always reads both, being what every later one changes from.
pub fn label(segments: &[TempoSegment], i: usize) -> String {
    reads(before(segments, i), &segments[i])
}

/// The segment before segment `i`.
fn before(segments: &[TempoSegment], i: usize) -> Option<&TempoSegment> {
    segments.get(i.checked_sub(1)?)
}

/// Whether `s` changes the tempo of `prev`, and whether its meter.
fn changes(prev: &TempoSegment, s: &TempoSegment) -> (bool, bool) {
    let meter = |s: &TempoSegment| (s.numer, s.denom);
    (prev.bpm != s.bpm, meter(prev) != meter(s))
}

/// What the chip of `s` reads, after `prev`.
fn reads(prev: Option<&TempoSegment>, s: &TempoSegment) -> String {
    let bpm = format!("{} bpm", tidy(s.bpm));
    let meter = format!("{}/{}", s.numer, s.denom);
    let Some(prev) = prev else {
        return format!("{bpm} · {meter}");
    };
    match changes(prev, s) {
        (true, true) => format!("{bpm} · {meter}"),
        (false, true) => meter,
        // Changing nothing is still a segment, and still shows what it is.
        (_, false) => bpm,
    }
}

/// The commands that move segment `s` from `from` to `to`, or `None` if it
/// would not move. It is taken out and put back with all it says, so a segment
/// dropped onto another replaces it. Never onto the start, which is the
/// anchor's.
fn moved(
    map: &TempoMap,
    s: &TempoSegment,
    from: MusicalTime,
    to: MusicalTime,
) -> Option<Vec<TempoCommand>> {
    if to == from || to <= MusicalTime::ZERO {
        return None;
    }
    let mut out = vec![TempoCommand::RemoveSegment { at: from }];
    out.extend(applause_edit::ops::tempo::put(map, s, to));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(beat: f64, bpm: f64, numer: u8, denom: u8) -> TempoSegment {
        TempoSegment {
            start_beat: beat,
            bpm,
            numer,
            denom,
            ramp: false,
        }
    }

    #[test]
    fn a_chip_reads_what_its_segment_changes() {
        let map = [
            seg(0.0, 120.0, 4, 4),
            seg(16.0, 96.5, 4, 4),
            seg(32.0, 96.5, 6, 8),
            seg(48.0, 140.0, 3, 4),
            seg(64.0, 140.0, 3, 4),
        ];
        let read: Vec<String> = (0..map.len()).map(|i| label(&map, i)).collect();
        assert_eq!(
            read,
            [
                "120 bpm · 4/4",
                "96.5 bpm",
                "6/8",
                "140 bpm · 3/4",
                "140 bpm"
            ]
        );
    }

    #[test]
    fn a_move_keeps_both_values_and_never_lands_on_the_anchor() {
        let s = seg(16.0, 90.0, 7, 8);
        let (from, to) = (MusicalTime::from_beats(16.0), MusicalTime::from_beats(8.0));
        let mut map = TempoMap::new(vec![seg(0.0, 120.0, 4, 4), s]);
        for cmd in moved(&map.clone(), &s, from, to).unwrap() {
            match cmd {
                TempoCommand::RemoveSegment { at } => assert!(map.remove_segment_at(at)),
                TempoCommand::SetSegment { at, bpm } => map.set_tempo_at(at, bpm),
                TempoCommand::SetTimeSignature { at, numer, denom } => {
                    map.set_meter_at(at, numer, denom)
                }
                TempoCommand::Set { .. } | TempoCommand::SetRamp { .. } => unreachable!(),
            }
        }
        assert_eq!(
            map.segments(),
            [seg(0.0, 120.0, 4, 4), seg(8.0, 90.0, 7, 8)]
        );

        assert!(moved(&map, &s, from, from).is_none(), "not moved");
        let start = MusicalTime::ZERO;
        assert!(moved(&map, &s, from, start).is_none(), "the anchor's");
    }

    #[test]
    fn a_typed_value_is_held_to_the_palettes_rules() {
        let map = TempoMap::constant(120.0);
        let at = MusicalTime::from_beats(8.0);
        let mut t = Typing::open(&map, at, Field::Tempo);
        assert_eq!(t.text, "120", "suggests what is in force");
        t.text = " 90 ".into();
        let set = TempoCommand::SetSegment { at, bpm: 90.0 };
        assert_eq!(t.commands(&map), Ok(vec![set]));
        t.text = "fast".into();
        assert!(t.commands(&map).is_err());
        t.text = "0".into();
        assert!(t.commands(&map).is_err(), "outside 1–999");

        let mut t = Typing::open(&map, at, Field::Meter);
        assert_eq!(t.text, "4/4");
        t.text = "6/8".into();
        assert_eq!(
            t.commands(&map),
            Ok(vec![TempoCommand::SetTimeSignature {
                at,
                numer: 6,
                denom: 8
            }])
        );

        let mut t = Typing::open(&map, at, Field::Gradual);
        assert_eq!(t.text, "120 -> 120 over 4 bars");
        assert!(t.commands(&map).is_ok());
        t.text = "120 -> 140".into();
        assert!(t.commands(&map).is_err(), "over how long?");
    }
}
