//! **The sockets of the interface**: every input the open device has, how
//! loud each is at this moment, and what each is called.
//!
//! A track records from an input. Here each one has a meter
//! that moves whether anything records from it or not, so the socket with the
//! guitar in it can be seen before it is picked; a name, said once for this
//! machine ("Kick", "Vocal") and shown wherever an input is chosen; and a
//! word for its level, since a number in dBFS is not advice.
//!
//! # Nobody looking, nothing measured
//!
//! Measuring every input costs the audio thread a pass over each channel, and
//! drawing them costs frames for as long as a microphone hears a room. So the
//! levels are asked for only in a frame where something [looked](look) at
//! them: the picker's menu while it is open, the Audio Device dialog, the
//! Inputs window. The app reads that at the end of the frame
//! ([`looked`]) and tells the session.

use applause_edit::many;
use egui::{pos2, vec2, Align2, FontId, Rect, RichText, Sense, Ui};

use applause_model::ids::TrackId;
use applause_session::{Level, Monitoring};

use crate::meter::{self, Ballistics};
use crate::strip::Along;
use crate::theme;

/// What an input's level amounts to, for somebody setting a gain.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    /// Nothing has come in.
    Silent,
    /// Under −36 dBFS at its loudest: the gain is too low, or the wrong socket.
    VeryQuiet,
    /// Under −18 dBFS.
    Quiet,
    Good,
    /// Within 3 dB of full scale.
    Hot,
    /// At or over full scale: what was recorded is damaged.
    Clipped,
}

impl Verdict {
    /// Of the loudest peak since the last reset, linear.
    pub fn of(max: f32) -> Self {
        match meter::db(max) {
            d if d <= meter::FLOOR_DB => Verdict::Silent,
            d if d < -36.0 => Verdict::VeryQuiet,
            d if d < -18.0 => Verdict::Quiet,
            d if d < -3.0 => Verdict::Good,
            d if d < 0.0 => Verdict::Hot,
            _ => Verdict::Clipped,
        }
    }

    /// In a word or two, for a row.
    pub fn word(self) -> &'static str {
        match self {
            Verdict::Silent => "no signal",
            Verdict::VeryQuiet => "very quiet",
            Verdict::Quiet => "quiet",
            Verdict::Good => "good level",
            Verdict::Hot => "nearly clipping",
            Verdict::Clipped => "clipped",
        }
    }

    /// What to do about it.
    pub fn advice(self) -> &'static str {
        match self {
            Verdict::Silent => "Nothing has come in here. Is it the right socket, and is it switched on?",
            Verdict::VeryQuiet => "Very quiet: turn the gain up at the interface until the loudest playing reaches the yellow.",
            Verdict::Quiet => "Quiet, and usable. A little more gain at the interface would do no harm.",
            Verdict::Good => "A good level: loud playing in the yellow, nothing at the top.",
            Verdict::Hot => "Nearly clipping: turn the gain down a little at the interface.",
            Verdict::Clipped => "It clipped: turn the gain down at the interface. The trim on the strip cannot mend it, it comes after the damage. Click the meter to put the light out.",
        }
    }

    pub fn colour(self) -> egui::Color32 {
        match self {
            Verdict::Silent | Verdict::Quiet => theme::text_dim(),
            Verdict::VeryQuiet | Verdict::Hot => theme::meter_hot(),
            Verdict::Good => theme::meter(),
            Verdict::Clipped => theme::meter_clip(),
        }
    }
}

/// Monitoring, as a menu and a strip say it.
pub fn hear_title(hear: Monitoring) -> &'static str {
    match hear {
        Monitoring::Off => "Never",
        Monitoring::Armed => "While armed",
        Monitoring::Tape => "Like a tape machine",
        Monitoring::Always => "Always",
    }
}

/// The same on a chip a few letters wide.
pub fn hear_short(hear: Monitoring) -> &'static str {
    match hear {
        Monitoring::Off => "off",
        Monitoring::Armed => "arm",
        Monitoring::Tape => "tape",
        Monitoring::Always => "on",
    }
}

