//! **Driving the running app from a script** — synthetic input into any of
//! its windows, screenshots of them, and the session's state as JSON, all from
//! inside the program (`studio --script <file>`).
//!
//! Desktop automation (xdotool, ydotool) acts on the person's real keyboard
//! and pointer, and on Wayland mostly cannot act at all. This goes nowhere
//! near either. An egui [`Plugin`](egui::Plugin) sees every window's input just before egui
//! reads it — the popped-out mixer and roll included — so it adds events
//! there, and takes the desktop's own events out while a script runs, so a
//! hand on the mouse cannot disturb a run and a run cannot move anyone's
//! mouse. It also sees every window's output, where it reads the
//! accessibility tree to find a widget by its label, and renders the window
//! offscreen for a screenshot. (eframe's own screenshot command does nothing
//! for a popped-out window, so this does not use it for any.)
//!
//! # The script
//!
//! One step a line; `#` starts a comment; text with spaces goes in double
//! quotes. A trailing `in <window>` — `main`, `mixer`, `roll`, `visualiser`, `loop` or
//! `looper` — picks the
//! window, `main` by default. Coordinates are points from the window's top
//! left; a widget can be named by its label instead, and `#2` after it means
//! the second widget with that label.
//!
//! | step | does |
//! |---|---|
//! | `wait 0.5` | let half a second pass |
//! | `frames 3` | let three frames pass |
//! | `act view.detach-mixer` | run a registry action, as a menu would |
//! | `key ctrl+z` | press and release a chord, written as in the keymap |
//! | `type "Bridge"` | type text |
//! | `click 120 80`, `click "Count off"`, `click "Remove" #2` | left click |
//! | `right-click …`, `double-click …` | likewise |
//! | `drag 10 10 200 10` | press at one point, move, release at another |
//! | `press 10 10`, `release 200 10` | half a drag each, to look at one in flight |
//! | `hover 120 80`, `hover "Fit"` | move the pointer there and leave it |
//!
//! `drag`, `press`, `release` and `hover` take a trailing `with ctrl+shift`
//! (any of `ctrl`, `shift`, `alt`), held for the whole step.
//! | `shot out.png` | save a screenshot of the window as a PNG (a relative path is beside the script) |
//! | `dump state.json` | write the document, preferences, transport and view |
//! | `expect label "Count 2"`, `expect no-label "…"`, `expect status "…"` | check |
//! | `resize 1000 700` | make the window this many points wide and tall |
//! | `time 120` | draw 120 frames and log how long each took, and how many shapes |
//! | `input 3 -12`, `input all off`, `device lose` | turn the made-up soundcard of `--inputs N` ([`crate::fake`]) |
//! | `quit` | close, without asking about unsaved work |
//!
//! Each step is logged to stderr as it runs. A failed `expect` is logged and
//! counted, and the run goes on; the count is the process's exit status.
//!
//! The binary also runs a script in throwaway settings, state and data
//! folders, so a run never reads the person's keymap or leaves an autosave
//! behind for them to be offered, and **with no window** ([`crate::headless`]),
//! so it never lands on their screen either. `--show` runs it in a real one.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui_wgpu::{self, wgpu};
use egui::{
    pos2, Context, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, ViewportId,
};

use applause_edit::keymap::KeyChord;

use crate::keys;

/// Which of the app's windows a step is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Window {
    Main,
    Mixer,
    Roll,
    Visualiser,
    Loop,
    Looper,
}

impl Window {
    fn id(self) -> ViewportId {
        match self {
            Window::Main => ViewportId::ROOT,
            Window::Mixer => ViewportId::from_hash_of(crate::app::MIXER_VIEWPORT),
            Window::Roll => ViewportId::from_hash_of(crate::app::ROLL_VIEWPORT),
            Window::Visualiser => ViewportId::from_hash_of(crate::app::VISUALISER_VIEWPORT),
            Window::Loop => ViewportId::from_hash_of(crate::app::LOOP_VIEWPORT),
            Window::Looper => ViewportId::from_hash_of(crate::app::LOOPER_VIEWPORT),
        }
    }

