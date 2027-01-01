//! **The audio device** — the dialog that decides whether this program makes a
//! sound at all.
//!
//! A session with no device still renders offline, which is how
//! `applause-cli` and every test in this crate work; this dialog is what gets
//! sound out of the speakers.
//!
//! # Why the frontend opens the device, and not an action
//!
//! Opening a device is not an edit: nothing to undo, nothing to save, no
//! document event, and a second client watching this project must not have
//! its soundcard changed. So it goes straight to the session rather than
//! through `applause-edit`. Only the verb that opens this window
//! (`audio.settings`) is in the registry.
//!
//! # The lists are cached, and a fixture never asks for them
//!
//! Enumerating devices walks ALSA/JACK through cpal, which takes real time and
//! — under JACK — starts a server if none is running. So a default [`Settings`]
//! never looks, [`Settings::live`] does, and only the binary asks for a live
//! one: a headless test that opens this window sees an empty list.
//!
//! # What is on screen is the answer, not the question
//!
//! A [`DeviceRequest`] is a wish. The session reconfigures *itself* to whatever
//! the hardware turned out to do — ask for 48 k on a device that only does 44.1
//! and the whole session moves to 44.1 — so the dialog shows the open
//! [`Device`] above the controls, and the controls stay the request.

use egui::{ComboBox, RichText, Ui};

use applause_model::ids::TrackId;
use applause_model::track::{Track, TrackKind};
use applause_model::List;
use applause_session::{Device, DeviceRequest, InputRequest, Monitoring, Printed, RecordPlan};

use crate::intent::Intent;
use crate::theme;
pub use applause_session::outside::same_port;

/// Sample rates offered by name. Not every rate a device can do — a device that
/// wants something else is asked for `None` and reports what it chose.
const RATES: [u32; 5] = [44_100, 48_000, 88_200, 96_000, 192_000];

/// Buffer sizes offered by name, in frames: powers of two, as every
/// interface's own control panel offers.
const PERIODS: [u32; 6] = [64, 128, 256, 512, 1024, 2048];

/// What the dialog asked the app to do this frame. Data rather than a call, so
/// the app stays the one path to the session (see [`crate::intent`]).
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Asked {
    /// Open this. Carries the whole request, because a device change is one
    /// call — output, input, rate and period are resolved together or the
    /// session is reconfigured twice.
    pub open: Option<DeviceRequest>,
    /// Stop the audio. The project is untouched.
    pub close: bool,
    /// Record from these device input channels, zero-based — the default for
    /// every armed track.
    pub inputs: Option<Vec<u32>>,
    /// Tracks whose own input changed this frame: `None` puts one back on the
    /// default.
    pub track_inputs: Vec<(TrackId, Option<Vec<u32>>)>,
    /// Tracks that said for themselves when their input is heard: `None`
    /// goes back to what every track does.
    pub track_monitor: Vec<(TrackId, Option<Monitoring>)>,
    /// Monitor armed tracks' inputs through the strip.
    pub monitor: Option<bool>,
    /// Show every input and its level.
    pub all_inputs: bool,
    /// Keep this many seconds of what comes in.
    pub remember: Option<f32>,
    /// Have this many processor cores work on the sound, or as many as suit the machine.
    pub cores: Option<Option<usize>>,
    /// MIDI input ports ticked (`true`: open it, and open it at every launch
    /// from now on) or unticked (`false`: close it, and stop).
    pub midi: Vec<(String, bool)>,
    /// The same of those with a keyboard on them that bends every note by itself.
    pub mpe: Vec<(String, bool)>,
    /// The same of ports to send the clock to.
    pub clocks: Vec<(String, bool)>,
    /// The same of boxes with motor faders, to mix with.
    pub mixers: Vec<(String, bool)>,
    /// What was asked of the recording delay.
    pub delay: Vec<crate::delay::Ask>,
}

/// What the dialog is drawn *against*: the hardware as it is right now.
pub struct Live<'a> {
    pub device: Option<&'a Device>,
    pub monitor: bool,
    /// The audio tracks, in order, with their names. Audio only: a MIDI track
    /// has no input channels to choose.
    pub tracks: &'a [(TrackId, String)],
    /// What each track records from now — the default and the exceptions.
    pub plan: &'a RecordPlan,
    /// The same for the pickers, with the sockets' names and levels.
    pub inputs: Inputs<'a>,
    /// How many seconds of what comes in were asked to be kept, and how many
    /// there is room for.
    pub remember: (f32, f32),
    /// How many processor cores were asked to work on the sound.
    pub cores: Option<usize>,
    /// Every MIDI input port open now.
    pub midi_open: &'a [String],
    /// The ports this machine opens at launch — the ones ticked here.
    /// Remembered even while unplugged, so they show here to untick.
    pub midi_default: &'a [String],
    /// Those that were said to have a keyboard on them that bends every note by itself,
    /// and the open ones that say so themselves.
    pub midi_mpe: &'a [String],
    pub midi_says_mpe: &'a [String],
    /// The ports there are to send to, and those that are sent the clock.
    pub midi_outs: &'a [String],
    pub midi_clocks: &'a [String],
    /// The boxes with motor faders, from the left, and whether each is there.
    pub mixers: &'a [(String, bool)],
    /// Live MIDI messages the engine has decoded, ever: tells "the port is
    /// open and the keyboard is asleep" from "no port is open".
    pub midi_seen: u64,
    /// The name of the track a keyboard is playing right now, as the session
    /// decides it ([`Session::midi_plays`](applause_session::Session::midi_plays)).
    pub midi_plays: Option<&'a str>,
    /// Whether it does because its instrument's window was pressed last.
    pub midi_in_hand: bool,
    /// Whether that track has the keyboard because it is **armed** rather than
    /// selected. An armed track keeps the keyboard when the selection moves.
    pub midi_armed: bool,
    /// How late a recording arrives.
    pub delay: crate::delay::Delay,
}

/// The dialog: whether it is on screen, the request being edited, and the
/// device lists it has looked up.
pub struct Settings {
    /// The app opens it (`audio.settings`); the window's close button and Esc
    /// shut it.
    pub open: bool,
    outputs: Vec<String>,
    inputs: Vec<(String, u16)>,
    /// Public for a test, which has keyboards of its own.
    pub midi: Vec<String>,
    /// Whether the lists above have been looked up. Sealed for a fixture — see
    /// the module docs.
    listed: bool,
    /// The request being edited, which starts as whatever the session last
    /// asked for.
    draft: DeviceRequest,
    /// The first device channel an armed track records from, **1-based** as on
    /// an interface's front panel (the plan is 0-based).
    channel: u32,
    stereo: bool,
}

