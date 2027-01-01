//! **What a plugin in a process of its own may do to us**, and what it must not
//! notice itself.
//!
//! The process is real. It is this test program, started again to run the one
//! "test" that never comes back ([`be_a_process`]), with stand-ins for plugins:
//! one of our own that plays whatever it is told in a way that shows every part
//! of it ([`Echo`]), and the CLAP one, which crashes and hangs when it is told.

use std::collections::VecDeque;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use applause_plugin::{NoteEvent, NoteExpr, ParamInfo, Plugin, PluginKind, PluginRef};
use applause_plugin::{SongLoop, SongPosition, MAX_BLOCK};

use super::block::{op, Answerer, Asker, Came, Map, Note, Patience};
use super::*;
use crate::{load_handle_state, save_handle_state, Instantiated, PluginHandle};

const AS_A_PROCESS: &str = "APPLAUSE_TEST_APART";
const AS_A_HOST: &str = "APPLAUSE_TEST_APART_HOST";

/// Not a test: what a plugin's process is here.
#[test]
fn be_a_process() {
    if std::env::var_os(AS_A_PROCESS).is_some() {
        // These crash on purpose, and nobody wants to read about it.
        // SAFETY: a switch of this process.
        unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) };
        child::run(&|plugin, _, _, _| made(plugin).map(child::Made::from));
    }
}

/// The stand-in a name stands for.
fn made(plugin: &PluginRef) -> Result<Instantiated, String> {
    let PluginRef::Clap { id, .. } = plugin else {
        return Err("nothing here goes by that name".into());
    };
    #[cfg(feature = "clap")]
    match id.as_str() {
        "effect" => return Ok(crate::clap_host::stand_in::made_as(PluginKind::Effect)),
        "instrument" => return Ok(crate::clap_host::stand_in::made_as(PluginKind::Instrument)),
        _ => {}
    }
    match id.as_str() {
        "echo" => Ok(Instantiated {
            plugin: Box::new(Echo::default()),
            handle: None,
        }),
        "panic" => panic!("as asked"),
        "crash" => std::process::abort(),
        "slow to make" => {
            std::thread::sleep(Duration::from_secs(3600));
            unreachable!()
        }
        _ => Err("it says no".into()),
    }
}

fn named(name: &str) -> PluginRef {
    PluginRef::Clap {
        bundle: "/a/stand-in.clap".into(),
        id: name.into(),
    }
}

fn keeper() -> Keeper {
    let me = "apart::tests::be_a_process";
    Keeper::default().with_program(Program {
        path: "/proc/self/exe".into(),
        args: vec![me.into(), "--exact".into(), "--nocapture".into()],
        env: vec![(AS_A_PROCESS.into(), "1".into())],
    })
}

/// Turns everything it is told into sound, so that one that is told something
/// else sounds different.
#[derive(Default)]
struct Echo {
    heard: f32,
    key: f32,
    song: f32,
    said: Vec<(u32, f32)>,
}

impl Plugin for Echo {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Echo"
    }
    fn prepare(&mut self, _: f32, _: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        let mut notes = notes.iter().peekable();
        for k in 0..l.len() {
            while let Some(n) = notes.next_if(|n| n.frame() as usize <= k) {
                self.heard = self.heard * 0.75 + sum_of(n);
            }
            (l[k], r[k]) = (
                l[k] * 0.5 + self.heard + self.key,
                r[k] - self.heard + self.song,
            );
        }
        (self.key, self.song) = (0.0, 0.0);
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![ParamInfo::stepped(3, "Q\u{fc}", -1.0, 0.1, 1.0 / 3.0).log()]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        self.heard = self.heard * 0.5 + id as f32 + value;
        self.said.push((id, value));
    }
    fn turn(&mut self, id: u32, value: f32) {
        self.heard = self.heard * 0.25 - id as f32 * value;
    }
    fn take_param_edits(&mut self, report: &mut dyn FnMut(u32, f32)) {
        self.said.drain(..).for_each(|(id, v)| report(id, v));
    }
    fn set_sidechain(&mut self, detector: &[f32]) {
        self.key = detector.iter().sum();
    }
    fn follows_song(&self) -> bool {
        true
    }
    fn set_song(&mut self, song: &[SongPosition]) {
        self.song = song.iter().map(sum_at).sum();
    }
    fn all_notes_off(&mut self) {
        self.heard = 0.125;
    }
    fn latency(&self) -> u32 {
        11 + (self.heard.abs() as u32).min(5)
    }
}

