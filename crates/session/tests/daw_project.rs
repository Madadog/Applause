//! **Whole songs to and from other programs**: a song that goes out as a `.dawproject` and
//! comes back sounds as it did, and one as another program writes it is read.

use applause_session_shared as _;

use std::io::Write;
use std::path::{Path, PathBuf};

use applause_engine::Config;
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioClip, AudioSource, ClipCommand, StretchAlgo};
use applause_model::curve::Interp;
use applause_model::ids::{ClipId, LaneId, MarkerId, NoteId, ProcessorId, TrackId};
use applause_model::levels::{Level, Levels};
use applause_model::marker::MarkerCommand;
use applause_model::note::{Expr, ExprPoint, NoteCommand};
use applause_model::plugin::{PluginCommand, PluginSlot};
use applause_model::routing::{Route, RoutingCommand};
use applause_model::tempo::TempoCommand;
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_model::Command;
use applause_plugin::{BuiltinId, PluginRef};
use applause_session::Session;
use applause_time::MusicalTime;

const RATE: usize = 48_000;
const BEAT: MusicalTime = MusicalTime::BEAT;
const KEYS: TrackId = TrackId(1);
const VOX: TrackId = TrackId(2);
const BUS: TrackId = TrackId(3);
const ECHO: TrackId = TrackId(4);

fn session() -> Session {
    Session::new(Config { sample_rate: RATE as f32, max_block: 256, ..Config::default() })
}

fn tone(seconds: f64, hz: f64) -> Vec<f32> {
    let at = |i: usize| i as f64 / RATE as f64;
    (0..(seconds * RATE as f64) as usize)
        .map(|i| (0.3 * (at(i) * hz * std::f64::consts::TAU).sin()) as f32)
        .collect()
}

fn track(id: TrackId, kind: TrackKind, name: &str) -> Command {
    TrackCommand::Add { id, kind, name: name.into() }.into()
}

fn lane(track: TrackId, lane: u64, target: AutomationTarget, points: &[(i64, f64, Interp)]) -> Vec<Command> {
    let lane = LaneId(lane);
    let add = AutomationCommand::AddLane { track, lane, target, default: 0.0, scale: None };
    let point = |&(beat, value, interp): &(i64, f64, Interp)| {
        let at = BEAT * beat;
        AutomationCommand::SetPoint { track, lane, at, value, interp, tension: 0.0 }.into()
    };
    [add.into()].into_iter().chain(points.iter().map(point)).collect()
}

fn clip(id: u64, start: i64, len: i64, offset_samples: i64) -> Command {
    let (clip, source) = (ClipId(id), AudioSource::Take(1));
    let (start, len) = (BEAT * start, BEAT * len);
    ClipCommand::AddAudio { track: VOX, clip, source, start, len, offset_samples }.into()
}

