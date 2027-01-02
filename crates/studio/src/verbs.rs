//! **The frontend's own actions** — the `view.*` and `audio.*` verbs, and
//! the one `project.*` verb that is a window (`project.recent`).
//!
//! Zooming is not an edit. It changes no document, it is not undoable, and a
//! second client watching this session must not see it happen. So it does not
//! live in `applause-edit`.
//!
//! But it still has to be *in the registry*, because the registry is what the
//! palette lists, what the menu bar greys and what the keymap binds. That is
//! what [`Request::App`] is for: the edit layer carries the verb without
//! understanding it, and [`crate::app::App::perform_own`] is where it means
//! something.
//!
//! A test in `app.rs` (`every_frontend_verb_is_one_the_app_performs`) makes
//! sure no verb is offered in the palette and then does nothing.

use applause_edit::action::{Action, ActionParam, Outcome, Picking, Registry, Request};
use applause_model::command::Category;

/// Declare the frontend's verbs once, and derive both the table and the
/// registry entries from it.
///
/// A macro because [`Action::resolve`] is a plain `fn` pointer with nowhere to
/// capture an id; one non-capturing closure per verb is what a `fn` pointer can
/// be.
macro_rules! verbs {
    ($($id:literal => $title:literal),+ $(,)?) => {
        /// Every verb this frontend answers to, with the title a palette shows.
        pub const VERBS: &[(&str, &str)] = &[$(($id, $title)),+];

        /// Add them to a registry built by [`Registry::standard`].
        ///
        /// `Category::Project` throughout: the model's enum has no `View`, and
        /// adding one would put a frontend's vocabulary into the document's.
        pub fn install(r: &mut Registry) {
            $(
                r.add(Action::new($id, $title, Category::Project, |_| {
                    Outcome::request(Request::App($id))
                }));
            )+
            r.add(open_in_tab());
            r.add(save_point());
            score_pdfs(r);
        }
    };
}

