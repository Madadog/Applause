//! **egui's keyboard, in the edit layer's vocabulary.**
//!
//! One translation, in one place. [`applause_edit::keymap`] defines chords in
//! terms of what a user would *write* in a bindings file — `ctrl+shift+z`,
//! `alt+g`, `f5` — and knows nothing about any toolkit. This is the adapter,
//! both ways, and it is deliberately the only file in the crate that mentions
//! [`egui::Key`].
//!
//! # A key is handled once
//!
//! Something other than the keymap often has the keyboard: a text field, a
//! dialog, the Preferences window waiting for a chord to bind. Each of them
//! reads its own keys, and while one is up the keymap must stand down, or the
//! key is handled twice — Backspace in a rename field deleting the selected
//! clip, Escape closing a dialog *and* leaving the piano roll. [`Held`] is the
//! answer to "who has it", decided in one place (`App::keyboard`), and
//! [`Typing::anywhere`] answers the text-field part by asking egui rather than
//! tracking its own idea of where the focus is.

use egui::{Context, Key as EKey, Modifiers};

use applause_edit::keymap::{Key, KeyChord, Keymap, Mods, Named, Where};
use applause_edit::Focus;

/// A chord as a menu shows it: `Ctrl+Shift+S`, `Space`, `F5`.
///
/// [`KeyChord`]'s own `Display` is what a bindings file says and a QA script
/// types — `ctrl+shift+s` — and has to stay that, because it is parsed back.
/// This is the same chord for someone reading a menu, who is looking for the
/// keys by the names printed on them.
pub fn label(chord: &KeyChord) -> String {
    let mut out = String::new();
    for (on, name) in [
        (chord.mods.ctrl, "Ctrl"),
        (chord.mods.alt, "Alt"),
        (chord.mods.shift, "Shift"),
        (chord.mods.meta, "Meta"),
    ] {
        if on {
            out.push_str(name);
            out.push('+');
        }
    }
    match chord.key {
        Key::Char(c) => out.extend(c.to_uppercase()),
        Key::Named(k) => {
            // The two that are two words.
            let name = k.to_string().replace("page", "page ");
            for word in name.split_inclusive(' ') {
                let mut letters = word.chars();
                out.extend(letters.next().into_iter().flat_map(char::to_uppercase));
                out.push_str(letters.as_str());
            }
        }
    }
    out
}

/// Whether a text field somewhere is taking keystrokes. Two sources: egui
/// knows about its own focused [`egui::TextEdit`]s, and the palette knows
/// whether it is taking typed input.
pub struct Typing;

impl Typing {
    /// Ask egui, plus whatever the caller knows.
    ///
    /// A focused *text field*, specifically: egui also focuses a button that
    /// Tab walked onto, and a stray Tab must not silence every shortcut until
    /// the next click.
    pub fn anywhere(ctx: &Context, palette_is_typing: bool) -> bool {
        palette_is_typing || ctx.text_edit_focused()
    }
}

/// Who besides the keymap has the keyboard this frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Held {
    /// Nobody: every key is the keymap's.
    Free,
    /// A window that closes on Escape is open. Every other key is still the
    /// keymap's — the transport keeps working with the plugin manager up.
    Escape,
    /// A text field, a modal dialog, or a shortcut being captured: no key is
    /// the keymap's.
    All,
}

/// Every chord pressed this frame, oldest first: presses only, repeats
/// included, so holding an arrow key nudges repeatedly.
///
/// # Ctrl+C, Ctrl+X and Ctrl+V are not keys
///
/// egui-winit turns them into [`egui::Event::Copy`], `Cut` and `Paste` and
/// sends **no** key event at all — and a Paste only when the system clipboard
/// holds some text. So they are read back into the chords a bindings file
/// names them by, or the keymap never sees them. A frame that has the key
/// event as well (a test, the QA script) takes it once.
pub fn pressed(ctx: &Context) -> Vec<KeyChord> {
    ctx.input(|i| {
        let mut out: Vec<KeyChord> = Vec::new();
        for e in &i.events {
            let chord = match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => key_of(*key).map(|key| KeyChord {
                    mods: mods_of(*modifiers),
                    key,
                }),
                egui::Event::Copy => Some(KeyChord::ctrl('c')),
                egui::Event::Cut => Some(KeyChord::ctrl('x')),
                egui::Event::Paste(_) => Some(KeyChord::ctrl('v')),
                _ => None,
            };
            let clipboard = matches!(
                e,
                egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)
            );
            match chord {
                Some(c) if clipboard && out.contains(&c) => {}
                Some(c) => out.push(c),
                None => {}
            }
        }
        out
    })
}

