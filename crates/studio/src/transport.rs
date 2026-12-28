//! **The transport bar** — the strip along the top: where the song is, how it
//! goes, and how it is recorded. What the window shows is chosen where it opens:
//! [`crate::foot`] and [`crate::sidebar_tabs`].
//!
//! Stock egui widgets throughout: there is nothing domain-specific about a
//! toggle button, and a hand-drawn one has to reinvent hover, focus, keyboard
//! activation and AccessKit.
//!
//! The clock, the tempo and the grid readouts are *buttons that run actions*,
//! not text fields. Clicking the clock runs `transport.go-to-bar`, which asks
//! for its own parameter through the palette's prompt — so the menu, the
//! shortcut and the click all end up in the same place.

use egui::{Align, Id, Layout, RichText, Ui, UiBuilder};

use applause_edit::action::Value;
use applause_edit::{Looping, Snap};
use applause_model::document::Document;
use applause_model::prefs::{OnStop, Passes, PrefsCommand, SessionPrefs, METRONOME_DB};
use applause_model::transport::{Transient, TransientCommand};
use applause_time::MusicalTime;

use crate::intent::Intent;
use crate::tempo_drag;
use crate::theme;

/// Everything the bar reads. The health numbers are shown *always*, not behind
/// a debug flag: an xrun the user cannot see is one they report as "it
/// glitched sometimes".
pub struct Bar<'a> {
    pub doc: &'a Document,
    pub transient: &'a Transient,
    pub prefs: &'a SessionPrefs,
    /// The *live* grid, not the saved one: the readout has to show what the
    /// canvas is actually snapping to, including a momentary bypass.
    pub snap: Snap,
    /// The loop's client-side state: the mode it is in, and what it would come
    /// back to. Not in the document, which is why it arrives beside it.
    pub looping: Looping,
    /// What `q` rounds to. See [`applause_model::prefs::SessionPrefs::quantize`]
    /// for why this is not the same number as `snap`.
    pub quantize: MusicalTime,
    pub xruns: u64,
    pub dsp_load: f32,
    /// What a recording lost, if anything — see [`Lost`].
    pub lost: Lost,
    /// An armed input clipped during the take: what to say about it.
    pub clipped: Option<String>,
    /// Whether the arrangement scrolls to keep the playhead in frame.
    pub follow: bool,
    /// The open audio device, or `None`: "no device" and "a quiet mix" sound
    /// the same, and should not look the same.
    pub audio: Option<Audio>,
}

/// The device readout: what fits on the bar, and what the tooltip says.
pub struct Audio {
    pub chip: String,
    pub detail: String,
}

/// What a recording lost on the way out of the audio thread.
///
/// Every one of these means the audio thread had something to hand over and
/// nowhere to put it, because **the session stopped asking**: the rings are
/// finite, and an app that is not drawing is not polling (a Wayland surface
/// nobody can see gets no frames — see [`crate::backend`]).
///
/// So it goes on the bar, by the xruns: a hole in a recording that the program
/// knows about is one the user should hear about now, not find later.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lost {
    /// Frames of audio the capture ring refused.
    pub frames: u64,
    /// Captured MIDI events the ring refused — notes and wheels alike.
    pub events: u64,
    /// Whole takes whose metadata never arrived. A lost recording.
    pub takes: u64,
}

impl Lost {
    /// Read it off the engine's health: the counters that mean a recording
    /// lost something.
    pub fn of(h: &applause_session::Health) -> Self {
        Self {
            frames: h.capture_dropped,
            events: h.events_dropped,
            takes: h.takes_lost,
        }
    }

    fn any(self) -> bool {
        self.frames > 0 || self.events > 0 || self.takes > 0
    }

    /// The short form for the bar: the worst thing that happened, counted.
    fn chip(self) -> String {
        match self {
            Lost { takes: t, .. } if t > 0 => format!("{t} take{} lost", plural(t)),
            Lost { frames: f, .. } if f > 0 => format!("{f} frame{} lost", plural(f)),
            Lost { events: e, .. } => format!("{e} event{} lost", plural(e)),
        }
    }

