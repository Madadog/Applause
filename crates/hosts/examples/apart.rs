//! A plugin in a process of its own against the same one in this process: whether
//! it sounds the same, and what it costs.
//!
//! ```text
//! cargo run -p applause-hosts --features clap,lv2,vst3 --example apart -- \
//!     sound clap|vst3|lv2 <bundle, or URI> [--apart]
//!     cost  clap|vst3|lv2 <bundle, or URI> <copies> <frames> [--apart] [--busy] [--saving]
//! ```
//!
//! `sound` plays eight seconds with everything in them that a plugin can be told,
//! keeps its state, gives it to a second copy and plays that too, and prints a
//! sum of every bit. Run twice, a plugin with chance in it prints two sums, and
//! there is nothing to compare.
//!
//! `cost` is a sound card for ten seconds: every block on time, at real-time
//! priority if that is allowed, and how long the playing took of each. `--busy`
//! has every core working at something else meanwhile, and `--saving` reads the
//! state of one copy every second, as is done while an editor is open, only ten
//! times as often.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use applause_hosts::apart::{self, child::run_if_child, Keeper};
use applause_hosts::{instantiate_desc, load_handle_state, save_handle_state};
use applause_hosts::{Instantiated, PluginDesc, PluginHandle, PluginKey};
use applause_plugin::{NoteEvent, NoteExpr, Plugin, PluginKind, SongPosition};

const RATE: f32 = 48_000.0;

fn main() {
    run_if_child();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let [what, format, which, rest @ ..] = &args[..] else {
        panic!("what, which format, and which plugin?");
    };
    let offers = match format.as_str() {
        "clap" => applause_hosts::clap_host::scan_clap_bundle(which.as_ref()),
        "vst3" => applause_hosts::vst3_host::scan_vst3_bundle(which.as_ref()),
        _ => applause_hosts::lv2_host::scan_lv2()
            .into_iter()
            .filter(|d| matches!(&d.key, PluginKey::Lv2 { uri } if uri == which))
            .collect(),
    };
    let Some(desc) = offers.first() else {
        return println!("apart: nothing in it");
    };
    let keeper = flag("--apart").then(Keeper::default);
    let make = || make(desc, keeper.as_ref());
    match what.as_str() {
        "sound" => println!("apart: {} {}", desc.name, sound(&make)),
        _ => {
            let number = |k: usize| rest[k].parse::<usize>().expect("a number");
            let (busy, saving) = (flag("--busy"), flag("--saving"));
            let handles = cost(&make, number(0), number(1), busy, saving);
            if let Some((_, pid)) = keeper.as_ref().and_then(|k| k.running().first().cloned()) {
                println!("apart: its process has {} MB", memory(pid));
            }
            drop(handles); // and the process with them
        }
    }
    applause_hosts::leave(0);
}

fn make(desc: &PluginDesc, keeper: Option<&Keeper>) -> Result<Instantiated, String> {
    match keeper {
        Some(k) => k.make(&desc.key.plugin_ref(), RATE, 512, false),
        None => instantiate_desc(desc, RATE, 512),
    }
}

// --- sound --------------------------------------------------------------------

