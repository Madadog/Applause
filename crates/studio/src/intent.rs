//! **What a surface may say**, and the only vocabulary it has for saying it.
//!
//! A surface in this crate draws from a snapshot and returns `Vec<Intent>`. It
//! never holds a `Session`, never calls `Driver::run`, and never mutates the
//! document — it *describes* what the user just did, and one dispatcher
//! (`app::App::dispatch`) applies the lot.
//!
//! # Why, when egui hands you `&mut` everything
//!
//! Immediate mode makes it very easy for a mixer strip to reach over and edit
//! the document mid-frame, and then that edit skips undo, skips the engine
//! republish, and skips whatever the next invariant turns out to be. Returning
//! a value instead means every edit has to say who applies it.
//!
//! The arms differ in *lifetime*, which is why there is more than one:
//!
//! | | new undo entry | saved | crosses to the engine |
//! |---|---|---|---|
//! | [`Intent::Action`]   | yes | yes | yes |
//! | [`Intent::Command`]  | yes | yes | yes |
//! | [`Intent::Amend`]    | no  | yes | yes |
//! | [`Intent::Live`]     | no  | no  | yes |
//! | [`Intent::Audition`] | no  | no  | yes |
//! | [`Intent::Prefs`]    | no  | as a preference | if the engine cares |
//! | [`Intent::Input`]    | no  | this machine's, per project | yes |
//! | [`Intent::Automate`] | yes, if it adds a lane | yes | yes |
//! | [`Intent::Move`] | yes | yes | yes |
//! | [`Intent::Follow`]   | yes, if it adds a lane | yes | yes |
//! | [`Intent::Drop`]     | as what it becomes | as what it becomes | as what it becomes |
//! | [`Intent::Preview`]  | no  | no  | yes |
//! | [`Intent::Loop`]     | as what it becomes | as what it becomes | yes |
//! | [`Intent::Looper`] | as what it becomes | as what it becomes | yes |
//! | [`Intent::Learn`]    | no  | no  | no  |
//! | [`Intent::Cursor`]   | no  | no  | no  |
//!
//! [`Intent::Audition`] is the one that is not an *event*. See its own docs.
//!
//! # Continuous gestures
//!
//! A fader drag is one thing the user did and a document change every frame.
//! [`drag`] is the shared rule: the first frame is an [`Intent::Command`],
//! which opens an undo entry, and every later frame an [`Intent::Amend`],
//! which continues it — one undo entry, audible throughout.

use applause_edit::action::{Edit, Value};
use applause_model::document::Command;
use applause_model::transport::TransientCommand;
use applause_session::Audition;

/// Something to do with a processor's presets — see [`crate::presets`].
#[derive(Clone, PartialEq, Debug)]
pub enum Preset {
    /// Put this saved preset on the processor: an undoable edit.
    Load(applause_model::ids::ProcessorId, String),
    /// Ask for a name, then keep what the processor sounds like now.
    Save(applause_model::ids::ProcessorId),
    /// Ask what this saved preset is to be called instead.
    Rename(applause_model::ids::ProcessorId, String),
    /// Throw a saved preset away.
    Delete(applause_model::ids::ProcessorId, String),
}

/// One thing the user did, as data.
#[derive(Clone, PartialEq, Debug)]
pub enum Intent {
    /// A preset kept, put back or thrown away. The library is this machine's,
    /// so only loading one becomes a command.
    Preset(Preset),
    /// Throw away tracks that were saved for other songs: the file they are in.
    Forget(std::path::PathBuf),
    /// How much Fit shows round the notes, set where Fit is.
    RollFit(crate::settings::RollFit),
    /// Run a registered action by id, with the parameter it asked for — the
    /// path a menu item, a shortcut and the palette all take.
    Action(String, Option<Value>),

    /// Model commands the registry has no verb for: gestures.
    ///
    /// Dragging a clip is not an action — there is a mouse moving, not a menu
    /// item with a text field — but it must still be one undo step through the
    /// same publish. `applause_edit` resolves the gesture
    /// (`ops::clips::move_by`), and this carries the result.
    Command(Vec<Command>),