/// And at length.
pub fn hear_explained(hear: Monitoring) -> &'static str {
    match hear {
        Monitoring::Off => "The meter moves and nothing is heard. The safe choice for a microphone in a room with loudspeakers.",
        Monitoring::Armed => "While the track is armed its input is heard through its effects, on top of whatever the track plays.",
        Monitoring::Tape => "While armed: the input when the song is stopped and while recording, the track itself during playback. A punch sounds as the take will.",
        Monitoring::Always => "The input is heard through the track's effects whether it is armed or not: an amp to play through.",
    }
}

/// What socket `channel` (from 0) is called, if anybody has said.
pub fn name(names: &[String], channel: u32) -> Option<&str> {
    names
        .get(channel as usize)
        .map(String::as_str)
        .filter(|n| !n.is_empty())
}

/// A choice of input as a row says it: `3 Kick`, `5–6 Overheads`, `1–2`.
/// A pair is called by its first socket's name, or by both where they differ.
/// What each socket is called: what somebody typed (`typed`), and where
/// nobody has, what the backend calls it (`ports`).
pub fn called(typed: &[String], ports: &[String]) -> Vec<String> {
    (0..typed.len().max(ports.len()))
        .map(|c| match typed.get(c).filter(|t| !t.is_empty()) {
            Some(typed) => typed.clone(),
            None => ports.get(c).cloned().unwrap_or_default(),
        })
        .collect()
}

pub fn label(names: &[String], channels: &[u32]) -> String {
    let numbers = crate::device::channel_label(channels);
    let called = match channels {
        [] => None,
        [one] => name(names, *one).map(str::to_string),
        [a, .., b] => match (name(names, *a), name(names, *b)) {
            (Some(a), Some(b)) if a != b => Some(format!("{a} + {b}")),
            (Some(a), _) => Some(a.to_string()),
            // By its right-hand socket alone it would be called what the
            // socket beside it is.
            (None, _) => None,
        },
    };
    match called {
        Some(called) => format!("{numbers} {called}"),
        None => numbers,
    }
}

/// Say that the inputs' levels are being looked at in this frame.
pub fn look(ctx: &egui::Context) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(looked_id(), frame));
}

/// Whether anything [looked](look) in this frame or the one before: asked at
/// the top of a frame, it is the last one that says.
pub fn looked(ctx: &egui::Context) -> bool {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|d| d.get_temp::<u64>(looked_id()))
        .is_some_and(|at| frame.saturating_sub(at) <= 1)
}

fn looked_id() -> egui::Id {
    egui::Id::new("inputs-looked-at")
}

/// What the Inputs window asked for.
#[derive(Clone, PartialEq, Debug)]
pub enum Asked {
    /// Call this socket (from 0) that.
    Name(usize, String),
    /// A new audio track recording from these, armed.
    Track(Vec<u32>),
    /// Give the selected audio tracks one input each, in order, from this one.
    Spread(u32),
    /// Trim this socket (from 0) by so many decibels.
    Trim(usize, f32),
    /// Whether the trims are in the takes as well as in what is heard.
    RecordTrims(bool),
    /// Put the clip lights out.
    Reset,
    /// Show the tuner on this socket, or put it away.
    Tune(Option<u32>),
    Device,
    /// Shut the window.
    Close,
}

/// The inputs' meters and the window that shows them all. The machine's: it
/// is the interface that has sockets, not the song.
#[derive(Default)]
pub struct Sockets {
    /// Whether the Inputs window is open.
    pub open: bool,
    levels: Vec<Ballistics>,
    last: Option<f64>,
    /// A name being typed: which socket, and what so far.
    naming: Option<(usize, String)>,
    /// The socket the tuner listens to.
    pub tuning: Option<u32>,
}

impl Sockets {
    /// Fold in a frame's readings, one for each input of the device.
    pub fn update(&mut self, levels: &[Level], now: f64) {
        let dt = self
            .last
            .map_or(0.0, |last| (now - last).clamp(0.0, 0.25) as f32);
        self.last = Some(now);
        self.levels.resize(levels.len(), Ballistics::default());
        for (b, level) in self.levels.iter_mut().zip(levels) {
            b.take(level, true, now, dt);
        }
    }

    /// Nobody is looking: the next look begins from nothing, not from where
    /// the meters were when it stopped.
    pub fn rest(&mut self) {
        if self.last.take().is_some() {
            for b in &mut self.levels {
                let max = b.max;
                *b = Ballistics {
                    input: true,
                    max,
                    ..Ballistics::default()
                };
            }
        }
    }