/// A number that is another if any part of the event is.
fn sum_of(n: &NoteEvent) -> f32 {
    let text = format!("{n:?}");
    text.bytes().fold(1.0, |s, b| (s * 1.01 + b as f32) % 7.0)
}

fn sum_at(at: &SongPosition) -> f32 {
    let text = format!("{at:?}");
    text.bytes().fold(1.0, |s, b| (s * 1.01 + b as f32) % 7.0)
}

/// One of every kind of note there is.
fn every_note(frame: u32) -> Vec<NoteEvent> {
    vec![
        NoteEvent::On {
            frame,
            pitch: 127,
            velocity: 0.1,
            channel: 0,
        },
        NoteEvent::Cc {
            frame,
            controller: 64,
            value: 127,
            channel: applause_plugin::EVERY_CHANNEL,
        },
        NoteEvent::Cc {
            frame,
            controller: 74,
            value: 1,
            channel: 15,
        },
        NoteEvent::Lift {
            frame,
            pitch: 60,
            velocity: 0.5,
            channel: 9,
        },
        NoteEvent::Expression {
            frame,
            pitch: 60,
            which: NoteExpr::Pressure,
            value: 0.5,
        },
        NoteEvent::PitchBend {
            frame,
            value: -8192,
            channel: 0,
        },
        NoteEvent::ProgramChange { frame, program: 99, channel: 0 },
        NoteEvent::ChannelPressure { frame, value: 3, channel: 0 },
        NoteEvent::Expression {
            frame,
            pitch: 60,
            which: NoteExpr::Tuning,
            value: -1.5,
        },
        NoteEvent::Expression {
            frame: frame + 1,
            pitch: 60,
            which: NoteExpr::Modulation,
            value: 0.3,
        },
        NoteEvent::Off {
            frame: frame + 2,
            pitch: 127,
            channel: 0,
        },
    ]
}

fn somewhere(frame: u32, looping: bool) -> SongPosition {
    SongPosition {
        frame,
        playing: !looping,
        recording: looping,
        sample: -48_000 + i64::from(frame),
        beat: -1.0 / 3.0,
        tempo: 97.3,
        meter: (7, 16),
        bar: -2,
        bar_start: -3.5,
        looping: looping.then_some(SongLoop {
            start: 1 << 40,
            end: u64::MAX,
            start_beat: 0.1,
            end_beat: 1e9,
        }),
    }
}

/// Everything there is to tell a plugin, block after block, and what it played.
fn told_everything(plugin: &mut dyn Plugin) -> (Vec<u32>, Vec<(u32, u32)>, Vec<u32>) {
    let (mut sound, mut edits, mut latency) = (Vec::new(), Vec::new(), Vec::new());
    let mut noise = 1u32;
    let mut next = || {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (noise >> 8) as f32 / (1 << 24) as f32 - 0.5
    };
    for (block, n) in [64, 1, 512, 33, 256, 480, 7].into_iter().enumerate() {
        let mut l: Vec<f32> = (0..n).map(|_| next()).collect();
        let mut r: Vec<f32> = (0..n).map(|_| next()).collect();
        for k in 0..block as u32 * 400 {
            plugin.set_param(k, next());
            plugin.turn(k, next());
        }
        if block % 3 == 1 {
            plugin.all_notes_off();
        }
        if block % 2 == 0 {
            let key: Vec<f32> = (0..n).map(|_| next()).collect();
            plugin.set_sidechain(&key);
        }
        let mut song = vec![somewhere(0, block % 2 == 0)];
        if n > 40 {
            song.push(somewhere(40, true));
        }
        plugin.set_song(&song);
        let notes = match n {
            0..8 => Vec::new(),
            _ => every_note(n as u32 - 3),
        };
        plugin.process(&mut l, &mut r, &notes);
        sound.extend(l.iter().chain(&r).map(|s| s.to_bits()));
        plugin.take_param_edits(&mut |id, v| edits.push((id, v.to_bits())));
        latency.push(plugin.latency());
    }
    (sound, edits, latency)
}

