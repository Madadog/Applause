//! Which key does what on a sheet.
//!
//! The numbers, the dot and the letters are as in the notation programs most
//! people have met. They hold only while a sheet has the keyboard, and the
//! letters only while notes are being written, so `b` still splits a clip and
//! `g` still changes the grid everywhere else. What is not here is the piano
//! roll's, whose notes these are: `Q` quantises, Ctrl+Up is an octave.

use applause_edit::keymap::{Binding, Key, KeyChord, Keymap, Mods, Named, Where};

use super::tools::LENGTHS;

pub fn bind(m: &mut Keymap) {
    let mut on = |scope, chord, verb: &str| m.bind(Binding::in_scope(chord, scope, verb));
    for (i, (_, verb, _)) in LENGTHS.iter().enumerate() {
        on(Where::Sheet, KeyChord::ch((b'1' + i as u8) as char), verb);
    }
    for (key, verb) in [
        ('0', "sheet.rest"),
        ('.', "sheet.dot"),
        ('t', "sheet.tie"),
        ('n', "sheet.toggle-writing"),
    ] {
        on(Where::Sheet, KeyChord::ch(key), verb);
    }
    on(Where::Sheet, KeyChord::ctrl('3'), "sheet.triplet");
    for (mods, key, verb) in [
        (Mods::NONE, Named::Up, "note.step-up"),
        (Mods::NONE, Named::Down, "note.step-down"),
        (Mods::SHIFT, Named::Up, "note.nudge-up"),
        (Mods::SHIFT, Named::Down, "note.nudge-down"),
        (Mods::NONE, Named::Right, "sheet.next-note"),
        (Mods::NONE, Named::Left, "sheet.previous-note"),
        (Mods::ALT, Named::Up, "note.string-up"),
        (Mods::ALT, Named::Down, "note.string-down"),
        (Mods::ALT, Named::Right, "note.nudge-right"),
        (Mods::ALT, Named::Left, "note.nudge-left"),
    ] {
        on(Where::Sheet, KeyChord::with(mods, key), verb);
    }
    for letter in 'a'..='g' {
        let verb = format!("sheet.write-{letter}");
        on(Where::Writing, KeyChord::ch(letter), &verb);
        // With Shift it joins the note before in a chord.
        let chord = KeyChord::new(Mods::SHIFT, Key::Char(letter));
        on(Where::Writing, chord, &format!("sheet.add-{letter}"));
    }
}
