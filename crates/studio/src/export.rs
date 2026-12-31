//! **The Export window**: the song, or a file from each track, as the kind of
//! file it is wanted as.
//!
//! What was chosen is this machine's and is there again the next time. The file
//! itself is made by the session on a thread of its own
//! ([`Session::begin_export`](applause_session::Session::begin_export)), and
//! until it is the window shows how far that is and nothing else can be done:
//! the export has the engine, and would be called off by whatever needs it.

use egui::{Color32, RichText, Ui};
use serde::{Deserialize, Serialize};

use applause_model::document::Document;
use applause_session::{Export, Exported, HowLoud, Progress, SoundFormat, CEILING};
use applause_time::MusicalTime;

use crate::theme;

/// What part of the song is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Song,
    Loop,
    /// The stretch of time that is selected.
    Selected,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Wav,
    Flac,
    Opus,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Loud {
    #[default]
    AsItIs,
    Peak,
    Streaming,
    Podcast,
    Broadcast,
}

impl Loud {
    const ALL: [(Loud, &'static str, &'static str); 5] = [
        (
            Loud::AsItIs,
            "As it is",
            "The mix as you hear it, untouched",
        ),
        (
            Loud::Peak,
            "Highest peak at −1 dB",
            "Turned up or down so that its loudest moment is just under full scale",
        ),
        (
            Loud::Streaming,
            "−14 LUFS",
            "About what the music streaming services play at",
        ),
        (
            Loud::Podcast,
            "−16 LUFS",
            "What is usual for podcasts and speech",
        ),
        (
            Loud::Broadcast,
            "−23 LUFS",
            "What European television asks for",
        ),
    ];

    fn how(self) -> HowLoud {
        match self {
            Loud::AsItIs => HowLoud::AsItIs,
            Loud::Peak => HowLoud::Peak(CEILING),
            Loud::Streaming => HowLoud::Loudness(-14.0),
            Loud::Podcast => HowLoud::Loudness(-16.0),
            Loud::Broadcast => HowLoud::Loudness(-23.0),
        }
    }
}

/// What was chosen last, kept with this machine's settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub each_track: bool,
    pub kind: Kind,
    /// Of a WAV: 16, 24, or 32 for float. A FLAC has one of the first two.
    pub bits: u32,
    /// Of an Opus, thousands of bits a second.
    pub kbps: u32,
    /// `None` is the project's own.
    pub rate: Option<u32>,
    pub loud: Loud,
    pub ring_out: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            each_track: false,
            kind: Kind::Wav,
            bits: 24,
            kbps: 160,
            rate: None,
            loud: Loud::AsItIs,
            ring_out: true,
        }
    }
}

impl Choice {
    /// The kind there will be: a file from each track is not an Opus.
    fn kind_now(&self) -> Kind {
        match self.kind {
            Kind::Opus if self.each_track => Kind::Flac,
            k => k,
        }
    }

    pub fn format(&self) -> SoundFormat {
        match (self.kind_now(), self.bits) {
            (Kind::Wav, 16) => SoundFormat::Wav16,
            (Kind::Wav, 32) => SoundFormat::WavFloat,
            (Kind::Wav, _) => SoundFormat::Wav24,
            (Kind::Flac, 16) => SoundFormat::Flac16,
            (Kind::Flac, _) => SoundFormat::Flac24,
            (Kind::Opus, _) => SoundFormat::Opus(self.kbps),
        }
    }
}

/// What the window reads.
pub struct Live<'a> {
    pub doc: &'a Document,
    /// Where the last thing in the song ends.
    pub end: MusicalTime,
    pub selected: Option<(MusicalTime, MusicalTime)>,
    /// The rate of the project's sound.
    pub rate: u32,
    pub progress: Option<Progress>,
}

/// What was pressed in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Asked {
    #[default]
    Nothing,
    /// Ask where to, and begin. The path in it is still to be said.
    Export(Export),
    Cancel,
}

/// The window's own state.
#[derive(Clone, Debug, Default)]
pub struct Window {
    pub open: bool,
    pub part: Part,
    /// What came of the last one, while the window is open.
    pub came: Option<Result<Exported, String>>,
}

