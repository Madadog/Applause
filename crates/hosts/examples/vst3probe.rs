//! Headless VST3 smoke probe.
//!
//!   cargo run -p applause-hosts --example vst3probe --features vst3            # scan all roots
//!   cargo run -p applause-hosts --example vst3probe --features vst3 -- <path>  # scan one bundle
//!   cargo run -p applause-hosts --example vst3probe --features vst3 -- <path> <uid>  # host + run one class
//!
//! Exits 0 on success; a segfault at exit fingers a bundle whose static
//! teardown is broken (see the exit-crash notes in `vst3_host.rs`).

use applause_hosts::vst3_host;
use applause_plugin::{NoteEvent, PluginKind};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.len() {
        0 => {
            let found = vst3_host::scan_vst3();
            println!("== {} VST3 classes ==", found.len());
            for d in &found {
                let applause_hosts::PluginKey::Vst3 { module, uid } = &d.key else {
                    continue;
                };
                println!(
                    "{} {:40} [{}] {} :: {}",
                    uid,
                    d.name,
                    if d.kind == PluginKind::Instrument {
                        "INST"
                    } else {
                        "fx  "
                    },
                    d.vendor,
                    module.display()
                );
            }
        }
        1 => {
            let found = vst3_host::scan_vst3_bundle(std::path::Path::new(&args[0]));
            for d in &found {
                println!("{}: {}", args[0], d.name);
            }
            println!("scanned {} class(es)", found.len());
        }
        _ => {
            let (path, uid) = (std::path::Path::new(&args[0]), &args[1]);
            let mut got =
                vst3_host::instantiate_vst3_by_uid(path, uid, 48_000.0, 512, false).expect("instantiate");
            let p = &mut got.plugin;
            println!(
                "hosted '{}' kind={:?} latency={}",
                p.name(),
                p.kind(),
                p.latency()
            );
            let mut peak = 0.0f32;
            for b in 0..16 {
                let mut l = [0.1f32; 512];
                let mut r = [0.1f32; 512];
                let notes: &[NoteEvent] = if b == 0 && p.kind() == PluginKind::Instrument {
                    &[NoteEvent::On {
                        frame: 0,
                        pitch: 60,
                        velocity: 1.0,
                        channel: 0,
                    }]
                } else {
                    &[]
                };
                p.process(&mut l, &mut r, notes);
                for s in l.iter().chain(r.iter()) {
                    peak = peak.max(s.abs());
                }
            }
            println!("peak over 16 blocks: {peak}");
        }
    }
    println!("PROBE OK");
}
