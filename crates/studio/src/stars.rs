//! **The starred folders**, under the browser's search: one click from any tab
//! that has a use for them.
//!
//! They flow along a few lines, whatever the browser's width, and past those
//! the rest are behind a count. The one that is open is lit, and a click on it
//! leads back to where the tab starts. One whose disk is not plugged in says
//! so and stays: nothing takes a star away but a hand.
//!
//! A folder gets its star where it is met: on its own row, or beside its name
//! once it is open.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use applause_session::library::Shelf;
use applause_session::stars::{Found, Stars, EVERY};
use egui::text::{LayoutJob, TextWrapping};
use egui::{pos2, vec2, Color32, FontId, Galley, Pos2, Rect, Response, Sense, Ui};

use crate::gallery::draw_star;
use crate::{a11y, theme};

/// How many lines of them there are before the rest are put away.
const LINES: usize = 3;
const TALL: f32 = 18.0;
const GAP: f32 = 3.0;
/// Either side of a name.
const PAD: f32 = 6.0;
/// The most room one name is given.
const WIDEST: f32 = 150.0;
/// The star at the head of them.
const HEAD: f32 = 16.0;

/// The rows of the menu a right click on a folder opens, by whether it has a
/// star.
pub const VERBS: [&[&str]; 2] = [&["Star This Folder"], &["Take Its Star Away"]];

/// Give `dir` a star, or take it away.
pub fn turn(starred: &mut Vec<PathBuf>, dir: &Path) {
    match starred.iter().position(|d| d == dir) {
        Some(at) => drop(starred.remove(at)),
        None => starred.push(dir.to_path_buf()),
    }
}

/// What was asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// Show this folder.
    Go(PathBuf),
    /// Back to where the tab starts.
    Home,
    /// Take its star away.
    Drop(PathBuf),
}

/// What they are drawn against.
pub struct Look<'a> {
    pub starred: &'a [PathBuf],
    /// The folder that is open.
    pub here: &'a Path,
    /// Only what is of use to this browser, or everything.
    pub shelf: Option<Shelf>,
    /// What a click on the one that is open leads back to, if to anything.
    pub home: Option<&'a str>,
}

/// One of them, laid out.
struct Chip {
    /// Which of the starred, or `None` for the count of those put away.
    of: Option<usize>,
    text: Arc<Galley>,
    rect: Rect,
}

/// Draw them, if there are any. `all` is whether those past the last line are
/// shown too.
pub fn strip(ui: &mut Ui, look: &Look<'_>, stars: &mut Stars, all: &mut bool) -> Option<Asked> {
    stars.keep(look.starred);
    let open = opened(look.starred, look.here);
    let shown: Vec<usize> = (0..look.starred.len())
        .filter(|&i| {
            Some(i) == open
                || look
                    .shelf
                    .is_none_or(|s| stars.of(&look.starred[i]).suits(s))
        })
        .collect();
    if shown.is_empty() {
        return None;
    }
    let gone = |i: usize| stars.of(&look.starred[i]) == Found::Gone;
    if stars.is_busy() {
        ui.ctx().request_repaint_after(EVERY / 20);
    } else if shown.iter().any(|&i| gone(i)) {
        // It may be plugged in.
        ui.ctx().request_repaint_after(EVERY);
    }

    let names = named(look.starred);
    let area = ui.available_rect_before_wrap();
    let least = area.min.x + HEAD;
    let wide = (area.right() - least).max(40.0);
    let lay = |i: usize| {
        let (name, ink) = match (gone(i), Some(i) == open) {
            (true, on) => (
                format!("{}: not there", names[i]),
                if on { lit(ui).1 } else { theme::text_dim() },
            ),
            (false, true) => (names[i].clone(), lit(ui).1),
            (false, false) => (names[i].clone(), theme::text()),
        };
        laid(ui, &name, ink, wide.min(WIDEST) - 2.0 * PAD)
    };
    let texts = shown.iter().map(|&i| (i, lay(i))).collect();
    let say = |what: &str| laid(ui, what, theme::text_dim(), wide);
    let from = pos2(least, area.min.y);
    let chips = flow(from, wide, texts, open, *all, &say);

    let bottom = chips.last().map_or(from.y, |c| c.rect.bottom());
    let used = Rect::from_min_max(area.min, pos2(area.right(), bottom));
    ui.allocate_rect(used, Sense::hover());
    let head = Rect::from_min_size(area.min, vec2(HEAD - 2.0, TALL));
    draw_star(ui.painter(), head, theme::marker(), true);

    let mut asked = None;
    for chip in chips {
        let Some(i) = chip.of else {
            let id = ui.id().with("starred, the rest");
            let resp = ui.interact(chip.rect, id, Sense::click());
            a11y::toggle(&resp, "All the starred folders", *all);
            paint(ui, &chip, &resp, false);
            if resp.clicked() {
                *all = !*all;
            }
            continue;
        };
        let dir = &look.starred[i];
        let id = ui.id().with(("starred", dir));
        let resp = ui.interact(chip.rect, id, Sense::click());
        let on = Some(i) == open;
        a11y::toggle(&resp, format!("Starred folder {}", names[i]), on);
        paint(ui, &chip, &resp, on);
        let top = dir == look.here;
        if resp.clicked() {
            asked = Some(match (top, look.home) {
                (true, Some(_)) => Asked::Home,
                _ => Asked::Go(dir.clone()),
            });
        }
        resp.context_menu(|ui| {
            if ui.button(VERBS[1][0]).clicked() {
                asked = Some(Asked::Drop(dir.clone()));
                ui.close();
            }
        });
        let path = dir.display();
        resp.on_hover_text(match (gone(i), top, look.home) {
            (true, ..) => format!(
                "{path}\nThis folder is not there now. Its disk may not be plugged in. \
                 It keeps its star until you take it away"
            ),
            (_, true, Some(home)) => format!("{path}\nClick to go back to {home}"),
            _ => path.to_string(),
        });
    }
    asked
}