fn sound(make: &dyn Fn() -> Result<Instantiated, String>) -> String {
    let mut one = match make() {
        Ok(one) => one,
        Err(why) => return format!("not made: {why}"),
    };
    let mut handle = one.handle.take().expect("a hosted plugin has one");
    let params = handle.param_list().unwrap_or_else(|| one.plugin.params());
    let ids: Vec<(u32, f32, f32)> = params.iter().map(|p| (p.id, p.min, p.max)).collect();
    let (first, loud) = play(one.plugin, &ids);
    let state = save_handle_state(&mut handle);
    let Ok(mut two) = make() else {
        return "no second one".into();
    };
    if let (Some(state), Some(h)) = (&state, &mut two.handle) {
        load_handle_state(h, state);
    }
    let (second, _) = play(two.plugin, &ids);
    let mut values = two.handle.as_mut().and_then(PluginHandle::param_list);
    if let (Some(list), Some(h)) = (&mut values, &mut two.handle) {
        let far = Instant::now() + Duration::from_secs(2);
        h.read_params(list, &|_| false, far);
    }
    let values: Vec<u32> = values.iter().flatten().map(|p| p.value.to_bits()).collect();
    for h in [Some(&mut handle), two.handle.as_mut()]
        .into_iter()
        .flatten()
    {
        if let PluginHandle::Apart(h) = h {
            if let Some(trouble) = h.trouble() {
                println!("apart: {trouble:?}");
            }
        }
    }
    println!("state: {} bytes", state.map_or(0, |s| s.len()));
    format!(
        "{first:016x} {second:016x} params {:016x} of {}, loudest {loud:.3}",
        sum(&values),
        ids.len()
    )
}

fn sum(of: &impl Hash) -> u64 {
    let mut sum = DefaultHasher::new();
    of.hash(&mut sum);
    sum.finish()
}

/// Every bit of what it plays, and how loud that gets.
fn play(mut plugin: Box<dyn Plugin>, ids: &[(u32, f32, f32)]) -> (u64, f32) {
    let ids = ids.to_vec();
    let on_a_thread = std::thread::spawn(move || {
        let mut noise = 7u32;
        let mut next = move || {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (noise >> 8) as f32 / (1 << 24) as f32
        };
        let (mut sums, mut loud) = (DefaultHasher::new(), 0f32);
        let mut at = 0i64;
        let mut block = 0;
        while at < 8 * RATE as i64 {
            let n = [256, 512, 64, 100, 1, 480][block % 6];
            let mut l: Vec<f32> = (0..n).map(|_| next() - 0.5).collect();
            let mut r: Vec<f32> = (0..n).map(|_| next() - 0.5).collect();
            if plugin.kind() == PluginKind::Instrument {
                l.fill(0.0);
                r.fill(0.0);
            }
            if plugin.follows_song() {
                plugin.set_song(&[song_at(at)]);
            }
            let key: Vec<f32> = (0..n).map(|_| next() - 0.5).collect();
            plugin.set_sidechain(&key);
            // After a while as it was made, knobs of all sorts are turned.
            if block % 50 == 25 && block > 400 && !ids.is_empty() {
                let (id, min, max) = ids[block * 7 % ids.len()];
                plugin.set_param(id, min + (max - min) * next());
            }
            let notes = notes_at(block, n);
            plugin.process(&mut l, &mut r, &notes);
            plugin.take_param_edits(&mut |id, v| (id, v.to_bits()).hash(&mut sums));
            plugin.latency().hash(&mut sums);
            for s in l.iter().chain(&r) {
                s.to_bits().hash(&mut sums);
                loud = loud.max(s.abs());
            }
            at += n as i64;
            block += 1;
            if block == 900 {
                plugin.all_notes_off();
            }
        }
        drop(plugin);
        (sums.finish(), loud)
    });
    on_a_thread.join().expect("it plays")
}

fn song_at(sample: i64) -> SongPosition {
    let beat = sample as f64 / f64::from(RATE) * 2.0;
    SongPosition {
        frame: 0,
        playing: true,
        recording: false,
        sample,
        beat,
        tempo: 120.0,
        meter: (4, 4),
        bar: (beat / 4.0) as i32,
        bar_start: (beat / 4.0).floor() * 4.0,
        looping: None,
    }
}

fn notes_at(block: usize, n: usize) -> Vec<NoteEvent> {
    let frame = (n / 2) as u32;
    let pitch = 48 + (block / 40 % 24) as u8;
    match block % 40 {
        0 => vec![NoteEvent::On {
            frame,
            pitch,
            velocity: 0.7,
            channel: 0,
        }],
        10 => vec![
            NoteEvent::Cc {
                frame,
                controller: 1,
                value: (block % 128) as u8,
                channel: 0,
            },
            NoteEvent::PitchBend { frame, value: 2000, channel: 0 },
            NoteEvent::Expression {
                frame,
                pitch,
                which: NoteExpr::Tuning,
                value: 0.5,
            },
        ],
        20 => vec![NoteEvent::PitchBend { frame, value: 0, channel: 0 }],
        30 => vec![NoteEvent::Off { frame, pitch, channel: 0 }],
        _ => Vec::new(),
    }
}