/// Escape with a drag under way means the drag: it is let go of with nothing
/// done, and Escape means nothing else. egui has already ended the drag by the
/// time anybody looks, so whoever sees `drag_stopped` asks [`abandoned`].
///
/// Before anything else reads this frame's keys.
pub fn abandon_drag(ctx: &Context) {
    let dragging = ctx.drag_stopped_id().is_some();
    if dragging && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, EKey::Escape)) {
        // Asked for first: the context is locked while its data is written.
        let (id, now) = (abandoned_id(ctx), ctx.cumulative_pass_nr());
        ctx.data_mut(|d| d.insert_temp(id, now));
    }
}

/// Whether the drag that stopped this frame was given up.
pub fn abandoned(ctx: &Context) -> bool {
    let id = abandoned_id(ctx);
    let at = ctx.data(|d| d.get_temp::<u64>(id));
    at == Some(ctx.cumulative_pass_nr())
}

fn abandoned_id(ctx: &Context) -> egui::Id {
    egui::Id::new("drag-abandoned").with(ctx.viewport_id())
}

/// Space and Enter that did something are nobody else's: egui presses whatever
/// button Tab last walked onto with them.
pub fn spent(ctx: &Context) {
    ctx.input_mut(|i| {
        i.events.retain(|e| {
            !matches!(e, egui::Event::Key { key: EKey::Space | EKey::Enter, pressed: true, .. })
        });
    });
}

/// Resolve this frame's keys against a keymap, returning the action ids to run,
/// minus whatever someone else is holding — see the module note.
///
/// `over` is what is laid over the focused surface with keys of its own.
pub fn actions(
    ctx: &Context,
    keymap: &Keymap,
    over: &[Where],
    focus: Focus,
    held: Held,
) -> Vec<String> {
    let escape = Key::Named(Named::Escape);
    pressed(ctx)
        .into_iter()
        .filter(|c| !(held == Held::Escape && c.key == escape))
        .filter_map(|c| {
            keymap
                .resolve_over(c, over, focus, held == Held::All)
                .map(str::to_string)
        })
        .collect()
}

/// A chord as egui would deliver it — the inverse of [`pressed`], for the QA
/// script, which presses keys from the inside (see [`crate::qa`]). `None` for
/// a key egui has no name for.
pub fn egui_chord(chord: &KeyChord) -> Option<(EKey, Modifiers)> {
    let key = EKey::ALL
        .iter()
        .copied()
        .find(|k| key_of(*k) == Some(chord.key))?;
    let m = chord.mods;
    let modifiers = Modifiers {
        alt: m.alt,
        ctrl: m.ctrl,
        shift: m.shift,
        mac_cmd: false,
        command: m.ctrl,
    };
    Some((key, modifiers))
}

fn mods_of(m: Modifiers) -> Mods {
    // `command` rather than `ctrl`, so a Mac's ⌘ and a PC's Ctrl are the same
    // binding — which is what a bindings file saying `ctrl+z` has to mean on
    // both.
    Mods {
        ctrl: m.command,
        alt: m.alt,
        shift: m.shift,
        meta: false,
    }
}

