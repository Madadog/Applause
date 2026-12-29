//! **A SoundFont, by hand**: which of its instruments is asked where there are
//! several, and one of them goes to the SoundFont player or to the sampler.

use applause_edit_shared as _;

use std::path::{Path, PathBuf};

use applause_edit::action::{Outcome, Request, Value};
use applause_edit::drive::{Choose, Done};
use applause_edit::Driver;
use applause_model::ids::TrackId;
use applause_model::plugin::{BuiltinId, PluginInstance, PluginRef};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::banks::testing::{small, Bank};
use applause_session::banks::{self, Inside};
use applause_session::samples::Place;
use applause_session::soundfont::param::PRESET;
use applause_session::{Config, Session};

const TRACK: TrackId = TrackId(1);

struct Rig {
    dir: tempfile::TempDir,
    session: Session,
    driver: Driver,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(Config::default());
    session.set_unpacked_dir(Some(dir.path().join("unpacked")));
    session.edit(TrackCommand::Add {
        id: TRACK,
        kind: TrackKind::Midi,
        name: "Keys".into(),
    });
    let mut driver = Driver::new();
    driver.edit.selection.select_track(TRACK);
    Rig {
        dir,
        session,
        driver,
    }
}

impl Rig {
    fn bank(&self, name: &str, bank: &Bank) -> PathBuf {
        let path = self.dir.path().join(name);
        bank.write(&path).unwrap();
        path
    }

    fn run(&mut self, id: &str, path: &Path) -> Done {
        let value = Value::Text(path.display().to_string());
        let done = self.driver.run(&mut self.session, id, Some(value));
        done.expect("there is such a verb")
    }

    fn instrument(&self) -> Option<&PluginInstance> {
        self.session.document().track(TRACK)?.instrument.as_ref()
    }
}

#[test]
fn a_bank_of_several_instruments_asks_which_and_takes_the_answer() {
    let mut r = rig();
    let bank = r.bank("Small.sf2", &small());
    let done = r.run("plugin.import-sfz", &bank);
    let asked = Choose {
        track: TRACK,
        bank: bank.clone(),
        place: Place::Anew,
    };
    assert_eq!(done.choose, Some(asked));
    assert_eq!(
        done.status.as_deref(),
        Some("Choose an instrument of Small.sf2")
    );
    assert_eq!(r.instrument(), None, "and nothing is done until then");

    let mut answer = Outcome::default();
    answer.requests.push(Request::Sample {
        track: TRACK,
        paths: vec![banks::place(&bank, Inside::Instrument(40), "Solo Violin")],
        place: Place::Anew,
    });
    let done = r.driver.apply(&mut r.session, answer);
    assert_eq!(done.choose, None);
    let sampler = r.instrument().unwrap();
    assert_eq!(sampler.plugin, PluginRef::Builtin(BuiltinId::Sampler));
    assert_eq!(sampler.sounds.len(), 1);
}

#[test]
fn a_bank_of_one_instrument_is_that_instrument() {
    let mut r = rig();
    let mut one = small();
    one.presets.truncate(1);
    let bank = r.bank("Strings.sf2", &one);
    let done = r.run("plugin.import-sfz", &bank);
    assert_eq!(done.choose, None);
    assert_eq!(r.instrument().unwrap().sounds.len(), 2);
}

#[test]
fn an_instrument_of_a_bank_is_what_the_soundfont_player_plays() {
    let mut r = rig();
    let bank = r.bank("Small.sf2", &small());
    let drums = banks::place(&bank, Inside::Instrument(16_384), "Small Kit");
    r.run("plugin.load-soundfont", &drums);
    let player = r.instrument().unwrap().clone();
    assert_eq!(player.plugin, PluginRef::soundfont(&bank));
    assert_eq!(player.params, [(PRESET, 16_384.0)]);

    // Another of them is another preset of the same player, in one step.
    let violin = banks::place(&bank, Inside::Instrument(40), "Solo Violin");
    r.run("plugin.load-soundfont", &violin);
    let now = r.instrument().unwrap();
    assert_eq!(
        (now.id, &now.params[..]),
        (player.id, &[(PRESET, 40.0)][..])
    );
    r.driver.run(&mut r.session, "edit.undo", None);
    assert_eq!(r.instrument(), Some(&player));
}

#[test]
fn a_recording_of_a_bank_is_not_an_instrument_to_play() {
    let mut r = rig();
    let bank = r.bank("Small.sf2", &small());
    let kick = banks::place(&bank, Inside::Sound(3), "Kick");
    let done = r.run("plugin.load-soundfont", &kick);
    assert_eq!(
        done.status.as_deref(),
        Some("that is a recording, and not an instrument")
    );
    assert_eq!(r.instrument(), None);
}
