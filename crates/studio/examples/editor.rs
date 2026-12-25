//! One plugin's own editor, open on a session with a tone going through it.
//!
//! ```text
//! cargo run -p applause-studio --example editor -- "instrument tuner" --tones 0,440,330 --shot /tmp/tuna
//! ```
//!
//! A tuner, a meter or an analyser draws what the running plugin sends it, and
//! no headless test can see whether the picture moved. This is everything the
//! app does for one — the session, the window, the pump — without the app: an
//! armed audio track with input monitoring on and **the transport stopped**,
//! which is how a tuner is used. Each tone is held for `--hold` seconds (2),
//! then the window is written to `<shot>-<n>.png` with ImageMagick's `import`.
//! A frequency of 0 is silence.
//!
//! `--automate` draws a lane that takes the plugin's first parameter (or the
//! first with `--param <name>` in its name) to one end of its range while the
//! first tone is held, and rolls, so a knob that does not follow its automation
//! can be seen too.
//!
//! A plugin's editor needs an X server, and this will not borrow the person's:
//! it draws on the private one `APPLAUSE_QA_DISPLAY` names, as `studio
//! --script` does, or on the desktop if told to with `--show`.
//!
//! With no arguments it lists what there is. The name is matched against what
//! the app's own plugin scan found, so the first run on a machine that has
//! never scanned takes as long as a scan does.

use std::time::{Duration, Instant};

use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::curve::Interp;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{PluginCommand, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_session::{Catalogue, Config, GuiHome, HostWindow, PluginKind, Session};
use applause_studio::native::Windows;
use applause_time::MusicalTime;

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;
const FRAME: Duration = Duration::from_micros(16_667);

fn main() {
    // The plugin scan runs copies of this program.
    applause_session::scan_worker_hook();
    // Before anything can connect to a display: a plugin opens its own.
    if !std::env::args().any(|a| a == "--show") {
        applause_studio::backend::leave_the_desktop(std::env::var_os("APPLAUSE_QA_DISPLAY"));
    }
    if let Err(why) = run() {
        eprintln!("{why}");
        std::process::exit(1);
    }
    // Not by returning: some plugins crash in their own exit handlers.
    std::process::exit(0);
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1).cloned()
    };
    let needle = args.first().map(|a| a.to_lowercase());
    if needle.is_some() && std::env::var_os("DISPLAY").is_none() {
        return Err("nowhere to draw: set APPLAUSE_QA_DISPLAY to a private X \
                    server, or pass --show to use the desktop"
            .into());
    }
    let tones: Vec<f32> = value("--tones")
        .unwrap_or_else(|| "0,440,330".into())
        .split(',')
        .filter_map(|t| t.parse().ok())
        .collect();
    let hold = value("--hold").and_then(|h| h.parse().ok()).unwrap_or(2.0);
    let shot = value("--shot");

    let mut session = Session::new(Config {
        sample_rate: RATE,
        max_block: BLOCK,
        ..Config::default()
    });
    session.set_catalogue(Catalogue::builtins());
    session.scan_plugins();
    let Some(needle) = needle else {
        for o in session.catalogue().offers() {
            println!("{} {}", o.name, o.format.tag());
        }
        return Ok(());
    };
    let offer = session
        .catalogue()
        .offers()
        .iter()
        .find(|o| {
            format!("{} {}", o.name, o.format.tag())
                .to_lowercase()
                .contains(&needle)
        })
        .cloned()
        .ok_or_else(|| format!("no plugin matching {needle:?}"))?;

    let (track, id) = (session.ids().track(), session.ids().processor());
    insert(&mut session, track, id, offer.kind, offer.plugin.clone());
    session.set_inputs(vec![0, 1]);
    session.set_monitoring(true);

    let home = session.plugin_gui_home(id)?;
    println!("{} [{}], editor {home:?}", offer.name, offer.format.tag());
    let mut windows = Windows::default();
    let window = match home {
        GuiHome::Embedded => Some(windows.open(id, &offer.name, None)?),
        GuiHome::Floating => None,
    };
    let size = session.open_plugin_gui(
        id,
        window.map(|x11| HostWindow { x11, scale: None }),
        &offer.name,
    )?;
    if let Some((w, h)) = size {
        windows.resize(id, w, h);
    }

    if args.iter().any(|a| a == "--automate") {
        let name = value("--param").unwrap_or_default();
        sweep(&mut session, track, id, &name, hold as f64)?;
    }
    let mut phase = 0.0f32;
    let mut owed = 0.0f32;
    for (n, &hz) in tones.iter().enumerate() {
        let until = Instant::now() + Duration::from_secs_f32(hold);
        let mut edits = 0;
        let mut frame = 0u32;
        while Instant::now() < until {
            let next = Instant::now() + FRAME;
            owed += RATE * FRAME.as_secs_f32();
            while owed >= BLOCK as f32 {
                owed -= BLOCK as f32;
                block(&mut session, &mut phase, hz);
            }
            for (_, tick) in session.pump_plugin_guis() {
                edits += tick.edits.len();
                if let Some((w, h)) = tick.resize {
                    windows.resize(id, w, h);
                }
            }
            windows.closed_by_user();
            frame += 1;
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        println!("{hz} Hz for {hold} s: {frame} pumps, {edits} edits from the editor");
        if let (Some(prefix), Some(window)) = (&shot, window) {
            let file = format!("{prefix}-{n}.png");
            let done = std::process::Command::new("import")
                .args(["-window", &window.to_string(), &file])
                .status();
            println!("  {file}: {done:?}");
        }
    }
    session.close_plugin_guis();
    windows.close(id);
    Ok(())
}

