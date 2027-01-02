//! **The keymap** — chords to action ids, scoped by focus, and a file the user
//! can edit.
//!
//! # No frontend's key type
//!
//! [`Key`] is a `char` or a name, so the shortcut table can be tested without a
//! GUI, written to a file a human would recognise, and shared between
//! frontends. A frontend translates its own key events into one at the edge —
//! that translation is the only toolkit code in the path, and it is a `match`.
//!
//! # Scope is data
//!
//! A binding may name a [`Scope`]. A scoped binding wins over a global one when
//! the current [`Focus`] matches, which is how "the arrow keys nudge notes in
//! the piano roll and clips everywhere else" is expressed *as two rows in a
//! file*.
//!
//! Note that Delete is **not** scoped: `edit.delete` already dispatches on
//! focus (see [`crate::actions::edit`]), so one global row covers it. Scoping is
//! for chords that mean genuinely different *verbs*, not for verbs that mean
//! different things.
//!
//! # Typing wins
//!
//! [`Keymap::resolve`] takes a `typing` flag, and while it is set **nothing
//! resolves**. A text field owns every key it edits with, not only the letters:
//! Backspace and Delete, the arrows, Home and End, Enter and Escape, and the
//! Ctrl chords for undo, select-all and the clipboard. Let any of them through
//! and fixing a typo in a track name deletes the selected clip. A frontend
//! whose text field needs a key (a palette's Enter) reads it itself.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::focus::{Focus, Scope};

/// A key, named the way a person would name it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Key {
    /// A printable key, by the character it produces **unmodified and
    /// unshifted** — `a`, not `A`, and `1`, not `!`. Shift is in [`Mods`], so
    /// one binding cannot mean two things depending on layout state.
    Char(char),
    Named(Named),
}

/// The keys that have names rather than characters.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Named {
    Escape,
    Enter,
    Tab,
    Backspace,
    Delete,
    Insert,
    Space,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// `F1`–`F24`.
    F(u8),
}

impl Named {
    const NAMES: &'static [(&'static str, Named)] = &[
        ("escape", Named::Escape),
        ("enter", Named::Enter),
        ("tab", Named::Tab),
        ("backspace", Named::Backspace),
        ("delete", Named::Delete),
        ("insert", Named::Insert),
        ("space", Named::Space),
        ("left", Named::Left),
        ("right", Named::Right),
        ("up", Named::Up),
        ("down", Named::Down),
        ("home", Named::Home),
        ("end", Named::End),
        ("pageup", Named::PageUp),
        ("pagedown", Named::PageDown),
    ];
}

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Named::F(n) = self {
            return write!(f, "f{n}");
        }
        let name = Named::NAMES
            .iter()
            .find(|(_, k)| k == self)
            .map(|(n, _)| *n);
        f.write_str(name.unwrap_or("?"))
    }
}

impl FromStr for Named {
    type Err = KeyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim().to_ascii_lowercase();
        if let Some(n) = s.strip_prefix('f') {
            if let Ok(n) = n.parse::<u8>() {
                return match (1..=24).contains(&n) {
                    true => Ok(Named::F(n)),
                    false => Err(KeyError(format!("there is no F{n}"))),
                };
            }
        }
        Named::NAMES
            .iter()
            .find(|(n, _)| *n == s)
            .map(|(_, k)| *k)
            .ok_or_else(|| KeyError(format!("`{s}` is not a key")))
    }
}

/// The modifiers held with a key.
///
/// A struct of four `bool`s rather than a bitmask: a keymap is a file people
/// read, and `ctrl: true` in a debug dump beats `0b0001`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Super / Command / Windows.
    pub meta: bool,
}

impl Mods {
    pub const NONE: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: false,
        meta: false,
    };
    pub const CTRL: Mods = Mods {
        ctrl: true,
        ..Mods::NONE
    };
    pub const SHIFT: Mods = Mods {
        shift: true,
        ..Mods::NONE
    };
    pub const ALT: Mods = Mods {
        alt: true,
        ..Mods::NONE
    };
    pub const CTRL_SHIFT: Mods = Mods {
        ctrl: true,
        shift: true,
        ..Mods::NONE
    };

    /// Whether any modifier other than Shift is down.
    pub fn any(self) -> bool {
        self.ctrl || self.alt || self.meta
    }
}

/// A key plus its modifiers: one binding's left-hand side.
///
/// Written and parsed as `ctrl+shift+d`, `f5`, `space`. Stored in a keymap file
/// as that string, so a user editing one sees what they would say out loud.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct KeyChord {
    pub mods: Mods,
    pub key: Key,
}

