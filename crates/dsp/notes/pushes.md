# Oscillators that push one another, or themselves

## The problem

One oscillator can move another at the speed of sound: its phase, its pitch or how
loud it is. That is where bells, growls and most of what is called FM come from. It
goes wrong in three ways.

1. **What pushes jumps.** A saw or a pulse goes from one end to the other in no time.
   On its own that is rounded off where it is made. If it pushes the phase of another
   wave, though, the other runs through everything between the two ends of the jump,
   in the few samples it was rounded over. That is a tiny chirp once a turn, too fast
   for any sample rate. It is heard as tones that belong to no note (*strangers*
   from here on). For an ordinary sine pushed by a saw they are only 23 dB down.
2. **What is pushed pushes back.** An oscillator that pushes itself, or two that push
   each other, need what they have not made yet. The usual way out is to use the
   sample before. Then the sound depends on how long a sample is, it turns to noise
   when pushed hard, and no eight samples can be worked out at once, so that it costs
   several times as much.
3. **What is pushed goes too fast.** A sine that is pushed hard by one several times
   its own pitch goes round faster than there are samples to show it.

## What to do

| If you have | Use | Costs |
|---|---|---|
| a phase pushed by something that jumps | `parts::jumps`: send the jumps along, bare, and round off what is pushed | a fifth to two fifths more for the synth as a whole, a pulse up to three fifths; nothing where nothing jumps |
| a sine that pushes itself, or two or more in a circle | the loop, with the mean of the last two samples going round, eight strands side by side (`fm/round.rs`) | a sample at a time, but little more than a plain sine when eight strands go |
| the same in a new synth, where nobody knows yet how it should sound | think of the wave with no lateness, below: it never hisses and is the same at every rate | about four sines |
| a sine pushed by a sine | the average over the last sample (`left_of_sine` in `parts::wide`), and twice the rate if the ratio is high | a quarter more; twice as much |
| a level or a pitch pushed by something that jumps | what comes as it is, rounded | nothing |

## 1. What pushes jumps: send the jump along

What ought to happen when a saw jumps is that the wave it pushes is at one place and
in the next instant at another. So it jumps too, by another amount, and that can be
rounded off exactly like any other jump, once it is known when the saw jumps and how
far.

So the saw goes to what it pushes *bare*: a straight line with an upright end,
nothing rounded. Beside it go its jumps, each of them two numbers: how many samples
`ago` it was (less than nothing if it is to come), and `by` how much the signal is
higher afterwards. Only those within two samples matter.

* **Next to nothing when none is near.** A saw at C4 jumps every 367 samples at 96 kHz.
  Before that there is only one comparison for eight strands.
* **It survives what is done to a signal.** Louder: `by` times as much. Added: both
  lists. Through an envelope or a slot that moves slowly: `by` times what it is just
  then. Multiplied by a signal that does not jump: `by` times that signal.
* **It does not survive** a filter (which has a memory) or a curve (which makes
  another jump of it: take the curve at both ends).

A wave `w`, pushed, is at `p` turns and goes on by `v` turns a sample. At a jump that
was `ago` samples ago it went from `p₋ = p − v·ago − by` to `p₊ = p − v·ago`, if the jump
is behind; `by` is counted the other way if it is still to come. Then add

    side((w(p₊) − w(p₋))·jump(d) + (w″(p₊) − w″(p₋))·v²·turned(d)) + (w′(p₊) − w′(p₋))·v·corner(d)

with `d = |ago| < 2`, and the polynomials of `parts::joins`. `side` turns the sign over
after the jump. The third term is worth 5 to 25 dB more at the top of the keyboard.
If two jumps come within two samples of each other, each has to know of the other:
the wave is in another place between them. `jumps::rounded` sees to that.

**The speed that picks how many harmonics a table is read with must leave the jump
out.** With the jump in it, the wave seems to race and is read with next to no
harmonics once a turn.

**Two limits it has to have**, or 600 patches thrown together at random come out up to 28
times too loud at the ends of the keyboard:

* The `v` of the formula counts as no more than half a turn a sample. `v²` has no end
  otherwise. Where the pushed wave then *is*, `p − v·ago`, still goes by the real one.
* One that goes round faster than a quarter of a turn a sample tells less and less of its
  jumps, and none from half a turn on. It is pushed by what is heard in the same measure.
  The bare saw would go on pushing at full strength where the rounded one is silent.

What was tried, strangers under 15 kHz in dB, a program in double precision, a saw
that pushes 0.8 turns:

| | 1× | 2× | 4× the rate |
|---|---|---|---|
| a sine, C4, rounded saw pushes (as it was) | −23 | −29 | −35 |
| … and averaged over the last sample | −37 | −44 | |
| … **jumps sent along** | **−77** | **−108** | −119 |
| a sine, C6, as it was | −17 | −24 | −30 |
| … **jumps sent along** | **−65** | **−90** | −108 |
| a sine, C7, as it was | −15 | −21 | −27 |
| … **jumps sent along** | **−52** | **−75** | −94 |
| a wave of six harmonics, C4, as it was | −24 | −30 | −36 |
| … **jumps sent along** | **−77** | **−109** | −120 |
| … C6, as it was | −17 | −24 | −30 |
| … **jumps sent along** | **−59** | **−83** | −102 |

Doubling the rate buys 6 dB. Sending the jumps along buys 40 to 80.

**In the wavetable synth** (`wavetable/edges.rs`) this is what the analog module's saw
and pulse do now for a table or an analog wave that is not warped. Strangers under
15 kHz in dB, the mean and the worst of ten cases each (the pusher as high, an octave
up, or an octave and a fifth, and pushing 0.11, 0.34 or 0.83 turns either way), at the
synth's ordinary quality:

| | C3 before | C3 now | C5 before | C5 now | C7 before | C7 now |
|---|---|---|---|---|---|---|
| a sine pushed by a saw | −59 / −26 | −110 / −108 | −52 / −20 | −105 / −101 | −43 / −13 | −97 / −82 |
| a saw pushed by a saw | −37 / −13 | −105 / −96 | −40 / −19 | −96 / −79 | −33 / −13 | −83 / −63 |
| a saw pushed by a square | −36 / −12 | −102 / −92 | −37 / −14 | −90 / −79 | −38 / −7 | −72 / −65 |
| a saw pushed by a pulse | −35 / −11 | −96 / −82 | −37 / −16 | −87 / −73 | −34 / −7 | −72 / −63 |

Clean is not yet right, so it was held against the harmonics that such a wave has on
paper, for a saw at C3 pushed by a saw in three ways. Now every harmonic is within 0.3 dB
up to 6 kHz, and within 1 dB up to 12 (but for one that is next to nothing, 8 dB off).
Before, they were 6 dB too low on average, some of them 10, and where the one that
pushes is an octave up, every other harmonic was missing: the jump in the push was taken
for speed, so the wave was read with hardly any harmonics while it lasted. **So such a
sound gets brighter and up to 8 dB louder.**

What it costs, for 256 samples at 48 kHz (of 5,333 µs that there are), before and now:

| | pushed by a sine | by a saw | by a pulse |
|---|---|---|---|
| one note | 64 → 66 µs | 49 → 57 | 55 → 70 |
| eight notes | 84 → 85 | 71 → 88 | 78 → 107 |
| eight notes of five copies | 235 → 231 | 215 → 299 | 221 → 358 |

600 patches thrown together at random, with every knob at its ends more often than not, at
44.1 to 192 kHz: nothing that is no number, silence after the last note, and the loudest
peak 0.73 where it was 0.71. Some peaks are two or three times as high as before, most of
them low notes that had been read with far too few harmonics; they come out about as high
at every quality and rate. A few are lower: a sine that a saw too high to hear pushes 1.7
turns either way has 0.09 of itself left, and that is about what there is.

**Where it stops:**

* A jump of what pushes that falls within two samples of the pushed saw's *own* jump: each
  is rounded off as if the other were not there. Two of thirty cases came out worse than
  before for that, −59 to −35 dB and −47 to −32, both pushed by a wave half way from a
  triangle to a saw.
* The corners of a triangle are not told. A saw pushed by that same wave is at −86 dB at
  C3 and −64 at C7 on average, where a whole saw gets −105 and −83.
* What pushes may not be pushed itself, or warped.

**For a level or a pitch it is not worth it.** A saw that pushes how loud something is,
or its frequency, makes nothing that goes too fast; the rounded saw does there what it
should: at twice the rate a sine is under −80 dB, whichever of the two it is, at up to
2 kHz. Told of the jump, a level is up to 15 dB cleaner at 1× and 3 to 9 dB *worse* at
2×. A pitch is anything from 3 dB better to 11 dB worse at 1×, and from 5 dB better to
14 dB worse at 2×. That is because a short polynomial can only do so much, and the rounded
saw is as good as the polynomial already. Leave those as they are.

## 2. A sine that pushes itself: it is a wave