// --- cost ---------------------------------------------------------------------

fn cost(
    make: &dyn Fn() -> Result<Instantiated, String>,
    copies: usize,
    frames: usize,
    busy: bool,
    saving: bool,
) -> Vec<PluginHandle> {
    let from = Instant::now();
    let mut made: Vec<Instantiated> = (0..copies).map(|_| make().expect("it is made")).collect();
    let took = from.elapsed();
    if busy {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        for _ in 0..cores {
            std::thread::spawn(|| loop {
                std::hint::spin_loop();
            });
        }
    }
    let mut plugins: Vec<Box<dyn Plugin>> = Vec::new();
    let mut handles = Vec::new();
    for it in made.drain(..) {
        plugins.push(it.plugin);
        handles.push(it.handle.expect("it has one"));
    }
    let period = Duration::from_secs_f64(frames as f64 / f64::from(RATE));
    let card = std::thread::spawn(move || {
        real_time();
        let blocks = (10.0 / period.as_secs_f64()) as usize;
        let mut times = Vec::with_capacity(blocks);
        let (mut l, mut r) = (vec![0.0f32; frames], vec![0.0f32; frames]);
        let start = Instant::now();
        for k in 0..blocks {
            let due = start + period * k as u32;
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            let from = Instant::now();
            {
                let _live = apart::live(frames, RATE);
                for p in &mut plugins {
                    l.fill(0.01);
                    r.fill(0.01);
                    p.process(&mut l, &mut r, &[]);
                }
            }
            times.push(from.elapsed());
        }
        times
    });
    let mut longest = Duration::ZERO;
    while saving && !card.is_finished() {
        std::thread::sleep(Duration::from_secs(1));
        let from = Instant::now();
        save_handle_state(&mut handles[0]);
        longest = longest.max(from.elapsed());
    }
    if saving {
        println!("apart: saving took up to {} ms", longest.as_millis());
    }
    let mut times = card.join().expect("it plays");
    let late = times.iter().filter(|t| **t > period).count();
    let worst = (0..times.len()).max_by_key(|k| times[*k]).unwrap_or(0);
    times.sort();
    let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize].as_secs_f64() * 1e6;
    let missed: u32 = handles
        .iter()
        .map(|h| match h {
            PluginHandle::Apart(h) => h.lates(),
            _ => 0,
        })
        .sum();
    println!(
        "apart: {copies} of them, {frames} frames ({:.0} us): made in {} ms; a block took {:.1} us, 99% under {:.1}, worst {:.1} (block {worst}); {late} of {} over time, {missed} answers missed",
        period.as_secs_f64() * 1e6,
        took.as_millis(),
        at(0.5),
        at(0.99),
        at(1.0),
        times.len(),
    );
    handles
}

/// As a sound card's thread is run (`applause_io::realtime`).
fn real_time() {
    let param = libc::sched_param { sched_priority: 74 };
    // SAFETY: about the calling thread.
    if unsafe { libc::sched_setscheduler(0, libc::SCHED_FIFO, &param) } != 0 {
        println!("apart: without real-time priority");
    }
}

/// What a process has to itself, in megabytes: what is not shared with others
/// counts whole and what is counts in part.
fn memory(pid: u32) -> u64 {
    let held = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).unwrap_or_default();
    let line = held.lines().find_map(|l| l.strip_prefix("Pss:"));
    let kb = line.and_then(|l| l.trim().split(' ').next()?.parse::<u64>().ok());
    kb.unwrap_or(0) / 1000
}
