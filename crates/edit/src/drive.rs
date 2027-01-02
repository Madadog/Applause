//! **The one module that touches a [`Session`]** — where the pure half stops.
//!
//! Everything else in this crate is a function of values: a selection, a
//! document, a grid, a chord. That is what makes it testable, and it is only
//! true because *applying* the result lives here and nowhere else.
//!
//! [`Driver`] is the whole join. It owns the client cursor and borrows a
//! session; [`Driver::run`] takes an action id and a captured value, resolves
//! it, and puts each third of the [`Outcome`] where it belongs:
//!
//! | | |
//! |---|---|
//! | `commands` | [`Session::edit_all`] — **one undo step**, however many. |
//! | `edits`    | [`EditState::absorb`], then a [`prune`](EditState::prune). |
//! | `requests` | performed here — or, when that fails, reported. |
//!
//! # The prune is not the action's job
//!
//! No action removes anything from the selection. A delete emits a command and
//! the cursor is made legal afterwards, against whatever the document turned
//! out to be — which is the same path an undo, a redo, a project load and a
//! second client's edit all arrive on. That is why there is exactly one call to
//! [`EditState::prune`] in the crate, and it is the line below.
//!
//! # A request that fails says so
//!
//! A file that will not read, a track that cannot be frozen: the reason is
//! reported rather than swallowed — [`Done::unavailable`] carries it and a
//! status bar prints it — because a menu item that does nothing and gives no
//! reason reads as a bug in the user's project.
//!
//! # Live automation rides the command stream
//!
//! An armed lane records whatever moves its target, and [`Driver::apply`] is
//! the one place every move goes past. So the recorder is fed from here rather
//! than from the fader: [`crate::pass::touched_by`] reads each command, and a
//! surface that sets a gain has automated a gain lane without being told that
//! gain lanes exist. [`Driver::pass_tick`] is the other half — one call a
//! frame, which samples, commits finished passes and tells the session which
//! lanes to stop driving.

use crate::many;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use applause_model::tuning::{Keys, Scale, Tuning, TuningCommand};
use applause_model::automation::AutomationCommand;
use applause_model::clip::AudioSource;
use applause_model::document::{Command, Event};
use applause_model::drums::MapRef;
use applause_model::ids::{ClipId, LaneId, ProcessorId, TrackId};
use applause_model::track::Track;
use applause_model::transport::{TransientCommand, TransportCommand};
use applause_music::drums::DrumMap;
use applause_session::{banks, samples::Place, Session};

use crate::action::{Ctx, Edit, Outcome, Registry, Request, Value};
use crate::clipboard::Origin;
use crate::pass::Recorder;

/// How long a fader let go of in Touch takes to come back to what its lane
/// held, in milliseconds — see [`Recorder::glide`].
const GLIDE_MS: u64 = 300;
use crate::EditState;

/// What running an action actually did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Done {
    /// The document deltas, for a view that folds rather than re-reads.
    pub events: Vec<Event>,
    /// Requests this build cannot perform, with the reason. Never silent.
    pub unavailable: Vec<String>,
    /// One line for a status bar: the action's own, or the first refusal.
    pub status: Option<String>,
    /// Processors whose editor the user asked for.
    ///
    /// The one request this crate resolves but cannot *perform*, and it is not
    /// a gap: a plugin editor is a window, and this crate has no windows. So the
    /// action names the processor — which is the part that takes a document and
    /// a selection to work out — and the frontend opens something. What it
    /// opens is its business: a generic slider box, the plugin's own GUI, or a
    /// line in a log for a client that has no screen at all.
    pub open_gui: Vec<ProcessorId>,
    /// A SoundFont that was to go into a sampler, for the user to say what of
    /// it. The answer is a [`Request::Sample`] with the path of that
    /// ([`applause_session::banks::place`]).
    pub choose: Option<Choose>,
}

/// What of a SoundFont is to go into the sampler on a track, and where in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choose {
    pub track: TrackId,
    pub bank: PathBuf,
    pub place: Place,
}

impl Done {
    /// Whether the document was refused anything. A rejection is not an error
    /// here — it is the model declining an edit, and the reason is already in
    /// the events — but a caller that wants to notice can.
    pub fn rejected(&self) -> Vec<&str> {
        self.events
            .iter()
            .filter_map(|e| match e {
                Event::Rejected { reason } => Some(reason.as_str()),
                _ => None,
            })
            .collect()
    }
}

/// Whether a batch opens an undo entry or continues the last one.
///
/// Private, and deliberately not a parameter on [`Driver::apply`]: a caller
/// choosing between two named methods has decided, and a caller passing
/// `false` has usually not.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Grouping {
    /// A gesture in its own right. Snapshots first.
    Own,
    /// More of the gesture already recorded.
    Continue,
    /// The same, and a pointer is doing it.
    Hand,
}

/// Where a client is in one project: what is selected and focused, the grid,
/// a pass being written, a control waiting to be taught.
///
/// A client with several projects open keeps one of these for each it is not
/// looking at and swaps them through [`Driver::swap_cursor`]. Everything else a
/// [`Driver`] holds — the registry, the folder archives are unpacked in — is
/// the client's, however many projects it has open.
#[derive(Default)]
pub struct Cursor {
    edit: EditState,
    pass: Recorder,
    learn: crate::learn::Learn,
    written: Vec<LaneId>,
    touched: Option<(applause_model::ids::TrackId, applause_model::automation::AutomationTarget)>,
    to_move: Option<(applause_model::ids::TrackId, applause_model::automation::AutomationTarget)>,
}

impl Cursor {
    /// Where a client starts in `session`: nothing selected, and the grids the
    /// project was saved with.
    pub fn on(session: &Session) -> Self {
        let mut cursor = Cursor::default();
        cursor.edit.read_grids(session.prefs());
        cursor
    }
}

/// The client cursor, plus the session it drives.
///
/// Holds the [`EditState`], the [`Registry`] and the scratch the pure layer
/// needs; borrows the [`Session`] per call so a frontend can keep owning it.
pub struct Driver {
    pub edit: EditState,
    pub registry: Registry,
    /// Live Touch/Latch/Write passes. Public because a lane's chip goes hot
    /// while one is running, which is a question about this client's state and
    /// nobody else's.
    pub pass: Recorder,
    /// The last control anything moved that a lane could drive: a fader, a
    /// pan, a mute, a send, a plugin's knob. What "automate the last thing I
    /// touched" means.
    pub touched: Option<(applause_model::ids::TrackId, applause_model::automation::AutomationTarget)>,
    /// The last of them that was not an LFO's or a macro's own number: what one of
    /// those is given to move, with a hand on it a moment ago or not.
    pub to_move: Option<(applause_model::ids::TrackId, applause_model::automation::AutomationTarget)>,
    /// What the hardware controllers are doing — see [`crate::learn`]. Public
    /// for the same reason `pass` is: whether a control is waiting to be taught
    /// is a question about this client and nothing else, and a surface has to be
    /// able to say so.
    pub learn: crate::learn::Learn,
    /// The mixers with motor faders that are this client's — see [`crate::surface`].
    pub surface: crate::surface::Surface,
    /// The controls being moved by hand while their lanes have them, for the
    /// gesture in progress — see [`crate::ops::lanes::Trim`].
    trims: Vec<crate::ops::lanes::Trim>,
    /// Set while a hardware controller's commands are applied, which are
    /// taken as played and never turned into a trim. See [`crate::learn`].
    pub(crate) as_played: bool,
    /// Bumped every run, so [`Ctx::rand`](crate::action::Ctx::rand) gives a
    /// different roll each time Humanize is pressed. See its doc for why this
    /// is an input and not a global.
    entropy: u64,
    /// Which lanes the session has been told are being written, so the moment a
    /// pass ends is the moment exactly one `end_write` is sent.
    written: Vec<LaneId>,
    /// Whether Save returns at once, with the writing still to be done
    /// ([`Session::begin_save`]), for a client that calls [`Session::poll`] and
    /// asks [`Session::take_saved`] how it went. Otherwise it waits for it.
    pub save_meanwhile: bool,
    /// Where archives are unpacked: each project opened gets a folder of its
    /// own under here. See [`Driver::set_work_dir`].
    work_dir: std::path::PathBuf,
    /// The folder this driver made up for that, which goes when it does —
    /// whether or not it is still the one in use.
    _own_work_dir: OwnFolder,
    /// How many projects have been opened, which names the next one's folder.
    opened: u32,
    /// The project the clipboard was copied in. Beside the clipboard rather
    /// than in it: the pure layer that makes a copy does not know which
    /// project it is in, and this does.
    origin: Origin,
}

/// A folder made up for one owner, removed when the owner goes.
struct OwnFolder(std::path::PathBuf);

