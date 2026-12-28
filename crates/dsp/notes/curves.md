# A sound through a curve, without what that folds back

## The problem

A saturator, a drive, a soft clip and a folder all do the same thing: every
sample goes through a curve. A curve makes overtones. Those above half the sample
rate do not fit, and come back down at the wrong pitch: a 10 kHz tone at 48 kHz
has its third overtone at 30 kHz, which is heard at 18, and its fifth at 50,
which is heard at 2. These *false tones* belong to no note, move down when the
tune moves up, and are the reason a digital drive sounds harsh at the top.

The usual cure is to work at two, four or eight times the rate, where more
overtones fit, and to filter before coming back. It costs that many times as
much. The filters are also late, or, if they are made to be quick, late by a
different amount at every pitch, so that a dry sound mixed with the bent one no
longer lines up.

Three things have to be judged together, because each cure gives up one for the
others: the false tones, how true the overtones that belong there are, and how
late it is.

## What to do

`parts::curve::Through`. It works out the sound at four places a sample, takes
the *average* of the curve along the straight line from each place to the next,
and filters those averages down to one sample. Both filters are twelve samples
long. It is four whole samples late (`LATE`), at every pitch up to 16 kHz of 48.

What goes round the curve goes through `parts::curve::Wait`, and lines up.

If all of it has to be on time, leave the curve as it comes. Nothing that is on
time was good enough to be worth its cost: see the table.

## What was tried

All at 48 kHz, worked out with a program in double precision and held against the
same curve at 64 times the rate. Four curves (`tanh` driven by 3, `x/√(1+x²)` by
10, the rounded clip by 5, a sine folder by 2.5) on eight sines from 1.9 to
13.5 kHz, two chords of saws and a drum loop.

* *False tones*: everything under 16 kHz that is not an overtone, against the
  whole. The mean of the 32 cases and the worst of them.
* *Level*: on the chords and the drums, how far the loudness of each frequency is
  from what it should be. This does not see a shift in time or phase.
* *Whole*: the same with time and phase counted.
* *Work*: how often the curve is worked out for a sample, and how many
  multiplications the filters take. Those of an all-pass filter wait for one another
  and are done one at a time; those of a short filter are done eight at once. In
  time, for both sides: four and 32 of the first kind took 143 to 351 ns in the
  saturator, four and 96 of the second take 14 to 24, and four and 64 take 11 to 20.

Less is better everywhere. All of it is in dB.

| Way | Work | Late by | False, mean | False, worst | Level | Whole | |
|---|---|---|---|---|---|---|---|
| As it comes | 1, 0 | 0 | −31 | −7 | −47 | −46 | |
| Average over a sample (ADAA, first order) | 1, 0 | ½ | −47 | −20 | −31 | −31 | loses the top: the sound itself is 3 dB down at 12 kHz, and the peaks between samples are cut |
| … along a cubic | 6 or so, 0 | 1½ | −46 | −18 | −36 | −36 | needs an integral worked out by points |
| Average of the average (second order) | 1, 0 | 1 | −48 | −20 | −30 | −30 | loses more of the top |
| … along a cubic | 6 or so, 0 | 2 | −52 | −22 | −32 | −32 | |
| Twice the rate, all-pass filters | 2, 16 | about 3 | −63 | −19 | −44 | −27 | late by another amount at each pitch |
| … and averaged | 2, 16 | about 3¼ | −80 | −38 | −40 | −27 | |
| Four times, all-pass filters (the saturator before) | 4, 32 | 3.8 to 8.8 | −84 | −31 | −43 | −25 | |
| … and averaged | 4, 32 | about 4 | −99 | −55 | −43 | −26 | the cleanest at mild drive; still late unevenly, and works one sample at a time |
| Short filters, four times, averaged, 8 and 8 taps | 4, 64 | 0 | −58 | −35 | −33 | −29 | 15 to 20 dB too loud at 18 to 20 kHz |
| … 8 and 8 | 4, 64 | 1 | −74 | −45 | −43 | −41 | |
| … 6 and 6 | 4, 48 | 2 | −71 | −43 | −47 | −44 | |
| … 8 and 8 | 4, 64 | 3 | −85 | −40 | −53 | −49 | |
| … 12 and 12 | 4, 96 | 3 | −86 | −55 | −52 | −50 | |
| **… 12 and 12, level at the top** | **4, 96** | **4** | **−88** | **−55** | **−54** | **−52** | **what is used** |
| … 16 and 16 | 4, 128 | 6 | −97 | −55 | −56 | −55 | a third more work, for what is already far down |
| Short filters, four times, *not* averaged, 12 and 12 | 4, 96 | 4 | −77 | −31 | −63 | −58 | overtones truer still, but false tones where it is driven hard |
| Short filters, twice, averaged, 12 and 12 | 2, 48 | 4 | −76 | −38 | −46 | −45 | half the work |
| Short filters, eight times, averaged, 12 and 12 | 8, 192 | 4 | −99 | −77 | −58 | −55 | twice the work |

