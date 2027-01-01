//! `applause inspect` and `applause diff` — reading a project without opening
//! a DAW.
//!
//! Both work on the [`Document`] alone: no engine, no plugin hosting, no audio
//! device. That is deliberate and it is what makes them fast enough to put in a
//! loop over a directory, but it also draws a line — `inspect` can say a
//! project *names* a plugin, and cannot say it would load. What it can do
//! honestly is name every file the project needs and report which ones are not
//! there, which is the question actually being asked when someone inspects a
//! project they were sent.
//!
//! `diff` reports the model's own [`Event`](applause_model::Event)s rather than
//! a text diff of two JSON files. The difference matters: reordering a track's
//! fx moves several lines of JSON around and produces exactly one event.

use std::path::{Path, PathBuf};

use applause_model::clip::AudioSource;
use applause_model::package::{self, Opened};
use applause_model::routing::Route;
use applause_model::{Document, Origin};

use crate::{because, Args, Fail, Run, Scratch};

pub fn inspect(argv: &[&str]) -> Run {
    let args = Args::parse(argv, &[])?;
    args.deny_unknown(&[])?;
    let path = args.one_path("project")?;
    // Held to the end: `missing_audio` below asks whether files are there.
    let (document, origin, folder, _unpacked) = open(&path)?;

    println!("{}", path.display());
    println!("  format    {}", format_of(origin));

    let tempo = &document.tempo;
    let (numer, denom) = tempo.time_sig_at_tick(applause_time::MusicalTime::ZERO);
    let changes = match tempo.segments().len() {
        1 => String::new(),
        n => format!(", {} tempo/meter change(s)", n - 1),
    };
    println!(
        "  tempo     {} bpm {numer}/{denom}{changes}",
        tidy(tempo.bpm_at(0.0))
    );

    let end = document_end(&document);
    println!(
        "  length    {} beats ({:.2}s at 48 kHz)",
        tidy(end.beats()),
        tempo.ticks_to_samples(end, 48_000) as f64 / 48_000.0
    );

    if let Ok(Some(preview)) = applause_model::glance::read_preview(&path) {
        if let Some(seconds) = applause_session::packed::seconds(&preview) {
            println!("  preview   {seconds:.1}s of audio");
        }
    }

    let m = &document.master;
    println!(
        "  master    {:+.1} dB, pan {:+.2}, {:?} pan law, solo {:?}{}",
        m.strip.gain_db,
        m.strip.pan,
        m.pan_law,
        m.solo_mode,
        if m.strip.mute { ", MUTED" } else { "" }
    );
    print_held(&m.strip);
    if let Some((a, b)) = document.loop_region {
        println!(
            "  loop      {} – {} beats",
            tidy(a.beats()),
            tidy(b.beats())
        );
    }
    if !document.markers.is_empty() {
        println!("  markers   {}", document.markers.len());
    }
    if !document.scenes.is_empty() {
        println!("  scenes    {}", document.scenes.len());
    }

    println!("  tracks    {}", document.tracks.len());
    for track in &document.tracks {
        print_track(track);
    }

    let missing = missing_audio(&document, &folder);
    if !missing.is_empty() {
        println!("  missing audio");
        for path in &missing {
            println!("    {}", path.display());
        }
        return Err(Fail(format!(
            "{} audio file{} this project needs {} not here",
            missing.len(),
            if missing.len() == 1 { "" } else { "s" },
            if missing.len() == 1 { "is" } else { "are" }
        )));
    }
    Ok(())
}

fn print_track(track: &applause_model::Track) {
    let mut line = format!(
        "    {:<4} {:<12} {:<6} {:+.1} dB  pan {:+.2}",
        track.id.0,
        elide(&track.name, 12),
        format!("{:?}", track.kind).to_lowercase(),
        track.gain_db,
        track.pan
    );
    if !track.shelves.is_flat() {
        let s = track.shelves;
        line.push_str(&format!(
            "  low {:+.1} dB at {:.0} Hz high {:+.1} dB at {:.0} Hz",
            s.low_db, s.low_hz, s.high_db, s.high_hz
        ));
    }
    if track.width != 1.0 {
        line.push_str(&format!("  width {:.0}%", track.width * 100.0));
    }
    if let Route::Track(dest) = track.route {
        line.push_str(&format!("  -> track {}", dest.0));
    }
    if let Some(pair) = track.outputs {
        line.push_str(&format!("  -> outputs {} and {}", 2 * pair + 1, 2 * pair + 2));
    }
    if let Some(vca) = track.vca {
        line.push_str(&format!("  vca {}", vca.0));
    }
    for (flag, on) in [
        ("mute", track.mute),
        ("solo", track.solo),
        ("iso", track.solo_isolate),
        ("reference", track.reference),
        ("arm", track.arm),
    ] {
        if on {
            line.push_str(&format!("  {flag}"));
        }
    }
    println!("{line}");
    print_held(track);
}

