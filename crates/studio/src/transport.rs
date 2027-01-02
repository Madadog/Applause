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
use applause_edit::Looping;
use applause_model::document::Document;
use applause_model::prefs::{OnStop, Passes, PrefsCommand, SessionPrefs, METRONOME_DB};
use applause_model::transport::{Transient, TransientCommand};
use applause_time::MusicalTime;

use crate::app::playing::Playing;
use crate::grids::{self, Shown};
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
    /// The timeline's grid as it is now, and not as it is saved.
    pub grid: Shown,
    /// The notes' grid, while there are notes on screen and no strip over them
    /// to say it.
    pub notes: Option<Shown>,
    /// The loop's client-side state: the mode it is in, and what it would come
    /// back to. Not in the document, which is why it arrives beside it.
    pub looping: Looping,
    pub xruns: u64,
    pub dsp_load: f32,
    /// What a recording lost, if anything — see [`Lost`].
    pub lost: Lost,
    /// An armed input clipped during the take: what to say about it.
    pub clipped: Option<String>,
    /// Whether the arrangement scrolls to keep the playhead in frame.
    pub follow: bool,
    /// The computer's keyboard as a piano, and what it would play: a track's
    /// name, or why nothing.
    pub playing: &'a mut Playing,
    pub plays: Result<String, &'static str>,
    /// What can be shown over and under the timeline's rows, while there is a
    /// timeline on screen.
    pub timeline: Option<Timeline>,
    /// The open audio device, or `None`: "no device" and "a quiet mix" sound
    /// the same, and should not look the same.
    pub audio: Option<Audio>,
}

/// The timeline's own end of the bar.
pub struct Timeline {
    /// Whether the knife is out.
    pub knife: bool,
    /// Whether a drag over the arrangement selects time.
    pub range: bool,
    /// What the **Show** menu ticks: a verb, what it is called, and whether it
    /// is on.
    pub show: Vec<(&'static str, &'static str, bool)>,
}