    /// The long form, which says what happened — the number alone reads like
    /// a glitch.
    fn detail(self) -> String {
        format!(
            "The recording is incomplete: {} frames of audio, {} MIDI events and \
             {} whole takes never reached the project, because the window was not \
             being drawn for long enough to collect them.",
            self.frames, self.events, self.takes
        )
    }
}

fn plural(n: u64) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

impl Bar<'_> {
    /// What changes what is heard without a trace of it in the arrangement:
    /// each is said here while it is on, whether or not the mixer is open, and
    /// a click turns it off.
    fn lit(&self) -> Vec<(&'static str, &'static str, &'static str)> {
        let solo = self.doc.tracks.iter().any(|t| t.solo);
        [
            (
                self.prefs.monitor_mute,
                "cut",
                "monitor.toggle-mute",
                "What you hear is cut, at the master strip. Click to hear it again",
            ),
            (
                self.prefs.monitor_dim,
                "dim",
                "monitor.toggle-dim",
                "What you hear is turned down, at the master strip. Click to turn it back up",
            ),
            (
                self.prefs.monitor_mono,
                "mono",
                "monitor.toggle-mono",
                "What you hear is folded to mono. Click for stereo",
            ),
            (
                solo,
                "solo",
                "track.clear-all-solos",
                "A track is soloed, so others may be silent. Click to clear every solo",
            ),
        ]
        .into_iter()
        .filter(|(on, ..)| *on)
        .map(|(_, label, verb, tip)| (label, verb, tip))
        .collect()
    }

    /// The loop's button, with its name or without: the glyph and the mode.
    /// ("Auto" is spelled out: no bundled font has a small-capital A.)
    fn loops(&self, named: bool) -> &'static str {
        match (self.looping.auto, named) {
            (true, _) => "🔁 auto",
            (false, true) => "🔁 Loop",
            (false, false) => "🔁",
        }
    }

    /// What the bar has room for besides what is always on it, the most wanted
    /// first. All of the rest is in the Transport and Edit menus and has keys.
    /// `readouts` are the clock, the tempo and the meter as they are drawn, and
    /// `time` the clock in minutes.
    fn room(&self, ui: &Ui, readouts: [RichText; 3], time: &str) -> Room {
        let w = |label: &str| button_w(ui, label);
        let line = 6.0 + ui.spacing().item_spacing.x;
        let snap = format!("Snap {}", self.snap.label());
        let glyphs = w(self.loops(false)) + w(METRONOME[0]) + w(FOLLOW[0]);
        let words = w(self.loops(true)) + w(METRONOME[1]) + w(FOLLOW[1]);
        let least = readouts.map(|text| button_w(ui, text)).iter().sum::<f32>();
        // The load comes and goes, and nothing else should with it.
        let ends = self.readouts_at(ui, 1.0);
        let mut spare = ui.available_width() - least - glyphs - w(&snap) - 3.0 * line - ends;
        let mut fits = |w: f32| {
            let fits = w <= spare;
            spare -= if fits { w } else { 0.0 };
            fits
        };
        Room {
            passes: fits(w(self.prefs.passes.name())),
            quantize: fits(w(&format!("Q {}", applause_edit::snap::label(self.quantize)))),
            count: fits(w("Count 2")),
            time: fits(button_w(ui, RichText::new(time).monospace())),
            words: fits(words - glyphs),
            panic: fits(w("Panic") + line),
        }
    }

    /// How wide the right-hand end of the bar is with a load of `load`: the
    /// soundcard and the load always, and the rest while there is something to
    /// say.
    fn readouts_at(&self, ui: &Ui, load: f32) -> f32 {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let space = ui.spacing().item_spacing.x;
        let pad = 2.0 * ui.spacing().button_padding.x;
        let width = |text: &str| {
            let text = ui.painter().layout_no_wrap(text.into(), font.clone(), theme::text());
            text.size().x + space
        };
        let chip = self.audio.as_ref().map_or("no audio", |a| &a.chip);
        // The load is written with blanks before it, which may lie under what
        // is to the left of them.
        let load = if load >= 0.995 { "100%" } else { "8%" };
        let mut w = width(chip) + pad + width(load) + 6.0 + space;
        if self.xruns > 0 {
            w += width(&format!("{} xrun", self.xruns));
        }
        if self.clipped.is_some() {
            w += width("input clipped") + pad;
        }
        if self.lost.any() {
            w += width(&self.lost.chip());
        }
        // The space after the last button before it is this one's too.
        w - space + self.lit().iter().map(|l| width(l.0) + pad).sum::<f32>()
    }

    /// The tempo where the playhead is: dragged up and down, or clicked and
    /// typed. A take that is running is filed by the tempo it was begun at, so
    /// until it ends there is nothing to take hold of.
    fn tempo(&self, ui: &mut Ui) -> Option<Intent> {
        let (map, playhead) = (&self.doc.tempo, self.transient.playhead);
        let bpm = map.bpm_at_tick(playhead);
        let shown = tempo_drag::held(ui, ui.next_auto_id()).unwrap_or(bpm);
        let recording = self.transient.recording && self.transient.playing;
        let text = RichText::new(format!("{shown:.2} bpm")).monospace();
        let button = egui::Button::new(text).sense(match recording {
            true => egui::Sense::click(),
            false => egui::Sense::click_and_drag(),
        });
        let resp = ui.add(button);
        let by = resp.drag_delta();
        let (change, _) = applause_edit::actions::tempo::segment(map, playhead);
        let at = MusicalTime::from_beats(change.start_beat);
        let (_, moved) = tempo_drag::drag(ui, &resp, at, change.bpm, by.x - by.y);
        let clicked = resp.clicked();
        match recording {
            true => resp.on_hover_text("Click to type the tempo"),
            // It is on its way to the next, so what there is to take hold of is
            // where it comes from.
            false if change.bpm != bpm => resp
                .on_hover_cursor(egui::CursorIcon::ResizeVertical)
                .on_hover_text(format!(
                    "On its way from {} bpm: drag up or down to change that, or click to type it",
                    applause_edit::action::tidy(change.bpm)
                )),
            false => resp
                .on_hover_cursor(egui::CursorIcon::ResizeVertical)
                .on_hover_text("Drag up or down for the tempo, with Shift finely. Click to type it."),
        };
        moved.or_else(|| clicked.then(|| Intent::act("tempo.set")))
    }

    pub fn show(self, ui: &mut Ui) -> Vec<Intent> {
        let mut out = Vec::new();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if ui.available_width() < TIGHT {
                tighten(ui);
            }

            // Rewind, and — on a right-click — what *stopping* does. Every DAW
            // picks a different answer, so it is a preference.
            let rewind = ui
                .button("⏮")
                .on_hover_text("Return to start\nRight-click: what stop does");
            if rewind.clicked() {
                out.push(Intent::Live(TransientCommand::Locate {
                    at: MusicalTime::ZERO,
                }));
            }
            rewind.context_menu(|ui| {
                ui.label(
                    RichText::new("On stop, the playhead")
                        .small()
                        .color(theme::text_dim()),
                );
                for (mode, label) in [
                    (OnStop::KeepGoing, "stays where it stopped"),
                    (OnStop::ReturnToPlayStart, "returns to where play began"),
                    (OnStop::ReturnToStart, "returns to the start"),
                ] {
                    if ui
                        .selectable_label(self.prefs.on_stop == mode, label)
                        .clicked()
                    {
                        out.push(Intent::Prefs(PrefsCommand::SetOnStop { mode }));
                        ui.close();
                    }
                }
            });
            let playing = self.transient.playing;
            let play = ui.button(if playing { "⏸" } else { "▶" });
            if play.on_hover_text("Play / Stop  (Space)").clicked() {
                out.push(Intent::act("transport.play-stop"));
            }
            let rec = ui.selectable_label(
                self.transient.recording,
                RichText::new("⏺").color(if self.transient.recording {
                    theme::arm_on()
                } else {
                    theme::text_dim()
                }),
            );
            if rec.on_hover_text("Arm recording").clicked() {
                out.push(Intent::act("transport.record"));
            }
            let at = self.transient.playhead;
            let clock = self.doc.tempo.bar_beat_at(at).to_string();
            let time = minutes(self.doc.tempo.seconds_at(at));
            let (numer, denom) = self.doc.tempo.time_sig_at_tick(at);
            let meter = format!("{numer}/{denom}");
            let mono = |text: &str| RichText::new(text).monospace();
            // What there is room for, worked out before any of it is drawn, so
            // that nothing is ever drawn over anything.
            let bpm = format!("{:.2} bpm", self.doc.tempo.bpm_at_tick(at));
            let room = self.room(ui, [mono(&clock).size(15.0), mono(&bpm), mono(&meter)], &time);
            if room.passes {
                out.extend(passes_menu(ui, self.prefs.passes));
            }

            ui.separator();

            // The clock reads bar|beat|tick, which is what a musician says out
            // loud; clicking it is how you go somewhere by number.
            if ui
                .button(mono(&clock).size(15.0))
                .on_hover_text("Go to bar…")
                .clicked()
            {
                out.push(Intent::act("transport.go-to-bar"));
            }
            if room.time {
                ui.label(mono(&time).color(theme::text_dim()))
                    .on_hover_text("Minutes and seconds from the start of the song");
            }

            out.extend(self.tempo(ui));
            if ui
                .button(mono(&meter))
                .on_hover_text("Set time signature…")
                .clicked()
            {
                out.push(Intent::act("tempo.set-time-signature"));
            }

            ui.separator();

            // The loop, and the mode it can be in. The glyph carries the mode
            // rather than a second button: an automatic loop is still a loop.
            let looping = ui
                .selectable_label(self.doc.loop_region.is_some(), self.loops(room.words))
                .on_hover_text(match self.looping.auto {
                    true => "Loop — the region follows the selection\nRight-click for options",
                    false => "Loop\nRight-click for options",
                });
            if looping.clicked() {
                out.push(Intent::act("transport.toggle-loop"));
            }
            looping.context_menu(|ui| {
                if ui
                    .selectable_label(self.looping.auto, "Automatic loop region")
                    .on_hover_text("The loop follows what is selected, until you move it by hand")
                    .clicked()
                {
                    out.push(Intent::act("transport.toggle-auto-loop"));
                    ui.close();
                }
                if ui
                    .add_enabled(
                        self.doc.loop_region.is_some(),
                        egui::Button::new("Clear loop"),
                    )
                    .clicked()
                {
                    out.push(Intent::act("transport.clear-loop"));
                    ui.close();
                }
            });
            let metronome = ui
                .selectable_label(self.prefs.metronome, METRONOME[usize::from(room.words)])
                .on_hover_text("Metronome\nRight-click: how loud");
            if metronome.clicked() {
                out.push(Intent::act("transport.toggle-metronome"));
            }
            metronome.context_menu(|ui| {
                out.extend(metronome_level(ui, self.prefs.metronome_db).map(Intent::Prefs));
            });
            if room.count {
                out.extend(count_in_menu(ui, self.prefs, self.quantize));
            }

            ui.separator();

            // Two numbers, two menus, because they are two different jobs:
            // where a drag lands, and what `q` rounds a note to.
            out.extend(grid_menu(
                ui,
                "Snap",
                self.snap.label(),
                self.snap.active(),
                self.snap.grid,
                "edit.set-snap",
                Some("edit.toggle-snap"),
                "Where a drag lands.  g / alt+g to cycle, ctrl+g to turn off",
            ));
            if room.quantize {
                out.extend(grid_menu(
                    ui,
                    "Q",
                    applause_edit::snap::label(self.quantize),
                    false,
                    self.quantize,
                    "edit.set-quantize",
                    None,
                    &crate::abbrev::QUANTIZE.with("A separate size from the grid"),
                ));
            }
            if ui
                .selectable_label(self.follow, FOLLOW[usize::from(room.words)])
                .on_hover_text("Follow playhead")
                .clicked()
            {
                out.push(Intent::act("view.toggle-follow"));
            }
            if room.panic {
                ui.separator();
                let panic = ui.button("Panic");
                if panic.on_hover_text("Every note off, on every instrument").clicked() {
                    out.push(Intent::act("transport.panic"));
                }
            }

            // Health on the right, where it is visible without being in the
            // way. An xrun count is only useful if it is *always* on screen.
            // An id of its own, so that these are the same buttons whatever
            // there was room for before them.
            let right = Layout::right_to_left(Align::Center);
            let right = UiBuilder::new().id(Id::new("health")).layout(right);
            ui.scope_builder(right, |ui| {
                let device = match &self.audio {
                    Some(a) => ui
                        .button(RichText::new(&a.chip).monospace().color(theme::text_dim()))
                        .on_hover_text(&a.detail),
                    None => ui
                        .button(RichText::new("no audio").monospace().color(theme::arm_on()))
                        .on_hover_text("No audio device is open — click to choose one"),
                };
                if device.clicked() {
                    out.push(Intent::act("audio.settings"));
                }
                ui.separator();

                let load = RichText::new(format!("{:>3.0}%", self.dsp_load * 100.0)).monospace();
                ui.label(if self.dsp_load > 0.8 {
                    load.color(theme::meter_clip())
                } else {
                    load
                })
                .on_hover_text("DSP load: peak share of the callback budget");
                if self.xruns > 0 {
                    ui.label(
                        RichText::new(format!("{} xrun", self.xruns))
                            .monospace()
                            .color(theme::meter_clip()),
                    )
                    .on_hover_text("Callbacks that missed their deadline");
                }
                if let Some(why) = &self.clipped {
                    // Lit: the same red as a meter's clip light.
                    let face = RichText::new("input clipped").monospace().color(egui::Color32::BLACK);
                    let light = ui
                        .add(egui::Button::new(face).fill(theme::meter_clip()))
                        .on_hover_text(why);
                    if light.clicked() {
                        out.push(Intent::act("transport.clear-clip"));
                    }
                }
                if self.lost.any() {
                    ui.label(
                        RichText::new(self.lost.chip())
                            .monospace()
                            .color(theme::meter_clip()),
                    )
                    .on_hover_text(self.lost.detail());
                }
                for (label, verb, tip) in self.lit() {
                    let face = RichText::new(label).monospace().color(egui::Color32::BLACK);
                    let fill = match label {
                        "solo" => theme::solo_on(),
                        _ => theme::mute_on(),
                    };
                    let chip = ui.add(egui::Button::new(face).fill(fill)).on_hover_text(tip);
                    if chip.clicked() {
                        out.push(Intent::act(verb));
                    }
                }
            });
        });
        out
    }
}