/// What a lit one is filled with, and written in.
fn lit(ui: &Ui) -> (Color32, Color32) {
    let s = &ui.visuals().selection;
    (s.bg_fill, s.stroke.color)
}

fn laid(ui: &Ui, text: &str, ink: Color32, wide: f32) -> Arc<Galley> {
    let font = FontId::proportional(11.0);
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, ink);
    job.wrap = TextWrapping::truncate_at_width(wide.max(0.0));
    ui.painter().layout_job(job)
}

fn paint(ui: &Ui, chip: &Chip, resp: &Response, on: bool) {
    let fill = match on {
        true => lit(ui).0,
        false => ui.style().interact(resp).weak_bg_fill,
    };
    ui.painter().rect_filled(chip.rect, 3.0, fill);
    let at = chip.rect.center() - chip.text.size() * 0.5;
    ui.painter().galley(at, chip.text.clone(), theme::text());
}

/// Which are shown, and where: along lines from `from` down. Unless `all` are
/// wanted there are only so many lines, and what does not fit is counted at
/// the end of the last. The one that is `open` is never among those.
fn flow(
    from: Pos2,
    wide: f32,
    names: Vec<(usize, Arc<Galley>)>,
    open: Option<usize>,
    all: bool,
    say: &dyn Fn(&str) -> Arc<Galley>,
) -> Vec<Chip> {
    let chip = |(i, text): &(usize, Arc<Galley>)| (Some(*i), text.clone());
    let every: Vec<_> = names.iter().map(chip).collect();
    if let Some(chips) = placed(from, wide, every.clone(), LINES) {
        return chips;
    }
    if all {
        let every = every.into_iter().chain([(None, say("Fewer"))]);
        return placed(from, wide, every.collect(), usize::MAX).unwrap_or_default();
    }
    let open = names.iter().position(|(i, _)| Some(*i) == open);
    for some in (1..names.len()).rev() {
        let mut few = every[..some].to_vec();
        if let Some(open) = open.filter(|o| *o >= some) {
            few[some - 1] = every[open].clone();
        }
        few.push((None, say(&format!("{} more", names.len() - some))));
        if let Some(chips) = placed(from, wide, few, LINES) {
            return chips;
        }
    }
    Vec::new()
}

/// Put them one after another, if they fit into so many lines.
fn placed(
    from: Pos2,
    wide: f32,
    chips: Vec<(Option<usize>, Arc<Galley>)>,
    lines: usize,
) -> Option<Vec<Chip>> {
    let (mut x, mut line) = (0.0, 0);
    let place = |(of, text): (Option<usize>, Arc<Galley>)| {
        let w = (text.size().x + 2.0 * PAD).min(wide);
        if x > 0.0 && x + w > wide {
            (x, line) = (0.0, line + 1);
        }
        let at = from + vec2(x, line as f32 * (TALL + GAP));
        x += w + GAP;
        let rect = Rect::from_min_size(at, vec2(w, TALL));
        (line < lines).then_some(Chip { of, text, rect })
    };
    chips.into_iter().map(place).collect()
}