/// A chord that could not be parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyError(pub String);

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for KeyError {}

impl KeyChord {
    pub fn new(mods: Mods, key: Key) -> Self {
        Self { mods, key }
    }

    /// A bare character key: `a`, `1`, `/`.
    pub fn ch(c: char) -> Self {
        Self::new(Mods::NONE, Key::Char(c.to_ascii_lowercase()))
    }

    pub fn named(k: Named) -> Self {
        Self::new(Mods::NONE, Key::Named(k))
    }

    pub fn ctrl(c: char) -> Self {
        Self::new(Mods::CTRL, Key::Char(c.to_ascii_lowercase()))
    }

    pub fn ctrl_shift(c: char) -> Self {
        Self::new(Mods::CTRL_SHIFT, Key::Char(c.to_ascii_lowercase()))
    }

    pub fn with(mods: Mods, k: Named) -> Self {
        Self::new(mods, Key::Named(k))
    }
}

impl fmt::Display for KeyChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A fixed order, so the same chord is always the same string — a
        // keymap file that reordered modifiers would produce duplicate rows
        // nothing could detect.
        for (on, name) in [
            (self.mods.ctrl, "ctrl"),
            (self.mods.alt, "alt"),
            (self.mods.shift, "shift"),
            (self.mods.meta, "meta"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        match self.key {
            Key::Char(c) => write!(f, "{c}"),
            Key::Named(k) => write!(f, "{k}"),
        }
    }
}

impl FromStr for KeyChord {
    type Err = KeyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.is_empty() {
            return Err(KeyError("an empty chord".into()));
        }
        // `ctrl++` — the last part is the `+` key itself, which splitting
        // naively turns into an empty token.
        let (head, tail) = match s.ends_with('+') {
            true => (&s[..s.len() - 1], "+".to_string()),
            false => match s.rsplit_once('+') {
                Some((h, t)) => (h, t.to_string()),
                None => ("", s.to_string()),
            },
        };

        let mut mods = Mods::NONE;
        for part in head.split('+').filter(|p| !p.is_empty()) {
            match part.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods.ctrl = true,
                "alt" | "option" => mods.alt = true,
                "shift" => mods.shift = true,
                "meta" | "super" | "cmd" | "command" | "win" => mods.meta = true,
                other => return Err(KeyError(format!("`{other}` is not a modifier"))),
            }
        }

        let key = match tail.chars().count() {
            1 => Key::Char(tail.chars().next().expect("one char").to_ascii_lowercase()),
            _ => Key::Named(tail.parse()?),
        };
        Ok(KeyChord { mods, key })
    }
}

impl Serialize for KeyChord {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for KeyChord {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Which surface a binding belongs to, as it appears in a keymap file.
///
/// A separate type from [`Scope`] because `Scope::Panel` carries a
/// `&'static str` that only the frontend that registered it can produce, and a
/// file has to round-trip.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Where {
    Arrange,
    Piano,
    Mixer,
    /// Notes shown as sheet music. The focus is the piano roll's, whose verbs
    /// work there too, so this is never a focus of its own: the frontend says
    /// when it is over the roll. See [`Keymap::resolve_over`].
    Sheet,
    /// The same while notes are being written, when the letters are notes.
    Writing,
    /// The looper's panel.
    Looper,
    /// A stretch of an automation lane, or some of its points, is what is
    /// selected. The focus is the arrangement's, so like a sheet this is
    /// never a focus of its own: the frontend says when. The arrow keys move
    /// the points then, and not the clips or the track selection.
    Points,
}

impl Where {
    fn matches(self, focus: Focus) -> bool {
        matches!(
            (self, focus.scope()),
            (Where::Arrange, Scope::Arrange)
                | (Where::Piano, Scope::Piano)
                | (Where::Mixer, Scope::Mixer)
                | (Where::Looper, Scope::Panel(crate::focus::LOOPER))
        )
    }
}

/// One row of the keymap.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Binding {
    pub chord: KeyChord,
    /// The action id this fires. Not validated against a registry here — a
    /// keymap outlives the binary that reads it, and dropping a row because
    /// this build has no such action would silently discard a user's file.
    /// [`Keymap::unknown`] reports them instead.
    pub action: String,
    /// `None` is global.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<Where>,
}