/// Keys that only this program has, a voice in plain pieces and worked on, both on a bus,
/// one sent to another bus, a change of tempo and of meter, and lines drawn.
fn a_song() -> Session {
    let mut s = session();
    s.adopt_take(1, vec![tone(4.0, 330.0), tone(4.0, 440.0)]);
    let (slot, id) = (PluginSlot::Instrument, ProcessorId(1));
    let plugin = PluginRef::Builtin(BuiltinId::PolySynth);
    let mut cmds: Vec<Command> = vec![
        track(KEYS, TrackKind::Midi, "Keys & \"Pad\""),
        track(VOX, TrackKind::Audio, "Vox"),
        track(BUS, TrackKind::Bus, "All"),
        track(ECHO, TrackKind::Bus, "Room"),
        PluginCommand::Insert { track: KEYS, slot, id, plugin }.into(),
        ClipCommand::AddMidi { track: KEYS, clip: ClipId(10), start: BEAT, len: BEAT * 4 }.into(),
        clip(20, 0, 2, 4_800),
        clip(21, 4, 2, 0),
        clip(22, 7, 2, 24_000),
        TempoCommand::SetSegment { at: BEAT * 4, bpm: 90.0 }.into(),
        TempoCommand::SetTimeSignature { at: BEAT * 4, numer: 3, denom: 4 }.into(),
        MarkerCommand::Add { id: MarkerId(1), at: BEAT * 4, name: "Verse <1>".into() }.into(),
        RoutingCommand::SetRoute { id: KEYS, route: Route::Track(BUS) }.into(),
        RoutingCommand::SetRoute { id: VOX, route: Route::Track(BUS) }.into(),
        RoutingCommand::AddSend { id: VOX, dest: ECHO, level_db: -12.0, pre: false }.into(),
        TrackCommand::SetGain { id: KEYS, db: -4.0 }.into(),
        TrackCommand::SetPan { id: VOX, pan: -0.5 }.into(),
        TrackCommand::SetGain { id: TrackId::MASTER, db: -2.0 }.into(),
    ];
    for (i, pitch) in [60u8, 64, 67].into_iter().enumerate() {
        let (note, start) = (NoteId(i as u64 + 1), BEAT * i as i64);
        let (clip, len) = (ClipId(10), BEAT);
        cmds.push(NoteCommand::Add { track: KEYS, clip, note, pitch, start, len, velocity: 0.75 }.into());
    }
    let (note, points) = (NoteId(2), vec![
        ExprPoint::new(MusicalTime::ZERO, 0.0),
        ExprPoint::new(BEAT / 2, 2.0),
    ]);
    let (track, clip, which) = (KEYS, ClipId(10), Expr::Pitch);
    cmds.push(NoteCommand::SetExpression { track, clip, note, which, points }.into());
    let (track, clip) = (VOX, ClipId(20));
    let fades = (BEAT / 4, BEAT / 2);
    cmds.push(ClipCommand::SetAudioMix { track, clip, gain_db: 0.0, fade_in: fades.0, fade_out: fades.1 }.into());
    cmds.push(ClipCommand::SetAudioReverse { track, clip: ClipId(21), reversed: true }.into());
    let level = |at, db| Level { at, db };
    let levels = Levels::of(vec![level(0.6, 0.0), level(1.0, -12.0)]);
    cmds.push(ClipCommand::SetAudioLevels { track, clip: ClipId(22), levels }.into());
    cmds.extend(lane(VOX, 1, AutomationTarget::TrackGain, &[(0, 0.0, Interp::Linear), (4, -20.0, Interp::Hold), (5, -3.0, Interp::Hold)]));
    cmds.extend(lane(KEYS, 2, AutomationTarget::TrackPan, &[(1, -1.0, Interp::Linear), (5, 1.0, Interp::Linear)]));
    cmds.extend(lane(BUS, 3, AutomationTarget::TrackMute, &[(0, 0.0, Interp::Hold), (8, 1.0, Interp::Hold)]));
    s.edit_all(cmds);
    s
}

fn sent(s: &mut Session, dir: &Path) -> (PathBuf, Vec<String>) {
    let path = dir.join("song.dawproject");
    let said = s.export_daw_project(&path).expect("it is written");
    // Nothing is left beside it.
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
    (path, said)
}

fn named<'a>(s: &'a Session, name: &str) -> &'a Track {
    let all = || s.document().tracks.iter();
    let names = || all().map(|t| t.name.as_str()).collect::<Vec<_>>();
    all().find(|t| t.name == name).unwrap_or_else(|| panic!("no {name}: {:?}", names()))
}

#[test]
fn a_song_that_went_out_and_came_back_sounds_as_it_did() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = a_song();
    let (path, said) = sent(&mut s, dir.path());
    assert!(said.is_empty(), "{said:?}");
    let mut back = session();
    let (_, brought) = back.import_daw_project(&path).expect("it is read");
    assert_eq!((brought.tracks, brought.missing), (5, Vec::new()));
    // One step, and then the song.
    assert_eq!(back.history().depth().0, 1);

    let (until, doc) = (BEAT * 10, s.document().clone());
    assert_eq!(back.document().tempo, doc.tempo);
    let marker = &back.document().markers[0];
    assert_eq!((marker.at, marker.name.as_str()), (BEAT * 4, "Verse <1>"));
    let (a, b) = (s.bounce(MusicalTime::ZERO, until), back.bounce(MusicalTime::ZERO, until));
    for (a, b) in [(&a.0, &b.0), (&a.1, &b.1)] {
        let peak = a.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.05, "{peak}");
        let (far, at) = a.iter().zip(b).enumerate().fold((0.0f32, 0), |m, (i, (a, b))| {
            if (a - b).abs() > m.0 { ((a - b).abs(), i) } else { m }
        });
        assert!(far < 0.01, "{far} at {} s", at as f64 / RATE as f64);
    }

    // What it is played from is there as well, muted.
    let notes = named(&back, "Keys & \"Pad\" (notes)");
    assert!(notes.mute && notes.kind == TrackKind::Midi);
    let clip = notes.clips.iter().next().unwrap();
    assert_eq!((clip.start, clip.len, clip.notes.len()), (BEAT, BEAT * 4, 3));
    let bent = clip.notes.iter().find(|n| n.pitch == 64).unwrap();
    assert_eq!((bent.start, bent.len, bent.velocity), (BEAT, BEAT, 0.75));
    assert_eq!(bent.expression.pitch.len(), 2);
    assert_eq!(bent.expression.pitch[1].value, 2.0);
    // And the mixer as it was.
    let (vox, all) = (named(&back, "Vox"), named(&back, "All"));
    assert_eq!((vox.route, vox.pan, all.kind), (Route::Track(all.id), -0.5, TrackKind::Bus));
    let send = vox.sends[0];
    assert_eq!((send.dest, send.pre), (named(&back, "Room").id, false));
    assert!((send.level_db + 12.0).abs() < 0.02);
    assert_eq!(named(&back, "Keys & \"Pad\"").gain_db, -4.0);
    assert_eq!(back.document().master.strip.gain_db, -2.0);
    // A plain piece is still one of its recording, and can be drawn out.
    let plain = vox.audio_clips.iter().next().unwrap();
    assert_eq!((plain.offset_samples, plain.stretch), (4_800, 1.0));
    assert_eq!((plain.fade_in, plain.fade_out), (BEAT / 4, BEAT / 2));
}