/// What a timeline can show, and its name in the **Show** menu.
pub const SHOWS: [(&str, &str); 10] = [
    ("view.toggle-sections", "Song sections"),
    ("view.toggle-timing", "Hits in recordings, to move them"),
    ("view.toggle-levels", "Volume lines of recordings, to draw them"),
    ("view.toggle-tempo", "Tempo"),
    ("view.toggle-harmony", "Chords and key"),
    ("view.toggle-overview", "Whole song along the foot"),
    ("view.toggle-takes", "Takes of the selected track"),
    ("view.toggle-automation", "Automation of the selected track"),
    ("view.toggle-inline", "Edit notes on the timeline"),
    ("view.toggle-seconds", "Timeline even in seconds"),
];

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
                self.prefs.monitor_reference && self.doc.tracks.iter().any(|t| t.reference),
                "reference",
                "reference.toggle",
                "You hear the reference and not the song. Click to hear the song",
            ),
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
            (true, true) => "🔁 Auto loop",
            (true, false) => "🔁 auto",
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
        let grid = format!("Grid {} ▾", self.grid.size());
        let all = |i: usize| w(self.loops(i == 1)) + w(METRONOME[i]) + w(FOLLOW[i]) + w(KEYS[i]) + w(RECORD[i]);
        let (glyphs, words) = (all(0), all(1));
        let least = readouts.map(|text| button_w(ui, text)).iter().sum::<f32>();
        // The load comes and goes, and nothing else should with it.
        let ends = self.readouts_at(ui, 1.0);
        let dsp = button_w(ui, RichText::new("DSP ").monospace());
        let mut spare = ui.available_width() - least - glyphs - w(&grid) - 3.0 * line - ends;
        let mut fits = |w: f32| {
            let fits = w <= spare;
            spare -= if fits { w } else { 0.0 };
            fits
        };
        Room {
            passes: fits(w(&format!("{} ▾", self.prefs.passes.name()))),
            notes: (self.notes).is_some_and(|notes| fits(w(&format!("Note grid {} ▾", notes.size())))),
            count: fits(w("Count-in off ▾")),
            time: fits(button_w(ui, RichText::new(time).monospace())),
            words: fits(words - glyphs + dsp),
            show: self.timeline.is_some() && fits(w("Show ▾")),
            knife: self.timeline.is_some() && fits(w(KNIFE)),
            tap: fits(w("Tap")),
            panic: fits(w("Panic") + line),
            range: self.timeline.is_some() && fits(w(RANGE)),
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
        let mut asked = None;
        resp.context_menu(|ui| {
            for (label, verb) in [
                ("Set Tempo…", "tempo.set"),
                ("Change It at the Playhead…", "tempo.add-segment-at-playhead"),
                ("Change It Gradually from the Playhead…", "tempo.add-ramp-at-playhead"),
            ] {
                if crate::offer::row_on(ui, label, verb) {
                    asked = Some(Intent::act(verb));
                }
            }
            ui.separator();
            for (label, verb) in [
                ("Show the Tempo Lane", "view.toggle-tempo"),
                ("Timeline Even in Seconds", "view.toggle-seconds"),
            ] {
                if crate::offer::tick(ui, label, verb) {
                    asked = Some(Intent::act(verb));
                }
            }
        });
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
        asked.or(moved).or_else(|| clicked.then(|| Intent::act("tempo.set")))
    }

    /// The letters played as notes, on or off; and with the other button, where
    /// on the keyboard they are and how loud.
    fn keys(&mut self, ui: &mut Ui, named: bool) -> Option<Intent> {
        let what = match &self.plays {
            Ok(name) => format!("Play {name} from the computer's keyboard"),
            Err(why) => format!("Play notes from the computer's keyboard. {why}"),
        };
        let tip = keyed(ui, &what, "view.toggle-keyboard")
            + "\nZ X C V B N M are the white notes, with S D G H J the black ones"
            + "\nQ W E R T Y U are the octave above, with 2 3 5 6 7"
            + "\n[ and ] move the octave, − and = play softer or louder"
            + "\nRight-click for both";
        let keys = switch(ui, self.playing.on, KEYS[usize::from(named)]).on_hover_text(tip);
        crate::a11y::toggle(&keys, "Play on the computer keyboard", self.playing.on);
        let playing = &mut *self.playing;
        let menu = egui::Popup::context_menu(&keys)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        menu.show(|ui| {
            let c = format!("The Z key is C{}", playing.octave);
            if let Some(by) = stepper(ui, &c, "octave", ["[", "]"]) {
                playing.shift(by);
            }
            let loud = format!("Velocity {}", playing.velocity);
            if let Some(by) = stepper(ui, &loud, "velocity", ["−", "="]) {
                playing.harder(by.into());
            }
        });
        keys.clicked().then(|| Intent::act("view.toggle-keyboard"))
    }

    pub fn show(mut self, ui: &mut Ui) -> Vec<Intent> {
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
                on_stop(ui, self.prefs, &mut out);
                ui.separator();
                out.extend(crate::looper::teach_row(ui, "Teach a Pad…", "transport.rewind"));
            });
            let playing = self.transient.playing;
            let play = ui.button(if playing { "⏸" } else { "▶" });
            let tip = keyed(ui, "Play or stop", "transport.play-stop");
            play.context_menu(|ui| {
                on_stop(ui, self.prefs, &mut out);
                ui.separator();
                if crate::offer::tick(ui, "Follow the Playhead", "view.toggle-follow") {
                    out.push(Intent::act("view.toggle-follow"));
                }
                ui.separator();
                out.extend(crate::looper::teach_row(ui, "Teach a Pad…", "transport.play-stop"));
            });
            if play.on_hover_text(tip + "\nRight-click: what stop does").clicked() {
                out.push(Intent::act("transport.play-stop"));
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
            // Everything about recording is in one place: the button, what a
            // pass makes, and what is heard before it.
            let on = self.transient.recording;
            let rec = record(ui, on, room.words);
            let tip = "Record on the armed tracks: from now if the song plays, or when it next does";
            rec.context_menu(|ui| {
                ui.menu_button("Recording Over Something Makes", |ui| {
                    out.extend(passes_rows(ui, self.prefs.passes));
                });
                ui.menu_button("Count-In", |ui| out.extend(count_in_rows(ui, self.prefs)));
                ui.separator();
                for (label, verb) in [
                    ("Punch In and Out Over the Selection or Loop", "transport.toggle-punch"),
                    ("Monitor Inputs While Armed", "audio.toggle-monitor"),
                    ("Keep On After a Take", "transport.keep-record-on"),
                ] {
                    if crate::offer::tick(ui, label, verb) {
                        out.push(Intent::act(verb));
                    }
                }
                ui.separator();
                for (label, verb) in [
                    ("Keep What Was Just Played", "transport.keep-played"),
                    ("All Inputs…", "audio.inputs"),
                ] {
                    if crate::offer::row_on(ui, label, verb) {
                        out.push(Intent::act(verb));
                    }
                }
                ui.separator();
                out.extend(crate::looper::teach_row(ui, "Teach a Pad…", "transport.record"));
            });
            let tip = keyed(ui, tip, "transport.record") + "\nRight-click: how";
            if rec.on_hover_text(tip).clicked() {
                out.push(Intent::act("transport.record"));
            }
            if room.passes {
                out.extend(passes_menu(ui, self.prefs.passes));
            }
            if room.count {
                out.extend(count_in_menu(ui, self.prefs));
            }

            ui.separator();

            // The clock reads bar|beat|tick, which is what a musician says out
            // loud; clicking it is how you go somewhere by number.
            let place = ui.button(mono(&clock).size(15.0));
            place.context_menu(|ui| {
                for (label, verb) in [
                    ("Go to Bar…", "transport.go-to-bar"),
                    ("Return to the Start", "transport.rewind"),
                    ("Go to the End", "transport.go-to-end"),
                ] {
                    if crate::offer::row(ui, label, verb) {
                        out.push(Intent::act(verb));
                    }
                }
                ui.separator();
                for (label, verb) in [
                    ("Follow the Playhead", "view.toggle-follow"),
                    ("Timeline Even in Seconds", "view.toggle-seconds"),
                ] {
                    if crate::offer::tick(ui, label, verb) {
                        out.push(Intent::act(verb));
                    }
                }
            });
            if place
                .on_hover_text("Where the playhead is: bar, beat and tick. Click to go to a bar")
                .clicked()
            {
                out.push(Intent::act("transport.go-to-bar"));
            }
            if room.time {
                ui.label(mono(&time).color(theme::text_dim()))
                    .on_hover_text("Minutes and seconds from the start of the song");
            }

            out.extend(self.tempo(ui));
            if room.tap {
                let tap = ui.button("Tap").on_hover_text(
                    "Click in time with the music, four times or more, for its tempo  (Shift+T)",
                );
                // Where the finger comes down, not where it is lifted.
                if tap.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
                    out.push(Intent::act("tempo.tap"));
                }
            }
            let meter = ui.button(mono(&meter));
            meter.context_menu(|ui| {
                let (label, verb) = ("Change It at the Playhead…", "tempo.add-time-signature-at-playhead");
                if crate::offer::row(ui, label, verb) {
                    out.push(Intent::act(verb));
                }
                ui.separator();
                if crate::offer::tick(ui, "Show the Tempo Lane", "view.toggle-tempo") {
                    out.push(Intent::act("view.toggle-tempo"));
                }
            });
            if meter
                .on_hover_text("Click to set the time signature")
                .clicked()
            {
                out.push(Intent::act("tempo.set-time-signature"));
            }

            ui.separator();

            // The loop, and the mode it can be in. The glyph carries the mode
            // rather than a second button: an automatic loop is still a loop.
            let what = match self.looping.auto {
                true => "Loop what is selected",
                false => "Loop the stretch marked on the ruler",
            };
            let tip = keyed(ui, what, "transport.toggle-loop") + "\nRight-click for options";
            let looping = switch(ui, self.doc.loop_region.is_some(), self.loops(room.words))
                .on_hover_text(tip);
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
            let tip = keyed(ui, "Metronome", "transport.toggle-metronome");
            let metronome = switch(ui, self.prefs.metronome, METRONOME[usize::from(room.words)])
                .on_hover_text(tip + "\nRight-click: how loud, and the count-in");
            if metronome.clicked() {
                out.push(Intent::act("transport.toggle-metronome"));
            }
            metronome.context_menu(|ui| {
                out.extend(metronome_level(ui, self.prefs.metronome_db).map(Intent::Prefs));
                ui.menu_button("Count-In", |ui| out.extend(count_in_rows(ui, self.prefs)));
            });

            ui.separator();

            out.extend(grids::button(ui, &self.grid));
            if let Some(notes) = self.notes.filter(|_| room.notes) {
                out.extend(grids::button(ui, &notes));
            }
            let tip = "The view keeps up with the playhead as the song plays";
            let tip = keyed(ui, tip, "view.toggle-follow");
            let follow = switch(ui, self.follow, FOLLOW[usize::from(room.words)]);
            if follow.on_hover_text(tip).clicked() {
                out.push(Intent::act("view.toggle-follow"));
            }
            if let Some(timeline) = &self.timeline {
                if room.knife {
                    let tip = "Click a clip to cut it in two";
                    let tip = keyed(ui, tip, "view.toggle-knife");
                    if switch(ui, timeline.knife, KNIFE).on_hover_text(tip).clicked() {
                        out.push(Intent::act("view.toggle-knife"));
                    }
                }
                if room.range {
                    let tip = "Drag over clips to select a stretch of time, to delete, copy or loop it. \
                               A click puts the playhead there";
                    let tip = keyed(ui, tip, "view.toggle-range");
                    if switch(ui, timeline.range, RANGE).on_hover_text(tip).clicked() {
                        out.push(Intent::act("view.toggle-range"));
                    }
                }
                if room.show {
                    out.extend(show_menu(ui, timeline));
                }
            }
            out.extend(self.keys(ui, room.words));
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
                device.context_menu(|ui| {
                    for (label, verb) in [
                        ("Audio Device…", "audio.settings"),
                        ("All Inputs…", "audio.inputs"),
                        ("Tuner", "audio.tuner"),
                        ("Preferences…", "audio.preferences"),
                    ] {
                        if crate::offer::row_on(ui, label, verb) {
                            out.push(Intent::act(verb));
                        }
                    }
                    ui.separator();
                    if crate::offer::tick(ui, "Monitor Inputs While Armed", "audio.toggle-monitor") {
                        out.push(Intent::act("audio.toggle-monitor"));
                    }
                });
                if device.clicked() {
                    out.push(Intent::act("audio.settings"));
                }
                ui.separator();

                let load = f64::from(self.dsp_load) * 100.0;
                let load = match room.words {
                    true => format!("DSP {load:.0}%"),
                    false => format!("{load:>3.0}%"),
                };
                let load = RichText::new(load).monospace();
                ui.label(if self.dsp_load > 0.8 {
                    load.color(theme::meter_clip())
                } else {
                    load
                })
                .on_hover_text(
                    "How hard the sound is to work out: the most of the time there is for it that \
                     was used. Past 100% it breaks up",
                );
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