verbs! {
    "view.zoom-in"        => "Zoom In",
    "view.zoom-out"       => "Zoom Out",
    "view.zoom-fit"       => "Zoom to Fit Project",
    "view.zoom-selection" => "Zoom to Selection",
    "view.taller-tracks"  => "Taller Tracks",
    "view.shorter-tracks" => "Shorter Tracks",
    "view.toggle-follow"  => "Follow Playhead",
    "view.toggle-mixer"   => "Show Mixer",
    // A matrix is two targets per gesture, which a palette prompt cannot
    // express. What comes *out* of it is ordinary `RoutingCommand`s.
    "view.toggle-routing" => "Routing Matrix",
    // The same as boxes and wires, and any channel's chain likewise. What comes
    // out of it is what the mixer's processor boxes say — see `graph`.
    "view.toggle-graph" => "Node Graph",
    "view.detach-graph" => "Node Graph in Its Own Window",
    "graph.track" => "Node Graph of the Selected Track",
    // The loop, the markers and the mixer scenes, listed.
    "view.toggle-locations" => "Locations",
    // Undo as a list: what each step did, and any of them a click away.
    "view.toggle-history" => "History of Edits",
    // The sidebar, turned to one of its browsers.
    "view.browse-projects" => "Browse Projects",
    "view.browse-samples"  => "Browse Samples",
    "clip.sounds-like-this" => "Find Sounds Like This",
    "view.browse-midi"     => "Browse MIDI Snippets",
    "view.browse-loops"    => "Browse Loops",
    "view.browse-files"    => "Browse Files",
    "view.browse-plugins"  => "Browse Plugins",
    // The library of drums, bass lines, chord parts and bands. What comes out
    // of it is ordinary clips, and `loop.*` in the edit layer is what can be
    // done to those — see `loops`.
    "view.edit-loop"       => "Edit Loop…",
    "view.detach-loop"     => "Loop Editor in Its Own Window",
    "loops.hear"           => "Hear the Loop, or Stop It",
    "loops.insert"         => "Insert the Loop",
    "loops.insert-apart"   => "Insert the Loop with a Track for Each Drum",
    "loops.randomise"      => "Randomise the Loop",
    "view.browser-view"    => "Browser as List or Tiles",
    "view.toggle-autoplay" => "Autoplay in the Browser",
    "view.stop-preview"    => "Stop the Preview",
    // What every track adds to a mix and every plugin does to a track — see
    // `visualiser`. The rest are about the picture, and what is in it.
    "view.toggle-visualiser" => "Visualiser",
    "view.detach-visualiser" => "Visualiser in Its Own Window",
    "visualiser.track" => "Visualise the Selected Track's Chain",
    "visualiser.freeze" => "Visualiser: Freeze the Picture",
    "visualiser.render" => "Visualiser: Render Instead of Listening",
    "visualiser.sample" => "Visualiser: Sample the Last Seconds onto a Track",
    "visualiser.sample-loop" => "Visualiser: Sample the Loop onto a Track",
    // Files and plugins to drag in. What comes out of a drop is ordinary
    // commands and requests — see `sidebar`.
    "view.toggle-sidebar" => "Browser",
    "view.toggle-looper"  => "Looper",
    // LFOs and macros, under the arrangement as the mixer and the looper are.
    "view.toggle-modulation" => "LFOs and Macros",
    // Words and remarks, saved with the song.
    "view.toggle-notepad" => "Notepad",
    "view.toggle-prompter" => "Lyrics Prompter",
    "lyrics.line-now"     => "Lyrics: This Line Begins Now",
    "lyrics.clear-times"  => "Lyrics: Forget When the Lines Begin",
    "view.detach-looper"  => "Looper in Its Own Window",
    "view.detach-mixer"   => "Mixer in Its Own Window",
    "view.detach-piano"   => "Piano Roll in Its Own Window",
    // `audio.*` is "this machine" rather than the project, and files under the
    // Settings menu: the device dialog, the preferences window and the plugin
    // manager are windows about this machine.
    "audio.settings"      => "Audio Device…",
    "audio.preferences"   => "Preferences…",
    "audio.shortcuts"     => "Shortcuts, Pads and Foot Switches…",
    "audio.plugins"       => "Plugin Manager…",
    // A list with dates and a search is a window, so it is this frontend's;
    // what comes out of it is an ordinary `project.open`.
    "project.recent"      => "Open Recent…",
    // The song on a page, as a band plays from it.
    "project.chord-sheet" => "Chord Sheet…",
    // What kind of file, how loud and how much of the song: a window.
    "project.export-audio" => "Export Audio…",
    "project.export-sounds" => "Export Each Sound as a File…",
    // Several projects open at once is something a window does — see
    // `app/projects.rs`.
    "project.new-tab"     => "New Tab",
    "project.close-tab"   => "Close Tab",
    "view.next-tab"       => "Next Tab",
    "view.previous-tab"   => "Previous Tab",
    // Two projects at once — see `app/panes.rs`.
    "view.split-right"    => "Split: Two Projects Side by Side",
    "view.split-down"     => "Split: Two Projects One Above the Other",
    "view.close-split"    => "Close Split",
    "audio.toggle-monitor" => "Monitor Inputs While Armed",
    // From the Preferences, so that each can be on the menu of what it is about.
    "audio.projects-in-tabs" => "Open Projects in New Tabs",
    "audio.random-colours" => "New Tracks Get a Random Colour",
    "audio.knobs-in-columns" => "Plugins' Parameters in Columns",
    "audio.keys-in-windows" => "A Keyboard Under Each Instrument",
    "audio.strips-over-windows" => "A Strip Over Each Plugin's Own Window",
    // The sockets of this machine's interface: a window of meters and names.
    "audio.inputs"        => "All Inputs…",
    "audio.tuner"         => "Tuner",
    "audio.deal-inputs"   => "Give the Selected Tracks an Input Each",
    "audio.cycle-monitor" => "Hear the Selected Track's Input: Next Way",
    // What was played before Record was pressed. An edit, and the app's to
    // make: only the session has the memory it is made from.
    "transport.keep-played" => "Keep What Was Just Played",
    // Record only over a stretch: this pass's, so the session's and no edit.
    "transport.toggle-punch" => "Punch In and Out Over the Selection or Loop",
    "transport.clear-clip" => "Put Out the Take's Clip Light",
    "view.toggle-automation" => "Show Automation Lanes",
    // What to automate is a search, and a search is a window.
    "automation.pick"     => "Automate…",
    "automation.automate-touched" => "Automate the Last Control Touched",
    // A lane drawn from what a track sounds like: a window.
    "modulation.move-touched" => "Move the Last Control Touched with a New LFO",
    "automation.follow-sound" => "Follow a Sound…",
    // The tool the pointer is on a lane. Window state, as the roll's is.
    "automation.tool-pointer" => "Lane Tool: Pointer",
    "automation.tool-pencil"  => "Lane Tool: Pencil",
    "automation.tool-line"    => "Lane Tool: Line",
    "automation.tool-steps"   => "Lane Tool: Steps",
    "automation.tool-shape"   => "Lane Tool: Shape",
    "view.toggle-takes"   => "Show Takes",
    "view.toggle-sections" => "Show Song Sections",
    // Which track plays in which part is a grid, and a grid is a window.
    "section.make-song"   => "Make a Song of a Loop…",
    "view.toggle-tempo"   => "Show Tempo Lane",
    "view.toggle-harmony" => "Show Chords and Key",
    "view.toggle-overview" => "Show Song Overview",
    "view.toggle-seconds" => "Timeline Even in Seconds",
    // The piano roll's own half of it: its scale menu's "Follow the Song".
    "roll.follow-harmony" => "Scale: Follow the Song",
    "view.editor-arrange" => "Arrangement Only",
    "view.editor-split"   => "Split: Arrangement and Piano Roll",
    // Open and close the split pane, which then follows the selection.
    "view.toggle-split"   => "Show Piano Roll Under the Arrangement",
    "view.editor-piano"   => "Piano Roll",
    // The way *out* of the piano roll, one layout at a time (Escape).
    "view.editor-back"    => "Back Out of the Editor",
    "view.toggle-inline"  => "Edit Notes on the Timeline",
    // Notes as notation, in the roll's place or on their own — see `sheet`.
    "view.editor-score"   => "Score",
    "view.toggle-sheet"   => "Piano Roll as Sheet Music",
    "sheet.toggle-pages"  => "Sheet: Lay Out as a Page",
    "sheet.toggle-writing" => "Sheet: Write Notes",
    "sheet.length-whole"  => "Sheet: Whole Note",
    "sheet.length-half"   => "Sheet: Half Note",
    "sheet.length-quarter" => "Sheet: Quarter Note",
    "sheet.length-eighth" => "Sheet: Eighth Note",
    "sheet.length-16th"   => "Sheet: 16th Note",
    "sheet.length-32nd"   => "Sheet: 32nd Note",
    "sheet.length-64th"   => "Sheet: 64th Note",
    "sheet.dot"           => "Sheet: Dotted",
    "sheet.triplet"       => "Sheet: Triplet",
    "sheet.tie"           => "Sheet: Tie to One More",
    "sheet.rest"          => "Sheet: Rest",
    "sheet.next-note"     => "Sheet: Next Note",
    "sheet.previous-note" => "Sheet: Previous Note",
    "sheet.bigger"        => "Sheet: Bigger Staves",
    "sheet.smaller"       => "Sheet: Smaller Staves",
    "sheet.write-c"       => "Sheet: Write a C",
    "sheet.write-d"       => "Sheet: Write a D",
    "sheet.write-e"       => "Sheet: Write an E",
    "sheet.write-f"       => "Sheet: Write an F",
    "sheet.write-g"       => "Sheet: Write a G",
    "sheet.write-a"       => "Sheet: Write an A",
    "sheet.write-b"       => "Sheet: Write a B",
    "sheet.add-c"         => "Sheet: Add a C to the Chord",
    "sheet.add-d"         => "Sheet: Add a D to the Chord",
    "sheet.add-e"         => "Sheet: Add an E to the Chord",
    "sheet.add-f"         => "Sheet: Add an F to the Chord",
    "sheet.add-g"         => "Sheet: Add a G to the Chord",
    "sheet.add-a"         => "Sheet: Add an A to the Chord",
    "sheet.add-b"         => "Sheet: Add a B to the Chord",
    // A *tool*: it changes what the pointer does and nothing about the
    // project. What comes out of it is the same `ops::clips::split` batch
    // `clip.split-at-playhead` emits.
    "view.toggle-knife"   => "Knife",
    "view.toggle-range"   => "Select Time Over Clips",
    "view.toggle-timing"  => "Show the Hits in Recordings",
    "view.toggle-levels"  => "Show the Volume Lines of Recordings",
    // The full roll, framed on the selected clips — what double-clicking a
    // MIDI clip does.
    "view.open-piano"     => "Open the Selected Clips in the Piano Roll",
    // A picker is a window, so choosing a plugin is this frontend's verb; what
    // comes *out* of the picker is an ordinary `PluginCommand::Insert`.
    "view.insert-plugin"  => "Insert Plugin on the Selected Track…",
    "view.insert-note-effect" => "Insert Effect for Notes on the Selected Track…",
    // The same picker, at the chains.
    "view.insert-chain"   => "Insert a Chain of Effects on the Selected Track…",
    "view.keep-chain"     => "Keep the Selected Track's Effects as a Chain…",
    // Built-in effects' windows and plugins' own, in one go.
    "view.close-plugin-windows" => "Close All Plugin Windows",
    // The piano roll's tools, also down its sidebar. A way of working, saved
    // with this machine's settings rather than the song.
    "roll.tool-pencil"    => "Piano Roll: Pencil",
    "roll.tool-cursor"    => "Piano Roll: Cursor",
    "roll.tool-repeat"    => "Piano Roll: Repeat",
    "roll.tool-knife"     => "Piano Roll: Knife",
    "roll.tool-bend"      => "Piano Roll: Draw Bends on Notes",
    "roll.tool-modulation" => "Piano Roll: Draw Modulation on Notes",
    // The switches along the top of the roll, likewise the person's.
    "roll.toggle-chords"  => "Piano Roll: Write Chords",
    "roll.toggle-highlight" => "Piano Roll: Highlight the Scale and Chords",
    "roll.toggle-hear"    => "Piano Roll: Hear Notes as They Are Written and Moved",
    "roll.toggle-sounds"  => "Piano Roll: Consonants and Vowels under Sung Notes",
    "roll.snap-to-lines"  => "Drags Land on a Line of the Grid",
    "roll.cycle-hold"     => "Piano Roll: Hold Notes to the Key, the Chord, or Neither",
    "roll.cycle-colour"   => "Piano Roll: What the Notes' Colours Tell",
    "roll.zoom-selection" => "Piano Roll: Zoom to the Selected Notes",
    "roll.cycle-fold"     => "Piano Roll: Rows — Every Note, the Key's, or Those in Use",
    "roll.toggle-behind"  => "Piano Roll: Other Tracks' Notes Behind",
    "roll.next-track"     => "Piano Roll: Next Track",
    "roll.previous-track" => "Piano Roll: Previous Track",
    // The same letters as step entry's, heard and not written.
    "view.toggle-keyboard" => "Play Notes from the Computer Keyboard",
    // It takes a clock, which only a window has.
    "tempo.tap"           => "Tap Tempo",
    "roll.toggle-step"    => "Piano Roll: Type Notes from the Computer Keyboard",
    // The panels that reshape a phrase with the result heard as it is set.
    "roll.shape-quantize" => "Reshape: Quantize by Strength and Swing…",
    "roll.shape-humanize" => "Reshape: Humanize…",
    "roll.shape-lengths"  => "Reshape: Lengths and Legato…",
    "roll.shape-velocity" => "Reshape: Velocities and Crescendo…",
    "roll.shape-strum"    => "Reshape: Strum Chords…",
    "roll.shape-arpeggio" => "Reshape: Arpeggiate Chords…",
    "roll.shape-slides"   => "Reshape: Slides Between Notes…",
    "roll.shape-ends"     => "Reshape: Scoops and Falls…",
    "roll.shape-vibrato"  => "Reshape: Vibrato…",
    "roll.shape-swell"    => "Reshape: Modulation of Each Note…",
    "roll.shape-groove"   => "Reshape: Play in the Copied Groove…",
}