    pub fn width(&self) -> usize {
        self.levels.len()
    }

    /// One socket's meter.
    pub fn level(&self, channel: u32) -> Option<&Ballistics> {
        self.levels.get(channel as usize)
    }

    /// The meter of a choice of input: a column for one socket, two for a
    /// pair, each its own.
    pub fn of(&self, channels: &[u32]) -> Ballistics {
        let mut out = Ballistics {
            input: true,
            channels: channels.len().clamp(1, 2) as u8,
            ..Ballistics::default()
        };
        for (k, c) in channels.iter().take(2).enumerate() {
            if let Some(b) = self.level(*c) {
                out.columns[k] = b.columns[0];
                out.max = out.max.max(b.max);
            }
        }
        out
    }

    pub fn moving(&self) -> bool {
        self.levels.iter().any(Ballistics::moving)
    }

    pub fn reset(&mut self) {
        self.levels.iter_mut().for_each(Ballistics::reset);
    }
}

/// A meter lying down, `rect` long, for a row of a menu or of the window.
pub fn bar(ui: &Ui, rect: Rect, b: &Ballistics) {
    let p = ui.painter_at(rect);
    meter::draw_slim(&p, rect, b, Along::Right, crate::mixer::db_to_travel);
}

/// What the window is drawn against.
pub struct Window<'a> {
    pub sockets: &'a mut Sockets,
    /// What the device calls itself and its inputs, or `None` with none open.
    pub device: Option<&'a str>,
    /// What somebody typed for each socket.
    pub names: &'a [String],
    /// What the backend calls each, shown where nothing has been typed.
    pub ports: &'a [String],
    /// Each socket's trim in decibels, and whether they are recorded too.
    pub trims: (&'a [f32], bool),
    /// Which tracks record from each socket now: name, and whether armed.
    pub users: &'a [(TrackId, String, Vec<u32>, bool)],
    /// How many audio tracks are selected, for the button that deals inputs
    /// out among them.
    pub selected: usize,
    /// How late what is monitored is heard, in milliseconds.
    pub late_ms: Option<f32>,
    /// What the tuner hears on the socket it listens to.
    pub tuned: Option<crate::tuner::Reading>,
}

impl Window<'_> {
    pub fn show(self, ui: &mut Ui) -> Vec<Asked> {
        let mut out = Vec::new();
        if !self.sockets.open {
            return out;
        }
        let mut open = true;
        let screen = ui.ctx().content_rect();
        egui::Window::new("Inputs")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(740.0)
            .default_height((screen.height() * 0.5).clamp(120.0, 520.0))
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .show(ui.ctx(), |ui| self.body(ui, &mut out));
        if !open {
            out.push(Asked::Close);
        }
        out
    }

    fn body(self, ui: &mut Ui, out: &mut Vec<Asked>) {
        look(ui.ctx());
        let Window {
            sockets,
            device,
            names,
            ports,
            trims,
            users,
            selected,
            late_ms,
            tuned,
        } = self;
        let known = called(names, ports);
        let Some(device) = device else {
            ui.label(
                RichText::new("No input is open, so there is nothing to show.")
                    .color(theme::arm_on()),
            );
            if ui.button("Audio Device…").clicked() {
                out.push(Asked::Device);
            }
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(device).strong());
            let n = sockets.width();
            ui.label(
                RichText::new(format!("{n} input{}", if n == 1 { "" } else { "s" }))
                    .color(theme::text_dim()),
            );
            if let Some(ms) = late_ms {
                ui.label(
                    RichText::new(format!("heard about {ms:.0} ms late when monitored"))
                        .color(theme::text_dim()),
                )
                .on_hover_text(
                    "The way out to the speakers and back in again, as far as the buffers \
                     say. A smaller buffer in Audio Device makes it shorter.",
                );
            }
        });
        if let Some(channel) = sockets.tuning {
            crate::tuner::show(ui, channel, &known, tuned.as_ref());
            if ui.small_button("Put the tuner away").clicked() {
                out.push(Asked::Tune(None));
            }
        }
        ui.separator();
        let row_h = 22.0;
        egui::ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height((ui.available_height() - 34.0).max(row_h * 2.0))
            .show(ui, |ui| {
                for c in 0..sockets.width() {
                    let trim = trims.0.get(c).copied().unwrap_or(0.0);
                    row(ui, sockets, c, (names, ports, trim), users, out);
                }
            });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let first = users
                .iter()
                .find(|u| !u.2.is_empty())
                .map_or(0, |u| u.2[0]);
            let deal = ui
                .add_enabled(
                    selected > 0,
                    egui::Button::new(match selected {
                        0 => "Deal inputs: select audio tracks first".to_string(),
                        _ => format!("Deal inputs to {}", many(selected, "selected track")),
                    }),
                )
                .on_hover_text(
                    "The selected audio tracks get one input each, in order, starting from the \
                     first of them's own: eight tracks, eight sockets, one click.",
                )
                .on_disabled_hover_text("Select the audio tracks to give inputs to");
            if deal.clicked() {
                out.push(Asked::Spread(first));
            }
            let mut recorded = trims.1;
            if ui
                .checkbox(&mut recorded, "Record with the trims")
                .on_hover_text(
                    "Off, a take is what the interface gave, and a socket's trim is only in \
                     what is heard of it. On, the trims are in the takes too.",
                )
                .changed()
            {
                out.push(Asked::RecordTrims(recorded));
            }
            if ui
                .button("Reset peaks")
                .on_hover_text("Put the clip lights out and forget the loudest peaks")
                .clicked()
            {
                out.push(Asked::Reset);
            }
            if ui.button("Audio Device…").clicked() {
                out.push(Asked::Device);
            }
        });
    }
}