    fn named(name: &str) -> Option<Window> {
        match name {
            "main" => Some(Window::Main),
            "mixer" => Some(Window::Mixer),
            "roll" => Some(Window::Roll),
            "visualiser" => Some(Window::Visualiser),
            "loop" => Some(Window::Loop),
            "looper" => Some(Window::Looper),
            _ => None,
        }
    }
}

/// Where a pointer step aims.
#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    At(Pos2),
    /// The `n`th widget (from 1) with this accessibility label.
    Label(String, usize),
}

/// What a step checks.
#[derive(Clone, PartialEq, Debug)]
pub enum Expect {
    Label(String, Window),
    NoLabel(String, Window),
    Status(String),
}

/// One line of a script.
#[derive(Clone, PartialEq, Debug)]
pub enum Step {
    Wait(f64),
    Frames(u32),
    Act(String),
    Key(KeyChord, Window),
    Type(String, Window),
    Click {
        at: Target,
        button: PointerButton,
        double: bool,
        window: Window,
    },
    Drag {
        from: Target,
        to: Target,
        mods: Modifiers,
        window: Window,
    },
    /// The left button going down (`down`) or up, and nothing else.
    Press {
        at: Target,
        down: bool,
        mods: Modifiers,
        window: Window,
    },
    Hover(Target, Modifiers, Window),
    Shot(PathBuf, Window),
    Dump(PathBuf),
    Expect(Expect),
    Resize(egui::Vec2, Window),
    Time(u32),
    /// A line for the soundcard that is not one: `input …` or `device …`.
    Fake(String),
    Quit,
}

/// A parsed script: its steps, each with the line it came from.
#[derive(Clone, Debug, Default)]
pub struct Script {
    pub steps: Vec<(usize, Step)>,
}

impl Script {
    pub fn parse(text: &str) -> Result<Script, String> {
        let mut steps = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let n = n + 1;
            let words = words(line).map_err(|e| format!("line {n}: {e}"))?;
            if words.is_empty() {
                continue;
            }
            let step = step(&words).map_err(|e| format!("line {n}: {e}"))?;
            steps.push((n, step));
        }
        Ok(Script { steps })
    }

    pub fn read(path: &Path) -> Result<Script, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("could not read {}: {e}", path.display()))?;
        let mut script = Script::parse(&text)?;
        // A picture or a dump named without a folder goes beside the script
        // that asked for it — not wherever the program was started from,
        // which is the root of the repository more often than not.
        let beside = path.parent().unwrap_or(Path::new(""));
        for (_, step) in &mut script.steps {
            if let Step::Shot(to, _) | Step::Dump(to) = step {
                if to.is_relative() {
                    *to = beside.join(&*to);
                }
            }
        }
        Ok(script)
    }
}

/// A line's words: whitespace-separated, double quotes holding spaces, `#`
/// outside quotes starting a comment — except `#2`, which is an index.
fn words(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            let mut word = String::new();
            loop {
                match chars.next() {
                    Some('"') => break,
                    Some(c) => word.push(c),
                    None => return Err("a quote is not closed".into()),
                }
            }
            // Marked, so `"#2"` typed as text is not mistaken for an index.
            out.push(format!("\u{0}{word}"));
        } else if c == '#' {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                word.push(c);
                chars.next();
            }
            if word.len() > 1 && word[1..].chars().all(|c| c.is_ascii_digit()) {
                out.push(word);
            } else {
                break;
            }
        } else {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                word.push(c);
                chars.next();
            }
            out.push(word);
        }
    }
    Ok(out)
}

/// A word with the quote marker taken off.
fn text(word: &str) -> &str {
    word.strip_prefix('\u{0}').unwrap_or(word)
}

