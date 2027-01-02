//! **The chord lane** — the chords and the key of the song, under the ruler.
//!
//! The upper strip is the key: a band for each stretch in one key, with its
//! name. The lower is the chords, a block each. Both are what the notes were
//! heard to say ([`applause_edit::harmony`]), and both can be corrected:
//! double-click a chord or a key to type another, or right-click for which
//! bars that means. What is set by hand has an outline, and stays set while
//! the notes under it change; "Back to Automatic" takes it out again.
//!
//! A piano roll has the same lane under its own ruler, with the chords alone:
//! its rows already show the key, and its gutter names it.
//!
//! # Where a correction lands
//!
//! On the block it was made on, or the loop, when the click was inside one:
//! that is how a person says "these bars". The stretch is fixed when the field
//! opens, as the tempo lane's is, so neither the transport nor a new reading
//! moves it while a name is being typed.
//!
//! The lane is one widget, not one per chord: a chord can be a few points wide
//! and there may be hundreds, so it finds what is under the pointer itself.

use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Rect, Sense, Stroke, Ui};

use applause_edit::actions::harmony::{chord_name, chords, key};
use applause_edit::harmony::{Analysis, ChordSpan, KeySpan};
use applause_model::document::Document;
use applause_model::harmony::HarmonyCommand;
use applause_model::transport::TransientCommand;
use applause_time::MusicalTime;

use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::theme;
use crate::view::View;

/// How tall the strip of keys is.
pub const KEYS_H: f32 = 13.0;
/// How tall the strip of chords is: the whole lane, in a piano roll.
pub const CHORDS_H: f32 = 17.0;
/// How tall the lane is in the arrangement.
pub const LANE_H: f32 = KEYS_H + CHORDS_H;

/// The narrowest a chord is worth drawing on its own, on average: closer than
/// this and the strip says only where there are chords.
const MIN_BLOCK_W: f32 = 4.0;

/// Everything the lane reads.
pub struct ChordLane<'a> {
    pub doc: &'a Document,
    pub heard: &'a Analysis,
    pub view: &'a View,
    pub playhead: MusicalTime,
    /// What tells this lane from another drawn by the same parent.
    pub id: egui::Id,
}

/// A stretch of the song.
type Stretch = (MusicalTime, MusicalTime);

/// What is being typed.
#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Chord,
    Key,
}

/// A name being typed, held in egui's temp store while its field is open.
#[derive(Clone, Debug)]
struct Typing {
    what: What,
    at: MusicalTime,
    len: MusicalTime,
    text: String,
    refused: Option<String>,
    /// Whether the field has taken the keyboard yet: asked for once, or a
    /// click elsewhere could never put it away.
    focused: bool,
}

impl Typing {
    fn commands(&self, doc: &Document) -> Result<Vec<HarmonyCommand>, String> {
        let (at, len) = (self.at, self.len);
        match self.what {
            What::Chord => chords(&self.text, doc, (at, len), doc.loop_region == Some((at, at + len))),
            What::Key => Ok(vec![HarmonyCommand::PinKey { at, len, key: key(&self.text)? }]),
        }
    }
}

