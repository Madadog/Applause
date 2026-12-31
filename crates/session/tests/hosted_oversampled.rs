//! **A hosted plugin run faster than the project**, which it has to be made
//! again for: with its patch, in time, and with the one that is played put by
//! while an export has another.
//!
//! This loads real plugins, the ones named below that are installed, and passes
//! without testing anything where none is. It is one test in a binary of its
//! own, because some plugins crash the process as it exits.

use applause_session_shared as _;

use std::path::PathBuf;

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_model::Command;
use applause_plugin::BuiltinId;
use applause_session::Session;
use applause_time::MusicalTime;

const T: TrackId = TrackId(1);
const FX: PluginSlot = PluginSlot::Fx(0);
const PLUGIN: ProcessorId = ProcessorId(2);

fn song(plugin: &PluginRef) -> Session {
    let mut s = Session::new(Config::default());
    let clip = ClipId(1);
    let insert = |slot, id, plugin| PluginCommand::Insert {
        track: T,
        slot,
        id,
        plugin,
    };
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: T,
            kind: TrackKind::Midi,
            name: "t".into(),
        }),
        insert(
            PluginSlot::Instrument,
            ProcessorId(1),
            PluginRef::Builtin(BuiltinId::PolySynth),
        )
        .into(),
        insert(FX, PLUGIN, plugin.clone()).into(),
        ClipCommand::AddMidi {
            track: T,
            clip,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT,
        }
        .into(),
        NoteCommand::Add {
            track: T,
            clip,
            note: NoteId(1),
            pitch: 48,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT,
            velocity: 0.8,
        }
        .into(),
    ]);
    s
}

fn over(times: u8, only_exporting: bool) -> PluginCommand {
    PluginCommand::SetOversampling {
        track: T,
        slot: FX,
        times,
        only_exporting,
    }
}

fn bounce(s: &mut Session) -> Vec<f32> {
    s.bounce(MusicalTime::ZERO, MusicalTime::BEAT).0
}

fn play(s: &mut Session) -> Vec<f32> {
    let at = MusicalTime::ZERO;
    s.transport(TransientCommand::Locate { at });
    s.transport(TransientCommand::Play);
    let mut all = Vec::new();
    for _ in 0..60 {
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        s.render(&mut l, &mut r);
        all.extend(l);
    }
    s.transport(TransientCommand::Stop);
    s.render(&mut [0.0; 256], &mut [0.0; 256]);
    all
}

fn loud(x: &[f32]) -> f32 {
    assert!(x.iter().all(|x| x.is_finite()));
    (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt()
}

/// How far apart, against how loud they are.
fn apart(a: &[f32], b: &[f32]) -> f32 {
    let off: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
    loud(&off) / loud(a)
}

fn check(plugin: PluginRef) {
    let name = plugin.called();
    let mut s = song(&plugin);
    if !s.troubles().is_empty() {
        eprintln!("{name}: {:?}", s.troubles());
        return;
    }
    // As it is, but for a knob that has been turned.
    let knob = s.params(PLUGIN).iter().find(|p| !p.stepped).cloned();
    if let Some(p) = knob {
        s.edit(PluginCommand::SetParam {
            track: T,
            slot: FX,
            param: p.id,
            value: p.at(0.6).into(),
        });
    }
    play(&mut s);
    let plain = bounce(&mut s);
    let played = loud(&play(&mut s));
    assert!(loud(&plain) > 0.001, "{name} is heard");

    s.edit(over(4, false));
    assert_eq!(s.troubles(), [], "{name}");
    // The first is while it starts.
    bounce(&mut s);
    let always = bounce(&mut s);
    println!("{name}: {} apart", apart(&plain, &always));
    assert!(apart(&plain, &always) < 0.35, "{name} is itself, in time");

    s.edit(over(4, true));
    for _ in 0..3 {
        let file = bounce(&mut s);
        println!("{name}: {} apart in an export", apart(&always, &file));
        assert!(apart(&always, &file) < 0.35, "{name}");
        let now = loud(&play(&mut s));
        assert!(
            (now / played - 1.0).abs() < 0.2,
            "{name}: {now}, was {played}"
        );
        assert_eq!(s.troubles(), [], "{name}");
    }
}

#[test]
fn a_hosted_plugin_runs_faster_and_comes_back_after_an_export() {
    leave_before_plugin_destructors();
    let mda = |name: &str| PluginRef::Lv2 {
        uri: format!("http://drobilla.net/plugins/mda/{name}"),
    };
    check(mda("Overdrive"));
    check(mda("Limiter"));
    let bundle = PathBuf::from("/usr/lib/clap/lsp-plugins-clap.clap");
    if bundle.exists() {
        for id in [
            "in.lsp-plug.compressor_stereo",
            "in.lsp-plug.para_equalizer_x16_stereo",
        ] {
            let id = id.to_string();
            check(PluginRef::Clap {
                bundle: bundle.clone(),
                id,
            });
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
