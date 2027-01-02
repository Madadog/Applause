//! **The Export window**: the song, or a file from each track, as the kind of
//! file it is wanted as.
//!
//! What was chosen is this machine's and is there again the next time. The file
//! itself is made by the session on a thread of its own
//! ([`Session::begin_export`](applause_session::Session::begin_export)), and
//! until it is the window shows how far that is and nothing else can be done:
//! the export has the engine, and would be called off by whatever needs it.

use std::sync::Arc;

use egui::{Color32, RichText, Ui};
use serde::{Deserialize, Serialize};

use applause_model::document::Document;
use applause_edit::id_set::IdSet;
use applause_model::ids::ClipId;
use applause_session::{About, Chapter, Cover, Export, Exported, HowLoud, Measured, OneSound, Progress, SoundFormat, CEILING};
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
    /// From the first of the selected clips to the end of the last. Of files of a sound each,
    /// those that one of them is in.
    Clips,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Wav,
    Flac,
    Mp3,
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

/// Whether there is a file from each track, each section, each sound.
const MIX: (bool, bool, bool) = (false, false, false);
const TRACKS: (bool, bool, bool) = (true, false, false);
const SECTIONS: (bool, bool, bool) = (false, true, false);
const SOUNDS: (bool, bool, bool) = (false, false, true);

/// What was chosen last, kept with this machine's settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub each_track: bool,
    /// The mix, cut where the sections of the song begin. Not where there are none.
    pub each_section: bool,
    /// Each sound there is, which goes before sections.
    pub each_sound: bool,
    pub kind: Kind,
    /// Of a WAV: 16, 24, or 32 for float. A FLAC has one of the first two.
    pub bits: u32,
    /// Of an MP3 or an Opus, thousands of bits a second.
    pub kbps: u32,
    /// `None` is the project's own.
    pub rate: Option<u32>,
    pub loud: Loud,
    /// Each of several files is that loud by itself.
    pub loud_each: bool,
    /// Both sides in one channel.
    pub mono: bool,
    pub ring_out: bool,
    /// Who the songs are by and the record they are on, which are seldom another the next
    /// time.
    pub artist: String,
    pub album: String,
    pub year: String,
    /// The picture on the cover, a JPEG or a PNG.
    pub cover: Option<std::path::PathBuf>,
    /// The sections are listed in the file, for a player to jump to.
    pub chapters: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            each_track: false,
            each_section: false,
            each_sound: false,
            kind: Kind::Wav,
            bits: 24,
            kbps: 160,
            rate: None,
            loud: Loud::AsItIs,
            loud_each: false,
            mono: false,
            ring_out: true,
            artist: String::new(),
            album: String::new(),
            year: String::new(),
            cover: None,
            chapters: false,
        }
    }
}

impl Choice {
    /// The kind there will be: a file from each track is not one of those that lose something.
    fn kind_now(&self) -> Kind {
        match self.kind {
            Kind::Mp3 | Kind::Opus if self.each_track => Kind::Flac,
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
            (Kind::Mp3, _) => SoundFormat::Mp3(nearest(MP3, self.kbps)),
            (Kind::Opus, _) => SoundFormat::Opus(nearest(OPUS, self.kbps)),
        }
    }
}

/// How large there are to choose from, and what each is good for.
type Sizes = [(u32, &'static str); 3];

const MP3: Sizes = [
    (128, "Small, for a first listen"),
    (192, "Good for listening"),
    (320, "As good as an MP3 gets"),
];

const OPUS: Sizes = [
    (96, "Small. Good for speech and for a first listen"),
    (160, "Hard to tell from the original"),
    (256, "As good as it gets"),
];

/// What was chosen for one is not always to be had for the other.
fn nearest(sizes: Sizes, kbps: u32) -> u32 {
    let sizes = sizes.map(|s| s.0);
    // Of two that are as near, the better one.
    sizes.into_iter().min_by_key(|s| (s.abs_diff(kbps), u32::MAX - s)).unwrap_or(kbps)
}

/// What the window reads.
pub struct Live<'a> {
    pub doc: &'a Document,
    /// Where the last thing in the song ends.
    pub end: MusicalTime,
    pub selected: Option<(MusicalTime, MusicalTime)>,
    pub clips: &'a IdSet<ClipId>,
    /// The rate of the project's sound.
    pub rate: u32,
    pub progress: Option<Progress>,
    /// What the project is called, which is what the song is unless somebody says.
    pub name: &'a str,
    /// Which of the open ones it is.
    pub project: &'a str,
}

/// What was pressed in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Asked {
    #[default]
    Nothing,
    /// Ask where to, and begin. The path in it is still to be said.
    Export(Export),
    /// Ask for the picture on the cover.
    Cover,
    Cancel,
}

