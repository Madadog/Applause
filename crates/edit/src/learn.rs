//! **MIDI learn** — the hardware knob, and what happens when it moves.
//!
//! Two things: making a [`CcBinding`] in the document *do* something, and
//! letting one be made by turning the knob instead of by typing its number.
//!
//! # A bound knob is a fader that is not on the screen
//!
//! That sentence is the whole design. Moving one issues the identical command
//! the on-screen fader issues, through the identical path, so everything that
//! already watches that path keeps working without being told: the fader moves
//! under the pointer, an armed Touch lane records the move ([`crate::pass`]
//! reads the command stream, and "the recorder does not care who moved it" was
//! already the rule), undo sees one entry for the gesture, and the engine hears
//! it by the ordinary republish. The alternative — the audio thread applying
//! bindings to its own copy of the mixer — would be a second way for gain to
//! change, and every feature above would have to learn about both.
//!
//! # What a controller has instead of a release
//!
//! Nothing. A knob sends values while it turns and says nothing at all when the
//! hand comes off it, so the "no touch since the last tick means let go" rule a
//! pointer gets ([`crate::pass`]'s own docs, which predicted this module) would
//! end the pass in every gap between two messages — a controller sending thirty
//! a second against a screen drawing sixty would record a take made of
//! fragments. So a gesture here is held open for [`HOLD`] ticks past the last
//! message and the touch is *restated* while it is.
//!
//! It also decides the undo grouping, and one gesture covers every controller
//! rather than one each: two knobs moved together are two hands on one surface,
//! which is one thing the user did, and — more mundanely — there is one entry on
//! the undo stack to continue, so per-controller entries were never available.

use applause_model::automation::AutomationTarget;
use applause_model::track::Shelf;
use applause_model::document::Command;
use applause_model::ids::TrackId;
use applause_model::learn::{CcBinding, LearnCommand};
use applause_session::Session;

use crate::action::Outcome;
use crate::drive::{Done, Driver};

/// Ticks a gesture stays open after the last message from a bound controller.
///
/// Ticks and not milliseconds, because this crate has no clock — a frontend
/// calls [`Driver::cc_tick`] once per frame, so at sixty frames a second this is
/// half a second, and on a screen drawing at thirty it is a second.
/// The consequence of the wrong choice is mild in both directions: too short
/// chops one pass into two, too long merges two into one.
pub const HOLD: u32 = 30;

/// What the next controller to move will be bound to.
///
/// Machine-local and transient, like a record plan: which knob is being taught
/// is a fact about the next ten seconds, not a property of the piece. The
/// *result* is a document edit, and that is the part a collaborator opening the
/// project should find.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Arm {
    pub track: TrackId,
    pub target: AutomationTarget,
    /// The span the knob's full throw will cover.
    ///
    /// Carried on the arm rather than looked up, for the reason a lane carries
    /// its own ([`AutomationTarget::range`]): a plugin parameter's range is the
    /// plugin's to know and nothing below a frontend can ask. Whoever arms fills
    /// this in — from the target for a fader, from the plugin's own
    /// `ParamInfo` for a knob in the rack.
    pub min: f64,
    pub max: f64,
}

impl Arm {
    /// Arm on a control whose range the document states — gain, pan.
    pub fn on(track: TrackId, target: AutomationTarget) -> Self {
        let (min, max) = target.range();
        Self {
            track,
            target,
            min,
            max,
        }
    }
}

/// Live MIDI-learn state: what is being taught, and what is being turned.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Learn {
    /// The control waiting for a controller, if the user has asked to teach one.
    pub armed: Option<Arm>,
    /// Ticks left before the gesture in flight closes. Zero means none is.
    hold: u32,
    /// What each bound controller last drove, restated every tick the gesture
    /// stays open so a slow turn records as one pass rather than as a dashed
    /// line. Cleared when it closes.
    holding: Vec<(TrackId, AutomationTarget, f64)>,
}

impl Learn {
    /// Whether a gesture is in flight — a control surface is being touched.
    pub fn moving(&self) -> bool {
        self.hold > 0
    }

    /// The controls a hand is currently on, and where each stands.
    ///
    /// **One entry per control, never one per message** — that is the invariant
    /// worth stating, because the list is what `coast` restates every tick and
    /// an appending one would grow by sixty entries a second for as long as a
    /// knob was held. A surface may also read it to show which strips are being
    /// driven from outside, which is why it is public rather than a test hook.
    pub fn held(&self) -> &[(TrackId, AutomationTarget, f64)] {
        &self.holding
    }
}

/// The binding a controller triggers, if the document has one for it.
fn bound(doc: &applause_model::document::Document, cc: u8) -> Option<CcBinding> {
    doc.cc_bindings.iter().copied().find(|b| b.cc == cc)
}

