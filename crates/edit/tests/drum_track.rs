//! **`track.add-drums`**: a drum machine on a track of its own, in one step.

use applause_edit_shared as _;

use applause_edit::action::{Ctx, Registry};
use applause_edit::{EditState, Outcome};
use applause_model::document::Document;
use applause_model::history::History;
use applause_model::ids::IdAlloc;
use applause_model::plugin::{BuiltinId, PluginRef};
use applause_model::track::TrackKind;

#[test]
fn a_drum_track_is_a_midi_track_with_the_machine_on_it_and_a_name_of_its_own() {
    let registry = Registry::standard();
    let mut ids = IdAlloc::new();
    let mut history = History::new(Document::default());
    for name in ["Drums", "Drums 2", "Drums 3"] {
        let doc = history.document().clone();
        let edit = EditState::new();
        let out: Outcome = registry
            .resolve("track.add-drums", &mut Ctx::new(&edit, &doc, &mut ids))
            .expect("registered");
        history.edit_all(out.commands);
        let track = history.document().tracks.last().unwrap();
        assert_eq!(track.name, name);
        assert_eq!(track.kind, TrackKind::Midi);
        assert_eq!(
            track.instrument.as_ref().map(|i| &i.plugin),
            Some(&PluginRef::Builtin(BuiltinId::DrumMachine))
        );
    }
    history.undo();
    assert_eq!(history.document().tracks.len(), 2, "one step each");
}