impl Window {
    /// Open it, on the part of the song that is most likely meant: what is
    /// selected, else the loop if it is on, else everything.
    pub fn toggle(&mut self, doc: &Document, selected: bool) {
        self.open = !self.open;
        self.came = None;
        self.part = match selected {
            true => Part::Selected,
            false if doc.loop_region.is_some() => Part::Loop,
            false => Part::Song,
        };
    }

    pub fn show(&mut self, ui: &Ui, live: &Live<'_>, choice: &mut Choice) -> Asked {
        if let Some(progress) = live.progress {
            return under_way(ui, progress);
        }
        if !self.open {
            return Asked::Nothing;
        }
        let mut open = true;
        let mut asked = Asked::Nothing;
        let screen = ui.ctx().content_rect();
        egui::Window::new("Export Audio")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .show(ui.ctx(), |ui| {
                asked = self.body(ui, live, choice);
            });
        self.open = open && !matches!(asked, Asked::Cancel);
        match asked {
            Asked::Cancel => Asked::Nothing,
            asked => asked,
        }
    }

    /// The stretches of the song there are to choose from.
    fn stretch(&self, live: &Live<'_>, part: Part) -> Option<(MusicalTime, MusicalTime)> {
        match part {
            Part::Song => Some((MusicalTime::ZERO, live.end)),
            Part::Loop => live.doc.loop_region,
            Part::Selected => live.selected,
        }
        .filter(|(from, until)| until > from)
    }

