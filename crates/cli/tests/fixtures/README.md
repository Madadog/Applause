# The 1.0 render corpus

Projects written by **Applause 1.0**, the audio they reference, and 1.0's own
master bounce of each. `tests/corpus.rs` opens them with 2.0, renders the same
musical window through `applause render`, and compares.

They are **frozen**, for the reason [the importer corpus][importer] is frozen: a
reference regenerated from the current code agrees with whatever the code now
believes, including on the day it becomes wrong.

[importer]: ../../../model/tests/fixtures/1.0/README.md

## Why this corpus exists separately

The importer corpus is structurally exhaustive and **acoustically silent** — all
four of its fixtures render zeros, because they were built to exercise *fields*.
(`song.json` even routes its one instrument into a muted bus.) A bounce-compare
needs projects chosen for what they sound like, so it gets its own.

## Do not regenerate these

They were produced once, by 1.0's own export path. 1.0 is no longer in the
tree, so these files are the only surviving record of how it mixed, and the
corpus is closed: a new reference cannot be made.

## What each one is for

Each fixture is deliberately narrow, so a failure names the subsystem that broke
rather than "the mix changed".

| File | Covers |
|---|---|
| `notes.json` | The score: notes reaching an instrument at the right samples, through a tempo map that changes mid-render. Unity gain, no fx, no routing. |
| `mixer.json` | The routing surface: a bus, a pre-fader and a post-fader send into it, a VCA scaling one fader, pan and the −6 dB pan law, a master trim. |
| `automation.json` | Three lanes moving during the render — fader, pan, and a plugin parameter in natural units — with both interpolations. |
| `audio.json` | The sampled half: a windowed read with an offset and equal-power fades, a reversed clip, a varispeed one, and the input stage on a track that has an input. |
| `fx.json` | A chain: a parameterised filter, a bypassed insert that must contribute nothing, a compressor keyed off a muted track, a reverb whose tail outlives the notes. |

`audio/tone.wav` and `audio/sweep.wav` are the material the audio fixture plays.
Both are **mono**, on purpose: 2.0's sources are channel-counted and 1.0's were
not, so a stereo file is a known divergence and does not belong in a fixture
whose job is to be comparable.

`renders/manifest.txt` is what makes the corpus self-describing — the window to
re-render, the rate, the frame count and the peak. Neither the generator nor the
test holds a table the other could drift from.

## What the comparison found

After the first 1024 frames the two engines agree to between **−83 and −87
dBFS**, which is the 16-bit dither floor of the references themselves. Within
the precision the reference is stored at, the rebuilt engine reproduces 1.0's
mixer exactly — across notes and tempo maps, routing, sends, VCA chains, pan
laws, the master strip, automation with both interpolations, clip offsets,
fades, reverse, fx chains, bypass, side-chaining and reverb tails. Two fixtures
are further apart than that where they are meant to be; see below.

## The deviations, which are deliberate

Four, all asserted rather than merely written down — so changing any of them
has to be a decision.

**1.0's bounces fade in.** A 1.0 export built a fresh engine and rendered it
immediately, so every fader in it glides up from silence over the first ~15 ms:
every master WAV 1.0 ever wrote opens with a short fade that is not in the
project. 2.0 settles the engine first, deliberately — a bounce should be a
function of the project, not of what state the mixer happened to be in. Hence
`SETTLE` in the gate, and `a_1_0_bounce_fades_in_where_a_2_0_bounce_does_not`,
which asserts that the *only* difference inside that window is a level ramp:
every sample still shares its sign, and the ramp reaches unity by the end of it.

**Automation lands where it is drawn.** 1.0 read a lane once per block and
let the fader glide to what it read, so a ride was heard about ten milliseconds
after where it was drawn — half a block and the glide — and by a different
amount at another buffer size. 2.0 reads lanes at the sample and takes its own
smoothing off the front, so a ride is heard where it is drawn, a stepped lane
does not zipper, and a bounce is the same at every block size. Against 1.0's
bounce of `automation.json`, whose fader, pan and filter move for the whole
render, that is the same ride a little earlier: about +0.4 dB while the fader
climbs at 48 dB/s, −0.2 dB while it falls at 24 dB/s, never more than −44 dBFS
apart at any sample (under a −24 dBFS peak) — where the fixtures nothing
moves in stay at the dither floor. `automation_lands_where_it_is_drawn_and_1_0_s_landed_late`
asserts exactly that, and `MOVING_TOLERANCE` in the gate is the bound. Nobody
can hear ten milliseconds of a fader; it is written down because the gate can.

Two smaller things came with the same change, neither audible in the corpus:
a 1.0 automation *clip* whose last point sits exactly on the clip's end now
steps back to the lane's default one tick later than it did (2.0 lanes are one
curve, and the old clip edges are kept as points), and a lane that has points
is in charge of its control for the whole song, not only where a clip lay.

**A clip at another speed is what was recorded.** 1.0 drew a straight line from
each sample to the next, which is 3 dB down at 15 kHz and has a tone beside the
true one only 14 dB under it. 2.0 reads what was between the samples when they
were recorded (`crates/dsp/notes/reading.md`). Against 1.0's bounce of
`audio.json`, whose third clip is a sweep up to 2 kHz stretched by 1.35, that is
0.06 dB more at the top of the sweep and at most −44 dBFS apart at any sample
(under a −5 dBFS peak); the two clips before it stay at the dither floor.
`a_clip_at_another_speed_is_what_was_recorded_and_1_0_s_was_straight_lines`
asserts that, and that 1.0's was its recording in straight lines and nothing
else.

**The input stage moved** (`deviations/input-stage.json`). 1.0 rendered a
track's instrument *outside* its fx chain and applied input trim and polarity to
the result. 2.0 has one chain with the instrument at its head, which puts the
instrument downstream of the input stage: trim scales what *arrives* at the node
— routed-in audio, clips, monitored input — and an instrument's own output is
not that. `crates/engine/tests/mix.rs` decides this on purpose. The consequence
for an imported project is that a 1.0 session using either control on an
instrument track plays back at a different level, and in the polarity case
reinforces where it used to cancel; the fixture makes that a number rather than
a surprise. On an *audio* track the two generations agree, which is why
`audio.json` carries the input stage and `mixer.json` no longer does.