/// Which of them `here` is, or is somewhere below: the nearest, if one is
/// below another.
fn opened(starred: &[PathBuf], here: &Path) -> Option<usize> {
    let over = starred
        .iter()
        .enumerate()
        .filter(|(_, d)| here.starts_with(d));
    over.max_by_key(|(_, d)| d.components().count())
        .map(|(i, _)| i)
}

/// What to call each: its own name, and where two have the same one, also the
/// nearest folder over it that they do not share.
pub fn named(dirs: &[PathBuf]) -> Vec<String> {
    let parts = |d: &Path| -> Vec<String> {
        let parts = d
            .components()
            .filter(|c| matches!(c, Component::Normal(_) | Component::Prefix(_)));
        let mut all: Vec<String> = parts
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        all.reverse();
        all
    };
    let all: Vec<Vec<String>> = dirs.iter().map(|d| parts(d)).collect();
    let name = |i: usize| -> String {
        let Some(own) = all[i].first() else {
            return dirs[i].display().to_string();
        };
        let twins = || {
            (0..all.len()).filter(|&j| j != i && all[j].first() == Some(own) && dirs[j] != dirs[i])
        };
        if twins().next().is_none() {
            return own.clone();
        }
        let tells = |up: usize| twins().all(|j| all[j].get(up) != all[i].get(up));
        let up = (1..all[i].len()).find(|&up| tells(up));
        match up {
            Some(1) => format!("{}/{own}", all[i][1]),
            Some(up) => format!("{}/…/{own}", all[i][up]),
            None => dirs[i].display().to_string(),
        }
    };
    (0..dirs.len()).map(name).collect()
}

/// The star beside the name of the folder that is open, with a word where
/// there is `room` for one. Whether it was clicked.
pub fn button(ui: &mut Ui, starred: bool, room: bool) -> bool {
    let ink = match starred {
        true => theme::text(),
        false => theme::text_dim(),
    };
    let word = room.then(|| laid(ui, if starred { "Starred" } else { "Star" }, ink, 80.0));
    let side = ui.spacing().interact_size.y;
    let wide = side + word.as_ref().map_or(0.0, |w| w.size().x + 4.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(wide, side), Sense::click());
    a11y::toggle(&resp, "Star this folder", starred);
    if resp.hovered() {
        let fill = ui.style().interact(&resp).weak_bg_fill;
        ui.painter().rect_filled(rect, 3.0, fill);
    }
    let mark = Rect::from_min_size(rect.min, vec2(side, side));
    let colour = match starred {
        true => theme::marker(),
        false => ink,
    };
    draw_star(ui.painter(), mark, colour, starred);
    if let Some(word) = word {
        let at = pos2(mark.right(), rect.center().y - word.size().y * 0.5);
        ui.painter().galley(at, word, ink);
    }
    let clicked = resp.clicked();
    resp.on_hover_text(match starred {
        true => "Take this folder off the list under the search",
        false => "Keep this folder under the search, one click away",
    });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(all: &[&str]) -> Vec<PathBuf> {
        all.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn folders_of_one_name_are_told_apart_by_what_they_are_in() {
        let dirs = paths(&[
            "/samples/Kits",
            "/packs/one/Kicks",
            "/packs/two/Kicks",
            "/old/packs/Hats",
            "/new/packs/Hats",
            "/",
        ]);
        let names = named(&dirs);
        assert_eq!(
            names[..5],
            ["Kits", "one/Kicks", "two/Kicks", "old/…/Hats", "new/…/Hats"]
        );
        assert_eq!(names[5], "/");
        // One in the other, and the same name all the way.
        let names = named(&paths(&["/a/Kits", "/a/Kits/Kits"]));
        assert_eq!(names, ["a/Kits", "Kits/Kits"]);
    }

    #[test]
    fn the_nearest_starred_folder_is_the_one_that_is_open() {
        let dirs = paths(&["/samples", "/samples/Kits", "/other"]);
        assert_eq!(opened(&dirs, Path::new("/samples/Kits/909")), Some(1));
        assert_eq!(opened(&dirs, Path::new("/samples/Loops")), Some(0));
        assert_eq!(opened(&dirs, Path::new("/samples two")), None);
    }

    #[test]
    fn a_star_is_turned_on_and_off() {
        let mut starred = paths(&["/a", "/b"]);
        turn(&mut starred, Path::new("/c"));
        turn(&mut starred, Path::new("/a"));
        assert_eq!(starred, paths(&["/b", "/c"]));
    }
}
