//! **The song's notepad**, at the right of the arrangement: its words, who plays what,
//! what is still to be done.
//!
//! Plain text that is saved with the song ([`applause_model::words`]). One thing in it
//! means something: a place as the program itself writes one, "bar 17" or "bar 17 beat
//! 3". It is shown in another colour and goes there when clicked with Ctrl, and what is
//! written from one place to the next is lit while the song plays it.

use std::ops::Range;

use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::{Color32, FontId, RichText, TextEdit, TextFormat, Ui};

use applause_edit::actions::edit::place;
use applause_model::document::Document;
use applause_model::transport::TransientCommand;
use applause_model::words::WordsCommand;
use applause_time::{MusicalTime, TempoMap};

use crate::intent::Intent;
use crate::prompter::Prompter;

/// How wide it is when it is first opened, and the least it is of use.
pub const WIDTH: f32 = 280.0;
pub const MIN_WIDTH: f32 = 180.0;

const SIZE: f32 = 14.0;
/// How long nothing was typed before what is typed next can be undone by itself.
const PAUSE: f64 = 2.0;

/// What the notepad remembers from one frame to the next.
#[derive(Clone, Debug, Default)]
pub struct Notepad {
    pub open: bool,
    /// Its words as they are sung, in place of the page they are written on.
    pub prompter: Prompter,
    typing: Option<Typing>,
}

/// Typing that is one step of undo for as long as it goes on.
#[derive(Clone, Copy, Debug)]
struct Typing {
    last: f64,
    /// How often the song had been changed once what was typed was in it. `None` until
    /// that has been seen, which is a frame later.
    revision: Option<u64>,
}

/// Everything it draws from.
pub struct Live<'a> {
    pub doc: &'a Document,
    pub playing: bool,
    pub playhead: MusicalTime,
    /// How often the song was changed, and which of the open songs it is.
    pub revision: u64,
    pub song: u64,
}

/// A place that is written somewhere, and where.
#[derive(Clone, PartialEq, Debug)]
pub struct Place {
    /// Counted in bytes.
    pub at: Range<usize>,
    bar: u32,
    beat: u32,
}

impl Place {
    fn time(&self, tempo: &TempoMap) -> MusicalTime {
        let bar = tempo.start_of_bar(self.bar);
        let (_, unit) = tempo.time_sig_at(bar.beats());
        bar + MusicalTime::from_beats(f64::from(self.beat - 1) * 4.0 / f64::from(unit))
    }
}

/// Every place in `text`.
pub fn places(text: &str) -> Vec<Place> {
    /// A word, and a number of at least one after it: that, and how much was read.
    fn said(text: &str, word: &str) -> Option<(u32, usize)> {
        let head = text.get(..word.len())?;
        let rest = text[word.len()..].strip_prefix(' ')?;
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let number = rest[..digits].parse().ok().filter(|n| (1..100_000).contains(n))?;
        let over = !rest[digits..].starts_with(char::is_alphanumeric);
        (head.eq_ignore_ascii_case(word) && over).then_some((number, word.len() + 1 + digits))
    }
    let mut out: Vec<Place> = Vec::new();
    let mut before = ' ';
    for (i, c) in text.char_indices() {
        let inside = out.last().is_some_and(|p| i < p.at.end);
        if !inside && !before.is_alphanumeric() {
            if let Some((bar, long)) = said(&text[i..], "bar") {
                let rest = text[i + long..].strip_prefix(' ');
                let beat = rest.and_then(|rest| said(rest, "beat"));
                let end = i + long + beat.map_or(0, |(_, more)| more + 1);
                out.push(Place { at: i..end, bar, beat: beat.map_or(1, |b| b.0) });
            }
        }
        before = c;
    }
    out
}