/// Sealed: a default [`Settings`] never enumerates a device, so no test can
/// start a JACK server by accident. Only the binary unseals it, through
/// [`App::enable_audio`](crate::app::App::enable_audio).
impl Default for Settings {
    fn default() -> Self {
        Self {
            open: false,
            outputs: Vec::new(),
            inputs: Vec::new(),
            midi: Vec::new(),
            listed: true,
            draft: DeviceRequest::default(),
            channel: 1,
            stereo: false,
        }
    }
}

/// What one track's input choice is called: `1`, `1–2` for a pair, and `1+5`
/// for two sockets that are not side by side. One-based on screen; the model
/// underneath is zero-based.
pub fn channel_label(channels: &[u32]) -> String {
    match channels {
        [] => "—".to_string(),
        [one] => format!("{}", one + 1),
        [a, b] if *b != a + 1 => format!("{}+{}", a + 1, b + 1),
        [first, .., last] => format!("{}–{}", first + 1, last + 1),
    }
}

/// The inputs a device `width` channels wide can offer a track: every single
/// channel, then every adjacent pair.
fn choices(width: usize) -> Vec<Vec<u32>> {
    let mut out: Vec<Vec<u32>> = (0..width as u32).map(|c| vec![c]).collect();
    out.extend((0..width.saturating_sub(1) as u32).map(|c| vec![c, c + 1]));
    out
}

/// What a track's input picker is drawn against: where every track records
/// from now, and how many channels the open input stream has.
///
/// **One menu, wherever it is opened** — the mixer strip, the inspector, a
/// track's right-click menu and the Audio Device dialog all draw
/// [`Inputs::menu`], so they cannot disagree about what a track may record
/// from.
#[derive(Clone, Copy)]
pub struct Inputs<'a> {
    pub plan: &'a RecordPlan,
    /// The open input stream's width — 0 with no device, or no input.
    pub width: usize,
    /// What this machine calls the device's sockets, as far as it has said.
    pub names: &'a [String],
    /// How loud each socket is now, where somebody keeps count.
    pub sockets: Option<&'a crate::inputs::Sockets>,
    /// Where what is monitored comes out.
    pub output: Option<&'a str>,
    /// How long after it went in, in milliseconds, as far as the buffers say.
    pub late_ms: Option<f32>,
    /// The song's tracks: what a track can print, and what they are called.
    pub tracks: &'a List<Track>,
}

/// Open the tuner on this socket (from 0).
pub fn tune(socket: u32) -> Intent {
    use applause_edit::action::Value;
    Intent::Action("audio.tune".into(), Some(Value::Number(f64::from(socket))))
}

/// What a print is called: `Bus 3 out`, `Master out`.
pub fn printed_label(tracks: &List<Track>, printed: Printed) -> String {
    match printed {
        Printed::Master => "Master out".into(),
        Printed::Track(id) => match tracks.iter().find(|t| t.id == id) {
            Some(t) => format!("{} out", t.name),
            None => "a track that has gone".into(),
        },
    }
}

impl<'a> Inputs<'a> {
    /// Against this plan, with no device open.
    pub fn closed(plan: &'a RecordPlan) -> Self {
        static NONE: List<Track> = List::new();
        Self {
            plan,
            width: 0,
            names: &[],
            sockets: None,
            output: None,
            late_ms: None,
            tracks: &NONE,
        }
    }

    /// Against this session and what this machine knows of its interface.
    pub fn of(
        session: &'a applause_session::Session,
        names: &'a std::collections::BTreeMap<String, Vec<String>>,
        sockets: &'a crate::inputs::Sockets,
    ) -> Self {
        let device = session.device();
        let names = device
            .and_then(|d| d.input_label())
            .and_then(|name| names.get(name))
            .map_or(&[][..], Vec::as_slice);
        Self {
            plan: session.record_plan(),
            width: device.map_or(0, |d| d.input_channels),
            names,
            sockets: Some(sockets),
            output: device.map(|d| d.output_name.as_str()),
            late_ms: device.map(|d| match session.recording_delay() {
                0 => monitor_ms(d),
                late => late as f32 / d.sample_rate.max(1) as f32 * 1000.0,
            }),
            tracks: &session.document().tracks,
        }
    }

    /// A choice of input by its numbers and its name.
    pub fn label(&self, channels: &[u32]) -> String {
        match Printed::of(channels) {
            Some(printed) => printed_label(self.tracks, printed),
            None => crate::inputs::label(self.names, channels),
        }
    }

    /// When a track's input is heard, and whether that is its own choice.
    pub fn hears(&self, track: TrackId) -> (Monitoring, bool) {
        (
            self.plan.monitoring_for(track),
            self.plan.track_monitor.contains_key(&track),
        )
    }

