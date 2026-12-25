//! **Recent Projects** — the projects this machine has opened or saved,
//! searchable and sortable.
//!
//! The list itself is kept in this machine's settings
//! ([`Settings::recent_projects`](crate::settings::Settings::recent_projects)),
//! newest first; the app puts a project at its top whenever the session's path
//! changes, so opening, saving as and recovering all count without each being
//! told to. This window only reads it — plus what the disk says *now* about
//! each file, which it asks once when it opens rather than every frame.
//!
//! Sorted by when a project was last opened here, when its file was last
//! modified, when it was created (as the list recorded it — see
//! [`Settings::remember_project`](crate::settings::Settings::remember_project)
//! for why the file cannot be asked), or by name: the column heads are the
//! sort, and clicking the one already chosen turns it round.
//!
//! Like the other windows, it returns what was asked for ([`Asked`]) and the
//! app does it: opening goes through `project.open`, so unsaved work is asked
//! about first, as it would be from the menu.

use std::path::PathBuf;
use std::time::SystemTime;

use egui::{Key, RichText, Ui};

use crate::clicks::Twice as _;
use crate::settings::{time, RecentProject};
use crate::theme;

/// How wide the window is.
const WIDTH: f32 = 640.0;
/// How tall the list gets before it scrolls.
const LIST_H: f32 = 340.0;

/// What the list is in order of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// When it was last opened or saved here.
    #[default]
    Opened,
    /// When its file last changed on disk.
    Modified,
    /// When it was made.
    Created,
    /// Its name, alphabetically.
    Name,
}

impl Sort {
    pub fn name(self) -> &'static str {
        match self {
            Sort::Opened => "Last opened",
            Sort::Modified => "Modified",
            Sort::Created => "Created",
            Sort::Name => "Name",
        }
    }

    /// Which way a sort first goes: newest first for a date, A to Z for a
    /// name.
    fn newest_first(self) -> bool {
        self != Sort::Name
    }
}

/// One project in the list, with what the disk says about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub path: PathBuf,
    /// The file name without `.applause`.
    pub name: String,
    /// The folder it is in.
    pub folder: String,
    pub opened: SystemTime,
    /// `None` when the file is not there any more.
    pub modified: Option<SystemTime>,
    pub created: Option<SystemTime>,
}

impl Row {
    /// A row for `r`, asking the disk when its file last changed.
    pub fn read(r: &RecentProject) -> Row {
        Row {
            path: r.path.clone(),
            name: r
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| r.path.display().to_string()),
            folder: r
                .path
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            opened: time(r.opened),
            modified: std::fs::metadata(&r.path).and_then(|m| m.modified()).ok(),
            created: r.created.map(time),
        }
    }

    /// Whether the project is still where the list says.
    pub fn missing(&self) -> bool {
        self.modified.is_none()
    }

    /// Whether every word of `needle` (already lowercase) is in its name or
    /// its folder.
    fn matches(&self, needle: &str) -> bool {
        let hay = format!("{} {}", self.name, self.folder).to_lowercase();
        needle.split_whitespace().all(|w| hay.contains(w))
    }
}

/// What the window decided this frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Nothing,
    /// Open this project.
    Open(PathBuf),
    /// Take this one off the list.
    Forget(PathBuf),
    /// Look for a project with the file browser instead.
    Browse,
}

/// The window's own state.
#[derive(Clone, Debug, Default)]
pub struct Recent {
    pub open: bool,
    pub search: String,
    pub sort: Sort,
    /// Whether the sort runs the other way from its natural one.
    pub reversed: bool,
    /// The highlighted row: what Enter and the Open button open.
    pub selected: Option<PathBuf>,
    /// The rows, read from the disk when the window opened or the list
    /// changed. Paired with the list they were read from.
    rows: Option<(Vec<RecentProject>, Vec<Row>)>,
    /// Whether the search field still has to be given the keyboard.
    focus: bool,
}