/// The metronome's button and that of the view that follows the playhead,
/// without a name and with one.
const METRONOME: [&str; 2] = ["🎵", "🎵 Click"];
const FOLLOW: [&str; 2] = ["⇥", "⇥ Follow"];

const RECORD: [&str; 2] = ["⏺", "⏺ Record"];
const KNIFE: &str = "Knife";
const RANGE: &str = "Range";
const KEYS: [&str; 2] = ["⌨", "⌨ Keys"];

/// A button that is on or off. It has a frame while it is off too, so that it
/// is seen to be a button, and to be off.
pub(crate) fn switch(ui: &mut Ui, on: bool, label: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(egui::Button::selectable(on, label.into()).frame_when_inactive(true))
}

/// A setting with a button either side of it, and the key that does what each
/// does. The menu it is in stays open: one press is seldom enough.
fn stepper(ui: &mut Ui, says: &str, what: &str, keys: [&str; 2]) -> Option<i8> {
    ui.horizontal(|ui| {
        let less = ui.small_button("−").on_hover_text(format!("Lower {what}  ({})", keys[0]));
        let more = ui.small_button("+").on_hover_text(format!("Higher {what}  ({})", keys[1]));
        crate::a11y::button(&less, &format!("Lower {what}"));
        crate::a11y::button(&more, &format!("Higher {what}"));
        ui.label(says);
        match (less.clicked(), more.clicked()) {
            (true, _) => Some(-1),
            (_, true) => Some(1),
            _ => None,
        }
    })
    .inner
}

