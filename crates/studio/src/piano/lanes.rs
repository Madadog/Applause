//! **Several lanes under the notes at once**: velocity over the pedal over the
//! bend, each with its own menu and its own height.
//!
//! The first is [`LaneView`]'s own and is always there. A **+** beside a lane's
//! menu puts another under it, and its menu takes it away again. What a lane is
//! showing no other shows as well: picking it there has the two change places.

use egui::{pos2, vec2, Rect, Ui};

use applause_edit::drums::Kit;
use applause_model::automation::{AutomationCommand, AutomationTarget, Message};
use applause_model::note::CHANNELS;

use super::{LaneShows, LaneView, Part, Roll, KEYS_W, MAX_LANE_SHARE, MIN_LANE_H, MIN_LANE_ROLL_H};
use crate::auto::messages::{CONTROLLERS, LAST_CONTROLLER};
use crate::intent::Intent;
use crate::theme;

/// The most lanes there are at once.
pub const MOST: usize = 6;
/// The most of a roll several lanes may take together.
const SHARE: f32 = 0.7;
/// How wide the + is.
const PLUS_W: f32 = 16.0;

/// Another lane: how tall, and what it shows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Another {
    pub h: f32,
    pub shows: LaneShows,
}

/// What a lane's menu asked for of all of them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Ask {
    /// Another under this one.
    Add(LaneShows),
    /// This one gone.
    Remove,
    /// This one to show that, and whichever showed it what this one did.
    Show(LaneShows),
}

impl LaneView {
    /// What each of them shows, from the top.
    pub fn all(&self) -> impl Iterator<Item = LaneShows> + '_ {
        std::iter::once(self.shows).chain(self.more.iter().map(|l| l.shows))
    }

    fn swap(&mut self, nth: usize) {
        if let Some(l) = nth.checked_sub(1).and_then(|i| self.more.get_mut(i)) {
            std::mem::swap(&mut self.h, &mut l.h);
            std::mem::swap(&mut self.shows, &mut l.shows);
        }
    }

    pub(super) fn ask(&mut self, nth: usize, ask: Ask) {
        match ask {
            Ask::Add(shows) if self.more.len() + 1 < MOST => {
                let h = super::VEL_H;
                self.more.insert(nth.min(self.more.len()), Another { h, shows });
            }
            Ask::Add(_) => {}
            Ask::Remove if self.more.is_empty() => {}
            Ask::Remove => match nth {
                0 => {
                    let l = self.more.remove(0);
                    (self.h, self.shows) = (l.h, l.shows);
                }
                n => drop(self.more.remove(n - 1)),
            },
            Ask::Show(shows) => {
                let was = self.all().nth(nth).unwrap_or_default();
                let other = self.all().position(|s| s == shows);
                if let Some(other) = other {
                    *self.shown(other) = was;
                }
                *self.shown(nth) = shows;
            }
        }
    }

    fn shown(&mut self, nth: usize) -> &mut LaneShows {
        match nth {
            0 => &mut self.shows,
            n => &mut self.more[n - 1].shows,
        }
    }
}