impl Binding {
    pub fn new(chord: KeyChord, action: impl Into<String>) -> Self {
        Self {
            chord,
            action: action.into(),
            scope: None,
        }
    }

    pub fn in_scope(chord: KeyChord, scope: Where, action: impl Into<String>) -> Self {
        Self {
            chord,
            action: action.into(),
            scope: Some(scope),
        }
    }
}

/// Chords to action ids.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Keymap {
    pub bindings: Vec<Binding>,
}

impl Keymap {
    pub fn empty() -> Self {
        Self::default()
    }

    /// What a chord means right now.
    ///
    /// A binding scoped to the focused surface beats a global one; among equals
    /// the **last** row wins, so a user's file appended to the defaults
    /// overrides them without having to delete anything.
    ///
    /// While `typing`, nothing resolves — see the module note.
    pub fn resolve(&self, chord: KeyChord, focus: Focus, typing: bool) -> Option<&str> {
        if typing {
            return None;
        }
        let matching = |want_scope: bool| {
            self.bindings
                .iter()
                .rfind(|b| {
                    b.chord == chord
                        && match b.scope {
                            Some(s) => want_scope && s.matches(focus),
                            None => !want_scope,
                        }
                })
                .map(|b| b.action.as_str())
        };
        matching(true).or_else(|| matching(false))
    }

    /// The same, where something is laid over the focused surface with keys of
    /// its own: those of `over` come first, the first of them before the rest.
    pub fn resolve_over(
        &self,
        chord: KeyChord,
        over: &[Where],
        focus: Focus,
        typing: bool,
    ) -> Option<&str> {
        if typing {
            return None;
        }
        (over.iter())
            .find_map(|w| (self.bindings.iter()).rfind(|b| b.chord == chord && b.scope == Some(*w)))
            .map(|b| b.action.as_str())
            .or_else(|| self.resolve(chord, focus, typing))
    }

    /// The chord to print beside an action in a menu — the last one bound to
    /// it, matching [`resolve`](Self::resolve)'s "last wins".
    ///
    /// A key that only holds over a sheet is printed if there is no other.
    pub fn chord_for(&self, action: &str) -> Option<KeyChord> {
        let over =
            |b: &Binding| matches!(b.scope, Some(Where::Sheet | Where::Writing | Where::Points));
        let find = |sheet: bool| {
            self.bindings
                .iter()
                .rfind(|b| b.action == action && over(b) == sheet)
        };
        find(false).or_else(|| find(true)).map(|b| b.chord)
    }

    /// The same, where `focus` has the keyboard: only a chord that would do this
    /// there. One that another surface has, or that means something else here, is
    /// not printed beside what it would not do.
    pub fn chord_for_in(&self, action: &str, focus: Focus) -> Option<KeyChord> {
        let does = |b: &&Binding| {
            b.action == action && self.resolve(b.chord, focus, false) == Some(action)
        };
        let laid_over =
            |b: &&Binding| matches!(b.scope, Some(Where::Sheet | Where::Writing | Where::Points));
        let here = self.bindings.iter().rfind(does);
        here.or_else(|| self.bindings.iter().rfind(|b| b.action == action && laid_over(b)))
            .map(|b| b.chord)
    }

    pub fn bind(&mut self, binding: Binding) {
        self.bindings.push(binding);
    }

    /// Rename every row whose action this build retired in favour of another
    /// (see [`crate::action::successor`]). Returns how many rows changed.
    ///
    /// Run on a keymap read from a file, so the old name is gone from the file
    /// the next time it is written rather than translated on every launch.
    pub fn upgrade(&mut self) -> usize {
        let mut n = 0;
        for b in &mut self.bindings {
            if let Some(new) = crate::action::successor(&b.action) {
                b.action = new.to_string();
                n += 1;
            }
        }
        n
    }

    /// Rows whose action this build does not have.
    ///
    /// A keymap is a file, so it can name a verb from a newer version or a
    /// frontend that is not loaded. That is not corruption and the row is kept;
    /// this is what a preferences screen shows in red.
    pub fn unknown(&self, registry: &crate::action::Registry) -> Vec<&Binding> {
        self.bindings
            .iter()
            .filter(|b| registry.get(&b.action).is_none())
            .collect()
    }