/// One socket: its number, its name, its meter, its loudest peak and what
/// that amounts to, who records from it, and a track for it.
fn row(
    ui: &mut Ui,
    sockets: &mut Sockets,
    c: usize,
    (names, ports, trim): (&[String], &[String], f32),
    users: &[(TrackId, String, Vec<u32>, bool)],
    out: &mut Vec<Asked>,
) {
    let level = sockets.levels[c];
    let verdict = Verdict::of(level.max);
    ui.horizontal(|ui| {
        ui.add_sized(
            [22.0, 18.0],
            egui::Label::new(RichText::new(format!("{}", c + 1)).monospace()),
        );
        // The name, typed in place.
        let mut text = match &sockets.naming {
            Some((at, text)) if *at == c => text.clone(),
            _ => name(names, c as u32).unwrap_or("").to_string(),
        };
        let field = ui.add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(110.0)
                // What the backend calls it stands until something is typed.
                .hint_text(match name(ports, c as u32) {
                    Some(port) => port.to_string(),
                    None => "name it".to_string(),
                })
                .id(egui::Id::new(("input-name", c))),
        );
        crate::a11y::text(&field, format!("Name of input {}", c + 1), &text);
        if field.changed() {
            sockets.naming = Some((c, text.clone()));
        }
        if field.lost_focus() {
            if let Some((at, text)) = sockets.naming.take() {
                if at == c {
                    out.push(Asked::Name(c, text));
                } else {
                    sockets.naming = Some((at, text));
                }
            }
        }
        // The meter: click it to put its light out.
        let (rect, resp) = ui.allocate_exact_size(vec2(150.0, 12.0), Sense::click());
        bar(ui, rect, &level);
        crate::a11y::button(&resp, format!("Level of input {}", c + 1));
        if resp.on_hover_text(verdict.advice()).clicked() {
            sockets.levels[c].reset();
        }
        let (max, _) = ui.allocate_exact_size(vec2(36.0, 14.0), Sense::hover());
        ui.painter().text(
            pos2(max.max.x, max.center().y),
            Align2::RIGHT_CENTER,
            level.max_label(),
            FontId::monospace(10.0),
            match level.clipped() {
                true => theme::meter_clip(),
                false => theme::text_dim(),
            },
        );
        ui.add_sized(
            [88.0, 16.0],
            egui::Label::new(
                RichText::new(verdict.word())
                    .small()
                    .color(verdict.colour()),
            ),
        )
        .on_hover_text(verdict.advice());
        // Its trim: what is heard of it, louder or quieter.
        let mut db = trim;
        let drag = ui
            .add(
                egui::DragValue::new(&mut db)
                    .range(-24.0..=24.0)
                    .speed(0.1)
                    .fixed_decimals(1)
                    .suffix(" dB"),
            )
            .on_hover_text(
                "Trim: this socket louder or quieter where it is heard through a track. The \
                 meter here stays what came in, and so does a take, unless \"Record with the \
                 trims\" below is ticked. No trim undoes a clip: that is put right at the \
                 interface. Double-click for none.",
            );
        crate::a11y::text(&drag, format!("Trim of input {}", c + 1), &format!("{db:.1} dB"));
        if crate::clicks::Twice::twice(&drag) {
            db = 0.0;
        }
        if db != trim {
            out.push(Asked::Trim(c, db));
        }
        // Who records from it, in a column of its own so that the buttons
        // after it stay in line.
        let used: Vec<String> = users
            .iter()
            .filter(|u| u.2.contains(&(c as u32)))
            .map(|u| match u.3 {
                true => format!("{} (armed)", u.1),
                false => u.1.clone(),
            })
            .collect();
        let used = match used.is_empty() {
            true => String::new(),
            false => format!("→ {}", used.join(", ")),
        };
        ui.add_sized(
            [120.0, 16.0],
            egui::Label::new(RichText::new(&used).small().color(theme::text_dim())).truncate(),
        )
        .on_hover_text(&used);
        let tune = ui
            .small_button("Tune")
            .on_hover_text("A tuner on this input. Nothing has to be armed or heard for it.");
        crate::a11y::button(&tune, format!("Tune input {}", c + 1));
        if tune.clicked() {
            out.push(Asked::Tune(Some(c as u32)));
        }
        let track = ui
            .small_button("+ Track")
            .on_hover_text("A new audio track that records from this input, armed");
        crate::a11y::button(&track, format!("Track for input {}", c + 1));
        if track.clicked() {
            out.push(Asked::Track(vec![c as u32]));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_is_said_in_words() {
        assert_eq!(Verdict::of(0.0), Verdict::Silent);
        assert_eq!(Verdict::of(0.001), Verdict::VeryQuiet);
        assert_eq!(Verdict::of(0.05), Verdict::Quiet);
        assert_eq!(Verdict::of(0.3), Verdict::Good);
        assert_eq!(Verdict::of(0.9), Verdict::Hot);
        assert_eq!(Verdict::of(1.0), Verdict::Clipped);
        for v in [0.0, 0.001, 0.05, 0.3, 0.9, 1.2] {
            assert!(!Verdict::of(v).advice().is_empty());
        }
    }

    #[test]
    fn an_input_is_called_by_its_number_and_its_name() {
        let names: Vec<String> = ["Kick", "", "OH L", "OH R", "Room", "Room"]
            .map(String::from)
            .into();
        assert_eq!(label(&names, &[0]), "1 Kick");
        assert_eq!(label(&names, &[1]), "2");
        assert_eq!(label(&names, &[1, 2]), "2–3", "not by its right side alone");
        assert_eq!(label(&names, &[2, 3]), "3–4 OH L + OH R");
        assert_eq!(label(&names, &[4, 5]), "5–6 Room");
        assert_eq!(label(&names, &[0, 1]), "1–2 Kick");
        assert_eq!(label(&names, &[7, 9]), "8+10", "beyond what was named, and apart");
        assert_eq!(label(&names, &[]), "—");
        assert_eq!(label(&[], &[0]), "1");
    }

    #[test]
    fn a_pair_is_metered_a_side_each() {
        let mut s = Sockets::default();
        let level = |peak: f32| Level {
            peak: [peak, 0.0],
            rms: [peak * 0.7, 0.0],
            channels: 1,
        };
        s.update(&[level(0.1), level(0.0), level(1.0)], 0.0);
        let pair = s.of(&[2, 0]);
        assert_eq!(pair.channels, 2);
        assert!(pair.columns[0].peak > pair.columns[1].peak);
        assert!(pair.clipped(), "one side clipped is a pair that clipped");
        assert_eq!(s.of(&[1]).channels, 1);
        // A socket the device has not got reads as nothing rather than failing.
        assert!(!s.of(&[40]).moving());
        // A narrower device, and none.
        s.update(&[level(0.1)], 0.1);
        assert_eq!(s.width(), 1);
        s.update(&[], 0.2);
        assert!(!s.moving());
    }
}