impl Recent {
    /// Open or close it. Opening reads the disk afresh: a project saved in
    /// another window since shows its new time.
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.rows = None;
            self.focus = true;
        }
    }

    /// Show `rows` for `list` instead of asking the disk about it — for a
    /// picture, whose paths and times must not depend on the machine it was
    /// taken on. The rows are read again as soon as the list changes.
    pub fn preload(&mut self, list: &[RecentProject], rows: Vec<Row>) {
        self.rows = Some((list.to_vec(), rows));
    }

    /// Choose `sort`, or turn it round if it is the one already chosen.
    pub fn sort_by(&mut self, sort: Sort) {
        match self.sort == sort {
            true => self.reversed = !self.reversed,
            false => {
                self.sort = sort;
                self.reversed = false;
            }
        }
    }

    /// The rows the search lets through, in the chosen order. A project with
    /// no date for the chosen sort (a missing file has no modification time)
    /// goes last whichever way round it is.
    pub fn shown<'r>(&self, rows: &'r [Row]) -> Vec<&'r Row> {
        let needle = self.search.trim().to_lowercase();
        let mut out: Vec<&Row> = rows.iter().filter(|r| r.matches(&needle)).collect();
        let date = |r: &Row| match self.sort {
            Sort::Opened => Some(r.opened),
            Sort::Modified => r.modified,
            Sort::Created => r.created,
            Sort::Name => None,
        };
        let backwards = self.sort.newest_first() != self.reversed;
        // Stable, so ties keep the list's own order (most recently opened
        // first).
        out.sort_by(|a, b| {
            let order = match self.sort {
                Sort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                _ => match (date(a), date(b)) {
                    (Some(x), Some(y)) => x.cmp(&y),
                    (Some(_), None) => return std::cmp::Ordering::Less,
                    (None, Some(_)) => return std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                },
            };
            match backwards {
                true => order.reverse(),
                false => order,
            }
        });
        out
    }

    /// Draw it, if it is open.
    pub fn show(&mut self, ui: &Ui, list: &[RecentProject]) -> Asked {
        if !self.open {
            return Asked::Nothing;
        }
        if self.rows.as_ref().is_none_or(|(of, _)| of != list) {
            let rows = list.iter().map(Row::read).collect();
            self.rows = Some((list.to_vec(), rows));
        }
        let rows = self.rows.take().map(|(_, rows)| rows).unwrap_or_default();
        let asked = self.window(ui, &rows);
        self.rows = Some((list.to_vec(), rows));
        if asked != Asked::Nothing && !matches!(asked, Asked::Forget(_)) {
            self.open = false;
        }
        asked
    }

    fn window(&mut self, ui: &Ui, rows: &[Row]) -> Asked {
        let mut asked = Asked::Nothing;
        let mut open = true;
        let screen = ui.ctx().viewport_rect();
        let now = SystemTime::now();
        egui::Window::new("Recent Projects")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .min_width(WIDTH)
            .max_width(WIDTH)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(screen.center() - egui::vec2(0.0, screen.height() * 0.38))
            .show(ui.ctx(), |ui| {
                let shown = self.shown(rows);

                ui.horizontal(|ui| {
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text("search names and folders")
                            .desired_width(300.0),
                    );
                    if std::mem::take(&mut self.focus) {
                        field.request_focus();
                    }
                    if !self.search.is_empty() && ui.small_button("×").clicked() {
                        self.search.clear();
                    }
                    ui.label(
                        RichText::new(format!("{} of {}", shown.len(), rows.len()))
                            .small()
                            .color(theme::text_dim()),
                    );
                });
                ui.separator();

                // The keyboard moves the highlight through what is shown.
                self.keyboard(ui, &shown, &mut asked);
                if self
                    .selected
                    .as_ref()
                    .is_none_or(|p| !shown.iter().any(|r| r.path == *p))
                {
                    self.selected = shown.first().map(|r| r.path.clone());
                }

                egui::ScrollArea::vertical()
                    .max_height(LIST_H)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        egui::Grid::new("recent-projects")
                            .num_columns(4)
                            .striped(true)
                            .spacing([16.0, 4.0])
                            .show(ui, |ui| {
                                // The column heads are the sort: click one to
                                // sort by it, again to turn it round.
                                for sort in
                                    [Sort::Name, Sort::Modified, Sort::Created, Sort::Opened]
                                {
                                    self.head(ui, sort);
                                }
                                ui.end_row();
                                for row in &shown {
                                    self.row(ui, row, now, &mut asked);
                                }
                            });
                        if shown.is_empty() {
                            let why = match rows.is_empty() {
                                true => "no projects opened or saved yet",
                                false => "nothing matches",
                            };
                            ui.label(RichText::new(why).color(theme::text_dim()));
                        }
                    });

                ui.separator();
                ui.horizontal(|ui| {
                    let chosen = self
                        .selected
                        .as_ref()
                        .and_then(|p| rows.iter().find(|r| r.path == *p));
                    let can_open = chosen.is_some_and(|r| !r.missing());
                    if ui
                        .add_enabled(can_open, egui::Button::new("Open"))
                        .clicked()
                    {
                        if let Some(r) = chosen {
                            asked = Asked::Open(r.path.clone());
                        }
                    }
                    if ui
                        .add_enabled(chosen.is_some(), egui::Button::new("Remove from List"))
                        .on_hover_text("the project itself is not touched")
                        .clicked()
                    {
                        if let Some(r) = chosen {
                            asked = Asked::Forget(r.path.clone());
                        }
                    }
                    if ui.button("Browse…").clicked() {
                        asked = Asked::Browse;
                    }
                });
            });
        if !open || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.open = false;
        }
        asked
    }

    /// A column head, which sorts by its column. The chosen one says which
    /// way round it is.
    fn head(&mut self, ui: &mut Ui, sort: Sort) {
        let on = self.sort == sort;
        let title = match sort {
            Sort::Name => "Project",
            other => other.name(),
        };
        let label = match (on, self.sort.newest_first() != self.reversed) {
            (true, true) => format!("{title} ▾"),
            (true, false) => format!("{title} ▴"),
            (false, _) => title.to_string(),
        };
        let hint = match sort.newest_first() {
            true => "sort newest first; again for oldest first",
            false => "sort A to Z; again for Z to A",
        };
        let text = match on {
            true => RichText::new(label).small().strong(),
            false => RichText::new(label).small().color(theme::text_dim()),
        };
        if ui.selectable_label(on, text).on_hover_text(hint).clicked() {
            self.sort_by(sort);
        }
    }

    /// Up and Down move the highlight; Enter opens it.
    fn keyboard(&mut self, ui: &Ui, shown: &[&Row], asked: &mut Asked) {
        let (up, down, enter) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Enter),
            )
        });
        let at = self
            .selected
            .as_ref()
            .and_then(|p| shown.iter().position(|r| r.path == *p));
        let to = match (up, down, at) {
            (true, _, Some(i)) => Some(i.saturating_sub(1)),
            (_, true, Some(i)) => Some((i + 1).min(shown.len().saturating_sub(1))),
            (true, _, None) | (_, true, None) => Some(0),
            _ => None,
        };
        if let Some(row) = to.and_then(|i| shown.get(i)) {
            self.selected = Some(row.path.clone());
        }
        if enter {
            if let Some(row) = at.and_then(|i| shown.get(i)).filter(|r| !r.missing()) {
                *asked = Asked::Open(row.path.clone());
            }
        }
    }

    fn row(&mut self, ui: &mut Ui, row: &Row, now: SystemTime, asked: &mut Asked) {
        let selected = self.selected.as_ref() == Some(&row.path);
        ui.vertical(|ui| {
            let name = match row.missing() {
                true => RichText::new(format!("{} (missing)", row.name)).color(theme::text_dim()),
                false => RichText::new(&row.name).strong(),
            };
            let resp = ui
                .add(egui::Button::selectable(selected, name).min_size(egui::vec2(260.0, 0.0)))
                .on_hover_text(row.path.display().to_string());
            if resp.clicked() {
                self.selected = Some(row.path.clone());
            }
            if resp.twice() && !row.missing() {
                *asked = Asked::Open(row.path.clone());
            }
            ui.label(
                RichText::new(theme::elide(&row.folder, 44))
                    .small()
                    .color(theme::text_dim()),
            );
        });
        for t in [row.modified, row.created, Some(row.opened)] {
            match t {
                Some(t) => ui.label(age(t, now)).on_hover_text(date(t, true)),
                None => ui.label(RichText::new("—").color(theme::text_dim())),
            };
        }
        ui.end_row();
    }
}

