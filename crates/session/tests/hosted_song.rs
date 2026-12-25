//! **A hosted plugin is told where the song is, from the document.**
//!
//! A delay set to a beat is as long as the tempo says, so the same clip through
//! the same patch at two tempos comes out different. Before plugins were told,
//! it did not.
//!
//! This loads real plugins, the ones named below that are installed, and passes
//! without testing anything where none is. It is one test in a binary of its
//! own, because some plugins crash the process as it exits.

use applause_session_shared as _;

use std::path::PathBuf;

use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, ProcessorId, TrackId};
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::TransientCommand;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const TRACK: TrackId = TrackId(1);
const BLOCK: usize = 256;

/// Clicks a little way apart, for two seconds, then nothing: what is heard
/// after that is the plugin's.
fn clicks() -> Vec<f32> {
    let mut out = vec![0.0; 96_000];
    for at in (0..out.len()).step_by(17_000) {
        for i in 0..600 {
            out[at + i] = (i as f32 * 0.2).sin() * 0.5;
        }
    }
    out
}

fn session(plugin: &PluginRef, bpm: f64) -> Session {
    let mut s = Session::new(Config {
        sample_rate: 48_000.0,
        max_block: BLOCK,
        ..Config::default()
    });
    s.adopt_take(7, vec![clicks()]);
    s.edit(TempoCommand::Set { bpm });
    s.edit(TrackCommand::Add {
        id: TRACK,
        kind: TrackKind::Audio,
        name: "t".into(),
    });
    s.edit(ClipCommand::AddAudio {
        track: TRACK,
        clip: ClipId(2),
        source: AudioSource::Take(7),
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT * 16,
        offset_samples: 0,
    });
    s.edit(PluginCommand::Insert {
        track: TRACK,
        slot: PluginSlot::Fx(0),
        id: ProcessorId(7),
        plugin: plugin.clone(),
    });
    // The engine takes those a block at a time, its faders glide to where they
    // are, and a plugin glides to the tempo.
    for _ in 0..40 {
        s.render(&mut [0.0; BLOCK], &mut [0.0; BLOCK]);
    }
    s
}

fn bounced(plugin: &PluginRef, bpm: f64) -> Vec<f32> {
    let mut s = session(plugin, bpm);
    s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 8).0
}

/// How loud the difference is, over what both have.
fn apart(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let sum: f32 = a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum();
    (sum / n as f32).sqrt()
}

fn check(name: &str, plugin: PluginRef) {
    if session(&plugin, 90.0).params(ProcessorId(7)).is_empty() {
        // Built without the format, or it would not load.
        eprintln!("{name}: would not load — skipping");
        return;
    }
    let slow = bounced(&plugin, 90.0);
    let fast = bounced(&plugin, 150.0);
    let silence = vec![0.0; slow.len()];
    let loud = apart(&slow, &silence);
    println!("{name}: {loud:.4} loud, {:.4} apart", apart(&slow, &fast));
    assert!(loud > 0.001, "{name}: nothing came out");
    assert!(
        apart(&slow, &fast) > 0.1 * loud,
        "{name}: deaf to the tempo"
    );
    assert_eq!(apart(&slow, &bounced(&plugin, 90.0)), 0.0, "{name}: again");

    // Played it is what it is bounced, so it was told the same.
    let mut s = session(&plugin, 90.0);
    s.transport(TransientCommand::Play);
    let mut played = Vec::new();
    while played.len() + BLOCK <= slow.len() {
        let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
        s.render(&mut l, &mut r);
        played.extend(l);
    }
    // All but the faders, which stop a hair short of where they glide to.
    assert!(
        apart(&slow, &played) < 1e-5 * loud,
        "{name}: played is not bounced"
    );

    // Stopped in the middle of an echo, it goes on and dies away by itself.
    let mut s = session(&plugin, 90.0);
    s.transport(TransientCommand::Play);
    let mut after = 0.0f32;
    for block in 0..400 {
        if block == 4 {
            s.transport(TransientCommand::Stop);
        }
        let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
        s.render(&mut l, &mut r);
        if block > 20 {
            after = l.iter().fold(after, |a, x| a.max(x.abs()));
        }
    }
    assert!(after > 0.001, "{name}: stopping the song stopped it");
}

#[test]
fn a_synced_delay_hears_the_tempo_in_every_format() {
    leave_before_plugin_destructors();
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    let bundle = home.join(".clap/Conduit.clap");
    let module = home.join(".vst3/Conduit.vst3");
    if bundle.exists() {
        let id = "org.surge-synth-team.conduit.polymetric-delay".to_string();
        check("CLAP", PluginRef::Clap { bundle, id });
    }
    if module.exists() {
        let uid = "427f44361113e15c95b09926ca2c5a1b".to_string();
        check("VST3", PluginRef::Vst3 { module, uid });
    }
    // Not there, it does not load, and says so above.
    let uri = "https://github.com/Madadog/bb_delay".to_string();
    check("LV2", PluginRef::Lv2 { uri });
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