With the push taking no time at all, a sine that pushes itself is `y = sin(x + β·y)`
(`β` in radians). Write `φ = x + β·y`, and it is `φ − β·sin φ = x`: **Kepler's equation**,
the one that says where a planet is on its way round. That one has been solved for four
hundred years, and it tells all there is to know:

* It has **no memory**. What it is at a place depends on that place and on `β`, and on
  nothing before. So it is a wave like one in a table, with `β` for the frame.
* Up to `β = 1` its harmonics are `2·Jₙ(n·β)/(n·β)` (Kapteyn's series; Fubini found the
  same for a loud tone in air). At `β = 1` it stands upright in one place.
* Past `β = 1` there is a jump, at `x = √(β² − 1) − arccos(1/β)`. All that is left after
  that is a sawtooth that gets lower.
* Pushing itself the other way (`−β`) is the same wave half a turn later.
* Its average over the last sample has a short form, where it is pushed from outside
  as well. With `φ₀` and `φ₁` solved at both ends, `m` their middle, `δ` what lies between
  them and `S = sin(δ/2)/(δ/2)`:
  `sin m · S · (1 − β·cos m·cos(δ/2)) / (1 − β·cos m·S)`.

The usual way is a loop that is late by a sample, or by a sample and a half if the mean
of the last two goes round. Two things follow from that.

**It is dull at the top, and more so the longer a sample is.** Against the wave with no
lateness, at `β = 1.3` near 11 kHz: a C3 is 25 dB down at 48 kHz, 14 at 96 and 8 at 192. A
C5 is 13, 9 and 6 dB down.

**It hisses when it is pushed hard.** A small mistake in `y` comes back `g = β·cos φ`
times as large. If it comes back a sample later it grows as soon as `g` is under −1, so
from `β = 1`. The mean of the last two is `z² − (g/2)·z − g/2 = 0`, which holds out until
`g = −2`, and then starts to sing at a third of the rate: so from `β = 2`, 0.32 turns. In
general the hiss starts at the frequency where the lateness and the filter in the loop
have turned it round by half, once there is more than all of it left there. A wave
solved for each sample never hisses.

What was tried:

| Way | Hisses from | Depends on the rate | Eight at once | |
|---|---|---|---|---|
| one sample late | β = 1 | yes | no | |
| mean of the last two (the DX7, and as it was here) | β = 2 | yes | no | |
| solved for each sample, no lateness (a good guess and two Newton steps) | never | no | yes | brighter than what people know, by up to 18 dB; a true jump past β = 1, that has to be rounded off; about four sines' worth of work |
| the wave with no lateness as a table, its harmonics faded out from 12 to 22 kHz | never | no | yes | the same: another sound, a matter of taste |
| what the loop settles to, as a table | is a loop from 0.25 turns on | as the loop does | yes | the sound that people know; dearer than the loop as soon as three or four strands sound |

**The loop as a table** was built, measured and taken out again. The loop was run once,
for 25 depths up to 0.28 turns and eleven speeds an octave apart, and what it settled to
was kept as a wavetable of 1.4 MB, to be read eight samples at once. As a sound it was the
same: in the FM synth's 57 sounds 38 came out the same to the bit, and what was
different in the other 19 was 47 to 110 dB down. As a saving it was not:

| Cost for 256 samples, four of eight sines pushing themselves | the loop | the table |
|---|---|---|
| one note | 48 µs | 31 µs |
| one note of four copies | 71 µs | 94 µs |
| eight notes | 116 µs | 193 µs |
| eight notes of four copies | 397 µs | 718 µs |

The loop goes a sample at a time, but eight strands and all its sines side by side, and
then it needs 1.5 ns for each, less than two rows of two levels take to be read. The
table wins only for a sound that plays one note at a time, and there by 15 µs of the
5,333 that there are. What was learned on the way:

* Each row has to be kept with its steepest place at the beginning, and where that belongs
  beside it. Half way between two edges that are not in the same place there would be
  two half as high.
* 25 rows are enough: with 33 or 49 the worst band stays 0.01 dB off up to 2 kHz, 0.5 to
  5 kHz, 1.4 to 10 kHz and 2.3 to 15 kHz.
* A level for a speed in turns a *sample* is as late as the loop is at any rate. One
  for a speed in hertz is the same sound at every rate, but songs that are not played at
  96 kHz inside would have come out changed.
* The loop has something at 0 Hz: up to a quarter of its height at C6. That is not to be
  heard, but whatever has its *pitch* pushed by it is out of tune by so much. Lazzarini and
  Timoney write about it. A new synth should leave it out; an old one has to keep it.