    /// The track's own choice, if it has made one.
    pub fn own(&self, track: TrackId) -> Option<&'a [u32]> {
        self.plan.track_inputs.get(&track).map(Vec::as_slice)
    }

    /// What a track records from, for a button: `1–2` when it has chosen, and
    /// the default in brackets, `(1)`, when it follows — `(none)` while the
    /// default is nothing. The brackets are the whole difference on a narrow
    /// strip; [`Self::describe`] spells it out.
    pub fn short(&self, track: TrackId) -> String {
        match self.own(track) {
            Some(own) => self.label(own),
            None => format!("({})", self.default_label()),
        }
    }

    /// The default input, as a menu names it: `1`, `1–2`, or `none`.
    fn default_label(&self) -> String {
        match self.plan.inputs.is_empty() {
            true => "none".into(),
            false => self.label(&self.plan.inputs),
        }
    }

    /// The same in words, for a tooltip or a wide row.
    pub fn describe(&self, track: TrackId) -> String {
        let what = |c: &[u32]| match (c, Printed::of(c)) {
            (_, Some(_)) => format!(
                "what comes out of {}: {}, after its fader, and not a socket",
                self.label(c).trim_end_matches(" out"),
                match Printed::of(c) {
                    Some(Printed::Master) => "the whole mix",
                    _ => "that track or bus alone",
                }
            ),
            ([], _) => "nothing".to_string(),
            ([_], _) => format!("input {}", self.label(c)),
            _ => format!("inputs {}", self.label(c)),
        };
        let beyond = self
            .plan
            .sockets_for(track)
            .iter()
            .any(|c| self.width > 0 && *c as usize >= self.width);
        let mut out = match self.own(track) {
            Some(own) => format!("Records from {}", what(own)),
            None => format!(
                "Follows the default input — {} (Audio Device)",
                what(&self.plan.inputs)
            ),
        };
        if beyond {
            out.push_str(&format!(
                "\nThe open device has {} input channel(s): Apply in Audio Device to open more",
                self.width
            ));
        }
        out
    }

    /// When the track's input is heard, in a sentence for a tooltip.
    pub fn describe_hearing(&self, track: TrackId) -> String {
        let (hear, own) = self.hears(track);
        let mut out = format!(
            "Hearing the input: {}{}\n{}",
            crate::inputs::hear_title(hear).to_lowercase(),
            if own { "" } else { " (as Audio Device says for every track)" },
            crate::inputs::hear_explained(hear),
        );
        if hear != Monitoring::Off {
            out.push_str(&format!("\n{}", self.way_out()));
        }
        out.push_str("\nClick to switch it; right-click for the other ways.");
        out
    }

    /// Where a monitored input comes out and how late: said wherever hearing
    /// is switched on, because with a microphone and loudspeakers that is a
    /// howl.
    pub fn way_out(&self) -> String {
        match (self.output, self.late_ms) {
            (Some(output), Some(ms)) => format!(
                "Comes out of {output}, about {ms:.0} ms after it went in. With a microphone \
                 in the room, wear headphones."
            ),
            _ => "No audio device is open, so nothing will be heard yet.".into(),
        }
    }

    /// The rows that say when a track's input is heard.
    pub fn hear_menu(&self, ui: &mut Ui, track: TrackId) -> Option<Intent> {
        let mut out = None;
        let (now, own) = self.hears(track);
        let follows = match self.plan.monitor {
            true => "while armed",
            false => "never",
        };
        let mut pick = |ui: &mut Ui, here: bool, label: String, hear, why: &str| {
            if ui.selectable_label(here, label).on_hover_text(why).clicked() {
                out = Some(Intent::Monitor { track, hear });
                ui.close();
            }
        };
        pick(
            ui,
            !own,
            format!("As every track ({follows})"),
            None,
            "Whatever Monitor Inputs While Armed says, in Audio Device and the Settings menu",
        );
        for hear in Monitoring::ALL {
            pick(
                ui,
                own && now == hear,
                format!("Hear it: {}", crate::inputs::hear_title(hear).to_lowercase()),
                Some(hear),
                crate::inputs::hear_explained(hear),
            );
        }
        // A sentence a line, so that it does not make the menu as wide as it
        // is long.
        for line in self.way_out().split_inclusive(". ") {
            ui.label(RichText::new(line.trim()).small().color(theme::text_dim()));
        }
        out
    }

    /// A row of the picker: the choice, and how loud it is at this moment.
    fn row(&self, ui: &mut Ui, here: bool, label: String, channels: &[u32]) -> bool {
        let Some(sockets) = self.sockets.filter(|_| self.width > 0) else {
            return ui.selectable_label(here, label).clicked();
        };
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(44.0, 10.0), egui::Sense::hover());
            crate::inputs::bar(ui, rect, &sockets.of(channels));
            ui.selectable_label(here, label).clicked()
        })
        .inner
    }

    /// The picker's rows: follow the default, then every channel and every
    /// adjacent pair the device has, and — with `device` — a way to the dialog
    /// for an interface opened narrower than the channel wanted.
    ///
    /// Returns the [`Intent`] chosen, and closes the menu it is in.
    pub fn menu(&self, ui: &mut Ui, track: TrackId, device: bool) -> Option<Intent> {
        let mut out = None;
        let own = self.own(track);
        // The meters in the rows move for as long as the menu is up.
        if self.sockets.is_some() {
            crate::inputs::look(ui.ctx());
        }
        if ui
            .selectable_label(own.is_none(), format!("Default ({})", self.default_label()))
            .clicked()
        {
            out = Some(Intent::Input {
                track,
                channels: None,
            });
            ui.close();
        }
        // At least a pair to choose from with no device open, so a track can be
        // pointed at its socket before the interface is plugged in; and a
        // choice already made stays on the list even on a narrower device, so
        // it shows ticked rather than vanishing.
        let printed = own.and_then(Printed::of);
        let sockets = own.filter(|_| printed.is_none());
        let width = self
            .width
            .max(2)
            .max(sockets.map_or(0, |o| o.iter().map(|c| *c as usize + 1).max().unwrap_or(0)));
        let all = choices(width);
        let (mono, stereo): (Vec<_>, Vec<_>) = all.into_iter().partition(|c| c.len() == 1);
        // The pairs an interface is wired in: 1–2, 3–4. One that begins on an
        // even socket (2–3) is two halves of two pairs, and is with the other
        // odd ones, behind "Any two as a pair".
        let mut stereo: Vec<Vec<u32>> = stereo.into_iter().filter(|c| c[0] % 2 == 0).collect();
        let own = sockets;
        // A pair that is not side by side, chosen below, is on the list too.
        if let Some(apart) = own.filter(|o| o.len() == 2 && !stereo.iter().any(|c| c == o)) {
            stereo.push(apart.to_vec());
        }
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .show(ui, |ui| {
                for (heading, list) in [("Mono", mono), ("Stereo", stereo)] {
                    ui.separator();
                    ui.label(RichText::new(heading).small().color(theme::text_dim()));
                    for choice in list {
                        let here = own == Some(choice.as_slice());
                        let label = format!("In {}", self.label(&choice));
                        if self.row(ui, here, label, &choice) {
                            out = Some(Intent::Input {
                                track,
                                channels: Some(choice),
                            });
                            ui.close();
                        }
                    }
                }
            });
        // Two sockets that are not neighbours: the left from one list, the
        // right from the next.
        if width > 2 {
            ui.menu_button("Any two as a pair", |ui| {
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for left in 0..width as u32 {
                            ui.menu_button(format!("Left: {}", self.label(&[left])), |ui| {
                                egui::ScrollArea::vertical()
                                    .max_height(320.0)
                                    .show(ui, |ui| {
                                        for right in (0..width as u32).filter(|r| *r != left) {
                                            let label = format!("Right: {}", self.label(&[right]));
                                            if self.row(ui, false, label, &[right]) {
                                                out = Some(Intent::Input {
                                                    track,
                                                    channels: Some(vec![left, right]),
                                                });
                                                ui.close();
                                            }
                                        }
                                    });
                            });
                        }
                    });
            });
        }
        // The tuner on what this track records from.
        if let Some(&socket) = self.plan.sockets_for(track).first() {
            if ui
                .button(format!("Tune (input {})", self.label(&[socket])))
                .on_hover_text(
                    "The tuner, listening to this track's input. Nothing has to be armed, \
                     nothing is heard and nothing is recorded.",
                )
                .clicked()
            {
                out = Some(tune(socket));
                ui.close();
            }
        }
        // What is made in here: another track, a bus, the whole mix.
        let others: Vec<&applause_model::track::Track> =
            self.tracks.iter().filter(|t| t.id != track).collect();
        let label = match printed {
            Some(p) => format!("Record the output of: {}", printed_label(self.tracks, p)),
            None => "Record the output of".to_string(),
        };
        ui.menu_button(label, |ui| {
            ui.label(
                RichText::new("After its fader, lined up with the song to the sample")
                    .small()
                    .color(theme::text_dim()),
            );
            let mut pick = |ui: &mut Ui, what: Printed, label: String| {
                if ui.selectable_label(printed == Some(what), label).clicked() {
                    out = Some(Intent::Input {
                        track,
                        channels: Some(what.channels()),
                    });
                    ui.close();
                }
            };
            pick(ui, Printed::Master, "Master (the whole mix)".into());
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    for t in &others {
                        let kind = match t.kind {
                            TrackKind::Bus => " (bus)",
                            _ => "",
                        };
                        pick(ui, Printed::Track(t.id), format!("{}{kind}", t.name));
                    }
                });
        })
        .response
        .on_hover_text(
            "Print it: record what another track, a bus or the master puts out onto this              track, through their effects. Arm this track and record as usual.",
        );
        ui.separator();
        if printed.is_none() {
            if let Some(hear) = self.hear_menu(ui, track) {
                out = Some(hear);
            }
        } else {
            ui.label(
                RichText::new("A print is heard where it is made, not through this track")
                    .small()
                    .color(theme::text_dim()),
            );
        }
        if device {
            ui.separator();
            if ui.button("All Inputs…").clicked() {
                out = Some(Intent::act("audio.inputs"));
                ui.close();
            }
            if ui.button("Audio Device…").clicked() {
                out = Some(Intent::act("audio.settings"));
                ui.close();
            }
        }
        out
    }
}