fn step(words: &[String]) -> Result<Step, String> {
    // `in <window>` off the end, if it is there.
    let (words, window) = match words {
        [rest @ .., inn, name] if inn == "in" => {
            let w = Window::named(name).ok_or_else(|| {
                format!("no window `{name}`: main, mixer, roll, visualiser or loop")
            })?;
            (rest, w)
        }
        _ => (words, Window::Main),
    };
    // And `with <mods>` before that.
    let (words, mods) = match words {
        [rest @ .., with, m] if with == "with" => (rest, modifiers(m)?),
        _ => (words, Modifiers::NONE),
    };
    let [verb, args @ ..] = words else {
        return Err("empty".into());
    };
    let one = || -> Result<&str, String> {
        match args {
            [a] => Ok(text(a)),
            _ => Err(format!("`{verb}` takes one argument")),
        }
    };
    let number = |s: &str| -> Result<f64, String> {
        s.parse::<f64>()
            .map_err(|_| format!("`{s}` is not a number"))
    };
    Ok(match verb.as_str() {
        "wait" => Step::Wait(number(one()?)?),
        "frames" => Step::Frames(number(one()?)? as u32),
        "act" => Step::Act(one()?.to_string()),
        "key" => {
            let chord: KeyChord = one()?
                .parse()
                .map_err(|e: applause_edit::keymap::KeyError| e.0)?;
            Step::Key(chord, window)
        }
        "type" => Step::Type(one()?.to_string(), window),
        "click" | "right-click" | "double-click" => {
            let (at, rest) = target(args)?;
            if !rest.is_empty() {
                return Err(format!("`{verb}` takes one target"));
            }
            Step::Click {
                at,
                button: match verb.as_str() {
                    "right-click" => PointerButton::Secondary,
                    _ => PointerButton::Primary,
                },
                double: verb == "double-click",
                window,
            }
        }
        "hover" => {
            let (at, rest) = target(args)?;
            if !rest.is_empty() {
                return Err("`hover` takes one target".into());
            }
            Step::Hover(at, mods, window)
        }
        "drag" => {
            let (from, rest) = target(args)?;
            let (to, rest) = target(rest)?;
            if !rest.is_empty() {
                return Err("`drag` takes two targets".into());
            }
            Step::Drag {
                from,
                to,
                mods,
                window,
            }
        }
        "press" | "release" => {
            let (at, rest) = target(args)?;
            if !rest.is_empty() {
                return Err(format!("`{verb}` takes one target"));
            }
            Step::Press {
                at,
                down: verb == "press",
                mods,
                window,
            }
        }
        "shot" => Step::Shot(PathBuf::from(one()?), window),
        "dump" => Step::Dump(PathBuf::from(one()?)),
        "expect" => match args {
            [what, label] if what == "label" => {
                Step::Expect(Expect::Label(text(label).into(), window))
            }
            [what, label] if what == "no-label" => {
                Step::Expect(Expect::NoLabel(text(label).into(), window))
            }
            [what, status] if what == "status" => Step::Expect(Expect::Status(text(status).into())),
            _ => return Err("`expect label|no-label|status \"…\"`".into()),
        },
        "resize" => match args {
            [w, h] => Step::Resize(egui::vec2(number(w)? as f32, number(h)? as f32), window),
            _ => return Err("`resize` takes a width and a height".into()),
        },
        "time" => Step::Time((number(one()?)? as u32).max(1)),
        "input" | "device" => Step::Fake(format!("{verb} {}", args.join(" "))),
        "quit" => Step::Quit,
        _ => return Err(format!("no step `{verb}`")),
    })
}

/// `ctrl+shift` and the like, as modifiers held through a step.
fn modifiers(word: &str) -> Result<Modifiers, String> {
    let mut m = Modifiers::NONE;
    for k in text(word).split('+') {
        match k {
            "ctrl" => {
                m.ctrl = true;
                m.command = true;
            }
            "shift" => m.shift = true,
            "alt" => m.alt = true,
            _ => return Err(format!("no modifier `{k}`: ctrl, shift or alt")),
        }
    }
    Ok(m)
}

/// A target off the front of `args`: two numbers, or a label and an optional
/// `#n`. Returns what is left.
fn target(args: &[String]) -> Result<(Target, &[String]), String> {
    if let [x, y, rest @ ..] = args {
        if let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>()) {
            return Ok((Target::At(pos2(x, y)), rest));
        }
    }
    match args {
        [label, n, rest @ ..] if n.starts_with('#') => {
            let n = n[1..]
                .parse::<usize>()
                .map_err(|_| format!("`{n}` is not an index"))?;
            Ok((Target::Label(text(label).into(), n.max(1)), rest))
        }
        [label, rest @ ..] => Ok((Target::Label(text(label).into(), 1), rest)),
        [] => Err("a target is missing".into()),
    }
}

