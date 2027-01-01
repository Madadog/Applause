# Applause — Architecture

Applause is a stack of crates. At the bottom are DAW-agnostic libraries; in
the middle, a document model and a realtime engine that know nothing about
each other; above them, `applause-session`, the **headless DAW** that assembles
them; and on top, frontends that draw the session and send edits back.

The detail lives in each crate's own docs (`cargo doc --open`). This file is
the map, and the rules that keep it a map.

## The tiers

```text
 4  apps        studio (egui) · cli · tracker (TUI)
 3  client      edit         — selection, focus, clipboard, snap, actions
 2  session     session      — the headless DAW
 1  domain      model · model-derive · engine
 0  foundation  time · midi · music · speech · voices · audio-file · stretch ·
                plugin · dsp · hosts · scan · rt · io
```

| Crate | What it is |
|---|---|
| `applause-time` | the tempo and meter map; musical time as integer ticks (1920 PPQN) |
| `applause-midi` | raw MIDI messages; Standard MIDI File import/export; MIDI clip stacking (unused by the app so far) |
| `applause-music` | music as data: keys and chords and finding them in notes, writing notes out as notation, what each drum is and which note plays it on which kit, and a library of grooves, bass lines, chord parts and rhythm sections that follow them |
| `applause-speech` | words into the sounds of speech: an English dictionary and rules for what is not in it, numbers read out, syllables shared among notes, rhythm and melody; and what a voice has to be able to do to say them |
| `applause-voices` | speaking and singing voices opened from files (Piper, Kokoro, UTAU, Flite, HTS): recordings are joined on the audio thread, and everything else is worked out beforehand on a worker that stands back, a phrase at a time, and kept where the audio thread can borrow it without waiting. Networks run in `rten` |
| `applause-audio-file` | sound files: WAV, FLAC, MP3 (`mp3_write/`, all its own) and Opus written, with what a file says of itself (`about.rs`), and WAV, AIFF, FLAC, CAF, MP3, Ogg Vorbis, Opus and M4A read, whole or a stretch at a time, with the root notes, loops and slices they carry; what is in a SoundFont (`soundfont/`), without reading its audio, and any of its samples as a WAV; resampling, dither. The finding of packets, and what of them is not the sound, is its own; what unpacks them is Symphonia's (MPL-2.0), claxon's and ruopus's. The one list of file endings is here (`kind.rs`) |
| `applause-stretch` | varispeed resampling, WSOLA and spectral time-stretch |
| `applause-plugin` | the `Plugin` trait every processor implements, and `PluginRef`, the serialisable key |
| `applause-dsp` | the built-in instruments (a synth, a chip synth, a speech synth, modelled strings, modelled winds, a SoundFont player, a drum machine) and effects, pan laws, R128 loudness |
| `applause-hosts` | CLAP, VST3 and LV2 hosting, including plugin editor windows (one crate, a feature per format) |
| `applause-scan` | finding installed plugins in a child process, so a plugin that crashes on load is quarantined rather than fatal |
| `applause-rt` | off-thread workers for realtime code: the capture bus, a disk worker, a counting allocator for tests |
| `applause-io` | audio and MIDI devices: cpal/JACK quirks, `SCHED_FIFO`, midir |
| `applause-model` | **the document**: commands, events, undo history, the `.applause` package, the 1.0 importer |
| `applause-model-derive` | generates the command registry from the command enums |
| `applause-engine` | **the realtime engine**: a compiled `Program` swapped into a running graph |
| `applause-session` | **the headless DAW**: document + engine + devices + live plugins, compile, record, save, bounce |
| `applause-edit` | **the cursor**: one selection, focus, clipboard, the two grids, the action registry, keymap, palette |
| `applause-studio` | the egui GUI |
| `applause-cli` | `applause render / inspect / diff / plugins`, and the bounce-compare gate against 1.0 |
| `applause-tracker` | a terminal step sequencer — a second client, proof that the seam is real |
| `applause-boundaries` | the layering laws below, as tests |

The foundation tier is licensed MIT OR Apache-2.0 so anything can depend on
it; everything else is GPL-3.0-or-later. `crates/boundaries` checks this too.

## The laws

1. **Arrows point down only.** A crate may depend on its own tier or below,
   never above. *(Checked: `crates/boundaries/tests/layering.rs`.)*
2. **A frontend talks to the session, not around it.** Nothing at tier 3 or
   above depends on `applause-engine`, `applause-hosts`, `applause-io` or
   `applause-scan`. What a frontend needs from below is re-exported by the
   session; anything else it needs is something the session is missing.
   `applause-edit` is included because it is the crate most tempted: an action
   that wants the device's sample rate takes it as an input, and an action
   that wants a bounce returns a `Request`. *(Checked: same file.)*
3. **Selection, focus, clipboard and the grids live only in `applause-edit`.** The
   document never stores them and the session never reads them. (A project's
   preferences keep the grids for the next time it is opened; a verb that changes
   one asks for the saved one to be changed with it, and `EditState::read_grids`
   is the only way back.) A new surface consumes the one `Selection`; it does not
   grow its own, and asks `EditState::grid` for the timeline's or the notes'.
4. **Every discrete operation is an action first.** It is registered in
   `applause-edit` (id, title, category, parameter, `enabled`, resolve), so the
   menu bar, the palette and the keymap all reach it, and a test can drive it
   with no GUI. Continuous gestures — drags — are the exception: they are
   resolved by pure `ops` and issued as commands (see below).
5. **The audio thread does not allocate, lock or drop.** Everything that needs
   thinking happens elsewhere and arrives as a finished object.
   *(Checked: `crates/engine/tests/no_alloc.rs`, with an empty allowlist.)*

## One edit, end to end

```text
 studio surface ──Intent──▶ App::dispatch ──▶ edit::Driver::apply
                                                  │ resolve action → Commands
                                                  │ group undo, prune selection
                                                  ▼
                                  Session: Document::apply → Events, History
                                                  │ compile (off the audio thread)
                                                  ▼
                                  Program + Cells ──ring──▶ engine: reconcile
                                                            at the next block
 surfaces read &Document ◀── Shared atomics (playhead, meters, load) ◀──┘
 the session absorbs finished takes  ◀── capture ring ◀─────────────────┘
```

A take can be seen before it is finished. The capture worker keeps the loudest
and quietest sample of every 64 as it writes them down, and
`Session::growing` turns what has come since the last look into a clip and its
peaks, at a cost that does not grow with the take. Those clips are not in the
document: a surface draws them over it, and they are gone when the take is in.

- **Surfaces return intents; one dispatcher applies them.** An `Intent` is an
  action (by id), a gesture's commands, an *amendment* to the gesture already
  in the undo history (every frame of a drag after the first, so a drag is one
  undo entry), a transport command, or an audition (a level, not an event: a
  surface re-states the note it is holding every frame, so a note cannot hang).
  `App::dispatch` → `Driver::apply` is the only way out, so undo grouping,
  recompiling and selection pruning happen in one place.
- **Surfaces are handed `&Document`**, never `&mut Session`, and draw from it.
- **The model validates, then folds.** `Document::apply` validates a `Command`
  and reports `Event`s; `Document::fold` replays an event infallibly. `diff`
  of two documents is the event stream that turns one into the other, which
  makes undo, loading and importing one code path. `fold_all(diff(a, b))`
  applied to `a` equals `b`, property-tested across every command.
- **Compiling is a pure function** (`applause_session::compile`): document in,
  `Program` out, with musical time converted to samples exactly once. The
  engine never sees a beat or a model type.

