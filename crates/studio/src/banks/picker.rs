//! **Which of a SoundFont goes into the sampler**: a window with its instruments
//! and its samples, a search over all of them, and each to be heard by a click
//! before it is taken by two.

use std::path::PathBuf;

use applause_edit::drive::Choose;
use applause_model::ids::TrackId;
use applause_session::banks;
use applause_session::library::{self, Item, Part};
use applause_session::thumbs::Thumbs;
use applause_session::{Previewing, Stage};
use egui::{vec2, Align, Id, Key, Layout, Modifiers, RichText, Ui};

use crate::gallery::{Asked, Gallery, Look, View};
use crate::intent::Intent;
use crate::shelves::{self, Remembered};
use crate::{sidebar, theme};

/// How big the window opens, and the column of what there is a choice of.
const SIZE: egui::Vec2 = vec2(520.0, 430.0);
const GROUPS: f32 = 148.0;

/// Some of what is in the bank, under a name.
struct Group {
    name: String,
    of: Vec<usize>,
}

/// The window, and what it is asking about.
pub struct Picker {
    pub asked: Choose,
    items: Vec<Item>,
    groups: Vec<Group>,
    group: usize,
    pub search: String,
    /// What is listed, and which group and search it is listed for.
    shown: Vec<usize>,
    listed: Option<(usize, String)>,
    gallery: Gallery,
    thumbs: Thumbs,
    /// Whether the search still has to be given the keyboard.
    fresh: bool,
}

/// What it is drawn against.
pub struct Live<'a> {
    pub remembered: &'a mut Remembered,
    pub now: Option<&'a Previewing>,
    /// The selected track.
    pub track: Option<TrackId>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Cancel,
    /// The path into the bank of what was chosen.
    This(PathBuf),
}

impl Picker {
    pub fn new(asked: Choose) -> Result<Self, String> {
        let items = library::of_bank(&asked.bank)?;
        let groups = groups(&asked, &items)?;
        Ok(Self {
            asked,
            items,
            groups,
            group: 0,
            search: String::new(),
            shown: Vec::new(),
            listed: None,
            gallery: Gallery::default(),
            thumbs: Thumbs::default(),
            fresh: true,
        })
    }

    /// The names being shown, in order. For a test.
    pub fn shown(&self) -> Vec<&str> {
        let names = self.shown.iter().map(|&i| self.items[i].name.as_str());
        names.collect()
    }

