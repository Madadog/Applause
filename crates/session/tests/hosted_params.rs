//! **A hosted plugin's parameters, through the session.**
//!
//! A CLAP plugin's are on its main-thread half and not, like every other
//! format's, on the half the engine is given. Asked the wrong one, a session
//! showed no sliders, offered no lanes and bound no controllers for any of
//! them. A VST3 plugin's running half has the list, with the values from before
//! its saved patch was loaded.
//!
//! This loads real plugins, the ones named below that are installed, and passes
//! without testing anything where none is. It is one test in a binary of its
//! own, because some plugins crash the process as it exits.

use applause_session_shared as _;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::ids::{LaneId, ProcessorId, TrackId};
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_plugin::ParamInfo;
use applause_session::{Config, Session};

const TRACK: TrackId = TrackId(1);
const PLUGIN: ProcessorId = ProcessorId(7);
const SLOT: PluginSlot = PluginSlot::Fx(0);

/// File, id, and why it is here.
const CLAP: [(&str, &str); 4] = [
    // Reads its whole patch out as it starts, defaults first.
    ("Airwindows Consolidated", "com.airwindows.consolidated"),
    // Starts with most of its 775 parameters somewhere other than the default.
    ("Surge XT", "org.surge-synth-team.surge-xt"),
    // 2,560 of them, and slow to say where each one is.
    ("Six Sines", "org.baconpaul.six-sines"),
    ("Three Osc", "com.github.madadog.three_osc"),
];
const VST3: [(&str, &str); 2] = [
    ("Dexed", "abcdef019182faeb4447534244657864"),
    ("Surge XT", "abcdef019182faeb566d624153675854"),
];

fn config() -> Config {
    Config {
        sample_rate: 48_000.0,
        max_block: 256,
        ..Config::default()
    }
}

fn session_with(plugin: &PluginRef) -> Session {
    let mut s = Session::new(config());
    s.edit_all([
        TrackCommand::Add {
            id: TRACK,
            kind: TrackKind::Audio,
            name: "t".into(),
        }
        .into(),
        PluginCommand::Insert {
            track: TRACK,
            slot: SLOT,
            id: PLUGIN,
            plugin: plugin.clone(),
        }
        .into(),
    ]);
    s
}

/// A few blocks, and what the plugin said it had moved by itself.
fn run(s: &mut Session) -> Vec<(u32, f64)> {
    let mut edits = Vec::new();
    for _ in 0..8 {
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        s.render(&mut l, &mut r);
        for (_, tick) in s.pump_plugin_guis() {
            edits.extend(tick.edits);
        }
    }
    edits
}

/// Saved, and opened in another session.
fn reopened(name: &str, s: &mut Session) -> Session {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.applause");
    s.save(&path).expect("saved");
    let mut s = Session::new(config());
    let t = Instant::now();
    s.open(&path, dir.path()).expect("opened");
    println!("{name}: opened in {:?}", t.elapsed());
    s
}

/// What the plugin itself says, whatever the document holds.
fn assert_at(s: &Session, knob: &ParamInfo, want: f32) {
    let is = s.params(PLUGIN).iter().find(|p| p.id == knob.id).unwrap();
    let off = (is.value - want).abs() / (knob.max - knob.min);
    assert!(off < 1e-3, "{}: {} for {want}", knob.name, is.value);
}

fn check(name: &str, plugin: PluginRef) {
    let mut s = session_with(&plugin);
    let params = s.params(PLUGIN).to_vec();
    if params.is_empty() {
        // Built without the format, or it would not load.
        eprintln!("{name}: {:?}", s.missing_plugins());
        return;
    }
    assert!(params.iter().all(|p| p.max >= p.min), "{name}");
    assert_eq!(run(&mut s), [], "{name} moved nothing, it only started");

    // A slider: the plugin goes there and does not send the move back.
    let knobs = || params.iter().filter(|p| !p.stepped && p.max > p.min);
    let knob = knobs()
        .find(|p| (p.value - p.default).abs() > 0.1 * (p.max - p.min))
        .or_else(|| knobs().next())
        .expect("a continuous parameter");
    let to = match knob.value < (knob.min + knob.max) / 2.0 {
        true => knob.max,
        false => knob.min,
    } as f64;
    s.edit(PluginCommand::SetParam {
        track: TRACK,
        slot: SLOT,
        param: knob.id,
        value: to,
    });
    assert_eq!(run(&mut s), [], "{name} echoed {}", knob.name);

    // Undone, it is back where it was, which for Surge is not its default.
    s.undo();
    assert_eq!(run(&mut s), [], "{name} echoed the undo of {}", knob.name);
    assert_at(&reopened(name, &mut s), knob, knob.value);

    // And it can have a lane, on its own scale, which is the lane's business
    // and not the document's.
    s.edit(AutomationCommand::AddLane {
        track: TRACK,
        lane: LaneId(1),
        target: AutomationTarget::PluginParam {
            processor: PLUGIN,
            param: knob.id,
        },
        default: to,
        scale: Some(knob.scale()),
    });
    assert_eq!(s.document().tracks[0].lanes.len(), 1, "{name}");
    assert_eq!(run(&mut s), [], "{name} wrote its lane into the document");

    // Saved with a knob moved and opened again: the patch is what it was, and
    // the plugin saying so is not an edit.
    s.undo();
    s.edit(PluginCommand::SetParam {
        track: TRACK,
        slot: SLOT,
        param: knob.id,
        value: to,
    });
    run(&mut s);
    let mut s = reopened(name, &mut s);
    assert_at(&s, knob, to as f32);
    assert_eq!(run(&mut s), [], "{name} put its patch in the document");

    // No frame is held up by a plugin slow to say what its values are.
    let mut s = session_with(&plugin);
    let worst = (0..60)
        .map(|_| {
            let t = Instant::now();
            s.pump_plugin_guis();
            t.elapsed()
        })
        .max()
        .unwrap();
    println!("{name}: {} parameters, worst frame {worst:?}", params.len());
    assert!(worst < Duration::from_millis(50), "{name}: {worst:?}");
}

#[test]
fn a_hosted_plugins_parameters_reach_the_session_and_do_not_echo() {
    leave_before_plugin_destructors();
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    let clap = CLAP.map(|(name, id)| {
        let bundle = home.join(".clap").join(format!("{name}.clap"));
        let id = id.to_string();
        (bundle.clone(), PluginRef::Clap { bundle, id })
    });
    let vst3 = VST3.map(|(name, uid)| {
        let module = home.join(".vst3").join(format!("{name}.vst3"));
        let uid = uid.to_string();
        (module.clone(), PluginRef::Vst3 { module, uid })
    });
    for (file, plugin) in clap.into_iter().chain(vst3) {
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
