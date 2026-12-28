# A filter whose parts bend

## The problem

The filters people name after machines have curves in them. A transistor passes
the hyperbolic tangent of what it is given, a diode likewise, an amplifier runs out
of room. Those curves sit in a loop: the output goes back to the input. That is
three problems in one.

* **The loop.** What goes into a curve depends on what comes out of the filter,
  and that is not known until the curve has been worked out.
* **The false tones.** A curve makes overtones. Those above half the sample rate
  come back down at the wrong pitch. Outside a loop one can clean up afterwards and
  be a few samples late. In a loop a late sample changes the pitch at which the
  filter sings.
* **The movement.** The cutoff may move as fast as a sound does.

The usual answer is the *trapezoid*: what a capacitor gains in a sample is the
mean of what flows at its two ends; each curve is a straight line through zero,
laid where the curve was used a sample ago; with straight lines the loop has an exact
answer (Zavalishin's "zero-delay feedback"). All of it at two, four or eight times the
rate. The question was which of its errors is the one that is heard.

## What to do

`parts::circuit`. Four changes to the usual way. None of them is late. Together
they cost about a tenth more than before, and do what a doubling of the rate does where
a filter is driven hard.

1. **Guess the capacitors, not what goes into the curves.** The line has to be laid
   where the curve is about to be used. That place is made of two things: the
   sound, which jumps, and is known; and the capacitors, which cannot jump, and go on
   nearly in a straight line. So carry the *capacitors* on by a step, add the sound as
   it is, and lay the line there. Guessing the whole of it from its own past carries
   on the jumps of the sound as well.
2. **Take the mean over the way, not the mean of the ends.** Within a sample what
   goes into a curve moves from `a` to `b`. The mean of the curve over that whole way
   fades out what is too fast to show. The mean of its two ends folds it back. The
   trapezoid already has a mean of two ends in it; the other mean takes its place,
   and so nothing gets later (Holters).
3. **Make that mean out of what the solver has.** See the formula below: it is
   three multiplications and an addition for a curve, and never a small number over
   a small number.
4. **A curve that feeds another: go by its tangent.** In a ladder the feedback's curve
   feeds the input's. To lay the second line one needs to know what the first curve
   makes of the guess, and the wait for it is a tenth to a fifth of the time a sample takes.
   Its tangent where it was used a sample ago says it nearly as well. This does not hold for a
   curve with a knee (the MS-20's clipper): past the knee it is flat, and its tangent is not.
   There one has to wait.

What the filter remembers is then the charge of each capacitor and nothing else that is
about the cutoff. That is why it takes a cutoff that moves at the speed of sound:
moving a resistor puts no energy into a capacitor. For the ladder there is a proof to
lean on. Bilbao found a measure of what is in it that can only fall as long as it does not
sing by itself. The cutoff is not in that measure, only in how fast it falls. So the
circuit is safe however its cutoff moves, as long as the resonance stands still. (The
proof is for the circuit. That the samples keep to it is tested, not proven.)

## What was tried

Ten circuits: ladder, diode ladder, three transconductor filters, Sallen-Key with
two curves, three state-variable filters. Sines and saws at 220, 1200 and 4200 Hz,
the cutoff at 1.5 kHz and at twice the note, resonance at half, driven to 4 and to 16
times. Worked out in double precision, and held against the same circuit solved by
the fourth-order Runge-Kutta method at a far higher rate.

* *False*: all under 15 kHz that is no overtone, against the sound. The worst of the
  twelve sounds, and the one in the middle; the mean over the ten circuits.
* *Off*: how far the overtones' sizes are from what they should be, likewise.

Less is better. All in dB. "×" is evaluations of every curve for a sample.

| Way | × | at 48 kHz: false, drive 4 | off | drive 16 | off | at 96 kHz: false, drive 4 | off | drive 16 | off |
|---|---|---|---|---|---|---|---|---|---|
| Trapezoid, line where the curve was, carried on (the usual way) | 1 | −3, −35 | −14, −39 | +15, −21 | −13, −36 | −22, −66 | −23, −49 | +6, −36 | −22, −49 |
| Trapezoid, line from the capacitors carried on | 1 | −12, −48 | −20, −40 | +3, −36 | −19, −41 | −29, −77 | −30, −52 | 0, −47 | −31, −52 |
| Trapezoid, solved right out (Newton) | 3 to 5 | −13, −49 | −22, −54 | +2, −36 | −20, −52 | −31, −78 | −35, −66 | +1, −47 | −32, −64 |
| Mean over the way, exact, from the capacitors carried on | 1, and a logarithm | −28, −60 | −22, −42 | −19, −48 | −23, −44 | −48, −94 | −31, −54 | −24, −65 | −33, −55 |
| **Mean over the way, cheap, from the capacitors carried on** | **1** | **−28, −59** | **−22, −42** | **−19, −48** | **−22, −44** | **−48, −90** | **−31, −54** | **−24, −64** | **−33, −55** |
| … and the curves again at the end, for where the next way begins (*Best*) | 2 | −28, −59 | −25, −54 | −18, −47 | −24, −51 | −47, −89 | −36, −65 | −24, −63 | −37, −63 |

At 192 kHz the usual way leaves −74 and −137 at a drive of 4, and −22 and −62 at 16.
The cheap mean leaves −91 and −145, and −49 and −83.

What the table says:

* **Solving the loop more exactly does nothing for the false tones.** From one pass to
  solved right out they stay where they are. They are the curve's own, not the
  solver's.
* **The first pass is wasted on the wrong guess.** Guessing the capacitors costs no more
  and does as much for the false tones as solving right out.
* **The mean over the way is worth 15 to 20 dB**, and the more the harder the filter is
  driven. A higher rate is worth more where it is driven gently.
* So the two add up. Driven hard, the mean is worth a doubling of the rate and
  more: at 48 kHz it beats the usual way at 96, and at 96 the usual way at 192.
  Driven to 4 it is worth less than one: 7 dB behind at 48 against 96 for the sound in the
  middle, 47 behind at 96 against 192. It does not replace a higher rate.
* **What is left of the error of the overtones is the trapezoid's own**: it
  squeezes the top end. Only a higher rate mends that, or a better integrator,
  and there was none.

How the curve that feeds another is best guessed, in the filters themselves (nineteen kinds,
twice 48 kHz, driven to 4; worst false tone, middle false tone, middle error of the
overtones; time for eight CEM filters abreast, against the usual way):

| What the first curve makes of the guess | false | off | time |
|---|---|---|---|
| worked out | −53, −88 | −53.3 | +31 % |
| its share a sample ago | −53, −88 | −48.6 | +16 % |
| its tangent a sample ago | −52, −88 | −53.1 | +20 % |
| that, but never past where the curve ends | −52, −88 | −53.1 | not timed |
| **its tangent, but worked out if it has a knee** | **−53, −88** | **−53.1** | **+20 %** |

What the tangent alone loses it loses in one filter, the Sallen-Key: its worst sound is at −73
with the first curve worked out and at −55 by the tangent. Stopping the tangent where the curve
ends makes that −63, but puts in a corner, and at four times the rate it then leaves −75 in
place of −115.

Also tried, and left:

* **A better integrator.** For the filter at rest, resonance at two thirds, 48 kHz,
  cutoff 4 kHz: the trapezoid is up to 16 dB out at the very top (counted as far down
  as 60 dB under the peak), and spot on at the peak. Three points in place of two (Adams and
  Moulton) make that 5 dB, but with a cutoff of 10 kHz it is worse than the
  trapezoid and moves the peak by 29 cents. Exact exponentials for each stage are
  worse than the trapezoid at every cutoff, since they are late in the loop. The
  exponential of the whole filter is better (3 dB) but is a matrix that has to be
  worked out again for every sample in which anything moves.
* **Going on in a curve** (a parabola through three samples) when guessing the
  capacitors: no better, and it overshoots on a saw.
* **A second pass** with the lines laid where the first came out: no better than the first.
* **The curve at the half-way point** (the implicit midpoint rule): as many false tones
  as the trapezoid.
* **`tan` for each sample.** It is not where the time goes nor where the error is. The
  fits that were here are within 6 parts in a million, a hundredth of a cent.

## The formulas

A curve leaves the *share* `s(x) = f(x)/x` of what it is given. The mean of `f` from
`a` to `b` is

```text
(a + b)/2  ·  2 / (1/s(a) + 1/s(b))
```

exactly so for `f = x/√(1+x²)`: its area is `√(1+x²)`, which is `1/s`, and the
quotient of the differences comes out as `(a+b)/(√(1+a²)+√(1+b²))`. For another curve it
is a close fit: right to the second order in `b − a`, right far out, and exact where
nothing moves. With shares as fractions `p/q`, not divided,

```text
P = 2·p₀·p₁      Q = q₀·p₁ + q₁·p₀
```

A solver has a division coming in any case, which `P/Q` can join.

A sample, with `y` the capacitors, `ȳ` half way through, `g = tan(π·cutoff/rate)`:

```text
guess    y* = 2y − y₋₁
lines    a_j = P/Q of curve j, from its share a sample ago to its share at (x, y*)
solve    ȳ = y + g·(what flows in, by the lines, at ȳ and (x + x₋₁)/2)
settle   y' = 2ȳ − y
```

`g` and the feedback `k` are those half way through the sample.

**If the cheap mean is not enough** (under −90 dB, or a curve that sits far off its
middle), `tanh` has an exact one without a logarithm of its own to subtract. Its area
is `F = ln cosh x`. With `L = ln 2`, the square of `F + L` is nearly rational in
`u = x²`:

```text
(F + L)² = u + L²/Q(u)
Q(u) = 1 + 0.638268·u + 0.128927·u² + 0.0113199·u³ + 0.0009253·u⁴     (error 5·10⁻⁵)
mean = (a+b)·[1 − L²·D/(Q(a²)·Q(b²))] / ((F+L)(a) + (F+L)(b))
```

where `D` is `(Q(b²) − Q(a²))/(b² − a²)`, a polynomial again. So the difference that is lost
in rounding is taken by hand and never worked out. It costs a root and a division more
for a curve. Any curve the square of whose area is rational can be had like that.
A polynomial curve needs nothing of the kind: for `x³` the mean is `(a+b)(a²+b²)/4`.

**The tuning of a filter that sings.** Its stages bend while it sings, a bent stage is a
slower one, and it goes flat: by 49 cents for the ladder at full resonance and 107 for the
worst. The filters raise the cutoff to make up for it (`SAG` in
`analog/filters/models.rs`). Near the top it does not sag as much, and then that was too
much: up to 48 cents sharp at 14 kHz in the ladder and 80 in the OTA filter (at 96 kHz
inside).

The reason is the guess. A straight line carried on from two samples of a whistle that
turns by `ω` a sample comes out `√(5 − 4·cos ω)` times too far. The curve gives way
too soon by as much, and the whistle is as much too soft. That is exact to what can be
measured: at 14 kHz of 96 it says 1.61, and the level is 0.18 where it is 0.29 lower down.
A softer whistle sags less. With `u = (π·cutoff/rate)²`, at most 0.28,

```text
what is left of the sag = 1 − u·(5.2 − 9.2·u)
```

fits all four ladders with one pair of numbers, within five cents up to 14 kHz of 96. With
the curves worked out a second time at the end (*Best*) nothing of the kind is needed.

## Before and after

The filters of the semi-modular (`analog/filters`) and the wavetable synth's "machines"
(`wavetable/filters/analog.rs`), which now are the same circuits. Before, they were the
trapezoid with lines carried on, and at Best solved right out by Newton. Sounds and
measures as above, resonance at half, in dB under the sound; worst, middle.

The wavetable synth, the mean of its nineteen kinds:

| Rate inside | drive | false, before | after | off, before | after |
|---|---|---|---|---|---|
| 48 kHz | 4 | −8, −36 | −31, −58 | −14, −36 | −19, −41 |
| 96 kHz (*Good*) | 1 | −78, −113 | −94, −120 | −27, −48 | −29, −56 |
| 96 kHz | 4 | −28, −68 | −53, −88 | −23, −46 | −28, −53 |
| 96 kHz | 16 | −5, −37 | −34, −64 | −22, −47 | −32, −56 |
| 192 kHz | 4 | −78, −110 | −89, −115 | −34, −58 | −38, −65 |
| 192 kHz | 16 | −32, −62 | −55, −82 | −33, −58 | −43, −68 |
| 96 kHz, the cutoff moved an octave either way at the pitch of the note | 4 | −30, −64 | −48, −86 | −20, −44 | −25, −50 |

The semi-modular, at Good, at the 96 kHz it gives its filters (some of which double that):

| Model | false at 4, before | after | false at 16, before | after |
|---|---|---|---|---|
| Ladder | −19, −80 | −50, −94 | +3, −42 | −29, −75 |
| Diode ladder | −60, −103 | −76, −108 | −20, −54 | −57, −73 |
| OTA 4-pole | −31, −78 | −61, −102 | +9, −43 | −26, −70 |
| CEM3320, Poles | −36, −81 | −66, −109 | +5, −47 | −23, −76 |
| SSM2040 | −56, −100 | −70, −104 | −15, −56 | −32, −69 |
| Sallen-Key | −43, −74 | −73, −103 | −10, −43 | −43, −70 |
| Diode pairs | −55, −95 | −72, −110 | −23, −53 | −60, −81 |
| State-variable | −33, −86 | −61, −99 | +2, −39 | −31, −66 |
| Slewing | −56, −104 | −65, −104 | −27, −57 | −45, −81 |
| CMOS | −57, −103 | −70, −107 | −20, −44 | −34, −60 |
| Low-pass gate | −69, −104 | the same | −24, −57 | the same |

At Eco, which bends one curve at 48 kHz, the mean of all is −24 → −40 for the worst sound at 4
and −9 → −28 at 16; at Best −89 → −89 and −54 → −65. The overtones at Best are as true as they
were.

**One thing got worse.** The band and high pass of the state-variable filter, for a sine an
octave under the cutoff driven to 4: the sizes of the overtones are off by −24 and −13 dB
where they were off by −37 and −29. Its low pass, and all the other sounds that were tried
through it, are nearer than before.

**A spike.** One sample of 400 times full size in silence, a cutoff of 1 kHz, at Good at 96 kHz:
how far each is moved, against what 32 times that rate says.

| Model | before | after | in truth |
|---|---|---|---|
| Ladder | 2.04 | 0.045 | 0.045 |
| OTA 4-pole | 7.67 | 0.072 | 0.072 |
| CEM3320, Poles | 7.52 | 0.100 | 0.100 |
| Sallen-Key | 7.88 | 0.144 | 0.144 |
| State-variable | 8.00 | 0.122 | 0.122 |

A flat curve lets no more through for being pushed harder, but a line laid by the sample before
does not know yet that the curve is flat. What that does to a patch is at the end of this
chapter.

The models that raise the rate further by themselves are still off here (CMOS 0.27 for 0.04, and
0.41 before). That is not the solver: what raises the rate rings, and a spike that rings is more
than one. At 192 kHz they do not raise it and are right too.

**In tune, singing** at full resonance, at Good at 96 kHz, in cents, before → after:

| | 3.5 kHz | 7 kHz | 14 kHz |
|---|---|---|---|
| Ladder | +3 → 0 | +14 → +1 | +48 → +1 |
| OTA 4-pole | +4 → −2 | +26 → 0 | +80 → 0 |
| CEM3320, Poles | +2 → −1 | +15 → 0 | +50 → +3 |
| SSM2040 | 0 → −1 | +5 → −2 | +29 → −1 |
| Sallen-Key | 0 → −2 | +16 → +8 | +90 → +54 |
| Diode pairs | +1 → −1 | +5 → 0 | +25 → +10 |
| Slewing | 0 → 0 | 0 → −1 | +3 → −2 |
| CMOS | 0 → 0 | +2 → −1 | +8 → −3 |

**What it costs**, whole filters of the semi-modular with hiss, coupling and oversampling, old and
new in one program, turn and turn about, on two occasions; the mean of the twelve that bend and
the least and most of them:

| | cutoff standing still | cutoff moving with every sample |
|---|---|---|
| Eco at 48 kHz, one voice | −1 % (−11 to +21) | −6 % (−16 to +7) |
| Eco, eight abreast | 0 % (−8 to +12) | −1 % (−9 to +11) |
| Good at 96 kHz, one voice | +12 % (−6 to +47) | +10 % (−8 to +30) |
| Good, eight abreast | +13 % (+1 to +22) | +10 % (0 to +20) |
| Best at 192 kHz, one voice | −20 % (−36 to −2) | −19 % (−29 to −7) |
| Best, eight abreast | −22 % (−31 to −1) | −22 % (−32 to +2) |

The dearest is one voice of the Sallen-Key at Good, 40 → 59 ns for a sample at 96 kHz (eight
abreast 74 → 85). A ladder is 63 → 65 ns alone and 90 → 96 for eight. The clean filter, which has
no curves, is a fifth cheaper alone. In the wavetable synth eight machines abreast cost 12 % more
(−41 to +45).

**What it does to the sounds there are.** Every sound that comes with the two, a phrase of
three notes and a chord, before against after, in octaves from 30 Hz to 16 kHz:

* Of the wavetable synth's 77 sounds, 61 are the same to the bit. The other sixteen are within
  0.1 dB below 4 kHz. From there up they are brighter: by at most 0.5 dB up to 8 kHz, and above
  that by at most 1.3 dB (*Folded Steel*). No loudness moves by more than 0.14 LU.
* Of the semi-modular's 39, 35 are within 0.3 dB below 8 kHz and 0.6 above, brighter too, and
  their loudness within 0.13 LU.
* The other four are made of noise or of ringing metal through a resonant filter: *Noise Snare*
  (up to +0.5 dB, +0.25 LU), *Metal Hat* (−0.2 to +0.5), *Wind* (up to +0.6, +0.42 LU) and
  *Transistor Rain* (up to 0.2, +0.14 LU). The first and the third were turned down by as much.

The added top is not a taste: against the same sound at Best, *Sync Sweep* lacked 0.9 dB above
8 kHz and now lacks 0.3, *Screaming Ladder* 2.2 and now 1.8.

**What it can do to a patch somebody made.** Two oscillators that push each other, or
themselves, into five of the filters: up to a push of 0.3 the loudness is the same to 0.01 LU, at
0.5 within 0.5 LU, at the most there is up to 0.9 LU louder. But where the oscillators make spikes
of a hundred times full size (a warp, a table that is moved and two that push each other, all at
once; the hard patch of `tests/wavetable.rs` is one) the old filters added a rumble that was not in
the circuit, louder than the sound itself: that patch is now 12 dB quieter below 120 Hz at Good, 14
at Eco and 8 at Best. The same signal through both at 64 times the rate is as loud under 2 kHz by
either, −8.1 dB; at 96 kHz the ladder gave −3.5 before and gives −6.2 now, the OTA +6.2 and −0.4 for
−0.6. None of the sounds that come with the synths does this, with their wheels at rest.

## What to use when

* **A new filter with curves**: `parts::circuit`. Its first page is a filter of two poles in
  twenty lines. For eight voices write it for `E: Eight`.
* **How high a rate**: twice the song's, if the curves are gentle or there is a filter
  after them. Four times, if they have corners or come first. Eight, for
  an integrator that slews. At the song's own rate only where cheap matters more than
  clean.
* **One curve in the feedback and nothing else** (the polyphonic synth's ladder: a cubic, at the
  song's rate): leave it. For notes up to 1200 Hz its false tones are at −69 dB or less
  without any of this, and it sings within a tenth of a cent of its cutoff. The mean does
  not make them less, and puts the overtones up to 30 dB further off: such a gentle curve makes
  little that is far above, and the mean takes something off what does belong there. (A saw
  at 4200 Hz leaves −39 to −45 either way.)
* **A filter without curves**: the clean state-variable one (Simper). There is
  nothing here for it.
* **A curve outside a loop**: `curves.md`.

## Limits

* It is a cure for what is far above, not for the overtone that just does not fit. At
  the song's own rate a high note driven hard still leaves −20 to −30 dB.
* The Sallen-Key still sings half a semitone sharp at 14 kHz at Good. It is no ladder, and
  the correction is a ladder's.
* For a sound too quiet to bend anything it *is* the trapezoid, squeezed top end and all.
* A curve that sits off its middle (the CMOS filter) is less well served by the cheap mean:
  about 17 dB for the worst sound, where the others gain 26 to 30.
* The low-pass gate's one curve is at its input, outside the loop. Nothing changes there.

## Closing the loop from a filter back to an oscillator

In the wavetable synth a filter that pushes an oscillator does so a tick late, a third of
a millisecond, because the oscillators of a note are all worked out before its filters.
Nothing here needs more than one sample at a time, so a filter would be ready: what is in
the way is the order of the work. Only a patch that has such a cable needs the shorter
tick; four samples in place of sixteen would be a twelfth of a millisecond. That is for
the synth's scheduler, and has not been tried.

## Sources

* M. Holters, "Antiderivative Antialiasing for Stateful Systems", DAFx 2019, and *Applied
  Sciences* 10(1), 2020: the mean over the way as part of the integrator, with no
  delay.
* R. Müller, T. Hélie, "Trajectory Anti-aliasing on Guaranteed-passive Simulation of
  Nonlinear Physical Systems", DAFx 2017: the same from the side of energy.
* S. Bilbao, F. Esqueda, J. Parker, V. Välimäki, "Antiderivative Antialiasing for
  Memoryless Nonlinearities", 2017.
* D. Zheleznov, S. Bilbao, DAFx 2024: a straight line is the right way between two samples
  for a system that remembers.
* S. Bilbao, "Lyapunov Function for the Nonlinear Moog Voltage Controlled Filter", 2021
  (arXiv 2104.04376): why the ladder is safe. Read whole.
* V. Zavalishin, *The Art of VA Filter Design*; A. Huovilainen, "Non-linear Digital
  Implementation of the Moog Ladder Filter", DAFx 2004.

Of the DAFx papers of 2017 to 2024 only the summaries were read, not the whole.
The cheap mean, the square of the area and the guess by the capacitors were worked out here.
