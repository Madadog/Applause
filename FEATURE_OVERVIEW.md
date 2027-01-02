# Applause — Feature Overview (UI-surface inventory)

**Applause** is a prototype DAW in Rust. This document is the inventory of what
the GUI (`crates/studio`) can do and **how you reach it**, so that a gap between
"the engine can" and "a person can" is visible rather than assumed. The last
section lists the known gaps.

### Legend

- **[GUI]** — a dedicated on-screen control: a button, a fader, a lane, a drag
  handle, a right-click row.
- **[Menu]** — a registered action, so it is in **the menu bar, the palette
  (Ctrl+P) and the keymap** — but has no dedicated control. The menu bar is
  generated from the registry itself (`command_bar::MENUS` files by category),
  so *every* action is one menu away; this tag means "no widget", not "hidden".
  What is greyed out says what it wants first ("Select an audio clip"), in a
  menu when the mouse rests on it and in the palette when it is the one in
  front. Escape or a click anywhere else closes the palette and whatever a verb
  asks (a tempo, a name).
- **[Headless]** — the model or session can do it and **nothing is registered**:
  no widget, no action, no menu row.

Tags describe the *primary authoring surface*. A value you can only set by
typing a number into a prompt is [Menu] even though the result is drawn.

---

## Transport & timing

- Play / stop / return to start — **[GUI]** transport-bar buttons (Space, Home).
  With no audio device open the song stands still, and the line at the foot says so and
  where to choose one.
- Record — **[GUI]** the red **⏺ Record** button on the transport bar (or `R`), filled
  while it is on; what a pass makes and the count-in are beside it. If no track is
  armed it arms the selected one, or the only one there is, and says so; switching it
  off disarms that one again. The line at the foot says what will record, to press Play
  while the song stands still, or that no track is armed.
  **Stop switches it off again**, so that the next Play is to listen and not to record
  over what was just recorded; the track stays armed. *Keep On After a Take*, in a
  right-click on the button, leaves it on (`transport.keep-record-on`, also
  **[Menu]** Recording and Preferences). What was recorded is then what is
  selected, and the line at the foot says it: *Recorded 8 notes on Keys*.
- What recording over something makes — **[GUI]** the readout beside ⏺, lit when
  it is not **Takes**; its menu has the three answers, `alt+r` goes round them,
  and so do **[Menu]** Settings and the Preferences window. Kept with the project
  on this machine. See *Takes, layers or replace* under Clips & the timeline.
- Playhead position — **[GUI]** click or drag the ruler; the bar|beat|tick clock
  is a button that opens "Go to bar…". Home goes to the start and End to the
  end of the last clip (**[Menu]** "Go to End").
- Tempo — **[GUI]** live BPM readout in the bar: drag it up or down to change
  the tempo in force at the playhead (the whole song's, when it has one tempo;
  the meter is kept), a whole bpm at a time or with Shift a tenth, or click it
  to type one. A drag is one undo step, and Escape during it puts the old tempo
  back. Not while a take is being recorded, which is filed by the tempo it was
  begun at; typing one still works then.
  - The song goes on from the same place in the music, whether it plays or
    stands still, and an audio clip that is sounding goes over from where it was
    to where it is without a click.
  - **Recordings last as long as they did**: a clip begins at the beat it did and ends
    where the sound in it ended, so a faster tempo takes nothing off a stem's end, and a
    slower one leaves no empty rest. The pieces of a recording that was cut go along with
    the first, still without a gap. Up to the next clip is as long as it gets, and clips
    that touch or overlap stay as many beats long as they are: a row of loops stays one.
  - A tempo is about every note, so the whole song is prepared again for each.
    The number follows the hand at once and the song as often as takes about a
    quarter of the time: many times a second, or in a song of a quarter of a
    million notes a few.
- **Tap Tempo** — **[Menu]** Transport ▸ Tempo, **Shift+T**, or **[GUI]** the
  *Tap* button beside the tempo where the bar has room for it: tap in time with
  the music. From the second tap on it sets the tempo at the playhead, in whole
  bpm, surer with every tap; a pause or a clearly different speed begins again.
  All the taps are one undo step.
- Tempo map — **[GUI]** the **tempo lane** under the ruler: a chip per change
  reading its tempo, and its meter where that changes. Double-click the lane to
  type a tempo change there; right-click it to add a tempo or a time-signature
  change (near the line of a bar it is for that bar, otherwise on the grid; the field says
  where); drag a chip sideways to move it, or up or down to change its tempo
  (one undo entry each); double-click a chip or use its menu to retype it or
  remove it. The value is typed where it goes, never at the playhead, so it can
  be done while the transport rolls. The first change is the map's start: its
  tempo can be changed, but it cannot be moved. View ▸ Show Tempo
  Lane puts it away. Also **[Menu]** "Add Tempo Change at Playhead…", "Add
  Time Signature Change at Playhead…" and "Remove Nearest Tempo Change".
- Gradual tempo changes — **[GUI]** right-click a chip on the tempo lane, or the
  lane anywhere after it, ▸ *Gradual Change to the Next Tempo*, and the lane has
  a slope from the one to the other, up where it gets faster. Or type one whole:
  *Add Gradual Tempo Change Here…* takes `120 -> 140 over 4 bars` (or `140 over 6
  beats`, from the tempo there is), puts a change at either end, and takes the
  place of the tempos between them; meters that change on the way still do. Both
  also **[Menu]**, under Transport ▸ Tempo, at the playhead.
  - The tempo goes evenly in **beats**, as in most programs: half way through the
    bars between 120 and 140 it is 130. It is played in steps of a 64th note,
    each beginning where the formula has it, so a long one does not drift. The
    metronome, notes, lanes, loops, and the tempo that plugins are told all go by
    those steps.
  - **Audio clips keep their own speed**, as through any change of tempo. An echo
    in time with the song goes over from one length to the next in small fades. A
    loop in the looper is made as long as each lap, at one speed for the whole
    lap.
  - In a gradual change the number in the transport bar reads the tempo at the
    playhead; dragging or typing it changes the one it comes from.
  - Time put into one holds the tempo and goes on after it; time taken out of one
    leaves it going evenly over what is left.
  - An older version opens a song with one, and plays the first tempo until the
    second begins; saved from there it is a sudden change.
- Timeline — **[GUI]** even in **beats** or even in **seconds**: the button
  before the ruler says which and changes it, as does Transport ▸ Tempo ▸
  Timeline Even in Seconds and a right-click on the ruler; it is remembered. Even in beats, every bar of a
  meter is as wide as the next and a recording is drawn wider where the tempo is
  slower. Even in seconds, a recording keeps its width and the bars change
  theirs, also while the tempo is being dragged. A song of one tempo looks the
  same in both. The piano roll follows where it shares the arrangement's
  timeline, under it or in a track's row, and so do the lanes, the ruler and the
  strip of the whole song; a roll with a timeline of its own, and the score,
  stay even in beats.
- Bars — follow the meter, not the tempo: a tempo change part-way through a bar
  leaves the bars (and the metronome's accent) where they were, a meter change
  part-way through one cuts it short, and bars are numbered on through both.
- Time signature — **[GUI]** readout in the bar; click to set the meter in
  force at the playhead.
- **Two grids** — **[GUI]** the timeline has one (clips, markers, the loop, tempo,
  automation, the nudge of the playhead) and the notes have one: where a note
  lands when it is drawn, moved, resized, typed or nudged in any of the rolls, the
  drum roll or a sheet, and what `q` and *Quantize as recorded* round to. *Grid
  1/16* on the transport bar is the timeline's. *Note grid 1/16* at the left of
  the roll's strip is the notes', and is on the transport bar as well while the
  notes on screen have no strip (in a track's row, in a small roll, as a sheet).
  Each is drawn as soft lines under the bars and beats where it acts, **fading
  out** as they get too close together to aim at.
  - **Sizes** — 4 bars, 2 bars, 1 bar, 1/2 and on down to **1/128**; those under a
    bar also in triplets and dotted. The button opens them all as one table, a
    click a size, and a size chosen turns the grid on. Under the table are *Off*,
    *Follows the zoom*, *Same in the timeline and the notes*, *Drags land on a
    line*, what puts things on this grid now, and *Other…* for a size to be typed
    (`1/8t`, `1/4.`, a number of ticks).
  - **G finds all of it** — `g` finer, `shift+g` (or `alt+g`) coarser, `ctrl+g` on
    and off, `t` triplets, `d` dotted: the notes' while the roll has the keyboard,
    and otherwise the timeline's. Whichever is pressed, a small panel comes up for
    a moment over the top edge of what is edited, with every size in a row, the
    one chosen lit, and beside each thing its key. It can be clicked while it is
    there, and stays while the pointer is on it. The sizes stop at either end.
  - **Follows the zoom** — as fine as can still be aimed at, and the button says
    what that is: *Auto 1/16*. Each grid looks to its own view. What is recorded
    goes by the size that was chosen before.
  - **Same in the timeline and the notes** — makes one of the two: a size chosen
    for either is chosen for both. Off in a new project.
  - All of it is saved with the project, and one from before opens with its two
    sizes as they were. **[Menu]** Edit ▸ Grids has every one of these.
  `q` in the arrangement puts the selected clips on the timeline's grid, and if they
  are on it already, the notes in them on the note grid. With no note selected,
  *Quantize Notes*, *Transpose*, *Set Velocity*, *Louder* and *Softer*, *Legato*,
  *Remove Overlaps* and *Humanize* are for every note of the selected clips.
- Loop — **[GUI]** 🔁 toggle, a bar along the bottom of the ruler with two ends
  to drag, and alt-drag anywhere on the ruler to draw a region, which says where it is
  beside the hand. Loops and punches catch on the line of a bar that is a few points away,
  however fine the grid (Alt lets go of an end). Right-click the
  toggle for **automatic loop region**, where it follows the selection until a
  hand moves it. Toggling off and on returns to the region you had. The engine
  wraps the transport on it, sample-accurately, also when the tempo is changed
  just before its end, and each pass round it is a take, a layer or a
  replacement, as the readout beside ⏺ says.
- The ruler's own menu — **[GUI]** right-click the ruler (not a marker, which
  has its own): Timeline Even in Seconds, Follow the Playhead, Show on the
  Timeline ▸ (the same ticks as the toolbar's *Show*), Play from Here, Add Marker
  Here…, Add Tempo Change Here…, Add Time Signature Here…, and the loop — "Loop a Bar
  from Here" when there is none, "Loop Starts Here" / "Loop Ends Here" /
  "Clear Loop" when there is. The point is the one clicked, snapped as a drag
  would be.
- **Settings where the thing is** — **[GUI]** a right-click on most things that have
  a setting of their own holds it, besides where it is in the menus and Preferences:
  - the **names at the left** of the ruler and of the lanes under it: what the
    timeline shows; on the tempo, chord and section lanes also *Hide* that lane.
  - **⏮** and **▶**: what the playhead does on stop, and following it. **Record**: what
    recording over something makes, the count-in, punching, hearing the inputs.
  - the **clock**: go to a bar, the start or the end. The **tempo** and the **time
    signature**: change it at the playhead, show its lane. **Click**: how loud, and the
    count-in. The **audio device** at the right: device, inputs, tuner.
  - in the piano roll the **keys**: which rows, highlighting, the song's chords,
    the computer keyboard, the scale; **Fit**: how much it shows at least;
    the **velocities**: what is shown there, how several move at once.
  - the **mixer beside its strips**: rough levels, scenes, the other mix, its own window.
  - the **empty space under the tracks**: new tracks, whether they get a random
    colour, what the timeline shows. Whether they do is in a track's *Colour* too.
  - a **project's tab**: whether projects open in new tabs.
  - the **first line of a plugin's window**: parameters in columns, the keyboard, the
    strip over plugins that have a window of their own.
- What the playhead does on stop — **[GUI]** right-click ⏮ or ▶, or the
  Preferences window: stay put / return to where play began (the default) /
  return to the start.
- Metronome — **[GUI]** 🎵 toggle (`k`). A click on every beat of the meter in
  force, accented on the bar, following tempo and meter changes; heard, never
  in a bounce. Right-click it for **how loud**, which goes for the count-in too;
  also in the Preferences window, and **[Menu]** Settings ▸ Set Metronome Level….
- Follow playhead — **[GUI]** ⇥ toggle.
- **The transport bar's groups** — **[GUI]** from the left: going and recording;
  where the song is, its tempo and meter; what is heard besides it (Loop, Click); the
  timeline (Grid, Follow, **Knife**, **Show**); Panic; and at the right the load
  ("DSP") and the device. What is switched on is filled, what is off has an empty frame,
  and ▾ is a menu. Hovering says the key.
- **What the timeline shows** — **[GUI]** *Show ▾* on the transport bar ticks the
  sections, the tempo, the chords and key, the whole song along the foot, the
  selected track's takes and automation, notes edited in place, and a ruler even
  in seconds. It stays open for several. There while a timeline is on screen; the same
  switches are in the View menu.
- Count-in — **[GUI]** a "Count-in" readout beside Record on the transport bar, lit when it
  is on, whose menu sets off / 1 / 2 / 4 bars or any number; also **[Menu]**
  "Cycle Count-In" / "Set Count-In (bars)…". A recording pass clicks that
  many bars at the tempo and meter at the playhead, then rolls; the status
  line says "counting in…" meanwhile.
- Quantize as recorded — **[GUI]** the last row of the Count-in menu, off until it
  is chosen: notes go on the **note grid** as they are recorded (the row says its size), as
  long as they were played. One struck just before the loop comes round goes on
  its first beat. Also in the Preferences window and **[Menu]** Settings.
- MIDI panic (all notes off) — **[GUI]** a Panic button on the transport bar;
  also **[Menu]**. Every built-in instrument lets go of everything on the panic
  controllers a keyboard sends too (all notes off, 123; all sound off, 120), and
  on all notes off forgets a sustain pedal whose release will never come. Stop
  and a locate tell a hosted CLAP, VST3 or LV2 plugin to lift its pedal as well,
  and send an end for each time a key was struck and not let go, not one for
  each key.
- Markers — **[GUI]** each begins a section, in the lane under the ruler (below),
  with a line on the ruler. Click one to select it and go there; right-click for
  rename / move-to-playhead / remove. Add and next / previous — **[Menu]**
  Transport ▸ Sections and Markers. The verbs act on the selected marker, and on
  the one nearest the playhead when nothing is selected. With the sections put
  away the markers are chips on the ruler, dragged there.
- **Song sections** — **[GUI]** a lane under the ruler: a block from each marker to
  the next, with its name and a colour that all of that name have (*Verse 1* and
  *Verse 2* are one colour), the last to the end of the bar the song ends in.
  - **Drag a block to put that part of the song somewhere else**: a line down the
    tracks says between which two it will go. Everything in it goes along: clips
    on every track (cut where the sections meet), automation, markers, chords and
    keys set by hand, its tempo and its meter. The song stays as long as it was.
    **With Shift a copy goes there**, and what is after moves on. One undo step.
  - Drag the **left side** of a block to move only the marker. Double-click the
    first bar of a block to select its time and its clips, which Repeat Time, Delete Time
    and the rest then mean.
  - Its menu, also **[Menu]** Transport ▸ Sections and Markers: New Section Here…,
    Select, Loop, Duplicate, Move Earlier / Later, and Delete Section and Its Time.
    The verbs mean the selected marker's section, or the one the playhead is in.
    *Remove Only Its Name* leaves the music and its time, and the part before goes on.
  - Asked what a part is called, type a name or press one of the usual ones under the
    field: Intro, Verse, Pre-Chorus, Chorus, Bridge, Solo, Break, Drop, Outro, each in
    the colour it will have.
  - Double-click where there is no section, or further along in one, to begin one at the
    nearest bar line (Alt: just there). On what comes before the first section, it asks for
    a name for that. A marker after the end of the song is a small flag.
  - A tempo on its way to the next goes on to whatever then follows it.
  - **While the song plays** — **[GUI]** *While the Song Plays* in a section's menu, also in
    Transport ▸ Sections and Markers, for whoever plays along with a finished song:
    - *Go On to the Next Section* and *…the Section Before* (`section.go-next`,
      `section.go-previous`; Page Down and Page Up, which is what a pedal that turns pages
      presses), *…the Selected Section* and *…Section Number…* wait until the section that
      plays has ended and go on with that one on the sample. Pressed twice it is the one
      after the next. In a song that is stopped they only go there.
    - *Stay in This Section* (`section.stay`) goes round it until it is told to go on.
    - *Stop After This Section* (`section.stop-after`), with the playhead left where the next
      one begins: for a stop between the songs of a set.
    - *Leave a Section at the Next Bar* (`section.leave-at-bar`, kept with the song) for
      sooner than its end.
    - Beside the playhead in the lane it says what comes and in how many bars, and that
      section has a frame. Moving or stopping the song by hand ends it. A loop the song is in
      is left at its end.
  - **Make a Song of a Loop…** (`section.make-song`, in the same menu) — from some good
    bars to a whole song. The bars are the time selected, else the loop, else everything
    there is, out to whole bars. A window has the parts along the top and the tracks down
    the side, with a square for each track in each part: a press goes round plays, comes in
    half way and is silent, and drawn along it gives the others the same. A part has a name,
    a length in bars, what the drums do at its end, and a menu to copy, move or remove it.
    - At the end of a part the drums go on, stop for the last half bar, or play a **fill** in
      the last bar. The fills are those of the library loop the drums came from, or else of
      the one most like them, as loud as they are and a different one each time. Each is a
      clip of its own that *Edit Loop…* opens. Drums that are not one kit in notes (a
      recording, or a track for each drum) stop instead.
    - To begin from: *Pop Song*, *Verse and Hook*, *Club Track*, *Slow Build* and *AABA*.
      They go by what a track does (drums, bass, chords, more layers, lead, voice), which is
      read from its name and else from its notes. A recording whose name says nothing counts
      as one more layer.
    - The song takes the place of the bars it is made of, with their automation, chords, keys
      and tempo in every repeat; what came after them comes after it, and the markers in them
      give way to one for each part. The loop is taken away. One step to undo, and the
      window is then as it was left, to change something and make it again. Automation goes
      on where a track is silent, and nothing is varied between the repeats.
  - Transport ▸ Sections and Markers ▸ Show Song Sections puts the lane
    away; it is there again the next time the program starts.
- Locations — **[GUI]** View ▸ Locations: a window listing the loop (each end
  a button that goes there, and Clear), every marker in order (its position
  goes there and selects it; double-click the name to rename it; move to the
  playhead; remove; add), and every mixer scene (recall, rename in place,
  delete, save the mixer as a new one).
- Notepad — **[GUI]** File ▸ Words and Chords ▸ Notepad: plain text at the right of the arrangement,
  saved with the song: its words, who plays what, what is still to be done.
  - **+ Place** writes where the playhead is, as "bar 17" or "bar 17 beat 3". Any place
    written like that, typed or not, is shown in another colour, and a Ctrl-click on it
    goes there.
  - What is written under a place is lit while the song plays from there to the next, so
    the words can be sung from the screen. For that the place begins its line.
  - Typing that goes on without a pause of two seconds is one step of undo. No fonts, no
    pictures, and no words sung by themselves: the words on notes are their own.
- Lyrics Prompter — **[GUI]** the other page of the notepad's panel (File ▸ Words and Chords ▸ Lyrics Prompter,
  or **Prompter** in the panel's header): the words in large letters for whoever sings them.
  The line that is on is lit and stays a third of the way down while the others roll by;
  where nobody sings, it counts the bars until somebody does.
  - The words are the notepad's, under the names of the song's sections. A chorus that is
    written once comes each time it is sung. Words in a song without sections begin at its
    beginning.
  - The lines of a section share its time evenly until they are told when they begin: while
    the song plays (or is recorded over), press **This Line Now** or Shift+Enter as each one
    begins. The arrow shows which is next. It is written in the notepad as "bar 9 beat 3: "
    before the line, on the nearest beat, and can be changed there; what is said of a chorus
    goes for all of them.
  - A press on a line goes to where it begins. A− and A+ change the letters, the side of the
    panel how wide it is; both are remembered. Right-click ▸ Forget When the Lines Begin.
  - It is in the program's own window, not in one of its own for a second screen.
- **Chord Sheet** — **[GUI]** File ▸ Words and Chords ▸ Chord Sheet… (`project.chord-sheet`): the song on a page
  for the people who are to play it, in a window as it will be on paper. Each section of the
  song has its name, its bars in rows of four with the chords where they come, and its words.
  Bars that go round are written once between repeat signs, with how often.
  - The chords are those of the chord lane, heard or set by hand; a bar without one says
    N.C. The title is the project's name, and under it are the key, the tempo and the meter;
    another key or meter later on is said at the bar it begins in.
  - **Words** come from the notepad: what is under the name of a section on a line of its own
    (*Chorus* is for every chorus that has no words of its own), or under a place such as
    "bar 9". What stands above the first of those is left out.
  - **Capo** writes the chords to play with one at that fret, and **Numbers** the step of the
    key each chord is on (1, 4, 6m), counted from the keynote in minor keys too.
  - **Export PDF…** (also File ▸ Export Chord Sheet as PDF…, `project.export-chords-pdf`), on
    A4 or Letter as the score is, or **Copy as Text** for a message. Words are not set over
    the chords they fall on, and nothing can be changed on the page itself.
- Health — **[GUI]** DSP load always, xruns when nonzero, and what a recording
  lost (frames / MIDI events / whole takes) when nonzero, beside the device.

## Tracks & mixer

- Add MIDI / audio / bus track — **[GUI]** "+ Add track" under the last track
  header and a "+" at the end of the console, each opening the three kinds;
  also **[Menu]**. A project with no tracks says so in the canvas, with the
  four things to do next.
- Add drum track — **[GUI]** "Drum Track" in "+ Add track" and the console's "+";
  **[Menu]** Track ▸ Add Drum Track (`track.add-drums`): a MIDI track named
  "Drums" ("Drums 2"…) with a Drum Machine on it, selected, in one undo step.
- A MIDI track **goes by its sound until you name it**: choose *Finger Bass* for *MIDI 2*
  and that is its name, and another sound changes it again. A name that was typed
  stays. One undo takes back both.
- Copy whole tracks — **[GUI]** click a header (or a strip) and Ctrl+C / X / V:
  the instrument and inserts as they are set now, clips, lanes, colour, gain
  and pan. Routing between tracks copied together is kept; anything else goes
  to the master or is dropped. Pasted below the selected track, not armed. With
  clips selected too, Copy and Cut take whichever was clicked last; Delete and
  Duplicate take the clips.
- What plays a track, on its header — **[GUI]** under the name of a MIDI track
  is its **instrument**: click it to open its window, right-click it for what
  the mixer's own slot offers (replace, presets, bypass, freeze, remove…). One
  with no instrument says *+ instrument*, in the meter's amber, because it would
  otherwise look exactly like one that sounds; a click there picks one. An audio
  track has its **input** in the same place, with the same menu as the *in*
  button on its strip. Every track's right-click menu has **Instrument and
  Effects** (**Effects** on an audio track or a bus): each of its plugins, with
  the slot's menu, and *Add an Effect…*. So a track can be made to play what it
  should without the mixer. (A new MIDI track gets the built-in synth, or
  whatever Preferences ▸ "New MIDI tracks get" says — an empty slot is one of the
  choices.)
  The Strings and the Winds, which are many instruments each, go by the one they are here
  and in the mixer: `Grand Piano`, `Upright Bass`.
- Rename track — **[GUI]** double-click the name, in the header column or on a
  mixer strip: the field opens seeded with the current name and selected, so
  typing replaces it. Enter commits as one undo entry, Escape abandons. Also
  the track's right-click menu and **[Menu]**. Remove track — **[GUI]** the
  right-click menu; also **[Menu]**.
- **Save tracks for other songs** — **[GUI]** a track's right-click menu, *Save
  for Other Songs…*, or **[Menu]** "Save Tracks for Other Songs…": the selected
  tracks with their instruments, effects, faders, colours and what one sends to
  another, and nothing that is on their timelines. The recordings a sampler or a
  reverb plays go into the file. They are kept by name on this machine and
  listed under **+ Add track** ▸ *Saved*, where a click adds one under the
  selected track, as one undo step, and *Delete* throws one away. What a track
  was wired to that was not saved with it is left out: select its bus as well to
  bring that along.
- **Tracks from another project** — **[GUI]** **+ Add track** ▸ *From a File…*, or
  **[Menu]** "Add Tracks from a File…": every track of any project, with what is
  on it. The notes play at this song's tempo and the recordings as long as they
  did.
- Duplicate track — **[GUI]** the right-click menu, or Ctrl+D with tracks (not
  clips) selected; also **[Menu]** "Duplicate Tracks". The copy sits under its
  original with everything in it — plugins and their state, clips, notes,
  automation re-pointed at its own plugins, routing and sends — and is not
  armed. One undo entry.
- Move tracks — **[GUI]** drag a header up or down: a line says where it goes.
  Dragging a selected track takes every selected one along. In the mixer, drag a
  strip by its name, left or right. At an edge either view scrolls; Escape
  leaves everything where it was. Also the right-click menu's Move Up and Move
  Down, and **[Menu]**.
- Selecting tracks — **[GUI]** click a header or a strip; **Shift+click** selects
  every track up to it, from the last one clicked without Shift; **Ctrl+click**
  adds or takes out one; **Ctrl+Shift+click** adds a run to what is selected. Up
  and Down go to the next track while the arrangement has the keyboard, and with
  Shift they take it in as well. Also **[Menu]** Edit. What is done to one
  selected track — mute, colour, move, freeze, delete — is done to all of them.
- Gain — **[GUI]** per-strip fader, one undo entry per drag. The strip's meter
  stands beside it in the same well, with one scale for the two, in dB on the
  right, and the handle's line goes across the meter, so the gain is read
  against the level. Under it the gain in dB on the left and the highest peak on the right.
  Double-click for 0 dB; right-click for "Set Gain…" (typed, in the palette)
  and "Reset to 0 dB", above the controller binding. The master fader has the
  same menu.
- Pan — **[GUI]** per-strip pan slider. Double-click to centre; right-click
  for "Set Pan…" and "Centre".
- Stereo width — **[GUI]** the bar under the pan, from the middle out: 100% (as
  it came in) is half of it, nothing is mono, all of it is 200%, with twice the
  difference between the sides. Drag either half, out for
  wider and in for narrower: it moves by as far as the pointer does, and stops
  at mono and at 200%. Double-click for 100%;
  right-click to type one, for mono, to automate it or to learn a controller.
  On a track's header, which has the pan alone, Ctrl+drag the pan (Ctrl and a
  double-click for 100%); a line along its foot shows a width that is not 100%.
  It comes before the pan, so a mono track panned hard left keeps both sides.
  A sound with nothing between its sides has no width to change. Scenes keep
  it; the master has none. Also **[Menu]** "Set Track Width…".
- Shelf EQ — **[GUI]** a small curve under every strip's processor box, the
  master's too, with a point for the lows and one for the highs. Drag a point
  sideways for its frequency (20 Hz to 2 kHz, and 500 Hz to 20 kHz; 150 Hz and
  6 kHz to begin with) and up and down for its gain (±12 dB); the left part of
  the curve takes the left point and the right part the right one, and Shift is
  fine. Double-click to put a point back; right-click to type, to automate
  (tracks) or to learn a controller, for the gain and under "Frequency" for
  that. First-order slopes, halfway to the gain at the frequency. It is the end of the chain: after every effect, before
  the sends, pre-fader ones too, the pan and the fader. A frozen track keeps
  it live. Scenes keep it. Flat, it costs nothing and changes nothing. Also
  **[Menu]** Mixer, "Set Low Shelf…", "Set Low Shelf
  Frequency…" and the same for the high one.
- Mute / solo / arm — **[GUI]** per-strip M / S / R buttons (and on the track
  header in the arrangement), plus `m` / `s` / `r` once a strip has been
  clicked. A bus has no **R**: nothing can be recorded onto one, so nothing
  offers to (to record what a bus puts out, give an audio track *Record the
  output of* it — see Recording & input). Every abbreviated control (M, S, R, A, T, Ø, pre/post, AUD/BUS/MIDI,
  LUFS, an automation lane's R/T/L/W, the roll's "vel", Q) says on hover what
  it is in full and, in a few words, what it does — one table,
  `studio::abbrev`, so the header's M and the strip's M say the same.
- Exclusive solo — **[GUI]** Ctrl+click an S button, on a header or a strip:
  that track soloed and every other not. Also **[Menu]** "Solo Only Selected
  Tracks".
- Solo isolate — **[Menu]**.
- Input trim and polarity — **[GUI]** the input row above the processor box:
  a trim bar centred on 0 dB (±24 dB; drag, one undo entry; double-click
  resets) and a **Ø** chip. Also **[Menu]**.
- VCA assign/clear, pan law, solo mode — **[Menu]**.
- **Groups of tracks** — **[GUI]** right-click a track ▸ Group, or **[Menu]** Track ▸
  Group: *Group Tracks* gives the selected tracks a bus of their own, right above them, in
  one undo step. They play into it and it plays to where they did, as loud as before
  (its input trim makes up what the pan law takes off). A group can be in a group. It is
  called *Drums*, *Bass*, *Guitars*, *Keys* or *Vocals* if the names of its tracks all say so.
  *Ungroup Tracks* takes the bus away again, with its effects and lanes.
  - **Folding** — the small triangle on a bus's row or strip, where other tracks have
    their **R**, folds the tracks that play into it away, in the arrangement and the
    mixer alike. It works on any bus tracks play into, however it was made, and from
    one of its tracks too (*Fold Group*). A folded bus says how many are in
    it ("BUS +4") and shows where their clips are, a line of bars for each. A rubber
    band over its row picks out what is in the group. It is dragged up and down with
    its tracks, and the next and previous track are the next ones to be seen.
  - Which are folded is saved with the project. Folding is not an undo step.
  - A track that plays into a bus has a thin line in the bus's colour at its left
    edge.
- Route to Master / a bus — **[GUI]** the "to …" button at the foot of every
  strip, whose menu lists every destination and greys the ones that would
  loop; also the routing matrix and **[Menu]** "Set Route…".
- Metering — **[GUI]** a meter in each strip, beside its fader, one column per channel: a solid
  **RMS** body (300 ms, measured on the audio thread), the **peak** over it at
  half strength (instant attack, falls 26 dB/s) so a transient shows over a
  body that barely moves, a **held line** at the recent maximum (1.5 s, then
  falls), notches at 0/−6/−12/−24/−48 dB, and a **clip latch** across the top.
  Under it the **maximum peak** since reset in dBFS, red once over 0 — click
  to reset that strip, Ctrl+click for every strip. An **armed audio track meters its input instead**, in blue,
  one column for a mono input and two for a pair, even while stopped. The
  master has the same stereo meter with a narrow LUFS column beside it.
- Console zoom — **[GUI]** ctrl+wheel over the mixer scales the strips
  **horizontally**; the vertical extent comes from dragging the panel's top
  edge, and the fader takes whatever is left (the processor box sheds rows
  before the fader shrinks past the point of being usable).
- Plugins / level split — **[GUI]** drag the line under any strip's processor
  box down for more slots or up for a taller fader, every strip at once so the
  faders line up; double-click it to go back to fitting the longest chain.
- Effects on the master channel — **[GUI]** the master strip has the same
  processor box as every other strip: click "+ insert" for the picker, click a
  row for the plugin's window, the dot to bypass, right-click for the rest
  (duplicate, side-chain, presets, remove), drag to reorder. Drag an effect from
  a track to the master or back, with its automation and its controllers; Shift
  copies. Drop one on the strip from the sidebar. **New projects have none**: no
  limiter is put there for you. Everything goes through them, buses and sends
  included, before the master fader; the meters and the loudness are after both.
  The click, a preview, the monitor switches and pre- or after-fader listening do
  not go through them. A bounce does, as does a recording of the master's output;
  exported stems do not, so that they still add up to the mix before it.
- Side-chain on the master — **[GUI]** an effect there can be keyed by any track,
  as on a bus. The master cannot key anything.
- Picking the master channel — **[GUI]** click the name on its strip (or any
  effect in it). It is picked by itself, never together with tracks, and it is
  not a track: mute, solo, arm, delete, copy and colour have nothing to act on
  then. What works on it is what is about a chain: insert a plugin, duplicate,
  bypass, side-chain, automate, and Visualise the Selected Track's Chain. Its
  name has a menu with Insert Effect…, Automate… and See the Chain.
- The master fader is the same control as a track's: Shift for fine, typed value,
  reset, **Learn MIDI CC**.
- Row height — **[GUI]** ctrl+wheel over the track names; plain wheel scrolls.
  The roll's keyboard gutter does the same for pitch.
- Level, gain and pan on a track's header — **[GUI]** a meter is at the right of
  each header at the usual row height, per channel, with peak hold and a clip
  light; zoom the rows taller and a gain fader with its dB and a pan are over the
  switches. The fader and pan are the mixer's own (`strip`, `meter`): the same drag, Shift for
  fine, double-click to reset, right-click menu, one undo entry a drag, the same
  recording into a lane, and the same refusal where a lane has the value. Click
  a meter to reset its maximum, Ctrl+click for every one.
- Wider headers — **[GUI]** drag the right edge of the track names, or
  double-click it, and every row that has switches has all three beside its name
  at any height. The width is kept in the settings.
- Loudness (LUFS) — **[GUI]** read-only readout on the master strip; reset is
  **[Menu]**.
- **Rough levels** — **[GUI]** right-click the mixer beside its strips ▸ *Set Rough Levels*,
  **[Menu]** Mixer (`mixer.rough-levels`): listens to every track here and there through the
  song, and puts each fader where a mix can begin from. What a track does is read from its
  name and then from its notes: a voice in front, a lead a little behind it, the kit, the
  bass, one that plays chords, and any other layer lowest; backing vocals and the pieces of a kit
  have places of their own. All of it together is at about -18 LUFS, so the master has room.
  One step to undo.
  - A muted track is left, and one whose volume is automated, which is said. So is a track that
    is too quiet with its fader at the top.
  - How loud each kind is meant to be is a habit, not a rule (`edit/src/ops/rough.rs`). Buses
    stay where they are.
- **Two mixes, A and B** — **[GUI]** *Compare Two Mixes* in the Locations window, **[Menu]**
  Mixer ▸ Two Mixes ▸ *Hear the Other Mix (A/B)* (`scene.compare`). The mix as it is now
  is kept as A, and you go on as B; from then on the same verb, the two letters in that window or the
  letter at the foot of the master strip go from one to the other, while the song plays. Each
  has its own faders, pans, widths, shelves, mutes and send levels, its own effects with
  every setting, and its own master. *Keep This One* (`scene.compare-end`) lets go of the
  other. Both are saved with the song, and going over is a step that can be undone.
  - *As Loud as the Other* (`scene.compare-even`) listens to both, here and there through the
    song, and turns the master of the one that is heard up or down until they are equally
    loud, since the louder of two sounds better.
  - Nothing is lost on the way: an effect the other mix does not have is off there, and
    still on the strip with its settings and its automation. One that was deleted since is
    put back.
  - What is the same in both: instruments, clips, automation (a control with a lane goes by
    its lane), where tracks go, and tracks made since A was kept. Solo is not touched.
- Mixer scenes — **[GUI]** the Locations window: save, recall, rename, delete.
  Also **[Menu]**. A scene keeps what a mix is, as above, under a name. One saved before
  scenes had the effects in them brings back the faders, pans, mutes and sends only.
- Monitor / control-room mono, dim (−20 dB), cut — **[GUI]** three switches at
  the foot of the master strip; also **[Menu]**. On what reaches the speakers,
  the click included; a bounce is never affected.
- Reference songs — **[Menu]** *Add a Reference Song…*, which is in *+ Add track* too:
  a finished song to hold this one up to. It gets an audio track that is not in
  the song: it goes past the master channel and its effects, a solo leaves it
  alone, and no export, stem or length of the song has any of it.
  - **Ctrl+R**, the **ref** switch beside mono, dim and cut, or **[Menu]** *Hear the
    Reference, Not the Song* goes over to it and back while both play on, so it is the
    same bar of each. The top of the window says *reference* while it is on. The
    loudness readout goes on measuring the song, and the switch is off again when the
    program is opened.
  - What is louder sounds better, so it is made as loud as the song is when it is
    added, if any of the song has been played, and with **[Menu]** *Make the Reference as
    Loud as the Song* at any time. It goes by the loudness of what has been
    played since the readout was last reset, and sets the clips' own levels.
    Effects on the reference track are heard, but not counted.
  - **[Menu]** *Match the Tone of the Reference…* brings the balance of lows, middle and
    highs nearer to its own: both are listened to in eight places (all of a short one),
    and what lies between them, spread over about an octave and no more than 12 dB, becomes
    an ordinary EQ at the beginning of the master channel, to be looked at, changed or
    switched off. It asks how far of the way to go; half is a good start, as no two songs
    should be quite alike. Asked for again, it sets the same EQ anew, unless you moved its
    bands or changed how wide they are: then there is another.
  - Any audio track can be one: **[Menu]** *Use the Track as a Reference*, or the output
    button of its strip. Several are heard together, so mute those you do not want.
- Headphone mixes — **[Menu]** Mixer ▸ Outputs ▸ *Add a Headphone Mix*: what the singer
  hears, apart from what the speakers play, on outputs 3 and 4 of the sound card (the
  next one on 5 and 6, as far as 15 and 16). It is a bus that is not in the song, with a
  send before the fader from everything that goes to the master, as loud as it is just
  then. Turn a send up for more of that in the headphones, or put a reverb on the bus for
  the singer alone; the faders of those tracks change nothing there.
  - Tracks that go to a bus are in it by way of their bus, so as the bus has them. For one
    of them by itself, give it a send of its own.
  - *Make the Headphone Mix Like the Song* sets the sends to the faders again, and takes in
    tracks added since.
  - The click is in both. *Metronome in the Headphones Only* keeps it off the speakers, and
    so out of an open microphone. Mono, dim and cut are about the speakers alone.
  - Any track can go straight to other outputs, to play it through an amplifier, say: the
    output button of its strip ▸ *Straight to*, or **[Menu]** *Send the Track Straight to
    Outputs…*. Put back to the master or a bus, it is in the song again. No export or stem,
    nor the length of the song, has any of it.
  - The sound card is opened with as many outputs as the song asks for, except while
    something is recorded. If it has fewer, the line at the foot says so.
- Track colour — **[GUI]** right-click a header or a strip's name ▸ Colour:
  twelve named swatches, None, or Other… for any `#rrggbb`. Applies to the
  selection when the track is in it. The header wears it as a bar down its
  left edge, the strip as a band along its top, and the clips as their fill,
  waveforms lightened to match; a track with none keeps its kind's colours.
  Also **[Menu]** "Set Track Colour…" (a swatch name or `#rrggbb`) and "Clear
  Track Colour".
  **A new track gets a colour by itself**, however it is made (added, dropped,
  read from a MIDI file, put down by a loop): one of the swatches but grey, at
  random among those the song has fewest of. A duplicated or pasted track keeps
  the colour of its original, or none if that has none. Undo takes track and
  colour together. Off in Preferences: *New tracks get a random colour*.

## Routing

- Routing matrix — **[GUI]** the Routing button on the bar
  (`view.toggle-routing`): a grid of every track against every destination,
  showing the main output *and* every aux send, with cells greyed exactly where
  the model would refuse the edit (`Document::reaches` — the same test the
  commands use). A key above the grid says which mark is which, drawn with the
  cells' own paint. On a screen narrower than 800 points the window opens at four
  fifths of the screen's width rather than the 640 its key wants.
- Aux sends — **[GUI]** on the strip, a row per send under the processor box:
  a level bar naming the destination (drag, one undo entry; double-click for
  0 dB; right-click for pre/post, unity, remove) and a **pre/post** chip, then
  a "+ send" row whose menu adds one (destinations that would loop are
  greyed), or makes a **New Reverb**, **New Delay** or **New Bus** to send to: a bus
  with the effect on it, all wet, and a send of −12 dB from every selected track
  (also **[Menu]** Mixer ▸ Sends). The console gives every strip as many rows as the busiest needs,
  up to four, shedding them before chain rows when the panel is short; a
  strip with more says "+N more…" and opens the matrix. Also in the routing
  matrix (click a cell to add or remove, drag for the level) and **[Menu]** Mixer ▸ Sends:
  "Set Send Level…", "Remove Send", "Toggle Send Pre/Post-Fader".
- Sidechain source on a compressor / gate — **[Menu]**.

## The node graph

A window (**[GUI]** the Graph button on the bar, *Node Graph* in the menu of a
mixer strip or a track header, **[Menu]** Mixer; `view.toggle-graph`,
`graph.track`) that draws a channel, or the whole project, as boxes and wires. It
floats over the arrangement or pops out (`view.detach-graph`). It is a second view
of the mixer's processor boxes and of the routing, worked out from them each time:
nothing of it is saved, and what is changed in one is changed in the other.

- **A channel**, the master included, from left to right: its notes or recordings
  and what other channels send it, the effects for notes, the instrument, the
  effects, the shelves if they do anything, the fader, and where it goes. Each
  part of a **Split** is a line of its own in its colour, until they meet again. A
  split that is off has its parts dimmed and a wire passing them by. A side-chain
  hangs under the plugin it works. Sends before the fader leave before it.
  - **[GUI]** Click a plugin to open it, its dot to switch it off; right-click for
    the menu it has in the mixer. Drag it to any gap in the wires (Shift copies),
    also onto a strip in the mixer or from there. Click a gap, or the plus at the
    end of a chain, to add an effect there.
  - Click another channel's box to go to its graph.
- **The project**: every channel, buses to the right of what feeds them, the
  master last, with outputs, sends and their levels, and side-chains in the
  channels' colours. Wires on the way past a bus to the same place are drawn as
  one. Pointing at a channel brings out what goes to it and from it; click selects
  it, double-click opens its graph.
  - **[GUI]** Drag from the filled dot at the right of a channel to where its output
    is to go, and from the hollow one under it for a new send (at 0 dB).
  - Drag a wire that is there to another channel to move it: a send keeps its
    level, pre or post, its automation and its controllers. Let go over nothing, a
    send is removed and an output stays. Channels it cannot go to are dimmed, and
    say why. Right-click a wire for pre/post, unity and remove.
  - Drag a send's level on its wire up or down, double-click it for 0 dB.
- **[GUI]** Drag the ground or scroll to move, Ctrl+wheel zooms, *Fit* shows all.

Limits: where several wires go by together none of them can be taken hold of, only
before that; side-chains are set in a plugin's menu; a send that is moved loses its
automation in the track's other versions; boxes are laid out by themselves and
cannot be moved about; nothing can be dropped on it from the browser.

## The visualiser

A window (**[GUI]** the Visualiser button on the bar, **[Menu]** View >
Visualiser, `view.toggle-visualiser`) that answers two questions about a mix.
It floats over the arrangement or pops out into a window of its own
(`view.detach-visualiser`). Closed, nothing is listened to or kept.

- **Mix: what is this made of?** **[GUI]** Pick the master or any bus. Everything
  that feeds it is drawn as it arrives there: after its fader, its pan and its
  latency compensation, sends included, in its track's colour (a distinct quiet
  one if it has none). The list on the left names each with its level; click one
  to light it against the rest, again for all of them; double-click, or the
  triangle at the end of the row, opens its chain.
- **Chain: what is being done to this?** **[GUI]** A track laid out left to right,
  a card a stage: input, instrument, each insert, fader, each send, with the
  spectrum there drawn small, the level, and the change in dB on the stage
  before. Click a stage to see it (B) against the one before it (A); shift-click
  or right-click another to compare from there. **[Menu]** Mixer > Visualise the
  Selected Track's Chain (`visualiser.track`).
- The master's chain has a card for the sum of the mix, one for each of its
  effects, and one for the fader. *Mix* of the master is the sum before its
  effects, since that is what the tracks add up to.
- **Spectrum** — log frequency, dB, 20 Hz to 20 kHz. A mix is drawn as *Shares*
  (the area under the sum divided by who it is made of, smoothed to a sixth of
  an octave) or *Curves* (each at its own level). A strip underneath says who is
  loudest at each frequency. Averaging is fast, medium or slow; the tilt is flat,
  3 or 4.5 dB an octave; *Peaks* keeps a falling line of the maximum. A chain is
  drawn before and after, with the **difference in dB** underneath: an EQ's curve
  as it is acting on this sound. The plugin's own latency is taken out.
- **Waves** — a lane each, or overlaid, from 5 ms to 8 bars. *Bars* keeps the song
  still and draws along it, the last time round dimmed ahead of the playhead;
  *Scroll* has the newest at the right; *Trigger* starts on a rising zero
  crossing, so a tone stands still. Quiet pictures are drawn taller by a power of
  two, which is said in the corner. A chain has the gain of B over A under it as
  it moves, which is what a compressor is doing.
- **Spectrogram** of the sum, the lit track or the stage marked B, 11 seconds
  across. Pointed somewhere new it fills in what was already heard there.
- **Reading values** — pointing at any picture gives a crosshair and a line under
  it: frequency with its note and cents, dB, who is loudest there and by how
  much; bar, beat and seconds; or seconds ago.
- **Freeze** (`visualiser.freeze`) holds the picture; every view of it can still be
  looked at.
- **Render loop** / **Render song** (`visualiser.render`) works the picture out from
  a render instead of from playing: exact, averaged over all of it, and it needs
  no audio device. Again goes back to what is playing. Five minutes at most.
- **Sample** — **[GUI]** the Sample menu, **[Menu]** Mixer: the last 2 to 30 seconds at
  the point being looked at (`visualiser.sample`), or the loop rendered there
  (`visualiser.sample-loop`), onto a new audio track beside it, where it was in
  the song. One undo step. The track is **muted**, because what is on it is
  already in the mix. Or to a 32-bit float WAV (`visualiser.save`).

Limits:

- At most 64 points are listened to at once (`MAX_PROBES`); tracks past that are in
  the sum and not in the list's levels.
- If the window cannot keep up, whole blocks of sound are left out and the line
  under the picture says how many milliseconds. Playback is never held up.
- With many tracks the pictures take turns: the sum and the lit track are read
  every frame, the rest as time allows.
- Points are lined up with each other by the latency the engine has computed.
- How the window was being used (picture, averaging, tilt) is not saved.
- Sampling reaches back only as far as the point has been on screen.

## Clips & the timeline

- MIDI clips — **[GUI]** add (double-click an empty stretch of a MIDI track's
  row for **the bar that is under the pointer**, or as much of it as is free
  between clips; right-click it ▸ Add MIDI Clip Here begins right there, on the
  grid; also Clip ▸ "Add MIDI Clip"),
  move, resize by either side, select, rubber-band select, double-click to
  open the full roll.
- The sides of a clip — **[GUI]** both drag, and the notes or the sound stay
  where they are in the song while the side goes over them. The left side of a
  MIDI clip drops the notes it goes past, as Trim Clip Start does; the left
  side of an audio clip (the thin strip outside its gain slider) goes past where
  the recording begins, and it is silent until then. **A side dragged on a selected clip is dragged on every
  selected clip**, none of them to less than a grid step. One undo step.
- Selecting clips — **[GUI]** Ctrl+click adds or takes out one. **Shift+click**
  selects everything between the last one clicked and this one: every clip on the
  tracks from the one to the other that sounds in the time between them. On an
  empty stretch it selects the tracks. A rubber band with Shift held adds to
  what is selected.
- A stretch of time — **[GUI]** the rubber band also picks out the **time** it
  went over, its ends on the grid (Alt lets them go free; Shift draws out the
  stretch there was). It is tinted on the tracks it was dragged over and on the
  ruler, and says while it is drawn from which bar to which. Moving or nudging
  the clips picked out with it takes it along; picking a clip by itself, or
  clicking nothing, puts it away. Right-click inside it, or the ruler, for:
  - **Repeat Time** (`ctrl+shift+d`): the stretch is there twice, on every
    track, clips cut at its ends and automation with them, and all after it
    moves on. The second time is then selected, so again is a third time.
    Markers, tempo changes and chords set by hand are not said twice.
  - **Insert Silence**: that much empty time where it begins, on every track.
  - **Delete Time** (`ctrl+shift+delete`): it is cut out of every track, and
    what is after closes up.
  - **Delete Time on These Tracks** (`edit.delete-time-here`) closes up the tracks the
    stretch is on and no others, so that music under two voices stays as it is;
    **Clear It on These Tracks** (`edit.clear-time`) leaves the gap. The tempo and the
    markers stay.
  - Loop the Selection, Zoom to Selection, and **Split at the Selection's
    Ends**, which cuts the clips of the selected tracks there and leaves the
    pieces inside selected.

  With no stretch selected the first three mean the **loop**, and the ruler's
  menu says which bars that is. Each is one undo step, and also **[Menu]** Edit,
  with "Select the Loop's Time".
- **Range** — **[GUI]** the switch beside Knife, shift+`V` (`view.toggle-range`): while it
  is on, a drag picks out time wherever it begins, over clips too, and the clips are not
  picked. Then Delete empties that time on those tracks, Copy and Cut take what is in it,
  and right-click has all of the above. A click puts the playhead there. Alt is off the
  grid. Escape puts it away.
- A clip's own menu — **[GUI]** right-click a clip: Open in Piano Roll (MIDI),
  Split at Playhead, Glue Clips, Duplicate, Cut, Copy, Mute (or Unmute, on a muted clip:
  the row says what it will do), Rename…, Reverse, Set Gain…,
  Level (gain, Normalise…, Even Out Loudness, the volume line), Crossfade, Silence and Noise, Turn Into,
  Stretch and Resampling (audio), Delete. A clip outside the selection is selected first;
  inside it, the menu acts on the whole selection. Right-clicking an empty
  stretch of a track offers **Paste Here**, a paste at the playhead, all the
  track's clips selected, and a clip there (MIDI) or a file imported (audio).
  The menus on clips, stretches of time, markers and tracks say the key that
  does the same.
  Clips stack, MIDI and audio alike: where two overlap, the later one is on
  top and is the one heard, but for a crossfade (below). Every clip has a dark edge, so clips end to end
  read as separate things.
- Moving and resizing — **[GUI]** the clips themselves follow the drag (notes,
  waveform, name), with an outline left where they were; there is no ghost
  outline to read instead. A plate beside the pointer says where they are going
  and how far that is, or how long a clip now is. **Held at the side of the
  canvas, a clip, its side or a rubber band scrolls it**, faster the further out;
  so does whatever is dragged in the piano roll and the drum roll. Dragging up or down puts them on **another track
  of the same kind** — MIDI on MIDI, audio on audio, every selected clip the
  same number of rows. Over a track one of them cannot land on, they stay on
  their own rows. One undo step; the moved clips are re-created on their new
  track, so their ids change.
- Audio clips — **[GUI]** move, resize, select, and **drawn with their
  waveform** (peaks summarised when the audio arrives; the drawing follows the
  clip's read offset, stretch, pitch and reverse, and is as tall as the clip is loud:
  its gain, its volume line and its fades, also while they are dragged).
- **What a clip shows** — **[GUI]** its notes however short the row or narrow the
  clip, in the middle of it where they are of one or two pitches; a name on a
  darker strip of its own. Every other bar is a little lighter behind the tracks
  (every other four where the ruler counts in fours), and the grid ends with
  them.
- What is done to recordings — **[Menu]** Recording and **[GUI]** a clip's own
  menu, on every selected audio clip, one undo step each. Only settings of the
  clips change, never the recording:
  - **Make Variations…** (`clip.vary`, also for MIDI clips): more of a sound, each a little
    different, so that a step or a hit that is heard all the time does not sound like a
    machine. Recordings are up to two semitones higher or lower, and with that quicker or
    slower, and up to 3.5 dB softer; notes are struck a little harder or softer. Of several
    clips that make one sound each varies by itself too. They go one after another where
    nothing is on any track, and stay selected with the first, to be exported.
  - **Split into Voice, Drums, Bass and Other** (`clip.take-apart`, *Turn Into* in a right-click
    on the clip, and *Recording* in the Clip menu): a finished song is taken apart, for a remix,
    a karaoke version or a beat to play to. The parts go on four tracks under it, with its
    fader and effects, cut and stretched as the clips are; the recording stays, muted. Together
    they are the recording, to the sample. It goes on in the background, with a bar and a
    Cancel in a corner, and takes about a second for every twenty of the song.
    - Nothing in it was trained on music. A voice is what is in the middle and does not come
      round again, drums are what begins at once and is soon over, the bass is what is left at
      the bottom. So each part has a little of the others in it, a solo in the middle is heard
      as a voice, and of a song in mono the voice comes away less well. On two made-up songs
      with known parts the voice is 6 to 7 dB above everything that is wrong with it, the drums
      7 to 8, the bass 4 to 5 and the rest 4 to 6.
    - The parts go to another tempo together: *Match the Song's Tempo by Ear* listens to
      the drums first, and to the next track where no beat is heard.
  - **Normalise…** (`clip.normalise-selected`): each clip's gain is set so its
    highest peak is at the level typed, −1 dB unless told otherwise. What counts
    is what the clip plays, not the rest of its file.
  - **Even Out Loudness** (`clip.even-out-selected`): the clips are made as loud
    as one another to the ear (LUFS), and turned down together if one of them
    would clip. A clip that is silent is left alone.
  - **Shorten Pauses…** (`clip.shorten-pauses`): where nobody is heard on any of the
    selected clips for longer than the seconds typed, the pause becomes that long, on all
    of their tracks together and on no others. Select the voices of a conversation and not
    the music, which never pauses. What is a pause is told for each track by how loud its
    speech and its room are, and a pause at the beginning or the end is left.
  - **Crossfade** (`clip.crossfade-selected`): two clips that overlap go over
    from one to the other, both heard at equal power, both curves drawn. Clips
    that only meet are first drawn 25 ms over the edge each. It is two fades and
    nothing else: **wherever one clip's fade-out and the next one's fade-in both
    cover just the overlap, both are heard**, so it can be made by hand too, and
    dragging either fade away from the other's length takes it apart.
  - **A volume line inside each clip**: how loud the recording is from one moment to the
    next, before every effect of the track, so that a compressor is given an even voice.
    - **Drawn for you** — *Volume Line* inside Clip, and *Level* in a right-click on the clip:
      **Even Out Inside Clips…** (`clip.ride-levels`) listens to every
      phrase and draws a line that brings the soft ones up and the loud ones down, by 12 dB
      at the most. It asks how much of the way to go: 100 % makes all of it as loud, 70 %
      leaves some of the playing. Silence and breath between the phrases are not brought
      up. The selected clips of one track are listened to together.
    - **By hand** — *Volume lines of recordings, to draw them* under **Show** in the
      toolbar, or *Level* ▸ *Show Volume Lines, to Draw Them* in a right-click on the
      clip. Press on the line and drag to make a point, drag a point up, down or along
      between its neighbours, double-click it to remove it. A plate says how many decibels:
      a third of the way down is as recorded, the top is +12 dB and the bottom is silent.
      Without the switch a line that was drawn is still shown, and the clip is moved as ever.
    - The points belong to the recording and not to the song: they stay on their word when
      the clip is moved, cut, glued, stretched, reversed or its timing is changed. The
      pieces of one recording that have the same line are drawn on together.
    - **Clear Volume Lines** (`clip.clear-levels`) takes them away. Each is one undo step.
  - **Cut Out Silence…** (`clip.cut-silence-selected`): the clip is cut into the
    parts louder than the level typed (−45 dB unless told otherwise), each left
    where it was with a little room before and after. While it asks, what would go is dark on
    the clips and a line says how many clips are left; the slider, or Up and Down by a decibel,
    moves the level. What is left is selected, for Even Out Loudness or for its pitch.
- Recording an audio or MIDI take — **[GUI]** arm + record; the take folds into
  the project on stop. Record can be switched on and off as the song plays, and
  a track can be armed after it is on. The take is on the timeline **from the
  moment it begins**: a red clip that grows with the playhead, with its waveform
  or its notes in it and how long it has been going, on every armed track, round
  loops as well; the track's header is tinted red, and notes being recorded are
  red in the roll.
- Takes, layers or replace — **[GUI]** the readout beside ⏺ says what a pass
  becomes where there is something already, round a loop or not:
  - **Takes**: each is a take of its own and the last is heard; see Comping. A
    last pass round a loop that is broken off in its first half is kept as a take
    and not heard.
  - **Layers**: everything is kept and **sounds together**, for a chorale or a
    drum beat built up. **Notes go into the clip they are played over**, which
    grows to the next bar line if they go on past its end; with no clip there they
    make one, and every time round the loop adds to it. An audio clip has one
    recording, so sound goes on **a track of its own** under the armed one, a copy
    of it with its effects, fader and sends: *Voice*, *Voice 2*, *Voice 3*…. A
    layer's track that has room is used again. What has been sung or played is
    heard the next time round, from the first beat.
  - **Replace**: what was heard where the pass went is gone, and stashed takes
    stay. Notes go into the clip as with layers, and take the place of those from
    the first note played to the end of the last.

  Each pass is one step to undo, with the track it made. Where a punch, a take or
  the loop cuts a sound short it is faded over four milliseconds and does not
  click; two pieces that go on from one another are joined with nothing between.
- A first note a little early — a note played up to an eighth of a beat before
  the count-in is over, before a punch or before record is switched on is the
  first of what is recorded, and on its first beat. Round a loop the same goes for
  one still held as the loop comes round: it begins the next pass, and is not at
  the end of the one before as well.
- Recording delay — **[GUI]** in the Audio Device dialog. What you play to the
  song comes in a little after the song went out, so recordings are put that
  much earlier and line up with what you heard, round loops and with slow
  plugins in the way. *Auto* works it out from the sound card's buffers;
  *Measure* plays a short burst of noise and listens for it, through a cable
  from an output to an input or a microphone held to a speaker, and is the exact
  figure. Notes from a keyboard stay where you heard them, unless *Move notes as
  well* is on, which is for a keyboard you hear directly. The looper goes by the
  same settings.
- Comping — **[GUI]** a `×N` badge on a comped clip, and a **T** chip on the
  track header that shows its takes on rows of their own under the track, where
  they sit on the timeline, in the order they were recorded in and the one that
  is heard lit. **Drag along a take and that part of it is heard**, to the grid
  (Alt lets go of it): the others are cut there, and a take cut in pieces stays on
  its one row, so the best of several is put together a phrase at a time and can
  be read off the rows. Click a take, or a piece of one, to hear all of it; click its name
  at the left to hear that take wherever the track has one of it. Each is
  one undo step. Right-click to use or delete it. Also **[Menu]** Show Takes, and
  Take Next / Previous / Delete Stashed. Recording makes these with *Takes*
  beside ⏺.
- Copy / cut / paste / duplicate / delete / nudge — **[GUI]** keyboard, and
  **[Menu]**. A paste goes to the tracks the clips were copied from, or, when
  another track has been selected since, to that one and those under it. Pasted
  over a clip it lies on top and is what is heard there, and the status bar says
  so. Also **[Menu]** "Paste Clips at Bar…". **Shift+drag** copies the selected clips to where the drag ends
  instead of moving them. **Repeat…** (**[Menu]**) lays a number of copies of
  the selected clips or notes end to end after them. **Repeat to the End** —
  **[GUI]** right-click a clip (**[Menu]** `clip.repeat-to-end`): as many as go up to the
  next clip on its track, or where the song ends, the last one cut there.
- **Repeats pulled out of a clip** — **[GUI]** **Ctrl+drag the right side** of a
  clip and it is laid again and again up to where the drag ends, the last one cut
  there; the row is drawn as it grows and the plate says how many times. On a
  selected clip the whole selection repeats, MIDI and audio alike. One undo step.
- **Linked clips** — **[GUI]** MIDI clips that share their notes: what is
  written, moved or deleted in one is in all of them. **Ctrl+Shift+drag** a clip
  for a linked copy, on its own track or another MIDI track; Ctrl+Shift+drag its
  right side for linked repeats; or Duplicate as Linked (`alt+d`), also **[Menu]**
  Clip. A chain is drawn at the foot of each, and when one is selected the others
  have a line round them. Each keeps its own place, length, name and mute. Select
  Linked Clips picks them all; **Unlink** makes the selected ones their own again.
  Cutting a clip, trimming its start or bringing back a take unlinks that one,
  since its notes are then no longer the same. Recordings have no notes to share.
- Trim a clip's start or end to the playhead — **[Menu]** "Trim Clip Start /
  End to Playhead": a split and a remove, so the notes and an audio clip's
  read offset stay where they were.
- **The whole song in a strip** — **[GUI]** under the tracks: every clip of every
  track in its colour, the loop, the markers and the playhead, with a window over
  what is on screen. Drag the window to scroll, or either end of it to zoom; press
  anywhere else to go there; double-click to fit the song. View ▸ Show Song
  Overview puts it away, and it goes by itself where the arrangement is under 360
  points tall. Beside it, under the track names, are **−** and **+** to zoom and
  **Fit** for the whole song.
- Zoom to the selected stretch of time, or clips — **Z** in the arrangement, and
  **Shift+Z** for the whole song; also **[Menu]** View.
- Time zoom — **[GUI]** from one tick to hours, ctrl+wheel or a pinch, about the pointer, or **+** and
  **−** in the arrangement; with bar 1
  on screen and the pointer in the canvas's left quarter, bar 1 stays glued
  to the left edge instead. The same in the piano roll.
- Fade an audio clip in to the playhead, or out from it — **[Menu]** "Fade In
  to Playhead" / "Fade Out from Playhead".
- Insert / delete bars at the playhead — **[Menu]** Edit ▸ "Insert Bars at
  Playhead…" / "Delete Bars at Playhead…", from the bar line the playhead is
  in. Clips straddling a cut are split there; clips, automation, markers,
  tempo and meter changes, the loop and the punch after it move; a deleted stretch's
  contents go, and the tempo in force at its end stays. Stashed takes stay put.
- Put the selected clips on the grid — **[GUI]** `q`, as it does notes in the roll;
  also **[Menu]** and in the timeline's grid menu.
- Select all clips on a track or after the playhead, play from the selection,
  nudge the playhead a grid step (`,` / `.`) — **[Menu]**. Ctrl+D also duplicates
  selected automation points.
- Split at the playhead — **[GUI]** `B`, and the **knife** — **[GUI]** shift+`B`
  hands you the tool: a cut line follows the pointer at the snapped tick, bright
  over a clip it would cut and dim where it would not, and a click splits it
  there. Escape puts it away.
- Mute / rename a clip — **[Menu]**; a muted clip is drawn dimmed **[GUI]**.
- **Glue Clips** (`clip.merge-selected`) — **[GUI]** `Ctrl+J`, or the clip's
  right-click menu; also **[Menu]**. The selected clips of each track become one
  with what is heard of them: a note under another clip does not come back, and a
  clip that lies between or over them is taken in, so the song sounds as it did.
  Muted notes and MIDI clips are in it, muted; a muted audio clip is left as it
  is. Pieces of one recording that follow on from each other become the clip they
  were cut from, and nothing is recorded; any other audio clips become a new
  recording, with their gains, fades and stretches played into it. One undo step.
  Clips that had takes behind them lose those.
- Move-to-playhead — **[Menu]**.
- **An audio clip's mix, on the clip** — **[GUI]**. **Fade handles** in the top
  corners, dragged from the fade's own endpoint, with the engine's equal-power
  curve drawn over the waveform; a **gain slider** in the left edge (−24…+6 dB,
  the number shown while it moves); and **ctrl-drag** anywhere on the body to
  **slip** the source under a window that does not move (Ctrl pressed or let go of
  half way changes which of the two the drag is). Each is one undo entry,
  and each still has its prompt for typing an exact number, in the *Recording* menu
  inside Clip.
- **Stretching a recording** — **[GUI]** an audio clip under the pointer has a
  small grip with a double arrow at its foot, one beside either end. Dragging it
  makes the sound longer or shorter: the waveform follows, the other end stays, and
  the end goes onto the grid (Alt lets it go free, Escape puts it back). A plate by
  the pointer says what it has come to: *2 bars, 138 % as long, pitch kept*. The
  ends themselves trim from top to foot, as ever. A clip too narrow or too low for
  all of that has no grips.
  - **100 % is found again** — a dashed line shows where the clip ends at its
    recording's own speed, and the end catches there. A double-click on a grip goes
    back to it.
  - **Several selected clips are stretched as one**, by the first one's left end or
    the last one's right: the gaps between them are longer in proportion, so a loop
    cut into pieces is still a loop. Pieces that read on from one another go on doing
    so.
  - **How far** — from a tenth of its own length to ten times it. At either the
    plate says so.
  - **What belongs to it goes along** — its fades are longer or shorter in
    proportion, its other takes are stretched with it, and it goes on playing the same
    piece of the recording, from either end and played backwards too.
  - **Its pitch is kept**, unless *Like Tape* was chosen last: slower is lower then,
    and faster is higher. The choice is for the clip it is made on and for those that
    have never been stretched, and is remembered on this machine. A clip that was
    stretched already keeps its way.
  - **A badge** — a stretched clip says so at its foot: *138 %, pitch kept*, *67 %,
    like tape*, *100 %, 3 semitones up*. Pressed, it opens what else can be done:
    *Keep the Pitch*, *Keep the Pitch and the Voice* or *Like Tape*; *Fit to 1, 2, 4 … Bars*, the three nearest, and
    *Fit to Bars…* for any number; *Match the Song's Tempo…*, which asks for the
    recording's own and has a guess ready, and needs no asking where the clip or its
    file is called something like "Break 98bpm"; the two by ear, below; *Back to Its
    Own Speed*; and *Set
    Length and Pitch…*, two numbers. The same is under *Stretch* in a right-click on
    any audio clip, and in **[Menu]** *Recording* inside Clip.
  - **By ear** — *Match the Song's Tempo by Ear* listens to the recording for its
    beat, stretches it to the song's tempo and moves it by less than a beat, so that
    its beats are where the song's are. *Set the Song's Tempo from It* goes the other
    way: the song gets the tempo that is heard, the recording is not touched and lasts
    as long as it did, and its first beat begins a bar. Every other recording of the song goes
    along, so that what was sung to it, or the other stems, stay together with it. What was heard is said
    underneath, and also how far off the beat the playing is if it is not even; a
    recording without a steady beat is left alone, and so is a song that changes its
    tempo under it. Half or twice a tempo is as true of a beat: a clip whose name says
    its tempo is believed, and otherwise it is what is nearest to the song's, or what
    people would tap. Several clips are one recording, so a loop that was cut up is
    listened to as a whole, and other takes go along. Four minutes take about a second. The song keeps one tempo:
    it does not follow a player who speeds up.
  - **While the song plays** — nothing is worked out while the hand is still dragging.
    When it lets go, a clip that keeps its pitch is listened to as a whole, which
    takes about a second for every eighty of stereo on four cores; that is done beside the song, the
    badge says *stretching…*, and until it is ready the clip is heard as it was. Clips
    that were stretched together are heard to change together, without a click.
  - Of a clip that keeps its pitch, what is struck stays as sharp as it was and lands
    where it should, chords stay steady, a voice does not go hollow, and stereo stays
    as wide. A brush or a soft note over a chord counts as struck too. Two things struck at
    nearly the same moment can end up a few milliseconds apart.
  - **The same singer, higher or lower** — with *Keep the Pitch* a sung vowel moves with
    the pitch, so that a voice sounds smaller or larger. *Keep the Pitch and the Voice*
    leaves it as it was. It works best on one voice by itself up to about 300 Hz; drums
    are left alone by it. At its own pitch a clip sounds the same either way.
  - *Set Stretch Algorithm…* takes `resample` (tape), `spectral` (what keeps the
    pitch), `voice` (that, and the voice) or `wsola`: from short slices laid over one another, rougher, and there for
    songs that have it.
- **The timing inside a recording** — **[GUI]** loose playing can be pulled onto the beat,
  all of it at once or a hit at a time. Nothing is cut: what lies between two hits is
  made a little longer or shorter, its pitch stays, and the recording itself is not
  touched. It works on recorded playing with clear hits, such as drums, guitar or
  piano; singing has few of them.
  - **All at once** — *Timing* in a right-click on an audio clip, and inside Clip:
    *Tighten to the Beats*, *to Eighths*, *to Eighth Triplets* or *to Sixteenths*.
    Every hit goes to the line it is nearest to; one that is about half way between two
    lines goes along with those around it. What was done is said underneath, with how
    far off the playing was. *Half as Tight* gives half of the looseness back, as often
    as you like, and *As It Was Played* all of it.
  - **By hand** — *Hits in recordings, to move them* under **Show** in the toolbar, or
    *Show the Hits, to Move Them* in the same menu, draws a line at every hit. Drag one:
    it goes onto the grid (Alt lets it go free, Escape puts it back), and the hits on
    either side stay where they are. A plate by the pointer says where it is now and how
    many milliseconds from where it was played. Lines with a handle are held in place; a
    double-click holds a hit where it is or lets go of it again, and a double-click
    between two of them makes a place to hold where no hit was heard.
  - **Several microphones at one playing** — the selected clips are listened to together
    and all get the same timing, so that they stay in step. So do the pieces of a
    recording that was cut up and still reads on.
  - A hit cannot be dragged past the one beside it. The new timing is worked out beside
    the song, as a stretch is, and the clip is heard as it was until it is ready.
- **A double lined up with the lead** — **[GUI]** right-click a double, a harmony or a
  second guitar ▸ *Timing* ▸ *Line Up With* ▸ the track it is to be together with. The two
  are listened to side by side and every syllable or note of the double is heard when the
  same one is in the lead. They need not be the same voice nor the same notes, only the
  same words or the same playing. The lead stays as it is; the pitch and the sound of the
  double do too, and *Half as Tight* gives back some of what was between them.
  - What is not found in both stays between its neighbours, and nothing is moved by more
    than 0.4 seconds: put the clip roughly in place first. Several doubles can be
    selected, and each is lined up by itself.
  - **[Menu]** Clip ▸ Timing ▸ Line Up with Another Track… asks for the name, and begins
    with the nearest track that has a recording at the same time.
  - Of a line sung twice by the built-in singer, the second time four semitones higher and 55
    ms off on average, every syllable came to within 45 ms and most to within 10. It has
    not been tried on real singers.
- **The groove of a part, put on another** — **[GUI]** how far off the grid a part is
  played, and how loud, at each place in the bar: a drummer's late backbeat, a shaker's
  push, the swing of a loop. Any recording with clear hits has one, and so has any MIDI
  clip; a bass can be made to sit with the drums it was not played to.
  - *Copy the Groove* and *Play It in the Copied Groove* are in a right-click on a clip
    (for audio under *Timing*) and in *Timing* inside Clip. Copying says how many hits
    there were and how far off they are. It is kept until another is copied, and
    from one song to the next while Applause is open.
  - It is one bar long, the average of all the bars that were copied, in eighths if that
    is what was played, swung or not, and otherwise in sixteenths. Where nothing was
    played in one beat it goes by the others.
  - **Notes** take all of its timing and half of its loudness, so that a part's own
    accents are still there; the piano roll has a panel with both by a slider
    (*Reshaping a phrase, live*, below). A chord stays as spread as it was, and notes
    between the lines of the groove go along with those around them.
  - **Recordings** take the timing, stretched between the hits as above, and *Half as
    Tight* and *As It Was Played* work on it. Their loudness stays. Clips of both kinds
    can be given it at once, as one undo step.
- **The pitch of a recorded voice, note by note** — what is sung is heard by listening, and
  any note of it can be put where it was meant. Its loudness, its words and the colour of
  the voice stay, and so does everything that is not near a note that was changed: that is
  the recording itself. The file is not touched. For one voice, or anything else that
  plays one note at a time.
  - **All at once** — *Correct the Pitch of a Voice*, under *Pitch* in a right-click on an
    audio clip and in *Recording* inside Clip: every note goes to the nearest one of the
    song's scale, or to the nearest key if the song has no scale. Slides and vibrato stay
    as they were, only higher or lower. *As It Was Sung* there takes all of it back.
  - **By hand** — double-click the clip, or select it with the piano roll open. Where the
    roll is there are now the notes that were heard, each with its pitch drawn through it
    as it really goes. Drag one up or down: it lands on a key (Alt lets it go between
    them, Escape puts it back), and an outline stays where it was sung. Click or drag a
    box to pick several, which then go together. The arrow keys move them by a semitone,
    with Shift by an octave and with Alt by ten cents; Delete puts them back. A
    double-click puts a note on the nearest key, and a second one puts it back.
  - The notes of the track's other clips are there too, paler, so a voice cut into many
    pieces is seen as one tune. Press on one to go over to its clip; the same press can
    go on as a drag.
  - Every stretch that has a pitch is a note to take hold of, down to a fiftieth of a
    second. One shorter than a tenth gets to where it is dragged within its own length.
  - **Steadier** beside the keys takes out as much of the wavering within a note as you
    like, for the picked notes or for all. With several clips selected and no
    note picked, it and the buttons beside it are for all of those clips; so is *Hold
    the Notes Steady…* in a right-click on the clips ▸ Pitch (**[Menu]** *Pitch of a Voice*, in Clip). *Cut in Two Here* in a right-click is for two
    notes that were heard as one.
  - The pieces of a recording that was cut up and still reads on are changed together, so
    a cut in a note is not heard. A clip that is played higher or lower shows its notes
    as it plays them. The new sound is made beside the song, only the phrase that was
    changed, and the clip is heard as it was until it is ready.
- **Write a recording as notes** — **[Menu]**, *Write as Notes* in a right-click on an
  audio clip, and in *Recording* inside Clip. The notes go on a new track under the
  recording, in a clip as long as it, where they were played and not on a grid; the
  recording stays.
  - **Melody** — one voice, or an instrument playing one note at a time, on a PolySynth.
    Slides, vibrato and breath are heard as part of the note, a note struck twice is
    two, and how hard each is played goes by how loud it is. A singer who is sharp or
    flat all along is put in tune, and told by how many cents. Two notes at once are
    not told apart, and bends are not written down.
  - **Drums** — bass drum, snare, closed and open hat, on the drum machine. Two at once
    are two notes, but a hat under a snare drum is not heard, and open hats are only
    told from closed ones where the recording has both. Of the drum machine's own kits
    about nine hits in ten are right; very distorted ones are not.
- Reverse — **[Menu]**, in *Recording* inside Clip and in a right-click on the clip.

  A clip played faster or slower as a tape is, a file at another rate than the
  session and a pitch that is moved keep everything up to 18 kHz as loud as it was
  recorded, and nothing that goes past too fast to be heard comes back down as
  another note.
- **How a recording is resampled** — **[GUI]** chosen from one list wherever it is chosen,
  each name with a few words on what it is like and what it costs:

  | | | at 10 and 18 kHz | loudest false tone at 10 kHz | work |
  |---|---|---|---|---|
  | Vintage | gritty, like an early sampler | −0.7, −2.5 dB | −12 dB | 6.9 ns |
  | Lo-fi | a little dirt, and a little dull | −1.5, −5 | −23 | 7.1 |
  | Dull | clean but soft on top; light work | −4, −16 | −73 | 7.1 |
  | Eco | clean and bright; light work | 0.1, −0.3 | −87 | 8.2 |
  | Good | cleaner; a little more work | 0, 0 | −105 | 9.2 |
  | Best | the cleanest; the most work | 0, 0 | −105 | 10.5 |

  (Read at 0.92 of its speed; the work is for a stereo sample. An octave up and more, Eco,
  Good and Best take up to two and a half times as much.)
  - For the project — Preferences ▸ This project ▸ *Resampling*, and **[Menu]** Settings ▸
    *Resampling*. Best is how every project was until now, and is what a new one has. It is
    saved with the song and can be undone.
  - For a clip — *Resampling* in a right-click on it, and **[Menu]** Clip ▸ *Recording*:
    *As the project*, or one of its own. The pieces of a clip that is cut keep it, and so do
    copies.
  - For an instrument — *quality*, in the sampler's window and in the SoundFont player's.
    It can be automated as any other control.
  - It is heard at once, while the song plays, and what is heard is what an export has. A
    recording at its own speed and pitch is copied as it is with every one of them. A clip
    that keeps its pitch is read so only where its pitch is moved as well, and is worked out
    again for it. A file at another rate than the session is always turned into the session's
    with a sum of 64 samples, once, when it is loaded, whatever is chosen.
- Import audio files — **[Menu]** File ▸ Import Audio Files…, through the file browser,
  where Ctrl or Shift chooses several and *Choose All* the whole folder. One goes onto
  the selected audio track at the playhead, as long as the file is, or onto a new track
  named after it when the selection is not one or there is a recording there already.
  Several go onto a new track each, all beginning at the playhead, as the parts of a
  song to be mixed do.
- Sound files that are read, wherever one is asked for (importing, the browser and
  its pictures, a clip, the sampler, an impulse response, a wavetable, *Take
  apart…*): **WAV** of any kind (8 to 64 bits, float, A-law, µ-law, ADPCM, and MP3
  in a WAV; also RF64, BW64 and W64, for files over 4 GB), **AIFF** and AIFC,
  **FLAC**, **CAF**, **MP3**, **OGG** (Vorbis), **Opus**, and **M4A** or MP4 with AAC
  or Apple Lossless in it. What a file is goes by what is in it, whatever it is
  called. The silence an encoder puts before and after the sound is taken off where
  the file says how much there is, so a loop is still a loop; an MP3 with no such
  note (some old encoders) begins about a fortieth of a second late. A project keeps
  the file as it is. Saving is still WAV.
  - Not read: HE-AAC (the kind of AAC for very low bit rates: it says so), AAC of
    more than two channels, copy-protected files, WMA, and MP1/MP2. A FLAC or Ogg
    of a very long recording is slower to jump about in than a WAV.
- A note sounding while the song is changed under it — its clip deleted, muted,
  cut short or moved, the tempo changed — ends where the playhead is, and one
  moved later is struck again where it now begins. A note the change does not
  touch goes on to its end. **[GUI]** by any edit made while playing.
- **Long songs** — an edit costs what it is about and not what the song is long:
  a fader, a note, a clip or a point being dragged is heard and drawn again with
  every move of the hand, and so is an undo. Only the track it is on is prepared
  for playing again, and of that only the notes, the recordings or the lane it
  touches. With 50 tracks of 300 bars (a quarter of a million notes), a step of a
  drag is 2 ms with the frame drawn after it, where a frame of a song that stands
  still is 1.5; an undo is 2 ms. What there is to go back to holds only what has
  been changed, so 256 steps back are not 256 songs in memory. A change of tempo
  is about every note, and does prepare them all. A song with two thousand
  changes of tempo is as quick to work in as one with none.

## Chords and key

- **Chord lane** — **[GUI]**, **[Menu]** View ▸ Show Chords and Key: under the
  tempo lane, a strip of keys and a strip of chords, worked out from the notes
  and kept up as they are edited. A name shrinks to its root and then goes as
  you zoom out. Hover for "Am7 in C major"; click a chord to go to it. The
  piano roll has the chords under its own ruler and names the key beside them.
  On by default; kept with this machine's settings. Left out where the
  arrangement is under 200 points tall (mixer and split pane both open on a
  small screen).
- **Correcting it** **[GUI]**: double-click a chord or a key to type another
  (`Am7`, `D/F#`, `none`; `D minor`, `Bb`), or right-click for this bar only, a
  key from this bar on, or Back to Automatic. Inside the loop, it is the loop
  that is set. What is set by hand has an outline, is saved with the project,
  undoes, and moves with its bars when bars are inserted or deleted. It changes
  nothing outside its own bars, except that the key is read with a corrected
  chord in place.
- **A whole progression** **[GUI]**: type several chords into that field, one to a bar
  from there on: `C Am F G`. Bar lines have some share a bar (`C | Am F | G`), `%` is the
  one before again, and numerals (`I vi IV V7`) are read in the song's key, or in C
  major if it has none yet. In the loop they go round until it is full.
- **Write as Notes** **[GUI]**: right-click the lane (**[Menu]** `harmony.write-chords`):
  the chords as a clip of held notes, each close to the one before, over its bass note.
  Of the loop if the playhead is in it, or else of the song; on the selected
  instrument's track if it is free there, or else on a new track.
- **Another key** **[GUI]**: right-click the lane, *Put the Song in Another Key…*
  (**[Menu]** `harmony.change-key`), and type a key (`D`, `F# minor`) or semitones (`2`,
  `-3`). Of the whole song, or of the time selected if some is; a section's right-click
  menu has *Another Key…* for that section (`section.change-key`). A key goes the short
  way, up or down. Notes, chords and keys written by hand go along, and recordings,
  which stay as long as they were. Drum kits stay, and samplers whose keys each play a
  piece (pads, chopped loops), and recordings with no pitch to be heard in their first
  minute, which are named when it is done. An audio track's right-click menu decides for
  its recordings instead (*In Another Key ▸ Always Goes Along* or *Stays as Recorded*). Of the whole song, built-in plugins
  that were told the key (Vocal Tune, the note effects, the voices of the Speech Synth)
  are told the new one; of a part they are not, nor are other plugins ever. A recording
  over the end of the part is cut there. Linked clips of which only some go along are
  linked no more to the rest. It is one undo. Takes that are not in use stay as they are.
- **From the keyboard** — **[Menu]** Edit ▸ Chords of the Song ▸ Set Chord..., Set Key...
  (the loop if the playhead is in it, else the playhead's bar; a key runs on to
  the next one set), Chords and Keys Back to Automatic, Use Selected Tracks in
  Chords and Key... (auto, always, never).
- **Which tracks are listened to** **[GUI]**: right-click a MIDI track >
  Harmony. Auto says what it decided and why: "ignored, it is named like
  drums", "used, its held note fits the other tracks". Drums are known by their
  instrument (a Drum Machine, a SoundFont's percussion bank), name or notes; a
  held single note counts only if it fits the others; chromatic runs do not
  count. Always Use and Never Use overrule it. A
  muted clip is left out, a muted track is not. A bass line or a chord part out of the
  library of loops that was given chords of its own to go over (in a song that had none)
  says those as well as its notes do, for as long as nobody has edited it: a piano that is
  put over a bass line plays the chords the bass line was made over. Notes you write yourself
  count for more.
- **For other features** **[Headless]**: `edit::harmony::of(&doc)` reads a
  document there and then; `Reader::settle` gives the app's cached reading,
  brought up to date. Ask it `.at(tick)`, `.chords_in(a, b)`, `.keys_in(a, b)`.

Limits: keys are major, minor, dorian and mixolydian (others can be set by
hand). Audio clips are not heard. A chord lasts at least a beat.

## Piano roll

One `Roll`, three placements — a full editor, a split pane under the
arrangement, or on the timeline under the track's own clips (`view.editor-*`,
`view.toggle-inline`).

- **Notes on the timeline** — **[GUI]** the **N** button of a MIDI track opens its
  notes right there, at the arrangement's own time; so do *Edit Notes Here* in a
  clip's right-click, *Show ▸ Its Notes* in the track's, and **[Menu]** View ▸ Edit
  Notes on the Timeline for the selected tracks. Any number of tracks can be open,
  and the others keep their height.
  - The clips stay above the notes as a row of names, to be moved, selected and
    cut as ever. **All the track's clips can be written in**; a press chooses
    the clip, and with it what the keyboard and a paste go to.
  - It has the keyboard (or the names of the drums), the tools, the grid and what else
    fits, the rest under *More*, and the velocities, or what else is shown there.
  - **Drag the bottom edge** for the height; a double-click is the usual one. The next
    to be opened is as tall, and it is remembered. It opens on the notes there are,
    scrolled into sight. The track's buttons stay where they were, so a second click on
    *N* shuts it. The wheel scrolls the notes, and the tracks once the
    notes are at their end.
  - A track with no clip yet can be written on all the same: the bar that is clicked in
    becomes its first clip, with the note in it, in one step. It opens where the track
    plays: all the main drums of a kit, low for a bass, and round middle C for what is
    not known. So does the full roll of an empty clip, and it follows another sound.
  - **The pencil writes right at a clip's start and right after its end**, so chords can
    be drawn bar after bar. A clip's sides are dragged in the row of its name above; in
    the full roll the pencil takes the start from outside it and the end from inside.
    What the pencil has just written gets no frame to stretch it by: take the cursor
    for that.

- **Double-click a MIDI clip** (or `e`) for the **full roll**, framed on the
  clip (at least the Fit preferences' bars and octaves). The full roll — and a
  popped-out one — has a **time zoom of its own**, so the arrangement keeps
  its zoom. `e` or Escape goes back to where it was opened from.
- The **split pane** (Ctrl+E, or Split at the foot of the window) is opened and
  closed by hand. It **follows the selection** while it is open — click another
  clip and it shows that one — shares the arrangement's time axis, and never
  zooms it. With nothing selected it goes on showing the notes it showed last;
  before there were any, or with a track selected, the clip nearest the playhead.
- **Selected MIDI clips on several tracks are several rolls**, one per track,
  stacked top to bottom, each with its own keyboard and pitch scroll, on one
  time axis. As many as fit at a useful height are shown, and the pane says
  how many more tracks there are; a roll too short for one loses its velocity
  lane. **Clips on the same track are one roll**: every selected one is
  edited there together — select, band, move, cut and paste across them; a
  press gives the keyboard to the clip pressed, so a paste lands there.
- **The track's other clips are ghosts** in the full roll and the split pane: a
  faint body, edges and notes. **Click one to open it** in place of the
  clips being edited (other tracks' rolls stay); Ctrl/Shift+click opens it
  beside them. Clicking a ghost note opens its clip with that note selected.
- **Notes are drawn only inside a clip being edited** (they may hang past its
  end, as before); a click outside one clears the selection instead.
- **A clip's sides drag in the canvas** — the resize cursor shows where: with the pen
  just outside the clip, so that the first note is written right at its start — and
  the clip follows live. Dragging the end in or out changes its length;
  dragging the start in drops the notes it uncovers (as Trim Clip Start
  does), and dragging it out leaves every note where it was in the song.
- **The strip** — **[GUI]** a row over the ruler of the full and split rolls
  (not in a roll under 150 points, and in a stack only on the top roll; on the
  timeline every track has its own): the tools, then in three groups what a new note is like (Note grid, Length,
  Hold to, Chords, Tuning, Type notes, Channel), what is done to the notes (Shape,
  Velocities, Hear), and what is seen of them (**Show**: Rows, Other tracks behind,
  Colour, Highlight), each described below, and at the right what is
  selected: one note in full, or "Cmaj7 · 4 notes". *Show* says on itself what is
  not as usual, as "Show · 4 behind". **In a roll too narrow for
  all of it the least wanted goes into a "More" menu**,
  so nothing is cut off. The pencil's length and the way a velocity drag moves
  several notes are on it too. Everything on it is this machine's setting, like the tools.
- **From one track's notes to another's** — **[GUI]** the name over the keyboard
  opens a menu of the tracks that have notes; **Page Down** and **Page Up** in the
  roll go to the next and the one before (`roll.next-track`,
  `roll.previous-track`); and Ctrl-click on a note drawn *behind* this track's
  goes to the track it is on. The roll opens that track's clips over the same
  bars, or the nearest it has.
- **Other tracks behind this one** — **[GUI]** the strip's *Show ▸ Other tracks behind* ticks
  the tracks (or all of them, or none) whose notes are drawn faint, in each
  track's colour, behind the notes being edited: the bass under the chords.
  They are a picture only — a press goes through them to whatever it would
  have done — and **O** turns all of them on and off (`roll.toggle-behind`).
  The choice is the project's while it is open.
- **Folded rows** — **[GUI]** the strip's *Show ▸ Rows*, or **F** to step through
  it (`roll.cycle-fold`): *Every note*, *The key's notes* (the rows of the
  scale chosen), or *Notes in use* (a row for each pitch this track's clips
  have, and those behind it). Folded, every row is named, a drag in pitch
  goes from row to row, and the notes left out are still played.
- **How hard a note is struck, on the note** — **[GUI]** Ctrl and drag a note up
  or down: its velocity goes with the hand, one step a point, and so does that of
  every other selected note, each from what it was. The number is said by the
  pointer, the notes' shade follows, and it is heard as the button comes up. One
  undo step. (Alone, a Ctrl-click still adds a note to what is selected or takes
  it out.)
- **Listening along the ruler** — **[GUI]** Shift and drag along the roll's ruler:
  the notes written under the pointer sound, chords and all, for as long as it is
  over them, as slowly as the hand goes. The playhead stays where it is.
- **A frame round several selected notes** — **[GUI]** two or more selected
  notes have a thin frame with a **handle on either side** and a **bar over
  the top**. Dragging a handle **stretches them in time**, starts and lengths
  in proportion, the other side staying where it is; dragging the bar moves
  them all. Both go by *Drags land on a line* in the grid's menu, and Alt goes free. One undo
  step. **Ctrl on the right handle repeats them instead**, over and over as far
  as the pointer, each time on a line of the grid; the last is cut short there,
  and the clip grows to hold them. (Notes ▸ stretch is the menu's way to the same.)
- **Mute and solo for one drum** — **[GUI]** *M* and *S* at the right of a lane's name
  in the drum roll, there when the pointer is on it and lit while they are on; also in
  its right-click menu and under Notes ▸ Drums (*Mute or Unmute Drum Lane…*, *Hear
  Only This Drum Lane…*, *Hear All Drum Lanes*). It is for the whole track, notes
  written later included, and for every track of a kit: what is silent is drawn faint,
  and left out of a bounce, a MIDI file and a `.dawproject`. S again brings all of them
  back, and M on another lane while one is alone adds that one. Pressing the name still
  sounds it, and so does playing it. An edit like any other: saved, and undone.
- **Muted notes** — **M** in the roll, or **[Menu]** Notes ▸ Mute / Unmute
  Notes (`note.toggle-mute`), mutes the selected notes: they are drawn hollow
  and are not played, not rendered and not written to a MIDI file, and are
  kept with the project. M again plays them. (M still drops a marker
  everywhere else.)
- **Notes played as one phrase** — **J** in the roll, *Shape ▾* on its strip, or
  **[Menu]** Notes ▸ Play as One Phrase (`note.phrase`), makes the selected notes
  of a clip one legato line for one voice; J again takes them apart. The first
  note is struck and each later one goes on from the last without a new attack,
  gliding if the instrument's glide is on. This is so whatever the instrument's
  own voicing: a polysynth in Poly plays a phrase over a chord that is held, and
  several phrases beside one another, each with a voice of its own.
  - A note of a phrase lasts until the next one begins: gaps between them are
    bridged and overlaps cut. For a rest, end the phrase and begin another.
  - Of notes that begin together the highest is played; the others are drawn
    hollow. The same note twice in a row is struck again.
  - A line in the roll joins each note to the one that goes on from it, and the
    note's description says where in a phrase it is. *Select the Whole Phrase*
    (`note.select-phrase`) selects the rest from one note.
  - Followed by PolySynth, FM, Wavetable, Spectral, Semi-Modular, Machinery,
    Retro, the sampler, the SoundFont player, Strings, Winds and Speech. The
    drum machine, the electric piano and the organ have nothing to slur and play
    the notes end to end, and so do harps, pianos and dulcimers in Strings and the
    machines of Machinery that are only struck. A plucked string that has all but
    died away is plucked again, and where the sampler has another sample for the
    next key, that one begins. Plugins that are not built in are sent notes that
    overlap by an instant, which is what a mono or legato patch of theirs slurs
    by.
  - Kept with the project; a copy is a phrase of its own, and so is each time
    round a loop. In a MIDI file the notes go out as long as they are played.
- **Tools** — **[GUI]** at the left of the strip (in the sidebar where there is
  no strip), or keys **1–6** while the roll has the keyboard, or **[Menu]**
  Notes ▸ In the Roll ▸ Piano Roll: Pencil / Cursor / Repeat / Knife / Draw Bends
  on Notes / Draw Modulation on Notes. The chosen tool's
  options are in the sidebar; the tool and its options are this machine's
  settings (an old "note click" preference becomes Pencil or Cursor). On a
  note every tool but the knife and the last two selects, moves and resizes it.
  - **Pencil** (default): a click adds a note. **Drag sets length** draws a
    note as long as the drag; **Fixed length** (Last note, Grid, 1/128 to a
    whole) puts the note down at the press and the drag carries it, in time
    and pitch. Ctrl+drag is a rubber band.
  - **Cursor**: a click selects, a drag on nothing is a rubber band, a
    double-click adds a note.
  - **Repeat**: a drag paints a run of notes end to end, each the chosen
    length (Last note, Grid, 1/128 to a whole), each at the pitch the pointer
    was on when it got there. One undo step.
  - **Knife**: hovering a note shows where it would cut; a click cuts it on
    the nearest grid line; a drag down a grid line cuts every note it crosses.
  - **Bend** and **Modulation** draw on the notes: see *Bends and modulation of
    one note* below. A drum roll has neither, and takes them for the Cursor.
- **A note is selected the moment it is pressed**, not when the button comes
  up or the hand moves; Shift or Ctrl+press adds it. Clicking an already
  selected note narrows the selection to it; Ctrl+click takes it out.
- **Ctrl+Shift+drag** on nothing is a rubber band that **flips** what it
  catches: unselected notes join the selection, selected ones leave it.
- Moving and resizing notes — the notes themselves follow the drag, with an
  outline where they were, rather than a ghost outline.

- Note add / delete / move / resize — **[GUI]**, with the tools above. A new
  note takes the **last length used** — drawn, resized, or picked up by
  clicking a note — unless the pencil has a fixed length. **Written after the
  clip's end, it makes the clip longer**, to the end of that bar or to the next
  clip; so does a hit in a drum roll. **Shift+drag**
  copies the selected notes, in pitch and time, instead of moving them.
  Right-click erases; a **right-drag erases** every note it crosses (one undo).
  With the Bend and Modulation tools it erases points of their lines, not notes.
- Velocity — dragging across the lane **paints a ramp** over every stalk the
  pointer crosses, however fast; on one stalk it sets that note. The stalk
  under the pointer says its velocity (0–127), and a drag says the one it is
  setting. **A selection masks the lane**: only selected notes' stalks change,
  and the rest are drawn faint. **Notes that start together have their
  stalks fanned out** side by side, lowest note first, so each one of a chord
  can be reached, and the readout names the note ("E4 · velocity 96"). The
  strip's *Vel* menu says what a drag does to a
  selection — **Together, by as much** (relative, the default; the readout
  says +n), **Together, to one value** (absolute), or **Each on its own**
  (the ramp, over the selected stalks only). Kept with this machine's
  settings, like the tools.
- The click that **opens a ghost clip** only opens it: it does not also draw a
  note there with the pencil.
- What a press will take is shown before it happens: the note under the
  pointer is outlined, and a ghost clip under it lights up and says a click
  edits it.
- A key to write in — **[GUI]** the scale button in the roll's gutter ("No
  scale", or "D minor"): a root, then major, minor, a mode, a pentatonic or
  blues. Rows outside the scale are shaded as black keys otherwise are, and
  the root's rows are marked. Saved with the project's preferences, never
  undone. Also **[Menu]** "Set Scale…" ("D minor", "F# dorian", "none").
- **Rows that follow the song** **[GUI]** (scale menu > Follow the Song)
  **[Menu]** (Notes > Scale: Follow the Song): rows are shaded by the chord and
  key sounding at that moment: the root, the other chord notes, then the scale,
  with notes outside the key darkest. Past the end of the music the last key
  carries on. Choosing one scale overrides it. Zoomed out, only the key is
  shown. On by default.
- **Highlighting off** — **[GUI]** the strip's *Show ▸ Highlight*, or the box at
  the top of the scale menu, or **[Menu]** Notes ▸ In the Roll
  (`roll.toggle-highlight`): the rows are a plain keyboard's, and no note is marked
  as outside the key. The scale stays chosen, for *Hold to* and *Rows*; choosing
  one from the menu turns the highlighting on again. This machine's setting.
- **The keyboard lights** as the track is played — **[GUI]** by the song, a
  keyboard plugged in or a preview, brighter for harder, as the one in the
  instrument's window does. A drum roll's lane names light too.
- **Keys that are not just notes are named** — **[GUI]** the key switches of the
  Strings and the Winds are coloured, on the keyboard and across the roll, with the
  way of playing each chooses; a note that presses one says it too, however short
  it is, and is not marked as out of key. Keys outside the instrument's range are
  darker. A Drum Machine's or a percussion bank's keys have the drums' names, and a
  CLAP plugin's whatever it calls its notes (asked when the roll opens on it).
  Names on the keys need rows of 7 points; pointing at a key gives it in full.
- **Accidentals** **[GUI]**: a note outside the key has a line along its foot,
  or only a short one at its end if it is an ornament (passing, neighbour,
  grace and so on). Hover a note for "F#, outside C major: a passing note".
- Reading a part — **[GUI]** velocity shades each note, a dark edge keeps
  notes end to end apart, a note wide enough shows its pitch name, and the
  pointer over a note says its pitch, position, length and velocity.
- A ruler over the notes — **[GUI]**, in the full and split placements: bar
  numbers, the playhead, the loop and the markers; click or drag to go
  somewhere. Along its bottom each clip's extent (the ghosts' faint), whose
  end drags to make the clip longer or shorter (one undo entry).
- The roll keeps the same pitches in view when its pane changes size — from
  the split pane to the full editor, or a resized window — rather than the
  same key height.
- Select every note of the same pitch as the selected ones — **[Menu]** "Select
  Notes of the Same Pitch". Split the selected notes at the playhead —
  **[Menu]** "Split Notes at Playhead".
- Duplicate notes — **[GUI]** Ctrl+D puts a copy right after the selection;
  with no notes picked it duplicates the clip being edited instead (Delete
  never reaches the clip from the roll). Ctrl+C / X / V copy, cut and paste;
  pasting goes at the playhead. Either one grows the clip, to the next bar line,
  when the notes would land past its end — where they would be neither drawn
  nor heard — in the same undo step.
- Velocity — **[GUI]** the lollipop lane under the grid. **Drag its top edge** to make it taller or shorter. Its menu (in
  the gutter beside it) switches it to **any of the track's automation lanes**
  — a CC, pitch bend, aftertouch, gain, pan, a plugin parameter — drawn and
  edited as in the arrangement, on the notes' time axis, or adds a lane for a
  MIDI message: the usual controllers (mod wheel, breath, foot, volume, pan,
  expression, sustain, resonance, brightness), pitch bend, aftertouch, a
  **program change**, or under *Every controller* any of 0 to 119 by name. The
  first row of that menu says which **MIDI channel** the new lane is for: every
  channel the track's notes are on, or one. *Release velocity* is a lane of
  stalks like velocity, for how fast each key comes up; a note says nothing of
  it until it is set. The five lane tools
  (pointer, pencil, line, steps, shape) are under that menu while the lane is
  a curve. Pressing in an automation lane hands the keyboard to the
  arrangement, whose points it is; the roll's clips stay selected.
  **Several lanes at once**: the **+** beside a lane's menu puts another under
  it (up to six), each with its own menu, height and tools; *Take This Lane
  Away* in the menu removes it. Picking what another lane shows swaps the two.
- **Bends and modulation of one note** — **[GUI]** drawn on the note itself,
  with the roll's **Bend** tool (key **5**) and **Modulation** tool (key **6**).
  - **Bend**: drag from a note and its pitch goes where the pointer goes: a line
    drawn to the row of D sounds D, also with some of the rows folded away. The
    readout says how far and which key. The line starts from the note and
    belongs to it. It comes to rest on a key when it is drawn within three
    pixels of one; **Shift** keeps it to whole keys, in steps; **Alt** leaves
    it exactly where it was drawn.
  - **Modulation**: drag from a note, up for more. The line is in the note's bar,
    which opens taller under the hand while it is drawn.
  - **Pressure**: the Modulation tool with *Line* on the strip set to *Pressure*
    draws how hard that one key is pressed (MIDI's polyphonic aftertouch), as a
    broken line in the bar. The built-in instruments that do something with
    aftertouch do it for that note alone; CLAP, VST3 and LV2 instruments are told
    of the key; a keyboard that sends it is recorded, and MIDI files carry it.
  - A stroke is kept as a few points. **Click** for a point on the
    line (on all the selected notes) and **drag a point** to move it;
    **right-click** it, or double-click it, to take it out. A **right-drag** takes
    out every point it passes, over or under, between the note and its line: one
    sweep along a wave takes all of it. Drawing over a line replaces the stretch drawn over: before it the
    line stays as it was, and after it it goes on to the next point there was,
    or stays where the stroke ended. **Alt-drag the line** between two points to
    curve it (it goes through the pointer half way along); Alt+double-click
    straightens it.
  - **Three ways to draw**, chosen on the strip under *Draw*, or by pressing the
    tool's key again:
    - *Freehand*: the line goes where the hand went.
    - *Slide*: one slide from the press to the release, on the lines of the grid
      and on a key (one of the key's or the chord's, if notes are held to those).
      Dragged backwards, the note comes from there. Either way it is two
      points, one where the drag began and one where it ended. *Ease* leaves and arrives
      gently. For modulation, a swell from one amount to another.
    - *Wave*: vibrato over the stretch dragged along, its crests on the
      line the hand draws (dashed meanwhile), so it can grow and die away; one wave to the length chosen; a whole number of them is fitted in
      and it ends where the line was. It goes along with a slow bend that is
      there already, and stops for a slide.
    **Alt** is off the grid and between the keys.
  - **Heard while it is drawn**: the note sounds, bent or modulated to where the
    pointer has got to, with the selected notes that begin with it; a wave is
    heard over and over at the speed it will play.
  - With **several notes selected**, drawing on one draws on all of them, so a
    chord bends as one.
  - **Clear Bends and Modulation** (`note.clear-bends`) — the strip's *Shape*
    menu, or **[Menu]** Notes — takes both off the selected notes.
  - Up to 24 semitones either way, joined by straight or curved lines. A line
    belongs to its note: it moves, copies, pastes, duplicates, stretches and glues
    with it, and a split note's second half bends on from where it was. Every tool shows it, the
    two that draw it with its points.
  - Bends are played by all the instruments here but the organ (one shaft turns
    all its notes); modulation by all but the organ, the electric pianos and the
    drums, each as its wheel does, mostly vibrato. **CLAP** instruments that take
    CLAP note events play both (`TUNING` and `BRIGHTNESS`), and **VST3** ones that
    say they know a note's tuning and brightness. Those two are not
    sent to MIDI-only CLAP plugins or LV2; pressure is.
  - **MIDI files carry them**, both ways: a track with such notes, or with notes tuned
    off their keys, is written with a channel for each note (MPE: bends over 48
    semitones, modulation as controller 74), which any instrument that knows MPE plays.
    Its notes' own channels are not in the file then, and a pedal is for all of them.
    Read in again they are bends and modulation on the notes, on one track; so is a
    file from another program that was played on such a keyboard.
    The song's own tuning is not written, only what is on the notes.
  - All three are recorded from a keyboard that plays them (*MPE*, under MIDI inputs).
- **Writing on notes** — **[GUI]** double-click a note with the Cursor to write
  on it: a syllable for a voice to sing, or a way of playing such as `mute`.
  Enter or a click elsewhere keeps it, **Tab** keeps it and goes on to the next
  note (Shift+Tab the one before), Escape leaves the note as it was. **[Menu]**
  Notes ▸ Writing on Notes ▸ Put Words to Notes… (`note.lyrics`) takes a whole
  line as it is spoken and shares its syllables out, from the selected note on
  or over the selected ones; done again, it begins with what is there. A line too
  long for what follows the one selected note goes on the clip from its first note, if
  nothing is sung there yet: the note written last is the selected one. The same
  menu writes one thing on every selected note (`note.write`), adds or removes
  one way of playing (`note.way`) and rubs it all out (`note.unwrite`). Beside
  the keyboard, under the tools, a track of the Speech Synth has a **Words…**
  button and a **Ways of singing** list, and one of Strings or Winds a **Ways of
  playing** list, with the ones its
  instrument has and a tick at each the selected notes have already. It shows
  on the note, or over it if it does not fit, and on the sheet. It moves, copies
  and saves with the note; instruments that read none of it play as they did.
  MIDI files carry it as lyrics, both ways.
- **MIDI channels** — **[GUI]** every note is on one of the 16; *Channel* on the strip
  says which, for the selected notes, or with none selected for those written
  next (pencil, repeat, typed notes, drum hits). Choosing one puts the selected
  notes on it and writes the next ones there too, until the program is closed. The
  menu counts the notes on each, selects those of one, and has *Colour notes by
  channel*. A note that is not on channel 1 has its number at its right end where
  there is room. **Show and hide**: the ticks beside the channels in that menu, or
  *Show ▸ MIDI channels*. Hidden notes play on, and nothing done to the selection
  or with Select All touches them; the button says how many channels are hidden.
  The channel that is written on is always shown, so hiding it writes on another
  one. *Show channel 3 alone* hides the rest. Kept for each track until the program
  is closed. **[Menu]** Notes: Put Notes on MIDI Channel… (`note.set-channel`),
  Select Notes on MIDI Channel… (`note.select-channel`) and on the Same MIDI Channel
  (`note.select-same-channel`).
  - **CLAP, VST3 and LV2** instruments are told each note's channel, so one with
    several parts plays each on its own. A lane of controllers, bend or
    aftertouch goes to every channel the track has notes on, or to the one it is
    for. The built-in instruments play all channels alike.
  - The same key can sound on two channels at once; gluing and trimming overlaps
    leave notes on different channels alone.
  - A keyboard's channel is played and recorded, in a take and in a loop.
  - MIDI files have it both ways. A file with a whole band in one track still comes
    in as a track for each channel, with the notes on the channels they were on.
    So do snippets.
- Keyboard gutter with octave labels — **[GUI]**. A key **sounds** while it is
  held, and sliding down the gutter is a glissando.
- **Note audition** — **[GUI]**. Pressing a note sounds it at its own velocity,
  dragging one sounds where it has got to, and drawing one sounds what
  was drawn — **the whole chord** when the pencil or the typing keys write
  one (up to nine notes). It plays the instrument of the track being edited, whatever is
  armed and wherever the transport is, and it is never recorded into a take or
  rendered into a bounce.
  - **Several selected notes moved together** sound their **first note, or first
    chord**, where it has got to, and never the lot. A chord may be **rolled**:
    notes belong to it while each is struck within an eighth of a second of the
    one before and all are still held, so a quick run is its first note alone.
    The arrow keys, and anything else that moves the selected notes, are heard the
    same way for a moment, unless the song is playing.
  - **Hear** on the roll's strip, on at first, turns all of that off
    (`roll.toggle-hear`). The keyboard beside the notes and Shift along the ruler
    are still heard. This machine's setting.
- Select, rubber-band select, select-all — **[GUI]**. The rubber band is
  drawn exactly from where the button went down to the pointer, not snapped
  to rows or the grid, and catches any note it overlaps.
- Scroll and zoom — **[GUI]** wheel (plain: pitch; alt: pitch zoom; shift: pan
  time; ctrl: time zoom), and in the full and split placements a **pitch
  scrollbar** down the right and **a picture of the whole part** along the
  bottom, which is the scrollbar in time: every note of the clips open, the
  selected ones lit, the loop, the playhead, and a window over what is on
  screen. Drag the window to scroll, either end of it to zoom, press elsewhere
  to go there, double-click to fit the clips (in a split it takes the
  arrangement above with it; a very low roll has a thinner one), plus **Time −/+**, **Keys −/+** and **Fit** (the clip in
  both directions, by the Fit preferences) in the gutter under "back". The
  view can go three semitones past either end of the keyboard, drawn void,
  and zooming out stops when all of that fills the pane. Empty canvas keeps
  the ordinary pointer.
- Transforms, each one undo entry — **[Menu]** Notes: quantize (starts and
  lengths), transpose (± semitone, ± octave), velocity set and ramp, legato,
  remove overlaps, humanize, reverse, invert pitch, stretch. Quantizing and pasting go by the
  lines of the song, wherever the clip begins; a clip whose first note is pulled
  to a line before it begins there, if no other clip is in the way.
- **Glue Notes** (`note.glue`) — **[GUI]** `Ctrl+J` in the roll, or *Shape ▾* on
  its strip; also **[Menu]** Notes. Selected notes of one pitch become one, across
  a gap of up to a grid step; notes that are all of one pitch become one whatever
  is between them. It bends where each of its parts did. The notes of each clip
  are glued by themselves: to join notes across two clips, glue the clips first.
- The roll follows the selection — **[GUI]**.

### Keys, chords and what is written

- **Drags land on a line** — **[GUI]** in either grid's menu, says where the grid
  puts what is moved or resized. Off, it goes by grid steps: as many whole steps
  from where it was, so a note played a little early stays that much early. On,
  its start, or the edge being dragged, lands on a line. Kept with this machine's
  settings.
- **What can be held while dragging is the same everywhere, and is said** —
  **[GUI]** along the foot of the window for as long as something is dragged, with
  the key that is down lit: *Alt: off the grid · Shift: copy*. **Alt** lets go of
  the grid at any moment of any drag (and of the key, for a note), and the grid is
  back when it is let go of: notes, hits, clips of both kinds and their ends,
  markers, the ends of the loop and of the punch, tempo changes, automation
  points, a rubber band over clips, the knife, and what is dropped from a browser
  or from the looper. **Shift** drags a copy of a note or a clip. **Ctrl** slides
  the sound inside a recording.
- **As short as a 1/128** — a note is drawn, resized, divided and typed down to one
  step of the grid, and off the grid to a 1/128 triplet. One too narrow on the
  screen to be aimed at is taken hold of as if it were wider, and moved.
- **Hold to** — **[GUI]** the strip's *Hold to* menu, or **H** to step through it:
  *Any note*, *The key*, *The chord*. With one of the last two, a note drawn,
  typed, painted with Repeat or dragged in pitch lands on the nearest note of
  the key (the scale chosen, or the key heard at that moment when the rows
  follow the song) or of the chord sounding there. The preview shows where it
  will land. Nothing already written is moved by turning it on.
- **Chords from one press** — **[GUI]** the strip's **Chords** switch, or **C**:
  the pencil, Repeat and typed notes write a chord on the note pressed. The
  menus beside it choose which: *Triad / Seventh / Ninth of the key* (D in C
  major gives D minor) or a named quality (major, minor, sus, seventh chords
  and so on); the inversion (*Root*, *1st*…); and how it is voiced (*Close*,
  *Open*, *Drop 2*, *Shell*, *Bass and chord*). One note, one undo step, and
  the whole chord follows a drag before the button comes up.
  A track of drums has no key and no chords, so there the strip has neither this
  switch nor *Hold to*, and a press writes one drum.
- **Chords among the selected notes** — **[Menu]** Notes ▸ Chords. Notes that
  begin together (within a 32nd) are a chord. *Name the Chord* says it on the
  status line (the strip's readout says it all the time for a dozen notes or
  fewer); *Turn Chords Over* upwards or downwards (**I**, **Shift+I**) moves
  the bottom note up an octave or the top one down; *Voice Chords* Close, Open
  or Drop 2 re-spreads them over the same bass; *Strum Chords…* and
  *Arpeggiate Chords…* take a number, and are live in the Shape panels below.
- **Type notes** — **[GUI]** the strip's **Type notes** switch, or **N**: the
  computer's keyboard is a piano. Z X C V B N M are the white notes from C with the
  black ones on the row over them, and Q W E R T Y U the octave above with
  theirs on the figures (as the toolbar's ⌨ Keys). A key writes its note at the playhead,
  a grid step long, sounds it while held, and moves the playhead on; a key
  pressed while another is held joins the same step, which makes a chord. **[**
  and **]** change octave, **→** leaves a rest, **←** goes back over a step,
  **Backspace** takes the last step back (its notes with it), **Escape**
  leaves (N is a note now). Typed notes are held to the key and made chords as the pencil's
  are, the clip grows to hold them, and each step is an undo step. What was
  just typed is selected, so ↑ and ↓ move it. Keys it has no use for (Space,
  Ctrl+Z, anything with Ctrl, Alt or Shift) do what they always do.
  **A MIDI keyboard types too** while Type is on: the key played is the pitch
  (as played — not held to the key, not made a chord of), how hard it was
  struck is the velocity, the grid is the length, and a key pressed while
  another is still down joins its step. A note of that pitch already
  beginning at the step is picked out rather than written twice, and one still
  sounding from before stops where the new one starts. **[never met a real
  keyboard: tested with MIDI written into the engine]**
- **A chord over a note already there** — the pencil does not double it: a
  note of the same pitch already sounding where the chord starts becomes the
  chord's note (lengthened to the chord's end if it stopped short), in the
  same undo step, and is selected with the rest.
- **Colour** — **[GUI]** the strip's *Show ▸ Colour*, or **[Menu]** "Piano Roll:
  What the Notes' Colours Tell": *One colour* (the default: shade is
  velocity), *By velocity* (green through yellow to red), *By note* (one hue
  per pitch class, so octaves and fifths can be seen), *By channel* (its MIDI channel), *By voice* (each line
  of a part its own colour, from top to bottom at each moment).

### Tunings, and notes at exact ratios

- **Tuning** — **[GUI]** the strip's *Tuning* menu, **[Menu]** Notes ▸ Tuning
  (`tuning.*`): what the keys of the whole song sound. Twelve equal steps, another
  number of them (17, 19, 22, 24, 31, 34, 41, 53, 72, or any: `13 ed3` is thirteen to
  3/1), fifteen just, old and strange ones by name (5- and 7-limit, meantone,
  Werckmeister, Partch, Bohlen-Pierce, Carlos...), a **Scala file** (`.scl`, and a
  `.kbm` mapping over it), or a scale typed as ratios and cents. It is saved in the
  project, undoes, and can be saved as `.scl` and `.kbm` again. *1/1 on* says which key
  the scale begins on, and a key can be given a frequency (`A4 = 432`).
- **The rows are the scale's keys**, one step each, and are named by step or ratio
  where there are not twelve of them; where the scale begins again has its note name
  and the heavier line. A key is light or dark, and shaded by the chords, as the
  ordinary key nearest to it. Hover a key for its step, cents and frequency. Octave
  moves go by the scale's own round of keys. *Hold to* the key or the chord, and the
  chords the pencil writes, are of twelve notes: in another scale the first two let
  go, and a chord is put on the nearest keys.
- **Hold to: Ratios** — **[GUI]** the strip's *Hold to* menu, or **H**: what is drawn,
  and what is dragged up and down, goes to an **exact ratio** from the lowest note that
  sounds there (or else the last one that did). That note is outlined, the ratios there
  are to go to are drawn beside the pointer with their names, and the one it is on is
  said with its cents. *Up to 5, 7, 9, 11, 13, 15* beside it is the largest odd number
  in a ratio. Several notes dragged go by the same interval; a note moved only along
  keeps its pitch; a chord drawn is exact from its root. Alt goes by keys as usual.
- **Notes off their keys** — a note at a ratio is on the nearest key that is free and
  some cents off it (up to 2400). It is drawn and taken hold of where it sounds, says
  so (`E4 −14`), and is heard so as it is written and moved. Hover it for its cents, its
  frequency and its ratio to the lowest note of its chord.
- **Add Notes at a Ratio** (`note.add-ratios`, in the same menu) — to each selected note
  one at 3/2, 5/4, 7/4..., or a whole chord (`4:5:6:7`), or whatever is typed (`-3/2`
  for down, `386.3` for cents). **Make Chords Exact** moves the notes over each chord's
  lowest to the nearest ratios; **Notes off Their Keys...** and **Back on Their Keys**
  set and clear the cents.
- **What is tuned**: every track but drums, unless a track says *Always* or *Never*
  (its menu ▸ Tuning); key switches stay keys. What is played live is in the tuning too.
  Every built-in instrument follows but those under *Known gaps*.

### Reshaping a phrase, live

**[GUI]** the strip's **Shape** menu, or **[Menu]** Notes ▸ Reshape, or the key
given. A small panel opens in the roll's corner over the selected notes, or
every note of the clips being edited if none is selected. The notes change as
a slider moves, with an outline left where each was, and can be played while
the panel is open. **Done** (or Enter) keeps them, **Cancel** (or Escape) puts
them back; kept, the whole of it is **one undo step**. Any other edit closes
the panel and keeps what it had done.

- **Quantize** (Shift+Q) — the note grid to begin with, or another size (to 1/128, and in triplets),
  *Strength* (how far towards the grid, 0–100 %), *Swing* (how late every
  second step is), and whether the ends of notes move too.
- **Humanize** (Shift+H) — how far timing and velocity stray, and *Roll again*
  for another throw of the same size.
- **Lengths** (Shift+L) — *Reach the next note* with a gap (negative overlaps,
  for a legato a sampler will slur) or *Scale* every length, 10–200 %.
- **Velocities** (Shift+V) — the first note's and the last's, a bend to the
  line between them (a crescendo that starts slow or fast), how much of that
  replaces what was there, and an amount to add after. The line is drawn.
- **Strum** (Shift+S) — the time between a chord's notes, upwards or (negative)
  downwards; the chord still ends together.
- **Arpeggio** (Shift+P) — rate, order (up, down, up and down, down and up,
  around the bottom note, shuffled), octaves and note length; each chord
  becomes a run for as long as it lasted.

- **Slides between notes** (Shift+J) — each note ends by sliding *into the next*,
  or begins where the one before it was (*from the one before*); how long it takes, and
  whether it leaves and arrives gently. Chords slide voice by voice, a held bass
  stays, and a rest longer than a beat has no slide. *Struck once, as one long
  note* makes a line one note that bends to where each was, which any
  instrument that plays bends then slides without striking again.
- **Scoops and falls** (Shift+K) — come from so many semitones off, leave to so
  many, how long each takes and how curved.
- **Vibrato** (Shift+O) — of pitch or of modulation: depth, the length of a wave,
  how far into the note it begins and how slowly it comes in. It goes along
  with a slow bend that is there, and stops for a slide.
- **Modulation** (Shift+M) — from one amount to another, over each note or once
  over all of them, curved or not.
- **Copied groove** (Shift+U) — the notes as another part is played, the one *Copy the
  Groove* was used on (in this menu too, for the selected notes). The panel has a
  picture of its bar, each place as far off its line and as high as it was played late
  and loud, and two sliders: how much of its timing and how much of its loudness.

### Choosing notes by rule

**[Menu]** Notes ▸ Select Notes, among the notes of the clips being edited (or
the selected ones where it narrows): the top note of each chord, the bottom
one (a melody or a bass line out of a piano part), the same note in every
octave, the same pitch, notes on the beat, off the beat, every Nth (a number
is asked), louder / quieter than a velocity, shorter / longer than a length,
notes out of the key, the other notes. **Tab** and **Shift+Tab** select the
next and the previous note, so a part can be walked without the mouse.

### Keys in the roll

Besides the tools (1–4) and the keys above:

- **Arrows** move the selected notes by a grid step or a semitone; **Ctrl+↑/↓**
  an octave; **Ctrl+←/→** a whole bar (`note.bar-left`, `note.bar-right`), as long
  as the bar they are in, and not at all where there is no whole bar to go back in
  the clip; with no note selected those two go to the markers, as elsewhere.
  **Alt+↑/↓** a step of the key; **Alt+←/→** an eighth of a grid
  step, off the grid, for a note that should push or drag.
- **Shift+←/→** shorten and lengthen; **Shift+↑/↓** softer and louder.
- **T** and **D** turn the note grid to **triplets** or **dotted** and back, from
  whatever size it is, as they do the timeline's in the arrangement (**[Menu]**
  Edit ▸ Grids). **G** and Shift+G then step through sizes of that feel rather
  than starting again.
- **Alt+2 / Alt+3 / Alt+4** cut each selected note into that many, end to end
  — a ratchet or a roll — and leave the pieces selected to be shaped;
  **[Menu]** "Divide Notes into…" takes any number up to 64.
- **Z** zooms the roll to the selected notes, in time and in pitch (to the
  clip if none is).

## Drum roll

- Drum roll — **[GUI]** a grid of named lanes instead of a keyboard, in the full
  roll, the split pane, on the timeline and popped out. **A roll is a keyboard until it is
  asked to be drums**, whatever is on the track: "Drums" on the piano roll and
  "Keys" on the drum roll switch, **[Menu]** Track ▸ Drums ▸ Show
  as Drum Roll (`drums.toggle-roll`); the choice is the track's and is saved.
  Splitting, grouping or giving a drum map is asking too. What a track looks like
  (its instrument, its name, its notes) still finds its map, and still gives its
  instrument's window pads.
- Lanes — **[GUI]** the map's drums, kick first, and any other note that is
  played, so no note is ever hidden. "Used" leaves only lanes with hits, Kit ▾ ▸
  Every Note adds the rest of the 128. Pressing a name sounds it and makes the
  velocity lane that drum's alone (again for all); double-click selects its
  hits; right-click renames, reorders, hides or moves it to its own track.
- Hits — **[GUI]** blocks starting where the hit does, taller and brighter the
  harder it is. A thin tail shows a hit longer than a beat; "Lengths" shows them
  all, with an end to drag.
- **The strip** — **[GUI]** the drum roll has the piano roll's strip over its
  ruler: the tools, *Note grid* (and Alt to go free of it), *Channel*, *Shape* (the
  velocity, quantize, humanize and length panels, live), *Velocities* and *Hear*, with the
  same "More" menu when it is narrow.
- Pencil — **[GUI]** a click fills a step or empties a full one, a drag fills the
  lane it began on, the repeat tool follows the pointer from lane to lane, and
  the right button erases. A drag carries hits to other drums (Shift copies).
- Strokes — **[GUI]** Shift+A accent, Shift+W ghost, Shift+F flam, Shift+R a roll
  to the next hit (`drums.accent`, `.ghost`, `.flam`, `.fill`). Up and down move
  by lanes.

### Drum maps

- Fifteen maps — General MIDI, GM2, Roland GS, Yamaha XG, Roland V-Drums, 16 pads
  from C1 (Ableton, Maschine, Battery), MPC classic pads, Addictive Drums 2,
  Superior/EZdrummer, BFD3, Steven Slate 5, MT Power, Hydrogen, DrumGizmo and AVL
  Drumkits. Kit ▾ ▸ Drum Map (`drums.set-map`); the project keeps its own.
- Your own — **[Menu]** Make a Drum Map of the Notes Played (`drums.learn-map`),
  Use the Plugin's Own Drum Names (`drums.plugin-map`, CLAP plugins that give
  them), and REAPER note names or a Cubase `.drm` in (`drums.import-map`); out as
  REAPER note names (`drums.export-map`).
- Retarget — **[Menu]** Retarget Drum Map… (`drums.retarget`) rewrites the notes so
  another kit plays the same drums, the nearest one where it lacks a drum.

### One track or many

- One grid — **[GUI]** tracks that share a kit open as one roll, lanes grouped by
  track. A hit drawn on a lane goes to that lane's track, starting a clip in line
  with the others' if it has none there; selecting, moving, copying and pasting
  work across them. They are marked KIT in the arrangement and the mixer; a click
  on it selects them all.
- Split and merge — **[Menu]** Track ▸ Drums, the roll's Kit ▾ or a track's own
  menu: one track per drum, per family or as typed ("kick, snare + clap")
  (`drums.split-each`, `drums.split-families`, `drums.split`), one lane out
  (`drums.move-lane-out`), merge (`drums.merge`, `drums.merge-keeping`), group and
  ungroup. Each is one undo step. Splitting makes the old track the bus, so its
  fader, effects and sends stay and the mix does not change.
- Which to use — one track while writing: one instrument, one clip to move. To mix,
  give its sounds tracks of their own (below): an effect or a fader each, and still one
  clip and one instrument. A track per drum with its own notes, by splitting, costs a
  whole instrument each. Hats stay on one track then, as one cuts another off.

### The sounds of a kit on tracks of their own

- **What it is** — the snare of a Drum Machine or of a SoundFont's drum kit, or a pad of
  a Sampler, is heard on a
  track of its own, for its own effects, fader, pan, sends and automation. The notes
  and the instrument stay on the kit's track, and so does every sound that has no
  track. Nothing is heard twice, and the song sounds as it did until something is
  changed.
- **How** — **[GUI]** the *outputs* button in the instrument's window, or *Tracks of
  Their Own* in a right-click on the track. *Each Sound It Plays* makes a track for
  every sound in the track's clips; or tick one by its name. Taking the tick away, or
  removing the track, puts the sound back with the rest. Also **[Menu]** *Group* inside
  Track. Each is one undo step.
- The new tracks are buses below the kit, named after the sound, as loud and in the
  same place as the kit and going to the same places. Their headers and strips say what
  they are from, and the **Node Graph** draws the wires.
- **Mute and solo** — muting the kit mutes all of it, and soloing it is hearing all of
  it. A sound can be muted or soloed by itself. The kit's fader is for what is left on
  its own track.
- **What stays with the kit** — everything that is done to the kit as a whole: effects
  on its track, and the Drum Machine's drive, glue, room and overheads. So with drive or
  glue turned up, a kit taken apart sounds a little different.
- A Sampler offers every key that has a recording for that key alone: pads, slices and
  drum kits, not an instrument spread over the keys. Up to 32 sounds of one instrument.
- Another kit can be chosen afterwards: its snare is still on the snare's track.
- **Plugins from elsewhere** — an instrument in CLAP, VST3 or LV2 with more than one
  output offers each past its first, by its own name for it, in the same menus; *Each
  Output* takes them all. Which drum plays into which is set in the plugin's own window,
  and what goes into an output that has no track is not heard, as it was before. LV2
  does not say which outputs are a pair, so they are taken two by two. It works for
  one in a process of its own too.
  - Many a VST3 plugin plays everything into its first output until it is told that the
    others are wanted, and can be told only as it is made. So it is made again, with what
    it has in it, when the first of its outputs gets a track and when the last is taken
    away: a big library is read again then.

## Synths and drum machines outside the computer

- **What it is** — a MIDI track plays a synth on the other end of a cable instead of one
  in here, and a drum machine or a sequencer keeps time with the song.
- **Notes** — **[GUI]** *External Instrument* under *+ Add track*, or as the instrument of
  any MIDI track; its window has the **port**, the **channel** (as written on each note,
  or all on one), the **program** and bank it is to play, how far it bends, and an
  **offset** of up to 100 ms either way for one that is slow to answer. Also **[Menu]**
  *External Instrument* inside Track. What goes out is notes with how hard they are
  struck and let go of, controllers, pitch bend, both kinds of pressure, and program
  changes. Effects for notes work before it: an arpeggiator plays the synth.
- **In time** — every message goes out when the sound of the same moment leaves the
  computer, later by what the plugins on other tracks are late by.
- **Nothing hangs** — stop, mute, bypass, another port, taking the instrument off, an
  export and closing the project all let go of the keys that are down. **Panic** sends
  all sound off as well.
- **A port that is not there** is kept with the project and used as soon as it is
  plugged in; the synth is then told its program.
- **Hearing it in the song** — plug what comes out of it into the soundcard, and have an
  audio track with that input monitored or record it. An export has only what has been
  recorded, and such a track cannot be frozen.
- **Mute and solo** — muting the track stops the notes. Soloing another does not, so
  that the audio track the synth comes back on can be soloed.
- **Clock** — **[GUI]** *MIDI clock to* in the audio device window: each port ticked is
  sent start, stop, where the song is, and 24 ticks to a beat at the song's tempo,
  changes of it too. It ticks on while the song stands still. Begun in the middle, or
  after a jump, the others join in on the next sixteenth; when a loop comes round they
  are only sent ticks. Remembered by this machine, for every project.

## Sheet music

- The piano roll as sheet music — **[GUI]** the **Sheet** chip beside the
  keyboard, and **Roll** on the sheet to go back; also **[Menu]** View ▸ Piano
  Roll as Sheet Music. Full, split or popped out: the same clips, selection and
  playhead. Notes outside the open clips are dim.
- The whole song as a score — **[GUI]** **Score** at the foot of the window; also
  **[Menu]** View ▸ Score. A staff, or a pair, for every MIDI track, with chord
  names, markers, tempo, meter and key. **Staves** picks the tracks and each
  one's clef. Clicking a note chooses the clip the piano roll opens.
- Line or Page — **[GUI]** one long line, its bars under the arrangement's while
  they have room, or lines down a page. **−** and **+** (or Alt+wheel) size the
  staves; Ctrl+wheel zooms time, Shift+wheel moves along it.
- What it writes — a reading: **nothing is re-timed to be shown**. Loose playing
  is written in sixteenths and triplets, swing as straight eighths with a mark,
  notes spelled by the key and the chord. **Reading** has the shortest note to
  write and whether swing is straightened.
- Drums — a drum track gets a percussion staff, read by its own drum map.
- Tablature — **[GUI]** **Staves**, and the button at the end of a track's row:
  strings and frets under its notes, on the screen, on paper and in MusicXML. A
  track with the Strings instrument has that instrument's own strings, frets and
  capo; any other has a guitar, or a bass if its notes are too low for one. Or one
  of the instrument's tunings: guitars of six to eight strings, basses, banjo,
  mandolin, ukulele and fiddles, with a **Capo**. Each string has its note at the
  start of the line. With the clef left at Automatic a guitar and a bass are on
  one staff, sounding an octave lower than written. The fingering is worked out for the whole part: open chords
  where they are usually played, as little moving of the hand as will do, and a
  note that rings on keeps its string. Pointing at a note says its string and
  fret, or that these strings have not got it, and then it has no number. Click a
  number to select its note, and drag it to another string to have it played
  there: the notes beside it make room. Alt+Up and Alt+Down do that from the
  keyboard, and **[Menu]** Notes ▸ Play on Whichever String Suits
  (`note.string-any`) takes it back. The string is saved with the note. It is for
  reading: the sound is the same. There are no signs for bends and slides.
- Dynamics, accents and slurs — read from the notes: how hard they are struck gives
  the levels from *ppp* to *fff*, a hairpin where four notes or more get louder or
  softer evenly, and an accent on a note struck well over those around it; notes
  played as one phrase have a slur. Loose playing gets as few changes as will do, and
  a track whose notes are all as loud as they were drawn has nothing under it. To
  write them: **[GUI]** **Dynamics** on the sheet, also **[Menu]** Notes ▸ Dynamics
  (`note.level-p` and the others, `note.crescendo`, `note.diminuendo`,
  `note.accent`, `note.phrase`) for the selected notes. They set the velocities, so
  they are heard as well, and work in the roll too. A note written after others is as
  loud as they are. **Reading** ▸ *Write how loud it is* leaves the levels and accents
  out. Drums have none. On paper and in MusicXML as on the screen.
- Words — what is written on the notes stands in a line under the track's staves,
  a syllable to a moment, and the notes make room for it.
- On paper — **[GUI]** **Export** on the sheet: **Score as PDF…** is the whole
  song with its title, **A PDF for Each Player…** a file for every track into a
  folder, each with that track's music, the chord names and the markers, and bars of
  rest in a row as one sign with their number. Also
  **[Menu]** File ▸ Export Score as PDF… (`project.export-score-pdf`) and Export
  a PDF for Each Player… (`project.export-parts-pdf`). With the clefs, tracks and
  readings chosen on the sheet, on A4 or US Letter (chosen there too). Lines and
  letters, not pictures: sharp at any size, and the words can be searched. Tracks
  with no notes are left out.
- For a notation program — **Score as MusicXML…** in the same place; also
  **[Menu]** File ▸ Export Score as MusicXML… (`project.export-musicxml`), with
  its words, and the clefs, tracks and tablature chosen on the sheet.

Editing uses the roll's own commands and undo. Changing a pitch leaves a note's
timing as played; giving it a length puts it exactly where it is written. Other
notes are never touched.

| On a sheet | |
|---|---|
| Click, Shift+click, drag from nothing | select, add, rubber band (Ctrl+A in the score: every note of it) |
| Drag a note | move the selection by the step, in key |
| Right-click a note | erase it |
| Click nothing | move the playhead (writing: add a note) |
| Up / Down | a step; with Shift a semitone, with Ctrl an octave |
| Alt+Up / Alt+Down | in tablature, the string above or below |
| Left / Right | the note before or after; with Alt, nudge in time |
| `1`–`7` | 64th, 32nd, 16th, eighth, quarter, half, whole |
| `.` `t` Ctrl+`3` | dot, tie on one more, triplet |
| `0` | a rest: the selected notes go, or the pen moves on |
| `n` | write notes, and stop (so does Escape) |
| `a`–`g` while writing | that note, as near the last as it can be |
| Shift+`a`–`g` while writing | add it to the chord |

The numbers and letters mean this only while a sheet has the keyboard, the
letters only while writing. **[Menu]** Sheet has them all, and Play as Written.

- Limits: two voices to a staff. A respelling cannot be kept: set the key or the
  chord. Keys are named by one pitch, so G♭ major shows as F♯ major. No
  staccato or other signs of how to play. The clefs, the tablature and what is left out are saved with
  the project; the layout is kept while it is open.

## The library of loops: drums, bass, chords and bands

164 drum grooves in 28 families (each with a main beat, a variation, fills, a
break and a bridge, many with an intro, a build and an outro), 147 bass lines,
114 chord parts and 116 bands of the three, and two generators. The music is
`crates/music`; what fits it to a song is `applause_edit::loops`.

- The **Loops** tab of the browser — **[GUI]** File ▸ Browse Loops, or
  Ctrl+Shift+L. All of them, by kind (Drums, Bass, Chords, Bands, Mine), by
  genre, by any word of the name, genre or tags, or only the starred (the star
  is at the end of a row). In the same List, Tiles and Large views as files, with
  a small drum grid or roll for each.
- Hearing one **with the song** — **[GUI]** click it. It plays round and round at
  the song's tempo and in its meter, from the next bar if the song is rolling,
  and alone if it is not. Bass lines, chords and bands follow **the song's own
  chords and key** wherever the playhead is, those set by hand included, and go
  on following as they change. With no chords in the song they go over ones that
  suit them, in its key; the box at the bottom of the tab chooses another
  progression and key to go over instead, song or no song. Each player has an
  instrument of its own, below, or plays a General MIDI SoundFont from the
  SoundFonts folder, or a track of yours (chosen per player in the window, or
  How… ▸ Play notes on the selected track).
- What a bass line and a chord part are played on — **[GUI]** the instrument and
  the preset that suit the style, heard in the browser as they arrive in the
  song. Basses: an upright for jazz, folk and most Latin, fingers on an electric
  one for country, blues, soul, funk and reggae, a pick for rock, driven ones for
  metal, a tuba for polka and Balkan, a piano's left hand for boogie and stride,
  FM and wavetable subs for hip hop and dub, the PolySynth's Acid, Reese and
  Wobble for what they are named after. Chords: pianos, electric pianos, organs,
  acoustic and electric guitars, bowed strings, horns, and wavetable pads, plucks
  and stabs for electronic music. The preset is as it comes, so the instrument
  names it and it can be changed for another. A track that has an instrument
  already keeps it.
- The mix of it — **[GUI]** the fader and the pan of a new track, set so that no
  part is lost and no band clips: chords a little under the bass, a guitar a
  little to the left, a keyboard a little to the right, the rest in the middle.
  A fader or a pan that you have moved stays. No effects are added; rooms, echoes
  and amplifiers are the presets' own.
- What the player does besides — **[GUI]** in 21 of them, as something to see and
  to edit. On the notes, in the piano roll: vibrato at the end of long fretless
  notes; a filter that opens over up to eight bars and closes again (Acid, Reese,
  Filtered Loop, Trance Gate); *staccato* and *martele* written on short strings,
  *dead* on scratched guitar strokes. In a lane under the clip, for the
  modulation wheel: swells for held strings, and an organ's loudspeaker that
  turns fast for the last bar of every four. Only where the part is played on
  what it brought. The lane moves with the clip while Automation ▸ Automation Follows
  Clips is on.
- A drum part's kit — **[GUI]** by genre, and now the struck ones where it is an
  acoustic kit that is wanted: Big Rock for rock, metal and rock ballads; Jazz
  for jazz, and Brushes for its ballads, waltzes and cool; Dry Funk for funk,
  soul, disco, reggae, R&B and breaks; Percussion for Latin, African, Brazilian,
  Middle Eastern, flamenco and Indian parts; Studio for the rest. Parts already
  in a song keep the kit they came with.
- **The window on one** — **[GUI]** Edit…, Shift+L, or a right-click. What it
  plays, drawn, with the playhead running over it and the chords above; it can be
  a window of its own.
  - **Knobs**: the few that matter for that kind first, the rest under **More**.
    The changed ones are marked, and a double-click puts one back. *Double the
    stride bass* is Time ▸ Double-time, or its own Low notes (octaves, tenths);
    *swing* goes from straight to a hard shuffle on anything, so a shuffle can be
    played straight; *Euclidean* (so many hits in so many steps, turned by so
    many) has a line of its own on every bass and chord part, and a table for
    kick, snare, hat and one more drum in the Euclidean generator; *Loosen* on a
    country two-beat is how far it strays from root and fifth, beside Walk-ups,
    Pick-ups and other patterns. In a band, everybody's knobs or one player's. A
    knob turned while it plays is heard from the next sixteenth, with no gap.
  - **Take** is the same knobs and another answer; **Randomise** turns them, not
    too far; **Back to Preset** undoes all of that.
  - **Parts**: Loop (the main part with its fills), Main, Variation, each Fill,
    Break, Bridge, Intro, Build, Outro, those it has. **Arrange** lays out so many
    bars of each as blocks to change, add, move and remove.
  - **Splitting**: click a drum's name to leave it out, Ctrl+click for nothing
    else, or use the families below. M and S per player while listening.
  - **Keep…** saves your version by name on this machine, under **Mine** and at
    the top of every list; a right-click there deletes it.
  - Offered when they differ: play the song at the loop's tempo, or in its meter.
- **Into the song** — **[GUI]** double-click, Enter, **Insert** or File ▸ Insert
  the Loop: at the playhead's bar, or filling the loop region if there is one, on
  the selected track if that can play it, another like it, or new tracks with
  instruments. Or drag a row, the picture, a part, a player or a single drum onto
  a track, or into the space below for new ones. Drums land on the notes the
  track's own drum map has them on. A band makes or fills its three tracks;
  "Insert with a Track for Each Drum" splits its drums as Split Drums does. All of
  it is one undo step, and the clips are ordinary MIDI clips. One put where
  another is that nobody has touched takes its place, with its own instrument.
- **A clip remembers what it was made from** — **[GUI]** Edit Loop… (Shift+L, or
  its right-click menu) opens the window on it, and the whole band it is part of:
  turning a knob writes the clips again where they are, a drag being one undo
  step. **Follow the Chords Again** rewrites a bass line or a chord part over the
  chords the song has now. Also Clip ▸ Another Take of the Loop, Forget Which Loop
  It Was. The recipe is in the project, so this works on a machine without your
  own versions. A clip edited by hand keeps its recipe and is marked "edited by
  hand": writing it again drops the hand edits, and undo brings them back.
- Splitting, copying, duplicating and moving such a clip keep its recipe; gluing
  clips together, and splitting its drums to tracks, do not.

## The looper

Record a loop, hear it go round, play on top of it, and never stop for any of
it. A panel under the arrangement (**Ctrl+L**, the *Looper* button at the
foot of the window, or View), dockable and poppable like the mixer. Each track that has an input or
an instrument has a row, with a slot for each loop; *+ Audio Track* and *+ MIDI
Track* make another.

- One button — **[GUI]** a click on a slot (or Enter, 1 to 6, a pad, a foot
  switch) records in an empty one, closes the recording and plays it, records on
  top, and plays again. A recording closes where it was meant to: pressed a
  little late, it still ends on the line.
- Right-click a slot — **[GUI]** play from the top, stop, fade out, take back the
  last layer and put it back, half or twice as long, half or double speed,
  backwards, its name and level, each layer on or off and how loud, laps to the
  timeline, clear. Half and double speed keep the pitch. All of it is undone
  with Ctrl+Z as well, without stopping the loop.
- On a track's row — **[GUI]** stop, overdub, mute the loop (it goes on round
  unheard), solo, and the track's own fader. The loop goes through the track's
  effects and the mixer like a clip.
- Scenes — **[GUI]** the button over a column plays every loop in it together,
  and stops the tracks that have none there.
- Time — **[GUI]** *Start on*: the next bar, the next beat, or now. *Length*:
  until pressed, or 1, 2, 4, 8 or 16 bars. In an empty song the first loop sets
  the tempo. After that loops follow the tempo map, changes in mid-song
  included. The metronome and the count-in are the ordinary ones.
- *Set Up* — **[GUI]** go on to overdub when a loop closes; let the loops go on
  when the song stops; hear the input while recording; put notes on a grid; how
  much of the older layers is left after a lap of overdubbing; how long a fade
  takes; the recording delay, as in the Audio Device dialog.
- Seams — **[Headless]** recording and closing are done on the sample, on the
  audio thread, out of memory made beforehand. What rings on over the end of an
  audio loop is put under its beginning. A note held over the seam is held, the
  sustain pedal holds what it held, and a note a hair early for the first beat
  is on it.
- Keys — **[GUI]** with the panel focused: Enter, O overdub, S stop, X stop
  everything, M mute, F fade, P put at the playhead, C capture, Backspace take
  back a layer, Delete clear, arrows to move. *Teach a Pad…* on a slot or a
  scene, or a line of *Set Up*, gives it a note, a controller or a foot switch;
  that key then plays nothing else. Kept in the settings, for every project.
  Any other action can be taught one as well: in the column beside its shortcut in
  Settings ▸ *Shortcuts, Pads and Foot Switches…* (`audio.shortcuts`), which is that part of
  the preferences by itself, and Play, Record and Return to Start by right-clicking them. A
  section of the song has *Teach a Pad to Go Here…*: that pad is for the section so far along
  in any song.
- A note of no length in a loop — a tap recorded into a track, put in a slot —
  is played as the shortest note there is (a 1024th of a beat) every lap.
- What is seen — **[GUI]** the waveform or notes of each loop with its layers in
  bands, where it is in the lap, and what it is doing by shape as well as colour
  (disc, triangle, ring with a cross, square). What is coming is counted down in
  beats on the slot in large figures, and the beat of the bar is at the top.

**From the looper to the timeline**

- Drag a loop onto a track — **[GUI]** it is an ordinary clip. Alt-drag takes the
  last layer alone. *x1 x2 x4 x8* in its menu puts that many laps at the
  playhead, and *Put at Playhead* does so with everything that is playing. Like
  any clip put on another, it lies on top: the one under it is not heard there,
  is not changed, and is heard again if the loop is moved.
- *Capture* — **[GUI]** with the song rolling, every launch, stop, mute and
  overdub is remembered, and this writes it on the timeline as clips, in one
  undo step. What was quiet in the performance is quiet afterwards: the track's
  own clips are **cut** where a loop went round in place of them, muted or not,
  and the status line says how many. What is left of each keeps its gain, name,
  stretch, takes and bends, and its place over or under other clips. Bounce,
  stems and freeze render the timeline only, so this is how a performance gets
  into them.
  - Where the track's own clips *were* heard with the loop, which is while it
    was being recorded the first time round and under an audio loop that was
    fading out, they are written into the new clip, because only the top clip is
    heard. The clip under it is left whole.
  - A note held when the loop begins ends there, and one that began under the
    loop does not sound when the loop stops, as it was when it was played.
  - A fade that is cut through goes on at the level it had. A clip cannot start
    or end halfway up a fade, so that piece becomes a recording of the clip, with
    the fade in it. Its gain is still its own.
  - Clips that were muted are left alone. A clip that was quiet from end to end
    is removed, or muted if it has other takes behind it. A loop that has been
    deleted since is not captured, and nothing is cut for it.
  - Capturing with the song rolling is fine: what is played after it is for the
    next capture.

**From the timeline to the looper**

- **[GUI]** Drag a clip to a slot, or choose *Send to the Looper* on a selection
  (clips on several tracks are one scene). The ruler's menu sends what is inside
  the loop region. Loops from the Loops tab and files from the browser drop on
  slots too.
- A track plays either its loop or its own clips: while one goes round, the
  clips are quiet, and come back when it stops.
- Loops, layers and what was taken back are saved with the project, as takes in
  its folder. Which loops were playing is not.

**Limits**: 64 tracks can have a loop going at once, and it says so; at most ten
minutes of audio clips can be worked out into a loop; a drag does not cross into a popped-out looper, which has the
menus; a loop cannot be dropped on the empty space under the tracks;
controllers other than the sustain pedal are not recorded in a MIDI loop; a
button is seen once a frame, so a first loop that sets the tempo is good to
about 16 ms; a layer taken back since it was played is not in a capture. A note
of the track's own that is held when a first recording begins over it is struck
again there in the capture.

## Automation

A lane is **one curve along its track**, from the start of the song to the
end, for one thing on that track. While it has points and is on, it is what is
heard, and the control it drives shows it.

**What can be automated** — a track's volume, pan, stereo width, its two shelves and **mute**, the **level of
each of its sends** (a reverb throw), any parameter of any plugin on it and
**whether the plugin is bypassed** (a delay switched in for one word: out and
back in on the sample), any MIDI controller, pitch bend, aftertouch and program
changes, on every channel or on one. Every one
is rendered the same offline and live, and the same whatever the size of the
device's buffer. Not a lane yet: a strip's input trim and its polarity. A
plugin that delays what it is given is allowed for whether its lane has it in
or out, so the tracks stay in line; what passes while it is out is early by
that delay.

**Getting a lane**

- Show / hide a track's lanes — **[GUI]** the header's `A` chip, or `A` with
  the track selected. A track that gains a lane opens itself. Each lane's
  header carries **its track's colour down its left edge** (a plain rail for
  a track of no colour), and hovering its value names the track, so with
  several tracks' lanes open one track's are told from the next's.
- Automate something — **[GUI]** **Shift+A**, or the `+` on any lane's header:
  a box to type in, listing everything on the track that can be automated —
  the track's own controls, each send, every parameter under its plugin's
  name, the MIDI messages: every controller has its name once something is typed,
  and *ch 3* among the words makes it channel 3's ("volume ch 3"). Type a few
  letters ("cut", "verb"), Enter. One that
  already has a lane is shown rather than added twice.
- Automate what was just touched — **[GUI]** **Alt+A** makes (or shows) the
  lane of the last fader, knob, send or plugin parameter moved, in the app or
  in a plugin's own window.
- From the control itself — **[GUI]** right-click a fader, a pan, an `M`, a
  send, or a parameter's name: Automate, or Show Automation when it has a
  lane.
- **[Menu]** "Add Automation Lane…" opens the same search (from the palette
  or a script it still takes a typed name); Remove Lane is in the lane's `▾`
  and its right-click menu.
- With **no track selected**, Shift+A and the menu mean the track the pointer
  is over in the arrangement, else the one whose control was last moved, else
  the one last selected — and select it.
- A plugin's bypass — **[GUI]** right-click the dot beside its name on the
  strip (or the plugin's row): Automate Bypass. The dot wears the lane's
  colour while a lane has it, and a click flips the lane from the playhead on.

**The lane's header** — its name; what it reads at the playhead, in its own
units — **click the number to type one** (`-6`, `-6 dB`, `L30`, `C`, `on`,
`50%`), which sets the lane there; the **R / T / L / W** chip (click for the
four modes, each with a line saying what it does); **on**, which stops the
lane driving its control without losing the curve (the control is yours again
until it is turned back on); `+`; and `▾` — Select All Points, Clear Lane,
Height, Remove Lane. **Drag a lane's lower edge** to make it taller (26 to
320 points; double-click the edge to put it back). A value scale is drawn down
the **right** of every lane, clear of where the song begins: decibels, L / C /
R, a parameter's own units. A plugin parameter's value says **what it is a
number of** — `1.20 kHz`, `35.0 ms`, `-6.0 dB`, `40 %`, or the name of the
choice — from the unit its name ends with or its span implies; a third-party
plugin that gives neither reads as a bare number. With the start of the song
in view, a point and the playhead's ring at time 0 are drawn whole.

**The foot of a fader is off.** A fader, and a gain lane, go down to **−∞**:
the last hundredth of the travel runs from −53 straight down to silence, and
the engine plays nothing at all there. Type `-inf` or `off`. A send is shut at
the foot of its travel too.

**Five tools** — **[GUI]** the strip of pictures over the track headers, keys
**1–5** while the arrangement has the keyboard, and the lane's right-click ▸
Tool. The line, the steps and the shapes land on the timeline's grid when it is on;
the pencil goes where the hand goes.

1. **Pointer** — drag a point (Shift keeps its time, Ctrl its value; with
   several selected they go together and stop at the lane's edges);
   double-click empty lane for a point and a point to remove it; **drag the
   line** between two points to lift it; **Alt-drag the line to bend it**
   (per-segment tension, either way; right-click ▸ Straighten); drag across
   empty lane to **pick out a stretch**.
2. **Pencil** — draw by hand. The stroke becomes what a careful hand would have
   put down: the tremble goes, a line is two points, an arch is three joined by
   bends, and a corner stays a corner. It is worked out as it is drawn, and by
   how large the lane is on the screen: it stays within a few pixels of the
   stroke, so zoom in, or drag the lane taller, to draw something finer. On an
   on/off lane it is where the stroke goes over the middle.
3. **Line** — drag a ramp from one value to another.
4. **Steps** — one held value for each grid cell dragged over.
5. **Shape** — drag a wave over a stretch, from the value pressed to the value
   let go: **sine, triangle, saw, square, duck** (the pump of a keyed
   compressor), **random** (a new held value each cycle) and **drift** (the
   same, glided). One cycle is the grid step, 1/128 to 4 bars, dotted or
   triplet — right-click the tool, or press `5` again to go to the next shape.

While a tool is dragging, the lane shows what it will be and the value under
the pointer.

**A stretch** — picked out with the pointer, or **[Menu]** "Select Loop on
Lane":

- **drag inside it to lift or lower it**, with a short ramp either side so
  nothing clicks — a vocal line up 2 dB, a chorus down;
- the **corner handles tilt it** from that end, the **middle handle squeezes**
  it toward its middle or stretches it away (compress a ride that is right in
  shape and too big);
- right-click — Fill Stretch With (any of the shapes), Flatten to a Value…,
  Duplicate Stretch, Clear Stretch, Copy, Simplify (drawn again with fewer points),
  Paste Here; **[Menu]** "Scale Stretch…" by a typed factor.
- Delete clears it; Ctrl+C / Ctrl+V copy it and paste it at the playhead, onto
  this lane or another — onto a lane of another kind the shape is kept rather
  than the numbers.

**Points** — pressed is selected (Ctrl / Shift adds); arrow keys nudge the
selected ones by a grid step or a small value; right-click one for Value…
(typed), Line / Curve / Step to the next, Straighten, Delete. **[Menu]** also
quantizes them and simplifies them: straight runs are drawn again as the pencil
would, bends and all, where that takes fewer points. Points that were bent or
stepped by hand are left alone, and so are those that are not selected.

**The control and its lane are one thing** — **[GUI]**

- A fader, pan, width, shelf, `M` or send whose lane has it **shows the lane's value at the
  playhead**, in the lane's colour, and moves as the song plays.
- **Moving it by hand moves the ride**: all of it, by as far as the control
  went — or only the stretch picked out, with ramps — as one undo step. (The
  whole ride stops when its highest or lowest point reaches the end of the
  control's travel, so its shape is kept.) Pressing `M` writes the mute from
  the playhead to the next point.
- **A plugin's parameters are the same**: a slider in the plugin's box of
  sliders, and a knob on a built-in's own window, shows what its lane reads at
  the playhead, in the lane's colour, turns as the song plays, and dragged by
  hand trims the ride (or records, in Touch, Latch or Write) as a fader does.
  A plugin's bypass dot likewise.
- A hardware knob bound by MIDI learn sets the control as before and does not
  trim. One bound to a fader now reaches −∞ at the bottom of its throw; a
  binding made before still stops at −60.

**A mixer with motor faders** — **[GUI]** tick its port at *Mixer on* in the audio device
window, and set it to Mackie Control (MC), which most of them speak: Mackie's own, Behringer's
X-Touch, iCON's, and others. Its faders, lamps and displays show the song as it is, whatever
moves it, and go along with a ride. Several boxes are side by side in the order they were
ticked in. It is looked for at every launch, and again when it is unplugged.

- **Faders** are the tracks', or the buses', that the mixer shows, and the master's. From the
  first touch to the last finger off is one undo step. A ride is trimmed as on the screen, and
  recorded in Touch for as long as the finger is on. **Flip** gives the faders what the dials
  have.
- **Arm, solo, mute, select**, with their lamps; Select with Shift adds a track. **Bank** and
  **Channel** go along the tracks; *MIDI Tracks*, *Audio Tracks* and *Busses* leave only
  those, and *Global View* brings all back.
- **Dials**: *Pan*; *Track*, the width; *EQ*, the low shelf and pressed again the high one;
  *Send*, the first send of each track, and pressed again the next; *Instrument*, the
  parameters of the one on the selected track; *Plugin*, its plugins, one of which is then
  picked by pressing its dial. The left and right arrows turn the page. A dial pressed goes
  back to its default, and with Shift it is finer.
- **The displays** have the track's name (or the parameter's) and the value under it, in the
  track's colour on an X-Touch, the meters, and the time in bars or minutes (*SMPTE/Beats*).
- **Transport**: play, stop, record, *Cycle*, *Click*; *Rewind* and *Fast Forward* go bar by
  bar, and with Shift to the markers; the wheel goes by the grid. *Marker* puts one here, and
  F1 to F8 go to the first eight; with Shift they recall mixer scenes. *Undo* (with Shift,
  redo), *Save*, and two foot switches: play or stop, and record.
- *Read*, *Touch*, *Latch* and *Write* are for all lanes of the selected track.

**Follow a sound** — **[GUI]** right-click a fader, a pan, an `M`, a send or a
parameter's name ▸ **Follow a Sound…**, or the same in a lane's `▾` and its
right-click menu; **[Menu]** Automation ▸ Follow a Sound…. A window in which the
lane is drawn from what another track, or the whole mix, sounds like: the bass
makes room for the kick, a filter opens as the singer gets louder.

- **Listen to** any track or bus, or the mix. A track is heard after its effects
  and before its fader, so it may be muted or turned down. **Part**: the whole
  song, the loop, or the stretch picked out.
- **Follow** its loudness, or only that of its **lows** (under 150 Hz), **mids** or
  **highs** (over 4 kHz); how **bright** it is; or its **pitch**, where it plays one
  note at a time.
- **Write to** any lane in the song; the `+` beside it looks for something that has
  none yet.
- The first picture is what is heard, with two lines across it, *Quiet* and *Loud*
  (*Dull* and *Bright*, *Low* and *High*): **drag them**, or type them, and say what
  the lane is to read at each. They begin where the sound and the control
  suggest, and Automatic puts them back there; a fader goes 12 dB down as it gets
  loud. **Swap** turns it upside down. On a mute or a bypass it switches half way
  between the two.
- **Speed**: how long it takes to go up, and to come back. **Drawn** loosely,
  closely or exactly: with fewer points or more.
- The second picture is what **Write** puts on the lane, as one undo step, over that
  part and no more. They are points like any others, and the stretch is left picked
  out, to be tilted, squeezed or lifted.
- It listens by itself as soon as the song is stopped, in a small part of the time the
  song lasts. An edit or Play calls it off, and it begins again afterwards. When the
  song has changed since, the window says so; *Listen Again*.
- Limits: it is written once and does not go on following: after a change to the
  sound, write it again. The window is not kept with the project. A lane of program
  changes cannot follow anything.

**LFOs and macro knobs** — **[GUI]** right-click a fader, a pan, a shelf, a send, an
`M` or any plugin's knob ▸ **Move With**, and pick one there is, or New LFO or New Macro
Knob. They belong to the project, not to a plugin: one LFO moves the filter of a CLAP
synth, a send and a track's volume together, and one macro knob turns all of them. The
panel they are in is **Modulation** at the foot of the window (Automation ▸ Modulation ▸
LFOs and Macros): a card for each, with what it is like on the left and what it moves on the right.

- **An LFO** is a sine, a triangle, a ramp up or down, a square, random steps or a random
  drift. A turn of it takes from 1/32 triplet to 8 bars and follows the tempo, or it goes
  at its own speed, 0.01 to 20 a second. Start is how far into its turn it is where the
  song begins. **One Way** only goes up from where a control is, instead of to both sides.
  **Amount** is how much there is of it, everywhere at once.
- **A macro** is a knob that adds to everything it moves, from nothing at 0 to all of it
  at 100 %.
- **How far each control goes** is beside its name, in per cent of its whole travel, and
  less than nothing goes the other way. **+** with a control's name on it gives the card
  the control that was touched last; × lets go of one; the name shows it on its lane.
- Several can move one control. They move it from where it is: turn the knob and the
  swing goes with it, draw a lane and it swings about the line. The lane shows both, the
  curve that is drawn and where it ends up. Bypassing the lane stops them.
- An Amount and a macro's knob are controls too: right-click one to automate it, to learn
  a knob of a controller for it, or to have another LFO or macro move it. A macro on the
  Amount of an LFO is how deep it goes.
- It is a matter of where the song is and of nothing else: the same at every playing, and
  the same in an export, in a frozen track and in the files of single tracks.
- Automation ▸ Modulation ▸ Move the Last Control Touched with a New LFO; Remove All LFOs and Macros.
- Limits: an LFO stands still while the song does, and is not started again by a note (for
  that there are the synths' own). On a lane that is being recorded they wait until the
  ride is over. Tracks taken to another project leave them behind.

**Hold a value over a stretch** — **[Key]** `Ctrl+Shift+W`, **[Menu]** "Write
the Current Value over the Stretch or Loop": what the control reads now (the
lane at the playhead) is written flat over the stretch picked out, with the
short ramps either side; with no stretch, over the loop, on the lanes that
have points picked out, else the ones set to Touch, Latch or Write, else the
track's only lane. One undo step.

**The mode chip and its verb** — the chip on a lane's header is that lane's.
**[Menu]** "Cycle Automation Mode" steps the lanes that have a stretch or
points picked out, and with nothing picked out every lane of the selected
track together; the status line says which.

**A lane goes with what it drives** — removing a send, or deleting the bus it
goes to, removes that send's lane in the same undo step, and undo brings both
back; so does removing a plugin (its parameters' lanes and its bypass lane),
and a deleted track takes its own lanes.

**Recording a ride** — set a lane's chip to **Touch** (written while the
control is held; let go and it **glides back** to what was there over 300 ms),
**Latch** (keeps writing the last value until stop) or **Write** (writes from
play to stop, touched or not), play, and move the fader, the knob in the
plugin's window, or the bound controller. The ride is **drawn in red as it is
made**, becomes a few points and bends when it ends, as a pencil stroke does,
and is one undo step; it replaces only the stretch it covered. A recorded MIDI
take's controllers, bend, aftertouch and program changes arrive as lanes beside its
notes: for every channel if it was all played on one, and otherwise a lane for each
channel.

**Program changes** — a lane of them goes in steps, reads "25 Nylon Guitar"
(General MIDI's names; numbers alone on channel 10), and takes a typed number from 1
to 128. CLAP and LV2 instruments get the message, VST3 ones their own program
parameter if they have one. The built-in instruments ignore it: which sound
they play is in the document. **After a jump** the last value of every controller
and program before the playhead is sent, so that the pedal, the wheel and the sound are
what they would be had the song been played to there.

**In the piano roll** — the lane under the notes (its menu, in the gutter)
shows any of the track's lanes with the same tools, on the notes' time axis:
CC1 and CC11 drawn with the pencil against the phrase they shape. The five
tools are under the lane's menu there, since the number keys are the note
tools'.

**Clips and lanes** — a lane belongs to its track and stays where it is when
clips move. **[Menu]** Automation ▸ **Automation Follows Clips** (kept with the
project) makes a clip moved along its track — dragged, nudged, sent to the
playhead or the grid — take with it what every lane holds under it, as one
undo step with the move. **A copy takes a copy** (Ctrl+D, Shift-drag, Repeat,
paste — a paste takes what is now where the clip was copied from). **A clip
dragged to another track** takes it to that track's lane for the same thing
— volume, pan, width, shelves, mute, a controller, the wheel, aftertouch — made there if the
track has none; a send's level and a plugin's parameters stay with their
track. **A recording that is stretched stretches what is under it**, so that a
swell stays on the same word. **While a clip is dragged the lanes show where
theirs will land.** Not carried: a clip whose left edge is dragged, a paste from
another project. Insert / Delete Bars always move the lanes.

**How it is heard** — volume, pan, width, shelves, mute and sends are read at every sample
(a line between values 64 samples apart), and volume and mute go through the
fader's own 2 ms glide, read ahead by as much: a fade is a fade and not a
staircase, a stepped gate opens and shuts in under 5 ms without a click and on
the grid, and a bounce is the same to the bit at any buffer size. Plugin
parameters are sent every 64 samples; a controller lane about every
millisecond while it moves, and only when the value sent changes.

**On the master channel** — **[GUI]** its effects are automated too: right-click a knob in
its window or its bypass dot, as anywhere. The lanes are drawn under the last
track, in a row called Master that is there only while it has lanes; its **A**
folds them. Recording a knob in, curves, stretches, and inserting or deleting
time in the song all work on them as on a track's. So are its **own fader, pan,
mute and shelves**: right-click the fader, or **Automate…** in the menu of its name,
or `A` with the master picked. A lane there is on the notes it was drawn over however
late the effects on the master are.

**Fading the song out** — **[GUI]** *Fade Out the Song…* in the menu of the master's
name, **[Menu]** Automation ▸ Fade Out the End of the Song… and Fade In the Beginning of the
Song…: over how many bars, and the master's volume lane goes down to silence by the end
of the last clip, or up from it from the start of the first, in a curve that is heard
as even. It begins from where the fader is, and nothing that rings on comes back after
it. It is five points on a lane like any other, to be dragged from there; asked again, it
takes the place of the fade before it. An export has it, and so do all the meters; the
files of single tracks do not.

**Older projects** — a lane made of automation clips opens as one curve that
reads the same everywhere its clips did. Four things differ from 1.0 and are
pinned by the render corpus (`crates/cli/tests/fixtures/README.md`): a clip at
another speed, and a file at another rate than the session, keep their top (1.0
was 0.4 dB down at 5 kHz and 3.4 at 15); a ride
lands about 10 ms earlier, where it is drawn (1.0 stepped once a block and
glided after); a clip that ended on a point steps back one tick later; and a
lane with points is in charge for the whole song, not only under its clips.

## Plugins & effects

- CLAP + LV2 + VST3 hosting, plus the built-in shelf — **[GUI]** the rack: an
  instrument slot and an insert chain per track, with a picker listing what this
  machine actually has, tagged by format. Its title says which track it is for. What is typed there finds a built-in by what
  it is used for as well as by its name ("voice", "rhodes", "echo", "ducking"), and from
  three letters on the **sounds** that come with the built-ins, by name or heading, under
  the plugins: picking one puts the plugin there with that sound, as one undo. Its window
  opens as it is put in; *Open Its Window* at the foot of the picker turns that off. (A
  chain opens none, nor does what is put in from the window of a split or a graph.)
- Duplicate an effect — **[GUI]** its slot's right-click menu; also **[Menu]**
  "Duplicate Plugin…". The copy goes straight after it with the same
  parameters, state, bypass and side-chain.
- Where they are looked for — CLAP: every folder in `CLAP_PATH`, then
  `~/.clap`, `/usr/lib/clap`, `/usr/lib64/clap`, `/usr/local/lib/clap`. VST3:
  `~/.vst3`, `/usr/lib/vst3`, `/usr/lib64/vst3`, `/usr/local/lib/vst3`. LV2:
  `LV2_PATH`, or lilv's defaults — read as lilv reads it, so an entry written
  `$HOME/.lv2` counts.
- Finding them — **[GUI]** the scan runs **in a child process**, on a background
  thread, the first time a picker opens (`applause-scan`). A plugin that
  segfaults or hangs on load costs itself and nothing else: the child is
  restarted on what is left, that bundle is quarantined in
  `$XDG_CACHE_HOME/applause/plugins.json`, and the picker names it under the
  list instead of leaving the user to wonder where it went. Answers are cached
  by size+mtime, so the second launch starts no process at all. Where there is
  no child to be had they are loaded in the program itself, all but those that
  crashed one before. A plugin the project could not load is tried again when a
  scan finds it.
- The plugin manager — **[GUI]** Settings ▸ Plugin Manager… (`audio.plugins`):
  the whole list rather than the slot you are filling. Search by name, vendor
  or format tag; narrow by format and by instrument/effect; **hide** a plugin
  so no picker offers it again (the user's own list, in
  `$XDG_CONFIG_HOME/applause/plugins-ignored.json` — hiding is not
  uninstalling, and a project that already names it still plays); read what
  could not be loaded and why; and rescan from the same window.
- Rescan plugins — **[Menu]** `plugin.rescan`, which lets the quarantined
  ones out and looks again; **[Headless]** `applause plugins [--rescan]` lists
  what this machine can host, marks the hidden ones, and reports what it could
  not be made to load.
- Insert / remove / reorder / bypass — **[GUI]** (drag a row to reorder).
- Effects for notes — **[GUI]** six built-ins that stand before the instrument
  and change what it is told to play, whatever the instrument is: a built-in, a
  SoundFont or a hosted plugin. They are at the top of the list an empty
  *+ insert* row opens on a MIDI track, and by themselves under "Add an Effect
  for Its Notes…" in the instrument's menu and **[Menu]** Plugins ▸ Insert
  Effect for Notes…. In the mixer they are drawn over the instrument, wherever
  among the effects they were put; several work one after another. What is
  recorded is what you played, not what they made of it, so they can be changed
  or taken away afterwards. An export plays what you heard, to the sample.
  - The window of each has a keyboard over it: a dot over every key held, and
    the keys that are played instead in colour. Presets come with all of them,
    their knobs can be automated and learnt, and they can be bypassed in the
    middle of a note without leaving it sounding.
  - **Arpeggiator** — up, down, up and down, down and up, as played, outside in,
    random or all as a chord, over one to four octaves, from a bar to a 64th
    with dotted and triplet steps. The rhythm is drawn: up to sixteen steps,
    each so loud, a right-click taking one out; it need not fit the number of
    keys held. Swing, gate (past a hundred the notes run into each other), Hold,
    and whether it starts over with each chord, every bar or never. It keeps to
    the song's grid, and a chord that is only just late begins at once; with the
    song standing still the first key begins the time.
  - **Chord** — one key, a whole chord: a button each for sixteen of them, or
    any five notes. *The one that belongs in the key* counts in steps of a scale
    instead, so every key gives the right triad, seventh or ninth, and *From
    song* takes key and scale from what is written. Strummed over up to 200 ms,
    up, down, or in turn as a hand goes.
  - **Scale** — notes that are not in it go to the nearest that is, up, down or
    nowhere; and everything can be moved by steps of the scale, which makes
    thirds that are the right ones.
  - **Note Echo** — up to sixteen repeats in time, fading, each so many
    semitones from the last.
  - **Velocity** — the softest and the hardest, a curve to drag between them,
    unevenness, looseness in time, and a chance for each note to be played at
    all. What falls by chance falls the same way every time that bar is played.
  - **Key Range** — which keys and which strengths get through: drag along the
    keyboard. The rest are left out or moved by octaves, and all of it can be
    transposed. Two tracks with one each split a keyboard.
  - **Write Down What It Plays** — **[GUI]** at the foot of the window of each, and in
    the menu of its row on the strip; **[Menu]** Plugins ▸ Write Down What the Note
    Effects Play, for every track selected. The notes of the track become what its
    effects for notes make of them together, where they were heard, and the effects are
    switched off, with their settings kept. Then they are notes like any others. One
    step to undo. Automation of the effects is followed. What comes after a clip
    (repeats, an arpeggio that is held) goes in the clip before it, made longer; an
    arpeggio that is held ends with the song. A note that begins where the one it was
    made of does keeps its slides, words and the rest, but an arpeggio's have none.
    Linked clips are no longer linked. Muted notes and clips stay as they are.
- Move or copy to another track — **[GUI]** drag a row onto another strip's
  box, the master channel's included; **Shift** copies. While it is held the row it left is a dashed hole,
  the gap it would land in opens with its name in it, and the pointer says
  Move or Copy; a box it cannot go in shows the no-drop cursor. An effect goes
  in any chain, an instrument only in a MIDI track's instrument slot. A move
  keeps the processor (its automation lanes and MIDI bindings go with it to
  the new track); a copy is a new one with the same patch. The running
  plugin's state is taken first, so what arrives sounds like what left. One
  undo step either way.
- Parameters — **[GUI]** a generic editor window: one slider per parameter, with
  the plugin's own units. Moving one is **heard immediately**: the value goes to
  the running instance over the control ring, which is the only path to it,
  because a compiled program does not carry parameter values. A parameter whose
  values have names (a mode) is a **dropdown** instead, one named Off/On a
  **checkbox**, and one with groups or more than 24 names (a SoundFont's
  presets) a button that opens a **browser**: the groups down the left with
  how many each holds, the chosen group's names across the right, a search
  over all of them, and it stays open while you try one after another; `<` /
  `>` beside it step through. A plugin that groups its parameters gets a
  heading over each group. Right-click a parameter's *name* to automate it or
  learn a CC.
- Faces for the built-in effects — **[GUI]** a built-in effect's window is a
  picture of what it does to the sound going through it, with knobs under it.
  Whatever the picture shows can be dragged in it. A drag is one undo step, is
  heard at once and is recorded into automation like a slider's; double-click
  puts a control back; the wheel turns it and Shift is fine; right-click has
  Reset, Type a Value, automate and MIDI learn. "Sliders" at the top right goes
  to the list of every parameter, for that kind of effect, until it is pressed
  again. At rest and in silence a face draws nothing.
- Duck under another track — **[GUI]** right-click a track ▸ *Duck Under* ▸ the other
  one, or *Duck Under Another Track…* under Track ▸ Plugins: it is turned down each time
  the other sounds, as a bass makes room for a kick. That is a Compressor at the end of
  its effects with its side-chain set, to be opened and turned like any other, and one
  undo step for all the selected tracks. Of a track that plays a whole drum kit **only
  the lows** are listened to, and the row says *The Kick of Drums*: on the built-in kit
  the kick takes the bass down by 11 dB, the snare by 3 and the hats not at all.
- Chains of effects — **[GUI]** several effects put on a track **at once**, as one
  undo step: *Chains*, beside *Effects* at the top of the window that "+ insert"
  opens, or *Insert a Chain of Effects…* under Track ▸ Plugins. **Twenty-two come
  with the program**: for a voice (*Lead Vocal*, *Tuned Pop Vocal*, *Backing Vocals*,
  *Speech*, *Voice on the Telephone*), drums, bass, guitars and keys, two worn and
  echoing ones, and three for the whole mix (*Mix Together* while mixing, *Ready to
  Publish*, *Loud Master*). Each is made of the built-in effects with sounds from
  their own preset lists, so everything in it can be opened and turned; hover says
  which. They are set to leave a track about as loud as it was, apart from *Speech*
  and *Loud Master*, which are for loudness. Typing in the picker finds them among
  the effects too ("vocal", "master", "guitar"). **Your own**: *Keep This Track's
  Effects as a Chain…* at the bottom of the same list (or *Keep the Selected Track's
  Effects as a Chain…*) keeps what is on the track by name, on this machine, for every
  song: plugins that are not built in and what is in the parts of a Split included,
  but not which track a side-chain listens to. They are listed first, under *Yours*,
  with a *Delete* each. A chain goes where the picker was opened: at the end, on a
  part of a Split, or in place of the effect that was clicked; effects for notes are
  left out on a track without notes. Chosen by what presets are for and by level on
  made-up sounds; nobody has listened to them yet.
- Presets that come with the built-ins — **[GUI]** the first rows of the
  presets button, over the ones saved here; the button is named for the one that
  is on. "Reset Everything" is at its foot: as a new one is.
- Presets you saved are among the sounds of their plugin — **[GUI]** in the list
  of sounds at the top of each instrument's window they stand first, under
  *Yours*, and the arrows beside it go through them as well (in the chip synth and
  the speech synth they are in the list only). The box says the name of the one
  that is on, and "…, changed" once something is turned. *Save Preset…* suggests
  that name again for one of your own, with *Overwrite*, and "… 2" for one that
  comes with Applause. *Rename* is in the presets menu. Where a plugin is chosen,
  three letters of a saved preset's name find it, for other makers' plugins too, and
  put the plugin there with that sound; the plugin's own name lists all you saved
  for it.
- What each effect can do beyond what it always could. All of it is off in an
  old project, which renders to the same bits as before, whatever moves in it.
- On a track that has gone silent an effect does less, not more: what is left of
  a sound is nothing once it is 750 dB down, whatever the plugin, so that no
  filter goes on working with numbers a processor is slow with; and the Reverb,
  the Delay, the Saturator and the machines below stop altogether once there is
  nothing in them, and are heard to be no different for it.
- The instruments' effects, on any track — **[GUI]** in every picker, beside the
  other built-ins. Each is the instrument's own code with its own numbers, has a
  face, and costs nothing while nothing goes in:
  - thirteen of the semi-modular's: Juno Chorus, Dimension, String Ensemble, BBD
    Flanger, BBD Delay, Tape Echo, Spring Reverb, Plate Reverb, Phaser, Rotary
    Speaker, Ring Modulator, Frequency Shifter, Drive — with *Quality* and
    *output*. 0.2 to 0.9 % of a core each. *Hiss* and the ring modulator's *leak*
    begin at nothing here.
  - Guitar Amp: the string instrument's *Amp* page (gate, boost, distortion,
    octave, wah, nine amplifiers, cabinets and the microphone) with *input* and
    *output*, and seven presets. 2 %.
  - Room: the room the strings and winds play in. 0.1 to 0.5 %.
  - Drum Bus: the drum machine's drive, glue and room, and four presets. 0.2 %.
  - Section Chorus: PolySynth's, one knob. 0.2 %.
- What glides when a parameter moves, in a built-in effect:
  - **Glides** (20 to 80 ms): a knob, a slider or a handle while the pointer
    drags it or the wheel turns it, from the second frame or notch on.
  - **Lands at once**, as always: automation lanes, a bound controller (so that
    it sounds the same when it is played back), presets, undo and redo, typed
    values, a reset, the values a project opens with. A bounce, an export and a
    freeze begin where the knobs are, also in the middle of a drag.
  - In an effect that uses one of its *newer* parameters everything glides, a
    lane too: there is no old sound to keep, and those ways through would click.
- The abilities:
  - *Equalizer*: eight bands of any shape, up to 48 dB an octave, on the middle,
    the sides or one channel, each able to follow the sound or a
    side-chain; another track laid over this one, with "Make room" where the two
    collide; listen to one band alone.
  - *Compressor, gate*: knee, mix, auto make-up, peak or RMS, a filtered and
    audible key; hysteresis and hold for the gate.
  - *Limiter*: nothing over the ceiling, between the samples either. See below.
  - *Multiband Compressor*: three or four bands, turned down above one line and
    up below another. See below.
  - *Split*: the sound in bands, or in middle and sides, with effects of its own
    on each. See below.
  - *Transient Shaper*: how hard a sound begins and how long it rings. See below.
  - *Delay*: in time with the song, each side its own, ping-pong and cross,
    cuts and drive in the loop, sway, width, ducking, freeze. And *Morph*, from
    echoes to a reverb. See below.
  - *Reverb*: Room, Hall and Plate beside Classic: pre-delay, a decay each for
    the bottom, the middle and the top, walls against tail, sway, freeze, cuts.
    And three more. See below.
  - *Convolution Reverb*: 38 modelled places and 12 speakers, or a file of your own.
  - *Filter*: 24 dB, drive, follows the sound or a side-chain, sweeps freely or
    in time. The plain low pass only has the picture.
  - *Saturator*: five curves, tone, "only above", auto gain. *Oversample* bends
    without false tones, for a fifth of a percent of a core, and is four
    samples late, which is made up for on every other track.
  - *Chorus, flanger*: up to four voices a side (chorus), negative feedback,
    shapes, sync, the sides apart, cuts, width.
  - *Stereo tool, gain*: levels for the middle and the sides, bass to mono, swap,
    flip, listen to one part alone; a goniometer and the correlation.
  - *Glitch*: what is played, cut into slices on the beat and something done to
    each (below).
  - *Granular*: a cloud of grains cut from the last seconds (below).
  - *Vocal Tune*: a voice drawn to the notes of a scale or of another track. See
    below.
  - *Vocoder*: a voice on a synth. See below.
- **Limiter** — **[GUI]** in every effect picker. It is never put anywhere by
  itself, the master included.
  - The picture is the last six seconds: what went in as it came, what came out
    in front of it, and from the top how far it was turned down. The dashed line
    is the level it is taken down from: pull it down for more *gain*. The line on
    the right is the *ceiling*, in dBTP.
  - How it goes about it: *Clean* (gently, and a bass note is not bent), *Punch* (a
    short dip for a drum) or *Loud* (hardly longer than the peak itself, and the
    roughest). *Look-ahead*, *release*, *Auto* (quickly after one peak, slowly
    after many), and how far both sides are *linked*.
  - *Soft clip* rounds the highest peaks off first, from so many dB over the
    ceiling.
  - *What is taken* plays only what it takes away; *At the level it was* turns the
    result down by the gain, to compare.
  - The numbers on the right are of what comes out: the loudness of the last
    three seconds and since it began, in LUFS, and the highest level between the
    samples. They are measured while the window is open; *Begin again* starts them
    over.
  - What is under the ceiling comes out exactly as it went in. It is 5.3 to 6.4 ms
    late whatever is set (6.3 ms at 48 kHz); the other tracks wait for it. 0.3 % of a core
    while it works (0.45 % with the soft clip), next to nothing while nothing is
    over. It adds no dither: writing a 16-bit WAV does that.
  - 13 presets.
- **Multiband Compressor** — **[GUI]** three bands or four, over the spectrum.
  - In each band the solid line is the level above which it is turned down and the
    dashed one the level below which it is turned *up*; both are dragged, as are
    the edges between the bands. The grey line is where the sound in the band is
    and the coloured one where it was put. Click a band for its knobs; **S**, **M** and
    **B** over it are hear alone, mute and leave as it is.
  - Beside it is the picked band as what comes out for what goes in. The two ends
    of the line are dragged for the two ratios.
  - For all the bands: *input*, *depth* (how much of the turning is done), *time*
    (every attack and release longer or shorter), *knee*, *up at most*, *lets be*
    (what is quieter than this is not turned up, so that silence stays silent),
    peaks or average, *link*, *output* and *mix*.
  - A side-chain works each band by what the other track has in it.
  - The bands add up flat, and *mix* does not comb. No latency. 0.4 % of a core.
  - 13 presets. "Over the top" presses every band from both sides until it is all
    but one level: 24 dB between a loud part and a quiet one become about 8.
- **Split** — **[GUI]** takes the sound apart, lets other effects work on a part of
  it, and puts it together again. In two, three or four bands; into its middle and
  its sides; or into left and right.
  - Any effect goes on any part, plugins from outside too, as many as you like, and
    a split may be in a part of another. Effects for notes may not: they work
    before there is a sound.
  - In the mixer strip each part has a line under the split in its own colour, with
    its effects under that. Click the line to add to the part. Drag an effect onto
    the line, or among the part's effects, to put it there, and onto "+ insert" to
    take it out; Shift copies. A split is moved, copied, duplicated and removed with
    everything in it, to another track too, automation included when it is moved.
  - In its window the crossovers are dragged on the spectrum. Each part has its
    *level*, a meter, **M** and **S**, and its effects: click one to open it, the dot
    to switch it off, "+ effect" to add one.
  - With fewer parts than before, what was on the ones that went is kept, is not
    heard, and is there again when they are. The window says so.
  - The effects on a part are automated, learnt, given a side-chain and seen in the
    Visualiser like any other. The Visualiser has a card for each part that has
    something on it.
  - No latency of its own. The bands add up as loud as the sound was at every
    frequency, but its phase is turned near a crossover, so it should not be mixed
    with a copy of the sound that was not split. Middle and sides, and left and
    right, are exact.
  - Where the effects on one part are later than those on another, the others wait:
    also for one that is oversampled there. The split itself cannot be oversampled.
  - Bypassed, it lets the sound through as it came, and what is on its parts is
    skipped.
  - 7 presets, which set how it splits and put no effects on the parts.
- **Noise Remover** — **[GUI]** right-click a recording ▸ *Take Out Steady Noise* (also
  **[Menu]** Clip ▸ Recording), or from any effect picker: hiss, a hum, a fan, whatever is
  there all the time, turned down under what is not.
  - It listens to the recordings on the track for the moments with nothing but noise in
    them, and an effect that knows that noise goes before the track's others. It needs a
    second or two of them, and says so where there are none. The recording itself stays as
    it is, and the noise learned is kept with the song.
  - The window draws what goes in, what comes out and the noise by frequency. *Learn the
    Noise* listens again, after a change of clip gain, say. *By* is how far it goes down:
    less sounds more natural. *Smooth* keeps what is left from chirping; turn it down for
    what is plucked. *What is taken* should have only noise in it.
  - It is 43 ms late at 48 kHz, which the mix makes up for: turn it off while you sing
    through it. 0.6 % of a core. 4 presets, which leave the learned noise alone.
  - In a test with hiss and a hum under three notes, the noise between them went down by
    14 dB when asked for 14, that under them by 11, and the notes' overtones stayed within
    half a dB. It does not follow a noise that changes, such as traffic, and has not been
    tried on real recordings. A project with one in it does not open in a version from
    before it.
- **De-esser** — **[GUI]** in every effect picker: turns what is sharp in a voice down for
  as long as it is sharp.
  - It goes by how much there is over a frequency beside how much there is under it, and
    not by how loud the voice is, so a line sung softly needs no other setting. What is not
    sharp comes out as it went in, to the bit.
  - The picture is the last four seconds: how sharp the voice was, and from the top what
    was taken. Drag the line across to where a sound begins to be too sharp.
  - *At most* is how much may go before a voice lisps. *What is high* turns down a shelf,
    *All of it* the whole voice. *What is taken* lets you hear that by itself: there
    should be an "s" in it here and there, and no words.
  - No latency, 0.2 % of a core. 7 presets, two of them for guitar strings and cymbals.
  - On the built-in singer's "she sells sea shells" the "s" came down by 3 dB or so as it is
    set at first, and the vowels by nothing. It has not been tried on real singers. A
    project with one in it does not open in a version from before it.
- **Transient Shaper** — **[GUI]** *attack* and *sustain*, up or down by as much as
  24 dB. It goes by how a sound moves and not by how loud it is: there is no
  threshold, and a soft hit is shaped like a hard one.
  - On the left is a hit before and after; drag its beginning or its tail. On the
    right are the last three seconds as a wave, before and after, with how far it
    was turned over them.
  - *Low and high* shapes the two apart, from a *split* you choose. With *All of it*,
    the cuts under "What it hears" make it go by only part of the sound: by the
    kick in a loop, say.
  - How long a beginning is, how slow a tail may be, and how small a change counts.
    *Clip* rounds off what the attack makes too loud, and nothing comes out over
    where it is set. *Oversample* clips without false tones instead, four samples
    late, and loud parts can go a little over: 1 dB when they are 3 dB too loud, 4
    when they are 12.
  - No latency unless *Oversample* is on, and nothing at all is changed while both knobs are at nothing.
    0.25 % of a core, 0.35 % in two.
  - 14 presets.
- **Delay: Morph** — **[GUI]** one knob beside *mix*, from echoes to a reverb. At
  nothing the delay is what it always was, to the bit.
  - Up to about 40 % the echoes blur where they are, to both sides of the beat, and
    each leaves some of itself in a tail when it comes round. Further on what is
    played goes into the tail at once too, and at 100 % there is only a reverb.
  - It is as loud, and takes as long to die away, wherever the knob is. *Time* is how big
    the room is and *feedback* how long it rings, so a reverb set to a beat follows
    the tempo. Cuts, sway, width, duck and freeze work on all of it.
  - It can be automated: it goes there and back without a click.
  - The picture draws the echoes as wide as they are blurred, with the tail behind.
  - Three presets: Echoes in Fog, Dissolving Ping-pong, Hall in Time.
  - 0.8 % of a core more while it is in use. How it works is in
    `crates/dsp/notes/morph.md`.
- **Reverb: Smooth, Two rooms and Box** — **[GUI]** three more in the row of modes,
  each with the knobs the others have and some of its own beside them. A project
  made before sounds as it did.
  - *Smooth*: twice as many lines as the Hall, and what wanders is how they are
    mixed and not how long they are. A held note stays in tune in it: at 880 Hz
    and *Sway* half way what is left of one is 7 cents wide, where the Hall's is 34. For pianos,
    strings and long tails. The lowest notes gain least, and with *Sway* all the way up a
    220 Hz note is wider than in the Hall.
  - *Two rooms*: the first dies away in *time*, and through a *door* a second
    is heard that rings for *2nd time*. The picture draws the bend in the middle of the
    sound, to within about 5 dB. Shut, there is only the first; wide open, they are nearly one.
  - *Box*: a room with six walls, 2.6 to 26 m across. *Shape* goes from nearly a cube to a
    corridor, *distance* is how much of it is between the listener and the sound, and *rough* is
    how the walls scatter: bare ones flutter. The first six echoes come when and from the side
    they would in that room. How long it rings is still set by *time*, not worked out from the walls.
  - A small Box or a small first room that rings for seconds has a pitch of its own; more *Sway* helps.
  - 0.8 % of a core for the first two, 1.2 % for the Box, where the Hall takes 0.6 %.
  - Six presets: Piano in Tune, Endless Strings, Church Next Door, Snare Down the
    Hall, Live Room, Bare Corridor. What was tried and measured is in
    `crates/dsp/notes/reverbs.md`.
- **Convolution Reverb** — **[GUI]** a place, or a loudspeaker, as what it makes of a
  single click, and everything put through it as if it were made of clicks.
  Without latency. **What it comes with is modelled**, none of it recorded: six
  rooms, five halls, four churches, four plates and foils and two springs, a
  tiled bathroom, a stairwell, a tunnel, a car, a water tank and a wardrobe, a
  forest, a canyon, a slapback and a courtyard, and some there are not (gated,
  reversed, a cloud, glass, the open strings of a piano). Speakers: a guitar's
  1x12 and 4x12, each at the centre of the cone and at its edge, a practice amp,
  a bass 8x10, a kitchen radio, an old wireless, a telephone, a megaphone, a
  laptop and a station announcement. For a speaker turn *Mix* all the way up; its presets are.
  Every one of them is the same on every machine, to the last bit.
  - Which place — **[GUI]** the box over the pictures lists them by family, and
    the arrows beside it go through them one by one, also while it plays: one
    fades into the next.
  - A file of your own — **[GUI]** "Load…", or any sound file let go over the
    pictures, from the sidebar or from the desktop's file manager. One channel, two, or four (left to left, left to right,
    right to left, right to right), up to ten seconds. The silence it begins with
    is left out unless *Trim start* is off; it is made as loud as the rest and
    resampled to the session. The project keeps a copy, loading one is a single
    step to undo, and a file that is not there is named in the window and in the
    report of missing files.
  - The picture on the left is the click dying away: time to the right, pitch
    upwards, brighter is louder, and a line for how loud the middle of it is. The
    dot is where the reverb is now. **Drag** the straight line for the decay, the
    top of the left edge for the pre-delay, the bottom of it for how much of the
    beginning is left out, and the far end for where it is cut off.
  - The one on the right is how long each pitch lasts, in seconds, with how long
    it would without you in grey. Drag the two points for how long the bottom and
    the top last and what counts as either, and the edges for what is cut off
    below and above.
  - *Size* (half to twice; slower is longer, and lower), *Reverse*, *Start*,
    *Fade in*, *Length*, *Early, late*, *Decay* (a tenth to twice), *Low* and
    *High* with the pitch each begins at. These change the response itself, which
    is worked out again beside the sound and faded over to within a tenth of a
    second or so. They can be automated; a render waits for each, so that two
    renders are the same.
  - *Pre-delay*, freely or as a note (half a second at most; a note that is
    longer is halved until it fits), *Input* stereo or mono, *Low cut*, *High
    cut*, *Width*, *Sway* (the tail wanders a little, so that no pitch rings on),
    *Duck* (it makes way for the sound it is made of), *Mix*, *Output*.
  - Thirty-three presets, each about as loud as what it is put on. The speakers
    cannot be so on everything, since they cut away the bottom: a radio is some
    4 LU quieter than a mix with a bass in it and 3 LU louder than a chord.
- **Glitch** — **[GUI]** cuts what is played into slices, in time with the song,
  and does something to each: *Reverse*, *Repeat* (up to 32 times, quickening or
  slowing, each higher, lower or quieter than the last), *Tape stop*, *Tape
  start*, *Spin back*, *Half speed*, *Double speed*, *Pitch jump* (anywhere, or
  to semitones, fourths and fifths, or octaves), *Shuffle* (another of the last
  few slices), *Gate*, *Crush*, *Filter*, *Comb*, *Pan*, *Silence*. No latency:
  a reverse is of the slice that has just gone by.
  - **Chopping** is one line under the picture, from a bar to a 128th: drag along
    it, wheel over it, automate it, or let something move it. *Feel* makes the
    slices straight, triplets, dotted, or all of them along the one line;
    *swing* of sixteenths or eighths; *start* takes each slice from further in;
    the grid starts over every one, two or four bars. A slice can also begin on
    a hit, in the sound or in the side-chain. **Hold** goes round in the slice
    that is playing for as long as it is on, and **Reverse all** turns every
    slice round whatever else is done to it: both for playing with, and both can
    be automated.
  - **Left to chance**: a bar for how many slices are touched and one for how
    often each treatment comes up among those, with what share of all the slices
    that makes written over it. *Amount* and *vary* say how much; *seed* and
    *Another* throw again; *comes round* repeats the same throws every so many
    bars. What falls where depends on the place in the song and the seed and on
    nothing else, so the song plays the same every time, from wherever it is
    started, and a bounce is what was heard.
  - **Drawn**: up to 32 steps of any length from a bar to a 32nd. Pick a
    treatment in the row over them and draw: as high as there is to be much of
    it, Shift for the height alone, "None" to rub out, a click under a step to
    tie it to the one before. A stroke is one thing to undo, and the steps are
    saved with the project and with a preset. A step longer than the chop is cut
    into slices of it. *Steps kept* lets some go by.
  - **Each slice**: *smooth* (how long one takes to give way to the next; at none
    it clicks, on purpose), fades with a curve, *length*, pitch, tone, pan.
  - **What moves what**: an LFO (free or in time), a lane of up to 32 levels drawn
    by hand, a follower of the sound or the side-chain, and chance. Drag a chip
    at the bottom on to a knob, or pick from the list under its `+`; six at
    once. The chop, how many, amount, repeats, pitch, tone, filter, length,
    start, pan and mix can be moved.
  - The picture is the last one or two bars, each slice in the colour of what was
    done to it over what the sound was, with the playhead going over them. Click
    one for that treatment's controls.
  - 21 presets, from a few reversed notes to nothing left standing.
- **Granular** — **[GUI]** up to 64 grains at once, of 5 to 500 ms, cut from the
  last six seconds: *how far back* (seconds, or in time with the song), *spray*,
  how many a second or one every so much of a bar, *jitter*, *reversed*, five
  *windows*, width, *uneven*; *pitch* with a *spread* that lands anywhere, on
  semitones, octaves, fifths, a chord or a scale; *feedback* through a low and a
  high cut, which however far it is turned does not run away; *smear*, from
  grains that run into one another to a tail; and an LFO for how far back,
  pitch, size and density. **Freeze** holds the tape: every grain from then on is
  cut from what was on it, and what was playing gives way to that a grain at a
  time. A grain has all of the tape in it up to 18 kHz. No latency, and seeded as
  Glitch is.
  - The picture is the tape with the grains on it as they sound: where they are
    read, how high, how loud, which side and which way. The box is where they
    may be cut from and how far they may be transposed: drag its two rings.
  - 20 presets, from a little haze to nothing but dust.
- **Vocal Tune** — **[GUI]** in every effect picker. One voice at a time: a chord
  sung into it goes by as it is.
  - The picture is the last four seconds over the notes: grey as it was sung,
    coloured as it came out, the blocks behind them the notes it was drawn to. The
    top left says it in letters and hundredths of a semitone.
  - *Early*, *Modern* and *Robot* are three ways to make the voice again.
    - *Early* cuts the voice into its cycles and sets them closer or further
      apart. With *formants: go with the pitch* a higher note is a smaller mouth as
      well, as it was in the nineties; at *retune speed* 0 the steps are heard.
    - *Modern* takes the spectrum apart, and puts the harmonics on the new note
      under the shape the mouth gave them. Shifted by five semitones the resonances
      stay where they were.
    - *Robot* puts that shape on a buzz at the note: *bright*, *saw*, *square*, *dark*
      or a *whisper*; up to five of them, *detune*, *width*.
    In all three, what has no pitch (an S, a breath, a click) is let through
    exactly as it was; the robot has some noise there instead, by *hiss*.
  - *Retune speed* (0 to 400 ms), *humanise* (a held note keeps its drift), *flex*
    (as near as this is left alone), *note glide*. The voice's own vibrato more, less
    or the other way up, and another on top of it with *rate* and *after*.
  - *Formant* a bigger or a smaller mouth on the same note, ±12 semitones; *throat*
    only its lower end; *breath*.
  - **The notes**: a key and one of 26 scales; click the keys of the octave to take
    a note out or put one in, Alt-click to leave alone what is sung there. *From
    song* takes the key the song is in at the playhead. *Octave*, *transpose*, and
    the *reference* from 400 to 480 Hz.
  - **Notes from the side-chain**: choose a MIDI track and it sings what the track
    plays, in the octave it is played in or in any. The track needs no instrument.
    With none played: the scale, the voice as it is, or the last note.
  - **Harmony**: up to four more voices, each a third, fourth, fifth, sixth or
    octave away in the scale, on the same note, or on a note that is played. Drag
    them about for level and side. The robot sings the chord that is played
    instead, up to eight notes of it.
  - It is late by 26.7 ms (29.0 at 44.1 kHz), the same for all three characters,
    and that is made up for in the song. *Playing live* halves it to 13.3 ms, for
    singing along to. The plugin is made again when that is changed, so it is
    nothing to automate.
  - 1 % of a core (*Early* 0.4 %, *Robot* 1.7 %, with four harmonies 2.3 %, all at 48 kHz),
    0.1 % while nobody sings. 30 presets.
- **Vocoder** — **[GUI]** 8 to 40 bands, *analogue* or *crisp*.
  - Put it on the synth and choose the voice as the side-chain (*Side-chain
    speaks*); or on the voice with the synth as the side-chain (*Side-chain plays*);
    or on the voice with the *built-in synth*, which plays a chord you set, or the
    notes of a side-chain's track. *Mute* beside it mutes that track, which speaks
    here all the same.
  - The picture is the bands: the voice in grey, what is let through in colour.
    Draw over them for how loud each may be; Shift draws a straight line, a double
    click puts one back, and the right button has some ways to do all of them.
  - *Formant* moves the mouth by up to two octaves, *spread* puts every other band
    on the other side, *freeze* holds it, *even synth* brings up what the synth has
    little of.
  - Consonants: *hiss*, or the top of the voice's own.
  - No latency. A side-chain that comes late is waited for without being asked. *Wait*
    keeps its own track back by up to 100 ms more, and the song waits with it. Songs made
    before side-chains were waited for may have it set for that: put it back to nothing.
  - 0.7 % of a core with 16 bands, 1.5 % with 40 crisp ones, 1.6 % with the synth in
    it as well, 0.05 % while nobody speaks. 17 presets.
- In time with the song means at the song's place: the same bar sounds the same
  however it was reached. Built-ins are told through `Plugin::set_song`, as
  hosted plugins are. A "bar" in a list of lengths is four quarter notes.
- The top of a plugin's window — **[GUI]** bypass, presets and how loud the
  plugin is: what comes out of an instrument, and what goes in against what
  comes out of an effect. A narrow window shows only what comes out. Up to 64
  points are heard at once, shared with the visualiser; a meter that is not
  being listened to says so, and does not show silence.
- A keyboard under every instrument — **[GUI]** lights with whatever the
  instrument is handed (the timeline, a MIDI keyboard, a note being drawn, a
  preview through the track), brighter for harder, scrolls to where the notes
  are, and comes with the sound when the mix is running late. Press a key to
  play it, harder nearer its front; drag to slide. A track of drums has pads,
  named by the track's drum map. Preferences ▸ "A keyboard under each
  instrument" turns it off. Sixteen instruments are lit at once. A plugin's own
  names for its notes are not used.
- An editor with more than four columns has a **[GUI]** button per section along
  the top that scrolls to it, and a row does not repeat the name of the section
  it is under ("decay" below "Kick"; an automation lane still says "Kick
  decay").
- Editor layout — **[GUI]** Preferences ▸ "Plugin editors show their
  parameters in columns" (this machine's setting, on by default): the rows are
  packed into side-by-side columns of at most 22, sections kept whole where
  they fit, and the window shows up to four columns before it scrolls
  sideways, so a 200-knob synth stays a window rather than the screen. Off,
  one long resizable list.
- SoundFont player — **[GUI]** a built-in instrument for `.sf2` and `.sf3` banks.
  Banks in `soundfonts/`, `sounds/sf2/` or `sounds/sf3/` under the XDG data folders
  (`~/.local/share`,
  `/usr/local/share`, `/usr/share`) are in the instrument picker by file name,
  tagged `SF2`; any other file is **[GUI]** "SoundFont file…" at the foot of
  the instrument picker, or **[Menu]** "Load SoundFont…"
  (`plugin.load-soundfont`), both a file browser. On a track already playing a
  bank, the same action (and the editor's **Change…** beside the file name)
  swaps the file and keeps everything else — the patch, its automation, its
  bindings — as one undo step. The editor has: the preset (bank:program and
  name, browsed a bank at a time); **bank modulation** — on by default, the
  bank's own two LFOs, modulation envelope and low-pass filter, plus SF2's
  standard mod wheel and aftertouch → vibrato, play under everything below;
  off, only this player's modulation does; volume, transpose — either
  **remapping keys** (a multisampled instrument plays its other samples) or a
  **pitch shift** of the same samples — tune and velocity sensitivity; **Poly / Mono /
  Legato** voicing with **portamento** (off, always, or only between
  overlapping notes) and the bend range; the **amp envelope**, from the
  bank's own zones or a custom ADSR; a **filter** (LP/HP 12 and 24 dB, BP) with
  its own ADSR, envelope amount, **key tracking** and velocity; a **mod
  envelope** and **two LFOs** (five shapes, rate, fade-in, free or retriggered);
  and a **four-slot mod matrix** from mod env, LFOs, velocity, mod wheel,
  aftertouch, key or random to pitch, cutoff, resonance, volume, pan or either
  LFO's depth. What a bank says of its own that velocity or the key does (its
  *modulators*) is followed for each note: a filter opened by how hard a key is
  struck, a velocity curve of its own, a slower attack for a soft note. The filter
  and the LFOs among it go with bank modulation, and velocity sensitivity scales
  the bank's curve as it does the usual one. What a bank routes from a controller,
  say a CC to its filter, is not followed. An `.sf3` (samples packed as Ogg Vorbis) is
  unpacked into memory when it is loaded, a second or two for a whole General MIDI
  set. To get at what is inside a bank, see *SoundFonts, opened* (under the browser)
  and *From a SoundFont* (under the sampler). A sound played far from the key it was recorded at is as clean as at its
  own: what is not in the recording is 90 dB under it. A voice takes 0.2 % of a
  core, and 0.3 % two octaves up. *Quality* gives that up for less work or for
  another sound (see *How a recording is resampled*). A bank is referenced by path, like a
  CLAP bundle, not copied into the project.
- **PolySynth** — a built-in instrument, and what a new MIDI track gets: two
  oscillators, a sub and noise, a filter, three envelopes, two LFOs, an
  arpeggiator and sixteen things that can be moved by something. **[GUI]** its
  window is one page, read from the top down: what makes the sound, what shapes
  it, how it is played. A knob that would do nothing as things are set is not
  there (one copy has no detune, a saw no width). The pictures are controls too:
  drag a wave from one to the next, the filter by its ring, an envelope by its
  corners. Everything has a knob, fader or number as well, and *Sliders* at the
  right has every parameter in a list.
  - Sounds — **[GUI]** 68 in the *Sound* list, by family (bass, lead, keys,
    pluck, pad, strings, brass, bells, arpeggios, effects), with a step either
    way; all as loud as one another. One click, one undo. Also in the window's
    Presets menu.
  - Waves — **[GUI]** each oscillator goes from sine through triangle, saw and
    square to pulse without a jump, with its own octave, semitones and cents
    beside its name. Oscillator 2 can be restarted by 1 (*Sync*), push it about
    (*fm*) or be multiplied with it (*ring*).
  - Unison — **[GUI]** each oscillator has up to eight copies of its own, with
    their own detune and spread; the little picture is where they are.
    Oscillator 2 has as many as 1, and the same, until its *unison* is turned up
    from *as 1*.
  - Mix — **[GUI]** five faders: both oscillators, ring, sub, noise. The sub's
    wave and octave and the noise's colour are under them while they are up.
  - Filter — **[GUI]** Low 12, Low 24, Ladder, Band, High, Notch, with drive
    before it, over the spectrum of what comes out. While a note sounds, its
    curve is drawn where the envelope, the key and the velocity have it. *Low
    cut* takes out what is under it, with any of the six; its ring is at the
    left of the picture. *fm* has oscillator 2 move the cutoff as fast as it
    goes itself, whether or not it is heard.
  - What moves by itself — **[GUI]** the amp's envelope, the filter's, a third
    one and two LFOs share one box, a tab each. An attack is up to 10 s long, a
    decay and a release up to 20 s. A new one's release is 50 ms; a project from
    before, that never said, keeps the 250 ms it had. The level a note is held
    at is the point between decay and release, as in every picture of an
    envelope: no line is drawn for how long it is held. An LFO goes at a rate of its own
    (*Free*), in time with the song (*Song*), an eighth to sixteen times as fast
    as the note (*Note*), or as a tone of 20 to 1 000 Hz (*Tone*). With the last
    two, what it moves follows every sample of it.
  - What moves what — **[GUI]** drag one of those tabs, or a chip from the
    bottom row (velocity, the key, the modulation wheel, pressure, a note's own
    bend, chance), on to a knob, a fader or a picture. A click on a chip, or
    *Connect to…* for the tab that is open, has a list of all it can move. The
    knob gets a ring in the chip's colour, and the bottom row a tag: drag that
    for how much, the × to pull it out. Sixteen at once.
  - What makes a sound moves things too — **[GUI]** *Oscillator 1*, *Oscillator
    2*, *sub* and *noise* are chips themselves, dragged and listed like any
    other. While one is carried, an oscillator's picture has two places for it:
    its wave, and its phase (which is what most synths call FM). It pushes
    whether or not it is heard, so its level stays where it is wanted in the
    mix, and what it moves follows every sample of it. One may push itself, or
    two each other. Only the detunes cannot be moved so quickly, and get the mean
    of it.
  - Voices — **[GUI]** Poly, Mono, Legato or Arp, glide, bend range, drift, one
    to sixteen voices. *width* puts one note to the left and the next to the
    right (not in Mono or Legato, which stay in the middle).
  - Arp — **[GUI]** plays the keys that are held one after another: up, down, up
    and down, as played or by chance, over one to four octaves, in steps from
    1/32 to 1/2, each held for so much of its step. While the song plays the
    steps are on its grid; standing still they start with the first key. The
    pedal holds the chord.
  - Graph — **[GUI]** what goes into what inside every note, and six effects that
    each note has to itself. *Graph* at the top of the window shows it in place
    of the oscillators and the filter: what makes a sound at the left, the
    filter, the amp, and out. Click the ring on a wire to put an effect there,
    or drag it to another box to send the sound there instead; drag from a box's
    right edge for a wire to another box as well. Click a box for its knobs, and
    for how loud each of its wires is (under nothing, it is turned over).
    *Clear* takes all of it out. Sixteen wires; what has none goes where it
    always did, drawn thin.
    - The simple cases are a row on the first page: *Past the filter*, a button
      for each sound, and an effect before the filter, after it and after the
      amp, with its first knob beside it.
    - Effects: Drive, Folder, Crusher, Ring mod, Resonator, Filter, Phaser.
      They are those that do something in a note which they could not do after
      the mix: three bend the sound, so a driven chord is its notes driven and
      has no mud in it, and four stand so far from the note whatever the key. An
      echo or a reverb would be the same on every note, and belongs after it.
    - An effect's first knob and its mix can be moved like any other, by
      whatever moves things, each note by its own; the wires and all four knobs
      are parameters, so they are automated, undone and saved in presets.
    - What is after the amp rings on when the note is over, and the note's voice
      is the first to be taken for another. What is wired round the amp is as
      loud as the note is, all the same, or it would never end.
    - It costs, on one core at 48 kHz with sixteen notes: 1 % with no graph, 2 %
      with one, and 0.5 to 2 % more for each effect. That is the effect sixteen
      times over on one channel, where after the mix it is once on two: about
      eight times as much by count, not measured (`cargo run --release -p
      applause-dsp --example graph_cost`).
    - Sounds that use it: Driven Chords, Glass Fold, Struck Wire, Temple, Slow
      Glass.
    - Limits: no wire goes round in a loop; boxes stand where they are put and
      cannot be moved about. The Wavetable and the FM Synth have the same graph;
      the other instruments do not (the Semi-Modular has cables). A hard drive on a
      high note still has a little of what does not belong in it, unless the
      whole synth is oversampled.
  - A song made before sounds as it did: while nothing but the first eighteen
    knobs has been moved, the notes are played by the old synth to the bit.
  - Limits: there are no drawn waves (the Wavetable Synth and the Chip Synth
    have those); the arpeggiator has no swing and no pattern of its own, and
    plays every note as hard as its key was struck.
- Drum Machine — **[GUI]** a built-in instrument, in the instrument picker, the
  plugin browser and Preferences ▸ "New MIDI tracks get". Everything is
  synthesised; there are no samples. It plays the whole General MIDI percussion
  map (notes 35-82), so any drum pattern or MIDI file finds its drums, on
  eighteen **slots**: Kick, Kick 2, Snare, Snare 2, Rim, Clap, Closed Hat (with
  the pedal), Open Hat, Low / Mid / High Tom, Crash, Ride, Splash/China, Bells,
  Shakers, Hand Drums and Latin. The closed and pedal hats cut the open one
  off; muted and open triangle, cuica, whistles and guiros cut their own pairs.
- The window — **[GUI]** the kit from above, as it stands in front of its
  microphones, and a pad for each of the eighteen drums. Both light as each drum
  is heard. Press a drum or a pad to play it (harder nearer the middle of a drum,
  or further down a pad) and to choose it for the row below. A pad has the
  drum's level, **M** and **S**; Ctrl+click on S is that drum alone. *Sliders* at
  the right has all 256 parameters in a list, and is remembered.
- The drum you chose — **[GUI]** is drawn, and hit where you touch it. On a
  struck one that is its *position*: the middle thumps, the edge rings; the bell
  of a ride is its middle and its crash the edge; a hat is dragged open and shut;
  a kick's beater is dragged harder or softer. Pull its edge to make it bigger,
  and the ring under it to tune its other head. One of the machines' drums is a
  field with its own two knobs across and up. Beside it is one hit of it by
  itself: drag its wave for the decay, its spectrum (over that of the whole kit)
  for the tune. Only the knobs that do something on the model it is are there.
  *As the kit has it* puts every one of them back.
- Kits — **[GUI]** the *Kit* list has twenty-six, by group, with a step either
  way: Machines
  (808, 909, 606, CR-78), Simple Acoustic (Acoustic, Rock, Jazz Brushes, Latin,
  which are the acoustic kits there were before and sound as they did),
  Acoustic (Studio, Big Rock, Jazz, Brushes, Dry Funk, Percussion), Electronic
  (Techno, House, Trap, Dubstep, Electro, Synthwave, Industrial, Hardcore) and
  Digital (Lo-Fi, 8-Bit, FM, Minimal). A kit decides each slot's model and
  where its knobs start; every other knob is *relative* to the kit and does
  nothing in the middle, so changing kit keeps what you have dialled in. On
  Brushes the snare (38) is a tap and the electric snare (40) goes round; on
  the other acoustic kits 40 is a rimshot.
- Models — **[GUI]** each slot has a dropdown of different generators, not
  presets of one: fourteen kicks (808, 909, FM, Sub, Hardcore, Acoustic, Lo-Fi,
  Techno, Electro, 8-Bit and four struck ones), seventeen snares, ten hats and
  toms, eight crashes, seven rides, six claps and rims, five bells, shakers and
  hand drums. "Kit", the first, leaves the choice to the kit; naming a model
  keeps only the kit's level and pan for that slot.
- Struck models — **[GUI]** the last models of every slot but Clap and Latin
  ("Studio", "Big", "Jazz", "Dry", "Dark", "Rimshot", "Brush Tap", "Brush
  Swirl") are not a drum synthesiser's: each is an object with up to 256
  modes, hit by something. Harder is brighter as well as louder, a drum
  hit again goes on from what was ringing, a crash opens before it fades, and
  no two hits are alike while two renders are. They can be used in any kit, and
  the other models in theirs. Three knobs are theirs alone and do nothing to
  the other models: *position* (the middle of a skin to its edge; on a kick
  *beater*, felt to wood; on a ride *edge*; on the hats *open*, how far the
  foot is up), *size*, and *lower head* (*front head* on a kick), its tuning
  against the one that is hit. *Sliders* has them after the drums, under
  *Struck: where*, *Struck: size* and *Struck: other head*. The attack knob
  (*click*, *snap*, *stick*) is the hardness of the tip.
- Microphones — **[GUI]** the acoustic kits are heard through a pair of
  overheads, with each drum where it stands, and one room; the older ones keep
  the room they had. Master knobs *overheads* and *snare buzz* (the wires
  shaken by the kick and the toms), under *Microphones*, are added to the kit's own, as *room* and
  *room size* are. In a kit without microphones, *overheads* brings them up for
  its struck drums.
- Per slot — **[GUI]** model, level, pan, tune, decay, tone, an attack knob
  (click, snap, stick), drive, and one or two of its own: a kick's sweep and
  sweep time, a snare's wires, a hat's metal and pedal decay, a ride's ping and
  bell. Master: volume, tune, decay, drive, glue (a bus compressor), room and
  room size, velocity sensitivity, and humanise, which varies level, pitch and
  tone a little from hit to hit — the same way every time, so a render is what
  you heard. All 256 can be automated and bound to a controller.
- Mute and solo — **[GUI]** on the pads, and as parameters they can be automated
  or given to a controller. A muted drum is out of the room and the overheads as
  well, and does not shake the snare.
- Limits: notes outside 35-82 are silent; note-offs, the mod wheel and program
  changes are ignored (pitch bend is not); humanise does not move timing.
- **Chip Synth** — a built-in instrument that is the sound chips of 1977 to
  1992 with none of them built in. What a chip was (its clock and how a note is
  divided out of it, its volume steps, its duties, how its noise is wired, its
  tick) is ordinary parameters, and a chip is where they stand. FM is not in it.
  - The window — **[GUI]** four pages. *Sound*: one note drawn close to and
    whole, four knobs to begin with (pulse width or wave, fade, vibrato,
    volume), then the oscillators, noise, envelope, keys, filter and LFOs.
    *Waves* and *Sequences*: drawn with the mouse. *Chip*: how far every key is
    out of tune, and the chip's numbers. *Sliders* at the right has every
    parameter in a list, and is remembered. The knobs are the ones every face
    has: typed numbers, the wheel, automation and MIDI learn.
  - Chips — **[GUI]** the *Chip* list puts another chip under the same sound:
    2A03, 2A07 (PAL), VRC6, N163, Disk System, Game Boy, SID, AY-3-8910, YM2149,
    SN76489, PC Engine, SCC, Namco WSG, Paula, POKEY, TIA, a one-bit beeper, and
    no chip at all. The notes, envelope and drawings stay; waves are put on the
    new chip's grid if it had one. *Chip tuning* goes from what the register
    could do to in tune.
  - Sounds — **[GUI]** 66 named ones in the *Sound* list, by chip, with a step
    either way. One click, one undo. Presets you save keep the drawings too.
  - Sources — **[GUI]** two oscillators and a noise. Pulse (any width, or so
    many steps), triangle, saw, the VRC6's added saw, 32 drawn waves of 4 to 256
    steps and 1 to 8 bits, the SID's joined waves, the AY's envelope shapes. B
    can restart A (hard sync), turn it over (ring) or let it through. Noise is a
    shift register of 2 to 24 bits: click a bit to feed it back, or pick a
    chip's wiring. It is clocked by itself, by the note, or *in tune*, where one
    loop of a short register is one cycle of the note.
  - Drawing — **[GUI]** press and drag on a wave, an LFO or a sequence; Shift
    draws a straight line. Buttons for sine, triangle, saw, square, random,
    smooth, normalise, shift, upside down and backwards; a list of the sizes
    chips had. A stroke is one undo and is heard on the note that is sounding.
  - Sequences — **[GUI]** volume, arpeggio, pitch, duty or wave, noise, mix (which
    of A, B and the noise are heard) and filter, a step every so many ticks.
    Click the strip above for where it loops, right-click for where it waits for
    the key to come up. An arpeggio can be fixed notes, for drums.
  - The tick — **[GUI]** 50 or 60 Hz, by hand, or so many to a beat. Arpeggios of
    held keys, note delay and cut, retrigger, an echo that gives way to the tune
    on its own channel, the hardware sweep, slides, glide, legato, one key at a
    time by last, highest or lowest, and 1 to 16 channels.
  - The step that sounds — **[GUI]** is lit in its sequence while a note plays:
    the newest note's, if there are several.
  - What is not exact: each machine's output is one gentle filter at either end;
    the SID's joined waves are a model and its filter a clean one; a register
    written in mid-cycle is heard at once. The 2A03's and the POKEY's mixers,
    the 2A03's sample channel, the SID's envelope bugs, the Disk System's
    modulator and FM are left out.
  - Where the rest is from: the Atari chips' noise is held by tests to the
    figures in the *Altirra Hardware Reference Manual* (POKEY) and Stolberg's
    *Frequency and Waveform Guide* (TIA). No document of the PC Engine's noise
    could be found: its wiring and clocks are as the Mednafen and MAME emulators
    have them, and the *Chip* list says so when that chip is pointed at.
- **Speech Synth** — a built-in instrument that says and sings what is typed,
  with thirteen ways of making a voice from 1939 to 1984, five of people who
  could be real, or one from a file. A machine is where ordinary parameters
  stand, so every one can be moved away from the original. English; kana are sung
  too.
  - The window — **[GUI]** a mouth seen from the side that moves with the voice,
    and the phrase or the song going by with its resonances, sounds and pitch.
    *Words* has what it says, *Voice* has the knobs and the machine's own, and
    *Sliders* every parameter. While a field is being typed in, no key is a
    shortcut or a note.
  - Speaks — **[GUI]** a list of phrases, each on a key; a key without one says
    the nearest under it. The pitch is the voice's own melody or the key's; a
    phrase lasts as long as it takes, as long as the note, or so many beats.
  - Sings — **[GUI]** a syllable on each note. The vowel is on the beat and the
    consonants before it, also where a loop begins. What is written on a note
    comes first; a note with nothing on it takes the next of *Words to sing*.
    Several *singers a note* are a choir.
  - From note to note — **[GUI]** *Legato*: one voice sings on through notes that
    touch (as it is set at first), through overlapping ones too, or never. Sung
    on, the mouth is on its way to the next syllable before it comes and the
    voice does not stop between. A glide takes the same time whatever the step,
    or so long an octave; a held vowel (`-`) moves from the beat, or around it.
    It starts from wherever a pitch curve drawn on the note before had got to,
    and a held note is as loud as its own velocity. Played live with one voice,
    or with overlaps joined, a key let go goes back to one still down (trills).
  - How it is sung — **[GUI]** vibrato with its rate, when it comes and how long
    it takes to grow; *Scoop* and *Fall* at the two ends of a line; *Swell* (a
    held note grows, or dies away); *Effort* (a harder note is brighter, not only
    louder). *Modulation is* says what the wheel and the modulation drawn on a
    note do: vibrato, breath, pressed, roughness, mouth open or loudness.
  - Ways of singing one note — **[GUI]** written after its syllable with a stroke,
    as in `hel- /soft /scoop`, or ticked in **Ways of singing** beside the
    piano roll's keyboard: `/legato` (over a rest or an overlap too), `/apart`,
    `/breath` (one is taken before it), `/short`, `/crisp`, `/scoop`, `/fall`,
    `/slide`, `/straight`, `/vibrato`, `/soft`, `/loud`, `/swell`, `/fade`,
    `/breathy`, `/whisper`, `/growl`, `/belt`, `/falsetto`. A number says how
    much: `/scoop5` is five semitones, `/soft50` half as soft. They work on a
    note with no syllable, and in *Words to sing*. New words leave them where they
    are, and sheet music does not show them. In a voice from a file only those
    of pitch, length, joining and loudness are heard, and `/breath` is a gap
    there; on a machine it is a hiss. `/breath` needs the song: a key played
    live has no time for one.
  - The sounds of a note — **[GUI]** under each note in the piano roll, a strip of
    its consonants and vowels, each where it will be heard and as wide as it
    lasts. Drag the edge of one to make it longer or shorter (double-click for its
    usual length); the vowel on the beat stays there and the held one takes what
    is left. Click one to change it for any other, English or not, to add one
    beside it, take it out, choose which vowel is held, or split a diphthong into
    two vowels that are set apart. A chord that sings one syllable has one strip.
    *Sounds* beside the keyboard shows them or not (`roll.toggle-sounds`); they
    can be changed with the cursor and the pencil. A strip has its place under the
    note, or over it if another note is in the way, and none on a note too narrow
    to read. A consonant is drawn as short as it will be sung where the note
    before leaves it no more room.
  - What that writes — in brackets on the note, where it can be typed as well:
    `sing[S=200 IH1 NG]` is an s of 200 ms, times the instrument's *Consonants*.
    The vowel with a 1 is the held one. A length can also be typed in *Words to
    sing*. It has no effect on phrases that are spoken.
    Changing a note that took its syllable from *Words to sing* writes the rest of
    those words on the notes that sang them, so that none moves. What is written
    on a note has 80 bytes; a long word gives way to its sounds.
  - What to type — plain words; `dai- sy` is one word over two notes, with the
    hyphen at the end of a syllable that goes on. `-` or `_` alone (or `ー`)
    holds the vowel before it through another note. Sounds can be written out in
    brackets, as in `[HH AH0 L OW1]`, with lengths in
    thousandths of a second after them if wanted (`[HH=150 AY1]`). The sounds of each phrase are shown under
    it. About half of the words that are not in its dictionary of 126,000 come
    out exactly as a person would say them.
  - Machines — **[GUI]** Voder, Pattern Playback, Tube (the first to sing),
    Vocoder, Half-silent waves (S14001A), Reflection chip (TMS5100, TMS5220),
    Formant voice (Klatt, and the talking boxes after him), Phoneme chip (Votrax
    SC-01), Allophone chip (SP0256), Three whistles, Four-formant chip (MEA8000),
    Home computer, Singing grains (after CHANT).
  - People — **[GUI]** *Machine* ▸ *People*: five that are not after any machine
    but after what is known of throats and folds. All arithmetic: no recording,
    no network, nothing to open or to wait for. They speak and sing like the
    machines, with the same words, knobs and automation.
    - Person: a man, a woman, a child or somebody old, by the length of the
      throat, the folds and the years and not by pitch alone. Registers (chest,
      mix, falsetto, belt, or as the note has it), the ring of a trained voice,
      creak at the end of a sentence, closeness with breaths between phrases, a
      mouth that opens for notes over its vowel.
    - Vocoded: the person is heard and a saw, a pulse, many saws, noise or a saw
      with a sub says it, in 8 to 40 bands. How fast the bands follow, bands
      moved up or down, sibilants round it, *Freeze*, one pitch for a robot, or
      the wave through a hose in the mouth (a talk box). It plays chords.
    - Tuned: a singer who is not quite in tune, and a corrector: *Retune* from at
      once to 0.4 s, to the notes or to a key and scale, *Flex*, *Humanise*, the
      throat along with the pitch or not. Stairs and trills come of that by
      themselves. Octaves and harmonies in the key under and over it.
    - Choir: 1 to 24 singers on every note, each somebody else. *Who*: whoever
      can reach the note, or sopranos, altos, tenors, basses, children, women,
      men, or men who are very low, with some an octave under.
    - Backing vocals: twelve harmonies in the key, each sung up to six times:
      thirds, fifths, octaves, a chord round the line, falsetto on top, the whole
      house. Softer consonants, closeness, shouting, tuned or not.
  - Syllables to sing — **[GUI]** under *Sings*, a row over the words: ah, ooh,
    oh, mm, ee, la, na na, doo wop, sha la la, hey, whoa-oh, yeah, ba da,
    hallelujah. One click, one undo.
  - The Voder by hand — **[GUI]** *Played by: ten fingers*. The white keys from
    C4 to E5 are its ten bands, G#4 makes the buzz a hiss, C#4, D#4 and F#4 are
    the stops, and a key under C4 is the pitch.
  - Voices — **[GUI]** 75 named ones in the *Voice* list, by family and all seen
    at once, with a step either way. Taking one leaves the words and how the keys
    play it; but one that is there to sing (a choir, backing vocals) does so at
    once, with a syllable of its own, as long as nothing has been written.
  - A voice from a file — **[GUI]** *Machine* ▸ *A voice from a file*, or
    **[Menu]** "Load Voice File…". Pick the file, or any file of a voice that is
    a folder. Nothing is ever downloaded and no voice comes with the program. The
    formant voice stands in until the file is open, or if it cannot be, and the
    window says why.
    - Piper (`.onnx` with its `.onnx.json` beside it) and Kokoro (the folder, or
      `kokoro-v1.0.onnx` beside `voices-v1.0.bin`): neural voices of about 2023
      to 2025. Kokoro needs the full-size network (`model.onnx`, or
      `kokoro-v1.0.onnx`); the squeezed ones are refused, and the window says so.
    - UTAU voice banks: a folder with `oto.ini`, one syllable to a recording, or
      several in a row (VCV, CVVC).
    - Flite (`.flitevox`) and HTS (`.htsvoice`, English and Japanese):
      statistical voices of 2000 to 2015.
    - All of them sing: the vowel is on the beat, the note is in tune, and a held
      note is held. What is written in the song, and the words and phrases for
      the keys, are worked out as soon as they are typed, at a low priority; what
      is played before it is ready is silent, and rendering to a file waits for
      all of it. Flite and HTS need about a tenth of a second for a verse, Piper
      one or two, Kokoro several.
  - Sounds and lengths set under a note reach these voices too. Where one joins
    recordings, a sound that can be drawn out is, and a stop waits with the mouth
    shut.
  - What such a voice cannot do: they were taught to talk, so they sing plainly,
    with no vibrato but the instrument's; far above or under its own pitch a
    voice sounds thin or rough. Played by hand, a word is moved to the key
    afterwards and not worked out again for it. Kana carry no word melody, so a
    Japanese voice speaks flatly. Not read: MBROLA (its voices may be used with
    its own program only) and DiffSinger.
  - What is not exact: no chip's own recordings or ROMs are in it. Each machine
    says the same rules of speech through its own sound-making, so a toy does not
    say its words quite as its recordings did. Its files are not read either.
    The people are nobody in particular, and no real singer is imitated. Talking,
    they are understood better than the machines, but they are still heard to be
    made up; singing, less so, and least when there are several. A choir wants a
    reverb: it has none of its own. How many sing a note is set by the machine
    itself, so *Singers* under *Together* is dimmed. A harmony knows the key it
    is set to, not the chords of the song. A vocoder has little to work with on
    notes over C5, as any has.
- **Strings** — a built-in instrument that works out a string, what sets it
  going, what stops it and what it is stretched over, instead of playing
  recordings of one. Guitars, basses, fiddles, lutes, zithers, harps, pianos and
  hammered strings are settings of the one model, and so are instruments that do
  not exist.
  - Instruments — **[GUI]** 113 in the list at the top of its window, all seen at
    once, by family
    (Guitars, Basses, Bowed, Lutes and Harps, Sitars and Zithers, Keyboards and
    Hammers, Never Built, Ensembles, Heavy Guitars, Heavy Basses), with a step
    either way. One click, one undo. Turning something makes it "changed"; presets you save are kept as for any plugin.
  - Electric guitars — **[GUI]** the three positions of a two-pickup guitar
    (*Electric, Neck Pickup*, *Both*, *Bridge Pickup*) and *Electric, Fingernail*,
    played with a bare nail near the bridge. They are set from recordings of a real
    one: how stiff each string is, how long its partials last, where the pickups
    sit, how strong their magnets are. A low note starts with the pluck, its high
    partials waver each at their own pace, a hard one starts a little sharp and
    slaps the frets, and no two plucks are alike.
    - On *Sliders*: *magnet* (the growl a strong magnet adds to a wide swing),
      *frets in the way* (how easily a hard pluck hits them), *highs shorter lower
      down* (thick strings lose their highs sooner) and *pickup 2 slanted*.
      *Unevenness* is a machine at 0 and the player on the recordings, who was not
      a careful one, at 100; the presets are at 45.
    - A project saved earlier keeps the sound it had, and the window says
      "changed": choose the instrument again for the new one.
  - Pianos — **[GUI]** nine: *Grand Piano*, *Small Grand*, *Upright Piano*,
    *Felt Piano*, *Soft Piano*, *Honky-Tonk Piano*, *Tack Piano*, *Fortepiano*,
    *Prepared Piano*. Each is strung as one is, key by key (*strung as* a concert
    grand, a small grand or an upright): wound strings at the bottom that are
    too short for their notes, one string to a key, then two, then three, no
    two of a key quite in tune and no two keys out of tune alike, hammers that
    get lighter up the keyboard and harder when they are thrown harder, the
    tuner's stretch, a soundboard that rings, and the knock of the hammer where
    the notes are thin.
    - Measured beside a sampled concert grand at 29 keys and six dynamics, and
      beside papers (Rigaud and others 2013 for how stiff the strings are,
      Weinreich 1977 for the two decays, Cheng, Dixon and Mauch 2015 for how
      fast a note falls in each register, Chaigne and Askenfelt 1994 for the
      hammers). At mezzo-forte the first partial, beside the first six
      together, is within 10 dB of the grand's at every key and within 5 at 22
      of 29; a note is 40 dB down in the grand's time to within an eighth from
      C1 to F#2 and to within a third at five of seven keys from A3 to D#5;
      middle C is at its loudest after 16 ms, the grand's after 20; the part of
      middle C over 2 kHz is at -45, -33 and -16 dB soft, medium and hard, the
      grand's at -51, -32 and -21. `strings/tests/piano.rs` and `scale.rs`
      hold it to the papers.
    - Pedals: the right one can be half down (*the pedal is* — down or up, or
      anywhere between: under half nothing, then the dampers brush the strings,
      from three quarters they are off), catches a note whose key has just come
      up, and is heard (*noise of the pedal*); the middle one (controller 66)
      holds the dampers that were up when it came down and no others; the left
      one (67) moves the hammers over: one string of each key is not struck,
      5 dB softer and 8 dB less over 2 kHz.
    - *Grand Piano, As It Was* is the one before, and *Bowed Piano* is still
      made of it. A project saved with the old *Grand Piano* sounds as it did.
  - The window — **[GUI]** the strings as they lie, seen to swing while they
    sound, with a dot where each is stopped. Drag the ring to move where it is
    plucked, bowed or struck, and the rings over the pickups to move those. Press
    a string to hear the note there. Under them are the knobs most worth turning;
    *Strings*, *Hands*, *Strum*, *Riffs*, *Players*, *Body* and *Amp* have the rest, and
    *Sliders* all of it in a list.
    - The ways of playing the instrument has are a row of buttons on *Play*:
      click one and every note is played so, hover to read what it is. The one
      in effect has a ring, whether a key switch or the list chose it.
    - The name of each string at the nut is its peg: drag it up or down to put
      that string out of tune by cents (hold Shift for tenths), double-click
      to put it back.
    - A piano has its own section on *Play* — what it is strung as, the pedal,
      the knock, the pedal's noise, how far apart the unisons are — in place of
      the left hand it does not have.
  - Each string — **[GUI]** *Strings* page, *Each string*: for every string of a
    neck its note, cents (±50), level (−24 to +12 dB), age and side, by a row of
    knobs that shows whichever of the five is chosen. *Age of the strings*, for
    all of them at once, takes the highs and the ring of new strings away and
    makes them a little stiffer, as old strings are.
  - A player — on an instrument with a neck, notes are given to strings as a hand
    would: a chord is laid over them, a string sounds one note at a time, and a
    new note on a ringing string takes it over. *Notes that overlap* ring
    together, slur on one string, or make one slurred line.
  - A line or a chord — **[GUI]** *Play* and *Hands*: what makes a note that
    begins while another sounds a slur and not a new pluck. *A chord if
    within*: notes that begin within so many milliseconds of each other are a
    chord, however they overlap (30 ms on the instruments that slur; 0 is as it
    was, and a project saved earlier has 0). *Slurred if softer than*: a note
    played harder than this is plucked again, so accents in a legato line are
    picked. *Slurred as far as*: a leap of more semitones than this is plucked.
  - Letting go — **[Headless]** once every key and the sustain pedal are up,
    nothing is left on: no key is taken to be down, and no hand, bow or magnet
    stays on a string, whatever the notes said. A key that goes down and up on
    one frame, as a quick tap from a keyboard does, is played and let go of. So
    are a riff played again after the sample rate changes, the strings a rake,
    a sweep or a heavy guitar's stroke knocks on the way to a note, a magnet's
    note that ends short, falls, is swept off or is stopped by all notes off, a
    magnet or a loudspeaker pushing a string another note then took over, and a
    bowed note that a scrape or a sweep stopped. A string slapped or popped
    against the frets is let go of as soon as any other. A harmonic played under
    the bar or the wheel stays where the bar has it. What is meant to ring still
    does: a note marked to ring, the *rings on for* setting at its top, a
    piano's top strings that have no dampers, and the strings that only ring
    along. `strings/tests/stuck.rs` plays every instrument in every way, alone
    and in random ensembles, at every block size and rate, to show it.
  - What is said of one note — **[GUI]** a note's own bend and modulation begin
    with it, move every string of a key that plays a chord, are not the next
    note's when it is slurred to, and are there again when it goes back. Who
    joins a note later has it where the others do.
  - The same whatever the block — **[Headless]** 100 random performances (keys
    into each other, strummed chords, bends of one note, pedals, the panic
    button) sound the same in blocks of 64, 512, 1024 and 4096, to 60 dB down;
    `SEEDS=5000` plays as many. Not in blocks that are no multiple of the 32
    samples the strings move on by: there a note is as near as the block lets it
    be.
  - Several players — **[GUI]** *Players* page: 1 to 16, each with an instrument
    of their own, its strings, its box and their hands, and nobody a copy of
    anybody. They begin a few hundredths of a second apart, closer within a
    phrase than after a rest, drift in pitch, and shake each in their own time.
    *Loose* is how good they are, from a machine over professionals to people who
    like it; *out of tune* and *unlike* are by themselves; *which* is other people
    altogether. The same song is the same each time.
  - Divisi — *Of a chord*: everybody plays it all (guitars), or it is divided
    among them (bows): evenly, with whoever holds a note holding it, a line
    staying with those who play it, and double, triple and quadruple stops if
    there are more notes than players. Four violins play a chord of twelve.
  - Seats — *Seating*: side by side, left and right, in desks, in three rows;
    *width* and *front to back*. The picture shows who sits where, lights whoever
    plays, and says under the mouse who it is and what they play. Both sides
    differ only in how loud each of them is there, so in mono nothing is lost.
  - Takes — *Seating* at *left and right* with an electric guitar is
    double-tracking: 2 to 4 players, each with an amplifier of their own and at
    full *width* nothing of one on the other's side.
  - Heard as — each player can be heard as two or three: the others are made of
    what that one plays, later, with their own drift and vibrato. It costs an
    eighth of a player. The scratch and the bite of the beginning are the same for
    both, so real players come first.
  - Ensembles — **[GUI]** under *Ensembles* in the list of instruments: first and
    second violins, violas, cellos, double basses; string orchestra, chamber
    orchestra and string quartet, which know who plays what from the basses up;
    guitar orchestra, guitars divided, steel guitar twice, electric
    double-tracked and in four takes; ukulele group, bouzouki band, mandolin and
    balalaika orchestras, harps, kotos. *Violin Section* and *Cello Section* are
    eight violins and six cellos now; a project saved with the old ones has four
    and three players, as it says, and they are people now too.
    The bowed ones were gone over again on 2026-12-26, beside a recorded string
    section: they are in a room (a concert hall, or a stage for the chamber
    orchestra and the quartet), **louder is brighter** (6 to 12 dB more from 4 to
    8 kHz between soft and loud, where there was none), no note stands out by more
    than 6 dB (one of the orchestra's was 11 dB up in a hall), and the **mod
    wheel swells** them, by 10 dB and with more vibrato. A project saved with one
    of them sounds as it did; choose it again from the list for the new one.
  - The *Ensemble* strip — **[GUI]** on *Play* when there are several players:
    how many, how loose, how wide, how much darker they are played softly, what
    the wheel does, which room and how far off. The rest is on *Players*.
  - *Soft is dark* — **[GUI]** *Hands* page and the *Ensemble* strip: a bow that
    goes slower than usual is darker, and a note opens as it begins and as it
    swells. Off for whatever was saved without it, and for a solo violin.
  - Tunings — **[GUI]** 68 to pick from, or any pitch for each of up to twelve
    strings; frets, none, or a slide; capo; strings that only ring along, tuned to
    a scale.
  - Ways of playing — 56: palm mute, dead note, harmonic, pinch, slap, pop, snap,
    tap, slide, hammer-on, pull-off, bend, trill, tremolo, roll, rasgueado, near
    the bridge, over the neck, and for a bow pizzicato, martelé, spiccato,
    staccato, flautando and the wood. Each can be asked for five ways:
    - **[GUI]** the row of buttons on *Play*, for every note.
    - **[GUI]** the *way* list, for every note.
    - **[GUI]** key switches: the coloured keys under its range, on the window's
      keyboard or on yours. Hover over one to read what it does. They can be off.
    - **[GUI]** **[Headless]** words written on a note, such as `slide` or
      `harmonic bridge`. Words it does not know are passed over.
    - by how it is played: velocity, notes that overlap, the pedal, the mod wheel,
      pressure and bend, a note's own bend and modulation among them.
  - A string that breaks — `break`, on a note, as a key switch or from the row
    of buttons: the note begins, the string snaps (75 ms in when plucked, 50
    when hammered, a fifth of a second under a bow), there is the crack, the
    pitch falls away as the tension goes, the loose end flaps against the
    frets, the wood or the other wires, and that note is over; the next is
    played on a whole string. Each family breaks its own way: a steel string
    pings and a gut one pops, a piano's wire clangs in the case with the pedal
    down, an electric one goes through the pickup and the amplifier. It is not
    `snap`, which is Bartók's pizzicato and leaves the string whole; each says
    so under the mouse.
  - Heavy guitars and basses — **[GUI]** 23 guitars and 4 basses by style: hard
    rock crunch, classic metal rhythm and lead, thrash, death (chainsaw), black,
    doom, sludge, groove in drop D, nu on seven strings, djent on eight,
    metalcore in drop C, industrial, punk, shred, neoclassical, leads in thirds,
    wah, slide, drifting feedback; thrash and djent in two takes left and right and
    metalcore in four, each take with a hand and an amplifier of its own; a bass
    picked and driven, clanky, fuzzed, and clean below with the rest driven.
    *Electric, Driven* and *Electric, Lead* have a real amplifier now; a project
    saved with the old ones sounds as it did.
  - The amplifier — **[GUI]** *Amp* page. On the floor: a gate, a boost that
    tightens, a distortion (distortion, fuzz, fuzz with an octave up, chainsaw),
    an octave below and a wah (set, by how hard you play, or under the wheel);
    click a pedal's switch to step on it. Nine amplifiers from the edge of
    breaking up to modern high gain, one of transistors and one for a bass, with
    gain, bass, middle, treble, presence, depth, master and sag, which lean on
    each other as they do in one. *Clean below* lets the lows of a bass past.
    Nine cabinets; drag the microphone from the middle of the paper to its edge
    and away from it, and mix in a ribbon.
  - Riffs — **[GUI]** *Riffs* page. Short low notes can be palm-muted by
    themselves; from a keyboard they start muted and ring if they are held. The
    palm goes from hardly there to choked, by knob, velocity, wheel or note, with
    a thump. Strokes go up only when there is no time to go down, and no two are
    the same. One key can play its fifth, fifth and octave, fourth or octave on
    the low strings, or a second guitar a third away in a key, on the other side.
  - Leads — bends at a finger's speed, a little too far and back; pre-bends let
    down; unison bends; wide and narrow vibrato; squeals at the partial you ask
    for; a bar that dives, dips, scoops and flutters, or is the pitch wheel
    downwards; feedback that takes a long note over and turns it into a harmonic.
  - More ways — 18 for a neck: `half`, `chug`, `scrape`, `rake`, `sweep`, `power`,
    `fifth`, `single`, `unison`, `release`, `dive`, `dip`, `scoop`, `flutter`,
    `feedback`, `fall`, `wide`, `narrow`. On an electric guitar what does
    not fit under the lowest key goes on over the highest.
  - Tuning down — drop C sharp, C, B and A, three semitones and two tones down,
    baritone in A, seven and eight strings, and for a bass; *gauge* puts on the
    strings that suit it, or a set of 9 to 13.
  - A hand that strums and picks — **[GUI]** *Strum* page, *the right hand*:
    it *plays the keys as notes* (as it was), *strums a chord when it is
    struck*, *plays a pattern while a chord is held*, in the song's time, or
    *is played from keys of its own*: the chord is held with one hand and
    fourteen keys from *keys from* are the strokes (down, up, either with the
    hand on the strings, the two bass strings, each of the top four strings, a
    short stroke, a slow roll, tremolo, and the hand laid on the strings to
    stop them); the keyboard in the window shows which is which. 26 patterns
    in five groups (strummed, bass and chord, picked, banjo, mandolin), half as
    fast, as written or twice as fast, with *swing* and *accents*; the page
    shows the steps of the one chosen. *The left hand* holds the keys as they
    are or a full chord as it is fingered on the neck, at a fret that can be
    chosen. Up-strokes reach fewer strings than down-strokes, a harder stroke
    is a quicker one, and no two are alike. It is for what has a neck.
  - A top that rings — **[GUI]** *Body* page, *top*: *Ringing* in place of *A
    few modes, as it was*. What comes from the bridge is held back by another
    time at every frequency and none of it lost, with the low modes beside it:
    no fret of the nylon guitar is more than 2.0 dB from the frets around it
    where one was 5.3, of the steel 1.8 where one was 8.8 (lute 2.2, banjo,
    mandolin and pipa 1.8, ukulele 3.0, oud 3.3, shamisen 3.9), and a pluck is
    a rush with the note in it and not one bend going by a period at a time.
    The guitars, lute, oud, banjo, mandolin, bouzouki, ukulele, pipa and
    shamisen and the ensembles of them have it; the two guitars are also
    played with more nail and have highs that last (beside a recorded
    classical guitar the nylon has 33 dB less from 2 to 4 kHz than below it
    while it rings where the recording has 34 and it had 72). What they were is
    *Nylon Guitar, As It Was* and *Steel Guitar, As It Was*.
  - A room — **[GUI]** *Body* page, *Room*: none, booth, room, chamber, hall,
    stage or concert hall (the last two for what is held: sixteen lines that
    wander where the others have eight that do not, 0.5 % of a core),
    with *amount*, how long it *rings* and how *far off* whoever listens is.
    The first echoes say which side a player sits on (somebody on the left is
    heard off the left wall first), then a tail of 0.2, 0.45, 1.0 or 2.2 s.
    Off unless chosen, and then 0.17 % of a core.
  - The pianos again — voiced beside two recorded pianos note by note
    (*voiced*, among the sliders; *As it was* brings the last one back): from
    C5 to A6 the grand was 2.0 to 2.7 times as long getting 20 dB down as the
    recorded one and is 1.1 (soft), 1.4 and 2.5 (loud) times; its second to
    fourth partials there were 9 dB over the recording's and are 3 to 8; a
    note under C3 is at its loudest after 38 ms where it took 53 and the
    recording 31. The upright has *Upright piano, small board*, which lets
    nothing out under 70 Hz: beside a recorded upright the fundamental of its
    lowest octave was 16 to 23 dB too strong and is 1 to 7. **[GUI]** *Play*
    page, *Out*: *heard from* the player's seat or the audience (the keyboard
    turned round, and a third as wide), and *held keys ring along*: a key that
    is down has no damper on its strings, and middle C struck and let go over
    a held C leaves its pitch ringing in the lower one's strings, 38 dB under
    what was struck. (Not under the pedal, where every string rings along
    already.)
  - Smaller things — the knobs for what each string is tuned to, and for the
    lowest and highest key, say `E2` and not 40, and take it typed; *ring* on a
    piano is called *aftersound*, which is what it sets; the list of *ways*
    has only those the instrument can be played in. A new instrument is
    written into the project with every parameter of *Nylon Guitar*, so that
    what a new one sounds like can be bettered without any saved project
    changing: one that says nothing is still what the parameters are made as.
  - Cost, of one core at 48 kHz, measured by
    `dsp/tests/strings_realtime.rs`: one string and its body 0.45 %, six
    strings of a guitar 0.6 %, a violin 0.65 %, a sitar 0.7 %, four strings of
    a harp 1.4 %, four notes of a harpsichord 0.7 %; four notes of a piano
    1.2 % and ten with the pedal down 2.5 % (the strings of held keys ringing
    along are 0.08 % of the 1.2); and each further player nearly as much again
    as the first: eight violins 4.7 %, a string orchestra (14 players, heard
    as 28) 10.5 %. Six strings through valves and a cabinet 2.8 %, two takes
    with an amplifier each 4.5 %, four takes 5.6 %. A room is 0.17 % more.
    Nothing at all when nothing sounds. What keeps it down, to the same bits:
    the waves of a unison lose what they lose side by side, a body's modes go
    eight at a time, up to four stages of an amplifier run side by side, and a
    long chain of allpass sections, which is what makes a bass string of a
    piano stiff, is worked out in eight pieces.
  - Limits: judged by measurement and by pictures of the first milliseconds,
    not yet by ear. One stereo output. The pianos: loud notes from C5 to A6
    still take 2.5 times as long as the recorded grand's to be 20 dB down, and
    their second to fourth partials are 8 dB over it; the recorded keys fall
    fast and then slowly, with a wash between the partials and a thump at the
    start that reaches 8 kHz, and here the fall is one curve and the lines
    are clean. The small grand has no recording of its own and was only held
    beside the concert grand's (partials 9.5 dB over, 1.65 times as long). The
    upright is 1.7 times as long as the recorded one from C5 to A6. A bass
    string of a piano is still one sharp bend a period in a picture of its
    first 250 ms where the recording is full. Nothing rattles: no key noise
    but the knock and the dampers. A held key's strings ring along only below
    E5. A string that breaks is made up, not measured: no recording of one
    was to hand. The double bass's lowest notes take up to a second to settle
    in tune when bowed softly. Shamisen, tanpura and the two bolted instruments
    are out of tune by as much as their buzz or bolt makes them, and the
    shamisen's frets are within 3.9 dB of each other, not 2. The bodies of
    most instruments outside the violin, guitar, banjo and piano are scaled
    from those, not measured; the ringing top is the same for all of them but
    for how long it holds a wave, and it is not on the bowed ones.
    A recorded steel guitar played hard is at its loudest 2 to 5 ms after the
    pick lets go and this one after 4 to 11; its first 30 ms have 10 to 25 dB
    more above 4 kHz than this, and its top strings ring brighter (E4: 15 dB
    under the rest from 4 to 8 kHz where this is 29). The nylon guitar's first
    30 ms have 8 dB less above 4 kHz than a recorded one's.
    The room is a small one of its own and no substitute for a reverb on a bus;
    all its players are at one distance.
    The amplifiers are kinds and not anybody's model, from circuit diagrams and
    papers; the cabinets are filters after published curves, not recordings. A
    rake is struck when its note begins, so the note is some 40 ms late. Feedback
    grows by itself and knows nothing of your room. What folds back from over the
    range is 60 dB down or more, 68 up to E6.
    On electric guitars, open strings nobody plays do not ring along, and the nail
    touching the string a moment before it plucks is not there. The window draws a
    slanted pickup straight. A strummed pattern does not know the chord that
    comes next, so it never anticipates one; the strum presets are settings of
    the page and not instruments in the list.
    A note played by hand into another before that is let go can take somebody
    off a held chord, if the line is played by fewer than the chord's notes are:
    nobody can know yet that it is a line. From a clip it is known. Changing how
    many there are stops what sounds.
- **Winds** — a built-in instrument that works out a column of air, what blows
  it and what gets out of its end, instead of playing recordings of one. The
  *Strings*' sibling: flutes, reeds and brass are settings of the one model, and
  so are instruments that do not exist.
  - Instruments — **[GUI]** 109 in the list at the top of its window, all seen at
    once, by family (Flutes, Clarinets, Double Reeds, Saxophones, Trumpets, Horns
    and Low Brass, Old and Far Away, Never Built, Sections, Ensembles), with a
    step either way. One click, one undo. From a piccolo to a contrabassoon and a
    sousaphone; recorders, whistles, an ocarina, pan pipes, a shakuhachi, a
    duduk, a crumhorn, a serpent, an alphorn, a shofar and a didgeridoo; a reed
    on a trombone, lips on a clarinet, a glass flute, a fog horn.
  - What it is made of — a single reed, a double reed, lips or a jet of breath
    over an edge, on a tube that is shut at one end, open at both, a cone, brass
    with a bell, or no tube but a vessel. That a clarinet has hardly any even
    partials low down and an oboe has them all, that a reed gets brighter as it
    is blown harder, and that loud brass blares, come out of that and are not
    filters. Papers for each are named in `winds/tube.rs`.
  - One line, or a chord — a note that begins before the last has ended is
    slurred from it, on the same breath; let go of the later one and the first
    comes back. Keys that go down together (*a chord if within*, 30 ms) are a
    chord, and each is somebody's; nothing has to be set for it. *Notes that
    overlap* can also be tongued, or each sound on.
  - The window — **[GUI]** the tube from the side, with the air seen to stand in
    it while it sounds: where it swings and where it is still says which partial
    the note is, and the corner says so in words, with the valves or the slide's
    position. Keys, holes and valves go down for the note and a slide goes out.
    Press the tube to hear a note there: further from the mouth is lower, further
    up is the next partial. The ring at the mouth is how hard it is blown (up)
    and how open the mouth is (across), the one at the right how high the end
    lets out what is in the tube, and a hand over a bell is dragged open and
    shut. *Mouth*, *Tube*, *Hands*, *Players* and *Room* have the rest, and
    *Sliders* all of it in a list. A mixed ensemble shows who sits where instead.
  - Ways of playing — **[GUI]** 49, of which the window shows the ones the
    instrument has: legato, tongued, staccato, tenuto, marcato, begun with the
    breath, double tongue, flutter, growl, trill (a tone or a semitone), lip
    shake, scoop, plop, rip, slide, bend, fall, doit, swell, fade, sforzando,
    vibrato or none, wide or narrow, accent, soft, ghost, air, slap, keys,
    breathy, subtone, brassy, sung into, split, harmonic, cracked, and for a bell
    a straight, cup, Harmon, bucket or plunger mute, stopped, wah. Chosen as with
    *Strings*: a button on *Play*, a coloured key under the instrument's range
    (or over it, where there is no room under it), or a word on a note, several
    together if there are spaces between (`cup flutter`).
  - Mutes — **[GUI]** *Play* (brass) and *Tube* pages: ten, two of them with a
    hand that the wheel or the pressure can open. Only what is blown with the
    lips and has a bell takes one, so in a mixed ensemble the brass is muted and
    the woodwinds play on.
  - The wheel, the pressure and a breath controller — **[GUI]** *Hands* page:
    the wheel and the pressure each do one of nine things (vibrato, louder,
    growl, flutter, the hand over the bell, bend down, more air, brassier,
    nothing). Controller 2 is how hard it is blown, over the velocity; 11 is how
    loud; the pedal holds a note.
  - Several players — **[GUI]** *Players* page: 1 to 16, each with an instrument
    and a mouth of their own, set as with *Strings* (*loose*, *out of tune*,
    *unlike*, *which*, *seating*, *front to back*, *heard as*). A chord is
    divided among them; with more notes than players, more come in.
  - Ensembles — **[GUI]** woodwind quintet, brass quintet, saxophone quartet,
    big-band saxophones, horn section, flutes of every size, recorder consort,
    clarinet choir, an orchestra's woodwinds and its brass, brass band, cornetts
    and sackbuts, wind band. Who plays a note is settled by whose range it is
    in, and two who begin together do not cross. What is turned is turned for
    everybody by as much, and an oboe among flutes stays one.
  - Tuning — every instrument is within 3 cents over its whole range from soft
    to loud, before what is meant (a flute goes sharp when it is loud, a vibrato,
    players apart); the Fog Horn's lowest within 8.
  - Letting go — **[Headless]** `every_note_ends.rs` plays all of them as it does
    every built-in; a key that is only touched is a short note.
  - The same whatever the block — **[Headless]** 300 random performances (keys
    into each other, words, bends of one note, pedals, the panic button) sound
    the same at any block size, to 80 dB down; `SEEDS=5000` plays as many.
  - Cost, of one core at 48 kHz, measured by `dsp/tests/winds_realtime.rs`: about
    0.35 % a player; a quintet 1.6 %, and 16 players 3.8 %, because up to eight
    tubes blown alike are worked out side by side. Next to nothing when nothing
    sounds.
  - `cargo run -p applause-dsp --example winds_play -- note "French Horn" 60 0.7 6
    out.wav` plays one into a file, `list` names them all.
  - Limits: **nobody has listened to it yet**. It was made by measurement: tuning,
    loudness, which partials there are and how fast a note begins, against what
    is written about the instruments, and not beside recordings of any. How
    instruments are turned up beside each other is measured too. One stereo
    output. No tone holes one by one: the tube is shortened as if it were cut,
    so a cross-fingered note has no colour of its own. The lips and the jet are
    told the note and do not find it, so nothing overblows by accident; *crack*
    and *split* are made up. The window draws every tube straight. Changing how
    many there are stops what sounds.
- **Electric Piano** — a built-in instrument that works out what a hammer does to
  a tine, a reed or a string, and what a pickup in front of it makes of that. No
  recordings.
  - Sounds — **[GUI]** 21 in the list at the top of its window (Tines, Reeds,
    Strings), with a step either way; one click, one undo. All as loud as one
    another on the same chord.
  - What is struck — **[GUI]** *Tines* (a thin rod with a tone bar over it, and a
    magnet with a coil at its end), *Reeds* (a steel tongue in a slot of a
    charged plate) or *Strings* (pressed on an anvil by a rubber tip, with one
    or two pickups over them). Each key is built by itself, from the lowest to
    the highest, with its own overtones, which are not harmonic, and its own time
    to die.
  - Bark — a pickup does not hear a straight line. Played softly a note is
    nearly a sine; played hard it swings over the top of the pickup's curve and
    growls, and the nearer the pickup the sooner. That is the instrument and not
    a distortion after it, so two notes of a chord do not muddy each other.
  - The window — **[GUI]** what is struck, from the side and to scale: it is seen
    to swing with the note, as far as it does, with the hammer, the damper and
    the pickup. Drag the pickup nearer (bark) or to the side (straight in front
    is the octave, further off the note); of a reed the edge of its slot and
    where the reed stands in it; over the strings the pickup along them and up.
    Drag the hammer along for where it strikes and up for harder. Beside it is
    the curve the pickup hears with, the part of it that is being swung over,
    and two turns of what comes out. Along the bottom is every key's from the
    front: press one to play it.
  - The hands — **[GUI]** *Piano* page: hammer hardness, where it strikes, a
    curve for the velocity and how much it does (*dynamics*); *decay*, *bell*
    (the overtones of the blow), *tone bar*, *release*; the noise of the keys
    and of the dampers; tune, *stretch* (as a piano is tuned, or not at all) and
    bend range.
  - Age — **[GUI]** no two keys of an old one are alike: tuning, how far each
    pickup is, how worn each hammer. The same keys are off in the same way every
    time the project is opened.
  - What it goes through — **[GUI]** *Through* page: a preamp with bass and
    treble (drag them on their curve) and a drive; a tremolo from side to side or
    up and down, from round to square; one effect of phaser, chorus, wide,
    ensemble or flanger; the guitars' amplifiers and loudspeakers.
  - Pedal — it holds what was struck. A key struck again while it still rings
    adds to what it is doing, as it does on the real thing.
  - Cost, of one core at 48 kHz, measured by `dsp/tests/keys_realtime.rs`: 16 tines
    1.9 %, 16 reeds 2.7 %, 16 strings 2.4 %; with a phaser, an amplifier and a
    loudspeaker 3.8 %. Nothing when nothing sounds. Every key can ring at once.
  - `cargo run -p applause-dsp --example keys_play -- note "Barking tines" 45 0.9 4
    out.wav` plays one of either's sounds into a file, `list` names them all.
  - Limits: the tremolo and the effect keep their own time, not the song's. One
    pickup position for all keys.
- **Tonewheel Organ** — a built-in instrument with the 91 wheels, the drawbars, the
  key contacts, the percussion, the vibrato scanner and the rotary speaker of
  one, each worked out as what it is.
  - Sounds — **[GUI]** 21 in the list at the top of its window (Loud, Small
    combos, Quiet, Like something else, Without the rotary).
  - Drawbars — **[GUI]** nine for the upper manual, nine for the lower, two for
    the pedals, in their colours. Drag one out; it stops at whole steps, and
    with Shift between them; press where it should go; or the wheel. Every one is
    a parameter, so it can be automated, and learned by a controller's fader
    from its right-click menu.
  - A registration, typed — **[GUI]** the box over each nine: `88 8000 000` and
    Enter. One undo.
  - Wheels — turned by one shaft with the gear teeth of the real thing, so its
    notes are up to 0.7 of a cent off (2 at the very top) and are so in the same
    places. They are where they are because of where the song is: two bounces are
    the same to the bit, and two notes an octave apart are locked. The top octave folds back, two keys on one
    wheel share it (*robbing*), wheels leak into their neighbours (*leakage*),
    and each has its own dirt.
  - Key click — nine contacts that meet at slightly different moments and
    bounce, sooner the harder the key is hit. *Key click* is how much of it.
  - Percussion — **[GUI]** tablets: on, soft, fast, second or third harmonic,
    and whether it takes the 1′ drawbar's contact, which is then drawn faintly.
    It only sounds on the first key after all have been let go; the light on its
    tablet is what it has left.
  - Vibrato and chorus — **[GUI]** V1 to V3 and C1 to C3, for either manual.
  - Keys — **[GUI]** what a key plays: the upper manual, the lower, both, or the
    pedals; *lower under* and *pedals under* split the keyboard, each with an
    octave of its own.
  - The rotary — **[GUI]** seen from above, turning as fast as it does and still
    when nothing sounds. *Stop*, *Slow* and *Fast* are beside it; the horn gets there
    in under a second and the drum takes four. Drag either microphone round and
    away. *Rotary* page: how fast slow and fast are, how long it takes to change,
    drum against horn, its amplifier's drive, how much of the cabinet is heard.
    It can be switched off, for one after it in the chain.
  - Hands and feet — **[GUI]** the wheel is the rotary's speed, the expression
    pedal or nothing; the sustain pedal holds the notes, or is fast while it is
    down, or changes the rotary over each time. Controller 11 is the expression.
  - Cost: with everything out, ten keys and the rotary 2.4 % of a core, and no
    more for thirty.
  - Limits: a note's own tuning (scales, bends of one note of a chord) does
    nothing here: all of them come off one shaft. The bend wheel bends the
    whole organ. MIDI channels are not manuals: use the split, or two tracks.
- For both: **[Headless]** in tune, how long a note rings, bark against distance, what
  folds back, the gear table, percussion's rules, the vibrato's depth, the
  rotary's Doppler and its ramps are measured by `dsp/tests/electric.rs`,
  `dsp/tests/organ.rs` and the tests beside the code; a different block size is the
  same sound to the bit (within 0.006 % of full scale with an amplifier in it).
- **Machinery** — a built-in instrument of what turns, strikes, hisses and squeals in
  a factory. Every sound is worked out from a model; nothing in it is a recording.
  - Sounds — **[GUI]** 50 in the list at the top of its window (Played by the key,
    Running by themselves, In time with the song, To be struck, Alarms and horns,
    Places).
  - Two works on one shaft — **[GUI]** each one of thirteen: electric motor,
    engine, gears, turbine, steam, press, ratchet, squeal, saw, current
    (transformer and arc), siren, relays, pump. Each has four knobs of its own,
    named after what they do to it (how many cylinders, how far off its middle,
    how hard it is pressed), and a gear, a place between left and right, and a
    level.
  - What turns the shaft — **[GUI]** *The key*: teeth, poles or cylinders go by as
    often as the note has it, so it plays in tune. *Its own speed*: so many turns
    a second. *The song*: a turn is a note length, from four bars to a 1/32,
    and it follows the tempo. *Once a note*: one turn, for hits. In the last three
    the key is the pitch of the housing.
  - Shaft — **[GUI]** how long it takes to run up and down, a flywheel (the heavier,
    the more the pitch does so too), surge, load, wear.
  - Housing — **[GUI]** ten things it can be bolted to, from sheet iron and pipe to
    oil drum, cable and anvil: how much of it is heard, its tune, whether it follows
    the key, how long it rings, dullness, where it is struck, and loose parts that
    rattle.
  - Keys — **[GUI]** a machine for each of up to sixteen notes, or one machine that
    goes over from key to key in the time *change* says.
  - Hands — **[GUI]** the wheel is load, speed, surge or rattle; the bender up to 24
    semitones; how hard a key is struck is loudness and load. Pitch and modulation
    drawn on a note are played by that note alone.
  - Its window — **[GUI]** both works drawn as what they are, with as many teeth,
    cylinders, blades or contacts as they have, turning as they turn (slower than
    they do where no eye could follow), and how many turns a minute that is.
  - Cost: four notes with both works are 1 to 3.5 % of a core, sixteen 5 to 13 %.
  - **[Headless]** tuning, timing, that a hit ends, that the size of a block changes no
    bit, and how loud each sound is, are measured by `dsp/tests/machinery.rs`; how it
    is made is in `crates/dsp/notes/machinery.md`.
- **Semi-Modular** — a built-in instrument patched like a semi-modular
  synthesiser: modules that are already wired to each other (normalled), so it
  sounds before a cable is in, and a jack field where a cable takes the place of
  what was wired there. Every voice is a whole copy of the patch, cables and
  all.
  - The modules — two VCOs, a mixer (VCO 1, VCO 2, VCO 1's sub, noise, the ring
    modulator and the VCA fed back, with a *drive* that overdrives it), a ring
    modulator (*Diode* or *Transistor*), a wavefolder (*Sine* or *Triangle*,
    with *symmetry*), the filter, a VCA (*Linear* or *Exponential*, with
    *velocity* and how far it is held *open*), two envelopes (ADSR, charged
    like a capacitor that aims past the top), a function generator (*rise*,
    *fall*, *shape*, *loop*), two LFOs (six shapes, free or restarting with the
    key), a noise source (*White*, *Pink*, *Red*, *Transistor*), sample and
    hold, a slew limiter, two attenuverters and a mult, and the keys' own
    outputs (pitch, gate, velocity, pressure, wheel, the note's own expression,
    and a fresh chance for every note).
  - Oscillators — **[GUI]** each VCO is one of seven models, picked by name;
    the pointer on a name says what it is after: Saw Core (Moog-style, with
    the dip of its reset), CEM3340 (Prophet-5, OB-Xa), DCO (Juno-106: in tune
    for ever, a sub an octave down, a clock that jitters), MS-20, ARP 2600
    (with its sine), Triangle Core (through-zero FM) and Complex (after the
    Buchla 259: a modulation oscillator inside, *Ratio*, *Index*, *Timbre*,
    *Symmetry*, *AM* and *Mod wave*). Each has five outputs (saw, pulse,
    triangle, sine, sub), linear and exponential FM, pulse width and its
    modulation, and *Off / Hard / Soft* sync; the second VCO is synced to the
    first's reset until a cable says otherwise. Each sounds as the circuit
    does: the shape of its waves, how its tracking falls off at the top, how
    it drifts and warms up after being switched on.
  - Nothing folds back — every edge and corner of every wave is drawn
    band-limited, and at Good and Best the whole voice runs at twice and four
    times the rate. On a sweep to the top octave, what folds back is 92 to
    93 dB down at Good and Best; with hard sync 78 dB (Good) and 92 dB (Best);
    with audio-rate FM 60 and 72 dB. Eco runs at the rate itself and is 75,
    65 and 48 dB down. The complex oscillator, synced with its timbre
    folded, is 76 dB down at Good and 75 at Best (its folder runs at twice
    the rate at Good), and 93 dB plain and with FM. At Eco it works as at
    Good (93, 76 and 51 dB down), and costs at Eco what it costs at Good;
    its list entry says so.
  - Filter — **[GUI]** the semi-modular's filter has thirteen models, each after
    a real circuit rather than a textbook: Clean (the first, a state-variable
    low pass that never bends), Ladder (Moog), Diode ladder (TB-303), OTA 4-pole
    (IR3109 of the Jupiter-8 and Junos, *Slope* 24/12 dB), CEM3320 (Prophet-5,
    OB-Xa), SSM2040 (Prophet-5 rev 1 and 2), Pole mixer (Xpander's fifteen
    *Modes*: four low-passes, three high-passes, two band-passes, a notch, a
    phaser, and four of those with a pole of low pass after), Sallen-Key (Korg
    35 of the MS-20, *LP/HP*), Diode pairs (Steiner-Parker, *Input* LP/BP/HP),
    State-variable (Oberheim SEM, *Mode* sweeping low to high pass, *Band pass*
    on/off), Slewing (Polivoks, *LP/BP*), CMOS (EDP Wasp, *LP/BP/HP/Notch*) and
    Low-pass gate (Buchla 292, *Both / Low pass / VCA* and *Decay*: a short gate
    plucks, and the tail falls slowly the way a vactrol's does).
    - Each bends where its circuit does (the ladder at its input and in every
      stage, the CEM3320 in its resonance loop, the MS-20 in its feedback
      clipper, the Polivoks by slewing), so *Drive* sounds different on each;
      turning up resonance thins the bass on the ladders as on the real ones.
    - Those that can (all but Clean, Diode ladder, State-variable and the gate)
      sing at full resonance with nothing played, starting from their own hiss
      within a third of a second, in tune with the cutoff to within 3 cents
      over five octaves. At 96 kHz the four-pole ones stay within that up to
      14 kHz.
    - *Spread* makes each voice a slightly different unit: its cutoff, tracking,
      resonance threshold and stages are moved a little, the same way every
      time for the same voice.
    - Quality — **[GUI]** Eco bends in one or two places and does not
      oversample; Good (the default) bends everywhere the circuit does, at
      twice the session's rate for Ladder, OTA 4-pole, CEM3320, Pole mixer,
      Sallen-Key, State-variable and the gate, at four times for the rest
      (eight for Slewing); Best also works out every bend twice, at about
      353 kHz.
      Played quietly the three are within 1 dB of each other (Eco loses a
      little of the top octave); driven, Good and Best are within half a dB in
      every harmonic, and what folds back is at least 70 dB down at both with
      the input four times over. Driven, Eco differs most on the Ladder, which
      at Eco bends only at its input, and what it folds back is 35 dB down or
      more.
    - The face draws each model's curve from the circuit's own analysis.
  - Hearing them — **[Headless]** `cargo run -p applause-dsp --example
    filters_tour -- tour.wav [Eco|Good|Best]` writes every model swept with a
    saw, resonance rising, then driven, and a list of when each starts.
  - Limits: cutoff is held between 5 Hz and 22 kHz (and under 0.45 of the
    rate); at Good, driven sixteen times over (four times the semi-modular's
    most), what folds back is 26 to 44 dB down in the six gentle models, which
    run at twice the session's rate, and 44 to 64 in the others; Best stays 42
    dB down or more. The Diode ladder, like a 303, stops just short of singing.
  - Effects — **[GUI]** the semi-modular's effect slots have thirteen analog
    models, each after a real unit and its quirks: Juno Chorus (*Mode* I, II and
    I+II, with its hiss), Dimension (four buttons of width), String Ensemble
    (three lines, *Chorus* and *Vibrato*), BBD Flanger (*Manual*, *Feedback*
    either way), BBD Delay (20 to 300 ms, darker and grainier the longer; past
    100% *Repeat* it howls and holds), Tape Echo (three heads in seven
    combinations, *Intensity* to the howl, *Wow*, a tape that gives way when
    *Drive*n, moving *Time* slides the pitch of what is on the tape), Spring
    Reverb (two or three springs that drip and boing, *Dwell*, and *Kick* to
    knock the tank), Plate Reverb (*Decay* 0.5 to 6 s, *Pre-delay*, *Damping*),
    Phaser (four or six stages, JFET or OTA, *Colour* feedback), Rotary Speaker
    (*Stop/Slow/Fast*; the horn comes up to speed in under a second, the drum
    in several), Ring Modulator (diode ring, transistor or plain multiplier,
    with carrier *Leak*), Frequency Shifter (up on the left and down on the
    right, or one of them, with *Feedback*) and Drive (valve, transistor, tape
    or diode clipper, with *Tone* and *Bias*).
    - Everything is stereo in and out; the units that were mono spread as they
      did (the Juno's two lines in opposite phase, the delay's *Spread*, the
      rotary's two microphones, the plate's two outputs).
    - *Mix* is equal-power, and what the dry passes through is delayed as the
      wet is, so a phaser at 50% notches where it should at every quality.
    - Quality — **[GUI]** Eco is the cheapest that still sounds like the unit
      (one pole pair where there were more, straight-line reads, no
      oversampling); Good (the default) has every filter and bend, oversampled
      where it bends; Best is the closest known: the clocked bucket-brigade
      model of Holters and Parker (a slow clock folds and images as the chip
      does), the tape's Jiles-Atherton hysteresis, the diode clipper's own
      equation, more Leslie reflections and spring sections. Played a phrase,
      Good is within 0.5 dB of Best on average over third-octave bands for
      every model, Eco within 1.3 dB; what folds back where something bends is
      at least 60 dB down at Good and 70 at Best (at Best all but the spring's
      driver are 95 dB down or more).
    - Switching model or quality while playing makes nothing on the audio
      thread: one block of memory, 256 kB at 48 kHz and 1 MB at 192 kHz, is
      made when the slot is prepared, enough for any model at any quality.
    - Cost, ns per stereo sample at 48 kHz on a 2.8 GHz Xeon: 13 to 158 at Eco,
      31 to 233 at Good, 55 to 563 at Best (the spring and the tape the
      dearest). Before the effects worked in runs of samples that was 21 to 185,
      66 to 294 and 72 to 593. Silence after a loud note costs no more than the
      note.
    - Known limits: the Juno's figures are as measured by others and widely
      reported, not by us; the Dimension's rates are round numbers, not
      measurements. A tail is endless when an echo is turned to feed itself;
      under that every loop dies away once nothing is played.
      Nobody has listened closely to them yet; a tour of all thirteen is
      rendered by **[Headless]** `cargo run -p applause-dsp --example fx_tour --
      out.wav [eco|good|best]`.
  - Patching — **[GUI]** under the knobs is the jack field: every module's
    sockets in a box of its own, inputs on the left, outputs on a dark plate.
    Drag from a socket to another to put a cable in; drag a plug off an input
    to move it, or into nothing to pull it out. Click a cable, or the input it
    is in, and the column at the side says where it goes, has a knob for how
    much of it arrives (−100 to 100 %), and a *Pull out* button; Delete does
    the same. A cable hangs in its own colour, sagging as far as it is long and
    fainter as less of it arrives. What an input hears with nothing plugged
    in is a faint line from where that comes from, brighter while the pointer
    is on either end; the pointer on a socket says it in words.
    - Up to 32 cables, and as many into one input as you like (they add). A
      cable carries the signal at the voice's own rate, sample by sample, so
      an oscillator can modulate another at audio rate. A cable from after the
      filter back into something before it is heard a sample later, as on the
      real thing.
    - Cables are parameters (three each: from, to and how much), so they are
      undone, saved, automated and kept in presets like any knob.
  - The pages — **[GUI]** *Oscillators*, *Filter* (with the mixer, folder and
    VCA), *Modulation* (envelopes, function, LFOs, slew, utilities) and
    *Voices* (how many, quality, *analog*, *spread*, *level*, glide, bend,
    vibrato, and the three effect slots); the jack field stays under whichever
    is open. *Sliders* has everything in a list.
  - Effect slots — **[GUI]** *Voices* page: three, one after another after
    the voices are summed, each any of the effects with its *amount*. A
    cable into *FX 1*, *FX 2* or *FX 3* in the jack field adds to that
    slot's amount, and one into *Pan* moves the voices across.
  - Voices — 1 to 16. With one, it plays mono: *legato* (only a new note with
    none held restarts the envelopes), *glide* in seconds, *RC* (a time
    constant: a third of the time to most of the way) or *Linear* (the same
    time over any interval), and *Last*, *Low* or *High* note priority; let go
    of the newest key and it goes back to the one still held. With more, a
    note goes to the voice it played last, then the quietest, then the oldest.
  - Analog — **[GUI]** one knob for how far every part of every voice is
    from its value on paper: the oscillators' tuning, width, drift and
    warm-up, the filter's spread, the VCA's bleed. Each voice is its own unit,
    the same way each time. A released voice stops bleeding and falls silent.
  - Quality — **[GUI]** *Eco*, *Good* (the default) and *Best* reach the
    oscillators, the filter and the effects; the three sound alike, within
    15 % in level.
  - Sounds — **[GUI]** 39 in the list at the top, all seen at once, by family
    (Basses, Leads, Pads, Brass, Keys, Plucks, Percussion, West Coast, Drones
    and Noises, Sequences), with a step either way; each loud as the others
    (within 4 dB where each is loudest), most through a chorus, an echo or a
    reverb. Those under Sequences play by themselves while a key is held. One click, one undo; turning something
    makes it "changed".
  - What it costs — at 48 kHz, optimised, 8 voices at Good with the plain
    filter take 4.7 % of a core (Eco 2.4 %, Best 9.5 %), one voice 0.7 %; a
    voice nobody is playing costs nothing, and nor does an effect once what
    it was given has died away in it. An effect adds 0.1 to 0.8 % to the
    eight voices. With a real filter model, 8 voices at Good take 4.9 %
    (State-variable, Low-pass gate) to 6.4 % (Slewing) of a core, because up
    to eight voices' filters are worked out side by side; a pad of eight notes
    from the list is about 6 %.
  - The window costs about 3 to 4 ms more a frame than none in a debug build,
    with every cable in, 600 to 760 shapes, and nothing at all while nothing
    moves.
  - Hearing it — **[Headless]** `cargo run -p applause-dsp --example
    modular_tour -- tour.wav [Eco|Good|Best]` plays a short phrase on fifteen of
    its sounds and writes a list of when each starts.
- **Spectral Synth** — a built-in instrument that makes its sound as a
  spectrum: up to 512 partials, each with its own level, frequency, place
  and way of dying, and bands of noise, put together by an inverse transform
  every few milliseconds (an oscillator bank for the few partials of a low or
  plain note). Nothing it makes is over the top of the sample rate, so
  nothing folds back.
  - *Tilt* makes it brighter, and at most 6 dB louder.
  - Sounds — **[GUI]** 40 in the list at the top of its window, all seen at
    once, by family (Pads, Bells and mallets, Organs, Choirs and vowels,
    Glass, Evolving, Basses, Leads, Plucks, Drones and noises), with a step
    either way; all about as loud as each other. One click, one undo.
  - Layers — **[GUI]** one, two or four spectra, each a formula (Sine, Saw,
    Square, Triangle, Pulse, Bright, Comb, Stiff, Bell, Bar, Drum,
    Undertones, Drawbars, each with a *shape*), a table of sixteen spectra
    read at a *position* (Brighter, Pulse width, Vowels, Sweep, Build, Odd to
    even, Organ, Digital), partials drawn by hand, or a sound taken apart.
    The pad beside the bars morphs between them: across between two, across
    and up between four; a morph from a bell to a saw slides the bell's
    partials onto the harmonics.
  - Drawing — **[GUI]** the bars are the shown layer's first 64 partials as
    they are made, and, lit over them while a note sounds, what the newest
    note's are after everything. Drag over the bars to draw: a layer that was
    not drawn becomes so, starting from what it was, and a stroke is one
    undo. A drawn filter is drawn the same way over what comes out.
  - Each partial — **[GUI]** *Partials* page: stretch (a stiff string's or a
    bell's spread), shift (a frequency shifter's inharmonic sound), odd and
    even, tilt in dB an octave, formant (the spectrum's peaks moved without
    the pitch), dying away with the higher ones sooner, blur (each partial
    following slowly), freeze, phases (aligned, random, or dispersed so a
    strike is not one spike), unison (1 to 8 copies of every partial,
    detuned in cents), and stereo (odd and even apart, each partial a place
    of its own).
  - Filters — **[GUI]** two, worked out at each partial's own frequency, so
    they never ring or blow up however fast they move: low, high and band
    pass and notch at 12, 24 or 48 dB, comb, phaser, five vowels to move
    between (A E I O U, men's formants from Peterson and Barney), and a
    curve drawn by hand. Each follows the key as far as it is told.
  - Noise — **[GUI]** *Noise* page: breath (some of every partial's power as
    noise around it, the way a flute is breathy), air (a band with its own
    attack and release, which can follow the key) and chiff (a band that
    dies away, the start of a pipe).
  - Moves — **[GUI]** *Moves* page: the amp envelope, two more, two LFOs
    (sine, triangle, saw, square, random that glides) and vibrato with a
    delay; *What moves what* is eight rows of a source (an envelope, an LFO,
    velocity, key, wheel, pressure, the note's own modulation, a chance of
    its own) onto any of 24 things, from pitch and the morph to the vowel and
    how many partials there are. The wheel brings in vibrato and a harder
    key is brighter until a sound says otherwise. Each note's own bend and
    modulation (note expression) are heard.
  - Play — **[GUI]** *Play* page: 1 to 16 voices, mono or legato with a
    glide, bend range, octave and tune, and the quality: Eco makes a
    spectrum every 5.3 ms, Good every 2.7, Best every 1.3; a note's partials
    follow a bend or a vibrato inside a frame, so none of them steps. Sixteen
    voices of the Warm Pad are about 4.5% of a core at Good (8% at Best).
  - A sound taken apart — **[GUI]** **[Menu]** *Take apart…* on a layer that
    plays a sound, or **Take a Sound Apart…** (`plugin.take-apart-sound`):
    a short recording with a pitch is read, and its harmonics' levels at up to 64
    moments are kept in the project (never the sound). The layer plays it at
    any pitch with its resonances where they were, from *from* and at
    *speed* (0 holds a moment).
  - The window — **[GUI]** the bars and the pad, what comes out with both
    filters' curve over it, and the knobs most worth turning; *Partials*,
    *Noise*, *Moves* and *Play* have the rest, and *Sliders* all of it.
  - Not yet: the noise of a sound taken apart is not kept (breath puts some
    back).
- **Sampler** — a built-in instrument made of your own recordings: one, or
  thousands over keys and velocities, or a loop cut into pieces.
  - Getting sounds in — **[GUI]** let files go over its window, from the
    sidebar or from the file manager (one recording, several, a folder of them,
    an `.sfz` or a SoundFont); or **Open…**, **Add…**, **Folder…** and
    **Instrument…** (an `.sfz` or a SoundFont) over the
    picture. **[Menu]** Open a Recording in the Sampler… (`plugin.sampler-open`),
    Add a Recording to the Sampler… (`plugin.sampler-add`), Open a Folder of
    Recordings in the Sampler… (`plugin.sampler-folder`), Open an SFZ or SoundFont
    in the Sampler… (`plugin.import-sfz`). A track that has another instrument gets
    a sampler, and so does one that an `.sfz` is dropped on. Each is one undo.
    Any sound file that can be read. The key and the loop that a WAV, an AIFF or a
    FLAC carries are used. The recordings are packed into the project; one that
    cannot be read is named in the window, its zones stay, and the rest plays.
  - Simple — **[GUI]** what a new one shows: one recording as large as the
    window, with its start and end, its loop and the loop's crossfade to be
    dragged on it (to where the sound crosses nothing, or with Shift anywhere),
    the wheel to come closer, and where each note is as it plays. The root
    key, fine tune, whether the pitch follows the key, the loop (forward, there
    and back, or until released), backwards and one shot stand in a row over it,
    and under it is the *Sound* page (below). The root key is what the file says
    (`smpl`), or its name (`Piano_C#3`), or what is heard; the loop is the
    file's.
  - Zones — **[GUI]** the keys across and the velocities up, with the keyboard
    under them to be played and lit by what sounds. Drag a zone by its middle or
    its edges, several together (Ctrl-click, or a box round them), Delete to take
    away; *Blend overlaps* crossfades those that lie over each other, by key and
    by velocity. *Zone* has a table of when what is picked plays (from and to
    which key and velocity, faded over how many; which turn of how many, by what
    chance) and its sample's settings (root, tune, loop, gain, pan, on release):
    drag a number, or double-click to type it. *Group* has what stops it (a
    hi-hat), and an envelope and a filter of its own once *Its own* is pressed. Files are laid out by their names: notes, MIDI numbers, soft and
    hard, `v1`, `rr1`; a kit by what its drums are called.
  - Pads — **[GUI]** sixteen at a time from C2, harder nearer the middle. A file
    let go on a pad is put there, several on it and the next.
  - Slices — **[GUI]** one recording cut at its hits (with a sensitivity), into
    4 to 64 even parts, or by hand: double-click to cut or to take a cut away,
    drag to move it. Each piece is on a key from C2 up. *Write as a clip*
    (**[Menu]** `plugin.slices-to-clip`) writes the notes that play them in order,
    over as many bars as makes the loop's tempo most like the song's.
  - The four are ways of looking at one map: turning from one to another
    changes nothing, and Simple is there for as long as there is one zone.
  - From a clip — **[GUI]** right-click an audio clip, *Turn into a Sampler*
    (**[Menu]** `clip.to-sampler`): a new track with a sampler that plays what
    the clip does, from a file or a take never saved.
  - Chopped — **[GUI]** right-click an audio clip, *Chop into Notes* (**[Menu]**
    `clip.chop`): the same with the clip cut at its hits, a piece on each key from C2
    up, and a clip of notes beside it that plays them where they were heard, its tempo,
    pitch and tightened timing with it. The recording itself is muted, and one undo takes
    all of it back. Move, repeat or leave out a note to make another beat of it; the
    cuts are on the sampler's Slices page. Of a long recording only the surest 92 hits
    are cut at, and one that plays backwards has to be turned round first.
  - SFZ — headers, `default_path`, `#include` and `#define`; keys, velocities
    and their crossfades, tuning, volume and pan, start and end, loops, the amp
    envelope, round robin and chance, choke groups, attack and release triggers,
    one filter. The status line says which of its opcodes were not done and
    which files were not there. Only what is in the SFZ's own folder or the one
    above it is read.
  - From a SoundFont — **[GUI]** a bank given to the sampler opens a window with
    what is in it: its instruments, by bank and drum kits if it has them, and its
    single samples, with a search over all of them. A click plays one, a
    double-click, Enter or *Put It in the Sampler* takes it. There is no question if
    the bank has one instrument. An instrument takes the place of all that was in
    the sampler; a single sample goes where a recording would (on the pad or the key
    it was let go on, or beside the others).
    What comes over: keys, velocities, root and tuning, loops, volume, pan, the
    envelope, the filter, the second envelope, both LFOs, what velocity does, and
    which hi-hat stops which. The sampler has one of some things that a bank has for
    every zone (the second envelope, a filter that velocity closes): it gets what
    most of the zones have. The status line says what was left out in words, such as
    "its reverb and chorus". Two samples that are the left and right of one
    recording are one, in stereo.
    The samples it needs are written once as WAVs, bit for bit, with their note and
    their loop, in `~/.local/share/applause/soundfonts/` in a folder of the bank's
    name, and are packed into the project when it is saved, like any recording.
  - Sound — **[GUI]** what all of it goes through, on one page in every view: the
    filter as a picture over its knobs, two envelopes and two LFOs (free up to
    1000 Hz, in the song's time, or so many times as fast as the note) in one box
    with a tab for each, pitch and level, and the voices (up to 64, mono and legato
    with a glide, bend, transposition, what a key struck twice does). What does
    nothing as things are set is not shown: the filter's knobs while it is off, a
    crossfade without a loop.
  - What moves what — **[GUI]** the chips along the bottom (velocity, key, wheel,
    pressure, chance, a note's own modulation, and what is heard of the note) and
    the tabs of the envelopes and LFOs. Drag one on to a knob, or click it (or
    *Connect to…*) for the list of everything it can move; a knob has a ring with
    how far it is moved. Eight at once, each with a tag to drag for how far. A
    filter that is off is turned on by what is connected to it, and its picture can
    be dropped on. Each note's own bend and modulation are heard.
  - At the speed of sound — **[GUI]** the chip *Sound* is what a note plays before
    its filter, and *Filter* what comes out of that; an LFO of more than forty
    turns a second, or in tune with the note, is as exact. They go wherever the
    others do, and pitch, tune, cutoff, resonance, volume and pan follow every
    bit of them: a recording that moves its own cutoff growls, and one whose pitch
    is moved by an LFO in tune with the note rings like a bell.
  - Quality — **[GUI]** Best is whole to 20 kHz however far a recording is
    moved, and what folds back is 97 dB under it; Good 82, Eco 69. *Dull* is as clean as Eco and
    soft on top, *Lo-fi* reads by straight lines, and *Vintage*
    reads without smoothing; *bits* and *rate* make an old machine of it.
    32 voices take 3.5 % of a core at Best and 2.9 % at Eco, 64 twice that; a
    24 dB filter in each adds half to two thirds. A note with something in it that is moved
    at the speed of sound takes up to a fifth more, and one that moves its own
    pitch up to twice as much.
  - Length — **[GUI]** the line at the bottom of the *Sound* page. *Goes with the
    pitch* is as a tape would have it, and how every project made before this
    plays. *Kept*: a recording lasts as long on every key, and its loop goes round
    as often. *In time with the song*: it lasts as many beats as it did, and
    follows the song's tempo as that changes. *speed* has it go by slower or
    faster whatever its pitch, down to standing still on one moment, and can be
    automated and moved by an envelope, an LFO or the wheel (*Speed* in the list of
    what moves what). Hits are heard once and on time. *pieces* is how long the
    stretches are that it is laid out of: short for drums, long for what has low
    notes or many at once. 32 notes take 6 % of a core so, and 3 % without.
    The tempo it was recorded at is heard in it the first time *In time with the
    song* is pressed, by *Listen* afterwards, or **[Menu]** Follow the Song's
    Tempo in the Sampler (`plugin.tempo-in-sampler`); a name with a tempo in it ("120 bpm")
    decides between that, twice and half of it.
  - Sounds — **[GUI]** 20 in the list at the top, of eight little recordings that
    are worked out when the program starts (glass, choir, strings, mallet, pluck,
    bass, a kit and a beat): there are no files. Over your own recordings a sound
    is what it does to them, and they stay.
- **FM Synth** — a built-in instrument of eight operators, any of which can
  modulate any other, or itself, by as much as is wanted and in either
  direction. An operator plays a sine or one of 32 tables of waves that turn into
  one another.
  - Sounds — **[GUI]** 57 in the *Sound* list, by family (Electric pianos,
    Organs, Basses, Bells, Mallets, Brass and reeds, Plucks and strings, Pads,
    Leads, Growls and voices, Drums and effects), with a step either way; all as loud as one another. One click, one undo.
  - The matrix — **[GUI]** *Table*: a column for each operator that pushes, a row
    for each that is pushed. Drag a cell up, or down for the other direction (in
    another colour); double-click for nothing. The squares from corner to corner
    are feedback. The row under it is how much of each is heard. A cell glows with
    what is going through it.
  - The same as a map — **[GUI]** *Map*: eight dots with arrows between them. Pull
    an arrow out of one and let go of it on another, or back on itself for
    feedback; the number on an arrow is dragged for how much and double-clicked
    away. An operator that is off is turned on by an arrow, or by a cell that is
    turned.
  - Patterns — **[GUI]** twelve ways to begin (a pair, stacks, one on many, many on
    one, a tree, a ring…), each drawn in the list. One click, one undo; only the
    matrix and what is heard is changed.
  - An operator — **[GUI]** picked by its number wherever that is written. Its
    pitch is a ratio (½, 1 to 32, and *fine* between) or a frequency that stays
    where it is; detune; the place in its cycle a note begins, or anywhere (*Free*);
    level, how much of it is heard, pan; how it answers to velocity, and to the
    keys under and over the middle one; and an envelope of its own. What the
    others do to it is *Phase* (as the classic machines have it), *Frequency*
    (through zero), *Level* or *Ring*.
  - Waves — **[GUI]** the picture is dragged along to go through a table, and the
    list has all of them: sine to triangle, square and saw; the eight waves of the
    four-operator machines; half, whole, folded and bent sines; resonant peaks;
    vowels and formants; drawbars, metal, grit; synced and already modulated. The
    operator's envelope and the first LFO have a knob each for moving it through.
  - Envelopes — **[GUI]** delay, attack, a fast fall to a *middle*, a slow one to
    *sustain*, release, and how bent what rises and falls is. Drag the corners,
    and the small rings between them for the bend; the other operators' are drawn
    faintly behind. One more for the filter, and one that is free.
  - The filter, three LFOs — **[GUI]** pages under the matrix. The filter is the
    PolySynth's, with its curve over the spectrum of what comes out; off, it is
    turned on by turning a knob of it or connecting something to one. An LFO is
    free up to 1000 Hz, in the song's time, or so many times as fast as the note
    (⅛ to 16); it begins with each note or runs for all of them together, and can
    fade in.
  - What moves what — **[GUI]** a row of chips along the bottom, as the PolySynth
    has: LFOs, envelopes (also the picked operator's), velocity, key, wheel,
    pressure, a note's own bend, chance and four macros. Drag one onto a knob, a
    cell of the matrix, an arrow, an operator or the wave; or click it for the
    list. Sixteen at once, each with its own tag to drag or pull out.
  - One moved by another at the speed of sound — **[GUI]** the operators and the
    filter are chips as well: drag an operator's tab, its dot on the map, or the
    name of the filter's page on to any knob, or right-click it for the list. On
    to another operator it is the matrix. It need not be on for that, nor heard:
    those only say whether it is heard as well. An LFO of more than forty turns a
    second is as exact. What cannot go as fast (pan, the detune of the copies,
    envelope times, the rates of the LFOs) goes by the average over a third of a
    thousandth of a second. A sound with one slot moved so costs between a
    twentieth and a fifth more than with an envelope in it, and up to two fifths
    more where the slot moves all the operators at once, as the pitch does.
  - Playing — **[GUI]** Poly, Mono or Legato, 1 to 16 voices, glide, bend range,
    transposition, vibrato, up to eight copies of a note detuned and spread. Each
    note's own bend and modulation are heard.
  - Quality — **[GUI]** Eco, Good and Best work at one, two and four times the
    sample rate. Eight notes of a typical patch take 2.2 % of a core at Good, and
    sixteen notes of eight sines each 2.1 %.
  - What comes out — **[GUI]** its wave, standing still, or its spectrum.
  - Graph — **[GUI]** the graph inside a note that PolySynth has (see there), with the
    same six effects: *Graph* at the top of the window, in place of the matrix. Its
    boxes are what is heard of each operator, the filter and out; who pushes whom stays
    in the matrix. There is no amp among them, since every operator goes up and down by
    its own envelope, so an effect rings on wherever it is. An effect that is there is
    in the list of what a chip can move, by its name.
    - Sixteen notes cost 1.3 % of a core with no graph, 2.2 % with one, and 1.5 to 5 %
      more for each effect: about twice what one costs in PolySynth, since the notes
      have two sides here. Measured on a busy cloud machine.
    - Sounds that use it: Hot Tines, Folded Floor, Glass Pipe, Broken Speaker.
  - Limits: no effects of its own; put a chorus or a reverb after it. It does not
    read the files of other FM machines (`.syx`), and has no waves drawn by hand.
- **Wavetable Synth** — a built-in instrument of three oscillators, each of which
  can be one of eight different things, two filters, eight effects, and hardly
  anything that cannot be moved by something else, by a hand's gesture or at the
  speed of sound.
  - Sounds — **[GUI]** 85 in the *Sound* list, by family (Basses, Growls and
    voices, Leads, Keys, Plucks, Bells, For arpeggios, Strings and brass, Pads,
    Drones and textures, Effects), with a step either way; within a decibel of
    one another. One click, one undo, with what is drawn in them.
  - *Vary* — **[GUI]** beside the list: another sound like the one there is, *A
    little*, *More* or *A lot* away from it. It turns what makes a difference as
    things are set (positions, warps, filters, times, how far things are moved) and
    leaves the modules, the tables, what is connected to what and the tuning alone.
    Its list stays open for another and another; each is one undo.
    In PolySynth and FM too. What comes of it is played first, where nobody hears
    it, and its volume set so that it is about as loud as the one before; one that
    would be silent is not offered. In FM the operators' ratios and who pushes whom
    stay, in PolySynth the waves go at most some way towards the next one.
  - An oscillator is — **[GUI]** picked from the list beside its number:
    - *Wavetable*: 79 tables, or one of your own; the frames run into one another
      or step. Two warps one after the other, each from the list: *Bend, Pinch,
      Lean, Sync, Soft sync, Mirror, Steps, Squeeze, Ripple, Twist* do something
      to the way through the wave, and *Stretch harmonics, Shift formants, Cut low*
      and *Cut high harmonics, Odd or even, Disperse, Comb harmonics, Smear,
      Scatter, Tilt* and *Contrast* to its harmonics. *Tilt* is up to twelve
      decibels an octave darker or brighter; *Contrast* leaves only the loudest, or
      makes all of them alike.
    - *Analog*: sine to triangle, saw and pulse on one knob, pulse width, sync.
    - *FM stack*: two that push it, in a row or side by side, one of them also
      itself.
    - *Phase bend*: a sine hurried through its turn, with a peak that can be led
      up, two waves by turns.
    - *Harmonics*: up to 64 by themselves: tilt, odd or even, stretched as in a
      bell, a formant.
    - *Noise*: hiss, held, crackle or chaos, with a pitch or without.
    - *Pluck*: a string, or towards a bar; struck, or blown.
    - *Cloud*: the same tables, or one of your own, in short grains, four at a time
      for each copy: where in the table, how far around that, how long (a hundredth
      of a second to a whole one) and how scattered. They are scattered out of tune,
      or over octaves, fifths or a major or minor chord. With none of it they are
      in step and come to the plain wave.
  - What is shown — **[GUI]** what does something as things are set: an oscillator, a
    filter or an effect that is off is only its name and its picture (click an
    oscillator's to turn it on), and detune comes with the second copy. What is off
    but moves something else has its knobs as well.
  - Its picture — **[GUI]** its waves one behind another, with the one that is
    heard among them. Drag up and down in it to go through the table, or to turn
    the first knob of whatever else it is.
  - Copies — **[GUI]** *unison*: up to 16, detuned and wide. *More* has how they are
    spaced, blended and spread over the table. Four of the spacings are out of tune;
    the others are chords and intervals, so that one key plays all of it: octaves,
    fifths, an octave below, major, minor, suspended, major and minor sevenths, a
    minor ninth, fourths, whole tones, and the harmonics (an organ's drawbars). It
    also has where in the wave a note begins and how much of that is left to
    chance, and whether it follows the keys.
  - One moved by another at the speed of sound — **[GUI]** the oscillators, the sub,
    the noise and both filters are chips like an envelope's (their names, above
    their pictures). Drag one onto any knob, or onto the picture of an oscillator,
    where there are places for its *phase*, its *frequency* (through zero), and a
    *ring*. It may be dropped on itself. It need not be turned on for that, nor
    its level turned up: its switch and its level only say whether it is heard as
    well (*Hear it*). An LFO of more than forty turns a second is as exact.
  - The filters — **[GUI]** two, each one of 39 kinds: clean ones of 12 and 24 dB,
    shelves, a peak, a notch; the machines of the analog filter effect (ladder,
    diode ladder, OTA, CEM and SSM chips, Sallen-Key, diode pairs, slew-limited,
    CMOS…); combs; vowels; phasers; a crusher, a ring modulator and a folder.
    Both curves are in one picture. Drag a ring in it, along for the cutoff and up
    for how sharp it is; that also brings up that filter's knobs.
    Each has drive, what it has of its own (*bass*, *vowel*, *spacing*…), key
    tracking, mix, a spread between left and right, level. Every oscillator says how
    much of it goes to which and how much past both, and *1 into 2* puts them in a
    row.
  - Envelopes — **[GUI]** four, as the FM synth's: drag the corners and the rings.
    They and the LFOs have a tab each in one box, and a tab is also what is dragged
    on to a knob.
  - LFOs — **[GUI]** four, and what they do is drawn: double-click for a point, drag
    the ring between two for a bend, double-click that for a step; or *Steps* and
    draw across. Ruled into 3 to 16 parts. *Shapes…* has some to go on from.
    Free up to 1000 Hz, in the song's time, or so many times as fast as the note;
    begun by each note, one for all notes together, or
    once and then still, which makes an envelope of it; smoothing, a delay, a
    fade-in.
  - What moves what — **[GUI]** the chips along the bottom of every page (on the first
    page, those of the envelopes, LFOs and macros are where these are set):
    envelopes, LFOs, four macros, velocity, key, a curve that is drawn over the keys, wheel,
    pressure, a note's own bend, chance, every other note, always, and what makes a
    sound. Drag one onto a knob or a picture, or click it for the list of what there
    is to move as things are set. Whatever is off and has to be on for that is
    turned on with it. 32 at once, each with a tag: drag that for how far, and drop
    another chip on it for that one to say how much of it there is.
    *Modulation* page: all of them as a list, and there each has a bend as well.
  - Tables of your own — **[GUI]** *Tables* page, or *Edit* beside a table. One for each
    oscillator, up to 256 frames of 2048 samples.
    - Draw a frame freely, with straight lines or in steps, held to a grid if you
      like; or by its harmonics, how loud each is and where it begins. A stroke is
      heard while it is made and is one undo. Drawing in one of the built-in tables
      makes a copy that is yours.
    - The frames are along the bottom: click, drag to another place, *Add*,
      *Delete*. *Let go* makes a frame what comes between its neighbours: nothing
      new until the next, one fading into the other, or their harmonics moving over.
      Spread what there is over more frames or fewer.
    - *Loudest, Centre, Line up, Smooth, Phases off, Backwards, Upside down, Octave
      up*, fewer heights or steps, plain waves: for the frame or for all of them.
    - By a formula of `x` (once round) and `t` (through the table), with eight
      examples; what is wrong with one is said, and at which letter.
    - *From the sound*: a table of whatever the oscillator plays as it is set (a
      warped table, an FM stack from no depth to all of it, a pulse…), which it
      plays from then on. Its two warps are free again, and what moved that knob
      goes through the table. What other oscillators push it with is not in it, and
      there is none to be made of a *Noise* or a *Cloud*.
    - *Import*, or drop a file on the drawing or on an oscillator: a WAV that is a
      table (its own mark says how long a frame is, or you do), or any recording
      with a pitch, which is cut into its cycles. *Export* writes a WAV that other
      programs read.
  - Sub and noise — **[GUI]** one more of each, besides the three, in the tabs beside
    the filters'.
  - Effects — **[GUI]** distortion, chorus, flanger, phaser, equalizer, compressor,
    delay, reverb, in any order: the arrows beside a name move it. Sixteen of their
    knobs can be moved by a chip; what is after all the notes follows the newest.
    The delay has *Morph* here too, from echoes to a reverb; no chip moves it.
  - Playing — **[GUI]** Poly, Mono or Legato, 1 to 32 voices, glide, bend range,
    vibrato, drift, velocity. Each note's own bend, pressure and modulation are
    heard.
  - Quality — **[GUI]** Eco, Good and Best work at one, two and four times the
    sample rate. *Phase bend* and the warps do not need it: they are smoothed just
    where a bent wave has its corners, and a warped table is read with as many
    harmonics at every moment as there is room for. *Phase bend* is as clean at
    Eco as it would otherwise be at Best. A saw or a pulse that pushes another's
    phase does not need it either: where it jumps, what it pushes jumps with it,
    and that is smoothed. What a higher rate helps is one oscillator that pushes
    another hard, or pushes its frequency.
  - Cost, of one core at 48 kHz in blocks of 256 (the machine measured on has AVX2):
    one oscillator, 8 notes 0.8 %; three oscillators and two filters, 8 notes 2.9 %;
    the same with seven copies of each 10 %; everything on, 16 notes 36 %. Nothing
    is spent on what is off, or when nothing sounds. Something moved by an
    oscillator costs a tenth more than moved by an LFO, or less; an oscillator that
    moves itself costs about twice what it does otherwise.
  - Graph — **[GUI]** the graph inside a note that PolySynth has (see there), with the
    same six effects: the page *Graph*. Its boxes are the three oscillators, the sub, the
    noise, both filters, the amp and out. What goes to each filter and past them is set by
    *to* and *past* on the first page, as before, and is drawn thin; the first wire from a
    sound turns its other ways into wires that are as loud, so nothing changes but what
    you changed, and taking the effect out puts all of it back. An effect that is there is
    in the list of what a chip can move, by its name.
    - Sixteen notes cost 1.5 % of a core with no graph, 2.5 % with one, and 1.5 to 5 %
      more for each effect. Measured on a busy cloud machine.
    - Sounds that use it: Clean Under, Loud Chords, Breath on Wire, Walking Notches.
  - Limits: a table of 256 different frames adds up to 1.4 MB to a project (most add
    some kilobytes). It does not read other synthesisers' presets.
- Side-chain source — **[GUI]** "side-chain: …" in the editor's bar, a picker that
  lists every track but this one (the model rejects a slot keyed from its own track)
  and shows which one it is. Of the built-in plugins it is on those that do something
  with it: Compressor, Gate, EQ, Multiband, Filter, Glitch, Vocal Tune and Vocoder.
- A plugin's window opens beside the browser and the track list where there is room, so
  that the track and its strip stay in sight; it stays where it is put.
- Oversampling of any plugin — **[GUI]** "oversample" at the top of a plugin's
  window, *Oversampling* in the menu of its slot (the way for one that is showing
  its own editor), and *Set Plugin Oversampling…* in the palette: 2, 4 or 8 times
  the project's rate, for built-in, CLAP, VST3 and LV2 plugins, instruments and
  effects. What a distortion makes too high for the project's rate is then
  filtered away instead of folding back as false tones.
  - *Only When Exporting* keeps the plugin as it is while the song is played, and
    oversamples it wherever sound is written to a file: Export Audio, stems and
    freezing a track. The plugin that is played is put by meanwhile and comes back
    with everything in it, and its window stays open.
  - It costs as many times what the plugin does, and 0.4 to 1.2 % of a core for the
    filters. It is 69 to 79 samples late (1.6 ms) for an effect and half of that
    for an instrument, which the other tracks wait for.
  - It is kept with the project, undone, and copied with the plugin and its track.
    A preset leaves it as it is.
  - Nothing is run at more than 384 kHz: in a project at 96 kHz, 8 times is 4.
  - A plugin that will not start at the higher rate says so like any that is
    missing; one that is to be oversampled only in an export stops the export, with
    the reason, rather than be left out of it.
  - Changing it makes the plugin again: its notes are cut, and an open editor of its
    own is closed and opened again.
  - The Saturator, the transient shaper and the synthesisers with a quality to
    choose have their own ways besides, which are cheaper and less late. There is
    no need for both.
- Vocal Tune and the vocoder listen to their side-chain's track rather than being
  worked by it: they are given its notes along with its sound, both as they are at
  that moment, and from before its fader, so that it can be muted and still sing or
  speak there. Every other effect hears what comes out of the fader, up to a
  block late, as before.
- The plugin's own editor — **[GUI]** opens in a window this app creates
  (embedded X11) or in the plugin's own (floating); a knob moved *there* reaches
  the document as an undoable edit and can be automated. While Applause is the
  app in use, editors **stay above the main window** (the window manager's
  "above", dropped when another app is in use); Preferences ▸ "Keep plugin and
  popped-out windows above the main window" turns it off. The popped-out mixer
  and roll ask for the same, which only an X11 session honours
  (`APPLAUSE_FORCE_X11=1`): Wayland gives an app no say in how its own
  windows stack.
  - The first time a plugin's editor is opened it is **tried out first** in the
    process that scans for plugins, in a window nobody sees, which takes about
    half a second. If that process dies, the editor is refused, the status line
    says why, and the sliders come up instead. The answer is kept with the
    scan's, until the plugin changes or **Rescan plugins** is used
    (`hosts::trial`, `session::trial`). Not for an editor with a window of its
    own.
  - Odin 2, Foam, Three Osc and bb_delay (CLAP) open their own editors. They only
    ever had sliders, because their answer to "show" is no even when they do.
  - A VST3 or LV2 editor that is closed and opened again is drawn again. Those
    made in Rust and drawn with GL (Three Osc, Diopser, Crisp) came back blank
    (`hosts::numbers`).
  - An editor that makes its window and leaves it to the host to show it is
    shown. EnvelopedSine and FDN64Reverb (VST3) were black (`hosts::shown`).
- A strip over the plugin's own editor — **[GUI]** the same bypass, level,
  presets and keyboard, above what the plugin draws, in every format. Presets
  are stepped through and not saved from it, and it offers them only in a window
  with room for them. A plugin nearly as high as the screen loses the keyboard
  first and then the strip, so that its own foot stays on the screen.
  Preferences ▸ "A strip over each plugin's own window" turns it off.
  - Not on a plugin that opens a window of its own (Cardinal): there is nowhere
    to put it. Its level is on its track, its bypass and presets in the rack.
- A plugin's editor is live — **[GUI]** meters, tuners, scopes and spectra move
  while its window is open, with the transport rolling or stopped, and its knobs
  follow automation, undo and the generic editor. LV2 control outputs and atom
  messages cross both ways (`hosts::lv2_link`); a VST3 controller hears its
  processor's output parameters and messages (`hosts::vst3_link`). Nothing is
  sent while no editor is open.
  - A tuner or meter on an armed track hears the input only with **Monitor
    Inputs While Armed** on: off out of the box, remembered on this machine,
    under **Listen** in the Audio Device dialog and in the menus.
  - An LV2 editor with a function missing from it says which on the status line
    and leaves the box of sliders.
  - An LV2 editor that reads its plugin directly (`instance-access`: JUCE's,
    Qt's, some of DPF's) opens like any other. It is lent the running plugin,
    which is not freed until the editor is gone, however the plugin goes
    (`hosts::lv2_lent`). MixMaxTrix's (LV2) crashes in every host, which the
    trial above finds out.
  - What is done in a plugin's window is not undone by an undo of something else,
    and a preset loaded there is what the project has from then on, its knobs
    included. A plugin that says it is later than it was is lined up again.
  - Editors keep moving while the main window is minimised, on Wayland as well.
  - Not there: LV2 plugins offering only an external or GTK window have no editor
    here. What an LV2 plugin keeps outside its ports (a loaded sample, a
    Cardinal patch) is saved with the project if it has the `state` extension.
    A file it names is named where it is, and not copied into the project.
- Removing a plugin frees it — in every format, on the thread that made it, half
  a second after the engine has let go of it (`hosts::ending`). The last copy
  from any one library stays in memory until another takes its place, because
  some toolkits cannot be shut down and started again.
- A CLAP plugin is handed every port it has. The first output is the one heard, and the
  others on tracks of their own; a second input is the side-chain.
- A plugin is made in clean memory: what it asks for while it is being made is
  wiped first (`hosts::clean`). Surge XT Effects reads fields it has not set, and
  ended the program when it was made a second time. It costs memory in a plugin
  that reserves a lot and leaves it alone: 50 MB for plugdata and Shortcircuit XT.
- Quitting does not run the plugins' own closing code, some of which crashes
  (`applause_session::leave`). The same goes for `applause render`, so a render
  that worked never reports that it failed.
- Run in a process of its own — **[GUI]** a plugin slot's right-click menu, and
  the Preferences under **Plugins**: "Only the plugins I choose" (how it starts,
  with none chosen) or "Every plugin"; also **[Menu]** "Run Plugin in a Process
  of Its Own…" and "Run Every Plugin in a Process of Its Own". CLAP, VST3 and
  LV2. It is for the plugin and not for the one copy, and it is this machine's
  setting, not the project's (`$XDG_CONFIG_HOME/applause/plugins-apart.json`).
  With nothing chosen, plugins are hosted exactly as before.
  - Choosing it for a plugin that is in use moves every copy over with its patch,
    and its editor is opened again. It sounds the same there: of 308 installed
    plugins, the 278 that play the same thing twice played it there bit for bit,
    and the others differ from themselves here as well.
  - All copies of one plugin share one process (`hosts::apart`), which ends with
    the last of them, and with Applause however that ends.
  - It costs 10 to 20 microseconds a block for each copy, whatever the buffer (40
    copies took 0.4 ms), and 5 to 160 MB for each plugin, most of which it
    would have used anyway. The first LV2 plugin takes a third of a second to
    start. With every core busy no block was late; an overloaded machine can
    still miss one at 64 frames. A plugin that answers too late is passed through
    (an effect) or silent (an instrument) for that block.
  - Notes kept for a plugin that was late go over with the next block it plays;
    if those and the new ones are more than fit, none of the kept ones go and the
    plugin is told to let go of everything first, rather than the newest, among
    them the ends of notes, being left off.
  - A bounce, a freeze and `applause render` run the same plugins apart, and wait
    for them as long as it takes.
  - It keeps in crashes and hangs. It is not protection from a plugin that means
    harm: the process has the same rights as Applause.
- When such a plugin crashes or hangs — **[GUI]** the project plays on. The slot
  turns red in the mixer and on the rack, the status line says why, and the slot's
  menu and its window have **Restart** (also **[Menu]** "Restart Plugin…"). An
  effect passes its sound through meanwhile and an instrument is silent. One
  that does not answer for a second is stopped.
  - Restart brings back every copy: the knobs as the project has them, and the
    rest of the patch as it was last read. That is when the project was saved, and
    while its own editor is open or it moves something itself also every ten
    seconds or so, if it has changed.
  - Where a plugin's editor failed its trial, the message offers the switch.
- Plugins know where the song is — hosted plugins are told the position, beat,
  tempo, meter, bar, loop and whether it is playing or recording, so a synced
  delay, LFO or arpeggiator is in time.
  - A plugin is told the place of the sound it is handed. Behind a plugin with
    latency that is a little before the playhead, so its beat falls on the beat
    you hear. Just after Play it can be before the start of the song.
  - Stopped, it is told the playhead's place and that nothing moves. It still
    runs, so an echo dies away and a free-running LFO goes on.
  - Tempo changes, loop wraps and locates inside a block reach CLAP and LV2 on
    their own sample. VST3 has one position a block, so they reach it at the next
    block. An LV2 plugin is told only if it asks (`time:Position`).
  - A bounce or a freeze is told the same as playback, except that it neither
    loops nor records.
- A CLAP plugin's parameters — **[GUI]** in the box of sliders, as automation
  lanes and for MIDI learn, like the other formats'. Thousands are fine: values
  a plugin is slow to give are read over the first frames, and only the rows in
  sight are drawn. Undoing the first turn of a knob puts it back to the plugin's
  patch, and the mark on a built-in's slider is at its default.
- Freeze — **[Menu]** "Freeze Track": renders the track's instrument and
  inserts, bypasses them, mutes the clips that made the sound and puts the
  render on the track. Fader, pan, sends and gain automation keep working; one
  undo thaws it. Refused for a track other tracks feed.
- Presets — **[GUI]** right-click a slot ▸ Presets: load one, Save Preset… (named
  in a small window), or Delete. A preset is the plugin's parameters plus its
  own state chunk, kept per plugin on this machine
  (`$XDG_DATA_HOME/applause/presets`) and found again after the plugin moves
  or upgrades. Loading one is a single undo step that puts back exactly what
  was playing.
- Plugin delay compensation — **[Headless]** (engine behaviour; no UI wanted).
  Whatever a plugin keeps back, everything is together again: tracks on their way to a
  bus or the master, each send, before the fader or after it, and so a headphone mix, and
  what an effect is keyed by. A compressor on the bass hears a kick at the moment it was
  played, whichever of the two tracks has something late on it: the earlier waits for
  the later. What is drawn for a fader, a mute, a pan, a send, a shelf, a plugin's
  knob or its being on is on the sound it was drawn over, however late that gets there.

## Recording & input

**[Menu]** Everything here that is a verb is under **Settings**, with the
device it is about; the windows are also where the things they are about are:
an audio strip's **in** button, the Audio Device dialog.

- Audio device — **[GUI]** a dialog: output device, sample rate, buffer size,
  input device and channel, the live MIDI inputs, the recording delay, and how
  much of what comes in is remembered. Asking for a device that cannot be
  opened **leaves the one that was playing open** and says so; why it could
  not is said in words first (another program has it, it is not connected, it
  cannot do that rate, this user may not use it) and then as the backend said
  it. An input at another rate than the output, or one that could not be had,
  is on the status line.
- Several processor cores — **[GUI]** *Processor cores* in the Audio Device dialog: tracks
  are worked out side by side, so that a bigger song plays without dropouts, and a file is
  exported sooner. *Automatic* leaves one core for the window and uses up to eight. It is
  this machine's setting, applies at once, and **sounds exactly the same** whatever it is.
  - 24 synths with four effects each, on three busses, took 35 % of the time one core has
    for it and 14 % on three cores; eight seconds of them were exported in 0.8 s, not 2.
    With four tracks or fewer it makes no difference while playing.
  - One track with its effects is one core's work, and a bus waits for what goes to it: so
    one very heavy track is helped by *Freeze* and not by this. Tracks that are armed, have
    a loop, are soloed in a listen mode, or whose sound a window is showing are worked out
    one after another, beside the others.
  - Not in the browser version.
- Every input at once — **[Menu]** *All Inputs…*, **[GUI]** also from the
  bottom of any input menu and from the dialog. A row a socket: its number, a
  **name** to type ("Kick", "Vocal"), a meter with the average, the peak, a
  held line and a **clip light that stays on** until the meter is clicked, the
  loudest peak in dBFS, and that **in words** — *no signal*, *very quiet*,
  *quiet*, *good level*, *nearly clipping*, *clipped* — with what to do about
  it on hover; which tracks record from it; **+ Track** (a new audio track,
  armed, recording from that socket, one undo); a **trim**; **Tune**. Up to
  64 inputs. Nothing has to be armed for a meter to move, and the inputs are
  only measured while something is showing them.
- Long recordings — nothing to switch on. A song may have **more sound in it
  than fits in memory**: once what it plays adds up to more than half a gigabyte
  (about three quarters of an hour of one microphone), the longest recordings,
  imported files and frozen tracks are moved to a file on the disk, beside the
  song and never while something is recorded, and are played from there. The
  program reads ten seconds ahead of the song, and of where its loop begins. The
  file is in the folder takes are kept in, has no name, and is gone when the song
  is closed or the program ends, however it ends. The sound is the same to the
  last bit. Not in the browser.
- Names — **[GUI]** typed in that window, kept **per interface on this
  machine**, and shown wherever an input is picked: `in 3 Kick` on a strip,
  `In 5–6 OH L + OH R` in a menu. A socket nobody has named is called **what
  the sound server calls it** where it says anything worth saying (JACK and
  PipeWire: `Left`, `Right`, `Mic 3`; a bare `capture_3` or `AUX2` is only
  the number again), shown greyed in the name box until something is typed
  over it. What is typed wins, and the server's names are never saved as if
  they had been.
- Trim — **[GUI]** the decibel box on each row of All Inputs: drag it, type
  in it, double-click for none; ±24 dB, kept **per interface on this
  machine**. It is in what is **heard** of that socket through a track. A
  **take is as it came in** unless *Record with the trims* at the foot of the
  window is ticked, when the trims are in the takes as well (once, not
  twice). The window's own meters stay what the interface gave, and a
  strip's input meter is what its take will hold: no trim in here undoes a
  clip.
- Per-track input source — **[GUI]** the **in** button at the top of every
  audio strip and under the name on its header, the **Input** submenu of a track's right-click menu (header or
  strip), and a row per audio track in the audio dialog — one menu in all of
  them: follow the default, any channel, the pairs an interface is wired in
  (1–2, 3–4, …), **any two sockets as a pair** (`in 2+7`, and 2–3 is in
  there too), every row with **its level moving beside it**, **Tune**, the
  outputs that can be recorded, then how the track is heard, then the ways to
  All Inputs and the dialog. The button names the choice (`in 3`, `in 1–2`), bracketed while it
  follows the default (`in (1)`). Not an edit (no undo entry, not dirty) and
  **not in the song** — channel numbers are this machine's sockets — but
  **kept per project on this machine** with its recent-list entry, given back
  when the project is opened, carried by Save As, and dropped with the track.
  A track pointed at a channel the open device does not have is reported on
  the status line rather than silently moved. A MIDI strip's row says it plays
  from every open MIDI input.
- Recording what a track puts out — **[GUI]** *Record the output of* in the
  same menu: **Master** (the whole mix), or any other track or bus. The track
  then records **what that one sends on, after its effects and fader**,
  instead of a socket: a bounce in place while the song plays, a reverb
  printed, a synth resampled. It is put on the timeline **where it was
  heard, to the sample**, whatever the buffer size and however late the
  source's plugins make it, and at the level it had, so the take played back
  from a centred track at 0 dB is the source again. The button says `in Bus 3
  out`; arm and record as for any input, punch and all. A track cannot record
  itself, and one whose source has been deleted goes back to the default
  input. Not heard through the recording track while it is made (the source
  is already playing), and a track that plays into the bus it records will
  record its own clips with it — mute it or route it elsewhere first.
- An input each — **[Menu]** *Give the Selected Tracks an Input Each*,
  **[GUI]** the button at the foot of All Inputs: the selected audio tracks
  get consecutive sockets in track order, a track that records a pair getting
  the next pair; with more tracks than sockets it gives what there are and
  says how many. With no audio track selected the button is greyed and says
  *select audio tracks first*, and so does the menu's verb.
- Hearing the input — **[GUI]** the chip beside **in** on every audio strip:
  a click switches hearing that track's input on and off, a right-click (and
  the foot of the input menu) offers the ways — **never**; **while armed**
  (on top of what the track plays); **like a tape machine** (the input while
  stopped and while recording, the track itself during playback, changing
  over on the sample a punch begins); **always** (armed or not: an amp to
  play through) — or *as every track*, which is the old switch. The chip
  shows the way (**M**, **T**, **A**) and is lit while the input is heard;
  switching it on says **where it will come out and how many milliseconds
  late**, and to wear headphones with a microphone in the room. Heard through
  the track's effects, a mono input in the middle. Kept per project on this
  machine like the input. **[Menu]** *Monitor Inputs While Armed* is what a
  track that has not said does (off out of the box) — the machine's, so every
  project open in a tab has it, whether or not it has been in front — and *Hear the Selected
  Track's Input: Next Way* walks one track through them.
- Tuner — **[Menu]** *Tuner*, **[GUI]** **Tune** on any row of All Inputs,
  *Tune (input N)* in any strip's input menu, and the **tuning fork** that
  appears beside the input button of an armed audio strip: one click from
  the track to its own socket. From the menu, on
  the input of the selected track, or the first armed one, or input 1. It
  listens to the socket, so **nothing has to be armed and nothing is heard**:
  the note, a needle fifty cents either way, the frequency, and *12 cents
  flat: tighten*. From the B under a five-string bass to the top of a piano,
  by the period rather than the loudest partial.
- Keep what was just played — **[Key]** `Shift+R`, **[Menu]** *Keep What Was
  Just Played*. The last minute (set in the dialog, 0 for none) of **every
  input and of the keyboard** is remembered whether or not anything is
  recording. Played **while the song was rolling**, it is put where the song
  was — where a take of it would have been, to the sample, recording delay
  and all. Played **to nothing**, it goes at the playhead from just before
  the first sound. Onto the armed audio tracks, each from its own input —
  arming afterwards is soon enough — or with none armed onto the tracks that
  have an input of their own; notes onto the track the keyboard plays. One
  undo, as takes, layers or a replacement like any other pass. What has been
  recorded or kept is not offered again.
- Punch — **[Menu]** *Punch In and Out Over the Selection or Loop*: a pass
  records **only over the selected clips, or with none over the loop**,
  however long it rolls either side; the stretch is marked in red along the
  top of the ruler. Start before it for a run-up; with *like a tape machine*
  the track is heard up to the punch and the input through it. Asked again,
  off. **[GUI]** Either **end drags along the ruler** (to the grid, one undo
  a drag), saying where it is as it goes; a right-click on the ruler has
  *Punch a Bar from Here*, and with a punch set *Punch In Here*, *Punch Out
  Here* and *Clear Punch*. Everywhere it is said **in bars and beats** —
  *bar 5 to bar 9*, *bar 4 beat 3* — as it is counted. It is **the song's**:
  saved with the project, there when it is opened again, and an edit like
  any other, so Undo takes it back.
- Clipped while recording — **[GUI]** if the input of an armed audio track
  goes over full scale **during a take**, a red **input clipped** light comes
  on at the right of the transport bar and stays on after the pass: a meter
  that showed it has fallen back long before anyone looks up from the
  instrument. Hover says which tracks; a click (or *Put Out the Take's Clip
  Light* in the palette) puts it out, and so does starting the next pass.
  Hot while nothing is being recorded lights nothing, and a track recording
  another's output is loud, not clipped.
- A take that nothing came in for — when a take is over and an armed input stayed
  under −60 dB all through it, the status line says so, and on which input and for
  which track: a dead microphone, a cable, or the wrong input chosen.
- A device that goes away — **[GUI]** an interface unplugged, or a sound
  server stopped: playback stops, **what was being recorded is put on the
  timeline as far as it got**, the transport's chip says *no audio*, the
  status line says what happened in red, and the same device is looked for
  every few seconds and **opened again when it is back**, with no trip to
  the dialog. *Stop audio* in the dialog is not this, and is not undone.
- Why a pass will capture nothing — **[GUI]** a live warning on the status line
  (nothing armed, no device, an armed track with no input, the device gone).
- MIDI inputs — **[GUI]** a tick box per port in the same dialog. **Any number
  play together**, and the ticked ones are **this machine's defaults**:
  opened at every launch, kept while unplugged (shown "not connected", still
  ticked), and opened when they come back — looked for every few seconds, so
  a keyboard switched on later needs no trip to the dialog. Matched by name
  without the ALSA client numbers, which change when a USB device is
  replugged.
- Keyboards that bend every note by itself (MPE) — a Seaboard, a LinnStrument, a
  Continuum. Each finger bends its own note, leans on it (pressure) and slides up the key
  (modulation, counted from where the finger came down, so that no note begins half way
  up), on every instrument that plays what is drawn on a note, and it is all recorded as
  lines on the notes, thinned to the few points a hand would have drawn. The notes are on
  one channel, as from any other keyboard. One that says what it is when it is plugged in
  is known by that; for one that does not there is **[GUI]** an *MPE* tick beside its port
  in the same dialog, remembered for the port. Two zones are two channels, 1 and 16. The
  range of a bend is 48 semitones unless the keyboard says otherwise, of which a note
  takes 24 either way. What a finger does after its key is up is not heard. It has been
  tried with messages made for the purpose, not with such a keyboard.
- Live MIDI — **[GUI]** playing the keyboard sounds the armed track's
  instrument, or — with nothing armed — **the selected MIDI track's**. **A press
  on an instrument's window** (a built-in's or a plugin's own) selects its track
  and gives it the keyboard even while another track is armed. It keeps it until
  the window is shut, another track is selected or armed, or recording is
  switched on: what is recorded is what is armed.
  Everything the keyboard says between two blocks is heard on the first sample of
  the next, so a quick tap is a note that begins and ends at once: every
  instrument plays it, and lets it go. It is **recorded as it was played**, by
  the time the keyboard's port gives it, whatever the buffer size. A key held
  while the loop comes round sounds on. A key held, or the sustain pedal, while
  another track is armed ends on the track it began on. A key or a pedal made a
  button (*Teach a Pad…*) while it is held down still comes up on the
  instrument that heard it go down.
- **Play notes from the computer keyboard** — **[GUI]** the **⌨ Keys** switch in
  the toolbar, **[Menu]** Transport, **Ctrl+K**. The letters are a piano of two
  rows, as in a tracker: **Z X C V B N M** are the white notes from C, with the
  black ones on S D and G H J; **Q W E R T Y U** are the octave above, with
  theirs on 2 3 and 5 6 7. Both rows go on a few notes past their octave.
  **[** and **]** move the octave, **−** and **=** play softer or louder, and
  right-clicking the switch does both with the mouse. The notes go the way a
  plugged-in keyboard's do, beside it if there is one: to the armed MIDI tracks
  or the selected one (the switch's tooltip says which), through its effects for
  notes, and into a take while recording. Every other key is still a shortcut
  (Space plays), and in a text field the letters are typed as letters. **Type**
  in the piano roll uses the same letters to write notes; turning one on turns
  the other off.
- MIDI CC binding — **[GUI]** right-click a fader, a pan or a plugin parameter
  and pick "Learn MIDI CC", then move the knob; the status line says what it is
  waiting for and Escape gets out. **[Menu]** "Learn MIDI CC…" arms the selected
  track's gain or pan, and "Bind MIDI CC…" still takes a number you already
  know. A bound controller drives its control at the fader's own travel, records
  into an armed lane, and is one undo entry per sweep.

## Project I/O & export

- New / Open / Save / Save As — **[GUI]** the File menu and Ctrl+S / Ctrl+O,
  through a file browser this app draws (no native dialog), with an
  **unsaved-changes guard** on New, Open and Quit.
- Saving does not hold up the window — **[GUI]** the song plays on and can be
  edited while it is written, however large it is. What is in the file is the
  project as it was when Save was pressed; what is done meanwhile is unsaved.
  The status line says "Saving…" and then "Saved", or why not. New, Open,
  closing the tab and quitting wait for it, in a small window with a Cancel, and
  do not happen if it fails. Only asking the plugins for their own state is
  still done by the window, as their standards want it. From the command line a
  save is waited for.
- Audio preview in the project — **[GUI]** Preferences ▸ "Save a few seconds of
  audio with each project", on by default, and "A few seconds of its audio are
  saved with it" under This project to say always or never for one. A save
  writes `preview.opus` into the package: five seconds from where the song first
  makes a sound (a slow fade-in is skipped to where it can be heard), stereo at
  96 kbit/s or mono at 64, some 60 or 40 KB, which any music player plays. It is
  what the Projects tab plays. A project from before has a `preview.wav` of up to a
  megabyte, which is played as it was and replaced by the next save. The save
  itself does not wait for it: the old one is kept in the file, and the new one
  is rendered about a second later, once nothing is playing, armed and monitored
  or coming in from a keyboard, and put in by a second write. Playing or editing
  interrupts it. Quitting first leaves the old one, or none. A silent song has
  none, and a project without one opens and is pictured as before.
  `applause inspect` says how long it is — **[Headless]** otherwise.
- Browser sidebar — **[GUI]** the tabs down the left edge of the window, which
  are there whether it is open or not: one opens it at that list, and the one it
  is showing puts it away. Also View ▸ Browser, or Ctrl+B. Six tabs: **Projects** (the Projects folder and everything below it,
  with the recent projects wherever they are, newest first), **Samples** (sound files,
  from the Imports folder), **MIDI** (from the MIDI snippets folder), **Loops**
  (the library of loops, above), **Files**
  (a folder at a time: projects, sound files, MIDI files and SoundFonts) and
  **Plugins**. File ▸ Browse Projects / Samples / MIDI Snippets / Loops / Files /
  Plugins open it at one, and close it if it is showing that one.
- **Double-click uses it** — **[GUI]** a sound goes on the selected audio track at the
  playhead, or on a new track if none is selected or there is a recording there already.
- Finding things — **[GUI]** on the first three tabs: a search (of everything
  below the folder; a kind of file is a word like any other: `mp3`, `.flac`), the
  order (name, date, length, and the other way round), Subfolders on or off, a menu
  of places (its own folder, the other default folders, this project's, home, and
  the starred ones), `..`, and Refresh. Each tab's folder, order and view are kept
  on this machine. Folders are read in the background, up to 20,000 files; nothing
  is read until a tab is first opened.
- **Finding a sound by how it sounds** — **[GUI]** on the Samples tab, in SoundFonts as well.
  The button that says what the list is in order of has **Tempo** (slowest first) and **Key**
  too, and the rows then say `98 bpm`, `Am` or, of a hit with a note, `F#1`. By key, what is in
  the song's own key comes first (the scale chosen in the piano roll, or else the key in the
  chord lane, at the playhead), then what has one note that is not in it, and so on; in a song
  without one it goes from C up. What has no tempo or no
  key comes last. Pointing at a sound says both under its picture, whatever the order.
  - **A right-click on a sound** has what to do with it, on the Files tab too: *Put on a
    New Track* (at the playhead), *Play It from a Sampler* (a new track with a sampler that
    has it across the keys) and *Cut into Pads at Its Hits* (the same with a loop in pieces,
    one to a key from C2 up, to be played or written anew). Each is one undo step.
  - **More Like This**, from a right click on a sound, lists everything below the folder with
    what sounds most like it first: the other kicks for a kick, the other shakers for a
    shaker, whatever they are called. The blue label above the list says what it is like; a
    click on that brings the list back. The search goes on working within it.
  - **Replace the selected one** — the switch above Autoplay, here and on the Files tab. With an audio clip
    selected, the sound you click, or step to with the arrow keys, is put where the clip has its
    own, and heard there in the song while that plays: one kick after another under the loop.
    The clip stays where it is with its level and fades; it is as long as the new sound, or as
    short as it was if it was cut short, and never runs into the next clip. A loop is brought to
    the song's tempo and key as it is when dropped. However many are tried, one undo takes it
    back. Several clips selected all get it. The switch is off at every start.
    - It goes for a **sampler** as well: with its track selected and no clip, the sound goes on
      the pad or the zones picked in the sampler's window, or takes the place of the only one
      it has. Keys, loudness, pan and group stay. **Similar…** in that window opens the browser
      at the sounds most like the one picked, with the switch on.
  - **Find Sounds Like This** — right-click an audio clip (**[Menu]** Clip ▸ Recording,
    `clip.sounds-like-this`): the browser opens at the sounds most like the clip's, with that
    switch on. It looks in the folder the clip's file is in, unless the folder shown holds it
    already. A recording made in this session has to be saved first.
  - A tempo is found as for the loops below. A key is the one in the name (`Am`, `F#min`,
    `Bb major`), or else what is heard; drums and noise have none.
  - Sounds are listened to in the background, up to their first minute, only once an order
    needs it: some hundreds of hits or some dozens of loops a second. The list says how many
    are left, and puts itself in order as it goes. What was heard is remembered on this
    machine (`~/.cache/applause/heard`) until the file changes.
- Starred folders — **[GUI]** under the search on the Projects, Samples, MIDI and
  Files tabs, one click away, the one that is open lit up (and a click on that goes
  back to where the tab starts). A folder is starred by the star at the end of its
  row, by the one beside its name once it is open, or from its right-click menu, and
  loses its star the same ways. Each tab shows those that have something in them for
  it, and any that hold nothing for the first three tabs yet; Files shows all. Two of one name also say what they are in (`One/Kicks`,
  `Two/Kicks`). More than three lines of them are put away behind "N more". One whose
  disk is not plugged in says "not there", keeps its star, and is noticed when it is
  back.
- What a sound is — **[GUI]** each sound file has a small label (WAV, AIFF, FLAC, CAF,
  MP3, OGG, OPUS, M4A), at the end of its row or in the corner of its tile; on the
  Files tab so do projects, MIDI files, SoundFonts (SF2 or SF3) and SFZs. Pointing at one says the
  rest: "0:12, MP3, 192 kbit/s, 44.1 kHz, stereo", or 24-bit, or 32-bit float.
- SoundFonts, opened — **[GUI]** on the Samples and Files tabs a `.sf2` or `.sf3` is
  gone into like a folder, and left with `..`. In it are its instruments (with a
  small keyboard) and its samples (with their length and the key they were recorded
  at); **All / Instruments / Samples** shows some of them, and the search is of what
  is in the bank: a name, a key (`a4`) or `looped`. A click on a sample plays it, one
  that goes round for at least three seconds; a click on an instrument plays a chord
  where most of its recordings are, and a drum kit a bar of its drums. The picture of an
  instrument is the keyboard with a block for each recording, as high as how hard
  the key has to be struck for it. A bank can be starred like a folder.
  - A sample is dragged like any sound file: onto an audio track, onto the timeline
    or onto a sampler. An instrument onto a MIDI track is the SoundFont player with
    that preset, and over a sampler's window it becomes the sampler's. The bank
    itself still drags onto a track as it did.
  - **Unpack…** (or *Unpack All Samples…*, by a right click on a bank) writes all of
    its samples as WAVs into a folder of the bank's name, in a folder you choose, in
    the background. The status line says how far it is.
  - A search from outside does not look into banks.
- Pictures — **[GUI]** a waveform for a sound, a small piano roll for a MIDI file
  (a drum grid if it is drums), and the arrangement for a project, with its
  tracks' colours. In the list the picture pops up beside the row under the
  pointer, with the length, rate, tempo and so on; the **List** button changes
  to **Tiles** and **Large**, which show the pictures themselves. Also View ▸
  Browser as List or Tiles.
- Hearing one — **[GUI]** click a row or a tile to play it, and again to stop;
  starting another, Escape, **Stop**, changing tab and closing the sidebar stop
  it too. **Autoplay** plays whatever the pointer rests on and stops when it
  leaves; clicking keeps it going. A line shows how far it has got. A preview is
  outside the song: not recorded, not in a bounce, not on the meters, and with a
  volume of its own. The first minute of a file is played. **How…** has: start
  on the next bar, in time with the song, if it is playing; loop notes; and play
  notes on the selected track, through its own instrument and effects, rather
  than on the drum machine or a synth. Also Transport ▸ Autoplay in the Browser
  and Stop the Preview.
- **Sample loops at the song's tempo** — **[GUI]** **How…** ▸ *Sample loops at the song's
  tempo*, on until it is switched off. A click on a loop plays it round and round at the
  song's tempo, at its own pitch, and on the song's bars while the song plays; the line
  below says what its own tempo is. Dropped on the timeline, or used by a double-click, it
  is a clip that is stretched like that and exactly as many beats long, and the status line
  says by what; *Back to Its Own Speed* on the clip undoes it, as Ctrl+Z does the drop.
  - It is a loop if the file says so (what makers of sample packs write into a WAV), if its
    name has a tempo in it that its length bears out (`Funk 98bpm`, `drums_124_Am`), or if
    it is heard to have a beat and is a whole number of bars of it long. Of half and twice a
    tempo it is the one nearer the song's, where nothing says which. What rings on after the
    last bar is left off.
  - Everything else is as it was: a hit, a sound, and anything longer than a minute.
  - **The first one gives the song its tempo.** In a song with no clips, whose tempo nobody
    has changed, a loop is heard and put down as it is, and the song goes at its tempo from
    then on, in the same undo step. So does a recording of more than a minute with its tempo
    in its name (`Night drive 90 BPM`), such as a beat to sing over.
- **And in its key** — **[GUI]** the switch below that one, on as well. A loop that does not go
  with the song's key is also moved to it, by as few semitones as will do, both as it is played
  in the browser and where it is dropped; the line below and the status line say by how many.
  The clip's pitch is an ordinary one, to be changed like any other.
  - A key in the loop's name is believed. One whose own chord is in the song's key stays where it
    is (E minor in a song in C), and any other goes where all its notes are in it. A loop whose
    name says none is listened to, and is moved only if something in it is clearly out of the
    key and there is a place for it where next to nothing is. Drums stay as they are.
- Browser keys — **[GUI]** once a list has been clicked (or Down is pressed in
  the search): the arrows, Page Up/Down, Home and End move through it, and play
  with Autoplay on; Enter uses the marked one; Shift+Enter plays or stops it;
  Escape stops what is playing, then gives the keys back. **Space is still the
  transport.** A click anywhere else takes the keys away.
- Save as MIDI Snippet… (`clip.save-snippet`) — **[Menu]**, and a MIDI clip's
  right-click menu: the notes selected in the piano roll, from the start of
  their bar, or else the selected clips' notes, as a MIDI file at the song's
  tempo. The file browser starts in the MIDI snippets folder.
- Limits: a snippet keeps notes and velocities but not per-note bend, modulation or words; a clip cannot be
  dragged to the sidebar to save it.
- Dragging out of the browser — **[GUI]** Every row **drags**: an audio file
  onto an audio track's row lands where it was dropped (snapped), or below the
  tracks on a new audio track; a MIDI file onto a MIDI track is one clip there
  (Import MIDI's new tracks when dropped below them); a
  SoundFont, one of its instruments or a plugin that is an instrument onto a MIDI
  track plays it, or below the tracks makes a new MIDI
  track that does (one undo); an effect onto any track — its row, or its mixer
  strip — goes on the end of its chain; a project opens, through the
  unsaved-changes guard. Only a target that takes what is dragged lights up.
  **Double-click** does the same with the selected track.
- **Files from another program** — **[GUI]** let go over the window, out of a file manager
  or a browser, land as what is dragged out of the browser at the side does: on the track
  they are over, below the tracks on a new one, in the mixer, in a slot of the looper, or in
  the window of a plugin that takes files. While they are over the window it says so,
  and on a Wayland desktop the track they would land on lights up.
  - **Several at once, or a folder**: sounds go one after another on an audio track, and
    anywhere else on a track each that all begin together, which is how the stems of a song
    are brought in. It is one step to undo. The status line names what could not be read.
  - **Stems say the tempo**: an empty song that is given the tracks of another, most of them
    about equally long and over a minute, goes at their tempo, which is heard in all of them
    together. They have to begin on a beat for that; otherwise the tempo is only said.
    *Sample loops at the song's tempo* switched off in the browser leaves the song alone.
  - **Left and right**: files of one channel called the same but for an L and an R at the
    end ("Gtr L", "Gtr R") are put to those sides.
  - A project opens, and a `.dawproject` is imported, as their menus do it.
  - Let go where nothing takes them, they get tracks of their own at the playhead.
- **Files named when the program is started** — **[CLI]** `studio song.applause
  take.wav`, which is also what a file manager says when a file is opened with
  it, and a folder is what is in it. Songs open, a tab each; recordings, MIDI files, banks and a `.dawproject`
  come in as if they had been dropped. A release's `add-to-menu.sh` puts the
  program in the desktop's menu and makes it what opens a `.applause` file.
- **Templates** — **[Menu]** File ▸ *Save as Template…* keeps the whole project
  as it is, recordings and all, in a folder of this machine's; *New from
  Template…* begins a song from one. The song has no file until it is saved, so
  the template cannot be written over by Save.
- An empty song lists the last six under *Go on with*; a press opens one — **[GUI]**.
- Open Recent — **[GUI]** File ▸ Open Recent…, Ctrl+Shift+O: every project
  opened or saved on this machine (the last 40), with a search over names and
  folders and columns for when each was modified, created and last opened.
  Clicking a column head sorts by it, again turns it round; Enter or a
  double-click opens through the same guard as Open. A project that has gone
  says so and can be taken off the list. "Created" is when this machine first
  saw the project (a Save As here is its creation), because a saved archive is
  a new file every save and the disk cannot say.
- Default folders — **[GUI]** Preferences ▸ Folders: where a browser starts for
  projects, imports, exports and SoundFonts, chosen by what is being picked
  rather than by which command asked. Unset, it starts beside the open
  project, else home; a Save As of a project already saved starts beside it.
  The folders that are set are one-click buttons along the top of every file
  browser.
- MIDI snippets — **[GUI]** a fifth default folder. Not set, it is
  `~/.local/share/applause/snippets`, made the first time one is saved.
- The project is a `.applause` package — a zip, or a folder if the path already
  is one — holding the audio it plays, recordings and frozen tracks included.
- Undo / redo — **[GUI]** the Edit menu, Ctrl+Z / Ctrl+Shift+Z.
- **History of Edits** — **[GUI]** Edit menu, Ctrl+Shift+H (`view.toggle-history`):
  a window with every step that can be undone or done again, in words ("Mute on:
  Keys 1"), and where the song is among them. Click one to be there; what was
  undone stays in the list, slanted, until something new is done. The words are
  worked out from the song before and after the step, and whole parts of the song are
  told of as such ("Section added: Chorus"). `edit.undo-steps` (Undo
  Several Steps…) goes a number of steps at once, and back with a negative one.
- **Export Audio…** — **[GUI]** File menu, Ctrl+Shift+E: a window for writing the
  song to a file.
  - **What**: the mix, or a file from each track (each track and bus by itself, after
    its fader and effects and without the master's; together they are the mix), or a file
    from each section of the song (the mix, cut where the markers are, in one of the kinds of
    file below; played in a row they have no gap, and all are turned up by the same). Those
    are numbered and have the section's name, `02-Chorus.flac`, for the songs of a record
    made in one project (*Songs in a Row*, below, puts finished ones there). Each file
    says which of how many it is, and the window afterwards how long and how loud each
    came out and its highest peak.
  - **A file from each sound** (also *Export as a File…* on the right-click of a clip, and
    *Export Each Sound as a File…* in the File menu, `project.export-sounds`): many short
    sounds in one project, for a game or a film. Every clip that stands by itself is a file with
    the clip's name, or its track's if it has none, as the mix has it, and clips that overlap,
    on any track, are one sound, called what the topmost is. Several of one name are
    `Step_01`, `Step_02` and so on. With *Let the end ring out* each is as long as it is
    heard: on after its clips until the reverb is gone or the next sound begins, and no longer
    where a clip ends in silence. Without, it is as long as its clips.
  - **Part**: the whole song, the loop, the stretch of time that is selected, or the
    selected clips. It opens on the loop or the selected time if there is one.
  - **File**: WAV (16 or 24 bits, or 32-bit float), FLAC (16 or 24 bits; the same
    sound in about half the room), MP3 (128, 192 or 320 kbit/s), which everything plays,
    or Opus (96, 160 or 256 kbit/s), which is better for its size. Neither of the last two
    is for a file from each track. **Rate**: the project's, or 44.1, 48 or 96 kHz; an MP3
    has one of the first two, and an Opus 48.
  - **Title, Artist, Album, Year** go into the file, for whatever plays it to show, and
    a **Cover**, a JPEG or a PNG of up to 8 MB (not in a WAV, which has no place for one). The title is
    the project's name until you write another, and the track's name for a file from each
    track; the others are there again the next time. In a WAV few programs look for them.
  - **The sections are its chapters**: an MP3, a FLAC or an Opus of the mix lists the song's
    sections by name and time, and a player that knows of chapters, as those for podcasts
    do, goes from one to the next.
  - **Channels**: stereo, or both sides in one channel, in half the room. Not for an MP3, and
    not for a file from each track.
  - An MP3 is as long as the song to the sample, where what plays it reads what the file
    says of that, so that a loop stays a loop.
  - **Loudness**: as it is, the highest peak at −1 dB, or −14, −16 or −23 LUFS. Only
    the level is changed, and no peak goes over −1 dB, counting what is between the
    samples: where peaks are in the way the file is quieter than was asked, and the
    window says so. Several files are turned up by the same, so that a quiet one stays quieter,
    or with **Each file that loud by itself** each by what it needs.
  - **Let the end ring out** goes on after the last note until echoes and reverb have
    died away, for at most half a minute.
  - The window says beforehand how long and how large it will be, and afterwards how
    loud it is, its highest peak and what it was turned up by. While it is written there
    is a bar and a Cancel, the song is silent and nothing else can be done. Called off,
    it leaves the file that was there as it was. What was chosen is there the next time.
- **Songs in a Row…** — **[GUI]** right-click on a recording, **[Menu]** Transport ▸ Sections
  and Markers (`section.songs-in-a-row`): finished songs become a record. The selected
  recordings, or with fewer than two selected the one on each track, are put one after
  another as many seconds apart as you say; what is silent before and after each is cut
  off, and each is a section with its name. They stay on their own tracks, where each can
  have its own effects, and they are selected, for *Even Out Loudness*. Again with another
  number the gaps are another. Another order: *Move Section Earlier* and *Later*. Several
  long stereo files brought in at once are told of it.
- Bounce to WAV — **[Menu]**: the whole project, or the loop region when one
  is set, in 16 bits. *Bounce to 32-bit WAV…* (`file.export-wav-float`) is every
  sample as it was rendered, over full scale too, for going on with elsewhere.
  Either is written beside the file that is there and takes its place when it is
  whole. One past 4 GB is an RF64, which most programs read. `applause render`
  with no `-o` does not write over a file that is there.
- A render leaves the transport where it was. Before, Play after a bounce or a stem
  export started from the end of what had been rendered.
- Export Stems — **[Menu]**: one 32-bit float WAV per track (`NN-name.wav`),
  each the track's output as routed, over the same range as a bounce, and
  without the master channel's effects and fader.
- Export MIDI / Import MIDI — **[Menu]**: a Standard MIDI File with every MIDI
  track's notes as heard and the tempo map; reading one in makes a MIDI track
  per track of notes, and an empty project adopts the file's tempo. A file of one
  track with a band on it (format 0) is a track for each channel, but for a file
  that says it is one player with a channel a note (MPE). Controllers, bend,
  pressure and program changes go out from their lanes and come in as lanes, for
  new tracks and not for a file dropped onto one; so do each key's own pressure
  and release velocity, with the notes. A track with several channels has a lane
  for each channel. System exclusive messages are read by nothing here. A file
  timed by a film's clock keeps its seconds. A MIDI file
  knows no gradual change of tempo: one goes out as the steps it is played in,
  and steps are read as one again only where they are exactly that, between
  tempos of no more than two decimals. Others stay as many changes.
- **Whole songs to and from other DAWs** — **[Menu]** File ▸ *Export for Another DAW…* and
  *Import from Another DAW…* (`project.export-daw`, `project.import-daw`), as a
  `.dawproject`. That is an open format: Bitwig Studio, Studio One 6.5 and Cubase 14 read
  and write it.
  - **Going out** — the tracks with their names and colours, clips of notes with each note's
    velocity, bends and pressure, recordings with their fades, the faders, pans, mutes, sends
    and buses, automation, tempo, meter and markers, and CLAP and VST3 plugins with their
    settings. The song sounds there as it does here: a track that is played by an instrument
    of this program, or goes through its effects, is there as a recording of that, and under
    it, muted, is a track with its notes or its clips as they were, to go on with. A clip
    that is stretched, tuned, turned round or has a volume line is a recording of what is
    heard of it.
  - What cannot go is said underneath: this program's effects on a bus and on the master
    (there is nothing to record there, since the tracks are to be mixed again), the shelves
    and the width of a strip, and side-chains. Takes that are not in use, chords, what
    the looper holds and the links between clips stay behind too.
  - **Coming in** — the same things, behind the tracks that are there, and in one undo step.
    An empty project takes the song's tempo, meter, markers and master as well. Clips that go
    round are laid out, one that is stretched to the beat is stretched here, with what was
    moved inside it held where it was put. A group of tracks is a bus they go to. Plugins
    that are installed are there as they were set; those that are not, and the other
    program's own, are named underneath. Clips that wait in a launcher are left out.
- Autosave and crash recovery — **[GUI]**. While there are unsaved changes, a
  copy is written aside every 30 seconds, without holding up the window
  (`$XDG_STATE_HOME/applause/autosave`:
  the document and its recordings, not copies of imported audio). Saving, New
  or a normal quit clears it; after a crash the next start offers it back —
  Recover (as unsaved work that saves to its original file), Discard, or
  Later, and where there are several **Discard All…**, which asks once more. Each
  is listed with the names of its tracks, which is all that tells one that was never saved
  from another. A copy counts as left by a crash when the lock its window held is free,
  so it is found after a restart of the machine as well.
- A recording is on the disk as it is made — into the autosave's folder, a
  fraction of a second behind, and after a crash it is back on its track: sound,
  and what is played on a keyboard, with its pedals and wheels. A key that was
  held is a note up to the crash; passes round a loop come back as the takes or
  layers they would have been. It does not wait for the window to be drawn, so
  it goes on behind others. What the looper records is not among it.
- Saving is safe against a power cut: what is written is on the disk before it
  takes the old file's place. A project whose file has impossible numbers in it
  (damaged, or made by hand) opens with possible ones.
- Every open project is autosaved, and after a crash each comes back in a tab.
- What is kept in the cache — `$XDG_CACHE_HOME/applause/`: `takes/`, the
  recordings a save has given files to (the package holds its own copies);
  `open/<pid>-<when>/`, the archives this window has unpacked, one folder per
  project opened, removed on a normal quit and left after a crash for the
  recovery to read; and `plugins.json`, the scan. What is in `takes/`
  and `open/` is removed a month after it was written, when Applause is started
  and no other window of it is running, unless work that is waiting to be
  recovered names it.

## Several projects at once

- Tabs — **[GUI]** a strip under the menu bar, there as soon as a second
  project is open: click, "+", "×", middle-click closes, drag reorders, a dot
  marks unsaved work. **[Menu]** File ▸ New Tab (Ctrl+T), Open in New Tab…,
  Close Tab (Ctrl+W); View ▸ Next / Previous Tab (Ctrl+Tab, Ctrl+Shift+Tab).
- New, Open, Open Recent and a project from the browser go into a new tab
  unless the one in front is untouched — **[GUI]** Settings ▸ Preferences,
  "Open projects in a new tab" (on; this machine's). Off, they replace the
  project, asking first. A file already open is gone to, not opened twice.
- Each tab has its own undo, selection, zoom, scroll and layout. Closing one
  asks about unsaved work; quitting asks about every unsaved project by name.
- Split view — **[GUI]** "Open in Split" on a tab's right-click menu, "×" on a
  pane to hide it, drag the line between them; **[Menu]** View ▸ Split: Two
  Projects Side by Side / One Above the Other / Close Split. Each pane is a
  whole timeline with its own roll. A press in a pane puts that project in
  front, and is still the press. The menus, transport, mixer and other windows
  are about the one in front.
- Sound — one soundcard, handed over without closing it. Only the project in
  front plays; changing tabs stops the one left. If it was recording, the pass
  is closed, its take stays in the project it was recorded in, and the status
  line says so. MIDI inputs go along. Plugins stay loaded; their own windows
  are put away and come back.
- Copy and paste between projects — **[GUI]** Ctrl+C / X, another tab or pane,
  Ctrl+V. A clip goes to the selected track of its kind, or to a new one with
  the name and colour of the one it left. A take not saved yet is written to a
  file, so the copy plays, saves and reopens. Positions are musical: an audio
  clip starts on the same bar and plays as much of the recording, so at another
  tempo it covers a different number of beats. A song with nothing in it yet, whose
  tempo nobody has set, goes at the tempo and meter of the one that was copied from.
- Limits: automation of a plugin's parameter is left out of a clip pasted into
  another project (the status line says so), but goes with a whole track. A
  clip cannot be dragged from one pane to the other. The split and the open
  tabs are not remembered between runs.

## Settings

Two stores, split by whose property a setting is.

- **This project's** — metronome, count-in, monitor folds, the two grids,
  what stop does. Written as `prefs.json` inside the `.applause`
  package, so they travel with the song. (How its recordings are resampled is chosen beside
  them, but is part of the song itself: it changes what is heard, and undo takes it
  back.)
- **This machine's** — keybindings, UI scale, theme, default folders, the
  recent-projects list (with each project's track inputs), what each
  interface's sockets are called and how each is trimmed, default instrument,
  the MIDI inputs to open at launch, which plugins run in processes of their
  own, what the piano roll's Fit frames (at least 4 bars and 4 octaves, with 7 semitones
  above and below the notes, by default), and the roll's tool and its
  options (chosen in the roll, not the window). Written to
  `$XDG_CONFIG_HOME/applause/settings.json`, which the Preferences window
  names beside "This machine". A project must not be able to change your
  shortcuts by being opened.

Both are edited in one **Preferences** window — **[GUI]**, Settings menu — which
labels each section with where its settings live. The UI scale is applied when
its slider is let go, not while it is dragged (rescaling moves the slider out
from under the pointer); a click, an arrow key or a typed value applies at once.
Eleven themes, each shown as a small picture of itself, switch the whole window
at once, painted surfaces and egui's own widgets alike. Dark ones: **Dark** (the
original), **Midnight** (navy, more contrast), **Black** (for an OLED screen or a
stage), **Frost** (slate and pastel), **Forest**, **Ember** (brown and orange, no
blue) and **Plum**. Light ones: **Light**, **Paper** (cream and sepia), **Mint**
and **Stone** (middle grey). Mute, solo, record and the meters keep their
meaning in all of them, and a test holds every theme to being readable. Shortcuts are rebound by
clicking a row and pressing the chord; the user's rows are *appended* to the
defaults, which is how `Keymap` already resolves ties. A settings file that is
missing, malformed or from another version falls back to the defaults and says
so, rather than refusing to start. A saved shortcut for an action that was
renamed (the clip and note CRUD verbs became `edit.*`) is read as the new
name; one for an action this build lacks stays in the file but is not bound,
so it cannot shadow the default for its key, and startup says which.

## The menu bar

**File · Edit · Clip · Notes · Sheet · Automation · Track · Plugins · Mixer · Transport
· View · Settings.** Filed by what a user goes looking for, not by which module
a command's type lives in: importing audio is under File, the knife under
Clip, MIDI-controller binding and Rescan Plugins under Settings. Every entry
comes from the action registry, and tests hold every action to exactly one
menu, every menu to listing a row once, and no menu to more than 32 rows —
what a default-sized window shows without scrolling.

A menu is as tall as the window allows and as wide as its longest row; rows
are grouped by rules and read in the order the table lists them (Cut, Copy,
Paste…). A shortcut is shown the way the keys are printed — `Ctrl+Shift+S` —
while keymap files and QA scripts keep writing `ctrl+shift+s`. Anything that
scrolls shows a thin handle whenever there is more than fits.

A switch is named for what it is and ticked when it is on — Loop, Metronome,
Snap to the Timeline Grid, Record, Mute, Solo, Record Arm, Show Mixer, Follow Playhead and
the rest, in the menus and in the palette. (They read "Toggle Loop", which
says what a click does and not what there is to change.) One over a selection
answers for the first track or clip selected, which is the one that decides
what the others are made to agree with. Where several rows are alternatives —
the three layouts, the roll's four tools — the one in force has the tick. The
action ids are unchanged, so keymaps and scripts are too.

A key is handled once. While a text field, the file browser, the plugin
picker or a shortcut being rebound has the keyboard, no shortcut fires —
Backspace in a rename field takes back a letter, not a clip — and a window
that closes on Escape (the audio dialog, the plugin manager, Preferences)
takes Escape and nothing else.

## Windows, and the QA flags that stand in for a hand

The app is a **native Wayland client** where the desktop is Wayland; each plugin
editor is an XWayland window it owns (`backend.rs`, `native.rs`).
`APPLAUSE_FORCE_X11=1` puts the whole app back on X11.

Screen-reader support is a build feature, off by default: `--features
screen-reader` adds the AT-SPI bridge (AccessKit), which is 57 crates of D-Bus.
The widget tree itself is always built; only the bridge to the desktop is
optional.

**A panel's button is on the edge the panel opens from** — **[GUI]**. The browser
opens from the left, so its tabs are down the left edge of the window. What opens
at the bottom has its buttons along the bottom: Arrange / Split / Roll / Score for
the editor, then Mixer, Looper, Modulation, Visualiser, Routing and Locations, each lit while
it is showing. They stay where they are when a panel opens over them, so the same
place opens and closes it. Right-click Mixer, Looper or Visualiser there for a
window of its own. Beside them is what the last thing done came to, and whether
the project is saved. The bar at the top has only the transport: play, record and
what recording makes, the clock with minutes and seconds beside the bars, the
tempo, the click, the loop, the grid, and what the timeline shows. What does not fit in a narrow window goes
behind **More** at the foot, and on the bar the words go before the buttons do.

The window opens as it was left: the browser and its tab, the mixer and the
looper, and how large each was. It is kept in the settings, so for every project.

The master's strip stays at the right of the mixer however many tracks there are,
and has Pop Out (or Dock) in the place where the others have their input.

The mixer and the piano roll each pop out into a window of their own —
**[GUI]** Pop Out on the master's strip and in the roll's gutter; Dock in the
popped-out window, or closing it, puts it back. Also **[Menu]** Mixer ▸ "Mixer
in Its Own Window" and View ▸ "Piano Roll in Its Own Window". A popped-out roll leaves
the main window showing the arrangement and has the full roll's own time
axis; choosing a layout at the foot of the window docks it. Keys
typed into a popped-out window go through the same keymap as the main
window's.

The binary can do a few things to itself: `--demo` / `--big` fixtures, `--silent`,
`--devices`, `--plugin <name>`, `--midi <port>`, `--record <seconds>`, `--act <verb>`,
and `--act-in <seconds>` to hold the last two back until the app has gone idle.
`--help` lists them all, and one it does not know is refused before anything opens.

`--script <file>` drives the running app from inside (`qa.rs`): keys, text,
clicks and drags into any of its windows — popped-out ones included — by
coordinates or by a widget's label (painted controls are named for their
track too: "Mute Keys 1", "Strip Bus 3", "Fader Gtr 2" — `a11y.rs`; a menu
row is named by its title, plus its shortcut when it has one: `click "Export
Stems…"`, `click "Save Ctrl+S"`; a row that opens a submenu ends in its
arrow, `click "Record the output of ⏵"`, and the submenu's rows are clicked
by label once it has had a moment to open); screenshots of any window,
rendered offscreen — a `shot` or `dump` named without a folder is written
**beside the script**, not wherever the program was started from; a JSON dump of the session; and checks whose failures are the exit
status. `dump` lists the open projects and the split too. While it runs, the
desktop's own input to the app is ignored, and it runs in throwaway settings
and state folders, so it never touches anyone's
keymap or leaves them an autosave; `APPLAUSE_QA_SETTINGS=<file>` seeds the
throwaway settings file, for a script about something this machine remembers.
`crates/studio/qa/` has examples.

- `--no-soundcard` runs the audio with no device: everything plays, at the speed it
  would, into nothing. A script with no window runs that way by itself, so
  `act transport.play` really moves sound that nobody hears; `--soundcard` gives
  it the real one.
- `--inputs <n>` gives it a **made-up soundcard** with that many inputs
  (`crates/studio/src/fake.rs`), never a real one: each input a steady tone a
  script turns up and down — `input 3 -12`, `input 2 plucks -6`, `input 5 clip`,
  `input all off` — and a card it can unplug and plug in again, `device lose`
  and `device back`. What goes to its speakers goes nowhere.
- `--open <project>` opens a project, as File ▸ Open does. Saving writes to that
  file.
- `--costs` says what the window costs, a line a second on stderr: how often the
  event loop turned, how many frames were drawn, the median time the app's own
  code and a whole frame took, and how long the first event a frame shows had
  waited for it (median and 95th percentile). The script's `time` step measures
  the app's own code, which is a quarter to a third of a frame.
- `--mix` opens a small song with instruments, chains, a bus and a reverb.
- `in visualiser` and `in looper` aim a script's step at that window, popped out.

A script runs **with no window** (`headless.rs`): the app draws offscreen at
1440×900 points and 1.5 pixels to the point (`--scale`), popped-out windows
included, and the desktop is taken out of its environment first, so neither the
app nor a plugin can open anything on the screen. Starting takes about half a
second and frames run as fast as they draw. `--show` runs the same script in a
real window, to watch it; a script about a plugin's own editor names an X
server nobody is looking at in `APPLAUSE_QA_DISPLAY`. `resize <w> <h>` sets the
window's size and `time <frames>` logs the median, 95th-percentile and worst
frame and the shape count. The run ends with the script.

- Out of sight — minimised or on another desktop, the app sleeps unless an editor
  is open, and then it runs the editor alone. Paused until the main window is back: the popped-out mixer and
  roll, controller moves, and automation being recorded from them.
- A window that only draws what changed — between two frames the app sleeps. What
  makes a frame:
  - *The pointer*, where something answers to it. A surface tells
    `crate::calm` where it draws the same whatever the pointer does there, and a
    move inside one such place is kept back until something else happens or the
    pointer comes to rest. A surface that says nothing costs frames, and is
    never wrong. Never with a button down, and never in a popped-out window:
    there every move is a frame.
  - *Time*, through `crate::pace`: a playing song, falling meters and a loop
    being previewed are drawn every ten milliseconds or so, 60 times a second at
    60 Hz and just under 100 at 180, and every refresh when the zoom has the
    playhead going faster than a pixel in that. Anything new that moves by
    itself asks `pace::next` for its frames, and not egui: told to wait sixteen
    milliseconds, egui waits for none.
  - *What comes from outside*: a note on a keyboard with the transport stopped,
    the input of an armed track, a knob bound to a fader. The event loop looks
    for those sixty times a second without drawing, and has one frame drawn when
    there is something in it. Nothing else is drawn for an open soundcard, or
    for a plugin's editor, which is run between frames: 60 times a second, and
    140 while the pointer is not over the main window and may be in the editor.
- A plugin's editor without the app — **[Headless]** `cargo run -p
  applause-studio --example editor -- "tuner lv2" --tones 0,440 --shot out`
  opens it, plays it tones with the transport stopped and saves a picture after
  each. `--automate [--param <name>]` rolls over a lane instead. No arguments:
  lists the plugins. It draws on the private X display in `APPLAUSE_QA_DISPLAY`,
  and on the desktop only with `--show`.
- A modelled string beside a real one — **[Headless]** `cargo run -p applause-dsp
  --example string_fit` plays an instrument of *Strings* from a list of notes
  (`play`), or holds it against a recording and says how far off each partial is
  at four times (`compare`).
- The spectral synth's tour — **[Headless]** `cargo run -p applause-dsp
  --example spectral_render -- tour.wav tour.txt` plays fifteen phrases, one
  after another, and writes where each begins.

- Notes that end, whatever is done while they sound — **[Headless]**: the Chip
  Synth ends a key struck twice and let go once, and its echoes, and echoes
  begun before another sound is put on end as they began; the Semi-Modular
  plays a key struck again on the sample it is let go (and, legato off, starts
  its envelopes again for a note played over another); the Spectral Synth and
  the SoundFont player let go of a chord after the sound is made mono or
  legato. `crates/dsp/tests/every_note_ends.rs` plays every sound of every
  built-in instrument and the SoundFont player whatever a keyboard, a sequencer
  and the engine are known to say (a tap on one frame, a key struck again,
  struck twice and let go once, legato, a trill, more keys than voices, the
  pedal coming up with a key, all notes off and the panic controllers, prepared
  again and another sound put on while keys are down), in blocks of 64, of 512
  with every event on a block's last frame, and a sample at a time; turns every
  knob of each first sound while keys are down, and every way of voicing it.
  A sound still sounding a release later than its own and a margin is a note
  left on. A new instrument does not pass until it is in that table.
  `crates/engine/tests/notes_end.rs` does the same for what the engine sends.
- Every window at every size — **[Headless]** `crates/studio/tests/sizes.rs`
  draws every built-in's window (face and Sliders, switched both ways while it
  is heard, folded and opened again, every parameter at its least and most) and
  every other surface (arrangement, mixer, split, piano roll, drum roll, score,
  sheet, browsers, loop editor, looper, visualiser, routing, locations, the
  plugin picker and manager, the audio device, preferences, recent projects,
  tabs), popped out where they can be, at either end of zoom, while the song
  plays, at sizes from 1x1 to 6000x4000 and resized while open, over seven
  projects including odd ones (a tempo of 1 or 1,000,000 bpm, metres of 1/32,
  32/1 and 7/3, clips and notes of no length, missing takes), and uses each by
  hand at two sizes. Nothing panics.

---

## In a browser

<https://madadog.github.io/Applause/> is this GUI in a web page. Everything in
this document is there but what is listed below. The front page starts it with an
example song or an empty project; `web/build.sh` builds it.

- **Projects and recordings are kept by the browser**, on that computer, and are
  there on the next visit. Autosave and its recovery work as elsewhere, and
  leaving with something unsaved asks first.
- **Files come in** by dropping them on the page, or with **Add from This
  Computer…** in the file window — **[GUI]**. **They go out** with **Download** in
  the same window, or by leaving **Download it to this computer too** ticked when
  saving or exporting — **[GUI]**.
- **Sound** is played a little later than on the desktop, because the browser's
  audio thread is fed from another. A microphone and MIDI devices are asked for
  by the browser the first time.
- **One tab at a time**: a second one would write over the first one's files, and
  says so.

Not there: CLAP, VST3 and LV2 plugins, and windows outside the page (what would
open in one opens inside it). A sound file so damaged that the reader gives up
ends the page, where the desktop only refuses the file; the page then offers to
start again, with what was autosaved.

## Known gaps

- The browser version has been tried in Chromium only, with no real MIDI device.

- What is drawn on a note (slides, vibrato, words) is dropped by the
  Arpeggiator; the other effects for notes hand it on. A project with one in it
  does not open in a version from before them.

- An instrument whose sounds have tracks of their own cannot be frozen. Those of plugins
  from elsewhere have been tried with made-up plugins only, and not with a real drum
  sampler; one that changes how many outputs it has while it is open is not followed.
- The external instrument and the clock have been tried against made-up ports only, and
  not with a synth on a cable. The bend of one note among several, and so most tunings
  of chords, cannot be sent; nor can SysEx. There is none of it in the browser version.
  A project with one in it does not open in a version from before them.
- Tightening a recording has been tried on made-up drums only, not on real playing. Two
  microphones that are tightened one after the other, and not together, can end up with
  different timings.

- The MP3 writer is this program's own. It was compared with LAME by measure, on one made-up
  mix and sounds made to be hard, and not by ear. It writes one size throughout, not one that
  goes by what is in the music.

- Headphone mixes, and tracks that go straight to other outputs, have been tried with a
  made-up sound card only. A project with one in it does not open in a version from before
  them.

- Correcting a voice has been tried on the built-in singer only, not on a real
  recording. It goes by the twelve ordinary keys, whatever tuning the song has. A project
  with a corrected voice in it does not open in a version from before that.

- The bolts of the Prepared Piano keep the highs of its lowest strings between
  the bolt and the bridge, out of the damper's reach: those notes take a second
  or two longer than an unprepared piano's to die away after the key is up.
- The loop window cannot be dragged out of while it is in a window of its own:
  use Insert there.
- An arrangement is one clip per player, not one clip per part.
- The library's balance and feel have been checked by numbers, not by ear. So
  have the string ensembles and the two large rooms.
- Playing live into a split kit records every note on the armed track, whichever
  lane it is. Arm one, then move the hits across.
- Addictive Drums and General MIDI cannot be told apart by a plain beat's notes;
  General MIDI is assumed.
- The MPC pad layout is from memory, and only three pads were checked.
- The semi-modular's sounds and its tour have been checked by numbers, not by
  ear.
- The semi-modular's Diode ladder is darker than the other filters at the same
  cutoff: its knob is where it sings, and its stages, loading each other, start
  rolling off well below that (3 dB down at about a seventh of the cutoff,
  with no resonance), as on the real one. Its list entry says so.
- At Eco the complex oscillator's outputs come about 16 samples (a third of a
  millisecond) later than another model's, which is heard only when the two are
  mixed at the same pitch.
- The spectral synth, the analog filters and the analog effects have been
  checked by numbers, not by ear.
- A song with effects on the master, opened in a version from before them, plays
  without them, and saving it there loses them.
- The soft clip of the transient shaper folds back what is bright and driven far
  into it, unless *Oversample* is on, which is late and not quite a ceiling.
- The multiband compressor's bands cannot be heard as the key hears them.
- A split is at most four parts. Its effects are dragged from one part to another in
  the mixer strip and not in its window. A preset of a split does not hold the
  effects on its parts; a saved track or a kept chain does.
- A long recording is read whole into memory once, when it is opened or while it is
  recorded, before it goes to the disk. After a jump to somewhere far off, a slow disk
  may be late for the first moment there. Only tried on this project's test machine,
  not on an old disk.
- Files dragged in from another program have been tried in real Wayland desktops (Sway, and
  GNOME's own, run inside another window) with a small program to drag them out of, and on
  X11, Windows and a Mac not at all. GNOME refuses them the first time if Applause has been
  in front only once since it was opened; after a click back into it they are taken. Over a
  window that was popped out they are not taken on Wayland. Except on Wayland the system
  does not say where they are until they are let go, so no track lights up before.
- Tempo, key and likeness of samples were checked on the sounds of this program's own drum
  kits (147 of 156 had the same drum of another kit as their nearest) and synths, and on no
  sample pack. The key of a whole song that goes through several is the one it is in most.
- Moving a loop to the song's key by ear was tried on 720 made-up loops of this program's own
  instruments: of those that fitted already between one and four in a hundred were moved for
  nothing (most a single low note), and of those that did not about four in ten were put
  right and most others left alone. One with its key in its name does not depend on that.
- Sample loops were found out with made-up ones only. One that is played in the browser
  keeps the tempo it was begun at when the song's is changed, until it is clicked again.
- The sampler reads whole recordings into memory: there is no playing from the
  disk, and an instrument of more than 256 million samples (about 45 minutes of
  stereo at 48 kHz) is refused.
- A sampler that keeps a recording's length, or goes with the song, takes one
  tempo for the whole of a recording, and the same one for all it has in it.
  Listening for it hears the first recording only. One laid out at half its speed
  or less is heard to be so where many notes sound at once in it.
- Of an SFZ, what is moved by a controller, equalisers, effects, LFOs and key
  switches past the default are not done, and are said.
- An instrument out of a SoundFont is as loud in the sampler as in the SoundFont
  player to within half a decibel for nine notes in ten or more, and as well in tune,
  in FluidR3 GM, TimGM6mb and OPL-3 FM. It is not where a bank gives each zone a
  second envelope of its own, nor always where a bank has rules of its own for what
  velocity does: the player follows them for each note, and the sampler as nearly as
  its knobs can for all of them.
- Songs made before the SoundFont player followed such rules sound different where
  their bank has some. Of the four measured only MuseScore General has many: its soft
  notes are mostly louder and brighter, its grand piano by up to 29 dB. How a note's
  loudness goes with velocity is now within 1 dB of FluidSynth for 94 % of its notes,
  where it was for 33 %. FluidR3 GM, TimGM6mb and OPL-3 FM sound as they did.
- A bank's rules for controllers are not followed: MuseScore General's *Expr.*
  presets, which are silent until a breath controller (CC 2) is moved, always sound.
- A file dragged from the sidebar onto a sampler's window that is a window of its
  own needs a system that says where windows are (X11); on Wayland use the
  buttons, or let it go on the track.
- The sampler and its sounds have been checked by numbers, not by ear.
- The FM synth and its sounds have been checked by numbers, not by ear.
- The filter of the FM synth pushes its operators a third of a thousandth of a
  second late, because a note's operators are worked out before its filter.
- One note whose operators push each other in a circle with table waves costs
  as much as eight such notes do: a circle cannot be worked out eight samples at
  a time.
- The wavetable synth and its sounds have been checked by numbers, not by ear.
- What a warp does to the way through a wave folds back, some of it well above
  what one hears as clean at the top of the keyboard: *Steps* on purpose, *Bend*,
  *Twist*, *Squeeze* and *Mirror* about 40 dB under the note at *Good* when they are
  far up. *Best* is a help, and the warps of harmonics are clean.
- A filter pushes an oscillator a third of a thousandth of a second late, because a
  note's oscillators are worked out before its filters.
- Of two mixes, an older version of the program opens the one that was heard.
  Plugins from elsewhere are asked for their settings as a save asks them; this has not been
  tried with one.
- The volume line of a recording is not heard in a sampler made from the clip. An older
  version of the program opens the song without the lines.
- Mixers with motor faders have been tried with a made-up one only. What their messages are
  was held against another open program's. Scrub, zoom, nudge, drop, replace, group, cancel
  and enter do nothing. None of it is in the browser version, where nothing can be sent.
- Songs for and from other DAWs have been held against the format's own rules and against
  one song Bitwig Studio wrote, and read back here; none has been opened in another DAW.
  VST3 settings go out as `.vstpreset` and CLAP settings as Bitwig has them, neither tried
  with a plugin there. AU and VST2 plugins are left out.
- While a table that is sounding is drawn in, each new version of it is taken at
  once, with a small step.
- The electric piano and the organ have been made by measurement, against what is
  written about them, and not beside recordings of any. Nobody has listened to
  them yet.
- The machinery has been made by measurement and by looking at spectra, not beside
  recordings of machines. Nobody has listened to it yet.
- An instrument that is keyed by another track hears it as late as that track is: its
  notes are not kept back for it.
- Where the track that listens is routed into the one it listens to, or two listen
  to each other, one of them hears a block late.
- Below 65 Hz *Playing live* does not follow a voice.
- Glitch: in a song whose tempo changes, a slice that is playing when it does
  keeps the length it began with inside it (its repeats, its gates); the next
  one is right. After a jump to a place between two samples in a song of several
  tempos a slice can be one sample off.
- Glitch: a render from the middle of the song has the same slices from its
  beginning, but one that is made of older sound (a reverse, a shuffle) needs
  that sound: the first slice or two are not what they are in the whole song.
  The same holds for Granular for as long as its grains reach back, and with
  feedback or smear for as long as those ring.
- Granular: one LFO, and no side-chain.
- The convolution reverb, the limiter, the multiband compressor, the transient
  shaper, Glitch, Granular, Vocal Tune and the vocoder have been checked by
  numbers, not by ear; and no recorded voice has been through the last two.
- Tunings: the organ and the drum machine cannot put a single note off its key, and
  play the nearest semitone; so do plugins that are neither CLAP nor a VST3 that knows a
  note's own tuning. A MIDI file goes out with
  its keys and not its tuning. Patterns from the library of loops, auditioned on their
  own instrument, are in twelve equal steps, and *Used rows* and *Fit* go by keys.
- Notes at ratios are measured from the lowest note there; to go by another, select it
  and use *Add Notes at a Ratio*. The tunings have been checked by numbers, not by ear.