    /// More of the gesture already in the undo history: every frame of a drag
    /// after the first. See [`drag`].
    Amend(Vec<Command>),

    /// Live transport. Not undoable and not saved, by definition: where the
    /// playhead is is not a property of the song.
    Live(TransientCommand),

    /// A note this surface is holding down — a key under the pointer.
    ///
    /// **The one arm that is a level rather than an event.** It says what
    /// should be sounding *now*, and a surface holding a key re-states it every
    /// frame. So it is not applied in the dispatch loop: `App::frame` takes the
    /// last one the frame produced, or nothing, and hands that to the session.
    /// A roll that stops being drawn stops asking, and the note stops — there
    /// is no note-off to go missing.
    Audition(Audition),

    /// The rest of the chord that [`Intent::Audition`] is the first note of:
    /// a level as that is, said beside it every frame it is wanted, and
    /// meaning nothing without it.
    AuditionWith(Vec<u8>),

    /// The bend, the modulation or the pressure that
    /// [`Intent::Audition`]'s note has at the moment: a line being drawn on it.
    /// Said beside it every frame it is wanted, like the chord.
    AuditionOwn(applause_session::AuditionOwn),

    /// A preference: not undoable, and not an edit to the song. Verbs that flip
    /// one go through the registry; this is for menus where the choice is one
    /// of several.
    Prefs(applause_model::prefs::PrefsCommand),

    /// Record `track` from these device input channels (zero-based) — or, with
    /// `None`, from the default.
    ///
    /// Not an edit: channel numbers name sockets on *this* machine's
    /// interface, so the choice is the session's, kept per project in this
    /// machine's settings rather than in the song. See
    /// [`RecordPlan::track_inputs`](applause_session::RecordPlan::track_inputs).
    Input {
        track: applause_model::ids::TrackId,
        channels: Option<Vec<u32>>,
    },

    /// Hear this track's input this way, or with `None` the way every track
    /// that has not said is heard. The machine's, as [`Intent::Input`] is: a
    /// microphone that may be heard in one room howls in another.
    Monitor {
        track: applause_model::ids::TrackId,
        hear: Option<applause_session::Monitoring>,
    },

    /// Give this control of this track an automation lane, if it has none,
    /// and show it: what "Automate" on a fader, a send or a knob asks for.
    /// The app's, because only it can mint the lane's id and unfold the track.
    Automate(
        applause_model::ids::TrackId,
        applause_model::automation::AutomationTarget,
    ),

    /// Have an LFO or a macro move this control: one there is, or a new one. It is
    /// kept on the control's lane, so this makes one as [`Intent::Automate`] does.
    Move(
        applause_model::ids::TrackId,
        applause_model::automation::AutomationTarget,
        crate::modulation::By,
    ),

    /// Draw this control's lane from a sound: the window for it, on the lane,
    /// which is made if there is none as [`Intent::Automate`] makes it.
    Follow(
        applause_model::ids::TrackId,
        applause_model::automation::AutomationTarget,
    ),

    /// Fill this slot of this track: open the list of plugins for it, which is
    /// a window of the app's own.
    Fill(
        applause_model::ids::TrackId,
        applause_model::plugin::PluginSlot,
    ),

    /// Add to this part of a split of this track, from the same list.
    FillPart(applause_model::ids::TrackId, applause_model::split::Within),

    /// Add to this track, in this part of a split or on the strip itself, with
    /// so many of those there before it.
    FillAt(
        applause_model::ids::TrackId,
        Option<applause_model::split::Within>,
        usize,
    ),

    /// The same for an effect for notes, which goes before the instrument.
    FillNotes(applause_model::ids::TrackId),

    /// Something from the sidebar let go over a target — see
    /// [`crate::sidebar`]. The app turns it into the commands, requests and
    /// actions it means, because a drop can be more than one of them (a new
    /// track *and* the plugin on it) and only the app can mint the ids.
    Drop {
        what: crate::sidebar::Dragged,
        onto: crate::sidebar::Onto,
    },

    /// Write all the samples of this SoundFont as files, in a folder to be
    /// chosen in the file browser.
    Unpack(std::path::PathBuf),

