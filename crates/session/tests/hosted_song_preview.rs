//! **A saved project's preview, when what it sounds like is somebody else's
//! plugin.**
//!
//! The preview is rendered on a thread of its own, by the one running copy of
//! each plugin, while the main thread goes on serving their editors. This
//! saves a project on real instruments of each format, the ones named below
//! that are installed, and passes without testing anything where none is. It is
//! one test in a binary of its own, because some plugins crash the process as
//! it exits.

use applause_session_shared as _;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use applause_model::clip::ClipCommand;
use applause_model::glance::read_preview;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const BLOCK: usize = 256;

fn note(id: u64, pitch: u8, beat: i64) -> Command {
    NoteCommand::Add {
        track: TrackId(1),
        clip: ClipId(1),
        note: NoteId(id),
        pitch,
        start: MusicalTime::BEAT * beat,
        len: MusicalTime::BEAT * 2,
        velocity: 0.9,
    }
    .into()
}

fn playing(plugin: PluginRef) -> Session {
    let mut s = Session::new(Config {
        sample_rate: 48_000.0,
        max_block: BLOCK,
        ..Config::default()
    });
    s.set_song_previews(true);
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Midi,
            name: "Keys".into(),
        }),
        PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            id: ProcessorId(1),
            plugin,
        }
        .into(),
        ClipCommand::AddMidi {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 16,
        }
        .into(),
        note(1, 60, 4),
        note(2, 64, 6),
        note(3, 67, 8),
    ]);
    s
}

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0, |p, s| p.max(s.abs()))
}

/// A frame of the app, as far as plugins and previews are concerned.
fn frame(s: &mut Session) {
    s.poll();
    s.pump_plugin_guis();
    std::thread::sleep(Duration::from_millis(1));
}

fn check(name: &str, plugin: PluginRef) {
    let mut s = playing(plugin);
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    s.render(&mut l, &mut r);
    if !s.missing_plugins().is_empty() {
        eprintln!("{name}: {:?}", s.missing_plugins());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.applause");
    for round in 0..6 {
        // Something to save, and the engine asked for at a different moment of
        // the render each time.
        s.edit_all([note(10 + round, 72 + round as u8, 10)]);
        s.save(&path).expect("saved");
        for _ in 0..round * 4 {
            frame(&mut s);
        }
        s.transport(TransientCommand::Play);
        for _ in 0..4 {
            s.render(&mut l, &mut r);
            s.pump_plugin_guis();
        }
        s.transport(TransientCommand::Stop);
        s.render(&mut l, &mut r);
    }
    let t = Instant::now();
    while s.song_preview_due() && t.elapsed() < Duration::from_secs(60) {
        frame(&mut s);
    }
    let bytes = read_preview(&path).unwrap();
    let bytes = bytes.unwrap_or_else(|| panic!("{name}: no preview"));
    let (mut channels, _) = applause_session::packed::unpack(&bytes, 60.0).unwrap();
    let heard = channels.swap_remove(0);
    let seconds = heard.len() as f32 / 48_000.0;
    println!(
        "{name}: {seconds:.1} s, peak {:.2}, made in {:?}",
        peak(&heard),
        t.elapsed()
    );
    assert!(peak(&heard) > 0.01, "{name}: {}", peak(&heard));
    assert!(heard.iter().all(|s| s.is_finite()), "{name}");
    // The saved file is a project, whatever was going on around it.
    let mut again = Session::new(Config::default());
    again.open(&path, dir.path()).expect("opens");
    assert_eq!(again.document(), s.document(), "{name}");
}

#[test]
fn a_hosted_instrument_is_heard_in_the_preview_and_survives_making_it() {
    leave_before_plugin_destructors();
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    let clap = [
        ("Surge XT", "org.surge-synth-team.surge-xt"),
        ("Six Sines", "org.baconpaul.six-sines"),
        ("Three Osc", "com.github.madadog.three_osc"),
    ]
    .map(|(name, id)| {
        let bundle = home.join(".clap").join(format!("{name}.clap"));
        let id = id.to_string();
        (bundle.clone(), PluginRef::Clap { bundle, id })
    });
    let vst3 = [
        ("Dexed", "abcdef019182faeb4447534244657864"),
        ("Surge XT", "abcdef019182faeb566d624153675854"),
    ]
    .map(|(name, uid)| {
        let module = home.join(".vst3").join(format!("{name}.vst3"));
        let uid = uid.to_string();
        (module.clone(), PluginRef::Vst3 { module, uid })
    });
    let lv2 = [
        (
            "/usr/lib/lv2/mda.lv2",
            "http://drobilla.net/plugins/mda/EPiano",
        ),
        (
            "/usr/lib/lv2/synthv1.lv2",
            "http://synthv1.sourceforge.net/lv2",
        ),
    ]
    .map(|(file, uri)| (PathBuf::from(file), PluginRef::Lv2 { uri: uri.into() }));
    for (file, plugin) in clap.into_iter().chain(vst3).chain(lv2) {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        match file.exists() {
            true => check(&name, plugin),
            false => eprintln!("{name} is not installed — skipping"),
        }
    }
}

/// As `applause_hosts`' own tests do, and for the same reason.
fn leave_before_plugin_destructors() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        use std::ffi::{c_int, c_void};
        extern "C" {
            fn on_exit(f: extern "C" fn(c_int, *mut c_void), arg: *mut c_void) -> c_int;
            fn _exit(status: c_int) -> !;
        }
        extern "C" fn leave(status: c_int, _: *mut c_void) {
            // SAFETY: takes no pointers and is async-signal-safe.
            unsafe { _exit(status) }
        }
        // SAFETY: `leave` has the signature `on_exit` wants and uses no state;
        // the null argument is never read.
        unsafe { on_exit(leave, std::ptr::null_mut()) };
    }
}