What the table says:

* Averaging and a higher rate do different things. The average takes off what is
  *very* high, which is what a hard-driven curve makes and no rate in reason
  reaches. The higher rate keeps the average from taking the top off the sound.
  At the song's own rate the average is worse than nothing for a chord. At four
  times it costs a little and is worth 24 dB in the worst case.
* Lateness buys more than length. From none to four samples late, the mean gains
  about 30 dB; four more taps in each filter, and two more samples late, bring
  another nine. There is a reason: a filter that is on time, level and quiet above
  half the rate cannot be made (Bode).
* Even lateness is worth having by itself. The all-pass filters are as clean when
  the drive is mild, but what they do to the phase makes the whole error 27 dB
  worse, and nothing dry can be mixed in beside them.

Also tried, and left:

* **Rounding only the corners** (polyBLAMP) of a clip, at the song's rate and on
  time but for the two samples that the polynomial needs. With the place of each
  corner known exactly, which no real program knows, the clip that has a rounded
  knee gains 6 to 31 dB on sines and nothing on chords and drums. A soft knee has no
  corner; it only bends more sharply from one place on, and there is little to
  round. For a curve with real corners, on a plain wave whose crossings are known,
  it is right: `wavetable/joins.rs` does it.
* **Bending only what the curve takes away** and leaving the straight part on time.
  Half of it is right: the transient shaper's clean clip does it (`Shaved`), and
  what is not clipped is then only waiting, to the bit. It does not save the
  lateness. With the remainder late and the rest on time the whole error is −31 to
  +12 dB, where a clip that folds back as it comes had −80 to −15.
* **Uneven places** (Gauss and Legendre) along the line in place of the average:
  the same work as evenly spaced ones, with a worse filter.
* **A bowed line** in place of the straight one, at four times the rate, for the
  sine: half the bend that the places on either side say, worked in to the first
  order. The overtones come 8 to 20 dB truer, and the false tones stay as they were:
  what is left of those is the filters'. Two more multiplications by the slope of the
  curve at each place; worth it for a folder that wants to be exact.
* **Undoing the droop** of the first order with a small filter after it. It mends
  the sound that is not bent. The peaks that were cut stay cut.

## The averages

The papers say `(F(b) − F(a)) / (b − a)`, where `F` is the area under the curve.
In single precision that is the difference of two large numbers over a small one,
and falls apart for a short step; the usual cures are double precision and a
branch. Each curve here is said so that this does not happen, or only far from
where it is used. `a` and `b` are the two ends, `d = b − a`. Worst error found
against 4,000 small steps, over steps from 0.00001 to 660: under 1 part in 100,000.

| Curve | Average from `a` to `b` |
|---|---|
| `x/√(1+x²)` | `(a+b) / (√(1+a²) + √(1+b²))`: always safe |
| `sin x` | `sin((a+b)/2) · sin(d/2)/(d/2)`: always safe |
| `tanh x`, `t` its value | `(\|b\|−\|a\| − ln((1+\|t_b\|)/(1+\|t_a\|))) / d` for `\|d\| > 0.2`. The logarithm is `2(s + s³/3 + s⁵/5 + …)` with `s = (\|t_b\|−\|t_a\|)/(2+\|t_a\|+\|t_b\|)`, never over ⅓: five terms. Under 0.2: `½(t_a+t_b)(1 + d(t_b−t_a)/6)` |
| `x − 4/27·x³` held at ±1.5, `c` held `x` | with `r = (c_b−c_a)/d`: `r(c_a+c_b)(½ − (c_a²+c_b²)/27) + ½[(1−r)(f_a+f_b) + (f_b−f_a)((a−c_a)+(b−c_b))/d]` |
| a hard clip at ±1 | `½(c_a+c_b) + ½r[(a−c_a)+(b−c_b)]`, with the same `c` and `r` |
| what a soft clip takes away | the parabola and the straight part each by their own difference of cubes and squares, over `d`; for `\|d\| < 0.01` the middle of the two ends |
| `x/√(1+k²x²)` with another `k` below 0 (a valve) | one side: as the first. Across 0: `(F(b)−F(a))/d` with `F(x) = x²/(1+√(1+k²x²))` |
| any curve moved off its middle | the same with both ends moved, less its value there |