/// The record button: red whether or not it is on, and filled with it while it
/// is.
fn record(ui: &mut Ui, on: bool, named: bool) -> egui::Response {
    let button = match on {
        true => {
            let face = RichText::new(RECORD[usize::from(named)]).color(egui::Color32::BLACK);
            egui::Button::new(face).fill(theme::arm_on())
        }
        false => {
            let mut face = egui::text::LayoutJob::default();
            let font = egui::TextStyle::Button.resolve(ui.style());
            let ink = |color| egui::TextFormat::simple(font.clone(), color);
            face.append("⏺", 0.0, ink(theme::arm_on()));
            if named {
                face.append(" Record", 0.0, ink(theme::text()));
            }
            egui::Button::new(face)
        }
    };
    let resp = ui.add(button);
    crate::a11y::toggle(&resp, "Record", on);
    resp
}

/// What a button does, and the key that does it as well.
fn keyed(ui: &Ui, says: &str, verb: &str) -> String {
    match crate::offer::key_in(ui.ctx(), verb, applause_edit::Focus::Arrange) {
        Some(key) => format!("{says}  ({key})"),
        None => says.to_string(),
    }
}

/// The button of a menu that stays open while things in it are ticked: what is
/// shown is often chosen a few at a time.
pub(crate) fn staying(
    label: impl Into<egui::WidgetText>,
) -> egui::containers::menu::MenuButton<'static> {
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    egui::containers::menu::MenuButton::from_button(egui::Button::new(label.into())).config(config)
}