    /// Rows that will never fire because a later row in the same scope shadows
    /// them.
    ///
    /// Not an error either — appending an override is the intended way to
    /// change a binding — but a preferences screen greys the shadowed row, and
    /// it is what tells you why the key you just bound "did not work" when you
    /// bound it twice.
    pub fn shadowed(&self) -> Vec<&Binding> {
        self.bindings
            .iter()
            .enumerate()
            .filter(|(i, b)| {
                self.bindings[i + 1..]
                    .iter()
                    .any(|later| later.chord == b.chord && later.scope == b.scope)
            })
            .map(|(_, b)| b)
            .collect()
    }

    /// The default bindings.
    pub fn standard() -> Self {
        use Named::*;
        let mut m = Self::empty();
        let g = |m: &mut Self, chord: KeyChord, action: &str| m.bind(Binding::new(chord, action));

        // Transport.
        g(&mut m, KeyChord::named(Space), "transport.play-stop");
        g(&mut m, KeyChord::named(Home), "transport.rewind");
        g(&mut m, KeyChord::named(End), "transport.go-to-end");
        g(&mut m, KeyChord::ch(','), "transport.nudge-playhead-left");
        g(&mut m, KeyChord::ch('.'), "transport.nudge-playhead-right");
        g(&mut m, KeyChord::named(Enter), "transport.rewind");
        g(&mut m, KeyChord::ch('r'), "transport.record");
        let alt = |key| KeyChord::new(Mods::ALT, Key::Char(key));
        g(&mut m, alt('r'), "transport.cycle-passes");
        g(&mut m, KeyChord::ch('l'), "transport.toggle-loop");
        g(&mut m, KeyChord::ch('k'), "transport.toggle-metronome");
        g(
            &mut m,
            KeyChord::with(Mods::SHIFT, Escape),
            "transport.panic",
        );

        // History and the generic verbs. Global, because they mean the same
        // thing everywhere — `edit.*` resolves *what* from the focus itself.
        g(&mut m, KeyChord::ctrl('z'), "edit.undo");
        g(&mut m, KeyChord::ctrl_shift('z'), "edit.redo");
        g(&mut m, KeyChord::ctrl('y'), "edit.redo");
        g(&mut m, KeyChord::ctrl('x'), "edit.cut");
        g(&mut m, KeyChord::ctrl('c'), "edit.copy");
        g(&mut m, KeyChord::ctrl('v'), "edit.paste");
        g(&mut m, KeyChord::ctrl('d'), "edit.duplicate");
        g(&mut m, KeyChord::ctrl('a'), "edit.select-all");
        g(&mut m, KeyChord::ctrl_shift('a'), "edit.select-none");
        g(&mut m, KeyChord::named(Delete), "edit.delete");
        g(&mut m, KeyChord::named(Backspace), "edit.delete");
        // The same two verbs with Shift are about the song's time and not
        // what is in it.
        g(&mut m, KeyChord::ctrl_shift('d'), "edit.repeat-time");
        g(
            &mut m,
            KeyChord::with(Mods::CTRL_SHIFT, Delete),
            "edit.delete-time",
        );

        // The grids. G finds everything about them: finer, with Shift coarser,
        // and with Ctrl on or off. T and D are triplets and dots. In the roll
        // they are the notes' grid and everywhere else the timeline's.
        let shift = |key| KeyChord::new(Mods::SHIFT, Key::Char(key));
        for (chord, action, notes) in [
            (KeyChord::ch('g'), "edit.cycle-snap", "edit.cycle-quantize"),
            (alt('g'), "edit.cycle-snap-back", "edit.cycle-quantize-back"),
            (shift('g'), "edit.cycle-snap-back", "edit.cycle-quantize-back"),
            (KeyChord::ctrl('g'), "edit.toggle-snap", "edit.toggle-note-grid"),
        ] {
            g(&mut m, chord, action);
            m.bind(Binding::in_scope(chord, Where::Piano, notes));
        }
        // T is a tie on a sheet, so these two are not everybody's.
        for (key, action, notes) in [
            ('t', "edit.snap-triplet", "edit.note-grid-triplet"),
            ('d', "edit.snap-dotted", "edit.note-grid-dotted"),
        ] {
            m.bind(Binding::in_scope(KeyChord::ch(key), Where::Arrange, action));
            m.bind(Binding::in_scope(KeyChord::ch(key), Where::Piano, notes));
        }
        // Q puts what is selected on the grid it is drawn over.
        m.bind(Binding::in_scope(KeyChord::ch('q'), Where::Arrange, "clip.snap-to-grid"));

        // Project.
        g(&mut m, KeyChord::ctrl('s'), "project.save");
        g(&mut m, KeyChord::ctrl_shift('s'), "project.save-as");
        g(&mut m, KeyChord::ctrl('o'), "project.open");
        g(&mut m, KeyChord::ctrl('n'), "project.new");

        // Markers.
        g(&mut m, KeyChord::ch('m'), "marker.add-at-playhead");
        g(
            &mut m,
            KeyChord::with(Mods::CTRL, Right),
            "marker.go-to-next",
        );
        g(
            &mut m,
            KeyChord::with(Mods::CTRL, Left),
            "marker.go-to-previous",
        );
        // What the pedals that turn pages press.
        g(&mut m, KeyChord::named(PageDown), "section.go-next");
        g(&mut m, KeyChord::named(PageUp), "section.go-previous");

        // Clips.
        g(&mut m, KeyChord::ch('b'), "clip.split-at-playhead");
        g(&mut m, KeyChord::ctrl('j'), "clip.merge-selected");
        g(&mut m, KeyChord::ctrl('r'), "reference.toggle");
        g(
            &mut m,
            KeyChord::new(Mods::ALT, Key::Char('d')),
            "clip.duplicate-linked",
        );

        // W for Write: what the control reads now, held over the stretch
        // picked out or the loop.
        g(
            &mut m,
            KeyChord::new(Mods::CTRL_SHIFT, Key::Char('w')),
            "automation.write-current",
        );

        // The one place scope earns its keep: the arrow keys nudge whatever
        // the surface is *for*. Two rows in a file, and no run conditions.
        m.bind(Binding::in_scope(
            KeyChord::named(Left),
            Where::Arrange,
            "clip.nudge-left",
        ));
        m.bind(Binding::in_scope(
            KeyChord::named(Right),
            Where::Arrange,
            "clip.nudge-right",
        ));
        // Over a selection of automation, the arrows are that selection's:
        // along the lane, and up and down its values. Enter types a value.
        for (chord, action) in [
            (KeyChord::named(Left), "automation.nudge-points-left"),
            (KeyChord::named(Right), "automation.nudge-points-right"),
            (KeyChord::named(Up), "automation.nudge-up"),
            (KeyChord::named(Down), "automation.nudge-down"),
            (KeyChord::named(Enter), "automation.set-point-value"),
            (KeyChord::ch('s'), "automation.toggle-point-shape"),
        ] {
            m.bind(Binding::in_scope(chord, Where::Points, action));
        }
        for (chord, action) in [
            (KeyChord::named(Up), "track.select-previous"),
            (KeyChord::named(Down), "track.select-next"),
            (KeyChord::with(Mods::SHIFT, Up), "track.extend-up"),
            (KeyChord::with(Mods::SHIFT, Down), "track.extend-down"),
        ] {
            m.bind(Binding::in_scope(chord, Where::Arrange, action));
        }
        m.bind(Binding::in_scope(
            KeyChord::named(Left),
            Where::Piano,
            "note.nudge-left",
        ));
        m.bind(Binding::in_scope(
            KeyChord::named(Right),
            Where::Piano,
            "note.nudge-right",
        ));
        m.bind(Binding::in_scope(
            KeyChord::named(Up),
            Where::Piano,
            "note.nudge-up",
        ));
        m.bind(Binding::in_scope(
            KeyChord::named(Down),
            Where::Piano,
            "note.nudge-down",
        ));
        m.bind(Binding::in_scope(
            KeyChord::with(Mods::CTRL, Up),
            Where::Piano,
            "note.transpose-octave-up",
        ));
        m.bind(Binding::in_scope(
            KeyChord::with(Mods::CTRL, Down),
            Where::Piano,
            "note.transpose-octave-down",
        ));
        // Strokes, on a drum roll's hits (and any other notes). W is for the
        // weak ones: G is the grid's.
        for (key, action) in [
            ('a', "drums.accent"),
            ('w', "drums.ghost"),
            ('f', "drums.flam"),
            ('r', "drums.fill"),
        ] {
            let chord = KeyChord::new(Mods::SHIFT, Key::Char(key));
            m.bind(Binding::in_scope(chord, Where::Piano, action));
        }
        // The rest of a note, without the mouse: how long, how loud, a step
        // of the key, a push off the grid, and from one note to the next.
        for (mods, key, action) in [
            (Mods::SHIFT, Right, "note.lengthen"),
            (Mods::SHIFT, Left, "note.shorten"),
            (Mods::SHIFT, Up, "note.louder"),
            (Mods::SHIFT, Down, "note.softer"),
            (Mods::ALT, Up, "note.step-up"),
            (Mods::ALT, Down, "note.step-down"),
            (Mods::ALT, Right, "note.nudge-right-fine"),
            (Mods::ALT, Left, "note.nudge-left-fine"),
            (Mods::CTRL, Right, "note.bar-right"),
            (Mods::CTRL, Left, "note.bar-left"),
            (Mods::NONE, Tab, "note.select-next"),
            (Mods::SHIFT, Tab, "note.select-previous"),
        ] {
            m.bind(Binding::in_scope(
                KeyChord::with(mods, key),
                Where::Piano,
                action,
            ));
        }
        for (key, action) in [('2', "note.divide-2"), ('3', "note.divide-3"), ('4', "note.divide-4")] {
            let chord = KeyChord::new(Mods::ALT, Key::Char(key));
            m.bind(Binding::in_scope(chord, Where::Piano, action));
        }
        m.bind(Binding::in_scope(
            KeyChord::ch('i'),
            Where::Piano,
            "note.invert-up",
        ));
        m.bind(Binding::in_scope(
            KeyChord::new(Mods::SHIFT, Key::Char('i')),
            Where::Piano,
            "note.invert-down",
        ));
        m.bind(Binding::in_scope(
            KeyChord::ch('q'),
            Where::Piano,
            "note.quantize",
        ));
        // `m` is a marker everywhere else; in the roll it is the notes'.
        m.bind(Binding::in_scope(KeyChord::ch('m'), Where::Piano, "note.toggle-mute"));
        m.bind(Binding::in_scope(
            KeyChord::ch('l'),
            Where::Piano,
            "note.legato",
        ));

        m.bind(Binding::in_scope(KeyChord::ctrl('j'), Where::Piano, "note.glue"));
        m.bind(Binding::in_scope(KeyChord::ch('j'), Where::Piano, "note.phrase"));

        // The mixer's own letters, which would be transport keys anywhere else.
        m.bind(Binding::in_scope(
            KeyChord::ch('m'),
            Where::Mixer,
            "track.toggle-mute-selected",
        ));
        m.bind(Binding::in_scope(
            KeyChord::ch('s'),
            Where::Mixer,
            "track.toggle-solo-selected",
        ));
        m.bind(Binding::in_scope(
            KeyChord::ch('r'),
            Where::Mixer,
            "track.toggle-arm-selected",
        ));
        // The looper's tracks are rows and its slots are across.
        for (chord, action) in [
            (KeyChord::named(Enter), "looper.press"),
            (
                KeyChord::new(Mods::SHIFT, Key::Named(Enter)),
                "looper.scene",
            ),
            (KeyChord::named(Left), "looper.previous-slot"),
            (KeyChord::named(Right), "looper.next-slot"),
            (KeyChord::named(Up), "track.select-previous"),
            (KeyChord::named(Down), "track.select-next"),
            (KeyChord::named(Backspace), "looper.step-back"),
            (KeyChord::named(Delete), "looper.clear"),
            (KeyChord::ch('o'), "looper.overdub"),
            (KeyChord::ch('s'), "looper.stop"),
            (KeyChord::ch('x'), "looper.stop-all"),
            (KeyChord::ch('m'), "looper.mute"),
            (KeyChord::ch('f'), "looper.fade"),
            (KeyChord::ch('p'), "looper.put"),
            (KeyChord::ch('c'), "looper.capture"),
            (KeyChord::ch('1'), "looper.slot-1"),
            (KeyChord::ch('2'), "looper.slot-2"),
            (KeyChord::ch('3'), "looper.slot-3"),
            (KeyChord::ch('4'), "looper.slot-4"),
            (KeyChord::ch('5'), "looper.slot-5"),
            (KeyChord::ch('6'), "looper.slot-6"),
        ] {
            m.bind(Binding::in_scope(chord, Where::Looper, action));
        }

        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::Registry;
    use crate::focus::{PanelId, PianoTarget};
    use applause_model::ids::{ClipId, TrackId};

    fn piano() -> Focus {
        Focus::Piano(PianoTarget {
            track: TrackId(1),
            clip: ClipId(1),
        })
    }

    #[test]
    fn what_is_laid_over_a_surface_has_its_keys_first_and_the_rest_fall_through() {
        let mut m = Keymap::default();
        let g = KeyChord::ch('g');
        let mut on = |scope, action: &str| {
            m.bind(Binding {
                chord: g,
                action: action.into(),
                scope,
            })
        };
        on(None, "anywhere");
        on(Some(Where::Sheet), "sheet");
        on(Some(Where::Writing), "writing");
        let over = |w: &[Where]| m.resolve_over(g, w, piano(), false);
        assert_eq!(over(&[]), Some("anywhere"));
        assert_eq!(over(&[Where::Sheet]), Some("sheet"));
        assert_eq!(over(&[Where::Writing, Where::Sheet]), Some("writing"));
        assert_eq!(m.resolve_over(g, &[Where::Sheet], piano(), true), None);
        // And a surface with no sheet over it never hears of those keys.
        assert_eq!(m.resolve(g, piano(), false), Some("anywhere"));
    }

    #[test]
    fn a_chord_round_trips_through_the_string_a_user_would_write() {
        for s in [
            "a",
            "1",
            "/",
            "+",
            "space",
            "escape",
            "f5",
            "f12",
            "delete",
            "pageup",
            "ctrl+z",
            "ctrl+shift+z",
            "alt+f4",
            "ctrl+alt+shift+meta+q",
            "ctrl++",
            "shift+left",
        ] {
            let chord: KeyChord = s.parse().unwrap_or_else(|e| panic!("`{s}`: {e}"));
            assert_eq!(chord.to_string(), s, "`{s}` did not round-trip");
        }
        // Case and modifier order are normalised, so two spellings of one chord
        // cannot become two rows nothing can tell apart.
        assert_eq!("CTRL+Z".parse::<KeyChord>(), "ctrl+z".parse::<KeyChord>());
        assert_eq!(
            "shift+ctrl+z".parse::<KeyChord>(),
            "ctrl+shift+z".parse::<KeyChord>()
        );
        assert_eq!("cmd+s".parse::<KeyChord>(), "meta+s".parse::<KeyChord>());
        assert!("ctrl+nope".parse::<KeyChord>().is_err());
        assert!("hyper+z".parse::<KeyChord>().is_err());
        assert!("f99".parse::<KeyChord>().is_err());
        assert!("".parse::<KeyChord>().is_err());
    }

    #[test]
    fn a_keymap_is_a_file() {
        let m = Keymap::standard();
        let json = serde_json::to_string_pretty(&m).expect("serialize");
        assert!(
            json.contains("\"ctrl+z\""),
            "chords are written as chords:\n{json}"
        );
        assert!(json.contains("\"piano\""), "and scopes by name");
        let back: Keymap = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, m);
    }