/// egui's key to ours. `None` for the keys a binding cannot name — the
/// modifiers themselves, and the platform's cut/copy/paste pseudo-keys, which
/// arrive as their own events and would otherwise fire twice.
fn key_of(k: EKey) -> Option<Key> {
    use EKey as E;
    Some(match k {
        E::A => Key::Char('a'),
        E::B => Key::Char('b'),
        E::C => Key::Char('c'),
        E::D => Key::Char('d'),
        E::E => Key::Char('e'),
        E::F => Key::Char('f'),
        E::G => Key::Char('g'),
        E::H => Key::Char('h'),
        E::I => Key::Char('i'),
        E::J => Key::Char('j'),
        E::K => Key::Char('k'),
        E::L => Key::Char('l'),
        E::M => Key::Char('m'),
        E::N => Key::Char('n'),
        E::O => Key::Char('o'),
        E::P => Key::Char('p'),
        E::Q => Key::Char('q'),
        E::R => Key::Char('r'),
        E::S => Key::Char('s'),
        E::T => Key::Char('t'),
        E::U => Key::Char('u'),
        E::V => Key::Char('v'),
        E::W => Key::Char('w'),
        E::X => Key::Char('x'),
        E::Y => Key::Char('y'),
        E::Z => Key::Char('z'),

        E::Num0 => Key::Char('0'),
        E::Num1 => Key::Char('1'),
        E::Num2 => Key::Char('2'),
        E::Num3 => Key::Char('3'),
        E::Num4 => Key::Char('4'),
        E::Num5 => Key::Char('5'),
        E::Num6 => Key::Char('6'),
        E::Num7 => Key::Char('7'),
        E::Num8 => Key::Char('8'),
        E::Num9 => Key::Char('9'),

        E::Minus => Key::Char('-'),
        E::Plus => Key::Char('+'),
        E::Equals => Key::Char('='),
        E::Comma => Key::Char(','),
        E::Period => Key::Char('.'),
        E::Slash => Key::Char('/'),
        E::Backslash | E::IntlBackslash => Key::Char('\\'),
        E::Semicolon => Key::Char(';'),
        E::Colon => Key::Char(':'),
        E::Quote => Key::Char('\''),
        E::Backtick => Key::Char('`'),
        E::OpenBracket => Key::Char('['),
        E::CloseBracket => Key::Char(']'),
        E::OpenCurlyBracket => Key::Char('{'),
        E::CloseCurlyBracket => Key::Char('}'),
        E::Pipe => Key::Char('|'),
        E::Questionmark => Key::Char('?'),
        E::Exclamationmark => Key::Char('!'),

        E::Escape => Key::Named(Named::Escape),
        E::Enter => Key::Named(Named::Enter),
        E::Tab => Key::Named(Named::Tab),
        E::Backspace => Key::Named(Named::Backspace),
        E::Delete => Key::Named(Named::Delete),
        E::Insert => Key::Named(Named::Insert),
        E::Space => Key::Named(Named::Space),
        E::ArrowLeft => Key::Named(Named::Left),
        E::ArrowRight => Key::Named(Named::Right),
        E::ArrowUp => Key::Named(Named::Up),
        E::ArrowDown => Key::Named(Named::Down),
        E::Home => Key::Named(Named::Home),
        E::End => Key::Named(Named::End),
        E::PageUp => Key::Named(Named::PageUp),
        E::PageDown => Key::Named(Named::PageDown),

        E::F1 => Key::Named(Named::F(1)),
        E::F2 => Key::Named(Named::F(2)),
        E::F3 => Key::Named(Named::F(3)),
        E::F4 => Key::Named(Named::F(4)),
        E::F5 => Key::Named(Named::F(5)),
        E::F6 => Key::Named(Named::F(6)),
        E::F7 => Key::Named(Named::F(7)),
        E::F8 => Key::Named(Named::F(8)),
        E::F9 => Key::Named(Named::F(9)),
        E::F10 => Key::Named(Named::F(10)),
        E::F11 => Key::Named(Named::F(11)),
        E::F12 => Key::Named(Named::F(12)),

        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drive a context with one key event and read back what came out.
    fn press(key: EKey, modifiers: Modifiers) -> Vec<KeyChord> {
        let ctx = Context::default();
        let input = egui::RawInput {
            events: vec![
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
                // A release, which must produce nothing, or every shortcut
                // would fire twice.
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers,
                },
            ],
            ..Default::default()
        };
        let mut out = Vec::new();
        let _ = ctx.run_ui(input, |ui| out = pressed(ui.ctx()));
        out
    }

    #[test]
    fn a_key_press_arrives_once_and_a_release_not_at_all() {
        let got = press(EKey::S, Modifiers::default());
        assert_eq!(got, vec!["s".parse::<KeyChord>().unwrap()]);
    }

    #[test]
    fn a_chord_round_trips_through_the_text_a_user_would_write() {
        // The bindings file is the contract: egui's ctrl+shift+z must arrive
        // as what `ctrl+shift+z` parses to.
        let cases = [
            (EKey::Z, Modifiers::COMMAND, "ctrl+z"),
            (
                EKey::Z,
                Modifiers::COMMAND | Modifiers::SHIFT,
                "ctrl+shift+z",
            ),
            (EKey::G, Modifiers::ALT, "alt+g"),
            (EKey::Space, Modifiers::default(), "space"),
            (EKey::ArrowLeft, Modifiers::default(), "left"),
            (EKey::Delete, Modifiers::default(), "delete"),
            (EKey::F5, Modifiers::default(), "f5"),
            (EKey::Num3, Modifiers::default(), "3"),
            (EKey::Slash, Modifiers::COMMAND, "ctrl+/"),
        ];
        for (key, modifiers, text) in cases {
            assert_eq!(
                press(key, modifiers),
                vec![text.parse::<KeyChord>().unwrap()],
                "{key:?} + {modifiers:?} should be `{text}`"
            );
        }
    }

    #[test]
    fn a_modifier_on_its_own_is_not_a_chord() {
        // Holding Ctrl before pressing the letter would otherwise resolve
        // `ctrl` to whatever `ctrl+<nothing>` happens to match.
        for k in [
            EKey::ControlLeft,
            EKey::ShiftRight,
            EKey::AltLeft,
            EKey::SuperLeft,
        ] {
            assert!(
                press(k, Modifiers::default()).is_empty(),
                "{k:?} produced a chord"
            );
        }
    }

    #[test]
    fn the_platforms_copy_key_does_not_fire_the_binding_twice() {
        // egui synthesises `Key::Copy` on some platforms *in addition to*
        // ctrl+c; taking both would run the action twice.
        assert!(press(EKey::Copy, Modifiers::default()).is_empty());
        assert!(press(EKey::Cut, Modifiers::default()).is_empty());
        assert!(press(EKey::Paste, Modifiers::default()).is_empty());
    }

    /// What a frame of these events reads as.
    fn events(events: Vec<egui::Event>) -> Vec<KeyChord> {
        let ctx = Context::default();
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut out = Vec::new();
        let _ = ctx.run_ui(input, |ui| out = pressed(ui.ctx()));
        out
    }

    #[test]
    fn the_clipboard_events_are_the_clipboard_chords() {
        // What egui-winit sends for ctrl+c, ctrl+x and ctrl+v: no key event,
        // only these. Without them the keymap never sees a copy or a paste.
        let chord = |s: &str| s.parse::<KeyChord>().unwrap();
        assert_eq!(events(vec![egui::Event::Copy]), vec![chord("ctrl+c")]);
        assert_eq!(events(vec![egui::Event::Cut]), vec![chord("ctrl+x")]);
        assert_eq!(
            events(vec![egui::Event::Paste("anything".into())]),
            vec![chord("ctrl+v")]
        );
        // And a frame with both the key and the event takes it once.
        let key = egui::Event::Key {
            key: EKey::C,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        assert_eq!(events(vec![key, egui::Event::Copy]), vec![chord("ctrl+c")]);
    }

    #[test]
    fn typing_is_whatever_egui_says_plus_the_palette() {
        let ctx = Context::default();
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(!Typing::anywhere(ui.ctx(), false), "nothing is focused");
            assert!(
                Typing::anywhere(ui.ctx(), true),
                "the palette's own filter counts"
            );
        });
    }
}