    /// Have a built-in processor play the recording in this file, or, with
    /// `None`, in one to be chosen in the file browser.
    LoadSound(applause_model::ids::ProcessorId, Option<std::path::PathBuf>),

    /// Something asked of the library of loops, or of the window on one — see
    /// [`crate::loops`].
    Loop(crate::loops::Ask),

    /// Something asked of the looper, or about its panel — see
    /// [`crate::looper`].
    Looper(crate::looper::Ask),

    /// Something only the assembled session can do, whose particulars are not a
    /// line of text: files dropped on a sampler's window, and on which key.
    Ask(applause_edit::action::Request),

    /// The same, once a file has been chosen for it in the file browser under
    /// this title. The path it comes with is not looked at.
    AskWithFile {
        request: applause_edit::action::Request,
        title: &'static str,
        picking: applause_edit::action::Picking,
    },

    /// Put the sound in this file where the selected audio clips have theirs, and hear it
    /// this way if the song is not playing.
    InPlace(std::path::PathBuf, Box<applause_session::Preview>),

    /// Let something that is not in the song be heard, instead of whatever else
    /// was — or, with `None`, stop. See [`applause_session::preview`].
    Preview(Option<applause_session::Preview>),

    /// Wait for a hardware controller and bind it to this control — or, with
    /// `None`, stop waiting.
    ///
    /// Its own arm because a surface can arm on something no registry verb can
    /// name: a plugin parameter, whose range only the surface drawing it knows
    /// (as with an automation lane in `inspector::automation_menu`). The range
    /// travels on the arm. Same lifetime as [`Cursor`](Intent::Cursor).
    Learn(Option<applause_edit::learn::Arm>),

    /// This client's cursor only — selection, focus, clipboard, grid. Clicking
    /// a clip changes nothing about the project, and its own arm keeps a
    /// selection change from marking the project dirty.
    Cursor(Vec<Edit>),
}

impl Intent {
    /// Run an action that takes no parameter.
    pub fn act(id: impl Into<String>) -> Self {
        Intent::Action(id.into(), None)
    }

    /// Run an action with its parameter already captured — a menu item that
    /// knows its own argument, or a prompt that has been answered.
    pub fn act_with(id: impl Into<String>, value: Value) -> Self {
        Intent::Action(id.into(), Some(value))
    }

    /// A cursor change, which is almost always exactly one.
    pub fn cursor(edit: Edit) -> Self {
        Intent::Cursor(vec![edit])
    }
}

/// Whether a continuous control's drag has opened its undo entry yet, kept in
/// egui's temp store under the control's own id.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Opened(bool);

/// One frame of a continuous control's drag: an [`Intent::Command`] on the
/// first frame and an [`Intent::Amend`] on the rest. `value` turns the
/// pointer's position into the command; `id` is the control's widget id, so
/// two controls cannot share a drag.
pub fn drag(
    ui: &egui::Ui,
    resp: &egui::Response,
    id: egui::Id,
    value: impl FnOnce(egui::Pos2) -> Command,
) -> Option<Intent> {
    gesture(ui, resp, id, |pos| vec![value(pos)])
}

/// [`drag`] for one that moves several things at once: a node on a curve is a
/// frequency and a gain.
pub fn gesture(
    ui: &egui::Ui,
    resp: &egui::Response,
    id: egui::Id,
    values: impl FnOnce(egui::Pos2) -> Vec<Command>,
) -> Option<Intent> {
    if resp.drag_started() {
        ui.data_mut(|d| d.insert_temp(id, Opened(false)));
    }
    if !resp.dragged() {
        if resp.drag_stopped() {
            end_drag(ui, id);
        }
        return None;
    }
    let cmds = values(resp.interact_pointer_pos()?);
    let opened = ui.data(|d| d.get_temp::<Opened>(id)).unwrap_or_default().0;
    if opened {
        return Some(Intent::Amend(cmds));
    }
    ui.data_mut(|d| d.insert_temp(id, Opened(true)));
    Some(Intent::Command(cmds))
}

/// Forget a drag in progress, for a gesture (a double-click reset) that ends
/// it early.
pub fn end_drag(ui: &egui::Ui, id: egui::Id) {
    ui.data_mut(|d| d.remove_temp::<Opened>(id));
}