    #[test]
    fn a_scoped_binding_shadows_the_global_one_only_where_it_applies() {
        // The whole point of scope, as an assertion: the piano roll eats the
        // arrow keys and does not eat Ctrl+Z.
        let m = Keymap::standard();
        let left = KeyChord::named(Named::Left);
        assert_eq!(
            m.resolve(left, Focus::Arrange, false),
            Some("clip.nudge-left")
        );
        assert_eq!(m.resolve(left, piano(), false), Some("note.nudge-left"));
        assert_eq!(
            m.resolve(left, Focus::Mixer, false),
            None,
            "the mixer has no timeline"
        );

        assert_eq!(
            m.resolve(KeyChord::named(Named::Up), piano(), false),
            Some("note.nudge-up")
        );
        assert_eq!(
            m.resolve(KeyChord::named(Named::Down), piano(), false),
            Some("note.nudge-down")
        );
        assert_eq!(
            m.resolve(KeyChord::with(Mods::CTRL, Named::Up), piano(), false),
            Some("note.transpose-octave-up")
        );
        assert_eq!(
            m.resolve(KeyChord::with(Mods::CTRL, Named::Down), piano(), false),
            Some("note.transpose-octave-down")
        );

        let undo = KeyChord::ctrl('z');
        for focus in [
            Focus::Arrange,
            piano(),
            Focus::Mixer,
            Focus::Panel(PanelId("prefs")),
        ] {
            assert_eq!(
                m.resolve(undo, focus, false),
                Some("edit.undo"),
                "{focus:?}"
            );
        }

        // The sharper case: a chord bound **both** ways. `m` drops a marker
        // everywhere and mutes the strip in the mixer, so the scoped row has
        // to beat the global one where it applies and lose everywhere else.
        let mute = KeyChord::ch('m');
        assert_eq!(
            m.resolve(mute, Focus::Mixer, false),
            Some("track.toggle-mute-selected")
        );
        assert_eq!(
            m.resolve(mute, Focus::Arrange, false),
            Some("marker.add-at-playhead")
        );
        assert_eq!(
            m.resolve(mute, piano(), false),
            Some("note.toggle-mute"),
            "and in the roll it is the notes'"
        );
        let arm = KeyChord::ch('r');
        assert_eq!(
            m.resolve(arm, Focus::Mixer, false),
            Some("track.toggle-arm-selected")
        );
        assert_eq!(
            m.resolve(arm, Focus::Arrange, false),
            Some("transport.record")
        );
    }