/// Open a project beside the ones already open. Not in [`VERBS`], whose verbs
/// take nothing: this one takes a path, which the app picks and then performs
/// itself (`App::open_tab`).
pub const OPEN_IN_TAB: &str = "project.open-in-tab";

fn open_in_tab() -> Action {
    Action::new(OPEN_IN_TAB, "Open in New Tab…", Category::Project, |_| {
        Outcome::request(Request::App(OPEN_IN_TAB))
    })
    .asking(ActionParam::Path {
        prompt: "Project path",
        default: None,
        // What `project.open` takes.
        picking: Picking::open("Open", &["applause", "json"]),
    })
}

/// Write what the visualiser is pointed at to a file. Takes a path, like
/// [`OPEN_IN_TAB`], and is performed by `App::save_point`.
pub const SAVE_POINT: &str = "visualiser.save";

fn save_point() -> Action {
    Action::new(
        SAVE_POINT,
        "Visualiser: Save the Last Seconds as WAV…",
        Category::Project,
        |_| Outcome::request(Request::App(SAVE_POINT)),
    )
    .asking(ActionParam::Path {
        prompt: "WAV path",
        default: None,
        picking: Picking::save("Save", &["wav"]),
    })
}

/// The song's sheet music as a PDF: all of it, or a file for each player.
/// Performed by `App::print_score`, since the pages are drawn as the window's.
pub const SCORE_PDF: &str = "project.export-score-pdf";
pub const PARTS_PDF: &str = "project.export-parts-pdf";
/// The chord sheet, as it is written in its window.
pub const CHORDS_PDF: &str = "project.export-chords-pdf";