The noise of a sine that pushes itself hard is wanted, by the way: five of the FM synth's
sounds are made of it.

**Circles of two or more** can be solved without lateness in the same way: as long as
the push all the way round is less than 1, what comes out has no memory either, and can
be worked out eight samples at a time. It costs two to three goes at every sine in the
circle, about four times a circle that is wired straight, so it would be twice as
quick as the loop and no more. And it is another sound. One of the FM synth's 57 sounds
has a circle. It was not built. Guessing a whole stretch and going round until it
settles does not help if the loop is late: it takes as many goes as there are samples.

## 3. A sine pushed by a sine that is several times as high

Is there anything between the average over the last sample and twice the rate? No.
Strangers under 15 kHz, and after the stroke how far the note's own part is off, both in
dB. At the top: pitch in Hz, index in radians, ratio.

| | 1046, 2, 7 | 2093, 3, 2 | 2093, 2, 5 | 4186, 1, 2 | 4186, 2, 3 |
|---|---|---|---|---|---|
| as it comes | −39 / none | −63 / none | −16 / none | −53 / none | −10 / none |
| **average over the last sample, the push straight** | −59 / −18 | −77 / −18 | −34 / −13 | −78 / −28 | −30 / −8 |
| … the push bent as it is, by a formula | −51 / −24 | −73 / −22 | −26 / −22 | −67 / −30 | −25 / −28 |
| … the same, worked out by points | −50 / −24 | −73 / −22 | −25 / −22 | −65 / −30 | −22 / −27 |
| average of the average, over two samples | −56 / −16 | −81 / −15 | −30 / −12 | −70 / −24 | −24 / −8 |
| faded out as it nears half a turn a sample | −39 / −43 | −63 / −97 | −15 / −11 | −53 / none | −12 / −10 |
| pushed less, so that by Carson's rule it fits | −39 / none | −63 / none | −30 / −4 | −53 / none | −41 / +2 |
| **twice the rate** | −82 / none | −93 / none | −81 / none | −76 / none | −62 / none |

The more exact the average, the *worse*: a straight push takes more off where it goes
fastest, and that is where the strangers come from. So the short formula that is there is
the best of its kind. What is left is twice the rate, for one that needs it.

## 4. Tables pushed by sines in the FM synth

They are read by the fastest they have gone lately. The way to do better is
`parts::bank`'s read by the speed at that sample, as the wavetable synth has it. It was not
done here: one sound has a table that pushes, and about twelve have one that is pushed.

## Where else it would help

* **Hard sync, and ring modulation of two that jump**: a jump that is sent along is what
  tells the other when to begin again, or how high it is just then.
* **A drive or a folder on a bare saw**: take the curve at both ends of the jump, and round
  off the difference. That is cheaper than any filter, for a synth whose saw goes
  straight into a curve.
* **A delay line or a recording whose place jumps** (a loop point, a slice): two reads and
  the same polynomials instead of a fade.
* **The rest of the wavetable synth**: what is pushed by the sub oscillator, or bent by a
  warp and pushed, is as it was. So is an oscillator that jumps and pushes itself.
* **The PolySynth**, where an oscillator can push the phase of the other (`synth/osc.rs`
  rounds jumps off in its own way, and would need the same two numbers).
* **Any new synth** should keep its saws bare until they are heard.

## Sources

* Kepler's equation and its series: Kapteyn 1893; Watson, *Bessel functions*, chapter 17;
  Markley 1995 and Mikkola 1987 for solving it in one go. The same series for sound:
  Fubini 1935.
* Tomisawa, US patent 4,249,447 (the mean of the last two samples, against the
  hunting of the loop); Chowning and Bristow, *FM Theory and Applications*, 1986.
* Smyth, on loopback FM (SMC 2019 and after); Lazzarini and Timoney, *Higher-Order
  Frequency Modulation Synthesis*, arXiv 2305.07909. Neither of them says that a sine
  that pushes itself is Kepler's equation, nor did anything else that was found.
* Loops without lateness: Borin, De Poli and Rocchesso 2000; Medine 2016.
* The average over the last sample: Parker, Zavalishin and Le Bivic, DAFx 2016; for things
  with a memory, Holters, DAFx 2019.
* Jumps rounded off by polynomials: Stilson and Smith 1996; Brandt 2001; Esqueda, Välimäki
  and Bilbao 2016 for corners. La Pastina and D'Angelo 2022 for hard sync by averages.