#[test]
fn a_plugin_over_there_hears_what_one_here_hears_and_plays_the_same() {
    let mut here = Echo::default();
    let mut there = keeper().make(&named("echo"), 48_000.0, 512, false).unwrap();
    assert_eq!(there.plugin.name(), "Echo");
    assert_eq!(there.plugin.kind(), PluginKind::Effect);
    assert!(there.plugin.follows_song());
    assert_eq!(there.plugin.latency(), here.latency());
    let (a, b) = (here.params(), there.plugin.params());
    assert_eq!(format!("{a:?}"), format!("{b:?}"));

    let (sound, _, latency) = told_everything(&mut here);
    let (theirs, edits, after) = told_everything(&mut *there.plugin);
    assert!(sound == theirs, "it did not play the same");
    assert_eq!(latency, after);
    assert!(edits.len() >= super::block::EDITS, "{}", edits.len());
}

// --- the memory they share, with both ends in this process -----------------------

/// Two ends, the answering one on a thread that answers with twice the input,
/// after however long it is told to take.
fn both_ends() -> (Asker, Arc<Map>, mpsc::Sender<Duration>) {
    let (map, fd) = Map::new().unwrap();
    let theirs = Arc::new(Map::open(std::os::fd::AsFd::as_fd(&fd)).unwrap());
    let (slow, told) = mpsc::channel();
    std::thread::spawn(move || {
        let mut answers = Answerer::new(theirs);
        let mut over = false;
        while !over {
            answers.answer(|to, sound, from| {
                over = to.op == op::END;
                let slow: Duration = told.try_recv().unwrap_or_default();
                let n = to.frames as usize;
                // Read before the wait and after it: what is written into it
                // meanwhile would show.
                let first = sound.l[0];
                std::thread::sleep(slow);
                for l in &mut sound.l[..n] {
                    *l += first;
                }
                from.latency = n as u32;
                from.edits_n = 0;
            });
        }
    });
    let map = Arc::new(map);
    (Asker::new(Arc::clone(&map)), map, slow)
}

fn ask(asker: &mut Asker, value: f32, n: usize) {
    let (to, sound) = asker.question().expect("nothing is owed");
    (to.op, to.frames) = (op::PLAY, n as u32);
    sound.l[..n].fill(value);
    asker.ask();
}

const LONG: Patience = Patience::Within(Duration::from_secs(20));

#[test]
fn an_answer_is_never_taken_for_the_answer_to_another_block() {
    let (mut asker, _map, slow) = both_ends();
    let (mut played, mut missed) = (0, 0);
    let mut noise = 7u32;
    for block in 1..20_000u32 {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        // Now and then about as long as it is waited for, which is when it is
        // hardest to get right.
        if noise % 100 < 5 {
            let _ = slow.send(Duration::from_micros(u64::from(noise >> 16) % 400));
        }
        if !asker.settled() && asker.wait(Patience::Within(Duration::ZERO)) != Came::Answer {
            assert!(asker.question().is_none() && asker.reply().is_none());
            missed += 1;
            std::thread::sleep(Duration::from_micros(50));
            continue;
        }
        let n = 1 + block as usize % MAX_BLOCK;
        ask(&mut asker, block as f32, n);
        match asker.wait(Patience::Within(Duration::from_micros(200))) {
            Came::Answer => {
                let (sound, from) = asker.reply().unwrap();
                assert!(sound.l[..n].iter().all(|s| *s == block as f32 * 2.0));
                assert_eq!(from.latency, n as u32);
                played += 1;
            }
            Came::Nothing => missed += 1,
            Came::Gone => panic!("nobody went"),
        }
    }
    assert!(played > 5_000 && missed > 50, "{played} and {missed}");
}

#[test]
fn whoever_waits_for_a_process_that_ends_is_let_go_at_once() {
    let (mut asker, map, slow) = both_ends();
    slow.send(Duration::from_secs(30)).unwrap();
    ask(&mut asker, 1.0, 64);
    let ends = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        map.say_signal(11);
        map
    });
    let from = Instant::now();
    assert_eq!(asker.wait(LONG), Came::Gone);
    assert!(from.elapsed() < Duration::from_secs(5));
    // And does not wait again.
    assert_eq!(asker.wait(LONG), Came::Gone);
    let map = ends.join().unwrap();
    assert!(map.gone());
    assert_eq!(map.said_signal(), Some(11));
}