/// "3 days ago" within a week, and the date after that.
pub fn age(t: SystemTime, now: SystemTime) -> String {
    let secs = now.duration_since(t).map_or(0, |d| d.as_secs());
    match secs {
        0..=59 => "just now".into(),
        60..=119 => "a minute ago".into(),
        120..=3599 => format!("{} minutes ago", secs / 60),
        3600..=7199 => "an hour ago".into(),
        7200..=86_399 => format!("{} hours ago", secs / 3600),
        86_400..=172_799 => "yesterday".into(),
        172_800..=604_799 => format!("{} days ago", secs / 86_400),
        _ => date(t, false),
    }
}

/// `12 Nov 2026`, and with `clock`, `12 Nov 2026 14:03 UTC`.
///
/// In UTC because nothing below this crate knows the machine's time zone and
/// a date is only ever a day out for it; the time, which would be hours out,
/// says which zone it is in.
pub fn date(t: SystemTime, clock: bool) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let secs = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (y, m, d) = civil(secs / 86_400);
    let day = format!("{d} {} {y}", MONTHS[(m - 1) as usize]);
    match clock {
        true => format!(
            "{day} {:02}:{:02} UTC",
            secs % 86_400 / 3600,
            secs % 3600 / 60
        ),
        false => day,
    }
}