/// A track that hears the outside world, with the plugin on it.
fn insert(
    session: &mut Session,
    track: TrackId,
    id: ProcessorId,
    kind: PluginKind,
    plugin: applause_model::plugin::PluginRef,
) {
    let (slot, of) = match kind {
        PluginKind::Instrument => (PluginSlot::Instrument, TrackKind::Midi),
        PluginKind::Effect => (PluginSlot::Fx(0), TrackKind::Audio),
    };
    session.edit_all([
        TrackCommand::Add {
            id: track,
            kind: of,
            name: "in".into(),
        }
        .into(),
        TrackCommand::SetArm {
            id: track,
            arm: true,
        }
        .into(),
        PluginCommand::Insert {
            track,
            slot,
            id,
            plugin,
        }
        .into(),
    ]);
}

/// A lane that takes the first parameter with `name` in its name from where it is to the
/// further end of its range in `seconds`, and the transport rolling over it.
fn sweep(
    session: &mut Session,
    track: TrackId,
    processor: ProcessorId,
    name: &str,
    seconds: f64,
) -> Result<(), String> {
    let param = session
        .params(processor)
        .iter()
        .find(|p| p.name.to_lowercase().contains(&name.to_lowercase()))
        .cloned()
        .ok_or("no such parameter")?;
    let from = param.value as f64;
    let to = match param.max - param.value > param.value - param.min {
        true => param.max as f64,
        false => param.min as f64,
    };
    let lane = session.ids().lane();
    // The tempo is the new project's own, 120 to the minute.
    let end = MusicalTime::from_beats(seconds * 2.0);
    let point = |at, value| AutomationCommand::SetPoint {
        track,
        lane,
        at,
        value,
        interp: Interp::Linear,
        tension: 0.0,
    };
    session.edit_all([
        AutomationCommand::AddLane {
            track,
            lane,
            target: AutomationTarget::PluginParam {
                processor,
                param: param.id,
            },
            default: from,
            scale: Some(param.scale()),
        }
        .into(),
        point(MusicalTime::ZERO, from).into(),
        point(end, to).into(),
    ]);
    println!("sweeping {} from {from} to {to}", param.name);
    session.transport(TransientCommand::Play);
    Ok(())
}

/// One block of tone in at the input and through the engine.
fn block(session: &mut Session, phase: &mut f32, hz: f32) {
    let mut input = [0.0f32; BLOCK * 2];
    for frame in input.as_chunks_mut::<2>().0 {
        *phase = (*phase + hz / RATE).fract();
        let s = match hz > 0.0 {
            true => (*phase * std::f32::consts::TAU).sin() * 0.4,
            false => 0.0,
        };
        *frame = [s; 2];
    }
    session.write_input(&input, 2);
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    session.render(&mut l, &mut r);
}