/// The places that begin a line, as the chord sheet reads them.
pub fn spoken(text: &str, tempo: &TempoMap) -> Vec<applause_edit::chart::Spoken> {
    let line = |p: &Place| text[..p.at.start].rfind('\n').map_or(0, |i| i + 1);
    let all = places(text).into_iter();
    let heads = all.filter(|p| text[line(p)..p.at.start].trim().is_empty());
    heads.map(|p| (line(&p), p.at.end, p.time(tempo))).collect()
}

/// What belongs to the place that `now` is in: from the line where that place is written
/// to the line of the next.
fn lit(text: &str, places: &[Place], tempo: &TempoMap, now: MusicalTime) -> Option<Range<usize>> {
    let line = |p: &Place| text[..p.at.start].rfind('\n').map_or(0, |i| i + 1);
    // A place in the middle of a line is spoken of there, and nothing begins with it.
    let heads: Vec<&Place> = places.iter().filter(|p| text[line(p)..p.at.start].trim().is_empty()).collect();
    let past = heads.iter().enumerate().filter(|(_, p)| p.time(tempo) <= now);
    let (i, here) = past.max_by_key(|(_, p)| p.time(tempo))?;
    let end = heads.get(i + 1).map_or(text.len(), |next| line(next));
    Some(line(here)..end)
}

/// The text with its places in another colour and what is played on another ground.
fn coloured(ui: &Ui, text: &str, places: &[Place], lit: Option<Range<usize>>, wide: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wide;
    let (ink, link) = (ui.visuals().widgets.inactive.text_color(), ui.visuals().hyperlink_color);
    let ground = ui.visuals().selection.bg_fill.gamma_multiply(0.45);
    let mut ends: Vec<usize> = places.iter().flat_map(|p| [p.at.start, p.at.end]).collect();
    ends.extend(lit.iter().flat_map(|l| [l.start, l.end]));
    ends.push(text.len());
    ends.sort_unstable();
    let mut from = 0;
    for to in ends {
        if to <= from {
            continue;
        }
        let named = places.iter().any(|p| p.at.contains(&from));
        let on = lit.as_ref().is_some_and(|l| l.contains(&from));
        let format = TextFormat {
            background: if on { ground } else { Color32::TRANSPARENT },
            ..TextFormat::simple(FontId::proportional(SIZE), if named { link } else { ink })
        };
        job.append(&text[from..to], 0.0, format);
        from = to;
    }
    job
}