/// What is on a strip: its chain, what it plays, its lanes and its sends.
fn print_held(track: &applause_model::Track) {
    let mut plugins = Vec::new();
    if let Some(instrument) = &track.instrument {
        plugins.push(describe_plugin("instrument", instrument));
    }
    for fx in &track.fx {
        plugins.push(describe_plugin("fx", fx));
    }
    if !plugins.is_empty() {
        println!("         {}", plugins.join(", "));
    }

    let notes: usize = track.clips.iter().map(|c| c.notes.len()).sum();
    let mut parts = Vec::new();
    if !track.clips.is_empty() {
        parts.push(format!("{} midi clip(s), {notes} notes", track.clips.len()));
    }
    if !track.audio_clips.is_empty() {
        parts.push(format!("{} audio clip(s)", track.audio_clips.len()));
    }
    if !track.takes.is_empty() {
        parts.push(format!("{} stashed take(s)", track.takes.len()));
    }
    if !track.lanes.is_empty() {
        let points: usize = track
            .lanes
            .iter()
            .flat_map(|l| &l.clips)
            .map(|c| c.curve.points().len())
            .sum();
        parts.push(format!(
            "{} lane(s), {points} breakpoints",
            track.lanes.len()
        ));
    }
    for send in &track.sends {
        parts.push(format!(
            "send -> {} at {:+.1} dB ({})",
            send.dest.0,
            send.level_db,
            if send.pre { "pre" } else { "post" }
        ));
    }
    if !parts.is_empty() {
        println!("         {}", parts.join(", "));
    }
}

fn describe_plugin(role: &str, p: &applause_model::plugin::PluginInstance) -> String {
    let mut s = format!("{role} {:?}", p.plugin);
    if p.bypass {
        s.push_str(" (bypassed)");
    }
    if let Some(source) = p.sidechain {
        s.push_str(&format!(" (sidechain <- {})", source.0));
    }
    if p.oversampling.is_on() {
        s.push_str(&format!(" (oversampled {}x", p.oversampling.times));
        s.push_str(match p.oversampling.only_exporting {
            true => " in exports)",
            false => ")",
        });
    }
    if let Some(state) = &p.state {
        s.push_str(&format!(" [{}-byte state]", state.len()));
    }
    s
}

pub fn diff(argv: &[&str]) -> Run {
    let args = Args::parse(argv, &[])?;
    args.deny_unknown(&["json"])?;
    let (before, after) = match args.positional.as_slice() {
        [a, b] => (PathBuf::from(a), PathBuf::from(b)),
        [_] | [] => return Err(Fail("diff needs two projects".into())),
        [_, _, extra, ..] => return Err(Fail(format!("unexpected argument `{extra}`"))),
    };

    let (a, ..) = open(&before)?;
    let (b, ..) = open(&after)?;
    let events = applause_model::diff(&a, &b);

    if args.switch("json") {
        let json = serde_json::to_string_pretty(&events)
            .map_err(|e| Fail(format!("serialize the diff: {e}")))?;
        println!("{json}");
    } else {
        for event in &events {
            println!("{event:?}");
        }
    }
    // The count goes to stderr so `applause diff … | wc -l` still counts events.
    eprintln!("{} change(s)", events.len());
    Ok(())
}

// --- shared -----------------------------------------------------------------

/// Open a project the way the DAW would, and say where its audio is rooted.
///
/// An archive is unpacked into a scratch directory of its own, which lasts as
/// long as the guard returned with it: left behind, every `inspect` would put a
/// whole project's audio in the temp directory, and `diff` would unpack two
/// projects into one folder.
fn open(path: &Path) -> Result<(Document, Origin, PathBuf, Scratch), Fail> {
    let work = Scratch::new()?;
    let Opened {
        document,
        folder,
        origin,
        ..
    } = because(
        format!("open {}", path.display()),
        package::open(path, work.path()),
    )?;
    Ok((document, origin, folder, work))
}

fn format_of(origin: Origin) -> String {
    match origin {
        Origin::Native => "Applause 2.0".into(),
        Origin::Imported { version } => {
            format!("Applause 1.0 (file v{version}) — imported, save writes 2.0")
        }
    }
}