/// One of the two grid readouts: a label that says the current size, and a menu
/// that sets it — chosen from a list rather than cycled through.
///
/// Every entry runs an ordinary registry action with its value already
/// captured (`Intent::Action(id, Some(value))`, which skips the prompt), so the
/// menu, the palette prompt and the keyboard all end up in the same resolver.
#[allow(clippy::too_many_arguments)]
fn grid_menu(
    ui: &mut Ui,
    name: &str,
    current: String,
    lit: bool,
    at: MusicalTime,
    set: &'static str,
    toggle: Option<&'static str>,
    tip: &str,
) -> Vec<Intent> {
    let mut out = Vec::new();
    // `from_button`, so the snap readout can be *selectable*: lit when
    // snapping is on.
    let button = egui::Button::selectable(lit, format!("{name} {current}"));
    egui::containers::menu::MenuButton::from_button(button)
        .ui(ui, |ui| {
            for size in sizes() {
                let label = applause_edit::snap::label(size);
                if ui.selectable_label(size == at, &label).clicked() {
                    out.push(Intent::Action(set.to_string(), Some(Value::Text(label))));
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Other…").clicked() {
                // No value, so the dispatcher opens the action's own prompt.
                out.push(Intent::act(set));
                ui.close();
            }
            if let Some(toggle) = toggle {
                if ui.selectable_label(lit, "Snapping on").clicked() {
                    out.push(Intent::act(toggle));
                    ui.close();
                }
            }
        })
        .0
        .on_hover_text(tip);
    out
}

/// The metronome's button and that of the view that follows the playhead,
/// without a name and with one.
const METRONOME: [&str; 2] = ["🎵", "🎵 Click"];
const FOLLOW: [&str; 2] = ["⇥", "⇥ Follow"];

/// What the bar has room for. See [`Bar::room`].
struct Room {
    passes: bool,
    quantize: bool,
    count: bool,
    time: bool,
    words: bool,
    panic: bool,
}

/// Minutes and seconds, to a tenth: `1:02.5`, or `1:01:02.5` past an hour.
fn minutes(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0 + 1e-6) as u64;
    let (s, tenth) = (tenths / 10, tenths % 10);
    match s / 3600 {
        0 => format!("{}:{:02}.{tenth}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}.{tenth}", s / 60 % 60, s % 60),
    }
}