    pub fn show(&mut self, ui: &Ui, mut live: Live<'_>, out: &mut Vec<Intent>) -> Option<Answer> {
        self.thumbs.poll();
        let bank = self.asked.bank.file_name().unwrap_or_default();
        let title = format!("Choose from {}", bank.to_string_lossy());
        let screen = ui.ctx().content_rect();
        let size = SIZE.min(screen.size() - vec2(40.0, 80.0));
        let mut open = true;
        let mut answer = self.escape(ui, live.now, out);
        egui::Window::new(title)
            .id(Id::new("what of a SoundFont"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .min_size([360.0, 260.0])
            .default_size(size)
            .default_pos(screen.center() - size * 0.5)
            .show(ui.ctx(), |ui| {
                let said = self.inside(ui, &mut live, out);
                answer = answer.take().or(said);
            });
        if self.thumbs.is_busy() || live.now.is_some() {
            let soon = std::time::Duration::from_millis(40);
            ui.ctx().request_repaint_after(soon);
        }
        answer.or((!open).then_some(Answer::Cancel))
    }

    /// Escape stops what is playing, and then closes the window.
    fn escape(&self, ui: &Ui, now: Option<&Previewing>, out: &mut Vec<Intent>) -> Option<Answer> {
        let key = |i: &mut egui::InputState| i.consume_key(Modifiers::NONE, Key::Escape);
        if !ui.input_mut(key) {
            return None;
        }
        let playing = now.is_some_and(|n| !matches!(n.stage, Stage::Failed(_)));
        if playing {
            out.push(Intent::Preview(None));
            return None;
        }
        Some(Answer::Cancel)
    }

    fn inside(
        &mut self,
        ui: &mut Ui,
        live: &mut Live<'_>,
        out: &mut Vec<Intent>,
    ) -> Option<Answer> {
        let entered = self.searched(ui);
        ui.separator();
        self.list();
        let mut answer = None;
        egui::Panel::bottom("what of a SoundFont, foot")
            .resizable(false)
            .show(ui, |ui| {
                shelves::controls(ui, live.remembered, false, false, live.now, out);
                answer = self.buttons(ui);
            });
        egui::Panel::left("what of a SoundFont, groups")
            .resizable(false)
            .exact_size(GROUPS)
            .show(ui, |ui| self.choose_group(ui));
        let used = self.rows(ui, live, out);
        let entered = entered.then(|| self.marked()).flatten();
        answer.or(used).or(entered)
    }

    /// The search, and whether Enter was pressed in it.
    fn searched(&mut self, ui: &mut Ui) -> bool {
        let mut entered = false;
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.search)
                .hint_text("search all of them")
                .desired_width(220.0);
            let field = ui.add(field);
            if std::mem::take(&mut self.fresh) {
                field.request_focus();
            }
            entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if field.has_focus() && ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                field.surrender_focus();
                self.gallery.keys = true;
                self.gallery.at = self.gallery.at.or(Some(0));
            } else if !field.has_focus() {
                self.gallery.take_keys(ui.ctx());
            }
            if !self.search.is_empty() && ui.small_button("×").clicked() {
                self.search.clear();
            }
            if !self.search.is_empty() {
                let count = format!("{} found", self.shown.len());
                ui.label(RichText::new(count).small().color(theme::text_dim()));
            }
        });
        entered
    }

    /// Find what is to be shown, if that is not what is.
    fn list(&mut self) {
        let listed = (self.group, self.search.clone());
        if self.listed.as_ref() == Some(&listed) {
            return;
        }
        let words = sidebar::words(&self.search);
        self.shown = match words.is_empty() {
            true => self.groups[self.group].of.clone(),
            false => {
                let is = |i: &usize| {
                    let it = &self.items[*i];
                    let name = it.name.to_lowercase();
                    let has = |w: &String| name.contains(w) || super::is_said_of(it.part, w);
                    words.iter().all(has)
                };
                (0..self.items.len()).filter(is).collect()
            }
        };
        self.gallery.reset();
        // What Enter would take is seen to be marked.
        self.gallery.at = (!words.is_empty()).then_some(0);
        self.listed = Some(listed);
    }

    fn choose_group(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (i, group) in self.groups.iter().enumerate() {
                let on = i == self.group && self.search.is_empty();
                ui.horizontal(|ui| {
                    let count = RichText::new(group.of.len().to_string());
                    let count = count.small().color(theme::text_dim());
                    let name = egui::Button::selectable(on, group.name.as_str());
                    if ui.add(name).clicked() {
                        self.group = i;
                        self.search.clear();
                    }
                    ui.label(count);
                });
            }
        });
    }

    fn rows(&mut self, ui: &mut Ui, live: &mut Live<'_>, out: &mut Vec<Intent>) -> Option<Answer> {
        let (items, shown, thumbs) = (&self.items, &self.shown, &mut self.thumbs);
        let mut cell = |i: usize| {
            let it = &items[shown[i]];
            let part = it.part.unwrap_or(Part::Instrument(0));
            let id = Id::new(("of a SoundFont", &it.which.path));
            let picture = thumbs.get(&it.which);
            let cell = super::cell(id, &it.which.path, &it.name, part, picture);
            // It is taken by a click, and has nowhere to be dragged from here.
            crate::gallery::Cell { drag: None, ..cell }
        };
        let look = Look {
            view: View::Rows,
            autoplay: live.remembered.autoplay,
            steps: false,
            now: live.now,
            empty: "nothing matches",
            verbs: &|_| &[],
            open: None,
        };
        let count = shown.len();
        let asked = self.gallery.show(ui, "of a bank", look, count, &mut cell);
        let mut answer = None;
        for a in asked {
            match a {
                Asked::Use(i) => answer = self.at(i),
                Asked::Play(sound) => {
                    let preview = live.remembered.preview(sound, live.track, None);
                    out.push(Intent::Preview(Some(preview)));
                }
                Asked::Stop => out.push(Intent::Preview(None)),
                Asked::Star(_) | Asked::Verb(..) => {}
            }
        }
        answer
    }

    fn at(&self, row: usize) -> Option<Answer> {
        let it = &self.items[*self.shown.get(row)?];
        Some(Answer::This(it.which.path.clone()))
    }

    fn marked(&self) -> Option<Answer> {
        self.at(self.gallery.at?)
    }

    fn buttons(&self, ui: &mut Ui) -> Option<Answer> {
        let mut answer = None;
        // As high as a button: the panel is as high as what is in it.
        let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Cancel").clicked() {
                answer = Some(Answer::Cancel);
            }
            let marked = self.marked();
            let use_it = egui::Button::new("Put It in the Sampler");
            let use_it = ui
                .add_enabled(marked.is_some(), use_it)
                .on_disabled_hover_text("Choose one of them first");
            if use_it.clicked() {
                answer = marked;
            }
        });
        ui.add_space(2.0);
        answer
    }
}

/// The instruments and the samples: all of the first, then those of each bank of
/// numbers and the drum kits, where there are such.
fn groups(asked: &Choose, items: &[Item]) -> Result<Vec<Group>, String> {
    let font = banks::open(&asked.bank)?;
    let those = |is: &dyn Fn(Part) -> bool| -> Vec<usize> {
        let all = items.iter().enumerate();
        let of = all.filter(|(_, it)| it.part.is_some_and(is));
        of.map(|(i, _)| i).collect()
    };
    let numbered =
        |bank: u16| those(&|p| matches!(p, Part::Instrument(at) if font.presets[at].bank == bank));
    let mut numbers: Vec<u16> = font.presets.iter().map(|p| p.bank).collect();
    numbers.dedup();
    let mut groups = vec![Group {
        name: "All instruments".into(),
        of: those(&|p| matches!(p, Part::Instrument(_))),
    }];
    if numbers.len() > 1 {
        groups.extend(numbers.into_iter().map(|bank| Group {
            name: match bank {
                128 => "Drum kits".into(),
                n => format!("Bank {n}"),
            },
            of: numbered(bank),
        }));
    }
    groups.push(Group {
        name: "Single samples".into(),
        of: those(&|p| matches!(p, Part::Recording { .. })),
    });
    Ok(groups)
}