/// Where the last thing in the project ends.
///
/// The same definition [`applause_session::Session::end`] uses, restated here
/// because `inspect` deliberately does not build a session — it is a reader,
/// and a reader that instantiated plugins would be a slow one.
fn document_end(document: &Document) -> applause_time::MusicalTime {
    let mut end = applause_time::MusicalTime::ZERO;
    for track in document.strips() {
        for clip in &track.clips {
            end = end.max(clip.start + clip.len);
        }
        for clip in &track.audio_clips {
            end = end.max(clip.start + clip.len);
        }
        for lane in &track.lanes {
            for clip in &lane.clips {
                end = end.max(clip.start + clip.len);
            }
        }
    }
    end
}

/// Every file the project references that isn't there.
///
/// Takes are included: an alternate take is audio the user can still select, so
/// a project whose stashed takes are gone is only partly restorable — and that
/// is precisely the thing to find out *before* opening it somewhere.
fn missing_audio(document: &Document, folder: &Path) -> Vec<PathBuf> {
    let mut missing = Vec::new();
    for track in document.strips() {
        for source in track.audio_sources() {
            if let AudioSource::File(p) = source {
                let resolved = package::resolve_audio(folder, p);
                if !resolved.exists() && !missing.contains(&resolved) {
                    missing.push(resolved);
                }
            }
        }
    }
    missing
}

/// A number without its trailing zeros — `132` rather than `132.0`, `28.5` as
/// itself. Positions and tempi are read, not parsed, and `4.0 beats` reads like
/// a rounding.
fn tidy(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

fn elide(s: &str, width: usize) -> String {
    match s.chars().count() > width {
        true => s.chars().take(width - 1).collect::<String>() + "…",
        false => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::clip::{AudioClip, Clip};
    use applause_model::ids::{ClipId, TrackId};
    use applause_model::track::TrackKind;
    use applause_time::MusicalTime;

    fn track() -> applause_model::Track {
        applause_model::Track::new(TrackId(1), TrackKind::Audio, "t".into())
    }

    #[test]
    fn the_end_is_the_last_thing_in_the_project() {
        let mut document = Document::default();
        let mut t = track();
        t.clips.push(Clip::new(
            ClipId(1),
            MusicalTime::from_beats(4.0),
            MusicalTime::from_beats(2.0),
        ));
        t.audio_clips.push(AudioClip::new(
            ClipId(2),
            AudioSource::File("x.wav".into()),
            MusicalTime::from_beats(8.0),
            MusicalTime::from_beats(3.0),
            0,
        ));
        document.tracks.push(t);
        assert_eq!(document_end(&document), MusicalTime::from_beats(11.0));
    }

    #[test]
    fn an_empty_project_ends_at_zero() {
        assert_eq!(document_end(&Document::default()), MusicalTime::ZERO);
    }

    /// The list is what a user is told to go and find, so the same file
    /// referenced by three clips is one line, not three.
    #[test]
    fn a_file_missing_from_several_clips_is_reported_once() {
        let mut document = Document::default();
        let mut t = track();
        for id in 1..=3 {
            t.audio_clips.push(AudioClip::new(
                ClipId(id),
                AudioSource::File("/nowhere/gone.wav".into()),
                MusicalTime::ZERO,
                MusicalTime::from_beats(1.0),
                0,
            ));
        }
        document.tracks.push(t);
        assert_eq!(missing_audio(&document, Path::new("/tmp")).len(), 1);
    }

    #[test]
    fn a_stashed_take_counts_as_audio_the_project_needs() {
        let mut document = Document::default();
        let mut t = track();
        t.takes.push(AudioClip::new(
            ClipId(9),
            AudioSource::File("/nowhere/take.wav".into()),
            MusicalTime::ZERO,
            MusicalTime::from_beats(1.0),
            0,
        ));
        document.tracks.push(t);
        assert_eq!(missing_audio(&document, Path::new("/tmp")).len(), 1);
    }

    #[test]
    fn a_take_recorded_this_session_is_not_a_missing_file() {
        let mut document = Document::default();
        let mut t = track();
        t.audio_clips.push(AudioClip::new(
            ClipId(1),
            AudioSource::Take(7),
            MusicalTime::ZERO,
            MusicalTime::from_beats(1.0),
            0,
        ));
        document.tracks.push(t);
        assert!(missing_audio(&document, Path::new("/tmp")).is_empty());
    }

    #[test]
    fn a_long_track_name_is_elided_to_the_column() {
        assert_eq!(elide("drums", 12), "drums");
        assert_eq!(elide("the drum bus reduction", 12).chars().count(), 12);
    }
}
