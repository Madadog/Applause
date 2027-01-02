//! **Silence about to be cut out**: what would go at the level that is being asked for is dark
//! on the clips, so that it is found by looking and not by undoing.
//!
//! How loud the clips are is worked out once, when it is asked. From then on another level
//! costs next to nothing, and the line under the field and the picture follow the hand.

use applause_edit::palette::Mode;
use applause_model::ids::{ClipId, TrackId};
use applause_session::session::levels::Loudness;
use applause_session::Session;
use egui::{Key, Ui};

use crate::App;

/// The verb that asks.
pub const VERB: &str = "clip.cut-silence-selected";
/// The levels there are, in dB, and the one that it is at first.
const LEVELS: std::ops::RangeInclusive<f32> = -90.0..=-6.0;
const FIRST: f32 = -45.0;

/// The clips that are asked about.
#[derive(Default)]
pub struct Quiet {
    of: Option<(u64, Vec<(TrackId, ClipId)>)>,
    heard: Vec<(TrackId, Loudness)>,
    /// What it comes to, in words.
    pub would: Option<String>,
}

/// The level that is typed, or the one it begins with.
fn typed(input: &str) -> Option<f32> {
    match input.trim() {
        "" => Some(FIRST),
        said => said.parse::<f32>().ok().map(|db| db.clamp(*LEVELS.start(), *LEVELS.end())),
    }
}

/// The level to drag, besides the field to type it in, and a decibel more or less with the
/// arrow keys.
pub fn level(ui: &mut Ui, input: &mut String) {
    let Some(was) = typed(input) else { return };
    let mut db = was;
    ui.spacing_mut().slider_width = ui.available_width() - 12.0;
    let slider = ui.add(egui::Slider::new(&mut db, LEVELS).step_by(1.0).show_value(false));
    crate::a11y::slider(&slider, "Silence is under", f64::from(was));
    let by = ui.input(|i| i.num_presses(Key::ArrowUp) as f32 - i.num_presses(Key::ArrowDown) as f32);
    db = (db + by).clamp(*LEVELS.start(), *LEVELS.end());
    if db != was {
        *input = db.to_string();
    }
}

impl App {
    /// Work out what would be cut, while that is being asked.
    pub(crate) fn ask_quiet(&mut self) {
        self.lanes.quiet.clear();
        self.quiet.would = None;
        let asked = matches!(self.palette.mode, Mode::Prompting { action, .. } if action == VERB);
        let Some(below) = typed(&self.palette.input).filter(|_| asked) else {
            if !asked && self.quiet.of.is_some() {
                self.quiet = Quiet::default();
            }
            return;
        };
        let chosen = self.driver.edit.selection.clips();
        let on = |s: &Session| -> Vec<(TrackId, ClipId)> {
            let tracks = s.document().tracks.iter();
            tracks.flat_map(|t| t.audio_clips.iter().filter(|c| chosen.contains(c.id)).map(|c| (t.id, c.id))).collect()
        };
        let of = (self.session.history().revision(), on(&self.session));
        if self.quiet.of.as_ref() != Some(&of) {
            let heard = of.1.iter().filter_map(|&(t, c)| Some((t, self.session.loudness_of(t, c).ok()?)));
            self.quiet.heard = heard.collect();
            self.quiet.of = Some(of);
        }
        let (mut left, mut gone, mut whole) = (0, 0.0, false);
        let tempo = &self.session.document().tempo;
        for (track, heard) in &self.quiet.heard {
            let quiet = self.session.quiet_in(heard, below);
            match self.session.left_of(heard, &quiet) {
                // All of it is under the level, and is left alone then.
                0 => (left, whole) = (left + 1, true),
                n => {
                    left += n;
                    gone += quiet.iter().map(|(a, b)| tempo.seconds_at(*b) - tempo.seconds_at(*a)).sum::<f64>();
                    self.lanes.quiet.extend(quiet.into_iter().map(|(a, b)| (*track, a, b)));
                }
            }
        }
        self.quiet.would = Some(match (gone > 0.0, whole) {
            (true, _) => format!("{left} clips are left, and {gone:.1} seconds go"),
            (false, true) => "All of it is under that: nothing is cut".into(),
            (false, false) => "It is never under that for long: nothing is cut".into(),
        });
    }
}