## The document

Everything a session holds belongs to exactly one of three classes, and each
has its own type:

| Class | Undoable | Saved | Type |
|---|---|---|---|
| Document | yes | in the package | `Document` |
| Preferences | no | in the package (`prefs.json`) | `SessionPrefs` |
| Transient | no | never | `Transient` (transport, playhead) |

Machine-local settings (keymap, UI scale, default instrument) are the
frontend's, in `$XDG_CONFIG_HOME/applause/settings.json`, so opening a project
cannot change your shortcuts.

The **master channel is a strip** like a track's: `document.master.strip` is a
`Track` under a reserved id, `TrackId::MASTER`, that is not in `document.tracks`.
`Document::track(id)` finds it, so every command about a plugin, a lane or a
binding works on it and is undone, diffed and folded by the code that does it for
a track; `Document::strips()` is the tracks and then it. **Walk `strips()` for
anything that holds plugins, lanes or audio, and `tracks` for anything that is
a row in the song.** What a strip like that cannot do (an instrument, clips, a
route, being a side-chain source) is refused in one place,
`model/src/master.rs`, before a command is applied; a new command that names a
track asks nothing of whoever writes it, because `CommandSet::names` is derived.
In the file its effects are `master.fx` and `master.lanes`, left out while there
are none.

Positions and durations are integer ticks at 1920 PPQN (`MusicalTime`);
continuous values (dB, pan, tempo, parameters) are `f64`. Ids are typed
newtypes allocated centrally by the model. A project is a `<name>.applause`
package — a zip by default, or a folder — holding `project.json`, `prefs.json`
and the audio it references, with paths relativised on save. Audio the session
made (recorded takes, frozen tracks) lives in memory as a take until a save
writes it to a file the package then copies in. Once much is held, the longest
recordings are lent to the engine from a mapped file without a name instead
(`Source::lent`, `applause-session::on_disk`), and a thread touches their pages
ahead of the song. Files written by
1.0 open through `applause_model::import`, held to a frozen corpus of real 1.0
files.

A kept mix (`model::mixes`: a mixer scene, or the other of two that are compared)
holds its strips' effects whole, ids included, and is put back as the `diff` to the
document it would make, so that undo, lanes and the engine meet nothing new. What
looks for audio asks `Document::audio_sources`, which has what only a kept mix plays.

## The engine

- **A compiled `Program`, swapped while playing.** The session builds an
  immutable `Program` (render order, solo set, VCA gains, PDC delays, note and
  automation events in samples, flattened clip spans) plus the `Cells` it
  needs (buffers, voices, plugin instances), and sends both over a ring.
  At the next block the engine **reconciles**: a merge join over id-sorted
  arrays carries what both programs share, installs what is new and retires
  the rest — whole, to a disposal thread, so no destructor runs on the audio
  thread.
- **Several processor cores, and the same sound to the last bit.** The builder puts
  the nodes in *waves* (`Program::waves`): a node is in the wave after the last of those
  before it that it has anything to do with, by a route, a send, a side-chain or a sound
  put out to it. A wave is worked on in three turns. Nodes that need what there is one of
  (live input, the loops, a take, whoever listens to them) are done by the audio thread
  one after another; the others side by side (`engine/src/engine/work.rs`); and then each
  is added to where it goes, in the order of the program (`Engine::hand_on`), because a
  sum is rounded as it is made. One core does the same three turns.
  Those who help are threads (`engine/src/crew.rs`) that take the next node nobody has
  begun, the longest first. The audio thread does too, so a helper that is late is not
  waited for, only what it has begun. Nothing locks or allocates. They run at the audio
  thread's priority, and know what it knows of how long a plugin in another process may be
  waited for (`Along`, `hosts::apart::Lent`). They are woken only for a wave with more than
  25 µs of work for them, by how long its nodes took before. The cells are handed out by
  `Reach`, which is where the `unsafe` is: that no two threads have the same one is what
  the waves are for, and `engine/tests/cores.rs` holds songs made by chance to that, and
  to the sound of one core.
- **A lane is its corners, and the engine draws the line.** The compiler
  hands over a lane as the points its curve turns at (a bend is cut into a
  few), in samples. The engine reads volume, pan, width, mute and sends at every
  sample, as a line between values on a 64-sample grid that is fixed to the
  song and not to the block, so what is rendered does not depend on the size
  of the blocks it is rendered in (`session/tests/automation_sound.rs`). A
  lane that holds still for a block is one value and costs what a fader costs
  (`engine/tests/automation_cost.rs`).
- **Where the song is** goes with the program. The tempo map reaches the engine
  as a `SongMap`, numbers over samples that the compiler works out, and goes
  from there to the plugins that follow the song. A program with another tempo
  has the same music at other samples, so taking it over moves the playhead to
  where the music was (`Engine::keeping_time`), between the same two ticks so
  that no note is struck twice or passed over; the audio clips of the program
  before it are faded out under the new ones' (`engine/src/retimed.rs`). The
  engine says back which tick it is at, so what is shown does not depend on
  whether it has heard of an edit yet.
- **A clip that is changed under the playhead is not heard to jump.** Where the clip
  that is sounding is another in the new program than in the one before it, the old
  one is faded out under it over 256 samples (`engine/src/retimed.rs`), as after a
  change of tempo. A clip that only reads on is left alone.
- **A gradual change of tempo is many small sudden ones**, a 64th note apart and
  cut in one place (`time/src/ramp.rs`). `TempoMap::segments` is what was written
  and `TempoMap::steps` what is played; the engine, the click, plugins, MIDI
  files and the window's timeline all read the steps, so none of them knows of
  ramps and no two can disagree.
- **The control ring is tiny.** Structural change is a program swap, so the
  ring carries only what is not in the document and cannot wait for a
  recompile: play/stop, count-in, locate, panic, loudness reset, audition and
  plugin parameter changes. The metronome's grid and the monitor section ride
  the program, like everything else decided before a block runs. Values flow
  back as relaxed atomics (`Shared`).
- **Offline is the same executor.** A bounce drives the realtime code through
  a pull loop, and `tests/offline.rs` holds the two bit-identical. It can run
  in chunks of whole blocks and capture chosen nodes before or after their
  faders, which is how stems are written as they render and how a freeze
  takes a track's source and inserts.
- **The mix goes through a node only when there is something for it to go
  through.** With effects on the master the compiler adds one node, fed by
  everything that was routed to the master, and marks it `through`: no pan law
  on the way out and no fade-in when it appears, so adding an effect that does
  nothing changes nothing (`session/tests/master_channel.rs`). Without them the
  program is the one it always was. Latency, side-chains, probes and automation
  of its effects are those of any node; the desk's fader, the meters, the
  listening bus, the click, previews and the monitor section come after it.
- **Each way through the graph has a wait of its own** (`apply_pdc`). A node's route has a
  delay line; its sends and whoever is keyed by it read what it put out from as long ago
  as each of them needs (`state::Line`). What a processor is keyed by has been rendered
  before it, unless the two go round in a circle, and then it is a block late. A key that
  is later than the sound has the whole chain after the instrument wait for it
  (`NodePlan::hold`). `engine/tests/in_time.rs` takes one noise from another by each of
  these ways, and nothing may be left.
- **A reference track is beside the mix, not in it.** It is compiled to
  `Route::Reference`, a pair of buffers of its own, and `Engine::refer` puts them in the
  mix's place after everything that measures or writes the mix, and only live. So no export
  has to leave it out; only what goes by the document (the song's length, stems, the song
  preview) asks for `Track::reference`. It waits for the mix's latency, and the mix never
  for its.