/// What the script and the app say to each other. The runner lives inside
/// egui, which the app cannot reach, so the two meet here.
#[derive(Debug, Default)]
pub struct Link {
    /// Actions to run, in order: the app dispatches them at the top of its
    /// next frame.
    pub acts: Vec<String>,
    /// Where to write the state, at the top of the app's next frame.
    pub dumps: Vec<PathBuf>,
    /// What to tell the soundcard that is not one — see [`crate::fake`].
    pub fakes: Vec<String>,
    /// The app's status line, as of its last frame, for `expect status`.
    pub status: String,
    /// Close the app, without asking.
    pub quit: bool,
    /// How many expectations have failed.
    pub failures: u32,
    /// The script has run out of steps. Without a window to leave open, that
    /// is the end of the run.
    pub finished: bool,
}

/// One frame's worth of synthetic input for one window.
#[derive(Clone, Debug, Default)]
struct Frame {
    events: Vec<Event>,
    modifiers: Modifiers,
}

/// A step that takes more than a frame.
#[derive(Debug)]
enum Running {
    /// Waiting for a time, on the root window's clock.
    Until(f64),
    /// Waiting for this many more frames.
    Frames(u32),
    /// Input to deliver to a window, a frame at a time.
    Inject {
        window: Window,
        frames: VecDeque<Frame>,
        /// Frames waited for the window to be drawn at all.
        waited: u32,
    },
    /// Timing the main window's frames, the last one's shapes counted.
    Time { left: u32, took: Vec<f32> },
    /// A screenshot to take of a window at the end of its next pass.
    Shot {
        window: Window,
        path: PathBuf,
        waited: u32,
    },
}

/// How long a step waits for its window to appear before it gives up.
const PATIENCE: u32 = 120;

/// Frames to let pass after input or a screenshot, before the next step: the
/// frame the input lands in acts on it, and the one after draws the result —
/// which is what an `expect` after it has to see.
const SETTLE: u32 = 2;

/// The plugin that runs a script.
pub struct Runner {
    steps: VecDeque<(usize, Step)>,
    running: Option<(usize, Running)>,
    link: Arc<Mutex<Link>>,
    render: Option<egui_wgpu::RenderState>,
    /// The windows whose pass is in progress, innermost last: a popped-out
    /// window runs inside the main window's pass.
    passes: Vec<ViewportId>,
    /// Windows whose last pass asked to be run again: their next pass is the
    /// same frame's, and a step must not advance in it.
    discarded: std::collections::HashSet<ViewportId>,
    /// Frames of the main window so far, the clock when input carries none.
    frames: u64,
    /// Each window's labelled widgets as of its last pass, in points.
    labels: HashMap<ViewportId, Vec<(String, egui::Rect)>>,
    /// Each window's size, in points, from its own input: in the output hook
    /// the context may already be back in the window that contains it.
    sizes: HashMap<ViewportId, egui::Rect>,
    /// Asked of a window, to send when egui is next not in the middle of
    /// something.
    commands: Vec<(ViewportId, egui::ViewportCommand)>,
    /// When the main window's pass began, for `time`.
    began: Option<std::time::Instant>,
    /// Whether a step is still to come. While it is, the desktop's own input
    /// is kept out.
    active: bool,
}

impl Runner {
    /// A runner for `script`. `render` is what screenshots are drawn with; with
    /// none (in a test), a `shot` step fails.
    pub fn new(
        script: Script,
        link: Arc<Mutex<Link>>,
        render: Option<egui_wgpu::RenderState>,
    ) -> Self {
        Self {
            steps: script.steps.into(),
            running: None,
            link,
            render,
            passes: Vec::new(),
            discarded: Default::default(),
            frames: 0,
            labels: HashMap::new(),
            sizes: HashMap::new(),
            commands: Vec::new(),
            began: None,
            active: true,
        }
    }

    fn link(&self) -> std::sync::MutexGuard<'_, Link> {
        self.link.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn fail(&self, line: usize, why: &str) {
        eprintln!("qa: line {line}: FAILED: {why}");
        self.link().failures += 1;
    }