impl ChordLane<'_> {
    pub fn show(&self, ui: &Ui, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        // The keys have the upper strip where there is room for two.
        let split = match rect.height() > CHORDS_H {
            true => rect.max.y - CHORDS_H,
            false => rect.min.y,
        };
        let keys = Rect::from_min_max(rect.min, pos2(rect.max.x, split));
        let chords = Rect::from_min_max(pos2(rect.min.x, split), rect.max);

        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::lane());
        if keys.height() > 0.0 {
            self.paint_keys(&p, keys);
        }
        self.paint_chords(&p, chords);
        p.line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0, theme::grid()),
        );
        let x = rect.min.x + self.view.x_of(self.playhead);
        if rect.x_range().contains(x) {
            p.line_segment(
                [pos2(x, rect.min.y), pos2(x, rect.max.y)],
                Stroke::new(1.5, theme::playhead()),
            );
        }

        let resp = ui.interact(rect, self.id, Sense::click());
        crate::a11y::button(&resp, format!("Chords: {}", self.describe(self.playhead)));
        let tick = |x: f32| self.view.tick_at(x - rect.min.x);
        let menu = self.id.with("menu-at");
        if let Some(pos) = resp.interact_pointer_pos() {
            let at = tick(pos.x);
            if resp.twice() {
                let what = match keys.contains(pos) {
                    true => What::Key,
                    false => What::Chord,
                };
                self.open(ui, what, self.aimed(what, at));
            } else if resp.clicked() {
                // A chord clicked is a chord to hear, from where it starts.
                let start = self.heard.chord_at(at).map(|c| c.at);
                let at = start.filter(|_| chords.contains(pos)).unwrap_or(at);
                out.push(Intent::Live(TransientCommand::Locate { at }));
            }
            if resp.secondary_clicked() {
                ui.data_mut(|d| d.insert_temp(menu, at.0));
            }
        }
        let resp = match resp.hover_pos() {
            Some(pos) => {
                let at = tick(pos.x);
                resp.on_hover_ui_at_pointer(|ui| {
                    ui.label(self.describe(at));
                    if self.pinned(at) != (None, None) {
                        ui.label(egui::RichText::new("set by hand").weak());
                    }
                })
            }
            None => resp,
        };
        resp.context_menu(|ui| {
            let at = MusicalTime(ui.data(|d| d.get_temp(menu)).unwrap_or_default());
            out.extend(self.menu(ui, at));
            ui.separator();
            let verb = "view.toggle-harmony";
            if crate::offer::row(ui, "Hide the Chords and Key", verb) {
                out.push(Intent::act(verb));
            }
        });
        out.extend(self.typing(ui, rect));
        out
    }

    /// "Am7 in C major", "C major", "no chord".
    fn describe(&self, at: MusicalTime) -> String {
        let here = self.heard.at(at);
        match (here.chord, here.key) {
            (Some(c), Some(k)) => format!("{} in {}", c.name(Some(k)), k.name()),
            (Some(c), None) => c.name(None),
            (None, Some(k)) => k.name(),
            (None, None) => "no chord".into(),
        }
    }

    /// The chord and the key set by hand at `at`, as the stretches they cover.
    fn pinned(&self, at: MusicalTime) -> (Option<Stretch>, Option<Stretch>) {
        let pins = &self.doc.harmony;
        (
            pins.chord_at(at).map(|p| (p.at, p.len)),
            pins.key_at(at).map(|p| (p.at, p.len)),
        )
    }

    // -- which bars --------------------------------------------------------

    /// The bar `at` is in.
    fn bar(&self, at: MusicalTime) -> Stretch {
        let tempo = &self.doc.tempo;
        let start = tempo.start_of_bar(tempo.bar_beat_at(at).bar);
        (start, tempo.next_bar(start) - start)
    }

    /// The loop, if `at` is in it.
    fn looped(&self, at: MusicalTime) -> Option<Stretch> {
        (self.doc.loop_region)
            .filter(|(s, e)| (*s..*e).contains(&at))
            .map(|(s, e)| (s, e - s))
    }

    /// The whole of what is drawn at `at`: one set by hand, one heard, or where
    /// there is neither, the bar.
    fn block(&self, what: What, at: MusicalTime) -> Stretch {
        let (chord, key) = self.pinned(at);
        match what {
            What::Chord => chord.or_else(|| self.heard.chord_at(at).map(|c| (c.at, c.len))),
            What::Key => key.or_else(|| self.heard.key_at(at).map(|k| (k.at, k.len))),
        }
        .unwrap_or_else(|| self.bar(at))
    }

    /// What a correction made at `at` covers.
    fn aimed(&self, what: What, at: MusicalTime) -> Stretch {
        self.looped(at).unwrap_or_else(|| self.block(what, at))
    }

    /// The menu, for a right-click at `at`.
    fn menu(&self, ui: &mut Ui, at: MusicalTime) -> Vec<Intent> {
        let mut out = Vec::new();
        let bar = self.bar(at);
        let looped = self.looped(at).is_some();
        ui.label(egui::RichText::new(self.describe(at)).weak());
        ui.separator();
        let mut rows: Vec<(&str, What, Stretch)> = Vec::new();
        let chord = self.aimed(What::Chord, at);
        let key = self.aimed(What::Key, at);
        match looped {
            true => {
                rows.push(("Set Chord in the Loop…", What::Chord, chord));
                rows.push(("Set Key in the Loop…", What::Key, key));
            }
            false => {
                rows.push(("Set Chord…", What::Chord, chord));
                if chord.1 > bar.1 {
                    rows.push(("Set Chord in This Bar…", What::Chord, bar));
                }
                rows.push(("Set Key…", What::Key, key));
                let end = key.0 + key.1;
                if key.0 < bar.0 && bar.0 < end {
                    rows.push(("Set Key from This Bar…", What::Key, (bar.0, end - bar.0)));
                }
            }
        }
        for (label, what, stretch) in rows {
            if ui.button(label).clicked() {
                self.open(ui, what, stretch);
                ui.close();
            }
        }
        ui.separator();
        let (chord, key) = self.pinned(at);
        let back = ui
            .add_enabled(
                chord.is_some() || key.is_some(),
                egui::Button::new("Back to Automatic"),
            )
            .on_disabled_hover_text("Nothing here was set by hand");
        if back.clicked() {
            let chord = chord.map(|(at, len)| HarmonyCommand::UnpinChords { at, len });
            let key = key.map(|(at, len)| HarmonyCommand::UnpinKeys { at, len });
            out.push(Intent::Command(
                chord.into_iter().chain(key).map(Into::into).collect(),
            ));
            ui.close();
        }
        let write = ui.button("Write as Notes").on_hover_text(
            "The chords as held notes, on the selected track if it is free there or else on a new one: of the loop, if the playhead is in it, or of the whole song",
        );
        if write.clicked() {
            out.push(Intent::act("harmony.write-chords"));
            ui.close();
        }
        let other = ui.button("Put the Song in Another Key…").on_hover_text(
            "Everything with a pitch so many semitones up or down: notes, written chords, and recordings of what is not drums. Of the selected time, if some is selected, or of the whole song",
        );
        if other.clicked() {
            out.push(Intent::act("harmony.change-key"));
            ui.close();
        }
        if ui.button("Hide Chords and Key").clicked() {
            out.push(Intent::act("view.toggle-harmony"));
            ui.close();
        }
        out
    }

    // -- typing ------------------------------------------------------------

    fn open(&self, ui: &Ui, what: What, (at, len): Stretch) {
        let here = self.heard.at(at);
        let typing = Typing {
            what,
            at,
            len,
            text: match what {
                What::Chord => match here.chord {
                    Some(c) => c.name(here.key),
                    None => chord_name(None),
                },
                What::Key => here.key.map_or(String::new(), |k| k.name()),
            },
            refused: None,
            focused: false,
        };
        ui.data_mut(|d| d.insert_temp(self.id.with("typing"), typing));
    }

    /// The field a name is being typed into, if one is open: Enter commits,
    /// Escape or a click elsewhere puts it away, and a name that is refused
    /// stays to be corrected, with the reason under it.
    fn typing(&self, ui: &Ui, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let key = self.id.with("typing");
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
                        let bars = self.bars(typing.at, typing.len);
                        ui.label(match typing.what {
                            What::Chord => format!("Chord, {bars}"),
                            What::Key => format!("Key, {bars}"),
                        });
                        let field = egui::TextEdit::singleline(&mut typing.text)
                            .desired_width(if typing.what == What::Chord { 170.0 } else { 72.0 })
                            .show(ui);
                        let resp = match typing.what {
                            What::Chord => field.response.response.on_hover_text(
                                "One chord, or several, one to a bar: C Am F G. Bar lines have some share \
                                 one: C | Am F | G. Numerals do too: I vi IV V",
                            ),
                            What::Key => field.response.response,
                        };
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
                            if !ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                open = false;
                                return;
                            }
                            match typing.commands(self.doc) {
                                Ok(all) => {
                                    out.push(Intent::Command(all.into_iter().map(Into::into).collect()));
                                    open = false;
                                }
                                Err(why) => {
                                    typing.refused = Some(why);
                                    typing.focused = false;
                                }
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

    /// "bar 5", "bars 5 to 8".
    fn bars(&self, at: MusicalTime, len: MusicalTime) -> String {
        let tempo = &self.doc.tempo;
        let first = tempo.bar_beat_at(at).bar;
        let last = tempo.bar_beat_at((at + len - MusicalTime(1)).max(at)).bar;
        match first == last {
            true => format!("bar {first}"),
            false => format!("bars {first} to {last}"),
        }
    }

    // -- painting ----------------------------------------------------------

    /// Where a stretch is drawn, cut to what is on screen.
    fn span(&self, rect: Rect, at: MusicalTime, len: MusicalTime) -> Rect {
        let x = |t| (rect.min.x + self.view.x_of(t)).clamp(rect.min.x, rect.max.x);
        Rect::from_min_max(pos2(x(at), rect.min.y), pos2(x(at + len), rect.max.y))
    }

    fn paint_keys(&self, p: &Painter, rect: Rect) {
        let vis = self.view.visible(rect.width());
        for s in self.heard.keys_in(vis.start, vis.end) {
            let KeySpan { at, len, key } = *s;
            let band = self.span(rect, at, len);
            p.rect_filled(band, 0.0, theme::key_band());
            if at > vis.start {
                let x = band.min.x;
                p.line_segment(
                    [pos2(x, rect.min.y), pos2(x, rect.max.y)],
                    Stroke::new(1.0, theme::text_dim()),
                );
            }
            let letter = key.spell(key.tonic);
            let short = format!("{letter}{}", if key.mode.is_minor() { "m" } else { "" });
            let pinned = self.doc.harmony.key_at(at).is_some();
            let colour = match pinned {
                true => theme::text(),
                false => theme::text_dim(),
            };
            // Stays in sight while any of its stretch is.
            name(p, band, &[key.name(), short], colour);
        }
    }

    fn paint_chords(&self, p: &Painter, rect: Rect) {
        let vis = self.view.visible(rect.width());
        let spans = self.heard.chords_in(vis.start, vis.end);
        if spans.len() as f32 * MIN_BLOCK_W > rect.width() {
            if let (Some(a), Some(b)) = (spans.first(), spans.last()) {
                let all = self.span(rect, a.at, b.at + b.len - a.at);
                p.rect_filled(all.shrink2(vec2(0.0, 4.0)), 0.0, theme::chord_block());
            }
            return;
        }
        let pins = &self.doc.harmony;
        for s in spans {
            let ChordSpan { at, len, chord } = *s;
            let mut r = self.span(rect, at, len).shrink2(vec2(0.0, 1.5));
            // A gap between neighbours, where they can spare one.
            if r.width() > 3.0 {
                r.max.x -= 1.0;
            }
            p.rect_filled(r, 2.0, theme::chord_block());
            if pins.chord_at(at).is_some() {
                outline(p, r);
            }
            let key = self.heard.key_at(at).map(|k| k.key);
            let root = chord.root_name(key).to_string();
            name(p, r, &[chord.name(key), root], theme::text());
        }
        // "No chord here", said by hand, is nothing heard, so it would look
        // like a bar nobody had touched.
        for pin in pins.chords.iter().filter(|p| p.chord.is_none()) {
            if self.view.spans(&vis, pin.at, pin.len) {
                let r = self.span(rect, pin.at, pin.len).shrink2(vec2(0.0, 1.5));
                outline(p, r);
                name(p, r, &["none".into()], theme::text_dim());
            }
        }
    }
}

