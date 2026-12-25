//! Headless LV2 smoke probe: scan the lilv world, instantiate one plugin, and
//! run a block of audio through it — proves system-lilv linkage, world scan,
//! and the livi run() port-connection contract before the engine wires it in.
//!
//!   cargo run -p applause-hosts --example lv2probe --features lv2 [plugin-uri]
//!
//! With no argument it lists every usable plugin, then instantiates mda EPiano
//! (or the first instrument found), plays a note, and reports output RMS.

fn main() {
    let world = livi::World::new();
    let features = world.build_features(livi::FeaturesBuilder {
        min_block_length: 1,
        max_block_length: 4096,
    });

    let arg = std::env::args().nth(1);
    if arg.is_none() {
        println!("== {} plugins ==", world.iter_plugins().len());
        for p in world.iter_plugins() {
            let c = p.port_counts();
            println!(
                "{:60} {} [audio {}in/{}out, ctrl {}, atom-in {}] {}",
                p.uri(),
                if p.is_instrument() { "INST" } else { "fx  " },
                c.audio_inputs,
                c.audio_outputs,
                c.control_inputs,
                c.atom_sequence_inputs,
                p.name(),
            );
        }
    }

    let uri = arg.unwrap_or_else(|| {
        let mda = "http://drobilla.net/plugins/mda/EPiano";
        if world.plugin_by_uri(mda).is_some() {
            mda.to_string()
        } else {
            world
                .iter_plugins()
                .find(|p| p.is_instrument())
                .or_else(|| world.iter_plugins().next())
                .expect("no LV2 plugins found")
                .uri()
        }
    });
    let plugin = world.plugin_by_uri(&uri).expect("plugin not found");
    println!("\n== instantiating {} ({}) ==", plugin.name(), uri);

    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;
    let mut instance = unsafe {
        plugin
            .instantiate(features.clone(), SR)
            .expect("instantiate")
    };

    let counts = *plugin.port_counts();
    println!("ports: {counts:?}");
    for cp in plugin.ports_with_type(livi::PortType::ControlInput) {
        println!(
            "  ctrl #{} {:24} default {} range {:?}..{:?}",
            cp.index.0, cp.symbol, cp.default_value, cp.min_value, cp.max_value
        );
    }

    // A note-on at frame 0 on every atom input (only instruments will care).
    let mut atom_in = Vec::new();
    for _ in 0..counts.atom_sequence_inputs {
        let mut seq = livi::event::LV2AtomSequence::new(&features, 4096);
        seq.push_midi_event::<3>(0, features.midi_urid(), &[0x90, 60, 100])
            .unwrap();
        atom_in.push(seq);
    }
    let mut atom_out: Vec<_> = (0..counts.atom_sequence_outputs)
        .map(|_| livi::event::LV2AtomSequence::new(&features, 4096))
        .collect();

    let audio_in = vec![vec![0.1f32; BLOCK]; counts.audio_inputs]; // quiet DC for fx
    let mut audio_out = vec![vec![0.0f32; BLOCK]; counts.audio_outputs];
    let cv_in = vec![vec![0.0f32; BLOCK]; counts.cv_inputs];
    let mut cv_out = vec![vec![0.0f32; BLOCK]; counts.cv_outputs];

    // Run a few blocks so slow-attack instruments make it past silence.
    let mut rms_total = 0.0f64;
    for block_i in 0..8 {
        let ports = livi::EmptyPortConnections::new()
            .with_audio_inputs(audio_in.iter().map(|b| b.as_slice()))
            .with_audio_outputs(audio_out.iter_mut().map(|b| b.as_mut_slice()))
            .with_atom_sequence_inputs(atom_in.iter())
            .with_atom_sequence_outputs(atom_out.iter_mut())
            .with_cv_inputs(cv_in.iter().map(|b| b.as_slice()))
            .with_cv_outputs(cv_out.iter_mut().map(|b| b.as_mut_slice()));
        unsafe { instance.run(BLOCK, ports).expect("run") };
        features.worker_manager().run_workers();
        let rms: f64 = audio_out
            .iter()
            .flat_map(|b| b.iter())
            .map(|s| (*s as f64) * (*s as f64))
            .sum::<f64>()
            / (BLOCK.max(1) * counts.audio_outputs.max(1)) as f64;
        rms_total += rms;
        if block_i == 0 {
            for seq in &mut atom_in {
                seq.clear();
            }
        }
    }
    println!("mean square over 8 blocks: {rms_total:e}");
    println!(
        "PROBE OK: {}",
        if rms_total > 0.0 {
            "audio produced"
        } else {
            "silent (may be expected)"
        }
    );
}