fn score_pdfs(r: &mut Registry) {
    let plays = |c: &applause_edit::action::Ctx| {
        let midi = |t: &&applause_model::track::Track| {
            t.kind == applause_model::track::TrackKind::Midi
        };
        let mut clips = c.doc.tracks.iter().filter(midi).flat_map(|t| &t.clips);
        clips.any(|c| !c.notes.is_empty())
    };
    let p = Category::Project;
    r.add(
        Action::new(SCORE_PDF, "Export Score as PDF…", p, |_| {
            Outcome::request(Request::App(SCORE_PDF))
        })
        .needs(plays, "There are no notes in the song yet")
        .asking(ActionParam::Path {
            prompt: "Export to (.pdf)",
            default: None,
            picking: Picking::save("Export", &["pdf"]),
        }),
    );
    r.add(
        Action::new(PARTS_PDF, "Export a PDF for Each Player…", p, |_| {
            Outcome::request(Request::App(PARTS_PDF))
        })
        .needs(plays, "There are no notes in the song yet")
        .asking(ActionParam::Path {
            prompt: "Folder for the parts",
            default: None,
            picking: Picking::directory("Export"),
        }),
    );
    r.add(
        Action::new(CHORDS_PDF, "Export Chord Sheet as PDF…", p, |_| {
            Outcome::request(Request::App(CHORDS_PDF))
        })
        .needs(|c| applause_edit::ops::form::stretch(c.doc, None).is_some(), "There is nothing in the song yet")
        .asking(ActionParam::Path {
            prompt: "Export to (.pdf)",
            default: None,
            picking: Picking::save("Export", &["pdf"]),
        }),
    );
}