/// A window narrower than this has no room for a bar with air in it.
const TIGHT: f32 = 1300.0;

pub(crate) fn tighten(ui: &mut Ui) {
    ui.spacing_mut().button_padding.x = 3.0;
    ui.spacing_mut().item_spacing.x = 2.0;
}

/// How much of the bar a button that says `label` takes, and the space after it.
pub(crate) fn button_w(ui: &Ui, label: impl Into<egui::WidgetText>) -> f32 {
    let wrap = Some(egui::TextWrapMode::Extend);
    let text = label.into().into_galley(ui, wrap, f32::INFINITY, egui::TextStyle::Button);
    text.size().x + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x
}

/// What a recording becomes that goes over what is there: a readout of it, lit
/// when it is not a take, and a menu that says what each of the three is.
fn passes_menu(ui: &mut Ui, passes: Passes) -> Vec<Intent> {
    let mut out = Vec::new();
    let button = egui::Button::selectable(passes != Passes::Takes, passes.name());
    let all = [
        (Passes::Takes, "transport.record-takes", "the last is heard; choose again later"),
        (Passes::Layers, "transport.record-layers", "everything sounds together"),
        (Passes::Replace, "transport.record-replace", "what you play over goes"),
    ];
    egui::containers::menu::MenuButton::from_button(button)
        .ui(ui, |ui| {
            for (p, id, what) in all {
                let row = format!("{} — {what}", p.name());
                if ui.selectable_label(passes == p, row).clicked() {
                    out.push(Intent::act(id));
                    ui.close();
                }
            }
        })
        .0
        .on_hover_text("What recording over something makes  (alt+r to cycle)");
    out
}