#[test]
fn a_note_survives_being_written_down_and_nonsense_is_no_note() {
    let all = every_note(5);
    for n in &all {
        assert_eq!(Note::of(n).unwrap().event(64).as_ref(), Some(n));
    }
    let first = Note::of(&all[0]).unwrap();
    assert_eq!(first.now().event(64).unwrap().frame(), 0);
    assert_eq!(first.event(5), None, "past the block");
    let written = NoteEvent::Length {
        frame: 0,
        pitch: 60,
        samples: 100,
    };
    assert!(Note::of(&written).is_none(), "no hosted plugin reads those");
    // SAFETY: plain numbers, of which any will do.
    let nonsense: Note = unsafe { std::mem::transmute([u32::MAX; 4]) };
    assert_eq!(nonsense.event(u32::MAX), None);
}

#[test]
fn memory_of_another_size_is_not_taken() {
    let file = tempfile::tempfile().unwrap();
    file.set_len(64).unwrap();
    assert!(Map::open(std::os::fd::AsFd::as_fd(&file)).is_err());
}

// --- one that behaves badly ---------------------------------------------------------

/// Play 128 frames, `blocks` times, as fast as they come, and wait for each as a
/// bounce does: on a machine that has much else to do nothing is answered in time
/// for certain, and most of what is tested here is not about that.
fn play(plugin: &mut dyn Plugin, blocks: usize, notes: &[NoteEvent]) -> VecDeque<f32> {
    let mut out = VecDeque::new();
    for k in 0..blocks {
        let (mut l, mut r) = ([0.5; 128], [0.5; 128]);
        plugin.process(&mut l, &mut r, if k == 0 { notes } else { &[] });
        assert!(
            l.iter().all(|s| *s == l[0]) && l == r,
            "one block, one answer"
        );
        out.push_back(l[0]);
    }
    out
}

/// The same for a sound card, which does not wait.
fn play_live(plugin: &mut dyn Plugin, notes: &[NoteEvent]) -> f32 {
    let _live = live(128, 48_000.0);
    play(plugin, 1, notes)[0]
}

/// And at the speed of one, until `when` or it is too long.
fn play_until(plugin: &mut dyn Plugin, mut when: impl FnMut(f32) -> bool) -> f32 {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let out = play_live(plugin, &[]);
        if when(out) {
            return out;
        }
        assert!(Instant::now() < until, "it never came to that: {out}");
        std::thread::sleep(Duration::from_micros(2_667));
    }
}

fn apart(handle: &mut Option<PluginHandle>) -> &mut ApartHandle {
    match handle {
        Some(PluginHandle::Apart(h)) => h,
        _ => panic!("it is not in a process of its own"),
    }
}

fn ended(handle: &mut Option<PluginHandle>) -> String {
    let mut said = String::new();
    wait_for("it never ended", || match apart(handle).trouble() {
        Some(Trouble::Ended(how)) => {
            said = how;
            true
        }
        _ => false,
    });
    said
}

#[test]
fn one_that_says_no_or_fails_while_it_is_made_is_an_error_and_no_more() {
    let keeper = keeper();
    for (name, why) in [
        ("nothing", "it says no"),
        ("panic", "could not be made"),
        ("crash", "it crashed"),
    ] {
        let Err(said) = keeper.make(&named(name), 48_000.0, 512, false) else {
            panic!("{name} was made");
        };
        assert!(said.contains(why), "{name}: {said}");
    }
    // The last copy of none of them is left, and so nor is any process.
    assert!(keeper.running().is_empty(), "{:?}", keeper.running());
}

#[test]
fn a_program_that_is_not_one_of_these_is_not_waited_for_forever() {
    let keeper = Keeper::default().with_program(Program {
        path: "/bin/true".into(),
        args: Vec::new(),
        env: Vec::new(),
    });
    let said = keeper.make(&named("echo"), 48_000.0, 512, false).err().unwrap();
    assert!(said.contains("ended"), "{said}");
    let keeper = Keeper::default().with_program(Program {
        path: "/nowhere/at/all".into(),
        args: Vec::new(),
        env: Vec::new(),
    });
    let said = keeper.make(&named("echo"), 48_000.0, 512, false).err().unwrap();
    assert!(said.contains("no process"), "{said}");
}

fn alive(pid: u32) -> bool {
    // One that has ended and that nobody has asked about yet is still listed.
    let said = std::fs::read_to_string(format!("/proc/{pid}/stat"));
    said.is_ok_and(|s| !s.contains(") Z ") && !s.contains(") X "))
}