The valve and the hard clip are not in the program, because nothing uses them yet.
`x/(1+|x|)` has no such form: its area has a logarithm of a ratio that can be
anything.

## The filters

Both were found by least squares for a sound that has more at the bottom than at
the top, and then the seven numbers that say how it is weighed were moved until
the table above was as good as it gets (Nelder and Mead's method, from three
places; the ends agree to a tenth of a dB).

* *Up*: at each of four places, 12 samples say what the sound is there, as well as
  can be up to 0.66 of half the rate. A level and a slope are exact.
* *Down*: 48 averages say what comes out. It is level to 0.64 of half the rate and
  27 times as strict about what would fold back under that. It makes up for
  what the averages take off the top, and for the eighth of a sample that they are
  late.
* The lateness is shared, 2.18 samples in the first and 1.82 in the second. Only
  the sum has to be a whole number.

A sound too quiet to be bent comes out within 0.24 dB up to 18 kHz and 1 dB at 20
(at 48 kHz), and within 2° of where four samples late should be up to 16 kHz. At
44.1 kHz read each of these a twelfth lower.

Judged at 44.1 kHz as well as at 48, the search ends at the same filters.

## Limits

* A single high tone at mild drive was cleaner before. At 44.1 kHz and a drive of 4,
  10 kHz leaves −62 to −66 dB where the all-pass filters left −69 to −101. What is
  left lies at 14 kHz and up, where the second filter begins to let go.
* The folder is the hardest, because it goes much further in a step than the others.
  Driven by 12, tones from 5 to 14 kHz leave −54 to −68 dB, where the all-pass
  filters left −66 to −87. On chords and drums, where it is what is right and wrong
  at every pitch that counts, it is 8 to 20 dB nearer than they were.
* What is clipped is not quite flat on top. A flat top needs overtones that do not
  fit, and without them a sample can be over the top of the clip. See below.
* It is not for a curve inside a loop (a filter with a drive in it, a delay that
  feeds back): four samples of lateness there change the pitch of the loop. There
  the average has to become part of the integrator (Holters), or the loop has to
  run at a higher rate.
* It is not for a curve with memory (a tape's hysteresis, a diode with its
  capacitor). There the straight line is the right one and a cubic is not better
  (Zheleznov and Bilbao).

## In the effects

**The saturator, with "Oversample" on.** All that folds back under 16 kHz of a sine
at half of full level, in dB against what comes out. Before, and now:

| | drive | 1 kHz | 2.5 | 5 | 7 | 10 | 14 | high chord, level | drums, level |
|---|---|---|---|---|---|---|---|---|---|
| `tanh`, 48 kHz | 12 | −145, −142 | −108, −81 | −87, −83 | −65, −80 | −49, −81 | −35, −65 | −47, −60 | −24, −33 |
| clip, 48 kHz | 12 | −96, −119 | −74, −80 | −59, −80 | −54, −78 | −54, −77 | −34, −65 | −46, −60 | −24, −33 |
| `tanh`, 48 kHz | 4 | −149, −146 | −146, −124 | −122, −102 | −117, −92 | −107, −92 | −78, −76 | −56, −62 | −33, −41 |
| `tanh`, 44.1 kHz | 12 | −140, −103 | −108, −93 | −79, −79 | −56, −74 | −43, −60 | −35, −60 | −44, −59 | −24, −33 |
| `tanh`, 96 kHz | 12 | −154, −149 | −146, −141 | −115, −107 | −108, −100 | −88, −89 | −67, −94 | −72, −73 | −28, −38 |

Over all five curves, both drives and all three rates the worst was −34 dB and is
−53. It costs between a quarter and a seventh of what it did: 35 to 57 ns for a
sample of both sides, which was 143 to 351 (AVX2; the block alone is 14 to 24
there, and 19 to 37 with SSE2). For two of the curves the clean way is now cheaper
than the other, which asks the system's `tanh` for one sample at a time.

Being late unevenly also spoiled "Only above", because what is left alone went
round the filters on time. With nothing bent at all, 300 there made the sound 1 dB
louder about 1 kHz, and 1,000 made it 2 dB louder about 1.6 kHz and 2 dB softer at
7.5. Now both parts add up to what came in.

**The transient shaper's clip, with "Oversample" on.** It is a choice, and off
unless it is asked for, because it gives up two things that the clip as it comes
has: that is on time, and nothing gets over its top. A song that leans on it to
stay under a level has to go on staying there. False tones and whole error, a sine
pushed over the top by so much, as it comes and clean:

| over by | 5 kHz | 7 kHz | 10 kHz | high chord, whole | drums, whole |
|---|---|---|---|---|---|
| 3 dB | −40 → −100 | −35 → −100 | −36 → −103 | −67 → −75 | −40 → −46 |
| 6 dB | −34 → −101 | −27 → −90 | −27 → −89 | −59 → −69 | −34 → −39 |
| 12 dB | −22 → −85 | −15 → −78 | −16 → −81 | −47 → −60 | −27 → −32 |

As it comes, its samples stop at the top of the clip. Clean, they do not quite: on
the drum loop pushed 3, 6 and 12 dB over they come 1.1, 1.9 and 4.2 dB above it.
*Between* the samples the sound goes over the top either way, and further as it
comes: by 2.6, 4.0 and 5.5 dB, and clean by 1.8, 2.5 and 4.7. Cutting off what is
over would bring the false tones back (−45 at 5 kHz, 3 dB over). What must not go
over a level, and be clean as well, needs the limiter.

It costs about 25 ns for a sample of both sides, where the shaper without it costs
45 and the clip as it comes 2 to 5.

It is late whether or not the clip is on, because one parameter has to say how late
an effect is, and turning the clip on and off should not make it anew.

## Where else

Not done, with what is to be expected:

* `analog/fx/drive.rs` at Good. Four times the rate through long filters, an
  average in double precision, one sample at a time: 160 ns for a sample of both
  sides, and 30 samples late, which nobody is told. The tape at Good is a plain
  `tanh` and could go `Through` as it is, four samples late, for 24 of those
  nanoseconds. The valve needs its two-sided curve; its grid moves over a fiftieth
  of a second, so once a sample is enough for that. The diode's capacitor can
  follow at the song's rate. The transistor's curve needs a logarithm. The tests
  there ask for 60 dB, and the table above says that this would be reached but
  not by much: it is a trade of cleanliness for time and cost, not a gain in all
  three.
* `synth/filter.rs` and the wavetable filters, whose drives are inside a voice and
  work on eight voices at once and not on eight samples. The filters and the
  averages are the same numbers; the loop is another.
* `effects/common.rs`: `Soft` works out `tanh`'s average in double precision, with
  an exponential and a logarithm a sample. `Tanh`'s here is the same to 1 part in
  100,000 without either. It is inside loops, where nothing may be later, so it
  would be cheaper and not cleaner.
* `analog/osc/folder.rs` is a sine and could use `Sine`; it has hard sync to deal
  with as well, and is clean enough.
* `effects/limiter/between.rs` and `strings/finer.rs` do much the same already.

A new effect that wants a curve needs a `Curve` (two short functions) and, if it is
driven off its middle, `Leaning`. A curve that is not here and has no safe average
is best given as one that has: `x/√(1+x²)`, leaning or with another size on each
side, costs the least of all.

## Sources

* J. Parker, V. Zavalishin, E. Le Bivic, "Reducing the aliasing of nonlinear
  waveshaping using continuous-time convolution", DAFx 2016: the average.
* S. Bilbao, F. Esqueda, J. Parker, V. Välimäki, "Antiderivative antialiasing for
  memoryless nonlinearities", IEEE Signal Processing Letters 24, 2017: higher orders.
* M. Holters, "Antiderivative antialiasing for stateful systems", DAFx 2019 and
  Applied Sciences 10, 2020: the average inside a loop, without its lateness.
* D. Albertini, A. Bernardini, A. Sarti, "Antiderivative antialiasing in nonlinear
  wave digital filters", DAFx 2020.
* P. La Pastina, S. D'Angelo, L. Gabrielli, "Arbitrary-order IIR antiderivative
  antialiasing", DAFx 2021.
* V. Zheleznov, S. Bilbao, "Interpolation filters for antiderivative
  antialiasing", DAFx 2024: a cubic in place of the straight line.
* F. Esqueda, S. Bilbao, V. Välimäki, "Aliasing reduction in clipped signals", IEEE
  Transactions on Signal Processing 64, 2016; F. Esqueda, V. Välimäki, S. Bilbao,
  "Rounding corners with BLAMP", DAFx 2016.
* J. Kahles, F. Esqueda, V. Välimäki, "Oversampling for nonlinear waveshaping:
  choosing the right filters", JAES 67, 2019.
* M. Vicanek, "Alias suppression in digital distortion", 2023: the droop undone.
* A. Carson, V. Välimäki, A. Wright, S. Bilbao, "Resampling filter design for multirate
  neural audio effect processing", arXiv 2501.18470, 2025: half-band filters of both
  kinds one after the other, for eight times the rate.
* H. W. Bode, *Network Analysis and Feedback Amplifier Design*, 1945.

Those from DAFx, from the JAES and from the IEEE were read as abstracts only (a search
of arXiv found none of them), and what is said of them here is no more than that.
Nothing is taken from anybody's program.
