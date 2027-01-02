//! The `studio` binary on a computer: reads the command line and opens a window
//! around [`App`].
//!
//! The app itself is a library type whose whole interface is `frame(&mut Ui)`,
//! so `egui_kittest` drives the same code with no window, GPU or audio device.
//! This file is the part no test can reach, so it stays small. The flags are
//! listed in the crate docs.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use applause_studio::app::Later;
use applause_studio::fixture::Shape;
use applause_studio::qa::{Link, Runner, Script};
use applause_studio::{app, backend, event_loop, App, Intent};

/// Every flag there is: its name, its value if it takes one, and what it does.
const FLAGS: [(&str, &str, &str); 18] = [
    ("--demo", "", "open the four-track fixture"),
    ("--big", "", "open the fifty-track fixture"),
    ("--mix", "", "open a small song, mixed"),
    ("--open", "<project>", "open a project"),
    ("--silent", "", "do not open a soundcard"),
    (
        "--no-soundcard",
        "",
        "run the audio without one: everything plays, into nothing",
    ),
    (
        "--soundcard",
        "",
        "with --script: play and record on the real one",
    ),
    (
        "--inputs",
        "<n>",
        "run on a made-up soundcard with n inputs, never a real one",
    ),
    ("--devices", "", "open the audio dialog"),
    (
        "--plugin",
        "<name>",
        "insert a plugin and open its own editor",
    ),
    (
        "--midi",
        "<port>",
        "open a MIDI input and arm something to play",
    ),
    (
        "--record",
        "<seconds>",
        "arm, roll and stop again, making a take",
    ),
    (
        "--costs",
        "",
        "say what the window costs, a line a second on stderr",
    ),
    ("--act", "<verb>", "run one action before the first frame"),
    (
        "--act-in",
        "<seconds>",
        "hold --act and --plugin back until then",
    ),
    (
        "--script",
        "<file>",
        "drive the app from a script, with no window and in throwaway settings",
    ),
    ("--show", "", "with --script: in a real window, to watch it"),
    (
        "--scale",
        "<n>",
        "with --script: pixels to the point in its screenshots (1.5)",
    ),
];

/// What a command line gets that asks for help, or for something there is not.
///
/// Refused rather than passed over, and before anything is opened: a
/// mistyped `--no-soundcard` must not open the soundcard and play.
fn refuse(args: &[String]) -> Option<(String, i32)> {
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            let mut usage = String::from(
                "studio [flags] [files]\n\n\
                 Songs are opened, a tab each. Recordings, MIDI files and banks go on tracks.\n\n",
            );
            for (name, value, what) in FLAGS {
                usage += &format!("  {:<22}{what}\n", format!("{name} {value}"));
            }
            return Some((usage, 0));
        }
        match FLAGS.iter().find(|(name, ..)| name == arg) {
            Some((_, "", _)) => {}
            Some((name, value, _)) => {
                if args.next().is_none() {
                    return Some((format!("{name} takes {value}\n"), 2));
                }
            }
            // What a file manager says when a file is opened with this program.
            None if !arg.starts_with('-') => {
                if !std::path::Path::new(arg).exists() {
                    return Some((format!("there is no file {arg:?}\n"), 2));
                }
            }
            None => {
                let why = format!("{arg:?} is not a flag of studio; --help lists them\n");
                return Some((why, 2));
            }
        }
    }
    None
}

/// The command line, read once.
struct Args {
    demo: bool,
    big: bool,
    mix: bool,
    silent: bool,
    no_soundcard: bool,
    /// Run on a soundcard that is not one, with this many inputs.
    inputs: Option<usize>,
    devices: bool,
    plugin: Option<String>,
    midi: Option<String>,
    record: Option<f32>,
    act: Option<String>,
    act_in: Option<f32>,
    script: Option<String>,
    open: Option<String>,
    files: Vec<PathBuf>,
    costs: bool,
    /// Run the script in a real window rather than in none.
    show: bool,
    /// Pixels to the point, for a script with no window to say.
    scale: f32,
}

