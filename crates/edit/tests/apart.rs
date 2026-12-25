//! **Where a plugin runs, as verbs**: for one plugin, for all of them, and once
//! more from the beginning.

use applause_edit_shared as _;

use applause_edit::action::Value;
use applause_edit::Driver;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};

fn lost() -> PluginRef {
    PluginRef::Clap {
        bundle: "/nowhere/to/be.clap".into(),
        id: "lost".into(),
    }
}

/// A track with a synth of ours and an effect of somebody else's, selected.
fn rig() -> (Driver, Session) {
    let mut s = Session::new(Config::default());
    s.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Midi,
        name: "one".into(),
    });
    let slots = [
        (
            PluginSlot::Instrument,
            PluginRef::Builtin(BuiltinId::PolySynth),
        ),
        (PluginSlot::Fx(0), lost()),
    ];
    for (id, (slot, plugin)) in slots.into_iter().enumerate() {
        s.edit(PluginCommand::Insert {
            track: TrackId(1),
            slot,
            id: ProcessorId(id as u64 + 1),
            plugin,
        });
    }
    let mut driver = Driver::new();
    driver.edit.selection.select_track(TrackId(1));
    (driver, s)
}

fn run(d: &mut Driver, s: &mut Session, id: &str, slot: Option<&str>) -> String {
    let slot = slot.map(|s| Value::Text(s.into()));
    let done = d.run(s, id, slot).expect("there is such a verb");
    done.status.unwrap_or_default()
}

#[test]
fn a_plugin_is_chosen_and_let_go_of_by_its_slot() {
    let (mut d, mut s) = rig();
    let said = run(&mut d, &mut s, "plugin.run-apart", Some("fx 1"));
    assert!(said.contains("process of its own"), "{said}");
    assert!(s.apart().has(&lost()));
    run(&mut d, &mut s, "plugin.run-apart", Some("fx 1"));
    assert!(!s.apart().has(&lost()));
    let own = run(&mut d, &mut s, "plugin.run-apart", Some("instrument"));
    assert!(own.contains("Applause"));
    let empty = run(&mut d, &mut s, "plugin.run-apart", Some("fx 2"));
    assert!(empty.contains("empty"), "{empty}");
}

#[test]
fn all_of_them_at_once_and_back_to_the_ones_chosen() {
    let (mut d, mut s) = rig();
    run(&mut d, &mut s, "plugin.run-all-apart", None);
    assert!(s.apart().every() && s.apart().wants(&lost()));
    run(&mut d, &mut s, "plugin.run-all-apart", None);
    assert!(!s.apart().wants(&lost()));
}

/// What restarting one that has crashed does is `applause_session`'s test.
#[test]
fn restarting_one_that_is_well_or_is_not_installed_says_so() {
    let (mut d, mut s) = rig();
    let well = run(&mut d, &mut s, "plugin.restart", Some("instrument"));
    assert!(well.contains("nothing is wrong"));
    let gone = run(&mut d, &mut s, "plugin.restart", Some("fx 1"));
    assert!(gone.contains("cannot be started"));
}