    /// Where a target is in `window`, as of its last pass.
    fn locate(&self, target: &Target, window: Window) -> Result<Pos2, String> {
        match target {
            Target::At(p) => Ok(*p),
            Target::Label(label, n) => self
                .labels
                .get(&window.id())
                .and_then(|all| all.iter().filter(|(l, _)| l == label).nth(n - 1))
                .map(|(_, r)| r.center())
                .ok_or_else(|| format!("no widget labelled `{label}` (#{n}) in {window:?}")),
        }
    }

    /// Start the next step. Called from the main window's first pass of a
    /// frame, so a step starts at most once a frame.
    fn start(&mut self, now: f64) {
        let Some((line, step)) = self.steps.pop_front() else {
            if self.active {
                eprintln!("qa: script finished");
                self.active = false;
                self.link().finished = true;
            }
            return;
        };
        eprintln!("qa: line {line}: {step:?}");
        let run = match step {
            Step::Wait(s) => Some(Running::Until(now + s)),
            Step::Time(n) => Some(Running::Time {
                left: n,
                took: Vec::with_capacity(n as usize),
            }),
            Step::Resize(size, window) => {
                let size = egui::ViewportCommand::InnerSize(size);
                self.commands.push((window.id(), size));
                Some(Running::Frames(SETTLE + 1))
            }
            Step::Frames(n) => Some(Running::Frames(n)),
            Step::Act(id) => {
                self.link().acts.push(id);
                None
            }
            Step::Fake(line) => {
                self.link().fakes.push(line);
                None
            }
            Step::Dump(path) => {
                self.link().dumps.push(path);
                None
            }
            Step::Quit => {
                self.link().quit = true;
                self.steps.clear();
                None
            }
            Step::Expect(e) => {
                self.check(line, &e);
                None
            }
            Step::Shot(path, window) => Some(Running::Shot {
                window,
                path,
                waited: 0,
            }),
            Step::Key(chord, window) => match keys::egui_chord(&chord) {
                Some((key, modifiers)) => {
                    let key_event = |pressed| Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    };
                    inject(
                        window,
                        [
                            Frame {
                                events: vec![key_event(true)],
                                modifiers,
                            },
                            Frame {
                                events: vec![key_event(false)],
                                modifiers: Modifiers::NONE,
                            },
                        ],
                    )
                }
                None => {
                    self.fail(line, &format!("egui has no key for `{chord}`"));
                    None
                }
            },
            Step::Type(text, window) => inject(
                window,
                [Frame {
                    events: vec![Event::Text(text)],
                    modifiers: Modifiers::NONE,
                }],
            ),
            Step::Click {
                at,
                button,
                double,
                window,
            } => match self.locate(&at, window) {
                Ok(p) => {
                    let press = |pressed| Event::PointerButton {
                        pos: p,
                        button,
                        pressed,
                        modifiers: Modifiers::NONE,
                    };
                    // Press and release in one frame: a click is quick, and
                    // egui stops calling it one when the two are far apart
                    // in time — which they are, between frames, on a display
                    // that has gone to sleep and draws a frame a second.
                    let mut clicks = vec![press(true), press(false)];
                    if double {
                        clicks.extend([press(true), press(false)]);
                    }
                    inject(window, [moved(p), events(clicks)])
                }
                Err(why) => {
                    self.fail(line, &why);
                    None
                }
            },
            Step::Hover(at, mods, window) => match self.locate(&at, window) {
                // Twice, a frame apart: a tooltip waits for the pointer to
                // have stayed put.
                Ok(p) => inject(window, [moved(p).with(mods), moved(p).with(mods)]),
                Err(why) => {
                    self.fail(line, &why);
                    None
                }
            },
            Step::Press {
                at,
                down,
                mods,
                window,
            } => match self.locate(&at, window) {
                Ok(p) => {
                    let press = Event::PointerButton {
                        pos: p,
                        button: PointerButton::Primary,
                        pressed: down,
                        modifiers: mods,
                    };
                    inject(
                        window,
                        [moved(p).with(mods), events(vec![press]).with(mods)],
                    )
                }
                Err(why) => {
                    self.fail(line, &why);
                    None
                }
            },
            Step::Drag {
                from,
                to,
                mods,
                window,
            } => {
                match (self.locate(&from, window), self.locate(&to, window)) {
                    (Ok(a), Ok(b)) => {
                        let press = |p, pressed| Event::PointerButton {
                            pos: p,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: mods,
                        };
                        // In steps, so a drag threshold is crossed before
                        // the end and a widget sees the pointer travel.
                        let mut frames = vec![moved(a), events(vec![press(a, true)])];
                        for i in 1..=8 {
                            frames.push(moved(a + (b - a) * (i as f32 / 8.0)));
                        }
                        frames.push(events(vec![press(b, false)]));
                        let frames = frames.into_iter().map(|f| f.with(mods));
                        inject(window, frames)
                    }
                    (Err(why), _) | (_, Err(why)) => {
                        self.fail(line, &why);
                        None
                    }
                }
            }
        };
        self.running = run.map(|r| (line, r));
    }

    fn check(&self, line: usize, e: &Expect) {
        let has = |label: &str, w: Window| {
            self.labels
                .get(&w.id())
                .is_some_and(|all| all.iter().any(|(l, _)| l == label))
        };
        match e {
            Expect::Label(label, w) if !has(label, *w) => {
                self.fail(line, &format!("no `{label}` in {w:?}"));
            }
            Expect::NoLabel(label, w) if has(label, *w) => {
                self.fail(line, &format!("`{label}` is in {w:?}"));
            }
            Expect::Status(want) => {
                let status = self.link().status.clone();
                if &status != want {
                    self.fail(line, &format!("status is `{status}`, not `{want}`"));
                }
            }
            _ => {}
        }
    }

    /// A frame of the main window: tick whatever is waiting, and start the
    /// next step if nothing is.
    fn tick(&mut self, now: f64) {
        let done = match &mut self.running {
            None => true,
            Some((_, Running::Until(t))) => now >= *t,
            Some((_, Running::Frames(n))) => {
                *n = n.saturating_sub(1);
                *n == 0
            }
            Some((_, Running::Time { left, .. })) => *left == 0,
            Some((line, Running::Inject { window, waited, .. }))
            | Some((line, Running::Shot { window, waited, .. })) => {
                *waited += 1;
                if *waited > PATIENCE {
                    let (line, window) = (*line, *window);
                    self.running = None;
                    self.fail(line, &format!("the {window:?} window never drew"));
                }
                false
            }
        };
        if done {
            self.running = None;
            self.start(now);
        }
    }

    /// Render `output` — one window's pass — offscreen and save it.
    fn shoot(
        &self,
        ctx: &Context,
        id: ViewportId,
        output: &FullOutput,
        path: &Path,
    ) -> Result<(), String> {
        let render = self
            .render
            .as_ref()
            .ok_or("no renderer to take a screenshot with")?;
        let ppp = output.pixels_per_point;
        let rect = self.sizes.get(&id).ok_or("the window has no size yet")?;
        let size = rect.size() * ppp;
        let (w, h) = (size.x.round() as u32, size.y.round() as u32);
        if w == 0 || h == 0 {
            return Err("the window has no size".into());
        }
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [w, h],
            pixels_per_point: ppp,
        };
        let tessellated = ctx.tessellate(output.shapes.clone(), ppp);
        let (device, queue) = (&render.device, &render.queue);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("qa shot"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: render.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut renderer = render.renderer.write();
            // This pass's new textures (the font atlas, say) reach the window
            // only after this hook, so a capture uploads them itself.
            for (id, delta) in &output.textures_delta.set {
                renderer.update_texture(device, queue, *id, delta);
            }
            let extra = renderer.update_buffers(device, queue, &mut encoder, &tessellated, &screen);
            {
                let back = crate::theme::void();
                let mut pass = encoder
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("qa shot"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color {
                                    r: srgb_to_linear(back.r()),
                                    g: srgb_to_linear(back.g()),
                                    b: srgb_to_linear(back.b()),
                                    a: 1.0,
                                }),
                                store: wgpu::StoreOp::Store,
                            },
                            depth_slice: None,
                        })],
                        ..Default::default()
                    })
                    .forget_lifetime();
                renderer.render(&mut pass, &tessellated, &screen);
            }
            queue.submit(extra.into_iter().chain(std::iter::once(encoder.finish())));
        }

        // Read it back, a row at a time to undo wgpu's row padding.
        let row = w as usize * 4;
        let padded = row.div_ceil(256) * 256;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("qa shot readback"),
            size: (padded * h as usize) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded as u32),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        let index = queue.submit(std::iter::once(encoder.finish()));
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| drop(tx.send(r)));
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: Some(std::time::Duration::from_secs(5)),
            })
            .map_err(|e| format!("the GPU did not finish: {e}"))?;
        rx.recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let data = slice.get_mapped_range();
        let bgra = matches!(
            render.target_format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let mut rgba = Vec::with_capacity(row * h as usize);
        for line in data.chunks_exact(padded) {
            for &[a, b, c, _] in line[..row].as_chunks::<4>().0 {
                match bgra {
                    true => rgba.extend_from_slice(&[c, b, a, 255]),
                    false => rgba.extend_from_slice(&[a, b, c, 255]),
                }
            }
        }
        drop(data);
        buffer.unmap();
        save_png(path, w, h, &rgba)
    }
}

