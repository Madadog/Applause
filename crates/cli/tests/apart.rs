//! **A render runs plugins where the user said they run.** In processes of their
//! own that are this command again, which has to know that it is one.

use std::path::Path;
use std::process::Command;

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};

/// What `applause render` says of a project with a plugin that is not installed,
/// on a machine with this in its config folder.
fn said(project: &Path, config: &Path) -> String {
    let render = Command::new(env!("CARGO_BIN_EXE_applause"))
        .args(["render", "--to", "1", "-o"])
        .arg(config.join("out.wav"))
        .arg(project)
        .env("XDG_CONFIG_HOME", config)
        .output()
        .expect("run applause");
    assert!(!render.status.success(), "a plugin is missing");
    assert!(config.join("out.wav").is_file());
    String::from_utf8_lossy(&render.stderr).into_owned()
}

#[test]
fn a_render_makes_plugins_in_processes_of_their_own_if_told_to() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(Config::default());
    s.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "one".into(),
    });
    s.edit(PluginCommand::Insert {
        track: TrackId(1),
        slot: PluginSlot::Fx(0),
        id: ProcessorId(1),
        plugin: PluginRef::Clap {
            bundle: "/nowhere/to/be.clap".into(),
            id: "lost".into(),
        },
    });
    let project = dir.path().join("song.applause");
    s.save(&project).unwrap();

    let machine = |choice: Option<&str>| {
        let config = tempfile::tempdir_in(dir.path()).unwrap().keep();
        if let Some(choice) = choice {
            std::fs::create_dir(config.join("applause")).unwrap();
            std::fs::write(config.join("applause/plugins-apart.json"), choice).unwrap();
        }
        said(&project, &config)
    };
    let here = machine(None);
    assert!(here.contains("did not load"), "{here}");
    // The same words: they came from a process that tried to load it, and not
    // from one that began to render something.
    assert_eq!(machine(Some(r#"{"every": true}"#)), here);
}