    #[test]
    fn nothing_fires_while_typing() {
        // Naming a track "bass" must not split a clip (b), move the playhead
        // (a) or cycle the snap grid (s).
        let m = Keymap::standard();
        assert_eq!(
            m.resolve(KeyChord::ch('b'), Focus::Arrange, false),
            Some("clip.split-at-playhead")
        );
        assert_eq!(m.resolve(KeyChord::ch('b'), Focus::Arrange, true), None);
        // And neither do the keys a text field edits with. Each of these is
        // bound — Backspace and Delete to `edit.delete`, Enter to the
        // transport, the arrows to nudges — and each belongs to the text.
        for chord in [
            KeyChord::named(Named::Space),
            KeyChord::named(Named::Backspace),
            KeyChord::named(Named::Delete),
            KeyChord::named(Named::Enter),
            KeyChord::named(Named::Home),
            KeyChord::named(Named::Left),
            KeyChord::ctrl('z'),
            KeyChord::ctrl('a'),
            KeyChord::ctrl('v'),
        ] {
            assert!(
                m.resolve(chord, Focus::Arrange, false).is_some(),
                "{chord} should be bound, or this proves nothing"
            );
            assert_eq!(
                m.resolve(chord, Focus::Arrange, true),
                None,
                "{chord} fired while typing"
            );
        }
    }