/// Year, month and day of the `days`th day after 1 January 1970 — Howard
/// Hinnant's `civil_from_days`, for the proleptic Gregorian calendar.
fn civil(days: u64) -> (i64, u32, u32) {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn row(name: &str, opened: u64, modified: Option<u64>, created: Option<u64>) -> Row {
        Row {
            path: PathBuf::from(format!("/songs/{name}.applause")),
            name: name.into(),
            folder: "/songs".into(),
            opened: time(opened),
            modified: modified.map(time),
            created: created.map(time),
        }
    }

    fn names(recent: &Recent, rows: &[Row]) -> Vec<String> {
        recent.shown(rows).iter().map(|r| r.name.clone()).collect()
    }

    fn rows() -> Vec<Row> {
        // In the list's own order: most recently opened first.
        vec![
            row("Ballad", 300, Some(100), Some(10)),
            row("anthem", 200, Some(300), Some(30)),
            row("Cover", 100, None, Some(20)),
        ]
    }

    #[test]
    fn each_sort_puts_the_newest_first_and_again_turns_it_round() {
        let rows = rows();
        let mut r = Recent::default();
        assert_eq!(names(&r, &rows), ["Ballad", "anthem", "Cover"]);

        r.sort_by(Sort::Modified);
        assert_eq!(
            names(&r, &rows),
            ["anthem", "Ballad", "Cover"],
            "a file that is gone has no date, and goes last"
        );
        r.sort_by(Sort::Modified);
        assert!(r.reversed);
        assert_eq!(
            names(&r, &rows),
            ["Ballad", "anthem", "Cover"],
            "and stays last"
        );

        r.sort_by(Sort::Created);
        assert!(!r.reversed, "a new sort starts its own way round");
        assert_eq!(names(&r, &rows), ["anthem", "Cover", "Ballad"]);

        r.sort_by(Sort::Name);
        assert_eq!(
            names(&r, &rows),
            ["anthem", "Ballad", "Cover"],
            "A to Z, whatever the case"
        );
        r.sort_by(Sort::Name);
        assert_eq!(names(&r, &rows), ["Cover", "Ballad", "anthem"]);
    }

    #[test]
    fn the_search_wants_every_word_in_the_name_or_the_folder() {
        let mut rows = rows();
        rows[2].folder = "/gigs/2026".into();
        let mut r = Recent {
            search: "BALL".into(),
            ..Recent::default()
        };
        assert_eq!(names(&r, &rows), ["Ballad"], "any case");
        r.search = "gigs cov".into();
        assert_eq!(names(&r, &rows), ["Cover"], "a folder counts");
        r.search = "gigs ballad".into();
        assert!(names(&r, &rows).is_empty(), "every word, not any");
        r.search = "  ".into();
        assert_eq!(names(&r, &rows).len(), 3);
    }

    #[test]
    fn a_time_reads_as_an_age_for_a_week_and_then_as_a_date() {
        let now = time(1_765_800_000); // 15 Dec 2025, 12:00 UTC
        let ago = |s| age(now - Duration::from_secs(s), now);
        assert_eq!(ago(5), "just now");
        assert_eq!(ago(600), "10 minutes ago");
        assert_eq!(ago(3 * 3600), "3 hours ago");
        assert_eq!(ago(30 * 3600), "yesterday");
        assert_eq!(ago(3 * 86_400), "3 days ago");
        assert_eq!(ago(30 * 86_400), "15 Nov 2025");
        assert_eq!(date(now, true), "15 Dec 2025 12:00 UTC");
        assert_eq!(date(time(0), false), "1 Jan 1970");
        assert_eq!(date(time(951_782_400), false), "29 Feb 2000", "a leap day");
    }
}