- **What goes to other outputs is beside the mix too** (`Track::outputs`,
  `Route::Outputs`): a pair of buffers for each pair of outputs, which only
  `Engine::render_interleaved` reads. What goes by the document asks for
  `Track::in_song()`, which is true of neither a reference nor these. Unlike a reference,
  such a track can still send to others. The studio asks the sound card for the outputs
  (`App::tend_outputs`, `DeviceRequest::output_channels`).
- **The desk's fader, balance and mute have lanes of their own**
  (`ProgramBuilder::master_ride`), since the master is not a node. They are read as far
  back as the mix is late, as a node's are by its own chain (`Engine::ride_master`), so a fade is on the notes it was drawn
  over; a shelf's or an effect's lane is the node's.

- **A split is one list with a hole in it.** The effects of a strip are one flat
  list whatever is in a part of what: an effect on a part of a split says so
  (`PluginInstance::within`, `model/src/split.rs`), and nothing says it twice. The
  list is kept in the order it is drawn in, so a slot is still a place in it, and
  lanes, side-chains, freezing and the pool of plugins need know nothing about it. A
  drawing of the chain as boxes and wires is read off the same list. The compiler
  turns it into steps (`engine/src/fork.rs`): run this one, take the sound apart
  (`Plugin::take_apart`), do this part's, make it wait for the latest, put it
  together (`put_together`). A chain with no split in it has the steps it always had.
  `Track::lateness` is how late a chain is; adding up its effects is not.

What comes in at the inputs was played to what went out a moment before, so a
recording belongs where the transport was then. `engine/src/heard.rs` remembers
that, loops and stops and switching Record included, and a take is made of its
answers. `session/src/session/delay.rs` says how long the moment is, and
`measure.rs` finds out by playing a noise and listening for it.

A key is heard on the first sample there is and written down where it was
struck: `applause-io` stamps each message with the time its port gave, on
`applause_midi::clock`, and `engine/src/arrivals.rs` compares that to when the
device asked for the buffer. It also remembers what was struck lately, so that a
take can begin with a note that came a little early.

What a pass becomes over what is there, a take, a layer or what is there from now
on, is worked out in `session/src/session/filing.rs`, which also gives the engine
the song with the unfinished pass in it a moment before a loop comes round. The
clips and notes themselves are laid by `model/src/lay.rs` and `layers.rs`.

The looper is in `engine/src/looper/`: `clock` (the beat, with or without the
song), `rec` (onto a tape), `voice` (off one), `deck` (a track's), `mod` (the
rest, and the handle). The session sends it a tape and a time and reads events
back; a finished recording becomes a take and a `Loop` in the document, and the
engine plays it off the tape until a program arrives that has it.
`session/src/session/looping.rs` is that half, `loop_moves.rs` the timeline's.
`performance.rs` works out what was played and where the track's own clips were
quiet, which is not the same places, and `session/cut_out.rs` cuts them. `session/levels.rs`
measures clips by themselves, to set their levels and to find their silences.
Two clips are heard at once in one case only, a crossfade: `Layout` in the
engine's `timeline.rs` keeps the one below in `under` where one's fade-out and
the other's fade-in both cover just what they share.

What a step of the history did is not written down when it is made:
`applause_edit::steps` compares the documents on either side of it.

## The session