/// Whether an action id belongs to this frontend rather than to the edit
/// layer. The dispatcher's first question.
pub fn is_frontend_verb(id: &str) -> bool {
    VERBS.iter().any(|(v, _)| *v == id)
}

/// The keymap this frontend runs: the standard one plus chords for the verbs
/// only this frontend has.
///
/// Bound here rather than in `Keymap::standard`, which other frontends share:
/// a row naming a verb the build does not have is what [`Keymap::unknown`]
/// reports, and should not be the normal case.
///
/// [`Keymap::unknown`]: applause_edit::Keymap::unknown
pub fn keymap() -> applause_edit::Keymap {
    use applause_edit::keymap::{Binding, Key, KeyChord, Mods};
    let mut m = applause_edit::Keymap::standard();
    m.bind(Binding::new(KeyChord::ch('e'), "view.open-piano"));
    // Escape steps back out. (The standard map only claims *shift*+escape,
    // for panic.)
    m.bind(Binding::new(
        KeyChord::named(applause_edit::keymap::Named::Escape),
        "view.editor-back",
    ));
    m.bind(Binding::new(
        KeyChord::new(Mods::SHIFT, Key::Char('e')),
        "view.toggle-inline",
    ));
    m.bind(Binding::new(KeyChord::ctrl('e'), "view.toggle-split"));
    m.bind(Binding::new(
        KeyChord::with(Mods::SHIFT, applause_edit::keymap::Named::Enter),
        "lyrics.line-now",
    ));
    m.bind(Binding::new(KeyChord::ctrl_shift('o'), "project.recent"));
    m.bind(Binding::new(
        KeyChord::ctrl_shift('e'),
        "project.export-audio",
    ));
    m.bind(Binding::new(KeyChord::ctrl('b'), "view.toggle-sidebar"));
    // Beside R, which records what is about to be played.
    m.bind(Binding::new(
        KeyChord::new(Mods::SHIFT, Key::Char('r')),
        "transport.keep-played",
    ));
    // L for loops: the library, and the one in the selected clip.
    m.bind(Binding::new(KeyChord::ctrl_shift('l'), "view.browse-loops"));
    m.bind(Binding::new(
        KeyChord::new(Mods::SHIFT, Key::Char('l')),
        "view.edit-loop",
    ));
    m.bind(Binding::new(KeyChord::ctrl('l'), "view.toggle-looper"));
    // As in a browser.
    m.bind(Binding::new(
        KeyChord::ctrl_shift('h'),
        "view.toggle-history",
    ));
    m.bind(Binding::new(KeyChord::ctrl('k'), "view.toggle-keyboard"));
    m.bind(Binding::new(KeyChord::new(Mods::SHIFT, Key::Char('t')), "tempo.tap"));
    m.bind(Binding::new(KeyChord::ctrl('t'), "project.new-tab"));
    m.bind(Binding::new(KeyChord::ctrl('w'), "project.close-tab"));
    m.bind(Binding::new(
        KeyChord::new(Mods { alt: true, ..Mods::CTRL }, Key::Char('w')),
        "view.close-plugin-windows",
    ));
    let tab = Key::Named(applause_edit::keymap::Named::Tab);
    m.bind(Binding::new(
        KeyChord::new(Mods::CTRL, tab),
        "view.next-tab",
    ));
    m.bind(Binding::new(
        KeyChord::new(Mods::CTRL_SHIFT, tab),
        "view.previous-tab",
    ));
    // `a` for automation, the letter the chip on the track header shows.
    m.bind(Binding::new(KeyChord::ch('a'), "view.toggle-automation"));
    // Shift+A to search for something to automate, Ctrl+Shift+A… is Select
    // None, so the last control touched gets Alt+A.
    m.bind(Binding::new(
        KeyChord::new(Mods::SHIFT, Key::Char('a')),
        "automation.pick",
    ));
    m.bind(Binding::new(
        KeyChord::new(Mods::ALT, Key::Char('a')),
        "automation.automate-touched",
    ));
    // The lane tools, in the order of their menu, while the arrangement has
    // the keyboard.
    for (key, tool) in ['1', '2', '3', '4', '5']
        .into_iter()
        .zip(crate::auto::Tool::ALL)
    {
        m.bind(Binding::in_scope(
            KeyChord::ch(key),
            applause_edit::keymap::Where::Arrange,
            tool.verb(),
        ));
    }
    // Z for zoom, as in the roll: to what is selected, and with Shift to the
    // whole song. Plus is Shift and Equals on most keyboards, and either will do.
    let shift = Mods::SHIFT;
    for (mods, key, verb) in [
        (Mods::NONE, 'z', "view.zoom-selection"),
        (shift, 'z', "view.zoom-fit"),
        (shift, '+', "view.zoom-in"),
        (Mods::NONE, '+', "view.zoom-in"),
        (Mods::NONE, '=', "view.zoom-in"),
        (Mods::NONE, '-', "view.zoom-out"),
    ] {
        m.bind(Binding::in_scope(
            KeyChord::new(mods, Key::Char(key)),
            applause_edit::keymap::Where::Arrange,
            verb,
        ));
    }
    m.bind(Binding::in_scope(
        KeyChord::new(Mods::SHIFT, Key::Char('v')),
        applause_edit::keymap::Where::Arrange,
        "view.toggle-range",
    ));
    // Shift+B for the knife: bare `b` already splits at the playhead, and the
    // two are the same verb aimed differently.
    m.bind(Binding::new(
        KeyChord::new(Mods::SHIFT, Key::Char('b')),
        "view.toggle-knife",
    ));
    // The roll's tools, in the order down its sidebar, while it has the
    // keyboard.
    for kind in crate::piano::shape::Kind::ALL {
        m.bind(Binding::in_scope(
            KeyChord::new(Mods::SHIFT, Key::Char(kind.key())),
            applause_edit::keymap::Where::Piano,
            kind.verb(),
        ));
    }
    for (key, verb) in [
        ('1', "roll.tool-pencil"),
        ('2', "roll.tool-cursor"),
        ('3', "roll.tool-repeat"),
        ('4', "roll.tool-knife"),
        ('5', "roll.tool-bend"),
        ('6', "roll.tool-modulation"),
        ('c', "roll.toggle-chords"),
        ('h', "roll.cycle-hold"),
        ('z', "roll.zoom-selection"),
        ('n', "roll.toggle-step"),
        ('f', "roll.cycle-fold"),
        ('o', "roll.toggle-behind"),
    ] {
        m.bind(Binding::in_scope(
            KeyChord::ch(key),
            applause_edit::keymap::Where::Piano,
            verb,
        ));
    }
    for (key, verb) in [
        (applause_edit::keymap::Named::PageUp, "roll.previous-track"),
        (applause_edit::keymap::Named::PageDown, "roll.next-track"),
    ] {
        let chord = KeyChord::new(Mods::NONE, Key::Named(key));
        m.bind(Binding::in_scope(chord, applause_edit::keymap::Where::Piano, verb));
    }
    crate::sheet::keys::bind(&mut m);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frontend_verbs_do_not_collide_with_the_edit_layers() {
        // `Registry::add` panics on a duplicate id: find a collision here, not
        // at startup.
        let mut r = Registry::standard();
        install(&mut r);
        for (id, _) in VERBS {
            assert!(
                r.get(id).is_some(),
                "{id} did not make it into the registry"
            );
        }
    }

    #[test]
    fn a_frontend_verb_carries_its_own_id_across_the_boundary() {
        // The edit layer does not know what these mean; it hands the name
        // back unchanged.
        let mut r = Registry::empty();
        install(&mut r);
        for (id, _) in VERBS {
            let a = r.get(id).unwrap();
            let doc = applause_model::document::Document::default();
            let edit = applause_edit::EditState::new();
            let mut ids = applause_model::ids::IdAlloc::new();
            let mut ctx = applause_edit::action::Ctx::new(&edit, &doc, &mut ids);
            assert_eq!(
                (a.resolve)(&mut ctx).requests,
                vec![Request::App(id)],
                "{id} resolved to something other than its own name"
            );
        }
    }

    #[test]
    fn a_frontend_verb_is_recognised_by_id() {
        assert!(is_frontend_verb("view.zoom-in"));
        assert!(!is_frontend_verb("clip.split-at-playhead"));
        assert!(!is_frontend_verb("view.nonexistent"));
    }
}