impl Notepad {
    pub fn show(&mut self, ui: &mut Ui, live: Live<'_>) -> Vec<Intent> {
        let mut out = Vec::new();
        if let Some(typing) = self.typing.as_mut().filter(|t| t.revision.is_none()) {
            typing.revision = Some(live.revision);
        }
        let tempo = &live.doc.tempo;
        let mut text = live.doc.words.clone();
        let id = egui::Id::new(("notepad", live.song));
        let mut insert = false;
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            for (on, name, says) in [
                (false, "Notepad", "Written on: words, who plays what, what is still to be done"),
                (true, "Prompter", "Its words in large letters, as they are sung"),
            ] {
                let text = RichText::new(name).strong();
                if ui.selectable_label(self.prompter.on == on, text).on_hover_text(says).clicked() {
                    self.prompter.on = on;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("Put the notepad away").clicked() {
                    out.push(Intent::act("view.toggle-notepad"));
                }
                if self.prompter.on {
                    self.prompter.sizes(ui);
                    return;
                }
                let here = place(tempo, live.playhead);
                let what = format!(
                    "Write \"{here}\", where the playhead is. Ctrl-click a place in the text to go there; \
                     what is written under one is lit while the song plays it."
                );
                insert = ui.small_button("+ Place").on_hover_text(what).clicked();
            });
        });
        ui.separator();
        if self.prompter.on {
            out.extend(self.prompter.show(ui, &live));
            return out;
        }
        let was = egui::text_edit::TextEditState::load(ui.ctx(), id).and_then(|s| s.cursor.char_range());
        if insert {
            // Over what is selected, or at the end if nothing was ever typed here.
            let (from, to) = was.map_or((usize::MAX, usize::MAX), |r| {
                let r = r.as_sorted_char_range();
                (r.start.0, r.end.0)
            });
            let byte = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
            let (from, to) = (byte(from), byte(to));
            let here = place(tempo, live.playhead).trim_end_matches('+').to_string();
            text.replace_range(from..to, &here);
            let caret = CCursor::new(text[..from].chars().count() + here.chars().count());
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::one(caret)));
            state.store(ui.ctx(), id);
        }
        let ctrl = ui.input(|i| i.modifiers.command);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let room = ui.available_size();
            let high = ui.fonts_mut(|f| f.row_height(&FontId::proportional(SIZE)));
            let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wide: f32| {
                let text = buf.as_str();
                let places = places(text);
                let lit = live.playing.then(|| lit(text, &places, tempo, live.playhead)).flatten();
                let job = coloured(ui, text, &places, lit, wide);
                ui.fonts_mut(|f| f.layout_job(job))
            };
            let shown = TextEdit::multiline(&mut text)
                .id(id)
                .frame(egui::Frame::NONE)
                .hint_text("Words, who plays what, what is still to be done")
                .desired_width(f32::INFINITY)
                // All of the page is to be written on, and not only what has words.
                .desired_rows((room.y / high).floor().max(1.0) as usize)
                .layouter(&mut layouter)
                .show(ui);
            crate::a11y::text(&shown.response, "The song's words and remarks".into(), &text);
            if insert {
                // After it was drawn: a click beside it has just taken the keyboard away.
                shown.response.request_focus();
            }
            if ctrl && shown.response.clicked() {
                let at = shown.cursor_range.map(|r| r.primary.index.0);
                let at = at.map(|n| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i));
                let hit = places(&text).into_iter().find(|p| at.is_some_and(|at| (p.at.start..=p.at.end).contains(&at)));
                out.extend(hit.map(|p| Intent::Live(TransientCommand::Locate { at: p.time(tempo) })));
            }
        });
        if text != live.doc.words {
            let now = ui.input(|i| i.time);
            let cmds = vec![WordsCommand::Set { text }.into()];
            let same = |t: &Typing| t.revision == Some(live.revision) && now - t.last < PAUSE;
            out.push(match self.typing.as_ref().is_some_and(same) && !insert {
                true => Intent::Amend(cmds),
                false => Intent::Command(cmds),
            });
            self.typing = Some(Typing { last: now, revision: None });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_what_the_program_writes_for_one() {
        let text = "Bar 5 beat 3: über the bar 12, crowbar 3, bar 7a, bar 0, bar 9 beats";
        let found: Vec<_> = places(text).into_iter().map(|p| (text[p.at].to_string(), p.bar, p.beat)).collect();
        assert_eq!(
            found,
            [("Bar 5 beat 3".into(), 5, 3), ("bar 12".into(), 12, 1), ("bar 9".into(), 9, 1)]
        );
        let tempo = TempoMap::constant(120.0);
        assert_eq!(places(text)[0].time(&tempo), MusicalTime::from_beats(18.0));
        for beat in [0.0, 4.0, 18.0] {
            let at = MusicalTime::from_beats(beat);
            assert_eq!(places(&place(&tempo, at))[0].time(&tempo), at);
        }
    }

    #[test]
    fn the_lines_under_a_place_are_lit_until_the_next() {
        let text = "To do\nbar 1\nDown by\nthe river, see bar 2\nbar 3 Chorus\nbar 2\nAgain";
        let all = places(text);
        let tempo = TempoMap::constant(120.0);
        let at = |beat: f64| lit(text, &all, &tempo, MusicalTime::from_beats(beat)).map(|r| &text[r]);
        assert_eq!(at(1.0), Some("bar 1\nDown by\nthe river, see bar 2\n"));
        assert_eq!(at(5.0), Some("bar 2\nAgain"));
        assert_eq!(at(40.0), Some("bar 3 Chorus\n"));
        assert_eq!(lit("nothing", &[], &tempo, MusicalTime(0)), None);
    }
}