/// What `time` logs: the middle frame, the slow ones and the slowest.
fn timing(took: &mut [f32], shapes: usize) -> String {
    took.sort_by(f32::total_cmp);
    let at = |q: f32| took[((took.len() - 1) as f32 * q).round() as usize];
    format!(
        "{} frames: median {:.2} ms, 95% under {:.2} ms, worst {:.2} ms, {shapes} shapes",
        took.len(),
        at(0.5),
        at(0.95),
        at(1.0),
    )
}

fn srgb_to_linear(c: u8) -> f64 {
    let c = c as f64 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn save_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    // Looked at once and thrown away; the default spends seconds of a debug
    // build on making each one smaller.
    encoder.set_compression(png::Compression::Fastest);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())
}

fn inject(window: Window, frames: impl IntoIterator<Item = Frame>) -> Option<Running> {
    Some(Running::Inject {
        window,
        frames: frames.into_iter().collect(),
        waited: 0,
    })
}

fn moved(p: Pos2) -> Frame {
    events(vec![Event::PointerMoved(p)])
}

fn events(events: Vec<Event>) -> Frame {
    Frame {
        events,
        modifiers: Modifiers::NONE,
    }
}

impl Frame {
    /// The same frame with these modifiers held.
    fn with(self, modifiers: Modifiers) -> Self {
        Self { modifiers, ..self }
    }
}