/// How loud the metronome and the count-in are: a slider that says so.
pub(crate) fn metronome_level(ui: &mut Ui, mut db: f32) -> Option<PrefsCommand> {
    let (least, most) = METRONOME_DB;
    let slider = egui::Slider::new(&mut db, least..=most)
        .suffix(" dB")
        .fixed_decimals(0)
        .text("Click level");
    (ui.add(slider).changed()).then_some(PrefsCommand::SetMetronomeLevel { db })
}

/// The count-in: a readout of how many bars a recording pass clicks before it
/// rolls, lit when it will, and a menu that sets it, and whether what is played
/// then goes on the grid.
fn count_in_menu(ui: &mut Ui, prefs: &SessionPrefs, grid: MusicalTime) -> Vec<Intent> {
    let bars = prefs.count_in_bars;
    let mut out = Vec::new();
    let label = match bars {
        0 => "Count".to_string(),
        n => format!("Count {n}"),
    };
    let button = egui::Button::selectable(bars > 0, label);
    egui::containers::menu::MenuButton::from_button(button)
        .ui(ui, |ui| {
            for (n, label) in [(0, "Off"), (1, "1 bar"), (2, "2 bars"), (4, "4 bars")] {
                if ui.selectable_label(bars == n, label).clicked() {
                    out.push(Intent::act_with(
                        "transport.set-count-in",
                        Value::Number(f64::from(n)),
                    ));
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Other…").clicked() {
                out.push(Intent::act("transport.set-count-in"));
                ui.close();
            }
            ui.separator();
            let to = format!("Quantize as recorded, to {}", applause_edit::snap::label(grid));
            if ui.selectable_label(prefs.quantize_recorded, to).clicked() {
                out.push(Intent::act("transport.quantize-recorded"));
                ui.close();
            }
        })
        .0
        .on_hover_text("Bars of click before a recording pass rolls");
    out
}

/// The sizes both menus offer: the cycle `g` walks, plus the triplets, which
/// are exact at 1920 PPQN.
fn sizes() -> Vec<MusicalTime> {
    let mut out = applause_edit::snap::CYCLE.to_vec();
    out.extend([
        MusicalTime::triplet(4),
        MusicalTime::triplet(8),
        MusicalTime::triplet(16),
    ]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn health() -> applause_session::Health {
        applause_session::Health::default()
    }

    /// Nothing lost says nothing at all.
    #[test]
    fn a_recording_that_lost_nothing_is_silent() {
        assert!(!Lost::of(&health()).any());
    }

    #[test]
    fn each_counter_is_read_off_the_one_that_means_it() {
        let h = applause_session::Health {
            capture_dropped: 3,
            events_dropped: 5,
            takes_lost: 7,
            xruns: 11,
            ..health()
        };
        assert_eq!(
            Lost::of(&h),
            Lost {
                frames: 3,
                events: 5,
                takes: 7
            }
        );
        assert!(Lost::of(&h).any());
    }

    /// A whole take outranks a hole in one, which outranks a missing note: the
    /// bar shows the worst, and the tooltip says all three.
    #[test]
    fn the_chip_names_the_worst_of_it() {
        let lost = Lost {
            frames: 2,
            events: 4,
            takes: 1,
        };
        assert_eq!(lost.chip(), "1 take lost");
        assert_eq!(Lost { takes: 0, ..lost }.chip(), "2 frames lost");
        assert_eq!(
            Lost {
                takes: 0,
                frames: 0,
                ..lost
            }
            .chip(),
            "4 events lost"
        );
        let detail = lost.detail();
        for n in ["2 frames", "4 MIDI events", "1 whole take"] {
            assert!(detail.contains(n), "the tooltip does not say {n}: {detail}");
        }
    }

    #[test]
    fn the_time_is_in_minutes_and_past_an_hour_in_hours() {
        assert_eq!(minutes(0.0), "0:00.0");
        assert_eq!(minutes(62.55), "1:02.5");
        assert_eq!(minutes(3662.0), "1:01:02.0");
        // What a tempo comes to is not cut a tenth short by a rounding.
        assert_eq!(minutes(0.3), "0:00.3");
    }

    #[test]
    fn one_of_anything_is_singular() {
        assert_eq!(
            Lost {
                frames: 1,
                ..Lost::default()
            }
            .chip(),
            "1 frame lost"
        );
        assert_eq!(
            Lost {
                events: 1,
                ..Lost::default()
            }
            .chip(),
            "1 event lost"
        );
    }
}