`Session` owns one open project: document and history, the engine (driven
directly for a bounce or a test, or parked in an `EngineCell` inside the device
callback), devices, the plugin park (live instances kept across recompiles,
built from the document's keys), the out-of-process plugin scan, audio sources
and their waveform summaries, recording (a `RecordPlan` of what is armed and
which inputs feed it — machine-local, not in the document), save/open and
bounce. Every frontend gets all of this the same way.

A clip that keeps its pitch is stretched on a thread beside the song. Until that is
done the compiler is given the clip as it was last heard (`session/src/meanwhile.rs`,
asked for through `Resources::meanwhile`), and so are the clips that were changed in
the same edit: a loop in pieces changes once, all of it together. The document has
the new clip from the start; only what is played waits.

What is struck in a clip can be held at another moment than it was played
(`model/src/timing.rs`): a list of places in the recording and where each is heard. The
same thread works that out first, as a new recording of the piece the clip reads
(`session/src/retimed.rs`), and stretches the result if the clip is stretched too. What
to hold is decided in `edit/src/ops/tighten.rs`, for the actions and for the lines on a
clip (`studio/src/arrange/moments.rs`) alike.

How loud a recording is from one moment to the next (`model/src/levels.rs`) is kept in
seconds of the recording too. The compiler puts the points where they are heard in the clip
(`ClipSpec::line`) and the engine reads the line on a grid fixed to the clip, so nothing has
to be worked out beforehand. `dsp/src/even.rs` listens and proposes a line;
`edit/src/ops/levels.rs` turns it into points, and `studio/src/arrange/levels.rs` is the hand.

A mixer with motor faders is in three layers. `midi/src/desk.rs` is the protocol: what a
message means, and what to send for a `Face` to be on a box that has been `Told` another.
`session/src/surfaces.rs` has the cables. `edit/src/surface.rs` says what each thing on it is
for: it makes the commands the screen makes, and works out the face from the document each
tick, so nothing has to tell it what changed.

A song for another program is a `.dawproject` (`session/src/interchange/`): `write.rs` and
`read.rs` are pure functions between a `Document` and its XML, and `session/daw_project.rs`
has the archive and the sound. What only this program can play is rendered as a freeze is, all
such tracks in one pass. On the way in every clip is laid out flat first, from a tree of clips
in clips that each have a time of their own.

A keyboard that bends every note by itself (MPE) puts each note on a channel of its own.
Between its port and the engine is a `Reader` (`midi/src/mpe.rs`), one for each port, that
turns this round: the notes on one channel, and with each the messages that are its own, in
the same three bytes as the rest. So everything after it, live, recorded or kept in case,
knows only notes with an expression, as they are drawn in the piano roll.

Two recordings of the same thing are matched in `dsp/src/line_up.rs`, and what comes of it
is held like everything else: a double's moments at the times of the lead's.

The tone of a piece of music, and the eight bands of an equalizer that bring one nearer
another, are in `dsp/src/tone.rs`; `Session::tones` plays it the song and its reference.

How a part is played, by its place in the bar, is a `Groove` (`edit/src/ops/groove.rs`),
worked out from notes or from the hits of a recording and kept with the clipboard, not in
the song. Notes get it as one more way of reshaping them, and a recording as the lines its
hits are held at, moved by the groove.

The notes of a voice that are to be sung at another pitch are kept in the same place, and
are of the recording too: they are made first (`dsp/src/tune/hand.rs`, which is the pitch
corrector told where to go), phrase by phrase, and a phrase that is as it was is taken
from what was made before. What is sung in a recording is heard once, on that thread and
only when somebody asks (`Session::voice`), and is never saved: a note that nobody changed
is known only from listening again (`edit/src/ops/voice.rs`).

The inputs of the device are the machine's in the same way, and three things
about them live beside the plan rather than in it. The engine measures every
input channel only while somebody is looking (`Shared::watch_inputs`), so an
unwatched interface costs the audio thread nothing. It keeps the last while of
every input and of the keyboard, with what the transport was doing, in a
`Memory` of plain atomics (`engine/src/memory.rs`) that anything may read
without stopping it: `Session::capture_played` makes a take of it afterwards,
and a tuner reads the newest of one channel. And a device that goes away is
found out by the session, not by the frontend (`session/lost.rs`): from what
the stream's error callback said, which `applause-io` keeps, and from a
callback that has stopped coming. `Session::lose_device` stops, runs the
engine on into nothing until the take in flight has arrived, and remembers the
request; asking for it again is the frontend's, on its own clock.

Several projects are several `Sessions`, and one of them has the soundcard.
`Session::hand_over` gives the device, the MIDI ports and the plugin list to
another without closing them; the one left stops, and keeps what it was
recording. `Session::beside` makes one that has no device yet.

Three more things use the engine beside the transport, and each stays out of its
way. A **probe** (`Session::probe`) copies the signal at a named point of the
graph into a ring, dropping whole blocks if nobody keeps up; unasked for, it
costs nothing. The **previewer** (`Session::preview`) plays one sound outside the
document. The **song preview** saved with a project is rendered after the save,
on a thread of its own, by borrowing the engine while nothing is using it, and
kept as Opus (`session::packed`, the one lossy thing in a package);
anything that wants the engine back calls `want_engine` first, and so must any
new code that takes it.

**Writing the project** is done on a thread of its own (`session::writing`), a
save and an autosave alike: `begin_save` and `begin_autosave` take the project as
it stands, `poll` takes note of what came of it. `save` and `autosave` are the
same and wait. One thing is written at a time for each session, and whatever puts
another document in place calls `finish_writing` first.

The notes an instrument is playing come from the engine (`engine::lights`), not
from the document. `Session::watch_notes` names the instruments being looked at
and the audio thread writes a table of 128 atomics for each: it neither waits nor
allocates, and with nobody looking it is one test a block.

A built-in with more to keep than parameters says so with
`Plugin::takes_state`, which hands back somewhere to leave bytes. They live in
`PluginInstance::state`, like a hosted plugin's chunk, and are edited with
`SetPatch`. The park leaves new ones on the running instance instead of
building another (`PluginPark::sync_state`); for such a plugin no chunk means
a blank one. They cross to the audio thread through `applause_plugin::Inbox`,
which neither waits nor allocates there.

**What the effects for notes make of a track** is written down without playing it
(`session/src/shaped.rs`): the effects themselves run, on the events the compiler gives
the engine, at 192 kHz, where every tick is a sample of its own. `edit/src/ops/shaped.rs`
puts that in the clips.

A plugin can have **recordings of its own**: `PluginInstance.sounds`, a list of
`AudioSource` that the project packs, relinks and reports missing like any clip's.
They are given to the processor with its state (`TakesState::put_sounds`), read off
the audio thread and shared by whoever has the same one.

An instrument can hand over **some of its sounds apart** (`Plugin::process_outs`): what
is asked for goes to buffers of its own and not into the main pair, so the parts always
add up to the whole. Who asks is the destination. A bus names a track and an output
(`Track::hears`, a `routing::OutOf`), which outlives the instrument being changed for
another; the compiler finds the instrument, and the program orders the two nodes, lines
them up in time and closes the output when the instrument's own track is muted
(`NodePlan::gives`, `outs`, `feeds`). What an instrument has to offer, and the tracks made
for it, are `edit/src/ops/outs.rs`. Of a plugin from elsewhere only the plugin can say
(`Plugin::outs`), so it is asked when it is made and the answer is kept beside it
(`PluginPark::offers`, which an action is given as `Ctx::offers`). A VST3 plugin has to be
told that they are wanted as it is made: that is one more thing it can be unfit in
(`plugins::Fit`), like the rate it runs at.

**An instrument outside the machine** (`dsp/src/external.rs`) makes no sound and has MIDI
bytes to say (`Plugin::sends`, `take_sent`). The engine collects them after each block,
with the clock (`engine/src/outside.rs`), and puts them in one ring as
`applause_midi::Sent`: who it is from, and when its sample is asked for. A thread of the
session's (`session/src/outside.rs`) has the other end. It knows the ports, waits out what
the device keeps in hand, and remembers which keys are down, since whoever struck them may
be gone before they are let go. Which port an instrument is on is its state in the
document; which ports are sent the clock is the machine's setting.

An effect whose `Plugin::hears_notes` says yes is given the **notes of the track its
side-chain comes from**, and that track's sound from before the fader
(`engine/src/overhear.rs`). The program renders that track first where the routing
lets it. Every other effect's side-chain is what it was: after the fader, and up to
a block old.

A bounce leaves out as many frames at its beginning as the plugins are late, and
runs on for as many at its end; a stem does the same by its own track's lateness
(`Program::lateness`). So what is exported begins where the song does
(`session/tests/late_on_purpose.rs`).

**A lane drawn from a sound** is three steps in three places. `session/hearing.rs`
renders a track before its fader (`Tap::PreFader`), or the mix, on a thread that has
borrowed the engine as an export does, but gives it back within a tenth of a second
of song to whoever wants it (`want_engine`); `dsp/src/follow.rs` turns that into
readings every 5 ms, and none of the audio is kept; `edit/src/ops/follow.rs` makes
points of the readings with the pencil's own `fit`. The window
(`studio/src/sound_lane.rs`) asks again after it was called off. The document knows
nothing of it: what is written is ordinary points.

**LFOs and macros are worked into the lanes before the song is compiled.** A project's
`Mover`s (`model/src/movers.rs`) are kept on the master's strip, and what one does to a
control is a `Move` on that control's lane, which may have no points. `session/src/moved.rs`
turns such a lane into one with more corners and no moves, as a function of where the song
is, and keeps the curves that nothing has changed (`Kept::drawn`). So the compiler, the
engine, a freeze and a bounce know nothing of them. `Moving::value` is the same reading for
whoever draws it. A mover's own number is an automation target of the master, and its lane
may have moves too.

**What is written in the notepad** is one string in the document
(`model/src/words.rs`), set as a whole by each command, and typing continues the step of
undo it began. The places in it are read from the text each time it is drawn
(`studio/src/notepad.rs`); nothing keeps them, so bars put into the song do not move them.

**A group of tracks is a bus and what plays into it**, and nothing more in the
document. Which buses are folded is a preference of the project
(`SessionPrefs::folded`). Every list of tracks that can be folded (the arrangement's
rows, the mixer's strips, next and previous track, moving a track) goes by
`edit/src/ops/groups.rs`'s `Shown`, never by the document's order alone.

**What only listening to a clip can say** is asked in `session/levels.rs`, which renders
the clip by itself on an engine made for it (`sound_of`) and hands the samples to
`applause-dsp`: `beat.rs` for a tempo and where its beats are, `written.rs` for a melody
or drums, and `effects/denoise/noise.rs` for the noise that is there all the time, which
becomes the state of a noise remover (`Request::RemoveNoise`). What is made of the other
answers is in `edit/src/ops/{beat,written}.rs`, as
ordinary commands. An engine that is made goes at 120: give it its program
(`drain_updates`) before it is told where in the song to begin.

**Any plugin can be run at a multiple of the project's rate**
(`PluginInstance.oversampling`). The park makes it for the higher rate and puts
`applause_dsp::oversampled::Oversampled` around it, which is a `Plugin` like any
other: the engine knows nothing of it but the latency. Whatever a processor is told
in samples goes through there, or, for what goes to its desk, through the park
(`foretell`, `Faster`); something new to tell one has to as well. One that is
oversampled only in an export is made twice for as long as that takes, and
`session/src/plugins.rs` says how the first is got back. A render that writes a file
begins with `Session::before_writing` and ends with `after_writing`; one that is only
looked at has `before_offline`.

**A loop is a recipe, not notes.** `applause_music::recipe::Recipe` (which entry,
the knobs turned, the seed, the part or arrangement, who plays, what is left out,
and the changes it goes over if not the song's) is all that is kept: by the window,
by a user's own version, and by a clip (`Clip.made`, with the sum of the notes it
wrote, by which an edit by hand is known). `applause_edit::loops::Ground` is the
song as a recipe sees it: tempo map, meters and the reading of its harmony.
`Ground::write(recipe, origin, from, to)` is the one function that makes notes of
the two, and the picture, the preview and the clip all call it, so what is seen,
heard and placed cannot differ. It is written in blocks aligned to the recipe's
own laps, so a stretch written alone is the same as that stretch of the whole.
The preview is a `session::Band`: several players whose notes are written along
the whole timeline on the preview's loading thread, handed to the audio thread as
one object, and replaced at a sixteenth line (`Session::revise_preview`) with the
same instruments still sounding. Who plays an entry and how loud is one table,
`loops::cast`; what is done to its notes besides is another, `loops::touch`. Both
the preview and the track take from them.

## The frontend

`applause-studio` is egui on eframe, and its whole interface is
`App::frame(&mut Ui)`, so `egui_kittest` drives the real app with no window,
GPU or device. It repaints on demand: input wakes it, and `App::wants_frames`
keeps frames coming only while something on screen is fed from elsewhere (the
transport rolling, an armed input meter, a plugin scan, a bound MIDI
controller), so an idle session costs nothing.

`App`'s fields are the project in front; every other open one waits as a
`Project` (`app/projects.rs`), and a change of tab swaps the two. The
`per_project!` list says of each field whether it is a project's or the
machine's, and one left out does not compile. In split view the same surfaces
are drawn once a pane (`app/panes.rs`), so a widget with an absolute id names
itself through `pane::id`.

The selection holds tracks, or the master channel, and never both. Code that acts
on tracks asks `selection.tracks()` and does not see the master; code about a chain
or its lanes asks `selection.strip()` (`Ctx::strip` in an action). In the
arrangement it is one more row after the last track while it has lanes, and
`rows::strip` says whose a row is.

A QA script runs the same `App::frame` with no window at all (`headless.rs`),
drawing offscreen, with the desktop taken out of its environment first.

In a browser (`src/web/`) the same `App::frame` is drawn on a canvas; see [In a
browser](#in-a-browser).

On Wayland it is a native client
and each plugin editor is an XWayland window it owns.
`event_loop.rs` runs eframe's event loop inside its own, which sleeps where
eframe would spin and pumps the editors when no frame comes.

A plugin's editor is in a window inside ours, under the strip (`native`). The
strip is an egui of its own (`over`) drawn without a graphics card (`raster`):
only where something has changed, at most thirty times a second.

### Grids and drags (`studio/src/grids.rs`, `studio/src/hold.rs`)

`GridOf` says which of the two grids is meant, and `GridOf::at(focus)` which one a
key is about. The sizes there are, the step from one to the next, the size that
follows a zoom and the shortest note there may be are in `edit/src/snap.rs`, and
nowhere else: a list of note lengths is made from `snap::SIZES`.

`grids.rs` draws a grid's button, its menu and the panel its keys bring up, all
three from one `Shown`. A surface that shows notes or clips says where it is with
`grids::spot`, which is how the panel comes to be beside it and never over it, and
how the bar at the top knows that the notes on screen have no strip.

`hold.rs` is what can be held during a drag. A surface says it in every frame of
the drag (`hold::say`), and the foot of the window writes it; a window of its own
writes it in the corner. Alt is off the grid everywhere (`hold::FREE`): a new drag
goes by a `Snap` whose `suspended` is whether Alt is down.


What a key sounds is `Document::tuning` (`music/src/tuning.rs`: Scala's scales and
mappings, `sounds` for a key and `place` for a pitch), and what one note is off its key
is its `expression.tune`. Everything above the engine goes by keys; the compiler gives
each instrument a table (`engine/src/tuner.rs`), which puts a note on the nearest key
the instrument has free and the rest into its `NoteExpr::Tuning`. So no instrument knows
of tunings, and whoever asks what a note sounds asks `tuning::pitch(doc.tuning_of(track),
note)`. Ratios between notes are `edit/src/ops/tuned.rs`. The roll's rows are keys: for
the length of a draw `studio/src/pitch.rs` has the tuning in force, as it has the fold,
and turns a height into what would sound there.

Stretching clips is `edit/src/ops/stretch.rs`: which clips go together, how far they
can go, and what becomes of fades, takes and pieces that read on. The grips and the
badge on a clip (`studio/src/arrange/stretch.rs`) and the actions
(`edit/src/actions/stretch.rs`) all ask it, so a drag, a menu and a typed number do
the same.

### Faces (`studio/src/faces/`)

A face draws the body of one built-in's window and returns `Intent`s.
`faces::show` is called by `Inspector::body`; `chrome` around it (title, meters,
bypass, presets, keyboard) is the same for every plugin. To write one:

1. `faces/<name>.rs` with `WIDTH`, a `State` for what is picked while the project
   is open, and `show(desk, ui, live, state, heard)`. Register it in
   `faces::face`, add its `State` to `faces::State`, and its presets to
   `faces/presets.rs`. Instruments work the same way: `live.before` is `None`.
2. Controls come from `Desk`: `knob`, `switch`, `pills`, `choice`, `section`, and
   `handle` for a ring in a picture, which says where it was dragged to; pass
   what that means to `desk.drag(ui, &resp, id, &[(param, value)])`. Never make an
   `Intent` for a parameter by hand: gestures, recording and undo are in there.
   `desk.dim = true` draws what follows as out of use.
3. Pictures come from `plot` (`sink`, `rim`, `Pitches`, `Levels`, `line`, `area`)
   and `spectra` (before and after). The accent is for what can be turned; the
   sound is grey; another track is in its own colour.
4. The sound is in `heard`, by `Point`: `live.before`, `live.after`, and whatever
   is put in `live.extra` every frame. Never call `session.probe`.
5. What cannot be read off the sound comes from a `Watch`: the processor makes
   one in `new`, returns it from `Plugin::watch`, and calls `tell(&[..])` while
   `on()`. Off, that is one load a block. `live.told.back(n)` reads it. In
   silence it must repeat itself, or the window never stops drawing;
   `live.settles` says how many equal readings are rest.
6. What is drawn with the mouse step by step (a wave, an LFO, a sequence) is a
   `faces::grid::Grid`: it draws the steps, lights the one that is `playing`, and
   hands back the new ones; the caller makes the edit with `intent::drag`.
7. An instrument picked from a long list is a `faces::shelf::Shelf`, its ways of
   playing are drawn by `faces::ways`, and who sits where by `faces::people`:
   the strings and the winds share all three.

`faces/synth.rs` and `faces/drums.rs` are the instruments'. A face with dozens
of knobs sets `desk.many` and draws its lines with `plot::fine_line`, which
leaves out the points that say nothing: corners are what a frame costs. Every
built-in has a face, so `faces::face` is a plain match over `BuiltinId`,
and a new built-in will not build without one.

For the sound: `effects/common.rs` has `Glide` and `Pace` (a value at rest is
exactly the value set), `Cut`, `Soft`, `read_cubic`; `effects/lfo.rs` has shapes
and song-locked phase. An effect that learns something keeps its old loop for
when nothing new is in use. `tests/unchanged.rs` holds it to the old bits against
a frozen copy in `tests/before/`; add the effect there first. `session/tests/old_projects.rs` does the same through the whole engine.

**Who moved it.** `Plugin::set_param` is everything that is part of the project
and must land as it always did; `Plugin::turn` is a pointer dragging at this
moment, and the only one that may glide. It comes from `Intent::Amend` through
`Driver::drag`, `Session::edit_all_by_hand` and `Control::Turn`. A processor that
smooths writes `turn` and gets `set_param` from `lands_as_it_did!(LAST_OLD_ID)`;
one that does not, writes `set_param` alone. `prepare` must put every `Glide`
where it is going: a bounce calls it in the middle of whatever was happening.
It must also leave nothing of what was played, no LFO where it had got to and no
chance moved on, or the same song bounced twice is two files:
`dsp/tests/starts_over.rs` plays every sound there is, starts it over and plays it
again.
 `tests/faces.rs` and
`faces_speed.rs` try every registered face for coming to rest and for cost.

## How near the drums are to drums

`crates/dsp/tools/drum_score.py` measures the drum machine against recorded kits
where a machine has some (Hydrogen's, avldrums, FluidR3), and
`crates/dsp/tools/drum_fit.py` is how the numbers in `drums/specs.rs` were
found. Neither is run by the tests. The recordings are not in the repository.

The score of a piece is in-sample: the numbers were searched for against the
same recordings. Four pieces were searched for again without a third to a half
of the kits and scored on those alone (lower is nearer; "other kits" is how far
the remaining recordings are from them):

| piece      | other kits | struck, not having seen them | having seen them | old kit 16 |
|------------|-----------:|-----------------------------:|-----------------:|-----------:|
| closed hat |        8.1 |                          7.0 |              4.2 |       13.2 |
| snare      |        6.8 |                          5.9 |              5.4 |        6.5 |
| crash      |        8.1 |                          6.9 |              6.9 |       10.5 |
| mid tom    |        7.2 |                          6.0 |              4.7 |       10.4 |

An average is nearer to everything than one drum is, so beating "other kits"
does not mean sounding more like a drum than a drum does.

`dsp/src/drums/glimpse.rs` is one hit of one drum by itself, made a little at a
time, for a face to draw.

## The synth

The PolySynth (`dsp/src/synth/`) is two engines. `plain.rs` is the synth as it
was with eighteen knobs, and plays while every later one is at rest; `voice.rs`
is the other, which works out what moves every sixteen samples and takes over
the notes that are sounding when one of them is moved. `matrix.rs` is what can
move what. New knobs go in `param.rs` with the next free id and rest where they
do nothing. `arp.rs` only says which key is to be struck or let go of and when;
the synth plays that as it would a hand's, and cuts a tick short where a step
falls, so an arpeggio is the same however the song is cut into blocks.

`parts/graph.rs` is how the boxes inside a note are wired, for the PolySynth, the FM and
the wavetable synth: a `Shape` says which boxes an instrument has. The wires and effects
are ordinary parameters, so presets, undo and automation need nothing of their own;
`Plan` turns them into an order to work in, and `Sketch` is how a face changes them
(`studio/src/faces/note_graph.rs` draws it for all three). `parts/boxes.rs` is the
effects. `synth/voice/patched.rs` plays a PolySynth voice by the plan; the other two hand
what their voices make, eight at a time, to `parts/patch.rs`. With no graph none of it
runs. The numbers of the boxes are saved in projects, so a `Shape` never changes.

## The chip synth

In the chip synth (`dsp/src/retro/`) every source is a list of timed jumps,
each drawn as a band-limited step (`edge.rs`), so nothing in it can alias by
being naive. The grid and the ticks are counted from each note's start, which
makes the output the same to the bit however it is cut into blocks.

## Analog parts, the semi-modular and the spectral synth

`dsp/src/analog/` holds three shelves: oscillators (`osc`), filters (`filters`)
and effects (`fx`). Each is a list of models and one struct that can be any of
them. A saved patch holds an index into the list, so a model is added at the
end and never moved. All the memory any model needs at any quality is made in
`prepare`, so changing model or quality while a note plays allocates nothing.
A filter oversamples only as far as the rate it is given falls short of what
its model needs, because the semi-modular (`dsp/src/modular/`) already runs a
whole voice at 1, 2 or 4 times the rate for Eco, Good and Best. Its cables are
parameters (from, to, how much), not state, so presets, undo and automation
treat them as knobs; a cable going back up the chain reads the last sample.

The spectral synth (`dsp/src/spectral/`) makes most partials by one inverse
transform a frame and the few of a plain or low note by an oscillator bank. A
frame is read faster or slower with the pitch of the moment, so a bend inside
it is followed sample by sample. A sound taken apart is kept in its state as
the levels of its harmonics, never as the sound.

## Synthesisers, samplers and keyboards

- `crates/dsp/src/parts/` — what more than one synthesiser is made of: `tables` and
  `bank` (wavetables that morph, with as many harmonics as fit at the speed they
  are read), `wide` (sums over eight numbers at once, with a path for the
  processor there is, all to the same bit), `env` (envelopes, eight at once),
  `routes` (what moves what: sources, destinations and slots that are ordinary
  parameters), `down` (from two or four times the sample rate to it), `curve` (a
  sound through a curve without what that folds back, for any effect), `circuit`
  (capacitors and curves: what a filter whose parts bend is made of), `joins` (what a
  perfect filter makes of a jump or a corner), `jumps` (a signal that says where it
  jumps, for what it pushes), `read` (a recording between its samples) and `care` (the
  ways to do that which a person can choose from, with their names, a line on each and
  the kernels, made beforehand).
- `crates/dsp/notes/` — what was found out about problems in sound that come up again
  and again, with what was tried and lost: `curves`, `filters`, `pushes` (oscillators
  that push one another), `reading`, `strands` (many waves at once, quickly), `stretch`.
- `crates/dsp/src/fm/` — `plan` turns the matrix into an order to work the operators
  out in; `kernel` does a tick of sixteen samples, eight samples of one note or
  eight notes of one sample at once, whichever the matrix allows.
- `crates/studio/src/faces/wires.rs` — chips, arcs and tags for any instrument with
  a `parts::routes::Board`; a source with a tab of its own is dragged by the tab.
  `places.rs` is where the knobs, fields and lists of a page of the wavetable synth
  stand. `envelopes.rs` draws and drags the envelopes of
  `parts::env`, and `scope.rs` is the wave of what comes out.
- `crates/dsp/src/wavetable/` — the module docs of `mod.rs` have the way through it
  and its two speeds. `kernel` does the oscillators, eight strands (copies of
  notes) side by side, a tick of sixteen samples at a time unless something goes
  round in a loop; `filters` does eight channels; `voice` has what a note is; `read`
  and `board` turn knobs and slots into where things go in a tick; `synth` puts it
  together. Modules: `table` with `warps` and `frames` (tables whose harmonics were
  changed, made per note and tick, never as a spike), `stack`, `bent`,
  `harmonics`, `noise`, `pluck`, `cloud` (grains of a table; what it can be moved by
  is at the end of the list in `board`, as is to be for any module after it).
- `crates/dsp/src/wavetable/own/` — what is drawn, which is the processor's state:
  tables, LFOs, the curve for the keys. `bytes` is how it is written down; levels of
  a table are made by whoever sets the state and handed over by `Inbox`, never on the
  audio thread. `recording` makes a table of a sound and a WAV of a table, `formula`
  works out what is typed.
- `crates/dsp/src/wavetable/shown.rs` — one turn of whatever an oscillator is, for
  whoever draws it, and a table made of that. `vary.rs` — the same sound with every
  knob that matters turned a little.
- `crates/session/src/wavetables.rs`, `crates/edit/src/ops/tables.rs` — a table from a
  file and into one; `Request::LoadTable`, `Request::SaveTable`. A face asks for a
  file with `Intent::AskWithFile`, which opens the browser and then sends the request.
- `crates/studio/src/faces/wavetable.rs` and `faces/wavetable/` — a file for each page
  and each box of the first one; `editor/` is the one tables are drawn on.
- `crates/dsp/src/sampler/` — `map` is the zones (state bytes, versioned, some ten
  bytes a zone), over the recordings in `PluginInstance.sounds`; `play` makes a map
  ready off the audio thread (half-rate copies, loop seams, reversed copies), keeps
  what is unchanged between two maps, and leaves it in an `Inbox`; `kernel` is the
  windowed-sinc tables, one for each semitone up to an octave; `voice` and `synth`
  play; `laid` is how a recording goes by at a speed that is not its pitch's; `board` says what the eight rows of its matrix are to `wires.rs`. Nothing is
  freed on the audio thread: the desk holds everything a voice may
  still be playing and lets go of it when it is the last that does.
- Recordings are given to the sampler at their own rate
  (`Recording::rate`, `SourcePark::heard_by`): places in a zone are the file's own
  samples, whatever the project's rate is.
- `crates/session/src/samples.rs` puts files, folders and SFZs into a patch;
  `Request::Sample` and `Request::SampleClip` are how a client asks for it.
- `crates/audio-file/src/soundfont/` — a bank as its presets, the layers of each with
  what they are in seconds and hertz, and its samples as recordings (two sides are
  one). `packed` is the samples of an `.sf3`, and writes a bank with none packed for
  the player's parser. Nothing a bank says is believed.
- `crates/dsp/src/sampler/bank.rs` — one of its instruments as a map and settings of
  the sampler, with a list of what there was no place for.
- `crates/session/src/banks.rs` — a path can lead into a bank:
  `Strings.sf2/sample 12/Cello C3.wav`, `Strings.sf2/instrument 42/Cello`. Listing,
  pictures, previews, importing and the sampler all take one, and the model never
  holds one: a sample becomes a file in the user's data first (`unpack`), an
  instrument the bank and a preset number. `banks/listen` is what is heard of either,
  `banks/all` writes all of the samples on a thread.
- `crates/studio/src/banks.rs` — the rows of a bank in the browsers;
  `banks/picker.rs` — the window that asks which of it a sampler gets. The edit layer
  asks for it with `Done.choose`, and the answer is the same `Request::Sample` with a
  path into the bank.
- `crates/studio/src/drops.rs` — files let go over a plugin's window, wherever the
  drag began.
- `crates/dsp/src/keys/` — the two keyboards, and what they share: `knobs` (a table of
  parameters), `half` (two and four times the rate and back), `valve` (a
  valve stage without what it folds back) and `two` (a filter that keeps its state
  in double precision).
  - `electric/` — `make` is how each key is built, `bank` swings eight modes at a
    time, `key` is a hammer that is pushed back by what it hits, `pickup` the
    two curves, `chain` what is after it. The window draws with the same
    `pickup::flux` and `make::bent` the sound is made with.
  - `organ/` — `wheels` (91 of them, eight at a time, read at a place worked out
    from the song's), `manuals` (which wheel a key and a drawbar are, the
    contacts), `scanner` (a line of coils and capacitors).
  - `rotary.rs` — the rotary speaker, on its own: set it, then
    `run(mono, left, right)`. Nothing in it knows of the organ, so it can be put
    in the effect list. It is a different one from the *Rotary* machine in
    `analog/`.
- `crates/dsp/src/shapers/` — the effects for notes, which a track's instrument
  comes after. `Plugin::shapes_notes` says a processor is one, and the engine then
  gives it the node's notes to rewrite (`shape`) before the instrument's block, and
  never any sound. In the document they are among the track's effects like any other;
  `Track::chain` is the order things work in, and whoever wants to know what comes
  after what asks that. `made` keeps what has begun and not ended, `clock` where the
  song is (told exactly, not on the nearest tick, so that a step is on the same
  sample whatever the blocks are), `each` the five that make a list of notes for
  every key, `arpeggiator` the one that has a time of its own.
- `crates/dsp/src/machinery/` — machines as an instrument. `voice` is one of them: a
  shaft that runs up and down, two `works` geared to it (thirteen kinds, each a few
  events or waves a turn, and four knobs that mean something else for each), and the
  `housing` they are bolted to, 24 modes that swing eight at a time. `sums` has the
  parts: a pulse that is rounded off by its own width, blows with noise in them, and
  chance that is the same every time. The window asks `works` how many teeth there
  are and what a knob says.

## The effects that need more than a buffer

- **None of them waits for the sound unless it says so.** The limiter and the
  vocal tuner have a latency, read once when they are made, and so have the
  saturator and the transient shaper when they are oversampled (off by default).
  Where there is a choice of latency it is a parameter named by `Plugin::settled`,
  and the park makes the processor anew when that one moves; every other knob is
  only turned.
- `effects/convolution/` — `engine` convolves without latency, with the long parts of
  the response spread evenly over the blocks. `keeper` is a thread that works a
  response out when a knob changes it, one for all the reverbs there are; a render
  waits for it (`TakesState::catching_up`), so that two renders are the same. What a
  response is made of goes through `alike`, not through `f32::sin`: C libraries
  differ in the last bit, and `tests/convolution_alike.rs` pins every bit.
- `effects/glitch/` and `effects/granular/` — which slice or grain there is, and what
  chance says of it, is worked out from the place in the song and a seed and never
  from what happened before. That is what makes a bounce what was heard.
- `effects/split` — the two halves of a split, on the crossover filters of
  `multiband`. Both sides of every part have a sound on them, so that a stereo
  effect on the sides finds what it expects.
- `effects/limiter`, `multiband`, `transient` — the arithmetic of each is in a file by
  itself (`between` and `hold`, `split`, `law`) that says why it is right.
- `tune/` — `ear` finds the pitch and `steer` where it is to go. `frame` takes so many
  whole periods of the voice apart, so that every harmonic is a bin of its own, and
  `singer` puts them together at another pitch; `splice` is the old way and `buzz`
  the robot's. The vocoder is in there too, and shares the filters and the notes.

## Testing

`cargo test --workspace` runs everything that needs no hardware:

- the layering laws (`crates/boundaries`);
- the allocation gate and offline==realtime (`crates/engine/tests`);
- the 1.0 importer corpus (`crates/model/tests/import_corpus.rs`) and the
  bounce-compare gate, which renders projects 1.0 wrote and compares them with
  1.0's own bounces (`crates/cli/tests/corpus.rs`). Both corpora are frozen:
  never regenerate them;
- studio's interaction tests, wgpu snapshots (`UPDATE_SNAPSHOTS=1`
  re-baselines) and frame-budget/shape-count perf tests;
- that every character the UI's own strings use is one the bundled fonts can
  draw (`theme.rs`) — a missing glyph is an empty box that nothing else
  reports;
- that the usual cargo commands share one build of every dependency
  (`crates/boundaries/tests/one_build.rs`, below);
- that only a program's `main` knows what machine it is on
  (`crates/boundaries/tests/environment.rs`, below);
- that every test file is linked against its crate's shared library, except
  the ones that must not be (`crates/boundaries/tests/shared.rs`, below).

The plugin formats are features, and the workspace build turns them on (the
GUI asks for them), so `applause-hosts`' tests also load whatever plugins are
installed on the machine. Those tests take turns and leave the process before
any plugin's own teardown runs (`applause_hosts::real_plugins`): third-party
code is not written to be hosted from several test threads at once, and some
of it crashes on the way out.

To take one installed plugin through its whole life several times (made, editor
opened and closed, played, freed), on the private display `APPLAUSE_QA_DISPLAY`
names:
`cargo run -p applause-hosts --features clap,lv2,vst3 --example life -- clap|vst3|lv2 <bundle or URI> --editor`.
It says whether the editor drew, the longest frame and the memory held.

### A test does not know whose machine it is on

The suite passes for another user, in another home, with no plugins, display,
soundcard, graphics card or network, from a read-only checkout at a path with a
space in it; it reads nothing of the developer's and leaves nothing behind.
That is checked by running it that way (a `bwrap` sandbox, and a stock Ubuntu
container), and it stays true because of where the asking is done:

- **`Session::new` and `App::new` keep to themselves.** No plugin is hidden;
  takes are given files in a temp folder of the session's own; archives are
  unpacked in one of the driver's own; no settings file is read or written.
  Each folder goes when its owner does.
- **A binary's `main` opts in**: `Session::adopt_machine` (the hidden-plugin
  list, the takes cache) and `App::adopt_machine` (settings, presets, a folder
  per process for unpacked archives), next to `enable_audio` and
  `enable_autosave`, which were already the binary's alone. The Preferences
  window is *told* where the settings file is rather than working it out.
- **A test's files are in a folder of that test's own**, made by `tempfile`
  and removed as the test's thread ends (`scratch` in each test file). Nothing
  in the temp directory has a name two processes share.
- **Pictures are drawn by a software rasterizer** — Mesa's lavapipe, which
  `egui_kittest` picks when it is installed — on one GPU device the whole test
  binary shares (`tests/snapshot.rs`). A snapshot that differs where a graphics
  card did the drawing says so.

`environment.rs` holds the first three to their word by reading the sources:
the files that may ask the environment are listed with their reasons, this
machine's folders may be named in one function each, and a fixed name joined
onto `temp_dir()` fails.

## Building

A debug build keeps line numbers for our own crates and no debug info for the
three hundred below them (`[profile.dev]` in the workspace manifest); that is
what took the build folder from 9 GB to under 4 and the debug `studio` from
480 MB to about 110. `CARGO_PROFILE_DEV_DEBUG=2` asks for everything back.

Cargo compiles a dependency once per set of features it is asked for, and
which features it is asked for depends on the command. So **the same features,
whichever command**: `cargo build` and `cargo test`, `--workspace` and `-p`
any one crate, must agree about every dependency, or the crates above the one
they disagree on are compiled again for each. They did not: after `cargo test
--workspace`, `cargo test -p applause-dsp` compiled thirty crates again (six
minutes of one core, 2.3 GB more on disk) and `-p applause-session` forty-eight,
because ten low crates were asked for fewer features there. Now every member
depends on `applause-one-build`, a crate of no code whose manifest asks for the
workspace's features of each crate the commands disagreed about (and `serde`
and `x11rb` carry theirs in the workspace manifest). `one_build.rs` fails,
naming the crate and both feature sets, when a new dependency breaks it — for
any member, built or tested on its own — and says when a line there has stopped
being needed. Our own three crates with features (the plugin formats, which
only the GUI turns on) are still a different build under `-p
applause-session`; that is a few seconds.

**A test file is linked against a shared library of its crate.** Each file in
a `tests/` folder is a program, and cargo linked every one against its own copy
of the crate and all under it: fifty-one copies of the GUI at 180 MB, all
linked again after an edit anywhere below. That was 16 GB of a 22 GB build
folder and nine tenths of the time from an edit to its tests. The five crates
with the most test files (`dsp`, `engine`, `session`, `edit`, `studio`) each
have a neighbour, `<crate>-shared`, which is the crate and what its tests need
as one `dylib`; a test file that opens with `use applause_<crate>_shared as _;`
is linked against that, in half a second, into a few megabytes. The file keeps
its name, its `--test` flag and its own process. `shared.rs` holds every test
file to the line, and holds the files with a `#[global_allocator]` to *not*
having it: an allocator set in a test program is not the one code in a shared
library uses, so the tests that count the audio thread's allocations would
count nothing and pass. Those stay statically linked. The `-shared` crates are
not workspace members (cargo gives a `dylib` the shared standard library only
when the package was not itself asked for), so nothing builds them but a test,
and release builds and the programs never see them. `[profile.dev] rpath`
lets a test program started by hand find its libraries.

The whole folder after `cargo test --workspace` is about 9 GB (it was 22). Of
that, 3.4 GB is the incremental cache and 2.3 GB the line numbers. A checkout
that is built once and thrown away wants neither:
`CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=false cargo test --workspace` is
3 GB and a sixth less work — a panic still says its file and line, a backtrace
only the functions.

`Cargo.lock` is checked in, because that rule is a fact about one resolution of
the dependency graph and is only true for everybody who builds that one. (It
was ignored until a fresh resolution was tried: two newer crates already split
`--workspace` from `-p applause-studio`, and the test above failed in a clean
clone.) `cargo update` is therefore a change like any other: run the
`applause-boundaries` tests after it.

## In a browser

`web/build.sh` builds the GUI for `wasm32-unknown-emscripten` with threads. That
target, and not the more usual `wasm32-unknown-unknown`, because it has a
standard library that works: threads, locks, clocks and files are what they are
on Linux, so the session, the engine and nearly all of the GUI are compiled as
they stand. What differs is at the edges:

- `crates/studio/src/web/` is the window: input, a small WebGL painter for what
  egui draws, and files fetched from and handed to the computer. `desktop.rs` is
  its counterpart, and `main.rs` picks one.
- `crates/io/src/web/` has the parts of `cpal` and `midir` this workspace uses, by
  the same names, on Web Audio and Web MIDI. The rest of `applause-io` does not
  know. The engine runs on a thread of ours and fills a ring in shared memory; the
  browser's audio thread (`web/worklet.js`) only copies out of it.
- `applause_hosts::apart` answers that there are no processes (`nowhere.rs`), and
  no plugin format is compiled in.
- `web/*.js` is what must run on the page's own thread. The program has another
  one (`PROXY_TO_PTHREAD`), because the page's may never wait.

Shared memory needs two headers GitHub Pages does not send. A service worker
(`web/isolate.js`) adds them, which is why the first visit loads the page twice.

The `web` profile has `panic = "abort"`: LLVM took over ten minutes on one
function of `applause-dsp` with unwinding on. So a panic that is caught
elsewhere (a damaged sound file, say) ends the page here, and what was
autosaved is offered when it starts again.

## Not built

- Protection from a plugin that means harm. One that runs in a process of its own
  (`applause_hosts::apart`, off until the user asks for it) cannot take the app
  with it when it crashes or hangs, but it has the same rights as the app.
- A client/server split. `applause-session` is where an IPC layer would sit,
  if one is ever wanted; for now every frontend runs it in-process.
- Windows and macOS.