#[test]
fn it_says_what_stays_behind_and_a_song_that_is_there_keeps_its_tempo() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = a_song();
    let (slot, plugin) = (PluginSlot::Fx(0), PluginRef::Builtin(BuiltinId::Reverb));
    s.edit(PluginCommand::Insert { track: ECHO, slot, id: ProcessorId(9), plugin });
    let (path, said) = sent(&mut s, dir.path());
    assert_eq!(said, ["the effects on Room"]);
    let mut back = session();
    back.edit_all([track(TrackId(1), TrackKind::Midi, "Mine")]);
    back.import_daw_project(&path).unwrap();
    assert_eq!(back.document().tempo.segments().len(), 1);
    assert!(back.document().markers.is_empty());
    assert_eq!(back.document().master.strip.gain_db, 0.0);
    assert_eq!(back.document().tracks.len(), 6);
    let clip = named(&back, "Keys & \"Pad\" (notes)").clips.iter().next().unwrap().start;
    assert_eq!(clip, BEAT);
    assert!(back.import_daw_project(&dir.path().join("none.dawproject")).is_err());
}

/// An archive with this on its timeline, for a track of notes and one of sound.
fn theirs(dir: &Path, timeline: &str) -> PathBuf {
    let sound = dir.join("sound.wav");
    applause_audio_file::write(&sound, &tone(2.0, 440.0), RATE as u32).unwrap();
    let path = dir.join("theirs.dawproject");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let with = zip::write::SimpleFileOptions::default();
    zip.start_file("audio/a b.wav", with).unwrap();
    zip.write_all(&std::fs::read(&sound).unwrap()).unwrap();
    zip.start_file("project.xml", with).unwrap();
    let text = format!(
        r##"<?xml version="1.0" encoding="UTF-8"?>
<Project version="1.0">
  <Application name="Another" version="1"/>
  <Transport>
    <Tempo max="666" min="20" unit="bpm" value="60.0" id="id0" name="Tempo"/>
    <TimeSignature denominator="8" numerator="6" id="id1"/>
  </Transport>
  <Structure>
    <Track contentType="tracks" loaded="true" id="g" name="Group">
      <Channel audioChannels="2" destination="m" role="master" solo="false" id="gc">
        <Volume max="2.0" min="0" unit="linear" value="0.5" id="gv"/>
      </Channel>
      <Track contentType="notes" id="n" name="Synth" color="#9549cbff">
        <Channel destination="gc" role="regular" id="nc">
          <Devices>
            <ClapPlugin deviceID="org.nobody.has" deviceName="Nobody Has" deviceRole="instrument" id="d">
              <Enabled value="true" id="e"/>
            </ClapPlugin>
          </Devices>
          <Mute value="true" id="nm"/>
          <Pan max="1" min="0" unit="normalized" value="0.75" id="np"/>
        </Channel>
      </Track>
    </Track>
    <Track contentType="audio" id="a" name="Loop">
      <Channel destination="m" role="regular" id="ac">
        <Sends><Send destination="gc" type="post"><Volume max="1" min="0" unit="linear" value="0" id="s"/></Send></Sends>
        <Volume max="2.0" min="0" unit="linear" value="1" id="av"/>
      </Channel>
    </Track>
    <Track contentType="audio notes" id="mt" name="Master">
      <Channel role="master" id="m"><Volume max="2" min="0" unit="linear" value="0.25" id="mv"/></Channel>
    </Track>
  </Structure>
  <Arrangement id="x">
    <Lanes timeUnit="beats" id="l">{timeline}</Lanes>
  </Arrangement>
</Project>"##
    );
    zip.write_all(text.as_bytes()).unwrap();
    zip.finish().unwrap();
    path
}