impl Driver {
    /// One tick of the control surface: bind what is being taught, and move what
    /// is already bound. Called once a frame by a frontend, whether or not
    /// anything is bound or armed.
    ///
    /// The order matters and is the reverse of what it looks like it should be.
    /// **Learning consumes the move that taught it**: the knob that arrives
    /// while the user is being asked to turn one is the answer to the question,
    /// not also a value to apply, and applying it would slam whatever was just
    /// bound to wherever that knob happened to be sitting.
    pub fn cc_tick(&mut self, session: &mut Session) -> Done {
        let moved = session.moved_controllers();

        if let Some(arm) = self.learn.armed {
            if let Some(&(cc, _)) = moved.first() {
                return self.bind(session, arm, cc);
            }
        }

        let mut cmds = Vec::new();
        for (cc, value) in moved {
            let Some(b) = bound(session.document(), cc) else {
                continue;
            };
            let value = b.map_value(value);
            let Some(cmd) = crate::pass::move_to(session.document(), b.track, b.target, value)
            else {
                continue;
            };
            // Newest wins, per control: two messages from one knob in one frame
            // are a turn, and issuing both would ask the engine to render a
            // position the hand has already left.
            self.learn
                .holding
                .retain(|(t, g, _)| (*t, *g) != (b.track, b.target));
            self.learn.holding.push((b.track, b.target, value));
            cmds.push(cmd);
        }

        match cmds.is_empty() {
            // Nothing arrived. The gesture runs down, and while it does the
            // recorder is told the controls are still held — see [`HOLD`].
            true => self.coast(session.document()),
            false => self.drive(session, cmds),
        }
    }

    /// Bind the controller that just moved to what was armed, and stop waiting.
    fn bind(&mut self, session: &mut Session, arm: Arm, cc: u8) -> Done {
        self.learn.armed = None;
        let named = describe(session.document(), arm.track, arm.target);
        let mut done = self.apply(
            session,
            Outcome::command(LearnCommand::SetCcBinding {
                cc,
                track: arm.track,
                target: arm.target,
                min: arm.min,
                max: arm.max,
            }),
        );
        // The status is the whole feedback for this gesture: nothing on screen
        // moved, because binding a knob is not turning it.
        done.status = Some(match done.rejected().first() {
            Some(why) => format!("CC {cc} was not bound: {why}"),
            None => format!("CC {cc} now moves {named}"),
        });
        done
    }

    /// Apply this tick's moves, opening the gesture or continuing it.
    ///
    /// The first tick is its own undo entry and the rest amend it, exactly as a
    /// dragged fader does — and for the same reason, since that is what this is.
    /// Getting this backwards would be worse than it sounds: [`Session::
    /// edit_all_continuing`] on an empty stack mutates the document with nothing
    /// to undo, so a knob turned before any other edit would be unreachable by
    /// undo forever.
    fn drive(&mut self, session: &mut Session, cmds: Vec<Command>) -> Done {
        let opening = !self.learn.moving();
        self.learn.hold = HOLD;
        let out = Outcome::commands(cmds);
        // A knob says where it *is*, not how far it went, so it is not let
        // move a ride its lane is playing: the first message would shift the
        // whole of it by however far the knob happened to be from the lane.
        // It moves the control, as it always did, and a pass records it.
        self.as_played = true;
        let done = match opening {
            true => self.apply(session, out),
            false => self.amend(session, out),
        };
        self.as_played = false;
        done
    }

    /// A tick with no message in it: run the gesture down, holding the touch.
    fn coast(&mut self, doc: &applause_model::document::Document) -> Done {
        if !self.learn.moving() {
            return Done::default();
        }
        self.learn.hold -= 1;
        if self.learn.hold == 0 {
            self.learn.holding.clear();
            return Done::default();
        }
        self.hold_touches(doc);
        Done::default()
    }

    /// Restate every held control to the pass recorder, so a gap between two
    /// messages is not read as a release.
    fn hold_touches(&mut self, doc: &applause_model::document::Document) {
        if self.learn.holding.is_empty() {
            return;
        }
        let armed = crate::pass::armed(doc);
        if armed.is_empty() {
            return;
        }
        // Cloned out because `touch` borrows the recorder mutably; the list is
        // one entry per control a hand is on, so it is one or two.
        for (track, target, value) in self.learn.holding.clone() {
            self.pass.touch(&armed, track, target, value);
        }
    }
}

/// How a control reads in a sentence: "CC 7 now moves Bass gain".
///
/// A plugin parameter is named by its plugin and its number, because the
/// parameter's own name is the plugin's to say and this crate does not host
/// plugins — the same wall that makes a lane carry its range.
/// What an arm is waiting to bind, for a surface that has to say so.
pub fn describe_arm(doc: &applause_model::document::Document, arm: &Arm) -> String {
    describe(doc, arm.track, arm.target)
}

pub(crate) fn describe(
    doc: &applause_model::document::Document,
    track: TrackId,
    target: AutomationTarget,
) -> String {
    let name = doc.track(track).map_or("a track", |t| t.name.as_str());
    match target {
        AutomationTarget::TrackGain => format!("{name} gain"),
        AutomationTarget::TrackPan => format!("{name} pan"),
        AutomationTarget::TrackWidth => format!("{name} width"),
        AutomationTarget::TrackShelf { shelf: Shelf::Low } => format!("{name} low shelf"),
        AutomationTarget::TrackShelf { shelf: Shelf::High } => format!("{name} high shelf"),
        AutomationTarget::ShelfFrequency { shelf: Shelf::Low } => {
            format!("{name} low shelf frequency")
        }
        AutomationTarget::ShelfFrequency { shelf: Shelf::High } => {
            format!("{name} high shelf frequency")
        }
        AutomationTarget::PluginParam { processor, param } => {
            let plugin = doc
                .track(track)
                .and_then(|t| {
                    t.instrument
                        .iter()
                        .chain(t.fx.iter())
                        .find(|p| p.id == processor)
                })
                .map_or("a plugin".to_string(), |p| format!("{:?}", p.plugin));
            format!("{plugin} parameter {param} on {name}")
        }
        other => format!("{other:?} on {name}"),
    }
}