    fn body(&mut self, ui: &mut Ui, live: &Live<'_>, choice: &mut Choice) -> Asked {
        // What was chosen can go away while the window is open.
        if self.stretch(live, self.part).is_none() {
            self.part = Part::Song;
        }
        let before = (*choice, self.part);
        ui.spacing_mut().item_spacing.y = 8.0;

        row(ui, "What", |ui| {
            pick(
                ui,
                &mut choice.each_track,
                false,
                "The mix",
                "One file, as you hear it",
            );
            pick(
                ui,
                &mut choice.each_track,
                true,
                "A file from each track",
                "Every track and bus by itself, after its fader and effects and without the \
                 master's. Together they are the mix, for going on with in another program",
            );
        });
        row(ui, "Part", |ui| {
            for (part, name, none) in [
                (Part::Song, "The whole song", ""),
                (
                    Part::Loop,
                    "The loop",
                    "There is no loop: alt-drag along the ruler",
                ),
                (
                    Part::Selected,
                    "The selected time",
                    "Nothing is selected: drag over an empty stretch of the timeline",
                ),
            ] {
                let there = self.stretch(live, part);
                let said = match there {
                    Some((from, until)) if part != Part::Song => bars(live.doc, from, until),
                    _ => none.to_string(),
                };
                let on = egui::Button::selectable(self.part == part, name);
                let mut on = ui.add_enabled(there.is_some(), on);
                if !said.is_empty() {
                    on = on.on_hover_text(&said).on_disabled_hover_text(said);
                }
                if on.clicked() {
                    self.part = part;
                }
            }
        });
        ui.separator();
        row(ui, "File", |ui| {
            let mut now = choice.kind_now();
            let kind = &mut now;
            pick(ui, kind, Kind::Wav, "WAV", "Read by everything, and large");
            pick(
                ui,
                kind,
                Kind::Flac,
                "FLAC",
                "Exactly the same sound in about half the room",
            );
            ui.add_enabled_ui(!choice.each_track, |ui| {
                pick(
                    ui,
                    kind,
                    Kind::Opus,
                    "Opus",
                    "Small, for sending and for the web. Something is lost, though little \
                     of it can be heard",
                );
            });
            // What is not to be had for now is not forgotten.
            if now != choice.kind_now() {
                choice.kind = now;
            }
        });
        match choice.kind_now() {
            Kind::Opus => row(ui, "Quality", |ui| {
                for (kbps, tip) in [
                    (96, "Small. Good for speech and for a first listen"),
                    (160, "Hard to tell from the original"),
                    (256, "As good as it gets"),
                ] {
                    pick(ui, &mut choice.kbps, kbps, &format!("{kbps} kbit/s"), tip);
                }
            }),
            kind => row(ui, "Depth", |ui| {
                let mut bits = match kind {
                    Kind::Flac => choice.bits.min(24),
                    _ => choice.bits,
                };
                pick(
                    ui,
                    &mut bits,
                    16,
                    "16 bits",
                    "As on a CD, for listening. Dithered",
                );
                pick(
                    ui,
                    &mut bits,
                    24,
                    "24 bits",
                    "For mastering and for distributors",
                );
                if kind == Kind::Wav {
                    pick(
                        ui,
                        &mut bits,
                        32,
                        "32 bits, float",
                        "Exactly as rendered, over full scale too, for going on with",
                    );
                }
                if bits != choice.bits.min(if kind == Kind::Flac { 24 } else { 32 }) {
                    choice.bits = bits;
                }
            }),
        }
        // What only the mix can be given.
        ui.add_enabled_ui(!choice.each_track, |ui| {
            row(ui, "Rate", |ui| match choice.kind_now() {
                Kind::Opus => {
                    ui.label(RichText::new("48 kHz, as every Opus").color(theme::text_dim()));
                }
                _ => {
                    let own = format!("{} kHz, the project's", khz(live.rate));
                    pick(ui, &mut choice.rate, None, &own, "Nothing is resampled");
                    for rate in [44_100, 48_000, 96_000] {
                        if rate != live.rate {
                            let name = format!("{} kHz", khz(rate));
                            pick(ui, &mut choice.rate, Some(rate), &name, "");
                        }
                    }
                }
            });
            row(ui, "Loudness", |ui| {
                let (_, now, tip) = Loud::ALL[Loud::ALL
                    .iter()
                    .position(|(l, ..)| *l == choice.loud)
                    .unwrap_or(0)];
                egui::ComboBox::from_id_salt("export-loudness")
                    .selected_text(now)
                    .width(170.0)
                    .show_ui(ui, |ui| {
                        for (loud, name, tip) in Loud::ALL {
                            ui.selectable_value(&mut choice.loud, loud, name)
                                .on_hover_text(tip);
                        }
                    })
                    .response
                    .on_hover_text(tip);
                if matches!(choice.loud.how(), HowLoud::Loudness(_)) {
                    ui.label(RichText::new("peaks kept under −1 dB").color(theme::text_dim()))
                        .on_hover_text(
                            "Only its level is changed. A mix whose peaks are in the way comes \
                             out quieter than this, and you are told: a limiter on the master \
                             makes room",
                        );
                }
            });
            row(ui, "", |ui| {
                ui.add_enabled(
                    self.part == Part::Song,
                    egui::Checkbox::new(&mut choice.ring_out, "Let the end ring out"),
                )
                .on_hover_text("Go on after the last note until echoes and reverb have died away")
                .on_disabled_hover_text(
                    "Only at the end of the song: after a part of it, more comes",
                );
            });
        });
        ui.separator();

        if before != (*choice, self.part) {
            self.came = None;
        }
        let stretch = self.stretch(live, self.part);
        if let Some(came) = &self.came {
            report(ui, came, *choice);
        } else if let Some((from, until)) = stretch {
            let tempo = &live.doc.tempo;
            let at = |t| tempo.ticks_to_samples(t, live.rate) as f64 / f64::from(live.rate);
            let seconds = at(until) - at(from);
            let rate = choice
                .rate
                .filter(|_| !choice.each_track)
                .unwrap_or(live.rate);
            let files = if choice.each_track {
                live.doc.tracks.len()
            } else {
                1
            };
            let bytes = seconds * choice.format().bits_a_second(rate) / 8.0 * files as f64;
            let many = if choice.each_track {
                format!("{files} files, ")
            } else {
                String::new()
            };
            let said = format!("{} long, {many}about {}", clock(seconds), size(bytes));
            ui.label(RichText::new(said).color(theme::text_dim()));
        } else {
            ui.label(RichText::new("The song is empty").color(theme::text_dim()));
        }

        let mut asked = Asked::Nothing;
        ui.horizontal(|ui| {
            let again = self.came.as_ref().is_some_and(|c| c.is_ok());
            let label = if again {
                "Export Again…"
            } else {
                "Export…"
            };
            if ui
                .add_enabled(stretch.is_some(), egui::Button::new(label))
                .clicked()
            {
                if let Some((from, until)) = stretch {
                    asked = Asked::Export(Export {
                        from,
                        until,
                        to: Default::default(),
                        each_track: choice.each_track,
                        format: choice.format(),
                        rate: choice.rate.filter(|_| !choice.each_track),
                        level: match choice.each_track {
                            true => HowLoud::AsItIs,
                            false => choice.loud.how(),
                        },
                        ring_out: choice.ring_out && self.part == Part::Song,
                    });
                }
            }
            if ui.button("Close").clicked() {
                asked = Asked::Cancel;
            }
        });
        asked
    }
}

