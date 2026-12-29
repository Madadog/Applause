# Effects in runs, and not a sample at a time

What was learned from making the semi-modular's effects and Granular two to three
times as fast. Times are nanoseconds for one stereo sample at 48 kHz, on a 2.8 GHz
Xeon, from `cargo run --release -p applause-dsp --example fx_cost`.

| Effect | Before | After |
|---|---|---|
| Juno Chorus | 122 | 75 |
| Dimension | 127 | 80 |
| String Ensemble | 200 | 91 |
| BBD Flanger | 143 | 89 |
| BBD Delay | 80 | 80 |
| Tape Echo | 190 | 154 |
| Spring Reverb | 267 | 230 |
| Plate Reverb | 226 | 76 |
| Phaser | 160 | 100 |
| Rotary | 300 | 124 |
| Ring Modulator | 73 | 30 |
| Frequency Shifter | 65 | 50 |
| Drive | 197 | 119 |
| Granular, as it comes | 93 | 78 |
| Granular, *Haze* / *Weather* / *Halo* | 345 / 523 / 405 | 127 / 250 / 159 |

Those are at *Good*. At *Eco* and *Best* it went much the same way (Rotary at *Best*
464 to 183, String Ensemble at *Eco* 152 to 72), but for
Dimension at *Best*, which costs a little more, 203 to 217. Phaser at *Eco* did too, 46 to
57, until its wave was again worked out only for every 16th sample, which is all it uses
there (4 of those), and its all-passes were written so that each waits for two sums of
the one before it and not for five (16): now 39.
`cargo test --release -p applause-dsp --test analog_fx_realtime -- --nocapture` prints
all of them.

## What to do

1. **Work in runs of 32.** A chain of steps done to one sample and then the next has
   each step wait for the one before. Done to 32 samples, a step at a time, only what
   truly feeds itself has to wait: one-pole filters, a loop's feedback.
2. **Read a delay before writing it.** If the shortest delay is longer than the run,
   everything it gives is there before the first sample goes in, feedback or not. All
   reads can then be done together, and all writes. Where a delay does not move, the
   read is a copy.
3. **What feeds itself goes four abreast**, across the two sides or the lines of a
   chorus (`analog/fx/four.rs`), since along the sound it cannot.
4. **Say it outright.** Four numbers in an array and a loop over them came out as
   vector code one day and as single steps the next, for a change somewhere else
   altogether: the spring lost a fifth of its speed that way. `Four` and `Eight` do not
   depend on what the compiler notices.
5. **No calls in the loop.** `exp`, `ln`, `tanh`, `round` and `cos` of the C library
   are calls, one number at a time. `analog/fx/sums.rs` has plain sums for them.
   Mixing gains (a sine and a cosine) are worked out once a block.

The voice effects, likewise:

| Effect | Before | After |
|---|---|---|
| Vocoder, as it comes, with nothing beside it | 98 | 73 |
| Vocoder, *Minor chord* / *Choir of machines* / *Whisper* | 506 / 805 / 622 | 287 / 455 / 448 |
| Vocal Tune, as it comes / *Many machines* | 451 / 861 | 398 / 645 |
| Vocal Tune, one microphone, as it comes / *Choir of yourself* | 451 / 1103 | 380 / 889 |

- A filter bank is quicker eight bands at a time through all the samples than a sample at
  a time through all the bands, but only once the filter itself has fewer sums. A
  state variable filter whose outputs are read as the mean of what it held and what it
  holds next takes 8 where the usual form takes 14 (`tune/vocoder/bank.rs`).
- Saws of all notes go in one row, eight at once; only the rare moment one comes round is
  drawn by itself (`tune/buzz.rs`).
- A sound with nothing imaginary in it needs half a transform (`fft::Real`): the pitch
  of a voice is found with two of them, and a voice that is alike on both sides is taken
  apart and put together with one each.

Granular and the plate are the same as before to the bit. The others are not, as sums
are done in another order: over 24 random settings each, turned while they play, at 44.1,
48 and 96 kHz, what changed is 125 dB under the sound or further. One setting of Drive
is at 100 dB: a circuit solved by Newton's method and driven 20 dB over full level now
and then settles a step sooner or later, for a few samples, and is then the same again.
Vocal Tune changed by -141 dB at the most and the vocoder by -114.

An all-pass that waits for the one before it waits less if written
`(x1 + a·y1) − a·x`: what is in brackets does not need `x`.

## What did not help

- **The spring, one section at a time over the whole run.** Its hundred all-passes
  a sample wait for each other, so the samples were put side by side in each section.
  It was no faster than five or six samples abreast through all the sections, which it
  already did.
- **A delay by itself** (BBD Delay): one line has nothing to go abreast with. It was
  10% slower in runs until the filters after the line were kept apart from the ones
  before it.

## To check

`fx_cost <effect> shaken` prints a number for the sound of each of 24 random settings.
Run it before and after: the same numbers are the same sound. With `FX_DUMP=folder` it
leaves the samples, for what is not. Convolution's numbers may change from one run to
the next.