fn wait_for(what: &str, mut until: impl FnMut() -> bool) {
    let given_up = Instant::now() + Duration::from_secs(20);
    while !until() {
        assert!(Instant::now() < given_up, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(feature = "clap")]
mod told {
    use super::*;
    use crate::clap_host::stand_in::{order, GAIN, ORDER, SLOW};

    /// Not a test: a host that is killed with everything going on. One plugin
    /// plays, the thread of one hangs, and so does the main thread of another.
    #[test]
    fn be_a_host() {
        if std::env::var_os(AS_A_HOST).is_none() {
            return;
        }
        let keeper = keeper();
        let mut it = keeper.make(&named("effect"), 48_000.0, 512, false).unwrap();
        it.plugin.set_param(ORDER, order::HANG);
        play_live(&mut *it.plugin, &[]);
        let mut it = keeper.make(&named("instrument"), 48_000.0, 512, false).unwrap();
        it.plugin.set_param(ORDER, order::HANG_OPENING);
        play_live(&mut *it.plugin, &[]);
        let _echo = keeper.make(&named("echo"), 48_000.0, 512, false).unwrap();
        for (_, pid) in keeper.running() {
            println!("\npid {pid}");
        }
        println!("\nthat is all");
        let window = Some(crate::HostWindow {
            x11: 1,
            scale: None,
        });
        // Hangs in there, and then so does this, for longer than it is let.
        let _ = it.handle.as_mut().unwrap().open_gui(window, "", &[]);
        std::thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn no_process_outlives_the_one_it_is_for_however_that_ends() {
        use std::io::{BufRead as _, BufReader};
        let me = "apart::tests::told::be_a_host";
        let mut host = std::process::Command::new("/proc/self/exe")
            .args([me, "--exact", "--nocapture"])
            .env(AS_A_HOST, "1")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let said = BufReader::new(host.stdout.take().unwrap());
        let said = said.lines().map_while(Result::ok);
        let said = said.take_while(|line| line != "that is all");
        let pids: Vec<u32> = said
            .filter_map(|line| line.strip_prefix("pid ")?.parse().ok())
            .collect();
        assert_eq!(pids.len(), 3);
        assert!(pids.iter().all(|pid| alive(*pid)));
        std::thread::sleep(Duration::from_millis(50));
        host.kill().unwrap(); // which it hears nothing of
        host.wait().unwrap();
        wait_for("they were left behind", || !pids.iter().any(|p| alive(*p)));
    }

    #[test]
    fn copies_of_one_plugin_share_a_process_and_another_has_its_own() {
        let keeper = keeper();
        let one = keeper.make(&named("effect"), 48_000.0, 512, false).unwrap();
        let two = keeper.make(&named("effect"), 48_000.0, 512, false).unwrap();
        let other = keeper.make(&named("instrument"), 48_000.0, 512, false).unwrap();
        let running = keeper.running();
        assert_eq!(running.len(), 2, "{running:?}");
        assert!(running.iter().all(|(_, pid)| alive(*pid)));

        // Until the last half of the last copy has gone, and no longer.
        drop(one);
        drop(two.handle);
        assert_eq!(keeper.running().len(), 2);
        drop((two.plugin, other));
        assert!(keeper.running().is_empty());
        wait_for("they were left behind", || {
            !running.iter().any(|(_, pid)| alive(*pid))
        });
    }

    #[test]
    fn one_that_crashes_lets_its_input_by_and_says_how_it_ended() {
        for (what, how) in [(order::CRASH, "memory"), (order::ABORT, "gave up")] {
            let mut it = keeper().make(&named("effect"), 48_000.0, 512, false).unwrap();
            it.plugin.set_param(GAIN, 2.0);
            let out = play(&mut *it.plugin, 3, &[]);
            assert_eq!(out, [1.0; 3]);
            it.plugin.set_param(ORDER, what);
            let out = play(&mut *it.plugin, 100, &[]);
            assert_eq!(out, [0.5; 100], "what went in");
            let said = ended(&mut it.handle);
            assert!(said.contains("crashed") && said.contains(how), "{said}");
        }
    }

    #[test]
    fn an_instrument_that_crashes_is_silent_and_takes_only_its_own_copies_along() {
        let keeper = keeper();
        let mut one = keeper.make(&named("instrument"), 48_000.0, 512, false).unwrap();
        let mut two = keeper.make(&named("instrument"), 48_000.0, 512, false).unwrap();
        let mut other = keeper.make(&named("effect"), 48_000.0, 512, false).unwrap();
        let on = [NoteEvent::On {
            frame: 0,
            pitch: 60,
            velocity: 1.0,
            channel: 0,
        }];
        assert_eq!(play(&mut *one.plugin, 2, &on), [0.1; 2]);
        assert_eq!(play(&mut *two.plugin, 2, &on), [0.1; 2]);
        two.plugin.set_param(ORDER, order::CRASH);
        assert_eq!(play(&mut *two.plugin, 5, &[]), [0.0; 5]);
        ended(&mut one.handle);
        assert_eq!(play(&mut *one.plugin, 5, &[]), [0.0; 5]);
        assert_eq!(play(&mut *other.plugin, 5, &[]), [0.5; 5]);
        assert_eq!(apart(&mut other.handle).trouble(), None);

        // And the next copy starts over.
        let mut again = keeper.make(&named("instrument"), 48_000.0, 512, false).unwrap();
        assert_eq!(play(&mut *again.plugin, 2, &on), [0.1; 2]);
    }

    #[test]
    fn one_that_hangs_costs_one_wait_and_is_stopped_after_a_second() {
        let mut it = keeper().make(&named("effect"), 48_000.0, 512, false).unwrap();
        play(&mut *it.plugin, 10, &[]);
        it.plugin.set_param(ORDER, order::HANG);
        let from = Instant::now();
        assert_eq!(play_live(&mut *it.plugin, &[]), 0.5);
        let first = from.elapsed();
        let block = Duration::from_secs_f64(128.0 / 48_000.0);
        assert!(first >= block.mul_f32(0.8), "it was waited for: {first:?}");
        for _ in 0..200 {
            assert_eq!(play_live(&mut *it.plugin, &[]), 0.5);
        }
        let rest = from.elapsed() - first;
        assert!(rest < block * 50, "and then not again: {rest:?}");

        assert_eq!(apart(&mut it.handle).trouble(), None, "a second is not up");
        play_until(&mut *it.plugin, |_| {
            apart(&mut it.handle).trouble().is_some()
        });
        let said = ended(&mut it.handle);
        assert!(said.contains("stopped answering"), "{said}");
        let took = from.elapsed();
        assert!(took >= Duration::from_secs(1), "{took:?}");
        assert!(apart(&mut it.handle).lates() > 100);
    }

    #[test]
    fn one_that_is_late_comes_back_and_has_missed_no_note() {
        let mut it = keeper().make(&named("instrument"), 48_000.0, 512, false).unwrap();
        let note = |on, pitch| match on {
            true => NoteEvent::On {
                frame: 3,
                pitch,
                velocity: 1.0,
                channel: 0,
            },
            false => NoteEvent::Off { frame: 3, pitch, channel: 0 },
        };
        play(&mut *it.plugin, 5, &[]);
        it.plugin.set_param(SLOW, 200.0);
        // The first of these goes over and is answered late; the others find the
        // answer owed.
        assert_eq!(play_live(&mut *it.plugin, &[note(true, 60)]), 0.0);
        assert_eq!(play_live(&mut *it.plugin, &[note(true, 64)]), 0.0);
        assert_eq!(play_live(&mut *it.plugin, &[note(true, 67)]), 0.0);
        assert_eq!(play_live(&mut *it.plugin, &[note(false, 60)]), 0.0);
        it.plugin.set_param(SLOW, 0.0);
        let heard = play_until(&mut *it.plugin, |s| s != 0.0);
        assert_eq!(heard, 2.0 * 0.1, "two of the three are down");
        assert_eq!(apart(&mut it.handle).trouble(), None);
        assert!(apart(&mut it.handle).lates() >= 4);
    }

    /// What is kept while it is late, and the block that finds the answer,
    /// may be more than go over at once: none of what was kept goes, and the
    /// ends of the newest notes are not left off.
    #[test]
    fn a_flood_while_it_is_late_leaves_no_note_on() {
        let mut it = keeper().make(&named("instrument"), 48_000.0, 512, false).unwrap();
        let on = |pitch| NoteEvent::On {
            frame: 3,
            pitch,
            velocity: 1.0,
            channel: 0,
        };
        let off = |pitch| NoteEvent::Off { frame: 3, pitch, channel: 0 };
        play(&mut *it.plugin, 5, &[]);
        it.plugin.set_param(SLOW, 200.0);
        assert_eq!(play_live(&mut *it.plugin, &[]), 0.0);
        // Kept, while the answer is owed: a thousand events, all ended.
        let taps: Vec<NoteEvent> = (0..125).flat_map(|p| [on(p), off(p)]).collect();
        for _ in 0..4 {
            assert_eq!(play_live(&mut *it.plugin, &taps), 0.0);
        }
        std::thread::sleep(Duration::from_millis(500));
        it.plugin.set_param(SLOW, 0.0);
        // One key held, and fifteen struck and let go.
        let mut last = vec![on(100)];
        last.extend((70..85).map(on));
        last.extend((70..85).map(off));
        play_live(&mut *it.plugin, &last);
        let heard = play_until(&mut *it.plugin, |s| s != 0.0);
        assert_eq!(heard, 0.1, "only the key held is heard");
        assert_eq!(apart(&mut it.handle).trouble(), None);
    }

    #[test]
    fn a_bounce_waits_for_one_that_is_slow_and_not_for_one_that_is_dead() {
        let mut it = keeper().make(&named("effect"), 48_000.0, 512, false).unwrap();
        it.plugin.set_param(GAIN, 3.0);
        it.plugin.set_param(SLOW, 30.0);
        let bounce = |plugin: &mut dyn Plugin| {
            let (mut l, mut r) = ([0.5; 256], [0.5; 256]);
            plugin.process(&mut l, &mut r, &[]);
            l[255]
        };
        for _ in 0..5 {
            assert_eq!(bounce(&mut *it.plugin), 1.5);
        }
        assert_eq!(apart(&mut it.handle).lates(), 0);
        it.plugin.set_param(ORDER, order::CRASH);
        let from = Instant::now();
        assert_eq!(bounce(&mut *it.plugin), 0.5);
        assert_eq!(bounce(&mut *it.plugin), 0.5);
        assert!(from.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn one_that_lies_about_how_much_it_moved_is_not_believed() {
        let mut it = keeper().make(&named("effect"), 48_000.0, 512, false).unwrap();
        it.plugin.set_param(ORDER, order::LIE);
        // It takes it a while.
        let mut n = 0;
        while n == 0 {
            play_until(&mut *it.plugin, |_| true);
            it.plugin.take_param_edits(&mut |_, _| n += 1);
        }
        assert!((1..=super::super::block::EDITS).contains(&n), "{n}");
        assert_eq!(play(&mut *it.plugin, 2, &[]), [0.5; 2]);
    }

    /// The whole of what a project keeps of a plugin, there and back.
    #[test]
    fn its_parameters_and_its_state_come_over() {
        let keeper = keeper();
        let mut it = keeper.make(&named("effect"), 48_000.0, 512, false).unwrap();
        let handle = it.handle.as_mut().unwrap();
        let mut list = handle.param_list().unwrap();
        let names: Vec<&str> = list.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["A", "B", "C"]);
        assert_eq!((list[0].id, list[0].max, list[0].default), (1, 1000.0, 1.0));
        assert_eq!(it.plugin.latency(), 7);

        it.plugin.set_param(GAIN, 0.3);
        it.plugin.set_param(ORDER, order::PATCH);
        play(&mut *it.plugin, 1, &[]);
        let mut moved = Vec::new();
        it.plugin.take_param_edits(&mut |id, v| moved.push((id, v)));
        assert_eq!(moved, [(GAIN, 0.5)]);

        let far = Instant::now() + Duration::from_secs(5);
        let handle = it.handle.as_mut().unwrap();
        assert_eq!(handle.read_params(&mut list, &|id| id == 2, far), 3);
        let values: Vec<f32> = list.iter().map(|p| p.value).collect();
        assert_eq!(values, [0.3, 1.0, 0.0], "the second was not asked about");
        let state = save_handle_state(handle).unwrap();

        let mut two = keeper.make(&named("effect"), 48_000.0, 512, false).unwrap();
        assert!(load_handle_state(two.handle.as_mut().unwrap(), &state));
        assert!(!load_handle_state(two.handle.as_mut().unwrap(), b"no"));
        assert_eq!(play(&mut *two.plugin, 1, &[]), [0.5 * 0.3 + 0.25]);
    }

    #[test]
    fn what_it_had_in_it_is_known_after_it_has_gone() {
        let mut it = keeper().make(&named("effect"), 48_000.0, 512, false).unwrap();
        it.plugin.set_param(ORDER, order::PATCH);
        play(&mut *it.plugin, 1, &[]);
        wait_for("it was never sent", || {
            it.handle.as_mut().unwrap().pump_gui();
            apart(&mut it.handle).kept().is_some()
        });
        it.plugin.set_param(ORDER, order::CRASH);
        play(&mut *it.plugin, 1, &[]);
        ended(&mut it.handle);
        let state = save_handle_state(it.handle.as_mut().unwrap()).unwrap();
        assert_eq!(state[4..], 0.25f32.to_le_bytes());
    }

    #[test]
    fn its_other_outputs_come_over_too() {
        let mut it = keeper().make(&named("instrument"), 48_000.0, 512, false).unwrap();
        // The first block there may have to be waited for longer than one is when it is heard.
        crate::clap_host::stand_in::has_its_kit_apart(&mut *it.plugin);
    }

    #[test]
    fn an_editor_that_crashes_as_it_opens_is_an_error_and_the_editor_is_shut() {
        let mut it = keeper().make(&named("effect"), 48_000.0, 512, false).unwrap();
        it.plugin.set_param(ORDER, order::CRASH_OPENING);
        play(&mut *it.plugin, 1, &[]);
        let window = Some(crate::HostWindow {
            x11: 1,
            scale: None,
        });
        let handle = it.handle.as_mut().unwrap();
        assert_eq!(handle.gui_home(), Ok(crate::GuiHome::Embedded));
        let said = handle.open_gui(window, "", &[]).unwrap_err();
        assert!(said.contains("crashed"), "{said}");
        assert!(!handle.gui_visible());
        assert!(handle.gui_home().is_err());
        assert!(!handle.hide_gui());
        handle.close_gui();
    }

    #[test]
    fn an_editor_that_is_open_when_it_crashes_is_reported_shut_once() {
        let mut it = keeper().make(&named("effect"), 48_000.0, 512, false).unwrap();
        let window = Some(crate::HostWindow {
            x11: 1,
            scale: None,
        });
        let handle = it.handle.as_mut().unwrap();
        handle.open_gui(window, "", &[]).unwrap();
        assert!(handle.gui_visible());
        assert!(handle.hide_gui() && !handle.gui_visible());
        handle.open_gui(window, "", &[]).unwrap();
        it.plugin.set_param(ORDER, order::CRASH);
        play(&mut *it.plugin, 1, &[]);
        ended(&mut it.handle);
        let handle = it.handle.as_mut().unwrap();
        assert!(handle.pump_gui().closed);
        assert!(!handle.gui_visible() && !handle.pump_gui().closed);
    }

    /// It is found out about while nothing at all is going on here.
    #[test]
    fn whoever_wants_to_know_of_a_crash_is_told() {
        let (tell, told) = mpsc::channel();
        let keeper = keeper().with_wake(move || tell.send(()).unwrap());
        let mut it = keeper.make(&named("effect"), 48_000.0, 512, false).unwrap();
        let quiet = keeper.make(&named("echo"), 48_000.0, 512, false).unwrap();
        drop(quiet);
        assert!(told.recv_timeout(Duration::from_millis(300)).is_err());
        it.plugin.set_param(ORDER, order::CRASH);
        play(&mut *it.plugin, 1, &[]);
        assert!(told.recv_timeout(Duration::from_secs(20)).is_ok());
    }

    #[test]
    fn playing_it_costs_the_audio_thread_no_allocation() {
        let mut it = keeper().make(&named("effect"), 48_000.0, 512, false).unwrap();
        play(&mut *it.plugin, 20, &[]);
        let notes = every_note(5);
        let (_, report) = applause_rt::alloc::count_allocs(|| {
            for k in 0..200 {
                let _live = live(128, 48_000.0);
                let (mut l, mut r) = ([0.5; 128], [0.5; 128]);
                for id in 100..1200 {
                    it.plugin.set_param(id, 0.5);
                }
                it.plugin.set_sidechain(&l);
                it.plugin.set_song(&[somewhere(0, true)]);
                if k == 100 {
                    it.plugin.set_param(ORDER, order::CRASH);
                }
                it.plugin.process(&mut l, &mut r, &notes);
                it.plugin.take_param_edits(&mut |_, _| {});
            }
        });
        assert_eq!(report.count, 0, "{report}");
    }
}