fn read(timeline: &str) -> (Session, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session();
    let (_, brought) = s.import_daw_project(&theirs(dir.path(), timeline)).unwrap();
    (s, brought.missing)
}

fn pieces(s: &Session) -> Vec<&AudioClip> {
    named(s, "Loop").audio_clips.iter().collect()
}

#[test]
fn a_mixer_as_another_program_writes_it_is_read() {
    let (s, missing) = read(
        r#"<Lanes track="n"><Clips/></Lanes>
           <Lanes track="a"><Points><Target parameter="av"/>
             <RealPoint time="0" value="1.0" interpolation="linear"/>
             <RealPoint time="4" value="0.0" interpolation="linear"/></Points></Lanes>"#,
    );
    assert_eq!(missing, ["Nobody Has on Synth"]);
    let doc = s.document();
    assert_eq!((doc.tempo.bpm_at(0.0), doc.tempo.time_sig_at(0.0)), (60.0, (6, 8)));
    let (group, synth) = (named(&s, "Group"), named(&s, "Synth"));
    assert_eq!((group.kind, group.gain_db), (TrackKind::Bus, -6.02));
    assert_eq!((synth.kind, synth.route), (TrackKind::Midi, Route::Track(group.id)));
    assert_eq!((synth.mute, synth.pan), (true, 0.5));
    assert_eq!(synth.colour.unwrap().hex(), "#9549cb");
    assert_eq!(doc.master.strip.gain_db, -12.04);
    // A send that is shut is none.
    let looped = named(&s, "Loop");
    assert!(looped.sends.is_empty());
    // Half way down a fade that is straight there, it is half as loud.
    let fade = looped.lanes.iter().next().unwrap();
    assert!((fade.value_at(BEAT * 2).unwrap() + 6.02).abs() < 0.1);
    assert!(fade.value_at(BEAT * 4).unwrap() <= -100.0);
}

#[test]
fn notes_that_go_round_and_begin_in_the_middle_are_laid_out() {
    let (s, _) = read(
        r#"<Lanes track="n"><Clips><Clip time="4" duration="5" playStart="1" loopStart="0" loopEnd="2" name="Riff">
             <Notes>
               <Note time="0" duration="0.5" channel="0" key="60" vel="0.5" rel="0"/>
               <Note time="1.5" duration="2" channel="1" key="62" vel="1" rel="0"/>
               <Note time="3" duration="1" channel="0" key="99" vel="1" rel="0"/>
             </Notes></Clip></Clips>
             <Points unit="normalized"><Target expression="channelController" channel="0" controller="64"/>
               <RealPoint time="4" value="1" interpolation="hold"/></Points></Lanes>"#,
    );
    let synth = named(&s, "Synth");
    let clip = synth.clips.iter().next().unwrap();
    assert_eq!((clip.start, clip.len, clip.name.as_deref()), (BEAT * 4, BEAT * 5, Some("Riff")));
    let mut notes: Vec<_> =
        clip.notes.iter().map(|n| (n.start.beats(), n.pitch, n.len.beats(), n.expression.channel)).collect();
    notes.sort_by(|a, b| a.0.total_cmp(&b.0));
    // From 1 to 2, and then 0 to 2 twice: the long note is cut where it goes round.
    assert_eq!(notes, [
        (0.5, 62, 0.5, 1), (1.0, 60, 0.5, 0), (2.5, 62, 0.5, 1), (3.0, 60, 0.5, 0), (4.5, 62, 0.5, 1),
    ]);
    let pedal = synth.lanes.iter().next().unwrap();
    assert_eq!(pedal.target, AutomationTarget::MidiCc { controller: 64 });
    assert_eq!(pedal.value_at(BEAT * 4), Some(127.0));
}

const SOUND: &str =
    r#"<Audio channels="1" sampleRate="48000" duration="2.0"><File path="audio/a b.wav"/></Audio>"#;