/// How long after it goes in a monitored input comes out, in milliseconds:
/// a period in, a period out and whatever the card adds, which is what the
/// recording delay is made of too.
pub fn monitor_ms(device: &Device) -> f32 {
    let rate = device.sample_rate.max(1) as f32;
    let period = device.period.unwrap_or(1024) as f32;
    2.0 * period / rate * 1000.0
}

/// Whether the keyboard on `port` bends every note by itself: what it was `told` to be,
/// unless it `says` that it does. What it is to be from now on, if that was changed.
fn mpe_tick(ui: &mut Ui, port: &str, told: bool, says: bool) -> Option<bool> {
    let mut on = told || says;
    let tick = ui.add_enabled(!says, egui::Checkbox::new(&mut on, "MPE"));
    crate::a11y::toggle(&tick, format!("MPE on {port}"), on);
    let changed = tick.changed();
    tick.on_disabled_hover_text("This keyboard says that it bends every note by itself")
        .on_hover_text(
            "Tick it for a keyboard that bends every note by itself, such as a Seaboard or a \
             LinnStrument, if it does not say so when it is plugged in",
        );
    changed.then_some(on)
}

impl Settings {
    /// A dialog that *will* look at this machine's devices, the first time it
    /// is opened.
    pub fn live() -> Self {
        Self {
            listed: false,
            ..Self::default()
        }
    }

    /// Look the devices up, unless that has already happened.
    pub fn list(&mut self) {
        if self.listed {
            return;
        }
        self.outputs = applause_session::output_devices();
        self.inputs = applause_session::input_devices();
        self.midi = applause_session::midi_ports();
        self.listed = true;
    }

    /// Look them up again whatever happened before — the button for "I just
    /// plugged the interface in".
    pub fn relist(&mut self) {
        self.listed = false;
        self.list();
    }

    /// Start editing from the request the session actually made, so the dialog
    /// does not propose reverting a change made elsewhere.
    pub fn adopt(&mut self, request: &DeviceRequest, inputs: &[u32]) {
        self.draft = request.clone();
        if let Some(first) = inputs.first() {
            self.channel = first + 1;
            self.stereo = inputs.len() > 1;
        }
    }

    /// The channels a `Record from` of "channel N, stereo" means, clamped to a
    /// device that is `width` channels wide.
    ///
    /// Clamped rather than refused: a project recorded on an 18-input interface
    /// and reopened on a laptop should record from the laptop's microphone.
    ///
    /// A stereo pair **slides** to fit rather than having its start clamped,
    /// which would turn channels 12–13 of a two-channel device into the last
    /// channel alone.
    pub fn channels(&self, width: usize) -> Vec<u32> {
        if width == 0 {
            return Vec::new();
        }
        let last = width as u32 - 1;
        let span = u32::from(self.stereo);
        let first = self
            .channel
            .saturating_sub(1)
            .min(last.saturating_sub(span));
        let mut out = vec![first];
        if self.stereo && first < last {
            out.push(first + 1);
        }
        out
    }

    /// How wide the input stream has to be opened for [`Self::channels`] to
    /// exist: the highest channel asked for, plus one.
    ///
    /// The whole width up to that channel, so arming a *different* input is a
    /// plan edit rather than a device reconfiguration — see
    /// [`InputRequest::channels`].
    fn width(&self, plan: &RecordPlan) -> usize {
        let own = (self.channel.max(1) + u32::from(self.stereo)) as usize;
        // A track recording from channel 6 needs the stream that wide even when
        // the default is channel 1.
        own.max(plan.width())
    }