    #[test]
    fn appending_a_row_overrides_without_deleting_one() {
        let mut m = Keymap::standard();
        assert_eq!(
            m.resolve(KeyChord::ch('b'), Focus::Arrange, false),
            Some("clip.split-at-playhead")
        );
        m.bind(Binding::new(KeyChord::ch('b'), "clip.toggle-mute-selected"));
        assert_eq!(
            m.resolve(KeyChord::ch('b'), Focus::Arrange, false),
            Some("clip.toggle-mute-selected")
        );
        assert_eq!(
            m.shadowed().len(),
            1,
            "and the old row is reported, not silently kept"
        );
        assert_eq!(m.shadowed()[0].action, "clip.split-at-playhead");
    }

    #[test]
    fn every_standard_binding_names_an_action_that_exists() {
        // The failure this prevents is a shortcut that does nothing because of
        // a typo in a string — which is invisible until someone presses it.
        let m = Keymap::standard();
        let registry = Registry::standard();
        let unknown: Vec<&str> = m
            .unknown(&registry)
            .iter()
            .map(|b| b.action.as_str())
            .collect();
        assert!(unknown.is_empty(), "bound to nothing: {unknown:?}");
        assert!(
            m.shadowed().is_empty(),
            "and no default shadows another: {:?}",
            m.shadowed()
        );
    }

