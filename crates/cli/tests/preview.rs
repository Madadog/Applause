//! A project saved with a few seconds of audio in it is still a project: the
//! command opens it, renders it, and says the audio is there.

use std::path::Path;
use std::process::Command;

use applause_session::{Config, Session};

fn run(args: &[&Path]) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_applause"))
        .args(args)
        .env("XDG_CONFIG_HOME", "/nowhere")
        .output()
        .expect("run applause");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn a_package_with_a_preview_in_it_is_inspected_and_rendered_like_any_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.applause");
    let notes = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/notes.json");
    let mut s = Session::new(Config::default());
    s.open(&notes, &dir.path().join("unpacked")).unwrap();
    s.save(&path).unwrap();
    assert!(!run(&["inspect".as_ref(), &path]).contains("preview"));

    s.set_song_previews(true);
    s.save(&path).unwrap();
    assert!(s.finish_song_preview());
    let said = run(&["inspect".as_ref(), &path]);
    assert!(
        said.contains("preview") && said.contains("s of audio"),
        "{said}"
    );
    let wav = dir.path().join("out.wav");
    run(&["render".as_ref(), &path, "-o".as_ref(), &wav]);
    assert!(wav.is_file());
}