    /// Draw it. Returns what it asked for; the app applies it.
    pub fn show(&mut self, ui: &mut Ui, live: Live<'_>) -> Asked {
        let mut out = Asked::default();
        if !self.open {
            return out;
        }
        self.list();

        let mut open = self.open;
        let screen = ui.ctx().viewport_rect();
        egui::Window::new("Audio Device")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            // Same placement as the plugin picker: centred and high, because
            // egui's default top-left corner puts a window over the menu bar.
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(screen.center() - egui::vec2(0.0, screen.height() * 0.3))
            .show(ui.ctx(), |ui| {
                out = self.body(ui, live);
            });
        self.open = open;
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.open = false;
        }
        out
    }

    fn body(&mut self, ui: &mut Ui, live: Live<'_>) -> Asked {
        let Live {
            device,
            monitor,
            midi_open,
            midi_default,
            midi_mpe,
            midi_says_mpe,
            midi_outs,
            midi_clocks,
            mixers,
            midi_seen,
            midi_plays,
            midi_in_hand,
            midi_armed,
            ..
        } = live;
        let midi_port = midi_open.first();
        let mut out = Asked::default();

        ui.label(match device {
            Some(d) => RichText::new(playing_through(d)).color(theme::text()),
            None => RichText::new("No audio device is open — nothing will be heard.")
                .color(theme::arm_on()),
        });
        ui.add_space(4.0);
        ui.separator();

        egui::Grid::new("device-grid")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label("Output");
                let outputs = std::mem::take(&mut self.outputs);
                ComboBox::from_id_salt("out")
                    .width(240.0)
                    .selected_text(label(self.draft.output.as_deref()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.draft.output, None, DEFAULT);
                        for name in &outputs {
                            ui.selectable_value(&mut self.draft.output, Some(name.clone()), name);
                        }
                    });
                self.outputs = outputs;
                ui.end_row();

                ui.label("Input");
                let inputs = std::mem::take(&mut self.inputs);
                // This combo picks the *device*; how many channels to open is
                // worked out from the record channel below.
                let chosen = self.draft.input.as_ref().and_then(|i| i.device.clone());
                let mut pick = chosen.clone();
                let mut any = self.draft.input.is_some();
                ComboBox::from_id_salt("in")
                    .width(240.0)
                    .selected_text(match (&any, &pick) {
                        (false, _) => NO_INPUT.to_string(),
                        (true, p) => label(p.as_deref()),
                    })
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(!any, NO_INPUT).clicked() {
                            any = false;
                        }
                        if ui
                            .selectable_label(any && pick.is_none(), DEFAULT)
                            .clicked()
                        {
                            any = true;
                            pick = None;
                        }
                        for (name, channels) in &inputs {
                            let row = format!("{name}  ({channels} ch)");
                            if ui
                                .selectable_label(pick.as_deref() == Some(name), row)
                                .clicked()
                            {
                                any = true;
                                pick = Some(name.clone());
                            }
                        }
                    });
                self.inputs = inputs;
                self.draft.input = any.then_some(InputRequest {
                    device: pick,
                    channels: None,
                });
                ui.end_row();

                if self.draft.input.is_some() {
                    ui.label("Record from");
                    ui.horizontal(|ui| {
                        let ch = ui.add(
                            egui::DragValue::new(&mut self.channel)
                                .range(1..=64)
                                .speed(0.1)
                                .prefix("ch "),
                        );
                        let stereo = ui.checkbox(&mut self.stereo, "stereo");
                        // A change to the *plan*, not the stream, so it takes
                        // effect now, without Apply and without the gap in the
                        // audio that reopening costs. Only a channel beyond the
                        // stream's width needs Apply.
                        if ch.changed() || stereo.changed() {
                            if let Some(d) = device {
                                out.inputs = Some(self.channels(d.input_channels));
                            }
                        }
                    });
                    ui.end_row();
                }

                // Per-track inputs, so two armed tracks can record two
                // microphones. Outside the "is an input chosen" block: where a
                // track records from is part of the plan, worth deciding before
                // the interface is plugged in.
                if !live.tracks.is_empty() {
                    ui.label("Tracks");
                    ui.vertical(|ui| {
                        let inputs = live.inputs;
                        for (id, name) in live.tracks {
                            ui.horizontal(|ui| {
                                ui.add_sized([110.0, 18.0], egui::Label::new(name).truncate());
                                let selected = match inputs.own(*id) {
                                    Some(own) => inputs.label(own),
                                    None => {
                                        format!("follow ({})", inputs.label(&live.plan.inputs))
                                    }
                                };
                                ComboBox::from_id_salt(("track-in", id.get()))
                                    .width(140.0)
                                    .selected_text(selected)
                                    .show_ui(ui, |ui| {
                                        match inputs.menu(ui, *id, false) {
                                            Some(Intent::Input { track, channels }) => {
                                                out.track_inputs.push((track, channels))
                                            }
                                            Some(Intent::Monitor { track, hear }) => {
                                                out.track_monitor.push((track, hear))
                                            }
                                            _ => {}
                                        }
                                    });
                                // How loud what it records from is, and when
                                // it is heard.
                                if let Some(sockets) = inputs.sockets {
                                    crate::inputs::look(ui.ctx());
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(48.0, 10.0),
                                        egui::Sense::hover(),
                                    );
                                    let level = sockets.of(live.plan.sockets_for(*id));
                                    crate::inputs::bar(ui, rect, &level);
                                }
                                let (hear, own) = inputs.hears(*id);
                                ui.label(
                                    RichText::new(match own {
                                        true => crate::inputs::hear_title(hear).to_lowercase(),
                                        false => String::new(),
                                    })
                                    .small()
                                    .color(theme::text_dim()),
                                )
                                .on_hover_text(inputs.describe_hearing(*id));
                            });
                        }
                    });
                    ui.end_row();
                }

                // With the inputs, and saying what it is for: off, an armed
                // track's meter moves and its effects hear nothing, which looks
                // like a tuner that does not work.
                ui.label("Listen");
                ui.vertical(|ui| {
                    let mut mon = monitor;
                    if ui
                        .checkbox(&mut mon, "Monitor inputs while armed")
                        .on_hover_text(
                            "Remembered on this machine. With a microphone, wear headphones: \
                             speakers can feed back into it.",
                        )
                        .changed()
                    {
                        out.monitor = Some(mon);
                    }
                    ui.label(
                        RichText::new(
                            "Plays an armed track's input through its effects. Each track can \
                             say otherwise for itself: its input menu, or the M beside it on \
                             the mixer.",
                        )
                        .small()
                        .color(theme::text_dim()),
                    );
                    if monitor || !live.plan.track_monitor.is_empty() {
                        ui.label(
                            RichText::new(live.inputs.way_out())
                                .small()
                                .color(theme::text_dim()),
                        );
                    }
                    if ui
                        .button("All Inputs…")
                        .on_hover_text("Every input of the device, its level and its name")
                        .clicked()
                    {
                        out.all_inputs = true;
                    }
                });
                ui.end_row();

                // What is kept of what comes in, in case it was the take.
                ui.label("Remember");
                ui.vertical(|ui| {
                    let (wanted, got) = live.remember;
                    let mut secs = wanted;
                    let drag = ui
                        .add(
                            egui::DragValue::new(&mut secs)
                                .range(0.0..=600.0)
                                .speed(1.0)
                                .fixed_decimals(0)
                                .suffix(" s"),
                        )
                        .on_hover_text(
                            "0 keeps nothing, and the tuner then has nothing to listen to.",
                        );
                    crate::a11y::slider(&drag, "Seconds remembered", f64::from(secs));
                    if drag.changed() {
                        out.remember = Some(secs);
                    }
                    let room = device.map_or(0, |d| {
                        applause_session::memory_bytes(d.input_channels, got, d.sample_rate as f32)
                    });
                    let mut says = String::from(
                        "The last of every input and of the keyboard is kept, recording or \
                         not: Keep What Was Just Played (Shift+R) puts it on the armed tracks.",
                    );
                    if got > 0.0 && got + 0.5 < wanted {
                        says.push_str(&format!(
                            " With this many inputs there is room for {got:.0} s."
                        ));
                    }
                    if room > 0 {
                        says.push_str(&format!(" About {} MB.", room >> 20));
                    }
                    ui.label(RichText::new(says).small().color(theme::text_dim()));
                });
                ui.end_row();

                ui.label("Sample rate");
                ComboBox::from_id_salt("rate")
                    .width(240.0)
                    .selected_text(match self.draft.sample_rate {
                        Some(r) => rate_label(r),
                        None => DEVICE_DEFAULT.into(),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.draft.sample_rate, None, DEVICE_DEFAULT);
                        for r in RATES {
                            ui.selectable_value(
                                &mut self.draft.sample_rate,
                                Some(r),
                                rate_label(r),
                            );
                        }
                    });
                ui.end_row();

                ui.label("Buffer size");
                ComboBox::from_id_salt("period")
                    .width(240.0)
                    .selected_text(match self.draft.period {
                        Some(p) => format!("{p} frames"),
                        None => HOST_DEFAULT.into(),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.draft.period, None, HOST_DEFAULT);
                        for p in PERIODS {
                            ui.selectable_value(
                                &mut self.draft.period,
                                Some(p),
                                format!("{p} frames"),
                            );
                        }
                    });
                ui.end_row();

                // Not on the web, where there is one thread for the sound.
                if !cfg!(target_family = "wasm") {
                    ui.label("Processor cores");
                    ui.vertical(|ui| cores(ui, live.cores, &mut out));
                    ui.end_row();
                }

                ui.label("Recording delay");
                ui.vertical(|ui| {
                    out.delay.extend(live.delay.figure(ui));
                    out.delay.extend(live.delay.notes(ui));
                });
                ui.end_row();

                // MIDI in, applied without Apply: a keyboard is not part of the
                // soundcard, and opening a port must not cost a gap in the audio.
                // As many as are ticked, all playing together, and the ticked
                // ones opened again at every launch.
                ui.label("MIDI in");
                ui.vertical(|ui| {
                    // What is plugged in, then what is remembered and is not,
                    // so it can be unticked.
                    let mut ports: Vec<(String, bool)> = Vec::new();
                    let mixes = |p: &String| mixers.iter().any(|(q, _)| same_port(q, p));
                    for p in self.midi.iter().chain(midi_open).filter(|p| !mixes(p)) {
                        if !ports.iter().any(|(q, _)| same_port(q, p)) {
                            ports.push((p.clone(), true));
                        }
                    }
                    for p in midi_default {
                        if !ports.iter().any(|(q, _)| same_port(q, p)) {
                            ports.push((p.clone(), false));
                        }
                    }
                    if ports.is_empty() {
                        ui.label(
                            RichText::new("no MIDI inputs")
                                .small()
                                .color(theme::text_dim()),
                        );
                    }
                    let mut counted = false;
                    for (name, present) in ports {
                        let open = midi_open.iter().any(|p| same_port(p, &name));
                        let mut on =
                            open || (!present && midi_default.iter().any(|p| same_port(p, &name)));
                        let text = match present {
                            true => RichText::new(&name),
                            false => RichText::new(format!("{name}  (not connected)"))
                                .color(theme::text_dim()),
                        };
                        ui.horizontal(|ui| {
                            if ui
                                .checkbox(&mut on, text)
                                .on_hover_text(
                                    "Ticked inputs play together, and open at every launch",
                                )
                                .changed()
                            {
                                out.midi.push((name.clone(), on));
                            }
                            if open {
                                let says = midi_says_mpe.iter().any(|p| same_port(p, &name));
                                let told = midi_mpe.iter().any(|p| same_port(p, &name));
                                out.mpe.extend(mpe_tick(ui, &name, told, says).map(|on| (name.clone(), on)));
                            }
                            // A count rather than a blinking light, which says
                            // nothing when nothing has ever arrived — once, for
                            // every open port together.
                            if open && !counted {
                                counted = true;
                                ui.label(
                                    RichText::new(match midi_seen {
                                        0 => "nothing yet".to_string(),
                                        n => format!("{n} msg"),
                                    })
                                    .small()
                                    .color(if midi_seen > 0 {
                                        theme::text_dim()
                                    } else {
                                        theme::arm_on()
                                    }),
                                )
                                .on_hover_text(
                                    "Live MIDI messages decoded since the engine started",
                                );
                            }
                        });
                    }
                });
                ui.end_row();

                // The other way, for what keeps time by the song. Nobody who has
                // nothing of the kind is to read of it.
                if !midi_outs.is_empty() || !midi_clocks.is_empty() {
                    ui.label("MIDI clock to");
                    ui.vertical(|ui| {
                        let gone = |p: &&String| !midi_outs.iter().any(|q| same_port(q, p));
                        let there = midi_outs.iter().map(|p| (p, true));
                        let gone = midi_clocks.iter().filter(gone).map(|p| (p, false));
                        for (name, present) in there.chain(gone) {
                            let mut on = midi_clocks.iter().any(|p| same_port(p, name));
                            let text = match present {
                                true => RichText::new(name),
                                false => RichText::new(format!("{name}  (not connected)"))
                                    .color(theme::text_dim()),
                            };
                            let says = "A drum machine or sequencer there starts, stops and \
                                        keeps time with the song";
                            if ui.checkbox(&mut on, text).on_hover_text(says).changed() {
                                out.clocks.push((name.clone(), on));
                            }
                        }
                    });
                    ui.end_row();
                }

                // A mixer is no keyboard, and what it sends is no music: it is one or
                // the other.
                let heard = |p: &&String| !midi_open.iter().any(|q| same_port(q, p));
                let free: Vec<&String> = self.midi.iter().filter(heard).collect();
                if !free.is_empty() || !mixers.is_empty() {
                    ui.label("Mixer on");
                    ui.vertical(|ui| {
                        let chosen = |p: &String| mixers.iter().find(|(q, _)| same_port(q, p));
                        let others = free.iter().filter(|p| chosen(p).is_none()).map(|p| (*p, None));
                        let ours = mixers.iter().map(|(p, there)| (p, Some(*there)));
                        for (name, there) in ours.chain(others) {
                            let mut on = there.is_some();
                            let text = match there {
                                Some(false) => RichText::new(format!("{name}  (not connected)"))
                                    .color(theme::text_dim()),
                                _ => RichText::new(name),
                            };
                            let says = "A mixer with motor faders is there, set to Mackie \
                                        Control (MC): its faders, dials, buttons and displays go \
                                        with the song. Several are side by side, in the order \
                                        they are ticked in";
                            if ui.checkbox(&mut on, text).on_hover_text(says).changed() {
                                out.mixers.push((name.clone(), on));
                            }
                        }
                    });
                    ui.end_row();
                }

                // Where the notes go, so a keyboard that follows the selection
                // does not look like a wiring fault.
                if midi_port.is_some() {
                    ui.label("plays");
                    ui.label(
                        RichText::new(match (midi_plays, midi_armed) {
                            (Some(track), _) if midi_in_hand => {
                                format!("{track} — its instrument's window is in front")
                            }
                            (Some(track), true) => format!("{track} — because it is armed"),
                            (Some(track), false) => {
                                format!("{track} — the track you have selected")
                            }
                            (None, _) => "nothing — select a MIDI track, or arm one".to_string(),
                        })
                        .small()
                        .color(if midi_plays.is_some() {
                            theme::text_dim()
                        } else {
                            theme::arm_on()
                        }),
                    )
                    .on_hover_text(
                        "The keyboard plays the instrument whose window you pressed last, else \
                         whatever is armed, else the MIDI track you have selected. While you \
                         record it plays what is armed.",
                    );
                    ui.end_row();
                }
            });

        if let Some(d) = device {
            let dropped = d.input_dropped();
            if dropped > 0 {
                ui.label(
                    RichText::new(format!(
                        "{dropped} captured samples dropped — the input and output clocks \
                         disagree, or a bounce ran"
                    ))
                    .small()
                    .color(theme::arm_on()),
                );
            }
        }

        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .button("Apply")
                .on_hover_text("Open this device")
                .clicked()
            {
                let mut req = self.draft.clone();
                if let Some(input) = req.input.as_mut() {
                    input.channels = Some(self.width(live.plan));
                }
                out.open = Some(req);
            }
            if ui
                .add_enabled(device.is_some(), egui::Button::new("Stop audio"))
                .clicked()
            {
                out.close = true;
            }
            if ui
                .button("Rescan")
                .on_hover_text("Look for devices again")
                .clicked()
            {
                self.relist();
            }
        });

        out
    }
}