#[test]
fn a_loop_that_is_stretched_to_the_beat_is_stretched_here() {
    // Two seconds over four beats at 60: half as fast, in a clip in a clip that goes round.
    let (mut s, missing) = read(&format!(
        r#"<Lanes track="a"><Clips><Clip time="2" duration="6" playStart="0" loopStart="0" loopEnd="4"
             fadeTimeUnit="beats" fadeInTime="1" fadeOutTime="0.5"><Clips>
             <Clip time="0" duration="4" contentTimeUnit="beats" playStart="0">
               <Warps contentTimeUnit="seconds" timeUnit="beats">{SOUND}
                 <Warp time="0" contentTime="0"/><Warp time="4" contentTime="2"/></Warps>
             </Clip></Clips></Clip></Clips></Lanes>"#
    ));
    assert_eq!(missing, ["Nobody Has on Synth"]);
    let all = pieces(&s);
    let places: Vec<_> = all.iter().map(|c| (c.start, c.len, c.offset_samples)).collect();
    assert_eq!(places, [(BEAT * 2, BEAT * 4, 0), (BEAT * 6, BEAT * 2, 0)]);
    assert!(all.iter().all(|c| (c.stretch - 2.0).abs() < 1e-9 && c.timing.is_empty()));
    assert!(all.iter().all(|c| c.algo == StretchAlgo::Spectral && c.source == all[0].source));
    assert_eq!((all[0].fade_in, all[0].fade_out), (BEAT, MusicalTime::ZERO));
    assert_eq!((all[1].fade_in, all[1].fade_out), (MusicalTime::ZERO, BEAT / 2));
    let out = s.bounce(MusicalTime::ZERO, BEAT * 8).0;
    let peak = |from: usize| out[from * RATE..][..RATE].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak(4) > 0.02 && peak(6) > 0.02 && peak(0) == 0.0);
}

#[test]
fn what_is_pulled_about_inside_a_recording_is_held_where_it_was_put() {
    let (s, _) = read(&format!(
        r#"<Lanes track="a"><Clips><Clip time="0" duration="2" contentTimeUnit="beats" playStart="0">
             <Lanes><Warps contentTimeUnit="seconds" timeUnit="beats">{SOUND}
               <Warp time="0" contentTime="0"/><Warp time="1" contentTime="1.2"/><Warp time="2" contentTime="2"/></Warps>
             <Points unit="linear"><Target expression="gain"/><RealPoint time="0" value="0.5"/></Points>
             <Points unit="semitones"><Target expression="transpose"/><RealPoint time="0" value="3"/></Points>
             </Lanes></Clip></Clips></Lanes>"#
    ));
    let clip = pieces(&s)[0];
    assert!((clip.stretch - 1.0).abs() < 1e-9);
    assert!((clip.timing.heard(1.2) - 1.0).abs() < 1e-9 && (clip.timing.heard(2.0) - 2.0).abs() < 1e-9);
    assert_eq!((clip.gain_db, clip.pitch_semitones), (-6.02, 3.0));
}

#[test]
fn a_piece_in_seconds_plays_at_its_own_speed() {
    let (s, _) = read(&format!(
        r#"<Lanes track="a"><Clips><Clip time="1" duration="1" contentTimeUnit="seconds" playStart="0.5">{SOUND}</Clip>
           <Clip time="3" contentTimeUnit="seconds" enable="false">{SOUND}</Clip></Clips></Lanes>"#
    ));
    let all = pieces(&s);
    assert_eq!((all[0].start, all[0].len, all[0].offset_samples), (BEAT, BEAT, 24_000));
    assert_eq!(all[0].stretch, 1.0);
    // One that does not say how long it is, is as long as its recording.
    assert_eq!((all[1].start, all[1].len, all[1].muted), (BEAT * 3, BEAT * 2, true));
}

/// To look at, or to hold against the format's own rules: `DAW_OUT` is where a song of this
/// program goes, and `DAW_IN` is one from elsewhere to read.
#[test]
#[ignore = "writes and reads the files it is told of"]
fn by_hand() {
    if let Some(out) = std::env::var_os("DAW_OUT") {
        println!("{:?}", a_song().export_daw_project(Path::new(&out)));
    }
    if let Some(from) = std::env::var_os("DAW_IN") {
        let mut s = session();
        println!("{:?}", s.import_daw_project(Path::new(&from)).map(|b| b.1));
        for t in s.document().strips() {
            println!("{} {:?} {} dB, {:?}", t.name, t.kind, t.gain_db, t.route);
            t.clips.iter().for_each(|c| println!("  {:?} {:?} {} notes", c.start, c.len, c.notes.len()));
            t.audio_clips.iter().for_each(|c| println!("  {c:?}"));
        }
    }
}