/// The edge of what was set by hand.
fn outline(p: &Painter, r: Rect) {
    p.rect_stroke(
        r,
        2.0,
        Stroke::new(1.0, theme::text_dim()),
        egui::StrokeKind::Inside,
    );
}

/// The first of `names` there is room for in `r`, or nothing: as the lane is
/// zoomed out a name goes to its root, then goes.
fn name(p: &Painter, r: Rect, names: &[String], colour: Color32) {
    for n in names {
        let g = p.layout_no_wrap(n.clone(), FontId::proportional(10.0), colour);
        if g.size().x + 6.0 <= r.width() {
            let at = pos2(r.min.x + 4.0, r.center().y);
            p.galley(Align2::LEFT_CENTER.anchor_size(at, g.size()).min, g, colour);
            return;
        }
    }
}

/// The name of the key at the left edge of a roll's lane, for the column beside
/// it: the roll's has no strip of keys to say so.
pub fn beside(p: &Painter, at: egui::Pos2, heard: &Analysis, view: &View, width: f32) {
    let vis = view.visible(width);
    let text = match heard.keys_in(vis.start, vis.end).first() {
        Some(k) => k.key.name(),
        None => "Chords".into(),
    };
    p.text(
        at,
        Align2::RIGHT_CENTER,
        text,
        FontId::proportional(10.0),
        theme::text_dim(),
    );
}