const DEFAULT: &str = "System default";
const DEVICE_DEFAULT: &str = "Device default";
const HOST_DEFAULT: &str = "Host default";
const NO_INPUT: &str = "None (playback only)";

/// How many processor cores work on the sound. Applied at once.
fn cores(ui: &mut Ui, now: Option<usize>, out: &mut Asked) {
    let name = |n: Option<usize>| match n {
        None => "Automatic".to_string(),
        Some(1) => "1 core".to_string(),
        Some(n) => format!("{n} cores"),
    };
    let (all, suits) = (applause_session::cores(), applause_session::suitable_cores());
    ComboBox::from_id_salt("cores")
        .width(240.0)
        .selected_text(name(now))
        .show_ui(ui, |ui| {
            for n in std::iter::once(None).chain((1..=all).map(Some)) {
                if ui.selectable_label(now == n, name(n)).clicked() && now != n {
                    out.cores = Some(n);
                }
            }
        })
        .response
        .on_hover_text(format!(
            "Automatic is {suits} of the {all} there are here, which leaves one for the \
             window. It sounds exactly the same however many there are"
        ));
    let says = "Tracks are worked out side by side, so that a bigger song plays without \
                dropouts. One track, and what it goes through, is always one core's.";
    ui.label(RichText::new(says).small().color(theme::text_dim()));
}

