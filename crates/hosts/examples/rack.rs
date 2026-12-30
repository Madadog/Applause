//! A minimal plugin rack: scan the machine, host an instrument through an
//! effect, render audio. **No DAW involved** — this is `applause-hosts` and
//! `applause-plugin` on their own, which is the point.
//!
//! ```text
//! cargo run -p applause-hosts --example rack --features clap,lv2,vst3
//! ```
//!
//! It prefers a real hosted plugin over a built-in wherever it finds one, so
//! on a machine with plugins installed this exercises the actual CLAP/VST3/LV2
//! path end to end: scan → instantiate → set a param → send notes → render.
//! With nothing installed (or no features enabled) it falls back to the
//! built-ins and still runs, so it is safe to use as a smoke test anywhere.

use applause_hosts::{instantiate_desc, PluginDesc, PluginKey};
use applause_plugin::{NoteEvent, Plugin, PluginKind, MAX_BLOCK};

const SR: f32 = 48_000.0;

fn format_of(d: &PluginDesc) -> &'static str {
    match d.key {
        PluginKey::Builtin(_) => "built-in",
        PluginKey::Clap { .. } => "CLAP",
        PluginKey::Lv2 { .. } => "LV2",
        PluginKey::Vst3 { .. } => "VST3",
        PluginKey::SoundFont { .. } => "SF2",
    }
}

/// Candidates for a role, hosted plugins first so a machine with plugins
/// installed exercises the real path, with the built-ins as the tail so the
/// example still demonstrates something on a bare machine.
fn candidates(all: &[PluginDesc], kind: PluginKind) -> Vec<&PluginDesc> {
    let mut v: Vec<&PluginDesc> = all.iter().filter(|d| d.kind == kind).collect();
    v.sort_by_key(|d| matches!(d.key, PluginKey::Builtin(_)));
    v
}

fn peak(l: &[f32], r: &[f32]) -> f32 {
    l.iter().chain(r).fold(0.0f32, |m, s| m.max(s.abs()))
}

/// Play a note through `synth` (optionally into `fx`) for about a second and
/// report the loudest sample seen.
fn render(synth: &mut dyn Plugin, mut fx: Option<&mut Box<dyn Plugin>>) -> f32 {
    let (mut l, mut r) = ([0.0f32; MAX_BLOCK], [0.0f32; MAX_BLOCK]);
    let note = [NoteEvent::On {
        frame: 0,
        pitch: 69,
        velocity: 0.9,
        channel: 0,
    }];
    let mut loudest = 0.0f32;
    for b in 0..(SR as usize) / MAX_BLOCK {
        l.fill(0.0);
        r.fill(0.0);
        synth.process(&mut l, &mut r, if b == 0 { &note } else { &[] });
        if let Some(fx) = fx.as_deref_mut() {
            fx.process(&mut l, &mut r, &[]);
        }
        loudest = loudest.max(peak(&l, &r));
    }
    loudest
}

fn main() -> Result<(), String> {
    // 1. Scan. Slow (it dlopens third-party code), so you do it once.
    let all = applause_hosts::scan_all();
    let mut counts = std::collections::BTreeMap::new();
    for d in &all {
        *counts.entry(format_of(d)).or_insert(0usize) += 1;
    }
    println!("scanned {} plugins: {counts:?}\n", all.len());

    // 2. Instantiate an instrument. `Instantiated` hands back both halves: the
    //    `Send` processor for the audio thread, and the main-thread handle to
    //    park for the plugin's lifetime.
    //
    //    Try candidates until one actually makes a sound. Plenty of real
    //    instruments are silent on a bare note-on — they want a preset loaded,
    //    or their own GUI touched first — and "it instantiated" is a weaker
    //    claim than "audio came out", which is what we're here to show.
    let mut sounding = None;
    for desc in candidates(&all, PluginKind::Instrument).iter().take(8) {
        let mut inst = match instantiate_desc(desc, SR, MAX_BLOCK) {
            Ok(i) => i,
            Err(e) => {
                println!("  skip {} [{}]: {e}", desc.name, format_of(desc));
                continue;
            }
        };
        let loudest = render(inst.plugin.as_mut(), None);
        if loudest > 1e-4 {
            println!(
                "instrument: {} [{}] — peak {loudest:.4}",
                desc.name,
                format_of(desc)
            );
            sounding = Some((*desc, inst));
            break;
        }
        println!(
            "  skip {} [{}]: silent on a bare note-on",
            desc.name,
            format_of(desc)
        );
    }
    let Some((desc, mut inst)) = sounding else {
        return Err("no instrument produced audio — not even a built-in?".into());
    };

    for p in inst.plugin.params().iter().take(6) {
        println!(
            "    param {:>3}  {:<24} {:>10.3}  [{} .. {}]",
            p.id, p.name, p.value, p.min, p.max
        );
    }

    // 3. Chain an effect after it and render again — same trait, same call, and
    //    neither one can tell what format the other is.
    let mut chain: Option<Box<dyn Plugin>> = None;
    if let Some(fx) = candidates(&all, PluginKind::Effect).first() {
        println!("effect:     {} [{}]", fx.name, format_of(fx));
        chain = Some(instantiate_desc(fx, SR, MAX_BLOCK)?.plugin);
    }

    let wet = render(inst.plugin.as_mut(), chain.as_mut());
    println!(
        "\n{} -> {} rendered {} blocks of {MAX_BLOCK} frames at {SR} Hz",
        desc.name,
        chain.as_ref().map_or("(dry)", |_| "effect"),
        (SR as usize) / MAX_BLOCK,
    );
    println!("peak: {wet:.4}");

    // `inst.handle` would be parked on the main thread here for the plugin's
    // lifetime; dropping it at the end of main is fine for a one-shot render.
    Ok(())
}
