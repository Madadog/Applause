//! **A file of one's own in the convolution reverb**: loaded, undone, saved
//! with the project, and missed when it is not there.

use applause_edit_shared as _;

use std::path::Path;

use applause_edit::action::{Outcome, Request};
use applause_edit::Driver;
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::effects::convolution::param as p;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const T: TrackId = TrackId(1);
const REVERB: ProcessorId = ProcessorId(5);

/// A file of 32-bit numbers.
fn write(path: &Path, channels: &[Vec<f32>]) {
    let (n, frames) = (channels.len() as u16, channels[0].len());
    let size = 4 * u32::from(n) * frames as u32;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([3u16, n].iter().flat_map(|x| x.to_le_bytes()));
    out.extend(48_000u32.to_le_bytes());
    out.extend((48_000 * 4 * u32::from(n)).to_le_bytes());
    out.extend([4 * n, 32].iter().flat_map(|x| x.to_le_bytes()));
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    for k in 0..frames {
        out.extend(channels.iter().flat_map(|c| c[k].to_le_bytes()));
    }
    std::fs::write(path, out).unwrap();
}

/// A track with a click on it a tenth of a second in, and on `strip` a
/// convolution reverb that lets nothing else by.
fn rig(folder: &Path, strip: TrackId) -> (Driver, Session) {
    let mut click = vec![0.0; 24_000];
    click[4_800] = 0.5;
    write(&folder.join("click.wav"), &[click]);
    let mut s = Session::new(Config::default());
    s.edit(TrackCommand::Add {
        id: T,
        kind: TrackKind::Audio,
        name: "click".into(),
    });
    s.edit(ClipCommand::AddAudio {
        track: T,
        clip: ClipId(2),
        source: AudioSource::File(folder.join("click.wav")),
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT,
        offset_samples: 0,
    });
    s.edit(PluginCommand::Insert {
        track: strip,
        slot: PluginSlot::Fx(0),
        id: REVERB,
        plugin: PluginRef::Builtin(BuiltinId::Convolution),
    });
    s.edit(PluginCommand::SetParam {
        track: strip,
        slot: PluginSlot::Fx(0),
        param: p::MIX,
        value: 1.0,
    });
    (Driver::new(), s)
}

fn load(d: &mut Driver, s: &mut Session, path: &Path) -> applause_edit::Done {
    let load = Request::LoadSound {
        processor: REVERB,
        path: path.into(),
    };
    d.apply(s, Outcome::request(load))
}

/// Where the first beat of the song has anything in it, on the left.
fn heard(s: &mut Session) -> Vec<usize> {
    let (l, _) = s.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
    let most = l.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let loud = |k: &usize| l[*k].abs() > most * 0.05;
    let on: Vec<usize> = (0..l.len()).filter(loud).collect();
    let fresh = |(i, k): (usize, &usize)| (i == 0 || on[i - 1] + 100 < *k).then_some(*k);
    on.iter().enumerate().filter_map(fresh).collect()
}

#[test]
fn a_file_is_loaded_undone_kept_with_the_project_and_missed() {
    loaded_and_kept(T);
}

#[test]
fn the_same_goes_for_one_on_the_master() {
    loaded_and_kept(TrackId::MASTER);
}

fn loaded_and_kept(strip: TrackId) {
    let folder = tempfile::tempdir().unwrap();
    let (mut d, mut s) = rig(folder.path(), strip);
    // Left to left at once and once more; left to right and right to left
    // later, so that both are heard on the left.
    let mut file = vec![vec![0.0f32; 12_000]; 4];
    (file[0][0], file[0][3_000]) = (0.5, 0.3);
    (file[2][6_000], file[3][0]) = (0.3, 0.5);
    let own = folder.path().join("own.wav");
    write(&own, &file);

    let done = load(&mut d, &mut s, &own);
    assert_eq!(done.status.as_deref(), Some("Loaded own.wav"));
    let echoes = [0, 3_000, 6_000];
    let at = heard(&mut s);
    let first = at[0];
    let since: Vec<usize> = at.iter().map(|k| k - first).collect();
    assert_eq!(since, echoes);

    // Saved, with a copy of its own; and opened where the first is gone.
    let project = folder.path().join("song.applause");
    s.save(&project).unwrap();
    std::fs::remove_file(&own).unwrap();
    let mut opened = Session::new(Config::default());
    opened.open(&project, &folder.path().join("out")).unwrap();
    assert!(opened.missing_audio().is_empty());
    assert_eq!(heard(&mut opened), at);

    // One thing to undo, and the hall is back.
    s.undo();
    let doc = s.document();
    assert!(doc.processor(REVERB).unwrap().sounds.is_empty());
    assert_ne!(heard(&mut s), at);

    // What is not there is not loaded, and says so.
    let done = load(&mut d, &mut s, &folder.path().join("nowhere.wav"));
    let said = format!("{done:?}");
    assert!(said.contains("could not read"), "{said}");
    assert!(s.document().processor(REVERB).unwrap().sounds.is_empty());
    s.redo();
    assert_eq!(s.document().processor(REVERB).unwrap().sounds.len(), 1);
}

#[test]
fn what_plays_no_files_is_not_given_one() {
    let folder = tempfile::tempdir().unwrap();
    let (mut d, mut s) = rig(folder.path(), T);
    s.edit(PluginCommand::Insert {
        track: T,
        slot: PluginSlot::Fx(1),
        id: ProcessorId(6),
        plugin: PluginRef::Builtin(BuiltinId::Delay),
    });
    let load = Request::LoadSound {
        processor: ProcessorId(6),
        path: folder.path().join("click.wav"),
    };
    let before = s.document().clone();
    let said = format!("{:?}", d.apply(&mut s, Outcome::request(load)));
    assert!(said.contains("does not play files"), "{said}");
    assert!(*s.document() == before);
}