impl Args {
    fn parse() -> Self {
        let args: Vec<String> = std::env::args().collect();
        if let Some((says, code)) = refuse(&args) {
            eprint!("{says}");
            std::process::exit(code);
        }
        let flag = |name: &str| args.iter().any(|a| a == name);
        let value = |name: &str| {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let seconds = |name: &str| value(name).and_then(|s| s.parse::<f32>().ok());
        Self {
            demo: flag("--demo"),
            big: flag("--big"),
            mix: flag("--mix"),
            silent: flag("--silent"),
            // A script is heard no more than it is seen, unless it is meant to
            // be.
            no_soundcard: flag("--no-soundcard")
                || flag("--script") && !flag("--show") && !flag("--soundcard"),
            inputs: value("--inputs").and_then(|s| s.parse().ok()),
            devices: flag("--devices"),
            plugin: value("--plugin"),
            midi: value("--midi"),
            record: seconds("--record"),
            act: value("--act"),
            act_in: seconds("--act-in"),
            script: value("--script"),
            open: value("--open"),
            files: files(&args),
            costs: flag("--costs"),
            show: flag("--show"),
            scale: seconds("--scale").unwrap_or(1.5).clamp(0.5, 4.0),
        }
    }
}

/// What is on a command line besides its flags and what they take.
fn files(args: &[String]) -> Vec<PathBuf> {
    let mut args = args.iter().skip(1);
    let mut out = Vec::new();
    while let Some(arg) = args.next() {
        match FLAGS.iter().find(|(name, ..)| name == arg) {
            Some((_, "", _)) => {}
            Some(_) => drop(args.next()),
            // Said in full: a song remembers where it is, and so does the list
            // of recent ones.
            None => out.push(std::path::absolute(arg).unwrap_or_else(|_| arg.into())),
        }
    }
    out
}

/// Point every per-user folder the app reads or writes at a fresh one of its
/// own, so a scripted run starts from the defaults and leaves nothing behind:
/// no keymap of the person's, no autosave offered to them afterwards.
/// Returns the folder, to be removed at the end.
fn sandbox() -> PathBuf {
    let root = std::env::temp_dir().join(format!("applause-qa-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (var, sub) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
    ] {
        let dir = root.join(sub);
        let _ = std::fs::create_dir_all(&dir);
        // Before any thread exists, which is what makes this sound.
        std::env::set_var(var, dir);
    }
    // A script about something this machine remembers (a default MIDI input,
    // a binding) starts from a settings file of its choosing instead.
    if let Some(seed) = std::env::var_os("APPLAUSE_QA_SETTINGS") {
        let dir = root.join("config").join("applause");
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = std::fs::copy(&seed, dir.join("settings.json")) {
            eprintln!("APPLAUSE_QA_SETTINGS: {e}");
        }
    }
    root
}

/// What the window stack has to say when it cannot go on, which it says to a
/// log and to nobody else.
struct Complaints;

impl log::Log for Complaints {
    fn enabled(&self, what: &log::Metadata) -> bool {
        what.level() == log::Level::Error
    }

    fn log(&self, what: &log::Record) {
        if self.enabled(what.metadata()) {
            eprintln!("{}: {}", what.target(), what.args());
        }
    }

    fn flush(&self) {}
}

pub fn main() -> eframe::Result<()> {
    // First: this process may have been started *by* Applause to scan for
    // plugins, in which case it loads them, reports what it found down a pipe
    // and exits here. That keeps a plugin that crashes on load from taking the
    // DAW with it — see `applause_session::scan_worker_hook`.
    applause_session::scan_worker_hook();

    if log::set_logger(&Complaints).is_ok() {
        log::set_max_level(log::LevelFilter::Error);
    }

    let args = Args::parse();
    // A script has no window, and must not be able to open one.
    let headless = args.script.is_some() && !args.show;
    if headless {
        backend::leave_the_desktop(std::env::var_os("APPLAUSE_QA_DISPLAY"));
    }
    let plan = backend::pick();
    if !plan.editors && !headless {
        eprintln!(
            "no X server: a plugin's own editor cannot be given a window here, \
             and the sliders will appear instead"
        );
    }

    // A script is read before the window opens, so a mistake in it is a
    // message and not a window that sits there.
    let script = match args.script.as_deref().map(|p| Script::read(p.as_ref())) {
        Some(Err(why)) => {
            eprintln!("qa: {why}");
            std::process::exit(2);
        }
        Some(Ok(s)) => Some(s),
        None => None,
    };
    let sandbox = script.is_some().then(sandbox);
    let link = Arc::new(Mutex::new(Link::default()));
    let qa_link = Arc::clone(&link);

    let size = [1440.0, 900.0];
    let (scale, costs) = (args.scale, args.costs);
    let build = move |ctx: &egui::Context, render| build(ctx, render, args, script, qa_link);
    let ran = if headless {
        applause_studio::headless::run(size.into(), scale, Arc::clone(&link), build)
            .map_err(|why| eframe::Error::AppCreation(why.into()))
    } else {
        // `web/icon.svg`, 128 wide. Where a desktop goes by the entry in its menu it has
        // the icon from there.
        let icon = eframe::icon_data::from_png_bytes(include_bytes!("icon.png"));
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("Applause")
                .with_icon(icon.unwrap_or_default())
                .with_inner_size(size)
                .with_min_inner_size([720.0, 480.0]),
            ..Default::default()
        };
        event_loop::run(options, costs, build)
    };
    if let Some(dir) = sandbox {
        let _ = std::fs::remove_dir_all(dir);
        let failures = link.lock().map_or(1, |l| l.failures);
        eprintln!("qa: {failures} failed");
        ran?;
        applause_session::leave(failures.min(100) as i32);
    }
    ran?;
    applause_session::leave(0)
}

/// The app the command line asks for, ready for its first frame — in a window
/// or in none.
fn build(
    ctx: &egui::Context,
    render: Option<eframe::egui_wgpu::RenderState>,
    args: Args,
    script: Option<Script>,
    qa_link: Arc<Mutex<Link>>,
) -> App {
    app::setup(ctx);
    let mut app = match (args.demo, args.big) {
        (_, true) => App::demo(Shape::big()),
        (true, _) => App::demo(Shape::demo()),
        _ if args.mix => App::mix(),
        _ => App::new(),
    };
    // Here rather than in `App::new`, so no test reads the developer's
    // `$HOME` or writes into it.
    app.adopt_machine();
    // A plugin's process may end while nothing here moves.
    let wake = ctx.clone();
    app.session.wake_on_trouble(move || wake.request_repaint());
    if let Some(script) = script {
        ctx.add_plugin(Runner::new(script, Arc::clone(&qa_link), render));
        app.qa = Some(qa_link);
    } else {
        // Also the binary's alone: unsaved work is written aside from
        // here on, and whatever a crash left is offered back.
        app.enable_autosave();
    }
    // The one call that opens a soundcard, so no test can. Before
    // `--plugin`, so a plugin is instantiated at the device's rate.
    if args.silent {
        // Nothing runs.
    } else if let Some(inputs) = args.inputs {
        // Never a real card, whatever else was said.
        app.enable_fake_audio(inputs);
    } else if args.no_soundcard {
        app.enable_dry_audio();
    } else {
        app.enable_audio();
    }
    if let Some(path) = args.open.clone() {
        let open = Intent::act_with("project.open", applause_edit::action::Value::Text(path));
        app.dispatch(vec![open]);
    }
    app.open_files(args.files.clone());
    if args.devices {
        app.perform_own("audio.settings");
    }
    if let Some(port) = &args.midi {
        println!("{}", app.qa_open_midi(port));
    }
    match args.act_in {
        // Held back until the app is up and idle — see `App::qa_later`.
        // A plugin editor opened before the app's own window exists
        // would be behind it.
        Some(secs) => {
            let later: Vec<Later> = (args.act.clone().map(Later::Act).into_iter())
                .chain(args.plugin.clone().map(Later::Plugin))
                .collect();
            if !later.is_empty() {
                println!("{}", app.qa_later(secs, later));
            }
        }
        None => {
            let act = args.act.clone().map(Later::Act);
            match args.plugin.clone().map(Later::Plugin) {
                // An editor is told the display's scale, and there is none to
                // tell it before a frame has been begun.
                Some(plugin) => {
                    app.qa_later(0.0, [plugin].into_iter().chain(act).collect());
                }
                None => app.dispatch(args.act.iter().cloned().map(Intent::act).collect()),
            }
        }
    }
    // After `--midi`, so the pass has something to record.
    if let Some(secs) = args.record {
        println!("{}", app.qa_record(secs));
    }
    app
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_told_from_a_flag_and_from_what_a_flag_takes() {
        let dir = tempfile::tempdir().unwrap();
        let song = dir.path().join("My song.applause");
        std::fs::write(&song, "").unwrap();
        let song = song.to_string_lossy().into_owned();
        let say = |args: &[&str]| {
            let all = ["studio"].iter().chain(args);
            all.map(|a| a.to_string()).collect::<Vec<String>>()
        };
        let args = say(&["--silent", "--inputs", "4", &song]);
        assert!(refuse(&args).is_none());
        assert_eq!(files(&args), [PathBuf::from(&song)]);
        let gone = refuse(&say(&["nothing.applause"])).expect("refused");
        assert!(gone.0.contains("there is no file"), "{}", gone.0);
        assert_eq!(refuse(&say(&["--slient"])).unwrap().1, 2);
    }
}