/// The window's own state.
#[derive(Clone, Debug, Default)]
pub struct Window {
    pub open: bool,
    pub part: Part,
    /// What the song is called, where it is not as the project is.
    pub title: Option<String>,
    /// The project that was said of.
    pub titled: String,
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

    /// Open it to make a file of each sound the selected clips are in, or of every one where
    /// none is selected.
    pub fn open_for_sounds(&mut self, choice: &mut Choice, clips: bool) {
        self.open = true;
        self.came = None;
        (choice.each_track, choice.each_sound) = (false, true);
        self.part = if clips { Part::Clips } else { Part::Song };
    }

    pub fn show(&mut self, ui: &Ui, live: &Live<'_>, choice: &mut Choice) -> Asked {
        if self.titled != live.project {
            (self.titled, self.title) = (live.project.into(), None);
        }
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
            Part::Clips => applause_edit::ops::apart::extent(live.doc, live.clips),
        }
        .filter(|(from, until)| until > from)
    }

    /// The sections of the song there are in the part of it that is chosen, each with where it
    /// begins there.
    fn sections(&self, live: &Live<'_>) -> Vec<(String, MusicalTime)> {
        let Some((from, until)) = self.stretch(live, self.part) else {
            return Vec::new();
        };
        let all = applause_edit::ops::sections::sections(live.doc).into_iter();
        let within = all.filter(|s| s.start < until && s.end > from);
        let named = within.map(|s| match s.marker {
            Some(_) => (s.name, s.start.max(from)),
            None => ("Beginning".into(), s.start.max(from)),
        });
        named.collect()
    }

    /// The sounds there are in the part of it that is chosen.
    fn sounds(&self, live: &Live<'_>) -> Vec<OneSound> {
        let only = (self.part == Part::Clips).then_some(live.clips);
        let stretch = self.stretch(live, self.part);
        stretch.map_or_else(Vec::new, |s| applause_edit::ops::apart::sounds(live.doc, s, only))
    }

    /// The sections as chapters, in seconds from where the file begins, if they are to be.
    fn chapters(&self, live: &Live<'_>, choice: &Choice, one: bool) -> Vec<Chapter> {
        let sections = self.sections(live);
        let Some((from, until)) = self.stretch(live, self.part) else {
            return Vec::new();
        };
        if !(choice.chapters && one && choice.kind_now() != Kind::Wav && sections.len() > 1) {
            return Vec::new();
        }
        let at = |t| live.doc.tempo.seconds_at(t) - live.doc.tempo.seconds_at(from);
        let ends: Vec<_> = sections.iter().skip(1).map(|s| s.1).chain([until]).collect();
        let all = sections.into_iter().zip(ends);
        all.map(|((name, start), end)| Chapter { name, from: at(start), to: at(end) }).collect()
    }

    fn body(&mut self, ui: &mut Ui, live: &Live<'_>, choice: &mut Choice) -> Asked {
        // What was chosen can go away while the window is open.
        if self.stretch(live, self.part).is_none() {
            self.part = Part::Song;
        }
        let before = (choice.clone(), self.part, self.title.clone());
        let mut asked = Asked::Nothing;
        ui.spacing_mut().item_spacing.y = 8.0;

        row(ui, "What", |ui| {
            let some = self.sections(live).len() > 1;
            let sounds = self.sounds(live).len();
            // Which of them: tracks, sections, sounds.
            let was = match choice {
                _ if choice.each_track => TRACKS,
                _ if choice.each_sound && sounds > 0 => SOUNDS,
                _ if choice.each_section && some => SECTIONS,
                _ => MIX,
            };
            let mut now = was;
            pick(
                ui,
                &mut now,
                MIX,
                "The mix",
                "One file, as you hear it",
            );
            pick(
                ui,
                &mut now,
                TRACKS,
                "A file from each track",
                "Every track and bus by itself, after its fader and effects and without the \
                 master's. Together they are the mix, for going on with in another program",
            );
            ui.add_enabled_ui(some, |ui| {
                ui.selectable_value(&mut now, SECTIONS, "A file from each section")
                    .on_hover_text(
                        "The mix, cut where the sections of the song begin: the songs of a \
                         record, say. Played in a row they have no gap between them",
                    )
                    .on_disabled_hover_text("There is only one section there: each begins at a marker");
            });
            ui.add_enabled_ui(sounds > 0, |ui| {
                ui.selectable_value(&mut now, SOUNDS, "A file from each sound")
                    .on_hover_text(
                        "Every clip that stands by itself, with the clip's name and as the mix has \
                         it: short sounds for a game or a film, say. Clips that overlap, on any \
                         track, are one sound. Of several with one name each has a number",
                    )
                    .on_disabled_hover_text("There are no clips there");
            });
            if now != was {
                (choice.each_track, choice.each_section, choice.each_sound) = now;
            }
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
                (Part::Clips, "The selected clips", "No clip is selected"),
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
                    Kind::Mp3,
                    "MP3",
                    "Small, and played by everything there is. Something is lost, though \
                     little of it can be heard",
                );
                pick(
                    ui,
                    kind,
                    Kind::Opus,
                    "Opus",
                    "Small, for the web. Better than an MP3 of the same size, and not played \
                     by everything",
                );
            });
            // What is not to be had for now is not forgotten.
            if now != choice.kind_now() {
                choice.kind = now;
            }
        });
        match choice.kind_now() {
            kind @ (Kind::Mp3 | Kind::Opus) => row(ui, "Quality", |ui| {
                let sizes = if kind == Kind::Mp3 { MP3 } else { OPUS };
                let was = nearest(sizes, choice.kbps);
                let mut now = was;
                for (kbps, tip) in sizes {
                    pick(ui, &mut now, kbps, &format!("{kbps} kbit/s"), tip);
                }
                if now != was {
                    choice.kbps = now;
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
        let sounds = match choice.each_sound && !choice.each_track {
            true => self.sounds(live),
            false => Vec::new(),
        };
        let mut cuts = match choice.each_section && !choice.each_track && sounds.is_empty() {
            true => self.sections(live),
            false => Vec::new(),
        };
        if cuts.len() == 1 {
            cuts.clear();
        }
        let apart = !sounds.is_empty();
        let several = apart || !cuts.is_empty();
        // What only the mix can be given.
        ui.add_enabled_ui(!choice.each_track, |ui| {
            row(ui, "Rate", |ui| match choice.kind_now() {
                Kind::Opus => {
                    ui.label(RichText::new("48 kHz, as every Opus").color(theme::text_dim()));
                }
                _ => {
                    let format = choice.format();
                    let there = |rate: u32| format.rate(rate) == rate;
                    let mut now = choice.rate.filter(|r| there(*r));
                    let was = now;
                    let own = match there(live.rate) {
                        true => format!("{} kHz, the project's", khz(live.rate)),
                        false => format!("{} kHz", khz(format.rate(live.rate))),
                    };
                    let tip = match there(live.rate) {
                        true => "Nothing is resampled",
                        false => "The nearest to the project's that there is",
                    };
                    let own_rate = format.rate(live.rate);
                    pick(ui, &mut now, None, &own, tip);
                    for rate in [44_100, 48_000, 96_000] {
                        if rate != own_rate && there(rate) {
                            let name = format!("{} kHz", khz(rate));
                            pick(ui, &mut now, Some(rate), &name, "");
                        }
                    }
                    if now != was {
                        choice.rate = now;
                    }
                }
            });
            row(ui, "Channels", |ui| {
                let some = choice.kind_now() != Kind::Mp3;
                let was = choice.mono && some;
                let mut now = was;
                pick(ui, &mut now, false, "Stereo", "");
                ui.add_enabled_ui(some, |ui| {
                    ui.selectable_value(&mut now, true, "Mono")
                        .on_hover_text(
                            "Both sides in one channel, in half the room: for sounds that a game \
                             puts somewhere itself, and for speech",
                        )
                        .on_disabled_hover_text("An MP3 from here is always stereo");
                });
                if now != was {
                    choice.mono = now;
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
                    self.part == Part::Song || apart,
                    egui::Checkbox::new(&mut choice.ring_out, "Let the end ring out"),
                )
                .on_hover_text(match apart {
                    false => "Go on after the last note until echoes and reverb have died away",
                    true => {
                        "Each file is as long as its sound is heard: on after its clips until \
                         echoes and reverb have died away or the next sound begins, and no longer \
                         where a clip ends in silence"
                    }
                })
                .on_disabled_hover_text(
                    "Only at the end of the song: after a part of it, more comes",
                );
                let some = several && choice.loud != Loud::AsItIs;
                ui.add_enabled(some, egui::Checkbox::new(&mut choice.loud_each, "Each file that loud by itself"))
                    .on_hover_text(
                        "Every file is turned up or down by as much as it needs. Otherwise all are by \
                         the same, and one that is quieter than the others stays so",
                    )
                    .on_disabled_hover_text("For several files of the mix, and a loudness they are to have");
            });
        });
        ui.separator();
        let several = choice.each_track || several;
        ui.add_enabled_ui(!several, |ui| match several {
            false => {
                let mut title = self.title.clone().unwrap_or_else(|| live.name.into());
                if say(ui, "Title", &mut title) {
                    self.title = (title != live.name).then_some(title);
                }
            }
            true => {
                let of = match choice.each_track {
                    true => "track",
                    false if apart => "sound",
                    false => "section",
                };
                say(ui, "Title", &mut format!("the name of each {of}"));
            }
        });
        say(ui, "Artist", &mut choice.artist);
        say(ui, "Album", &mut choice.album);
        say(ui, "Year", &mut choice.year);
        ui.add_enabled_ui(choice.kind_now() != Kind::Wav, |ui| {
            row(ui, "Cover", |ui| {
                let name = (choice.cover.as_deref().and_then(|p| p.file_name()))
                    .map_or("Choose…".into(), |n| n.to_string_lossy().into_owned());
                let pick = egui::Button::new(name).truncate();
                let pick = ui.add_sized([210.0, 20.0], pick);
                if pick
                    .on_hover_text("A JPEG or a PNG that goes into the file, for whatever plays it to show")
                    .on_disabled_hover_text("A WAV has no place for a picture")
                    .clicked()
                {
                    asked = Asked::Cover;
                }
                if choice.cover.is_some() && ui.small_button("×").on_hover_text("No cover").clicked() {
                    choice.cover = None;
                }
            });
        });
        row(ui, "", |ui| {
            let some = !several && choice.kind_now() != Kind::Wav && self.sections(live).len() > 1;
            ui.add_enabled(some, egui::Checkbox::new(&mut choice.chapters, "The sections are its chapters"))
                .on_hover_text("A player that knows of chapters lists them by name and goes from one to the next")
                .on_disabled_hover_text(
                    "For a mix with more than one section, in one file that is not a WAV",
                );
        });
        ui.separator();

        if before != (choice.clone(), self.part, self.title.clone()) {
            self.came = None;
        }
        let stretch = self.stretch(live, self.part);
        if let Some(came) = &self.came {
            report(ui, came, choice);
        } else if let Some((from, until)) = stretch {
            let tempo = &live.doc.tempo;
            let at = |t| tempo.ticks_to_samples(t, live.rate) as f64 / f64::from(live.rate);
            let seconds = match apart {
                true => sounds.iter().map(|s| at(s.until) - at(s.from)).sum(),
                false => at(until) - at(from),
            };
            let rate = choice
                .rate
                .filter(|_| !choice.each_track)
                .unwrap_or(live.rate);
            let rate = choice.format().rate(rate);
            let tracks = if choice.each_track { live.doc.tracks.len() } else { 1 };
            let bytes = seconds * choice.format().bits_a_second(rate) / 8.0 * tracks as f64;
            // What is packed for listening is as large in one channel.
            let halved = choice.mono && !choice.each_track && matches!(choice.kind_now(), Kind::Wav | Kind::Flac);
            let bytes = if halved { bytes / 2.0 } else { bytes };
            let many = match several {
                true => match tracks.max(cuts.len()).max(sounds.len()) {
                    1 => "1 file, ".into(),
                    n => format!("{n} files, "),
                },
                false => String::new(),
            };
            let said = format!("{} long, {many}about {}", clock(seconds), size(bytes));
            ui.label(RichText::new(said).color(theme::text_dim()));
        } else {
            ui.label(RichText::new("The song is empty").color(theme::text_dim()));
        }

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
                let cover = (choice.cover.as_deref())
                    .filter(|_| choice.kind_now() != Kind::Wav)
                    .map(|path| Cover::read(path).map(Arc::new))
                    .transpose();
                if let Err(why) = &cover {
                    self.came = Some(Err(why.clone()));
                } else if let Some(stretch) = stretch {
                    // No more than there are sounds in is rendered.
                    let of = |s: &[OneSound]| Some((s.first()?.from, s.iter().map(|s| s.until).max()?));
                    let (from, until) = of(&sounds).unwrap_or(stretch);
                    asked = Asked::Export(Export {
                        from,
                        until,
                        to: Default::default(),
                        each_track: choice.each_track,
                        sections: cuts.clone(),
                        sounds: sounds.clone(),
                        format: choice.format(),
                        rate: choice.rate.filter(|_| !choice.each_track),
                        level: match choice.each_track {
                            true => HowLoud::AsItIs,
                            false => choice.loud.how(),
                        },
                        level_each: choice.loud_each,
                        mono: choice.mono && !choice.each_track,
                        ring_out: choice.ring_out && (self.part == Part::Song || apart),
                        about: About {
                            title: self.title.clone().unwrap_or_else(|| live.name.into()),
                            artist: choice.artist.clone(),
                            album: choice.album.clone(),
                            year: choice.year.clone(),
                            number: None,
                            cover: cover.ok().flatten(),
                            chapters: self.chapters(live, choice, !several),
                        },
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

fn report(ui: &mut Ui, came: &Result<Exported, String>, choice: &Choice) {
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
    if !made.each.is_empty() {
        each(ui, &made.each);
    }
    let warn = |ui: &mut Ui, text: &str| {
        let colour: Color32 = theme::meter_hot();
        ui.add(egui::Label::new(RichText::new(text).color(colour)).wrap());
    };
    if made.held_back {
        let whose = match made.each.iter().filter(|m| m.held_back).count() {
            n if choice.loud_each && n > 0 => format!("The peaks of {n} of them kept those from getting"),
            _ => "Its peaks kept it from getting".into(),
        };
        warn(ui, &format!("{whose} as loud as you asked. A limiter on the master makes room."));
    } else if peak > 0.0 && choice.format() != SoundFormat::WavFloat {
        warn(ui, "It went over full scale and is cut off there. Turn the master down, or choose a loudness.");
    }
}

/// How loud each of several came out, to see whether they sit together.
fn each(ui: &mut Ui, all: &[Measured]) {
    egui::ScrollArea::vertical().max_height(190.0).show(ui, |ui| {
        egui::Grid::new("exported-each").num_columns(4).spacing([14.0, 3.0]).show(ui, |ui| {
            for name in ["", "Long", "LUFS", "Peak"] {
                ui.label(RichText::new(name).color(theme::text_dim()).small());
            }
            ui.end_row();
            for (n, m) in (1..).zip(all) {
                let size = egui::vec2(190.0, 16.0);
                ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.set_min_width(size.x);
                    ui.add(egui::Label::new(format!("{n}  {}", m.name)).truncate());
                });
                // A door or a footstep is not told in whole seconds.
                ui.label(if m.seconds < 10.0 { format!("{:.2} s", m.seconds) } else { clock(m.seconds) });
                ui.label(if m.loud > -69.0 { tenth(m.loud) } else { "–".into() });
                ui.label(tenth(m.peak));
                ui.end_row();
            }
        });
    });
}

/// A name, and room to write what it is after it. Whether something was written.
fn say(ui: &mut Ui, name: &str, what: &mut String) -> bool {
    let said = ui.horizontal(|ui| {
        let from = ui.cursor().left();
        let label = ui.label(RichText::new(name).color(theme::text_dim()));
        let gap = ui.spacing().item_spacing.x;
        ui.add_space((from + 70.0 + gap - ui.cursor().left()).max(0.0));
        let field = egui::TextEdit::singleline(what).desired_width(250.0);
        ui.add(field).labelled_by(label.id).changed()
    });
    said.inner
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