/// How far it is, over everything else.
fn under_way(ui: &Ui, progress: Progress) -> Asked {
    let mut asked = Asked::Nothing;
    let shown = egui::Modal::new("exporting".into()).show(ui.ctx(), |ui| {
        ui.set_width(300.0);
        ui.label(RichText::new("Exporting").strong());
        let bar = egui::ProgressBar::new(progress.part);
        ui.add(match progress.writing {
            true => bar.text("writing the file"),
            false => bar.show_percentage(),
        });
        if ui.button("Cancel").clicked() {
            asked = Asked::Cancel;
        }
    });
    if shown
        .response
        .ctx
        .input(|i| i.key_pressed(egui::Key::Escape))
    {
        asked = Asked::Cancel;
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(50));
    asked
}

fn report(ui: &mut Ui, came: &Result<Exported, String>, choice: Choice) {
    let made = match came {
        Ok(made) => made,
        Err(why) => {
            ui.label(RichText::new(why).color(theme::meter_clip()));
            return;
        }
    };
    let what = match &made.paths[..] {
        [one] => one
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        many => format!("{} files", many.len()),
    };
    let size = size(made.bytes as f64);
    ui.label(RichText::new(format!("Wrote {what}: {}, {size}", clock(made.seconds))).strong());
    let Some((loud, peak)) = made.measured else {
        return;
    };
    let mut said = match loud > -69.0 {
        true => format!("{} LUFS, highest peak {} dB", tenth(loud), tenth(peak)),
        false => format!("Highest peak {} dB", tenth(peak)),
    };
    if made.gain.abs() >= 0.05 {
        let way = if made.gain > 0.0 { "up" } else { "down" };
        said += &format!(", turned {way} by {:.1} dB", made.gain.abs());
    }
    ui.label(RichText::new(said).color(theme::text_dim()));
    let warn = |ui: &mut Ui, text: &str| {
        let colour: Color32 = theme::meter_hot();
        ui.add(egui::Label::new(RichText::new(text).color(colour)).wrap());
    };
    if made.held_back {
        warn(ui, "Its peaks kept it from getting as loud as you asked. A limiter on the master makes room.");
    } else if peak > 0.0 && choice.format() != SoundFormat::WavFloat {
        warn(ui, "It went over full scale and is cut off there. Turn the master down, or choose a loudness.");
    }
}

/// A name, and what there is to choose after it.
fn row(ui: &mut Ui, name: &str, choices: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(70.0, 20.0), egui::Sense::hover());
        ui.painter().text(
            rect.left_center(),
            egui::Align2::LEFT_CENTER,
            name,
            egui::TextStyle::Body.resolve(ui.style()),
            theme::text_dim(),
        );
        choices(ui);
    });
}

fn pick<T: PartialEq>(ui: &mut Ui, now: &mut T, this: T, name: &str, tip: &str) {
    let on = ui.selectable_value(now, this, name);
    if !tip.is_empty() {
        on.on_hover_text(tip);
    }
}

fn bars(doc: &Document, from: MusicalTime, until: MusicalTime) -> String {
    let at = |t| doc.tempo.bar_beat_at(t).to_string();
    format!("{} to {}", at(from), at(until))
}

fn khz(rate: u32) -> String {
    format!("{}", f64::from(rate) / 1000.0)
}

fn tenth(db: f32) -> String {
    format!("{db:.1}").replace('-', "−")
}

fn clock(seconds: f64) -> String {
    let s = seconds.round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn size(bytes: f64) -> String {
    match bytes {
        b if b < 1e6 => format!("{:.0} KB", (b / 1e3).max(1.0)),
        b if b < 1e8 => format!("{:.1} MB", b / 1e6),
        b if b < 1e9 => format!("{:.0} MB", b / 1e6),
        b => format!("{:.1} GB", b / 1e9),
    }
}
