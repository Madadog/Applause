//! `applause render` — open a project and bounce it to a WAV.
//!
//! The whole verb is [`Session::open`] and [`Session::bounce`]; what is worth
//! writing down is the two things it does *around* them.
//!
//! **It says what it could not load.** A missing plugin renders as a passthrough
//! and a missing audio file renders as silence, because the alternative —
//! refusing to render at all — loses a bounce that is 95% right. But silence is
//! also what a deliberately quiet mix sounds like, so an unattended render that
//! didn't mention it would be a trap. Both are reported, and both set the exit
//! status: a script gets to decide whether it cares.
//!
//! **It renders through the session, not around it.** Loading, warp rendering,
//! settling and the offline pull loop all belong to `applause-session`; if this
//! file grew its own version of any of them, the gate in `tests/corpus.rs`
//! would be testing the CLI's copy rather than the DAW.

use std::path::{Path, PathBuf};

use applause_session::{Config, Session};
use applause_time::MusicalTime;

use crate::{because, Args, Fail, Run, Scratch};

const KNOWN: &[&str] = &["output", "o", "from", "to", "rate", "block", "float"];
const VALUED: &[&str] = &["output", "o", "from", "to", "rate", "block"];

pub fn run(argv: &[&str]) -> Run {
    let args = Args::parse(argv, VALUED)?;
    args.deny_unknown(KNOWN)?;
    let project = args.one_path("project")?;

    let rate: u32 = args.number("rate", "rate")?.unwrap_or(48_000);
    if !(8_000..=768_000).contains(&rate) {
        return Err(Fail(format!("--rate {rate}: outside 8000..=768000")));
    }
    let block: usize = args.number("block", "block")?.unwrap_or(512);
    if block == 0 || block > applause_session::MAX_BLOCK {
        return Err(Fail(format!(
            "--block {block}: outside 1..={}",
            applause_session::MAX_BLOCK
        )));
    }

    let output = match args.value("output", "o") {
        Some(given) => PathBuf::from(given),
        None => {
            // Nobody said to write over what is there: it may be the last mix,
            // or a recording with the name of the song.
            let beside = default_output(&project);
            if beside.exists() {
                let at = beside.display();
                return Err(Fail(format!(
                    "{at} is there already: -o {at} writes over it"
                )));
            }
            beside
        }
    };

    let cfg = Config {
        sample_rate: rate as f32,
        max_block: block,
        ..Config::default()
    };
    let mut session = Session::new(cfg);
    // The one thing of this machine's that a render goes by: a plugin that the
    // user runs in a process of its own may be one that would end this one.
    session.adopt_apart();
    session.use_cores(None);
    let scratch = Scratch::new()?;
    because(
        format!("open {}", project.display()),
        session.open(&project, scratch.path()),
    )?;

    let from = beats(&args, "from", MusicalTime::ZERO)?;
    let until = match args.value("to", "to") {
        Some(_) => beats(&args, "to", MusicalTime::ZERO)?,
        None => session.end(),
    };
    if until <= from {
        return Err(Fail(format!(
            "nothing to render: --to {} is not after --from {}",
            until.beats(),
            from.beats()
        )));
    }

    // Before the render, not after: a report that arrives with the file is a
    // warning, and one that arrives after it is an epitaph.
    let mut incomplete = false;
    for (id, name) in session.missing_plugins() {
        eprintln!(
            "applause: plugin {name} (processor {}) did not load — passing through",
            id.0
        );
        incomplete = true;
    }
    for (path, why) in session.missing_audio() {
        eprintln!("applause: {}: {why} — that clip is silent", path.display());
        incomplete = true;
    }
    if let Some(why) = session.last_error() {
        return Err(Fail(format!("this project does not compile: {why:?}")));
    }

    session.get_ready().map_err(Fail)?;

    let (l, r) = session.bounce(from, until);
    for t in session.troubles().iter().filter(|t| t.ended) {
        eprintln!(
            "applause: the process of the plugin at processor {} ended: {} — silent or passing \
             through from there on",
            t.processor.0, t.why
        );
        incomplete = true;
    }
    let peak = l.iter().chain(r.iter()).fold(0.0f32, |a, s| a.max(s.abs()));
    let write = match args.switch("float") {
        true => applause_audio_file::write_stereo_f32(&output, &l, &r, rate),
        false => applause_audio_file::write_stereo(&output, &l, &r, rate),
    };
    because(format!("write {}", output.display()), write)?;

    println!(
        "{}: {} frames, {:.2}s, peak {:.1} dBFS",
        output.display(),
        l.len(),
        l.len() as f64 / rate as f64,
        20.0 * peak.max(1e-9).log10()
    );
    match incomplete {
        true => Err(Fail(
            "rendered, but the project did not load completely".into(),
        )),
        false => Ok(()),
    }
}

/// A musical position from a flag, in beats.
fn beats(args: &Args, flag: &str, fallback: MusicalTime) -> Result<MusicalTime, Fail> {
    match args.number::<f64>(flag, flag)? {
        None => Ok(fallback),
        Some(b) if b >= 0.0 && b.is_finite() => Ok(MusicalTime::from_beats(b)),
        Some(b) => Err(Fail(format!("--{flag} {b}: not a position"))),
    }
}

/// `song.applause` → `song.wav`, beside it. Chosen rather than `out.wav`
/// because a bounce belongs with the thing it is a bounce of.
fn default_output(project: &Path) -> PathBuf {
    let stem = project
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned());
    let name = format!("{}.wav", stem.as_deref().unwrap_or("bounce"));
    project
        .parent()
        .map_or_else(|| PathBuf::from(&name), |dir| dir.join(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bounce_is_named_after_the_project_and_sits_beside_it() {
        assert_eq!(
            default_output(Path::new("/music/Song.applause")),
            PathBuf::from("/music/Song.wav")
        );
        assert_eq!(
            default_output(Path::new("Song.applause")),
            PathBuf::from("Song.wav")
        );
    }
}