impl egui::Plugin for Runner {
    fn debug_name(&self) -> &'static str {
        "applause-qa"
    }

    fn setup(&mut self, ctx: &Context) {
        // The labels a script clicks by come from the accessibility tree,
        // which egui builds only when asked to.
        ctx.enable_accesskit();
    }

    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        // A script is a sequence of frames; an idle app draws none.
        if self.active {
            ui.ctx().request_repaint();
        }
        for (id, cmd) in self.commands.drain(..) {
            ui.ctx().send_viewport_cmd_to(id, cmd);
        }
    }

    fn input_hook(&mut self, _ctx: &Context, input: &mut RawInput) {
        let id = input.viewport_id;
        self.passes.push(id);
        if let Some(rect) = input.screen_rect {
            self.sizes.insert(id, rect);
        }
        if self.active {
            // The desktop's own input stays out of a run, so a hand on the
            // mouse cannot change what the script does.
            input.events.clear();
            input.hovered_files.clear();
            input.dropped_files.clear();
            input.modifiers = Modifiers::NONE;
            input.focused = true;
        }
        if self.discarded.remove(&id) {
            return;
        }
        if id == ViewportId::ROOT {
            self.frames += 1;
            let now = input.time.unwrap_or(self.frames as f64 / 60.0);
            self.tick(now);
            self.began = Some(std::time::Instant::now());
        }
        if let Some((_, Running::Inject { window, frames, .. })) = &mut self.running {
            if window.id() == id {
                if let Some(frame) = frames.pop_front() {
                    input.events.extend(frame.events);
                    input.modifiers = frame.modifiers;
                }
                if frames.is_empty() {
                    // Done once delivered; the next step starts next frame.
                    self.running = Some((0, Running::Frames(SETTLE)));
                }
            }
        }
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        let Some(id) = self.passes.pop() else { return };
        if output.platform_output.requested_discard() {
            self.discarded.insert(id);
            return;
        }
        if id == ViewportId::ROOT {
            if let (Some((line, Running::Time { left, took })), Some(began)) =
                (&mut self.running, self.began.take())
            {
                took.push(began.elapsed().as_secs_f32() * 1000.0);
                *left = left.saturating_sub(1);
                if *left == 0 {
                    eprintln!("qa: line {line}: {}", timing(took, output.shapes.len()));
                }
            }
        }
        if let Some(update) = &output.platform_output.accesskit_update {
            let labels = update
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    let label = node.label()?.to_string();
                    let b = node.bounds()?;
                    let rect = egui::Rect::from_min_max(
                        pos2(b.x0 as f32, b.y0 as f32),
                        pos2(b.x1 as f32, b.y1 as f32),
                    );
                    Some((label, rect))
                })
                .collect();
            self.labels.insert(id, labels);
        }
        if let Some((line, Running::Shot { window, path, .. })) = &self.running {
            if window.id() == id {
                let line = *line;
                match self.shoot(ctx, id, output, path) {
                    Ok(()) => eprintln!("qa: line {line}: saved {}", path.display()),
                    Err(why) => self.fail(line, &why),
                }
                self.running = Some((0, Running::Frames(SETTLE)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_reads_like_the_steps_it_takes() {
        let s = Script::parse(
            r#"
            # pop the mixer out and mute the first strip from its keyboard
            act view.detach-mixer
            wait 0.5
            click "Remove" #2 in mixer
            key ctrl+z in mixer
            type "two words"
            drag 10 20 30.5 40
            expect status "All notes off"
            shot shots/mixer.png in mixer
            resize 1000 700
            time 120
            quit
            "#,
        )
        .unwrap();
        let steps: Vec<Step> = s.steps.into_iter().map(|(_, s)| s).collect();
        assert_eq!(steps[0], Step::Act("view.detach-mixer".into()));
        assert_eq!(steps[1], Step::Wait(0.5));
        assert_eq!(
            steps[2],
            Step::Click {
                at: Target::Label("Remove".into(), 2),
                button: PointerButton::Primary,
                double: false,
                window: Window::Mixer,
            }
        );
        assert!(matches!(&steps[3], Step::Key(c, Window::Mixer) if c.to_string() == "ctrl+z"));
        assert_eq!(steps[4], Step::Type("two words".into(), Window::Main));
        assert_eq!(
            steps[5],
            Step::Drag {
                from: Target::At(pos2(10.0, 20.0)),
                to: Target::At(pos2(30.5, 40.0)),
                mods: Modifiers::NONE,
                window: Window::Main,
            }
        );
        assert_eq!(
            steps[6],
            Step::Expect(Expect::Status("All notes off".into()))
        );
        assert_eq!(
            steps[7],
            Step::Shot("shots/mixer.png".into(), Window::Mixer)
        );
        assert_eq!(
            steps[8],
            Step::Resize(egui::vec2(1000.0, 700.0), Window::Main)
        );
        assert_eq!(steps[9], Step::Time(120));
        assert_eq!(steps[10], Step::Quit);
    }

    #[test]
    fn a_relative_picture_goes_beside_the_script() {
        let dir = std::env::temp_dir().join(format!("applause-qa-beside-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s.txt");
        std::fs::write(&file, "shot a.png\ndump /tmp/b.json\ndump c.json\n").unwrap();
        let s = Script::read(&file).unwrap();
        assert_eq!(s.steps[0].1, Step::Shot(dir.join("a.png"), Window::Main));
        assert_eq!(s.steps[1].1, Step::Dump("/tmp/b.json".into()));
        assert_eq!(s.steps[2].1, Step::Dump(dir.join("c.json")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_line_says_which_line_and_why() {
        let err = Script::parse("wait 1\nfly 3\n").unwrap_err();
        assert_eq!(err, "line 2: no step `fly`");
        let err = Script::parse("click 1 2 in attic").unwrap_err();
        assert!(err.contains("no window `attic`"), "{err}");
        let err = Script::parse("type \"unclosed").unwrap_err();
        assert!(err.contains("not closed"), "{err}");
    }
}