fn label(name: Option<&str>) -> String {
    name.map_or_else(|| DEFAULT.to_string(), str::to_string)
}

fn rate_label(rate: u32) -> String {
    match rate % 1000 {
        0 => format!("{} kHz", rate / 1000),
        _ => format!("{:.1} kHz", rate as f32 / 1000.0),
    }
}

/// What is actually running, in one line. Every number here is the *device's*,
/// not the request's.
pub fn playing_through(d: &Device) -> String {
    let mut s = format!("{} · {}", d.output_name, rate_label(d.sample_rate));
    if let Some(p) = d.period {
        s.push_str(&format!(" · {p} frames"));
    }
    match &d.input_name {
        Some(name) => s.push_str(&format!(" · in: {name} ({} ch)", d.input_channels)),
        None => s.push_str(" · no input"),
    }
    s
}

/// Why a device could not be opened, for somebody who does not read
/// backends: what it most likely means, then what was actually said.
pub fn plain_error(said: &str) -> String {
    let s = said.to_lowercase();
    let means = if s.contains("busy") || s.contains("ebusy") {
        "another program has it to itself. Close that, or pick the sound server's device"
    } else if s.contains("not found") || s.contains("no such") || s.contains("no longer available")
    {
        "it is not connected, or is switched off"
    } else if s.contains("not supported") || s.contains("unsupported") || s.contains("invalid") {
        "it cannot do that sample rate or buffer size. Try Device default and Host default"
    } else if s.contains("denied") || s.contains("permission") {
        "this user may not use it. On Linux that is usually membership of the audio group"
    } else if s.contains("no output device") || s.contains("no default") {
        "there is no sound device on this machine that can be opened"
    } else {
        return said.to_string();
    };
    format!("{means} ({said})")
}