impl Roll<'_> {
    /// How tall each lane is in a roll `h` tall, from the top. Those there is no
    /// room for are left out, from the last.
    pub(super) fn lane_heights(&self, h: f32) -> Vec<f32> {
        if !self.velocity || h < MIN_LANE_ROLL_H {
            return Vec::new();
        }
        let most = (h * MAX_LANE_SHARE).max(MIN_LANE_H);
        let mut all = vec![self.lane.h.clamp(MIN_LANE_H, most)];
        all.extend(self.lane.more.iter().map(|l| l.h.clamp(MIN_LANE_H, most)));
        let room = if all.len() > 1 { h * SHARE } else { most };
        all.truncate(((room / MIN_LANE_H) as usize).max(1));
        // Too tall together, they give way alike, over the least each has.
        let least = MIN_LANE_H * all.len() as f32;
        let over = all.iter().sum::<f32>() - least;
        if over > 0.0 && over > room - least {
            let keep = ((room - least) / over).max(0.0);
            all.iter_mut().for_each(|h| *h = MIN_LANE_H + (*h - MIN_LANE_H) * keep);
        }
        all
    }

    /// All of them, down from the top of `area`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn lanes_under(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        heights: &[f32],
        gutter_w: f32,
        canvas: Rect,
        parts: &[Part],
        (roll, kit): (Rect, Option<&Kit>),
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let mut y = area.min.y;
        let mut asked = None;
        self.more.several = !self.lane.more.is_empty();
        self.more.lanes_shown = self.lane.all().collect();
        for (nth, h) in heights.iter().enumerate() {
            let lane = Rect::from_min_size(pos2(area.min.x, y), vec2(area.width(), *h));
            y += h;
            // Each is drawn as the first is, with its own height and contents.
            self.lane.swap(nth);
            self.more.nth_lane = nth;
            out.extend(match kit {
                Some(kit) => self.under_drums(ui, lane, gutter_w, canvas, parts, kit),
                None => self.under(ui, lane, gutter_w, canvas, parts),
            });
            self.lane_grip(ui, lane, roll);
            self.lane.swap(nth);
            asked = asked.or(self.more.ask_lanes.take().map(|a| (nth, a)));
        }
        if let Some((nth, ask)) = asked {
            self.lane.ask(nth, ask);
            ui.ctx().request_repaint();
        }
        out
    }

    /// The menu that chooses what the lane shows: velocity, any lane the track
    /// has, or a new lane for a controller. And the + that puts another under it.
    pub(super) fn lane_menu(&mut self, ui: &mut Ui, full: Rect, gutter_w: f32) -> Vec<Intent> {
        let mut out = Vec::new();
        let wide = (gutter_w - KEYS_W - 8.0).max(60.0);
        let rect = Rect::from_min_size(full.min + vec2(4.0, 4.0), vec2(wide, 16.0));
        let shows = self.lane.shows;
        let label = match shows {
            LaneShows::Velocity => "Velocity".to_string(),
            LaneShows::Release => "Release velocity".to_string(),
            LaneShows::Automation(t) => {
                let id = applause_edit::ops::lanes::on(self.doc, self.target.track, t);
                self.lane_name(t, id)
            }
        };
        let (key, nth, several) = (self.key(), self.more.nth_lane, self.more.several);
        let mut ask = None;
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        row.style_mut().override_text_style = Some(egui::TextStyle::Small);
        row.push_id(("roll-lane-menu", key, nth), |ui| {
            let button = |ui: &mut Ui| {
                ui.menu_button(label, |ui| {
                    ask = self.choices(ui, Some(shows), &mut out).map(Ask::Show);
                    if several {
                        ui.separator();
                        if ui.button("Take This Lane Away").clicked() {
                            ask = Some(Ask::Remove);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("What the lane under the notes shows");
            };
            // A long name is cut short, so that the + is always there.
            let names = Rect::from_min_size(rect.min, vec2(wide - PLUS_W - 4.0, rect.height()));
            let mut left = ui.new_child(egui::UiBuilder::new().max_rect(names).id_salt("name"));
            left.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            button(&mut left);
        });
        if self.lane.more.len() + 1 < MOST {
            let at = Rect::from_min_size(
                pos2(rect.max.x - PLUS_W, rect.min.y),
                vec2(PLUS_W, rect.height()),
            );
            let mut right = ui.new_child(egui::UiBuilder::new().max_rect(at));
            right.style_mut().override_text_style = Some(egui::TextStyle::Small);
            right.style_mut().spacing.button_padding.x = 4.0;
            right.push_id(("roll-lane-plus", key, nth), |ui| {
                let plus = egui::RichText::new("+").color(theme::text_dim());
                let r = ui.menu_button(plus, |ui| {
                    ask = self.choices(ui, None, &mut out).map(Ask::Add);
                });
                crate::a11y::button(&r.response, "Another Lane");
                r.response.on_hover_text("Another lane under this one");
            });
        }
        if ask.is_some() {
            self.more.ask_lanes = ask;
        }
        // The lane tools, under the menu, while the lane is a curve to use
        // them on: the number keys are the note tools' while the roll has
        // the keyboard.
        if matches!(shows, LaneShows::Automation(_)) && full.height() >= 44.0 {
            let strip = Rect::from_min_size(
                pos2(rect.min.x, rect.max.y + 5.0),
                vec2(rect.width().min(116.0), 18.0),
            );
            crate::auto::tools(ui, strip, self.lanes, ("roll", nth));
        }
        out
    }

    /// The rows of either menu. With nothing shown (`now`), only what no lane
    /// shows yet.
    pub(super) fn choices(
        &mut self,
        ui: &mut Ui,
        now: Option<LaneShows>,
        out: &mut Vec<Intent>,
    ) -> Option<LaneShows> {
        let mut picked = None;
        let taken = |s: LaneShows| now.is_none() && self.more.lanes_shown.contains(&s);
        let on = self.doc.track(self.target.track);
        let lanes: Vec<(AutomationTarget, String)> = on
            .into_iter()
            .flat_map(|t| &t.lanes)
            .map(|l| (l.target, self.lane_name(l.target, Some(l.id))))
            .collect();
        let velocity = [(LaneShows::Velocity, "Velocity"), (LaneShows::Release, "Release velocity")];
        let of_track = lanes.iter().map(|(t, name)| (LaneShows::Automation(*t), name.as_str()));
        for rows in [Vec::from(velocity), of_track.collect()] {
            let rows: Vec<_> = rows.into_iter().filter(|(s, _)| !taken(*s)).collect();
            for (shows, name) in &rows {
                if ui.selectable_label(now == Some(*shows), *name).clicked() {
                    picked = Some(*shows);
                }
            }
            if !rows.is_empty() {
                ui.separator();
            }
        }
        // Which channel a new lane is for: every one the notes are on, until
        // somebody says one.
        let asked = crate::pane::id(("roll-lane-channel", self.key()));
        let mut channel: Option<u8> = ui.data(|d| d.get_temp(asked)).flatten();
        let mut controllers = |ui: &mut Ui| {
            let said = match channel {
                None => "On every channel".to_string(),
                Some(c) => format!("On channel {}", c + 1),
            };
            let (menu, _) = crate::transport::staying_under(said).ui(ui, |ui| {
                let every = [(None, "Every channel".to_string())];
                let one = (0..CHANNELS).map(|c| (Some(c), format!("Channel {}", c + 1)));
                for (c, name) in every.into_iter().chain(one) {
                    if ui.radio(channel == c, name).clicked() {
                        channel = c;
                        ui.data_mut(|d| d.insert_temp(asked, c));
                    }
                }
            });
            menu.on_hover_text("Which MIDI channel the new lane is for");
            ui.separator();
            let mut row = |ui: &mut Ui, of: Message| {
                // A program is for one channel: the one that is written on.
                let writes = Some(self.tools.channel).filter(|_| of == Message::Program);
                let target = of.on(channel.or(writes));
                let has = lanes.iter().any(|(l, _)| *l == target);
                let name = self.lane_name(target, None);
                if ui.add_enabled(!has, egui::Button::new(name)).clicked() {
                    // A controller rests where it rests: centre for the wheel,
                    // nothing sent for the rest.
                    let add = AutomationCommand::AddLane {
                        track: self.target.track,
                        lane: self.ids.lane(),
                        target,
                        default: 0.0,
                        scale: None,
                    };
                    out.push(Intent::Command(vec![add.into()]));
                    picked = Some(LaneShows::Automation(target));
                }
            };
            let first = CONTROLLERS.map(|(controller, _)| Message::Cc { controller });
            let known = [Message::PitchBend, Message::Aftertouch, Message::Program];
            for of in first.into_iter().chain(known) {
                row(ui, of);
            }
            ui.menu_button("Every controller", |ui| {
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    ui.set_min_width(180.0);
                    for controller in 0..=LAST_CONTROLLER {
                        row(ui, Message::Cc { controller });
                    }
                });
            });
        };
        match now {
            Some(_) => drop(ui.menu_button("Add a lane", controllers)),
            // A + is for one that is not there yet, mostly.
            None => controllers(ui),
        }
        if picked.is_some() {
            ui.close();
        }
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEND: LaneShows = LaneShows::Automation(AutomationTarget::PitchBend);
    const TOUCH: LaneShows = LaneShows::Automation(AutomationTarget::Aftertouch);

    fn shown(v: &LaneView) -> Vec<LaneShows> {
        v.all().collect()
    }

    #[test]
    fn a_lane_goes_under_the_one_asked_and_any_can_be_taken_away_but_the_last() {
        let mut v = LaneView::default();
        v.ask(0, Ask::Remove);
        assert_eq!(shown(&v), [LaneShows::Velocity]);
        v.ask(0, Ask::Add(BEND));
        v.ask(0, Ask::Add(TOUCH));
        assert_eq!(shown(&v), [LaneShows::Velocity, TOUCH, BEND]);
        v.ask(0, Ask::Remove);
        assert_eq!(shown(&v), [TOUCH, BEND]);
        v.ask(1, Ask::Remove);
        assert_eq!(shown(&v), [TOUCH]);
    }

    #[test]
    fn what_another_shows_already_changes_places_with_it() {
        let mut v = LaneView::default();
        v.ask(0, Ask::Add(BEND));
        v.ask(0, Ask::Show(BEND));
        assert_eq!(shown(&v), [BEND, LaneShows::Velocity]);
        v.ask(1, Ask::Show(TOUCH));
        assert_eq!(shown(&v), [BEND, TOUCH]);
    }
}