/// The same for a menu within a menu.
pub(crate) fn staying_under(
    label: impl Into<egui::WidgetText>,
) -> egui::containers::menu::SubMenuButton<'static> {
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let button = egui::Button::new(label.into()).right_text(egui::containers::menu::SubMenuButton::RIGHT_ARROW);
    egui::containers::menu::SubMenuButton::from_button(button).config(config)
}

/// What is shown over, under and in the timeline's rows, to tick.
fn show_menu(ui: &mut Ui, timeline: &Timeline) -> Vec<Intent> {
    let mut out = Vec::new();
    let (menu, _) = staying("Show ▾").ui(ui, |ui| {
        for (verb, name, on) in &timeline.show {
            let mut on = *on;
            let key = crate::offer::key_in(ui.ctx(), verb, applause_edit::Focus::Arrange);
            let name = match key {
                Some(key) => format!("{name}  ({key})"),
                None => name.to_string(),
            };
            if ui.checkbox(&mut on, name).clicked() {
                out.push(Intent::act(*verb));
            }
        }
    });
    crate::a11y::button(&menu, "Show on the timeline");
    menu.on_hover_text("What the timeline shows besides its tracks");
    out
}

/// What the bar has room for. See [`Bar::room`].
struct Room {
    passes: bool,
    notes: bool,
    count: bool,
    time: bool,
    words: bool,
    show: bool,
    knife: bool,
    range: bool,
    tap: bool,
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

/// The three things a recording over something can make, to choose from.
fn passes_rows(ui: &mut Ui, passes: Passes) -> Vec<Intent> {
    let mut out = Vec::new();
    let all = [
        (Passes::Takes, "transport.record-takes", "the last is heard; choose again later"),
        (Passes::Layers, "transport.record-layers", "everything sounds together"),
        (Passes::Replace, "transport.record-replace", "what you play over goes"),
    ];
    ui.label(RichText::new("Recording over something makes").color(theme::text_dim()));
    for (p, id, what) in all {
        let row = format!("{} — {what}", p.name());
        if ui.selectable_label(passes == p, row).clicked() {
            out.push(Intent::act(id));
            ui.close();
        }
    }
    out
}

/// What a recording becomes that goes over what is there: a readout of it, lit
/// when it is not a take, and a menu that says what each of the three is.
fn passes_menu(ui: &mut Ui, passes: Passes) -> Vec<Intent> {
    let mut out = Vec::new();
    let button = egui::Button::selectable(passes != Passes::Takes, format!("{} ▾", passes.name()))
        .frame_when_inactive(true);
    let resp = egui::containers::menu::MenuButton::from_button(button)
        .ui(ui, |ui| {
            out.extend(passes_rows(ui, passes));
        })
        .0;
    crate::a11y::button(&resp, passes.name());
    let tip = "What recording over something makes";
    let tip = keyed(ui, tip, "transport.cycle-passes");
    resp.on_hover_text(tip);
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

/// What stopping does with the playhead: every DAW picks a different answer, so it
/// is a preference.
fn on_stop(ui: &mut Ui, prefs: &SessionPrefs, out: &mut Vec<Intent>) {
    ui.label(RichText::new("On stop, the playhead").small().color(theme::text_dim()));
    for (mode, label) in [
        (OnStop::KeepGoing, "stays where it stopped"),
        (OnStop::ReturnToPlayStart, "returns to where play began"),
        (OnStop::ReturnToStart, "returns to the start"),
    ] {
        if ui.selectable_label(prefs.on_stop == mode, label).clicked() {
            out.push(Intent::Prefs(PrefsCommand::SetOnStop { mode }));
            ui.close();
        }
    }
}

/// How many bars are clicked before a recording, and whether what is played then
/// goes on the grid.
fn count_in_rows(ui: &mut Ui, prefs: &SessionPrefs) -> Vec<Intent> {
    let bars = prefs.count_in_bars;
    let mut out = Vec::new();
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
    // The size that is saved: how a take sounds is not the zoom's to say.
    let grid = applause_edit::snap::label(prefs.quantize);
    let to = format!("Quantize as recorded, to the note grid ({grid})");
    if ui.selectable_label(prefs.quantize_recorded, to).clicked() {
        out.push(Intent::act("transport.quantize-recorded"));
        ui.close();
    }
    out
}

/// The count-in: a readout of how many bars a recording pass clicks before it
/// rolls, lit when it will, and a menu that sets it, and whether what is played
/// then goes on the grid.
fn count_in_menu(ui: &mut Ui, prefs: &SessionPrefs) -> Vec<Intent> {
    let bars = prefs.count_in_bars;
    let mut out = Vec::new();
    let label = match bars {
        0 => "Count-in off".to_string(),
        n => format!("Count-in {n}"),
    };
    let button = egui::Button::selectable(bars > 0, format!("{label} ▾")).frame_when_inactive(true);
    let resp = egui::containers::menu::MenuButton::from_button(button)
        .ui(ui, |ui| {
            out.extend(count_in_rows(ui, prefs));
        })
        .0;
    crate::a11y::button(&resp, label);
    resp.on_hover_text("Bars of click before a recording begins");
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