/// The short form for the transport bar: rate and buffer, nothing else.
pub fn chip(d: &Device) -> String {
    match d.period {
        Some(p) => format!("{} · {p}", rate_label(d.sample_rate)),
        None => rate_label(d.sample_rate),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn why_a_device_would_not_open_is_said_in_words() {
        let busy = plain_error("ALSA function 'snd_pcm_open' failed with error 'EBUSY: Device or resource busy'");
        assert!(busy.starts_with("another program has it"), "{busy}");
        assert!(busy.contains("EBUSY"), "and what was really said is still there");
        assert!(plain_error("output device \"Scarlett\" not found").starts_with("it is not connected"));
        assert!(plain_error("The requested stream configuration is not supported by the device.")
            .starts_with("it cannot do that"));
        // Nothing known about it: as it was said.
        assert_eq!(plain_error("something else"), "something else");
    }

    #[test]
    fn a_keyboard_can_be_said_to_bend_every_note_unless_it_says_so_itself() {
        use egui_kittest::{kittest::Queryable, Harness};
        let ask = |says: bool| {
            let draw = move |ui: &mut egui::Ui, asked: &mut Option<bool>| {
                *asked = asked.or(super::mpe_tick(ui, "Seaboard", false, says));
            };
            let mut h = Harness::new_ui_state(draw, None);
            h.run();
            h.get_by_label("MPE on Seaboard").click();
            h.run();
            *h.state()
        };
        assert_eq!((ask(false), ask(true)), (Some(true), None));
    }

    #[test]
    fn a_port_is_known_by_its_name_and_not_by_its_alsa_numbers() {
        assert_eq!(
            applause_session::outside::port_key("CASIO USB-MIDI:CASIO USB-MIDI MIDI 1 28:0"),
            "CASIO USB-MIDI:CASIO USB-MIDI MIDI 1"
        );
        assert!(same_port(
            "CASIO USB-MIDI:CASIO USB-MIDI MIDI 1 28:0",
            "CASIO USB-MIDI:CASIO USB-MIDI MIDI 1 24:0"
        ));
        // A name with no numbers on its end is its own key — another
        // platform's, or a port whose name ends in a word.
        assert_eq!(applause_session::outside::port_key("IAC Driver Bus 1"), "IAC Driver Bus 1");
        assert_eq!(applause_session::outside::port_key("Port 1:x"), "Port 1:x");
        assert!(!same_port("Keys A 20:0", "Keys B 20:0"));
    }

    use super::*;

    #[test]
    fn a_sealed_dialog_does_not_go_looking_for_devices() {
        // Enumerating devices walks ALSA and can *start a JACK server*.
        let mut s = Settings::default();
        s.list();
        assert!(
            s.outputs.is_empty(),
            "a sealed dialog looked at the machine"
        );
        assert!(s.inputs.is_empty(), "a sealed dialog looked at the machine");
    }

    #[test]
    fn a_record_channel_is_clamped_to_the_device_that_is_there() {
        // A project recorded on an 18-input interface, reopened on a laptop.
        let mut s = Settings {
            channel: 12,
            stereo: true,
            ..Settings::default()
        };
        assert_eq!(
            s.channels(2),
            vec![0, 1],
            "channel 12 does not exist on a stereo input"
        );
        assert_eq!(
            s.channels(1),
            vec![0],
            "a stereo pair with one channel is mono"
        );
        assert_eq!(
            s.channels(0),
            Vec::<u32>::new(),
            "no input, nothing to record from"
        );
        // The pair slides, rather than having its start clamped to `[7]`.
        assert_eq!(
            s.channels(8),
            vec![6, 7],
            "a pair at the end is still a pair"
        );

        s.channel = 3;
        s.stereo = true;
        assert_eq!(
            s.channels(8),
            vec![2, 3],
            "1-based on the panel, 0-based in the plan"
        );
        s.stereo = false;
        assert_eq!(s.channels(8), vec![2]);
    }

    #[test]
    fn the_stream_is_opened_wide_enough_for_the_channel_that_was_asked_for() {
        // Otherwise the capture would read a channel the stream does not have,
        // silently.
        let plan = RecordPlan::default();
        let mut s = Settings {
            channel: 6,
            stereo: false,
            ..Settings::default()
        };
        assert_eq!(s.width(&plan), 6);
        s.stereo = true;
        assert_eq!(
            s.width(&plan),
            7,
            "the pair's second half has to be in the stream too"
        );

        // And a *track* recording from channel 8 widens the stream even though
        // the default is channel 1.
        let mut plan = RecordPlan {
            inputs: vec![0],
            ..RecordPlan::default()
        };
        plan.track_inputs.insert(TrackId(3), vec![7]);
        let narrow = Settings {
            channel: 1,
            stereo: false,
            ..Settings::default()
        };
        assert_eq!(narrow.width(&plan), 8);
    }

    /// One-based on screen, zero-based underneath.
    #[test]
    fn a_channel_is_named_the_way_it_is_written_on_the_box() {
        assert_eq!(channel_label(&[0]), "1");
        assert_eq!(channel_label(&[4, 5]), "5–6");
        assert_eq!(channel_label(&[]), "—");
    }

    #[test]
    fn a_device_offers_its_channels_and_then_its_pairs() {
        assert_eq!(choices(1), vec![vec![0]]);
        assert_eq!(
            choices(3),
            vec![vec![0], vec![1], vec![2], vec![0, 1], vec![1, 2]]
        );
    }

    #[test]
    fn the_dialog_starts_from_what_the_session_actually_asked_for() {
        // Opening the dialog must not propose reverting a change made from
        // anywhere else — the command line, a project load, a previous dialog.
        let mut s = Settings::default();
        let req = DeviceRequest {
            output: Some("Interface".into()),
            input: Some(InputRequest {
                device: Some("Interface".into()),
                channels: Some(8),
            }),
            sample_rate: Some(96_000),
            period: Some(128),
            output_channels: None,
        };
        s.adopt(&req, &[4, 5]);
        assert_eq!(s.draft, req);
        assert_eq!(s.channel, 5, "channel 4 is what a front panel calls 5");
        assert!(s.stereo);
    }

    #[test]
    fn a_rate_reads_the_way_it_is_written_on_the_box() {
        assert_eq!(rate_label(48_000), "48 kHz");
        assert_eq!(rate_label(44_100), "44.1 kHz");
        assert_eq!(rate_label(192_000), "192 kHz");
    }
}