    #[test]
    fn a_keymap_keeps_a_row_it_does_not_understand() {
        // A file outlives the binary. Dropping the row would quietly delete a
        // binding for a plugin or a frontend that simply is not loaded today.
        let mut m = Keymap::empty();
        m.bind(Binding::new(
            KeyChord::ctrl('9'),
            "view.something-from-the-future",
        ));
        let json = serde_json::to_string(&m).expect("serialize");
        let back: Keymap = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, m);
        assert_eq!(back.unknown(&Registry::standard()).len(), 1);
        assert_eq!(
            back.resolve(KeyChord::ctrl('9'), Focus::Arrange, false),
            Some("view.something-from-the-future"),
            "and it still resolves — whether the action exists is the caller's problem"
        );
    }

    #[test]
    fn a_menu_can_ask_what_key_an_action_is_on() {
        let m = Keymap::standard();
        assert_eq!(m.chord_for("edit.undo"), Some(KeyChord::ctrl('z')));
        assert_eq!(
            m.chord_for("edit.undo").map(|c| c.to_string()).as_deref(),
            Some("ctrl+z")
        );
        assert_eq!(
            m.chord_for("clip.set-warp-selected"),
            None,
            "not everything is bound"
        );
        // Two rows fire redo; the menu shows the later one.
        assert_eq!(m.chord_for("edit.redo"), Some(KeyChord::ctrl('y')));
    }
}