impl Drop for OwnFolder {
    fn drop(&mut self) {
        // Usually it was never made: nothing is unpacked until an archive is
        // opened.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Driver {
    pub fn new() -> Self {
        // A folder nobody else has: not another driver in this process (tests
        // run side by side), and not another process. A project's audio is
        // read from where it was unpacked for as long as it is open, so with
        // one name for everybody two windows, or a window and a test run,
        // would play and then *save* each other's files.
        static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let own = std::env::temp_dir().join(format!(
            "applause-open-{}-{}",
            std::process::id(),
            MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        Self {
            edit: EditState::new(),
            registry: Registry::standard(),
            pass: Recorder::new(),
            touched: None,
            to_move: None,
            trims: Vec::new(),
            as_played: false,
            learn: crate::learn::Learn::default(),
            surface: crate::surface::Surface::default(),
            entropy: 0x243f_6a88_85a3_08d3,
            written: Vec::new(),
            save_meanwhile: false,
            work_dir: own.clone(),
            _own_work_dir: OwnFolder(own),
            opened: 0,
            origin: Origin::default(),
        }
    }

    /// Go so many steps of the history, and say what that undid or did again.
    fn step(&self, session: &mut Session, by: isize, done: &mut Done) -> Vec<Event> {
        let (states, now) = session.history().states();
        let to = now.saturating_add_signed(by).min(states.len() - 1);
        done.status = match now.abs_diff(to) {
            0 => None,
            n => {
                let first = now.min(to);
                let what = match n {
                    1 => crate::steps::what(states[first].document, states[first + 1].document),
                    n => format!("{n} steps"),
                };
                let did = if to < now { "Undid" } else { "Did again" };
                Some(format!("{did}: {what}"))
            }
        };
        session.step(by)
    }

    /// A folder for the next archive.
    fn unpack_into(&mut self) -> std::path::PathBuf {
        self.opened += 1;
        self.work_dir.join((self.opened - 1).to_string())
    }

    /// Save, and wait for it unless the client said it would not.
    fn save(&self, session: &mut Session, path: &Path, done: &mut Done) -> Result<(), String> {
        if self.save_meanwhile {
            session.begin_save(path);
            done.status = Some(format!("Saving {}…", name_of(path)));
            return Ok(());
        }
        let result = session.save(path);
        let failed = result.is_err();
        let path = path.to_path_buf();
        match complaint(&applause_session::Saved { path, result }) {
            Some(why) if failed => return Err(why),
            Some(why) => done.unavailable.push(why),
            None => {}
        }
        Ok(())
    }

    /// Unpack archives under `dir` from now on, and leave the folder to the
    /// caller: it is not removed when the driver goes.
    ///
    /// For the application, whose unpacked projects have to outlive a crash:
    /// an autosaved copy names its audio where the archive was unpacked, so
    /// the folder belongs in the cache (`applause_session::sources::unpack_dir`)
    /// and is cleared away on a *clean* exit, by the program that knows it was
    /// one. Everything else keeps the default, a temp folder of the driver's
    /// own that goes with it.
    pub fn set_work_dir(&mut self, dir: impl Into<std::path::PathBuf>) {
        self.work_dir = dir.into();
    }

    /// Where archives are being unpacked — for the program that set it, to
    /// clear away on the way out.
    pub fn work_dir(&self) -> &Path {
        &self.work_dir
    }

    /// Resolve an action and apply everything it decided.
    ///
    /// `None` if there is no such action — a keymap naming a verb this build
    /// does not have is a row to show in red, not a panic.
    pub fn run(&mut self, session: &mut Session, id: &str, value: Option<Value>) -> Option<Done> {
        self.entropy = self.entropy.wrapping_add(0x9e37_79b9_7f4a_7c15);

        // The document and the allocator are cloned out for the duration: an
        // action reads a document and mints ids, and it cannot borrow the
        // session mutably while the session is about to be edited. The clone
        // is a `Document`, which is plain data — this is the price of the pure
        // layer, and it is paid once per user gesture, not per frame.
        if matches!(id, "edit.copy" | "edit.cut" | "edit.duplicate")
            || crate::actions::drums::copies_plugins(id)
        {
            self.ask_the_plugins(session);
        }
        let doc = session.document().clone();
        let transient = *session.transient();
        let prefs = session.prefs().clone();
        let rate = session.document().rate(session.config().sample_rate as u32);
        let mut ids = session.ids().clone();

        // Everything the pure layer gets to see, assembled in one place, and no
        // `&mut Session` among it. Adding an input should feel like a decision.
        let out = {
            let mut ctx = Ctx::new(&self.edit, &doc, &mut ids);
            ctx.transient = transient;
            ctx.prefs = prefs;
            ctx.going = session.going();
            ctx.sample_rate = rate;
            ctx.entropy = self.entropy;
            ctx.from = self.copied_elsewhere(session);
            ctx.offers = Some(session.offers());
            ctx.value = value;
            self.registry.resolve(id, &mut ctx)?
        };
        // The ids the action minted are now spoken for, whether or not the
        // commands are accepted — reusing one would collide with a clip that
        // is about to exist.
        *session.ids() = ids;

        Some(self.apply(session, out))
    }

    /// Where the clipboard came from, if that is not the project `session`
    /// holds — what [`Ctx::from`] is.
    pub fn copied_elsewhere(&self, session: &Session) -> Option<&Origin> {
        (self.origin.project != session.identity()).then_some(&self.origin)
    }

    /// Make what is on the clipboard outlive the project it was copied in.
    /// Called when that project is about to be left or replaced.
    ///
    /// Everything on it is already its own but the recordings: a take not
    /// saved yet is audio in *that* session's memory, under a number only it
    /// knows. Each is given a file, as a save would, and the clipboard names
    /// the file. Not done at the copy, which would be a disk write per Ctrl+C
    /// for the sake of the rare one that travels.
    pub fn carry(&mut self, session: &mut Session) -> Result<(), String> {
        if self.copied_elsewhere(session).is_some() {
            return Ok(());
        }
        for source in self.edit.clipboard.sources_mut() {
            let AudioSource::Take(take) = *source else {
                continue;
            };
            match session.take_file(take) {
                Ok(Some(path)) => *source = AudioSource::File(path),
                // Audio the session itself has lost; the clip is silent there
                // and will be wherever it is pasted.
                Ok(None) => {}
                Err(e) => return Err(format!("could not write a copied recording: {e}")),
            }
        }
        Ok(())
    }

    /// Begin again in a project that has just been put in place of another:
    /// nothing selected and nothing focused. The clipboard stays, as it does
    /// between tabs, and so does what is this machine's.
    pub fn start_over(&mut self) {
        let clipboard = std::mem::take(&mut self.edit.clipboard);
        self.edit = EditState {
            clipboard,
            keep_pitch: self.edit.keep_pitch,
            groove: self.edit.groove,
            ..EditState::new()
        };
        self.touched = None;
        self.to_move = None;
    }

    /// Bring the selected tracks' plugins' own state into the document, as a
    /// save does, so that a copy of a track sounds like the track and not like
    /// the last save of it. Nothing is undoable or unsaved for it: it is what
    /// the plugin already was.
    fn ask_the_plugins(&self, session: &mut Session) {
        let chosen = self.edit.selection.tracks();
        let processors: Vec<ProcessorId> = session
            .document()
            .tracks
            .iter()
            .filter(|t| chosen.contains(t.id))
            .flat_map(|t| t.instrument.iter().chain(&t.fx))
            .map(|p| p.id)
            .collect();
        for processor in processors {
            session.capture_state(processor);
        }
    }

    /// Apply an [`Outcome`] that was resolved elsewhere — a drag that built its
    /// own commands, say, rather than an action.
    pub fn apply(&mut self, session: &mut Session, out: Outcome) -> Done {
        self.apply_as(session, out, Grouping::Own)
    }

    /// Apply an [`Outcome`] as a **continuation** of the gesture already on the
    /// undo stack: the document changes, nothing new is pushed.
    ///
    /// The second and later frames of a continuous gesture — a dragged fader,
    /// a dragged pan. The first frame goes through [`apply`](Self::apply), and
    /// the whole drag is then one entry. See
    /// [`Session::edit_all_continuing`].
    pub fn amend(&mut self, session: &mut Session, out: Outcome) -> Done {
        self.apply_as(session, out, Grouping::Continue)
    }

    /// [`amend`](Self::amend), from a pointer dragging at this moment. See
    /// [`Session::edit_all_by_hand`].
    pub fn drag(&mut self, session: &mut Session, out: Outcome) -> Done {
        self.apply_as(session, out, Grouping::Hand)
    }

    fn apply_as(&mut self, session: &mut Session, out: Outcome, group: Grouping) -> Done {
        let mut done = Done {
            status: out.status,
            ..Done::default()
        };

        // One undo step, however many commands it took.
        if !out.commands.is_empty() {
            let commands = Self::carrying(session, out.commands);
            let commands = self.following(session, commands);
            let (commands, trimmed) = self.by_hand(session, commands, group);
            if trimmed && done.status.is_none() {
                done.status = Some(
                    "Automated here, so the control moves the ride: all of it, or the stretch picked out"
                        .into(),
                );
            }
            self.feel(session.document(), &commands);
            done.events = match group {
                Grouping::Own => session.edit_all(commands),
                Grouping::Continue => session.edit_all_continuing(commands),
                Grouping::Hand => session.edit_all_by_hand(commands),
            };
        }
        self.edit.absorb(&out.edits);
        if out.edits.iter().any(|e| matches!(e, Edit::Clipboard(_))) {
            let rate = session.config().sample_rate as u32;
            let doc = session.document();
            self.origin = Origin::of(session.identity(), doc, doc.rate(rate));
        }

        for r in out.requests {
            match self.perform(session, r, &mut done) {
                Ok(events) => done.events.extend(events),
                Err(why) => {
                    done.unavailable.push(why.clone());
                    done.status.get_or_insert(why);
                }
            }
        }

        // **The one cleanup.** After everything, whatever caused it.
        self.edit.prune(session.document());
        self.follow_selection(session, &mut done);
        done
    }

    /// `cmds`, and with them what a clip moved along its track takes with it
    /// while the project's automation follows its clips
    /// ([`carry`](crate::ops::lanes::carry)).
    ///
    /// Here, under every way there is to move a clip — a drag, a nudge, to
    /// the playhead, onto the grid — or to stretch one, and none of them has
    /// to know. What is not a clip going somewhere with its contents is told
    /// apart by what else is in the batch
    /// ([`along`](crate::ops::lanes::along)); a batch that already rewrites
    /// lanes (time put into the song, or taken out) has moved them itself.
    fn carrying(session: &Session, mut cmds: Vec<Command>) -> Vec<Command> {
        if !session.prefs().lanes_follow
            || cmds.iter().any(|c| matches!(c, Command::Automation(_)))
        {
            return cmds;
        }
        let doc = session.document();
        cmds.extend(crate::ops::lanes::carry(doc, &crate::ops::lanes::along(doc, &cmds)));
        cmds
    }

    /// `cmds`, and with them what a clip **copied**, or **moved to another
    /// track**, takes with it while the project's automation follows its
    /// clips ([`follow`](crate::ops::lanes::follow)).
    ///
    /// A copy and a move across tracks both arrive as new clips, and a batch
    /// does not say what a new clip is a copy of. It is told here from what
    /// is known when it arrives:
    ///
    /// * as many clips removed as added, pair by pair the same length: each
    ///   was moved to another track;
    /// * nothing removed, and the clips added are the selected ones over
    ///   again, the same length and as many notes (Duplicate, Shift-drag, a
    ///   repeat): copies of the selection;
    /// * or they are the clipboard's clips, in this project: a paste, which
    ///   takes what is now where each clip was copied from.
    ///
    /// Anything else that adds a clip — drawing one, a split, a merge, a
    /// loop from the library — matches none of the three.
    fn following(&self, session: &mut Session, mut cmds: Vec<Command>) -> Vec<Command> {
        use crate::ops::lanes::Followed;
        use applause_model::clip::ClipCommand;
        use applause_model::ids::TrackId;
        use applause_time::MusicalTime;
        use applause_model::note::NoteCommand;
        if !session.prefs().lanes_follow {
            return cmds;
        }
        let added: Vec<(TrackId, applause_model::ids::ClipId, MusicalTime, MusicalTime)> = (cmds
            .iter())
        .filter_map(|c| match c {
            Command::Clip(ClipCommand::AddMidi { track, clip, start, len })
            | Command::Clip(ClipCommand::AddAudio { track, clip, start, len, .. }) => {
                Some((*track, *clip, *start, *len))
            }
            _ => None,
        })
        .collect();
        let other = |c: &Command| {
            matches!(
                c,
                Command::Automation(_) | Command::Clip(ClipCommand::Resize { .. } | ClipCommand::Move { .. })
            )
        };
        if added.is_empty() || cmds.iter().any(other) {
            return cmds;
        }
        let doc = session.document();
        let removed: Vec<_> = (cmds.iter())
            .filter_map(|c| match c {
                Command::Clip(ClipCommand::Remove { track, clip }) => {
                    let t = doc.track(*track)?;
                    let was = (t.clips.iter().map(|c| (c.start, c.len)))
                        .zip(t.clips.iter().map(|c| c.id))
                        .chain(
                            (t.audio_clips.iter().map(|c| (c.start, c.len)))
                                .zip(t.audio_clips.iter().map(|c| c.id)),
                        )
                        .find(|(_, id)| id == clip)?;
                    Some((*track, was.0 .0, was.0 .1))
                }
                _ => None,
            })
            .collect();
        let notes_in = |clip| {
            (cmds.iter())
                .filter(|c| matches!(c, Command::Note(NoteCommand::Add { clip: c, .. }) if *c == clip))
                .count()
        };
        let linked = |clip| {
            let is = |c: &Command| matches!(c, Command::Clip(ClipCommand::SetLink { clip: c, .. }) if *c == clip);
            cmds.iter().any(is)
        };
        let mut moved: Vec<Followed> = Vec::new();
        if !removed.is_empty() {
            if removed.len() != added.len() {
                return cmds;
            }
            for ((from_track, from, len), (onto, _, at, new_len)) in removed.iter().zip(&added) {
                if len != new_len {
                    return cmds;
                }
                moved.push(Followed {
                    track: *from_track,
                    from: *from,
                    to: *from + *len,
                    onto: *onto,
                    at: *at,
                    lift: true,
                });
            }
        } else {
            let chosen = crate::ops::clips::of(doc, &self.edit.selection);
            let copies_of_chosen = !chosen.is_empty()
                && added.len() % chosen.len() == 0
                && added.iter().enumerate().all(|(i, (_, clip, _, len))| {
                    let src = &chosen[i % chosen.len()];
                    let notes = (doc.track(src.track))
                        .and_then(|t| t.clips.iter().find(|c| c.id == src.id))
                        .map(|c| c.notes.len());
                    // Linked, it is given its notes once it is there; and the last
                    // of a row of repeats may end early.
                    let whole = src.len == *len || *len < src.len && notes != Some(0);
                    whole && notes.is_none_or(|n| n == notes_in(*clip) || linked(*clip))
                });
            if copies_of_chosen {
                for (i, (onto, _, at, len)) in added.iter().enumerate() {
                    let src = &chosen[i % chosen.len()];
                    moved.push(Followed {
                        track: src.track,
                        from: src.start,
                        to: src.start + *len,
                        onto: *onto,
                        at: *at,
                        lift: false,
                    });
                }
            } else if let (crate::clipboard::Clipboard::Clips(cb), true) = (
                &self.edit.clipboard,
                self.origin.project == session.identity(),
            ) {
                let pasted = cb.len() == added.len()
                    && cb.iter().zip(&added).all(|(c, (_, _, _, len))| c.len == *len);
                if !pasted {
                    return cmds;
                }
                for (c, (onto, _, at, len)) in cb.iter().zip(&added) {
                    moved.push(Followed {
                        track: c.track,
                        from: c.start,
                        to: c.start + *len,
                        onto: *onto,
                        at: *at,
                        lift: false,
                    });
                }
            }
        }
        if moved.is_empty() {
            return cmds;
        }
        let mut ids = session.ids().clone();
        let extra = crate::ops::lanes::follow(session.document(), &moved, &mut ids);
        *session.ids() = ids;
        cmds.extend(extra);
        cmds
    }

    /// Move the loop to whatever is selected, while automatic mode is on.
    ///
    /// Here rather than in the selection-changing actions because there is no
    /// such thing as *the* selection-changing action: a click on a clip, a
    /// rubber band, select-all, an arrow key and a delete all move it, and a
    /// mode that only some of them honoured would be a mode that works
    /// sometimes.
    ///
    /// Continued rather than applied: the loop moving is a consequence of the
    /// click, not a second thing the user did, and a click that costs an undo
    /// entry makes the undo stack useless within a minute.
    fn follow_selection(&mut self, session: &mut Session, done: &mut Done) {
        if !self.edit.looping.auto {
            return;
        }
        let doc = session.document().clone();
        let mut ids = session.ids().clone();
        let region = {
            let mut ctx = Ctx::new(&self.edit, &doc, &mut ids);
            ctx.transient = *session.transient();
            crate::actions::transport::region_from(&ctx)
        };
        let Some((start, end)) = region else { return };
        if doc.loop_region == Some((start, end)) {
            return;
        }
        done.events
            .extend(session.edit_all_continuing([TransportCommand::SetLoop { start, end }.into()]));
    }

    // -- live automation ---------------------------------------------------

    /// What a batch means where a control in it is one a lane has.
    ///
    /// A lane with points on it *is* its control: the fader's own value is
    /// not heard. So a command that moves such a control is turned into the
    /// edit of the lane it must have meant — the ride trimmed by as far as
    /// the control went ([`Trim`](crate::ops::lanes::Trim)), a switch
    /// flipped from the transport on ([`flip`](crate::ops::lanes::flip)) —
    /// unless a pass is being written from it, which is the recorder's. Says
    /// whether anything was.
    fn by_hand(
        &mut self,
        session: &Session,
        cmds: Vec<Command>,
        group: Grouping,
    ) -> (Vec<Command>, bool) {
        use crate::ops::lanes::{self, Trim};
        use applause_model::automation::AutoMode;
        if group == Grouping::Own {
            self.trims.clear();
        }
        if self.as_played {
            return (cmds, false);
        }
        let doc = session.document();
        // Almost every batch: nothing in it that a lane could have.
        let driven = |cmd: &Command| {
            let (track, target, value) = crate::pass::touched_by(doc, cmd)?;
            let (_, lane) = crate::ops::points::find(doc, lanes::on(doc, track, target)?)?;
            lane.drives().then_some((track, target, value, lane))
        };
        if !cmds.iter().any(|c| driven(c).is_some()) {
            return (cmds, false);
        }
        let (at, playing) = (session.transient().playhead, session.transient().playing);
        let sel = &self.edit.selection;
        let mut out = Vec::with_capacity(cmds.len());
        let mut any = false;
        for cmd in cmds {
            let Some((track, target, value, lane)) = driven(&cmd) else {
                out.push(cmd);
                continue;
            };
            // A pass is being written from this control, or is about to be.
            let passing = playing && lane.mode != AutoMode::Read;
            if passing || self.pass.is_recording(track, lane.id) {
                out.push(cmd);
                continue;
            }
            touch(&mut self.touched, &mut self.to_move, (track, target));
            let meant = if target.is_switch() {
                lanes::flip(doc, sel, track, target, at)
            } else {
                let held = self.trims.iter().find(|t| t.lane == lane.id).copied();
                let ramp = crate::actions::automation::ramp_for;
                let trim = held.or_else(|| Trim::begin(doc, sel, track, target, at, ramp));
                if let (None, Some(t)) = (held, trim) {
                    self.trims.push(t);
                }
                trim.and_then(|t| t.to(doc, value))
            };
            match meant {
                Some(meant) => {
                    any = true;
                    out.push(meant);
                }
                None => out.push(cmd),
            }
        }
        (out, any)
    }

    /// Report a batch of commands to the pass recorder.
    ///
    /// Every command, not only the ones a fader sends: what makes a lane record
    /// is that its *target* moved, and the recorder does not care who moved it.
    /// A batch with nothing automatable in it — almost all of them — costs one
    /// match per command and no allocation.
    fn feel(&mut self, doc: &applause_model::document::Document, cmds: &[Command]) {
        let armed = crate::pass::armed(doc);
        for cmd in cmds {
            if let Some((track, target, value)) = crate::pass::touched_by(doc, cmd) {
                touch(&mut self.touched, &mut self.to_move, (track, target));
                if !armed.is_empty() {
                    self.pass.touch(&armed, track, target, value);
                }
            }
        }
    }

    /// What came of a recording that was being taken apart, if it is over now: its parts on
    /// tracks of their own, which are selected. To be asked once a frame.
    pub fn taken_apart(&mut self, session: &mut Session) -> Option<Done> {
        let made = match session.take_unmixed()? {
            Ok(made) => made,
            Err(why) => return Some(Done { status: Some(why), ..Done::default() }),
        };
        let doc = session.document().clone();
        let colours: Vec<_> = made.parts.iter().map(|_| session.new_track_colour()).collect();
        let (cmds, tracks) = crate::ops::unmix::laid_out(&doc, &made, &colours, session.ids());
        let mut held = crate::Selection::new();
        tracks.into_iter().for_each(|t| held.add_track(t));
        let said = "Taken apart. Together the parts sound as before, and each has a little of the \
                    others in it. The recording itself is muted";
        Some(self.apply(session, Outcome::selecting(cmds, held).saying(said)))
    }

    /// Advance the live passes one frame. Called once per frame by a frontend,
    /// whether or not anything is armed.
    ///
    /// Three things happen here and the order is deliberate:
    ///
    /// 1. The recorder samples at the playhead and hands back whatever ended.
    /// 2. Each finished pass is written as **one undo entry** — a whole take of
    ///    a fader is one thing the user did, exactly like a drag.
    /// 3. Only then does the lane go back under the program's control. Ending
    ///    the write first would republish the *old* automation for the frame
    ///    between the two, which is audible as a jump back.
    pub fn pass_tick(&mut self, session: &mut Session) -> Done {
        let mut done = Done::default();
        let armed = crate::pass::armed(session.document());
        let at = session.transient().playhead;
        let playing = session.transient().playing;
        // A third of a second at the tempo here, for a fader let go of to
        // come back in.
        let tempo = &session.document().tempo;
        let later = tempo.ticks_to_samples(at, 1000) + GLIDE_MS;
        self.pass.glide = tempo.samples_to_ticks(later, 1000) - at;
        let finished = self.pass.tick(at, playing, &armed);

        for f in &finished {
            done.events.extend(
                session.edit_all([AutomationCommand::WritePass {
                    track: f.track,
                    lane: f.lane,
                    start: f.start,
                    end: f.end,
                    points: f.points.clone(),
                    rest: Some(f.rest),
                }
                .into()]),
            );
        }
        if let Some(f) = finished.last() {
            done.status = Some(match finished.len() {
                1 => format!("Wrote {}", many(f.points.len(), "automation point")),
                n => format!("Wrote {n} automation passes"),
            });
        }

        // Tell the session what changed, and only what changed: `begin_write`
        // and `end_write` republish the program, so calling them for a lane
        // that was already in that state would recompile the graph every frame
        // of every pass.
        let writing = self.pass.writing();
        for lane in self.written.iter().filter(|l| !writing.contains(l)) {
            session.end_write(*lane);
        }
        for lane in writing.iter().filter(|l| !self.written.contains(l)) {
            session.begin_write(*lane);
        }
        self.written = writing;

        if !done.events.is_empty() {
            self.edit.prune(session.document());
        }
        done
    }

    /// Change which project this client is in: `cursor` becomes the one in
    /// force, and what was in force is left in it.
    ///
    /// **The clipboard stays.** It is the client's, and the whole point of it
    /// with two projects open is to be carried from one to the other.
    pub fn swap_cursor(&mut self, cursor: &mut Cursor) {
        std::mem::swap(&mut self.edit, &mut cursor.edit);
        std::mem::swap(&mut self.edit.clipboard, &mut cursor.edit.clipboard);
        std::mem::swap(&mut self.pass, &mut cursor.pass);
        std::mem::swap(&mut self.learn, &mut cursor.learn);
        std::mem::swap(&mut self.written, &mut cursor.written);
        std::mem::swap(&mut self.touched, &mut cursor.touched);
        std::mem::swap(&mut self.to_move, &mut cursor.to_move);
    }

    fn perform(
        &mut self,
        session: &mut Session,
        request: Request,
        done: &mut Done,
    ) -> Result<Vec<Event>, String> {
        use Request as R;
        Ok(match request {
            R::Play => transport(session, TransientCommand::Play),
            R::Stop => stop(session),
            R::TogglePlay => {
                let playing = session.transient().playing;
                match playing {
                    true => stop(session),
                    false => transport(session, TransientCommand::Play),
                }
            }
            R::Locate(at) => transport(session, TransientCommand::Locate { at }),
            R::GoOn(going) => {
                session.go_on(going);
                Vec::new()
            }
            R::Record(recording) => {
                transport(session, TransientCommand::SetRecording { recording })
            }
            R::Panic => {
                session.panic();
                Vec::new()
            }

            R::Undo => self.step(session, -1, done),
            R::Redo => self.step(session, 1, done),
            R::Step(by) => self.step(session, by, done),

            R::Prefs(cmd) => {
                session.prefer(cmd);
                // A grid lives in two places on purpose — the pref is the
                // saved copy, `EditState::snap` is the live one that also
                // carries the momentary bypass. Re-reading it here is what
                // keeps them equal when the change came from anywhere but an
                // action (a preferences screen, a project load).
                self.edit.read_grids(session.prefs());
                Vec::new()
            }
            R::ResetLoudness => {
                session.reset_loudness();
                Vec::new()
            }
            // The scan itself is not started here: it is the next picker
            // opening that does it, in the background, which is the only place
            // in a frontend where waiting for the disk is somebody's plan.
            R::RescanPlugins => {
                session.rescan_plugins();
                Vec::new()
            }
            R::RunApart(plugin) => {
                let apart = !session.apart().has(&plugin);
                session.set_plugin_apart(&plugin, apart);
                done.status = Some(match (apart, session.apart().every()) {
                    (true, _) => "It runs in a process of its own, with every copy of it".into(),
                    (false, false) => "It runs in Applause again".into(),
                    (false, true) => {
                        "It is not chosen any more, but every plugin runs in a process of \
                         its own"
                            .into()
                    }
                });
                Vec::new()
            }
            R::RunAllApart => {
                let every = !session.apart().every();
                session.set_every_plugin_apart(every);
                done.status = Some(match every {
                    true => "Every plugin runs in a process of its own".into(),
                    false => "Only the plugins you chose run in processes of their own".into(),
                });
                Vec::new()
            }
            R::RestartPlugin(processor) => {
                let was = session.troubles();
                let Some(was) = was.iter().find(|t| t.processor == processor) else {
                    return Err("nothing is wrong with that one".into());
                };
                if !was.restart {
                    return Err(format!("it cannot be started: {}", was.why));
                }
                let back = session.restart_plugin(processor);
                let now = session.troubles();
                done.status = Some(match now.iter().find(|t| t.processor == processor) {
                    Some(still) => return Err(format!("it did not start: {}", still.why)),
                    None if back == 1 => "Started again".into(),
                    None => format!("Started again, {back} copies of it"),
                });
                Vec::new()
            }
            // Nothing has happened yet: the binding is made by `cc_tick` when a
            // controller moves, which is the only moment there is anything to
            // bind it *to*.
            R::LearnCc(arm) => {
                let was = self.learn.armed.is_some();
                self.learn.armed = arm;
                done.status = match (arm, was) {
                    (Some(a), _) => Some(format!(
                        "Move a controller to bind it to {}",
                        crate::learn::describe(session.document(), a.track, a.target)
                    )),
                    // Only when there was something to cancel. Saying "stopped
                    // waiting" to a user who was not waiting is a status line
                    // reporting on itself.
                    (None, true) => Some("Stopped waiting for a controller".into()),
                    (None, false) => None,
                };
                Vec::new()
            }

            // Not `*session = Session::new(…)`, which was what this was and
            // which throws away the open soundcard, the open MIDI port and the
            // plugin catalogue along with the document. New is a project verb;
            // it must not unplug the studio. See `Session::new_project`.
            R::New => {
                self.carry(session)?;
                let events = session.new_project();
                self.start_over();
                events
            }
            R::Open(path) => {
                // A folder per project, not one per driver. An archive that
                // fails half-way would otherwise have overwritten some of the
                // files the project still open is playing; and clips copied
                // out of the last project still name its audio after this one
                // is open, so the earlier folders stay until the program ends.
                self.carry(session)?;
                let into = self.unpack_into();
                let events = session
                    .open(&path, &into)
                    .map_err(|e| format!("could not open {}: {e}", path.display()))?;
                // Every project numbers from 1: what was selected in the last
                // one would be something else in this.
                self.start_over();
                self.edit.read_grids(session.prefs());
                events
            }
            R::NewFrom(path) => {
                self.carry(session)?;
                let into = self.unpack_into();
                let events = session
                    .open_template(&path, &into)
                    .map_err(|e| format!("could not open {}: {e}", path.display()))?;
                self.start_over();
                self.edit.read_grids(session.prefs());
                done.status = Some(format!("A new project from {}", name_of(&path)));
                events
            }
            R::SaveTemplate(path) => {
                let report = session
                    .save_part(&path, applause_model::Document::clone)
                    .map_err(|e| format!("could not write {}: {e}", path.display()))?;
                done.unavailable.extend(missing(&report));
                done.status = Some(format!("Saved {} as a template", name_of(&path)));
                Vec::new()
            }
            R::SaveTracks { tracks, path } => {
                let report = session
                    .save_part(&path, |doc| crate::ops::tracks::sound_of(doc, &tracks))
                    .map_err(|e| format!("could not write {}: {e}", path.display()))?;
                done.unavailable.extend(missing(&report));
                done.status = Some(match tracks.len() {
                    1 => format!("Saved the track as {}", name_of(&path)),
                    n => format!("Saved {n} tracks as {}", name_of(&path)),
                });
                Vec::new()
            }
            R::AddTracks { path, after } => {
                let into = self.unpack_into();
                let from = applause_model::package::open(&path, &into)
                    .map_err(|e| format!("could not open {}: {e}", path.display()))?
                    .document;
                let mut ids = session.ids().clone();
                let doc = session.document();
                let here = (&doc.tempo, session.config().sample_rate as u32);
                let tracks = crate::ops::tracks::from_elsewhere(&from, here, &mut ids);
                let last = doc.tracks.iter().rposition(|t| after.contains(&t.id));
                let at = last.map_or(doc.tracks.len(), |i| i + 1);
                if tracks.is_empty() {
                    return Err(format!("{} has no tracks in it", name_of(&path)));
                }
                let mut selection = crate::Selection::new();
                for t in &tracks {
                    selection.add_track(t.id);
                }
                done.status = Some(match &tracks[..] {
                    [one] => format!("Added {}", one.name),
                    many => format!("Added {} tracks from {}", many.len(), name_of(&path)),
                });
                *session.ids() = ids;
                let events = session.edit_all(crate::ops::foreign::inserts(tracks, at));
                self.edit.selection = selection;
                events
            }
            R::Save => {
                // While a Save As is under way, the project is where that puts it.
                let on_its_way = session.saving_to().map(Path::to_path_buf);
                let Some(path) = on_its_way.clone().or(session.path().map(Path::to_path_buf))
                else {
                    return Err("this project has never been saved — use Save As".into());
                };
                if on_its_way.is_none() && !session.saves_in_place() {
                    return Err("this file is not one Applause saves over — use Save As".into());
                }
                self.save(session, &path, done)?;
                Vec::new()
            }
            R::SaveAs(path) => {
                self.save(session, &path, done)?;
                Vec::new()
            }

            R::Bounce {
                from,
                until,
                to,
                float,
            } => {
                let done_so = match float {
                    true => session.export_float(&to, from, until),
                    false => session.export(&to, from, until),
                };
                done_so.map_err(|e| format!("could not write {}: {e}", to.display()))?;
                done.status = Some(format!("Bounced to {}", to.display()));
                Vec::new()
            }

            R::ImportAudio { track, path, at, fit } => {
                let song = session.document().tempo.bpm_at_tick(at);
                let (events, was) = session.import_audio_at(track, &path, at, fit)?;
                let mut said = format!("Imported {}", name_of(&path));
                let now = session.document().tempo.bpm_at_tick(at);
                if (now / song - 1.0).abs() > 1e-6 {
                    said += &goes_at(now);
                } else if let Some(own) = was.map(|w| w.bpm).filter(|own| (own / song - 1.0).abs() > 1e-6) {
                    let short = |bpm: f64| (bpm * 100.0).round() / 100.0;
                    said += &format!(": its {} bpm brought to the song's {}", short(own), short(song));
                }
                if let Some(moved) = was.and_then(|w| w.in_words()) {
                    said += &format!(", and {moved} into its key");
                }
                done.status = Some(said);
                events
            }
            R::ImportFiles { track, paths, at, fit } => {
                let many = paths.len();
                let song = session.document().tempo.bpm_at_tick(at);
                let (events, failed, stems) = session.import_files(track, &paths, at, fit);
                let now = session.document().tempo.bpm_at_tick(at);
                let mut said = match &failed[..] {
                    [] if many == 1 => format!("Imported {}", name_of(&paths[0])),
                    [(path, why)] if many == 1 => return Err(format!("{}: {why}", name_of(path))),
                    [] => format!("Imported {many} files"),
                    [(path, why), ..] => {
                        let of = many - failed.len();
                        format!("Imported {of} of {many} files. {}: {why}", name_of(path))
                    }
                };
                if (now / song - 1.0).abs() > 1e-6 {
                    let goes = goes_at(now);
                    said += &if many > 1 { goes.replace("at its", "at their") } else { goes };
                }
                if let Some(bpm) = stems.sound_like {
                    let bpm = (bpm * 100.0).round() / 100.0;
                    said += &format!(
                        ". They go at about {bpm} bpm and begin beside the beat: \
                         Stretch ▸ Set the Song's Tempo from It, on the drums, brings the two together"
                    );
                }
                if stems.songs {
                    said += ". Right-click ▸ Songs in a Row puts them one after another, for a record";
                }
                if stems.sides > 0 {
                    said += ". What is called L or R is on its side";
                }
                done.status = Some(said);
                events
            }
            R::Stems { from, until, to } => {
                let written = session
                    .export_stems(&to, from, until)
                    .map_err(|e| format!("could not write stems to {}: {e}", to.display()))?;
                done.status = Some(format!(
                    "Exported {} to {}",
                    many(written.len(), "stem"),
                    to.display()
                ));
                Vec::new()
            }
            R::Freeze(track) => {
                let name = session
                    .document()
                    .track(track)
                    .map(|t| t.name.clone())
                    .unwrap_or_default();
                let events = session.freeze(track)?;
                done.status = Some(format!(
                    "Froze {name}: its instrument and effects are bypassed — undo to thaw"
                ));
                events
            }
            R::GlueAudio { record, with } => {
                let mut cmds = with;
                for r in record {
                    cmds.extend(session.glued(r.track, &r.clips, r.into)?);
                }
                session.edit_all(cmds)
            }
            R::LevelClips { clips, to } => {
                let cmds = session.levelled(&clips, to)?;
                let n = clips.len();
                done.status = Some(match (cmds.is_empty(), to) {
                    (true, _) => "They are that loud already".into(),
                    (_, applause_session::ClipLevel::Peak(to)) => {
                        format!(
                            "Normalised {} to {} dB",
                            many(n, "clip"),
                            crate::action::tidy(to.into())
                        )
                    }
                    _ => format!("{n} clips are as loud as one another"),
                });
                session.edit_all(cmds)
            }
            R::InARow { clips, gap } => {
                let (cmds, seconds) = session.in_a_row(&clips, gap)?;
                let seconds = seconds.round() as u64;
                done.status = Some(format!(
                    "{} in a row, {}:{:02} in all. Even Out Loudness makes them as loud as one \
                     another, and Export Audio has a file from each section",
                    many(clips.len(), "song"),
                    seconds / 60,
                    seconds % 60
                ));
                // What the next thing is done with.
                clips.iter().for_each(|(track, clip)| self.edit.selection.add_clip(*track, *clip));
                session.edit_all(cmds)
            }
            R::ShortenPauses { clips, longest } => {
                let pauses = session.pauses(&clips, longest)?;
                if pauses.is_empty() {
                    return Err(format!(
                        "no pause is longer than {} seconds (music among the clips never pauses: select the voices)",
                        crate::action::tidy(longest)
                    ));
                }
                let doc = session.document().clone();
                let rate = session.sample_rate() as u32;
                let samples = |t| doc.tempo.ticks_to_samples(t, rate);
                let tracks: BTreeSet<_> = clips.iter().map(|(track, _)| *track).collect();
                let tracks: Vec<_> = tracks.into_iter().collect();
                let cmds = crate::ops::time::take_out(&doc, &tracks, &pauses, true, session.ids(), samples);
                let gone = pauses.iter().map(|(a, b)| doc.tempo.seconds_at(*b) - doc.tempo.seconds_at(*a));
                let gone: f64 = gone.sum();
                done.status = Some(format!(
                    "Shortened {}: {gone:.1} seconds less on {}",
                    many(pauses.len(), "pause"),
                    many(tracks.len(), "track")
                ));
                session.edit_all(cmds)
            }
            R::RideClips { clips, much } => {
                let hand = applause_session::Hand { much, most: 12.0 };
                let rate = session.config().sample_rate as u32;
                let mut cmds = Vec::new();
                for (track, line) in session.ridden(&clips, hand)? {
                    let doc = session.document();
                    let its = doc.track(track).into_iter().flat_map(|t| &t.audio_clips);
                    let its = its.filter(|c| clips.contains(&(track, c.id)));
                    let its: Vec<_> = its.map(|c| (track, c.clone())).collect();
                    cmds.extend(crate::ops::levels::drawn(doc, rate, &its, &line));
                }
                done.status = Some(match cmds.len() {
                    0 => "They have that line already".into(),
                    n => format!("Drew the volume line of {}, to be changed by hand", many(n, "clip")),
                });
                session.edit_all(cmds)
            }
            R::MatchReference { asked } => {
                let (_, _, song) = session.loudness();
                // Anything under this is a song that has not begun.
                if !(song.is_finite() && song > -60.0) {
                    let why = "Play some of the song first: there is nothing yet to go by";
                    return match asked {
                        true => Err(why.into()),
                        false => {
                            done.status = Some(
                                "Added. Once the song has been played for a while, make the \
                                 reference as loud as it is"
                                    .into(),
                            );
                            Ok(Vec::new())
                        }
                    };
                }
                let cmds = session.references_at(song)?;
                done.status = Some(format!("The reference is as loud as the song: {song:.1} LUFS"));
                session.edit_all(cmds)
            }
            R::CutSilence { clips, below } => {
                let (cmds, left) = session.without_silence(&clips, below)?;
                done.status = Some(format!("Cut out the silence: {} left", many(left, "clip")));
                let had = |s: &Session| -> BTreeSet<ClipId> {
                    let on = |t: &&Track| clips.iter().any(|(of, _)| *of == t.id);
                    let tracks = s.document().tracks.iter().filter(on);
                    tracks.flat_map(|t| t.audio_clips.iter().map(|c| c.id)).collect()
                };
                let before = had(session);
                let events = session.edit_all(cmds);
                // What is left is what the next thing is for: to be made alike, or tuned.
                let made: Vec<_> = had(session).difference(&before).copied().collect();
                for &(track, _) in &clips {
                    let t = session.document().track(track).into_iter();
                    for c in t.flat_map(|t| t.audio_clips.iter()).filter(|c| made.contains(&c.id)) {
                        self.edit.selection.add_clip(track, c.id);
                    }
                }
                events
            }
            R::Tighten { clips, grid } => {
                use crate::ops::tighten;
                let ids: Vec<_> = clips.clips().iter().map(|(t, c)| (*t, c.id)).collect();
                let hits = session.hits_of(&ids)?;
                let (doc, rate) = (session.document(), session.sample_rate() as u32);
                let (moves, did) = tighten::targets(&doc.tempo, &hits, grid);
                let cmds = tighten::moved(doc, rate, &clips, &moves);
                let ms = |s: f64| (s * 1000.0).round();
                done.status = Some(match (did.on, cmds.is_empty()) {
                    (0, _) => "Nothing was heard in it that is near a line of the grid".into(),
                    (_, true) => "It is on the grid already".into(),
                    (on, false) => format!(
                        "{on} hits are on the grid now, moved by {} ms on average and {} at most{}",
                        ms(did.mean),
                        ms(did.most),
                        match did.between {
                            0 => String::new(),
                            n => format!("; {n} between its lines went along"),
                        }
                    ),
                });
                session.edit_all(cmds)
            }
            R::HearGroove { clips } => {
                use crate::ops::groove;
                let hits = session.struck_in(&clips)?;
                let tempo = &session.document().tempo;
                let hit = |&(at, hard): &(f64, f32)| groove::Hit {
                    at: applause_time::MusicalTime::from_beats(tempo.beat_at_seconds(at)),
                    hard,
                };
                let hits: Vec<_> = hits.iter().map(hit).collect();
                let heard = groove::of(tempo, &hits).ok_or("Too little is struck in it")?;
                done.status = Some(heard.said(tempo, hits[0].at, hits.len()));
                self.edit.groove = Some(heard);
                Vec::new()
            }
            R::GiveGroove { before, clips, groove } => {
                use crate::ops::tighten;
                let ids: Vec<_> = clips.clips().iter().map(|(t, c)| (*t, c.id)).collect();
                let hits = session.hits_of(&ids)?;
                let (doc, rate) = (session.document(), session.sample_rate() as u32);
                let to = |at| groove.line(&doc.tempo, at);
                let (moves, did) = tighten::targets_by(&doc.tempo, &hits, groove.step, to);
                let mut cmds = before;
                cmds.extend(tighten::moved(doc, rate, &clips, &moves));
                let ms = |s: f64| (s * 1000.0).round();
                done.status = Some(match did.on {
                    0 => "Nothing was heard in it that is near a line of the groove".into(),
                    on => format!(
                        "{on} hits are in the groove now, moved by {} ms on average and {} at most",
                        ms(did.mean),
                        ms(did.most),
                    ),
                });
                session.edit_all(cmds)
            }
            R::LineUp { lead, each } => {
                use crate::ops::tighten;
                let (mut cmds, mut off) = (Vec::new(), Vec::new());
                for clips in &each {
                    let ids: Vec<_> = clips.clips().iter().map(|(t, c)| (*t, c.id)).collect();
                    let moves = session.with_the_lead(lead, &ids)?;
                    let (doc, rate) = (session.document(), session.sample_rate() as u32);
                    cmds.extend(tighten::moved(doc, rate, clips, &moves));
                    off.extend(moves.iter().map(|(at, to)| (at - to).abs() * 1000.0));
                }
                let name = session.document().track(lead).map_or("", |t| &t.name);
                let most = off.iter().copied().fold(0.0, f64::max);
                let mean = off.iter().sum::<f64>() / off.len().max(1) as f64;
                done.status = Some(match (off.is_empty(), cmds.is_empty()) {
                    (true, _) => format!("Nothing in it was heard to be the same as on {name}"),
                    (_, true) => format!("It is together with {name} already"),
                    _ => format!(
                        "{} sounds are together with {name} now, moved by {mean:.0} ms on average \
                         and {most:.0} at most",
                        off.len()
                    ),
                });
                session.edit_all(cmds)
            }
            R::MatchTone { part } => {
                let (ours, theirs) = session.tones()?;
                let rate = session.sample_rate();
                let id = session.ids().processor();
                let doc = session.document();
                let (cmds, off) =
                    crate::ops::tone::matched(doc, rate, (&ours, &theirs), part, id);
                done.status = Some(match cmds.is_empty() {
                    true => "The song is as like the reference as eight bands make it".into(),
                    false => format!(
                        "An EQ at the beginning of the master brings the song {:.0} % of the way to \
                         the reference, from which it was {off:.1} dB off on average",
                        100.0 * part
                    ),
                });
                session.edit_all(cmds)
            }
            R::EvenMixes => {
                let (now, other) = session.both_mixes()?;
                let by = other - now;
                let db = session.document().master.strip.gain_db + by;
                done.status = Some(match by.abs() < 0.1 {
                    true => format!("Both mixes are equally loud: {now:.1} LUFS"),
                    false => {
                        let way = if by > 0.0 { "up" } else { "down" };
                        let by = by.abs();
                        format!("The master is turned {way} by {by:.1} dB: both mixes are at {other:.1} LUFS")
                    }
                });
                match by.abs() < 0.1 {
                    true => Vec::new(),
                    false => session.edit(applause_model::routing::RoutingCommand::SetMasterGain { db }),
                }
            }
            R::RoughLevels => {
                let loud = session.before_the_faders()?;
                let made = crate::ops::rough::rough(session.document(), &loud);
                if made.set == 0 {
                    return Err("there is no track whose fader could be set".into());
                }
                let mut said = match made.cmds.is_empty() {
                    true => "The faders are at rough levels already".to_string(),
                    false => format!("Rough levels for {} tracks, a place to begin from", made.set),
                };
                if !made.automated.is_empty() {
                    said += &format!("; left as automated: {}", made.automated.join(", "));
                }
                if !made.too_quiet.is_empty() {
                    said += &format!("; too quiet with the fader at the top: {}", made.too_quiet.join(", "));
                }
                done.status = Some(said);
                session.edit_all(made.cmds)
            }
            R::Unmix(clips) => {
                let name = session.begin_unmix(clips)?;
                done.status = Some(format!("Taking {name} apart. You can go on meanwhile"));
                Vec::new()
            }
            R::RemoveNoise(tracks) => {
                use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
                let plugin = PluginRef::Builtin(BuiltinId::NoiseRemover);
                let (mut cmds, mut said): (Vec<Command>, _) = (Vec::new(), Vec::new());
                for track in tracks {
                    let noise = session.noise_on(track)?;
                    let Some(t) = session.document().track(track) else {
                        continue;
                    };
                    said.push(format!("{:.0} dB on {}", noise.loud(), t.name));
                    let has = t.fx.iter().position(|f| f.plugin == plugin);
                    let params = has.map_or_else(Vec::new, |k| t.fx[k].params.clone());
                    let slot = PluginSlot::Fx(has.unwrap_or(0));
                    if has.is_none() {
                        let id = session.ids().processor();
                        cmds.push(PluginCommand::Insert { track, slot, id, plugin: plugin.clone() }.into());
                    }
                    let state = Some(noise.to_bytes().into());
                    let patch = Patch { params, state, sounds: Vec::new() };
                    cmds.push(PluginCommand::SetPatch { track, slot, patch }.into());
                }
                done.status = Some(format!(
                    "The noise is at {}. How far it is turned down is set in the Noise Remover",
                    said.join(", ")
                ));
                session.edit_all(cmds)
            }
            R::TuneVoice { clips, tones } => {
                use crate::ops::voice;
                let rate = session.sample_rate() as u32;
                let mut did = voice::Did::default();
                let mut cmds = Vec::new();
                for run in voice::runs(session.document(), rate, &clips) {
                    let heard = session.voice_of(&run[0].1.source)?;
                    let doc = session.document();
                    cmds.extend(voice::corrected(doc, rate, &run, &heard, tones, &mut did));
                }
                done.status = Some(did.said());
                session.edit_all(cmds)
            }
            R::SteadyVoice { clips, much } => {
                use crate::ops::voice;
                let rate = session.sample_rate() as u32;
                let (mut notes, mut cmds) = (0, Vec::new());
                for run in voice::runs(session.document(), rate, &clips) {
                    let heard = session.voice_of(&run[0].1.source)?;
                    cmds.extend(voice::each(session.document(), rate, &run, &heard, |n| {
                        n.steady = much;
                        notes += 1;
                    }));
                }
                done.status = Some(match notes {
                    0 => "No note is heard in it".into(),
                    n => format!("{} held {:.0}% steadier", many(n, "note"), much * 100.0),
                });
                session.edit_all(cmds)
            }
            R::OneTempo { clips, song, keep } => {
                use crate::ops::beat;
                let mut found = None;
                for these in beat::listened_to(session.document(), &clips) {
                    let ids: Vec<_> = these.iter().map(|(_, c)| c.id).collect();
                    found = session.beat_of(these[0].0, &ids)?.map(|heard| (these, heard));
                    if found.is_some() {
                        break;
                    }
                }
                let (these, heard) = found.ok_or("No steady beat was heard in it")?;
                let (doc, rate) = (session.document(), session.sample_rate() as u32);
                let (cmds, say) = match song {
                    true => beat::from_the_recording(doc, &clips, &these, &heard)?,
                    false => beat::to_the_song(doc, rate, &clips, &these, &heard, keep)?,
                };
                done.status = Some(match cmds.is_empty() {
                    true => "They are in time with one another already".into(),
                    false => say,
                });
                session.edit_all(cmds)
            }
            R::WriteNotes { clips, drums } => {
                use crate::ops::written;
                let mut heard = Vec::new();
                let mut sharp = 0.0;
                for at in clips {
                    let notes = match drums {
                        true => written::of_drums(&session.drums_of(at)?),
                        false => {
                            let melody = session.melody_of(at)?;
                            sharp = melody.sharp;
                            written::of_melody(&melody)
                        }
                    };
                    heard.push((at, notes));
                }
                let many: usize = heard.iter().map(|(_, notes)| notes.len()).sum();
                if many == 0 {
                    return Err(match drums {
                        true => "No drums were heard in it".into(),
                        false => "No melody was heard in it".into(),
                    });
                }
                done.status = Some(written::said(many, drums, sharp));
                let doc = session.document().clone();
                let cmds = written::down(&doc, &heard, drums, session.ids());
                session.edit_all(cmds)
            }
            R::Looper(ask) => {
                let events = session.looper(ask)?;
                done.status = session.loop_news();
                events
            }
            R::ExportMidi(path) => {
                session
                    .export_midi(&path)
                    .map_err(|e| format!("could not write {}: {e}", path.display()))?;
                done.status = Some(format!("Exported MIDI to {}", path.display()));
                Vec::new()
            }
            R::SaveSnippet { phrase, bpm, path } => {
                let name = name_of(&path);
                std::fs::write(&path, phrase.to_file(&name, bpm))
                    .map_err(|e| format!("could not write {}: {e}", path.display()))?;
                done.status = Some(format!("Saved {notes} as {name}", notes = many(phrase.notes.len(), "note")));
                Vec::new()
            }
            R::ExportScore(path) => {
                let doc = session.document();
                let heard = std::sync::Arc::new(crate::harmony::of(doc));
                let title = path
                    .file_stem()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                // As it is on the sheet: its clefs, its tablature and the tracks
                // that are shown, or all of them if none is.
                let mut want = crate::neck::everyone(doc, |t| session.prefs().staff(t));
                if want.is_empty() {
                    want = crate::score::everything(doc);
                }
                let mut score = crate::score::Score::default();
                score.look(doc, (0, 0), &heard, &want, &[], Default::default());
                let text = score.musicxml(doc, &title);
                std::fs::write(&path, text)
                    .map_err(|e| format!("could not write {}: {e}", path.display()))?;
                done.status = Some(format!("Exported the score to {}", path.display()));
                Vec::new()
            }
            R::ExportDawProject(path) => {
                let stays = session.export_daw_project(&path)?;
                let name = name_of(&path);
                done.status = Some(match &stays[..] {
                    [] => format!("Exported the whole song to {name}"),
                    stays => format!("Exported to {name}. Not in it: {}", stays.join("; ")),
                });
                Vec::new()
            }
            R::ImportDawProject(path) => {
                let (events, brought) = session.import_daw_project(&path)?;
                let said = format!("Imported {tracks} from {}", name_of(&path), tracks = many(brought.tracks, "track"));
                done.status = Some(match &brought.missing[..] {
                    [] => said,
                    missing => format!("{said}. Not here: {}", missing.join(", ")),
                });
                events
            }
            R::ImportMidi(path) => {
                let before = session.document().tracks.len();
                let events = session.import_midi(&path)?;
                let added = session.document().tracks.len() - before;
                done.status = Some(format!("Imported {tracks} from {}", name_of(&path), tracks = many(added, "track")));
                events
            }

            R::ImportMidiOnto { track, path, at } => {
                let events = session.import_midi_onto(&path, track, at)?;
                done.status = Some(format!("Imported {}", name_of(&path)));
                events
            }

            R::PluginDrumMap { tracks, of, name } => {
                let names = session.note_names(of);
                if names.is_empty() {
                    return Err(format!("{name} does not say what its notes are"));
                }
                let n = names.len();
                done.status = Some(format!("The {n} drums {name} has names for"));
                let doc = session.document().clone();
                let map = MapRef::own(DrumMap::of_names(&name, names));
                let cmds = crate::ops::drums::set_map(&doc, session.ids(), &tracks, &map);
                session.edit_all(cmds)
            }
            R::ImportDrumMap { tracks, path } => {
                let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", name_of(&path)))?;
                let text = String::from_utf8_lossy(&bytes);
                let map = DrumMap::read(&text, &name.unwrap_or_default())
                    .map_err(|e| format!("{}: {e}", name_of(&path)))?;
                done.status = Some(format!("Drum map: {}", map.name));
                let doc = session.document().clone();
                let map = MapRef::own(map);
                let cmds = crate::ops::drums::set_map(&doc, session.ids(), &tracks, &map);
                session.edit_all(cmds)
            }
            R::ExportDrumMap { path, text } => {
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", name_of(&path)))?;
                done.status = Some(format!("Wrote {}", name_of(&path)));
                Vec::new()
            }
            R::LoadTuning(path) => {
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", name_of(&path)))?;
                let text = String::from_utf8_lossy(&bytes);
                let wrong = |why: String| format!("{}: {why}", name_of(&path));
                let was = session.document().tuning.clone();
                let keys = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kbm"));
                let tuning = match (keys, was) {
                    (true, None) => {
                        return Err("a keyboard mapping lays a scale over the keys: choose a tuning first".into())
                    }
                    (true, Some(was)) => Tuning {
                        keys: Keys::read(&text).map_err(wrong)?,
                        ..was
                    },
                    (false, was) => {
                        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
                        let scale = Scale::read(&text, &name.unwrap_or_default()).map_err(wrong)?;
                        crate::actions::tuning::retuned(was.as_ref(), scale)
                    }
                };
                if let Some(why) = tuning.trouble() {
                    return Err(wrong(why));
                }
                done.status = Some(match keys {
                    true => format!("Keys laid out by {}", name_of(&path)),
                    false => format!("The song is tuned to {}", tuning.scale.name),
                });
                let tuning = Some(tuning);
                session.edit_all(vec![TuningCommand::Set { tuning }.into()])
            }
            R::SaveTuning { path, text } => {
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", name_of(&path)))?;
                done.status = Some(format!("Wrote {}", name_of(&path)));
                Vec::new()
            }
            R::LoadSound { processor, path } => {
                let sound = session.readable_audio(&path)?;
                let cmd = crate::ops::sounds::give(session.document(), processor, sound)?;
                done.status = Some(format!("Loaded {}", name_of(&path)));
                session.edit_all(vec![cmd])
            }
            R::LoadTable {
                processor,
                which,
                how,
                path,
            } => {
                let path = session.unpacked(&path)?;
                let table = applause_session::wavetables::from_file(&path, how)?;
                done.status = Some(format!("{}: {} frames", name_of(&path), table.long));
                let cmd = crate::ops::tables::give(session.document(), processor, which, table)?;
                session.edit_all(vec![cmd])
            }
            R::SaveTable {
                processor,
                which,
                path,
            } => {
                let table = crate::ops::tables::taken(session.document(), processor, which)?;
                applause_session::wavetables::to_file(&path, &table)?;
                done.status = Some(format!("Wrote {}", name_of(&path)));
                Vec::new()
            }
            R::TakeSoundApart { track, path } => {
                let path = session.unpacked(&path)?;
                let cmd = crate::actions::spectral::taken_apart(session.document(), track, &path)?;
                done.status = Some(format!("Took {} apart", name_of(&path)));
                session.edit_all(vec![cmd])
            }

            R::Sample {
                track,
                paths,
                place,
            } => {
                let mut paths = paths;
                if let Some(bank) = paths.iter().find(|p| banks::is_bank(p)).cloned() {
                    let Some(only) = banks::only(&bank)? else {
                        done.status = Some(format!("Choose an instrument of {}", name_of(&bank)));
                        done.choose = Some(Choose { track, bank, place });
                        return Ok(Vec::new());
                    };
                    paths = vec![only];
                }
                let (events, said) = session.sample(track, &paths, place)?;
                done.status = Some(said);
                events
            }
            R::SampleFile { path, cut } => {
                let (events, made, said) = session.sample_file(&path, cut)?;
                self.edit.selection.select_track(made);
                done.status = Some(said);
                events
            }
            R::SampleClip { track, clip } => {
                let (events, made) = session.sample_clip(track, clip)?;
                self.edit.selection.select_track(made);
                done.status = Some("A sampler of it is on a track of its own".into());
                events
            }
            R::ChopClip { track, clip } => {
                let (events, made) = session.chop_clip(track, clip)?;
                self.edit.selection.select_clip(made.track, made.clip);
                done.status = Some(format!(
                    "Cut into {} pieces on a track of their own; the recording itself is muted",
                    made.pieces
                ));
                events
            }
            R::ChangeKey { by, now, over } => {
                use crate::ops::key;
                struct Hearing<'a>(&'a mut Session, Vec<(applause_model::clip::AudioSource, bool)>);
                impl key::Ears for Hearing<'_> {
                    fn is_pitched(&mut self, clip: &applause_model::clip::AudioClip) -> bool {
                        let known = self.1.iter().find(|(source, _)| *source == clip.source);
                        known.map(|k| k.1).unwrap_or_else(|| {
                            let has = self.0.has_pitch(clip);
                            self.1.push((clip.source.clone(), has));
                            has
                        })
                    }
                    fn is_pieces(&mut self, track: &applause_model::track::Track) -> bool {
                        self.0.is_pieces(track)
                    }
                }
                let mut doc = session.document().clone();
                let heard = crate::harmony::of(&doc);
                let mut cmds = Vec::new();
                if let Some(span) = over {
                    let rate = session.config().sample_rate as u32;
                    let samples = |t| doc.tempo.ticks_to_samples(t, rate);
                    cmds = key::cuts(&doc, span, session.ids(), samples);
                    cmds.iter().for_each(|c| drop(doc.apply(c.clone())));
                }
                let mut ids = session.ids().clone();
                let moved = key::moved(&doc, by, over, &heard, &mut ids, &mut Hearing(session, Default::default()));
                *session.ids() = ids;
                if moved.clips == 0 {
                    return Err("There is nothing there with a pitch".into());
                }
                cmds.extend(moved.cmds);
                if over.is_none() {
                    cmds.extend(session.keys_of_plugins(by));
                }
                let place = over.map(|span| crate::actions::edit::in_words(&doc.tempo, span));
                done.status = Some(key::said(by, now, place, &moved.left));
                session.edit_all(cmds)
            }
            R::SamplerInTime { track } => {
                let (beat, name) = session.beat_of_sampler(track)?;
                let song = session.document().tempo.bpm_at_tick(applause_time::MusicalTime::ZERO);
                let bpm = crate::ops::beat::of_a_loop(beat.as_ref(), &name, song);
                done.status = Some(match bpm {
                    Some(bpm) => {
                        let bpm = crate::action::tidy((bpm * 100.0).round() / 100.0);
                        format!("It was recorded at {bpm} BPM, and plays in time with the song now")
                    }
                    None => "No steady beat was heard in it: set the tempo it was recorded at".into(),
                });
                session.edit_all(crate::actions::sampler::in_time(track, bpm))
            }

            // Not a gap either: resolved here, opened there. See
            // [`Done::open_gui`].
            R::OpenPluginGui(processor) => {
                done.open_gui.push(processor);
                Vec::new()
            }

            // Not a gap: this is the escape hatch working as designed. The
            // frontend registered the action and the frontend interprets it.
            R::App(verb) => return Err(format!("`{verb}` is the frontend's to perform")),
        })
    }
}

impl Default for Driver {
    fn default() -> Self {
        Self::new()
    }
}

/// What is said after the first loop of a song, which gave it its tempo.
fn goes_at(bpm: f64) -> String {
    let bpm = (bpm * 100.0).round() / 100.0;
    format!(": the song goes at its {bpm} bpm now")
}

/// A file's name, for a status line — the whole path is usually noise.
fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Transport commands report their own event type, which is not a document
/// delta — nothing to fold, so nothing to return.
fn transport(session: &mut Session, cmd: TransientCommand) -> Vec<Event> {
    session.transport(cmd);
    Vec::new()
}

/// Stop, and have record go off with it: the next press of Play is to listen to
/// what was recorded, not to record over it.
fn stop(session: &mut Session) -> Vec<Event> {
    let was = session.transient();
    let ends = was.playing && was.recording && !session.prefs().record_stays;
    session.transport(TransientCommand::Stop);
    if ends {
        session.transport(TransientCommand::SetRecording { recording: false });
    }
    Vec::new()
}

/// What there is to say of a save that has ended: why it could not be done, or
/// what it left out.
///
/// A save that dropped something is still a save; the report is the list of
/// reasons the project may not open elsewhere, and it belongs in front of the
/// user rather than in a return value nobody reads.
pub fn complaint(saved: &applause_session::Saved) -> Option<String> {
    match &saved.result {
        Err(e) => Some(format!("could not save to {}: {e}", saved.path.display())),
        Ok(report) if !report.is_complete() => Some(format!(
            "saved, but {} could not be packaged — the project will \
             not open elsewhere",
            many(report.unpackaged.len(), "audio source")
        )),
        Ok(_) => None,
    }
}

/// What a template or some saved tracks will not play when they are used.
fn missing(report: &applause_model::SaveReport) -> Option<String> {
    let n = report.unpackaged.len();
    (n > 0).then(|| format!("saved, but {} could not be packaged with it", many(n, "audio source")))
}

type Control = (applause_model::ids::TrackId, applause_model::automation::AutomationTarget);

fn touch(touched: &mut Option<Control>, to_move: &mut Option<Control>, now: Control) {
    *touched = Some(now);
    if !matches!(now.1, applause_model::automation::AutomationTarget::Mover { .. }) {
        *to_move = *touched;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::Request;
    use crate::{Focus, PianoTarget};
    use applause_model::clip::ClipCommand;
    use applause_model::ids::{ClipId, NoteId};
    use applause_model::note::NoteCommand;
    use applause_time::{MusicalTime, PPQN};

    const BEAT: i64 = PPQN;

    fn session() -> Session {
        Session::new(applause_session::Config {
            sample_rate: 48_000.0,
            ..applause_session::Config::default()
        })
    }

    fn text(path: &Path) -> Option<Value> {
        Some(Value::Text(path.display().to_string()))
    }

    #[test]
    fn each_project_opened_is_unpacked_in_a_folder_of_its_own() {
        // It was one folder for everything: every driver, in every process,
        // unpacked into `<tmp>/applause-open`, and the second project's files
        // landed on top of the first's.
        let dir = tempfile::tempdir().expect("a scratch folder");
        let (one, two) = (
            dir.path().join("one.applause"),
            dir.path().join("two.applause"),
        );
        let mut s = session();
        let mut d = Driver::new();
        d.run(&mut s, "track.add-midi", None).expect("registered");
        d.run(&mut s, "project.save-as", text(&one)).expect("saved");
        d.run(&mut s, "track.add-midi", None).expect("registered");
        d.run(&mut s, "project.save-as", text(&two)).expect("saved");
        assert!(one.is_file() && two.is_file(), "two archives to open");

        d.run(&mut s, "project.open", text(&one)).expect("opened");
        assert_eq!(s.document().tracks.len(), 1);
        d.run(&mut s, "project.open", text(&two)).expect("opened");
        assert_eq!(s.document().tracks.len(), 2);

        let work = d.work_dir().to_path_buf();
        let first = std::fs::read_to_string(work.join("0").join("project.json"))
            .expect("the first project, where it was unpacked");
        let second = std::fs::read_to_string(work.join("1").join("project.json"))
            .expect("the second, somewhere else");
        assert_ne!(first, second, "opening the second left the first alone");

        // And nobody else's: not another driver's, and not left behind.
        assert_ne!(Driver::new().work_dir(), work);
        drop(d);
        assert!(!work.exists(), "a driver's own folder goes when it does");
    }

    #[test]
    fn a_folder_the_driver_was_given_is_not_its_to_remove() {
        // The application's: an autosaved copy names its audio in there, and a
        // panic that unwound through the driver must not take it away.
        let dir = tempfile::tempdir().expect("a scratch folder");
        let archive = dir.path().join("song.applause");
        let given = dir.path().join("unpacked");
        let mut s = session();
        let mut d = Driver::new();
        d.set_work_dir(&given);
        d.run(&mut s, "track.add-midi", None).expect("registered");
        d.run(&mut s, "project.save-as", text(&archive))
            .expect("saved");
        d.run(&mut s, "project.open", text(&archive))
            .expect("opened");
        drop(d);
        assert!(given.join("0").join("project.json").is_file());
    }

    #[test]
    fn a_soundfont_is_loaded_by_path_and_changed_without_losing_the_slot() {
        use applause_model::plugin::PluginRef;
        let mut s = session();
        let mut d = Driver::new();
        d.run(&mut s, "track.add-midi", None).expect("registered");
        let instrument = |s: &Session| s.document().tracks[0].instrument.clone();

        // An empty (or other) slot gets a player.
        d.run(
            &mut s,
            "plugin.load-soundfont",
            text(Path::new("/banks/a.sf2")),
        )
        .expect("registered");
        let first = instrument(&s).expect("a player was inserted");
        assert_eq!(first.plugin, PluginRef::soundfont("/banks/a.sf2"));

        // A player gets a new file, and stays the same processor.
        d.run(
            &mut s,
            "plugin.load-soundfont",
            text(Path::new("/banks/b.sf2")),
        )
        .expect("registered");
        let second = instrument(&s).unwrap();
        assert_eq!(second.plugin, PluginRef::soundfont("/banks/b.sf2"));
        assert_eq!(second.id, first.id, "repointed, not replaced");

        // One undo step each.
        d.run(&mut s, "edit.undo", None).expect("registered");
        assert_eq!(instrument(&s).unwrap().plugin, first.plugin);
    }

    #[test]
    fn a_gesture_lands_in_the_document_the_session_owns() {
        let mut s = session();
        let mut d = Driver::new();

        d.run(&mut s, "track.add-midi", None).expect("registered");
        assert_eq!(s.document().tracks.len(), 1);
        let track = s.document().tracks[0].id;
        assert_eq!(
            d.edit.selection.track(),
            Some(track),
            "and the cursor followed"
        );

        // Undo goes through the session, because the history does.
        d.run(&mut s, "edit.undo", None).expect("registered");
        assert!(s.document().tracks.is_empty());
        assert!(d.edit.selection.is_empty(), "and the prune caught up");
    }

    #[test]
    fn several_commands_are_one_undo_step() {
        // The grouping the whole `Outcome.commands` shape exists for: a split
        // is a resize plus an add plus the notes moved across, and Ctrl+Z puts
        // the clip back in one press.
        let mut s = session();
        let mut d = Driver::new();
        d.run(&mut s, "track.add-midi", None).expect("registered");
        let track = s.document().tracks[0].id;
        let (clip, note) = (ClipId(50), NoteId(51));
        s.edit(ClipCommand::AddMidi {
            track,
            clip,
            start: MusicalTime::ZERO,
            len: MusicalTime(8 * BEAT),
        });
        // A note each side of the cut, so the split is four commands — resize
        // the head, add the tail, and move the far note across — and undoing
        // only the last would leave a clip that lost a note.
        for (n, at) in [(note, BEAT), (NoteId(52), 5 * BEAT)] {
            s.edit(NoteCommand::Add {
                track,
                clip,
                note: n,
                pitch: 60,
                start: MusicalTime(at),
                len: MusicalTime(BEAT),
                velocity: 0.8,
            });
        }
        d.edit.selection.select_clip(track, clip);
        d.run(&mut s, "transport.go-to-bar", Some(Value::Number(2.0)))
            .expect("registered");
        assert_eq!(s.transient().playhead, MusicalTime(4 * BEAT));

        let done = d
            .run(&mut s, "clip.split-at-playhead", None)
            .expect("registered");
        assert!(done.rejected().is_empty(), "{:?}", done.rejected());
        let clips = &s.document().track(track).expect("track").clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(
            clips.iter().map(|c| c.notes.len()).sum::<usize>(),
            2,
            "one note each side"
        );

        d.run(&mut s, "edit.undo", None).expect("registered");
        let clips = &s.document().track(track).expect("track").clips;
        assert_eq!(clips.len(), 1, "one press, one split undone");
        assert_eq!(
            clips[0].notes.len(),
            2,
            "and the note that moved came back with it"
        );
        assert_eq!(
            clips[0].len,
            MusicalTime(8 * BEAT),
            "at its original length"
        );
    }

    #[test]
    fn a_request_that_fails_says_so_out_loud() {
        // The failure mode this replaces: a menu item that does nothing and
        // gives no reason, which a user reads as a bug in their project.
        let mut s = session();
        let mut d = Driver::new();
        d.run(&mut s, "track.add-audio", None).expect("registered");

        let done = d
            .run(
                &mut s,
                "clip.import-wav",
                Some(Value::Text("/nowhere/nope.wav".into())),
            )
            .expect("registered");
        assert_eq!(done.unavailable.len(), 1);
        assert!(
            done.status
                .is_some_and(|s| s.starts_with("could not read /nowhere/nope.wav")),
            "the reason, not just a refusal"
        );
    }

    #[test]
    fn asking_for_a_plugin_editor_names_the_processor_rather_than_refusing() {
        // The crossing `Done::open_gui` exists for. This crate can resolve
        // "the second insert on the selected track" — that needs a document and
        // a selection — and cannot open a window. So the answer is the id, and
        // a caller that ignores it has decided not to have plugin editors
        // rather than been told it cannot.
        use applause_model::ids::ProcessorId;
        use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};

        let mut s = session();
        let mut d = Driver::new();
        d.run(&mut s, "track.add-midi", None).expect("registered");
        let track = s.document().tracks[0].id;
        let processor = ProcessorId(4242);
        s.edit(PluginCommand::Insert {
            track,
            slot: PluginSlot::Fx(0),
            id: processor,
            plugin: PluginRef::Builtin(applause_model::plugin::BuiltinId::Gain),
        });

        let mut sel = crate::Selection::new();
        sel.select_track(track);
        d.edit.selection = sel;

        let done = d
            .run(&mut s, "plugin.open-gui", Some(Value::Text("fx 1".into())))
            .expect("registered");
        assert_eq!(done.open_gui, vec![processor]);
        assert!(
            done.unavailable.is_empty(),
            "this is not a failure: {:?}",
            done.unavailable
        );
    }

    #[test]
    fn a_frontend_verb_comes_back_rather_than_being_swallowed() {
        use crate::action::{Action, Outcome};
        use applause_model::command::Category;

        let mut s = session();
        let mut d = Driver::new();
        d.registry.add(Action::new(
            "view.zen",
            "Zen Mode",
            Category::Project,
            |_| Outcome::request(Request::App("view.zen")),
        ));
        let done = d.run(&mut s, "view.zen", None).expect("registered");
        assert_eq!(
            done.unavailable,
            vec!["`view.zen` is the frontend's to perform"]
        );
    }

    #[test]
    fn the_transport_is_driven_but_never_undone() {
        let mut s = session();
        let mut d = Driver::new();
        d.run(&mut s, "transport.play-stop", None)
            .expect("registered");
        assert!(s.transient().playing);
        d.run(&mut s, "transport.play-stop", None)
            .expect("registered");
        assert!(!s.transient().playing);

        // A locate is not on the undo stack — there is no field on `Document`
        // for it to be on, which is the structural version of the rule.
        d.run(&mut s, "transport.go-to-bar", Some(Value::Number(9.0)))
            .expect("registered");
        assert_eq!(s.transient().playhead, MusicalTime(32 * BEAT));
        let done = d.run(&mut s, "edit.undo", None).expect("registered");
        assert!(done.rejected().is_empty());
        assert_eq!(
            s.transient().playhead,
            MusicalTime(32 * BEAT),
            "undo did not move it"
        );
    }

    #[test]
    fn the_grid_pref_and_the_live_grid_stay_equal() {
        let mut s = session();
        let mut d = Driver::new();
        for _ in 0..3 {
            d.run(&mut s, "edit.cycle-snap", None).expect("registered");
            assert_eq!(d.edit.snap.grid, s.prefs().snap, "the two copies agree");
        }
        d.run(&mut s, "edit.toggle-snap", None).expect("registered");
        assert_eq!(d.edit.snap.on, s.prefs().snap_on);
        assert!(!d.edit.snap.on);

        // A change from outside an action — a preferences screen — is picked up
        // the next time anything runs through `Request::Prefs`.
        s.prefer(applause_model::prefs::PrefsCommand::SetSnap {
            grid: MusicalTime(PPQN / 3),
        });
        d.run(&mut s, "edit.toggle-snap", None).expect("registered");
        assert_eq!(d.edit.snap.grid, MusicalTime(PPQN / 3));
    }

    #[test]
    fn an_unknown_action_is_none_and_not_a_panic() {
        let mut s = session();
        let mut d = Driver::new();
        assert!(d.run(&mut s, "nope.not-a-verb", None).is_none());
        assert!(s.document().tracks.is_empty());
    }

    #[test]
    fn an_id_is_never_handed_out_twice_even_after_an_undo() {
        // The allocator is cloned out of the session for the pure layer and
        // written back. If the clone were dropped — or if undo rewound it —
        // the next gesture would mint an id the document has used before, and
        // a stale selection or a folding client would silently point at the
        // wrong thing.
        let mut s = session();
        let mut d = Driver::new();

        d.run(&mut s, "track.add-midi", None).expect("registered");
        let first = s.document().tracks[0].id;
        d.run(&mut s, "track.add-audio", None).expect("registered");
        assert_ne!(first, s.document().tracks[1].id, "two adds, two ids");

        d.run(&mut s, "edit.undo", None).expect("registered");
        d.run(&mut s, "edit.undo", None).expect("registered");
        assert!(s.document().tracks.is_empty());

        d.run(&mut s, "track.add-midi", None).expect("registered");
        assert_ne!(
            s.document().tracks[0].id,
            first,
            "the id of the undone track is not reissued"
        );
    }

    #[test]
    fn a_delete_makes_the_cursor_legal_without_anyone_asking() {
        let mut s = session();
        let mut d = Driver::new();
        d.run(&mut s, "track.add-midi", None).expect("registered");
        let track = s.document().tracks[0].id;
        let (clip, note) = (ClipId(60), NoteId(61));
        s.edit(ClipCommand::AddMidi {
            track,
            clip,
            start: MusicalTime::ZERO,
            len: MusicalTime(4 * BEAT),
        });
        s.edit(NoteCommand::Add {
            track,
            clip,
            note,
            pitch: 60,
            start: MusicalTime::ZERO,
            len: MusicalTime(BEAT),
            velocity: 0.8,
        });
        d.edit.selection.select_clip(track, clip);
        d.edit.selection.add_note(clip, note);
        d.edit.focus = Focus::Piano(PianoTarget { track, clip });

        d.run(&mut s, "track.remove-selected", None)
            .expect("registered");
        assert!(d.edit.selection.dangling(s.document()).is_empty());
        assert_eq!(d.edit.focus, Focus::Arrange);
    }

    #[test]
    fn new_project_empties_the_document_without_unplugging_the_studio() {
        // A new project, not a new session: the open soundcard, the MIDI port
        // and the plugin scan belong to the machine, not to the project.
        //
        // The catalogue stands in for the machine here because it is the piece
        // a test can have without a soundcard — sealed on the way in, and a
        // session that replaced itself would arrive back at the unsealed
        // default.
        let mut s = session();
        s.set_catalogue(applause_session::Catalogue::builtins_only());
        let mut d = Driver::new();
        d.run(&mut s, "track.add-midi", None).expect("registered");
        assert!(!s.document().tracks.is_empty() && s.is_dirty());

        d.run(&mut s, "project.new", None).expect("registered");
        assert!(s.document().tracks.is_empty(), "New kept the old project");
        assert!(!s.is_dirty(), "an empty project has nothing to save");
        assert!(s.catalogue().is_scanned(), "New threw away the plugin scan");
        assert!(
            d.edit.selection.is_empty(),
            "and the cursor is in the new project"
        );
    }
}
