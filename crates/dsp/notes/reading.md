# Reading sound between its samples

A sampler, a chorus, a tape, a grain, a clip played faster: all of them ask what a
recorded sound was *between* two of its samples, and most of them ask at a speed
that is not one. This note says what can be done about it, what each way costs and
gives up, and which to use for what.

## In short

* **Reading has two jobs, and they need not be done in the same place.** One is to
  keep out what was never there (false tones). The other is not to dull what was. A
  short sum over the nearest samples cannot do both. But a sum that is dull *by the
  same everywhere* can be put right by one filter, once, for every reading there
  will ever be. Four samples are then as flat up to 18 kHz as sixteen are without,
  though they let through more that is false below that. It is what delays, choruses
  and grains want.
* **Where the sound is played faster, more samples have to be looked at**, and
  nothing gets round that cheaply. The sums themselves are cheap, though: eight
  samples more cost one or two nanoseconds. Most of what a reading cost was all the
  rest, which is finding out *where* to read. Drawn back to a sum of no samples, that was
  about 11 ns and is now about 5.5, and the saving pays for a sum twice as long.
* **How the sum is weighted matters as much as how long it is.** The usual sinc under
  a window is flat to a ten-thousandth of a decibel and stops too late. Weights fitted
  to a few hundredths do with 24 samples about what the usual ones need 32 for.

## How to read the numbers

* **Loss**: how much quieter a tone comes out than it went in, in dB, on average over
  all places between two samples.
* **False tones**: everything that comes out and was not there, against the tone, in
  dB. While a chorus moves slowly they lie close beside the tone. When a sound is played
  at another pitch they lie anywhere, as notes of their own.
* **Folds**: the loudest thing under 18 kHz that comes down from above what there is
  room for when a sound is played faster.
* All at 44.1 kHz, where it is hardest. At 48 kHz four samples leave 2 or 3 dB less that
  is false, and the longer sums up to 20 dB less at the top.
* **Cost**: nanoseconds a sample, both sides, reading sixteen at a time at or under the
  recording's own pitch, on one core of a cloud machine with AVX2; the least of many runs.

## What there was

Loss and false tones of a tone at:

| Read by | used by | 1 kHz | 5 kHz | 10 kHz | 15 kHz | 18 kHz |
|---|---|---|---|---|---|---|
| straight line | clips at another speed, files at another rate, `Resample`, the plain chorus and flanger | 0 / −62 | −0.4 / −34 | −1.5 / −22 | −3.4 / −14 | −5.1 / −11 |
| cubic through 4 (Catmull-Rom, Hermite) | SoundFonts, grains, glitch, the fuller chorus, delay when it sways, the synth's chorus | 0 / −90 | 0 / −46 | −0.4 / −27 | −1.6 / −15 | −3.1 / −11 |
| cubic through 4 (Lagrange) | rotary speaker, strings | 0 / −111 | 0 / −55 | −0.5 / −31 | −2.0 / −18 | −3.7 / −12 |
| sinc, 8 | sampler, Eco | 0 / −62 | 0 / −57 | 0 / −69 | −0.1 / −35 | −1.3 / −17 |
| sinc, 16 | sampler, Good | 0 / −79 | 0 / −84 | 0 / −77 | 0 / −80 | −0.2 / −31 |
| sinc, 32 | sampler, Best | 0 / −94 | 0 / −98 | 0 / −96 | 0 / −96 | 0 / −94 |
| sinc, 16 | tuning | 0 / −83 | 0 / −84 | 0 / −72 | 0 / −61 | −1.3 / −56 |

Played faster than recorded, the worst fold was −31 to −17 dB with Eco, −42 to −31 with
Good and −82 with Best. SoundFonts, clips and files had nothing against it at all: what
was too high came back at full loudness.

## The candidates

| Way | Loss, false tones at 5 / 10 / 15 / 18 kHz | Folds, an octave up | Cost | Memory | What it cannot do |
|---|---|---|---|---|---|
| Sinc under a Kaiser window, 16 / 32 | see above | −31 / −82 | 14.0 / 16.3 ns, the old way of finding the place | 16 / 33 kB a speed | stop soon enough: its length goes on being flat |
| **Fitted weights, 16** (Eco now) | under 0.15 dB, −90 / −85 / −69 / −48 | −48 | 8.2 ns | 16 kB a speed | go past 17.4 kHz |
| **Fitted weights, 24** (Good now) | under 0.03 dB, −110 / −102 / −89 / −100 | −81 | 9.5 ns | 25 kB a speed | go past 18.1 kHz |
| **Fitted weights, 32** (Best now, clips, SoundFonts) | under 0.01 dB, −103 / −104 / −113 / −96 | −96 | 10.9 ns | 33 kB a speed | go past 18.7 kHz |
| Soft weights with nothing put right, 4 | −1.1 / −4.5 / −11 / −16 dB, −53 / −47 / −38 / −36 | no help | as the cubic | none | be bright |
| **Soft weights over a lifted line, 4** (`parts::line`) | under 0.02 dB while it moves, −53 / −47 / −38 / −36 | no help | as the cubic, 18 ns; and 1 to 4 once for each sample written | none | read the last 8 samples |
| The same, 6 | under 0.06 dB, −78 / −72 / −69 / −68 | no help | about a third more | none | the same |
| The same, 8 | under 0.02 dB, about −100 | no help | as fitted 16 | none | the last 12 samples |
| Cubic B-spline over a lifted line | flat; −71 / −43 / −23 / −13 | no help | as the cubic | none | the top octave: it is the best there is only for what is low |
| Cubic Hermite: each sample kept with its slope, 2 read | up to −0.2 dB at 15 and −0.5 at 18; −72 / −48 / −34 / −27 | no help | four numbers a side, as `Line` | twice | the top: better than `Line` under 10 kHz, worse over it |
| Quintic Hermite: slope and bend kept as well, 2 read | under 0.06 dB; −87 / −72 / −56 / −44 | no help | six numbers a side | three times | as much as 6 lifted samples, which need no more memory |
| Two copies lifted differently, 2 samples of each, fitted | flat; −67 / −57 / −47 / −42 | no help | four numbers a side, and two liftings | twice | pay: 5 to 14 dB better than `Line` for twice the memory |
| Lifted at twice the rate, 4, cubic weights | flat; about −55 everywhere | no help | as `Line`, and a doubling | twice | be better than its weights: cubics stop at −55 there |
| Polynomial weights instead of a table | the same | the same | 8 samples: as 16 out of a table | none | pay, while the table fits in the nearest memory |
| Lifted copies at every half octave, 8 samples at any speed | under 0.1 dB, about −84 | about −84 | as Eco was | 3.4 times the sound, against twice | be worth the memory: 16 samples more cost less |
| Lifting the data for reading *faster* | | | | | anything: at twice the speed it needs as many samples as without |
| Integrated twice, four times (summed areas) | −0.4 / −1.5 / −3.4 / −5 dB; −0.7 / −3 / −7 / −10 | at 15 kHz −11; −23 | as the cubic | needs more than 32 bits | keep apart what is wanted and what is not: both fall together |
| All-pass, first order | none, and no false tones | – | least | none | be read at any speed but one: it remembers where it was; 0.2 samples off at 15 kHz |
| Two heads on whole samples, crossfaded | as the straight line | – | two readings | none | move without a comb while it fades |

Notes on those that lost:

* **Integrated reading** (Heckbert's repeated integration) is a fine way to blur a
  picture by any amount at one price. For sound it is a very gentle filter: at the
  frequency `v`, in parts of the rate, what folds onto it is only `(v / (1 − v))^N`
  under it for `N` integrations. Four of them give 23 dB at 15 kHz. It wants sound
  at twice the rate and more, and then it is dearer.
* **Lifting the data for reading faster** sounds as if it should work and does not.
  What is dulled is then a different part of the sound at each speed, so one lifting
  cannot be right for all. The other way about can: soft weights stretched by the
  speed are dull by the same in what comes *out*, so one filter after all the voices
  can put it right. It would halve the sums for a hundred voices. It needs every
  voice to be read that way, and either a delay of 8 samples or a filter that shifts
  the phase. Not built: see *What is not done*.
* **All-pass** is what a string or a comb with a fixed length wants, and nothing that
  moves does. Its lateness was worked out from its formula. It was not built, and what it does
  when it is moved was not measured.
* **Two heads** are only right for a jump.

Rows without a cost in nanoseconds were compared by their error alone, or timed only
roughly.

## What the user can choose

`parts::care::Care` is the one list of ways to read that a person sees: for the audio
clips of a project, for a clip by itself, in the sampler and in the SoundFont player.
Each has a few words beside it, and those have to agree with these figures, which
`tests/reading.rs` works out and holds them to. How loud a tone comes out and how loud
the loudest false one is beside it, in dB, read at 0.92 of its speed:

| | The words beside it | 1 kHz | 5 kHz | 10 kHz | 15 kHz | 18 kHz |
|---|---|---|---|---|---|---|
| **Vintage**: the last sample | gritty, like an early sampler | 0 / −33 | −0.2 / −18 | −0.7 / −12 | −1.7 / −8 | −2.5 / −6 |
| **Lo-fi**: a straight line | a little dirt, and a little dull | 0 / −66 | −0.4 / −36 | −1.5 / −23 | −3.4 / −15 | −5.1 / −12 |
| **Dull**: 8 soft weights | clean but soft on top; light work | −0.1 / −75 | −1.2 / −79 | −4.1 / −73 | −9.5 / −70 | −15.7 / −71 |
| **Eco**: 16, fitted | clean and bright; light work | 0 / −88 | 0.1 / −93 | 0.1 / −87 | 0 / −69 | −0.3 / −49 |
| **Good**: 24, fitted | cleaner; a little more work | 0 / −101 | 0 / −105 | 0 / −105 | 0 / −89 | 0 / −101 |
| **Best**: 32, fitted | the cleanest; the most work | 0 / −108 | 0 / −104 | 0 / −105 | 0 / −113 | 0 / −96 |

The loudest false tone that any of the five leaves at each speed, in dB, and what it takes
to read it, in nanoseconds a stereo sample:

| | 0.5 | 0.92 | 1.09 | 2 | 3.7 |
|---|---|---|---|---|---|
| Vintage | −5, 6.5 ns | −6, 6.9 | −6, 6.7 | 0, 6.7 | −1, 6.8 |
| Lo-fi | −12, 7.2 | −12, 7.1 | −13, 7.2 | −18, 7.2 | −28, 7.2 |
| Dull | −67, 7.1 | −70, 7.1 | −64, 8.3 | −68, 8.2 | −70, 10.5 |
| Eco | −48, 8.2 | −49, 8.2 | −72, 9.2 | −80, 10.5 | −91, 15.7 |
| Good | −89, 9.1 | −89, 9.2 | −95, 10.6 | −87, 13.8 | −104, 21.8 |
| Best | −96, 10.5 | −96, 10.5 | −105, 12.2 | −109, 15.6 | −103, 26.5 |

* **Read faster**, all but Vintage are as much longer as the speed says, so that what there is
  no room for is left out. What is dull is so by how high a tone comes *out*: an octave up,
  Dull has 5 kHz 4 dB down as it has 10 at its own speed. Vintage leaves nothing out, which is
  what it is for.
* **Dull is not Lo-fi done better, but the other half of it.** A straight line is dull and
  dirty at once. Dull is about as clean as Eco, and cleaner at the very top. Its weights are
  soft ones, `SOFT`, fitted so that what is false is at least 54 dB under what it is made
  of, and 8 samples are enough for that when nothing has to stay bright.
* **A recording at its own speed is a copy**, with every one of them. They are only asked for
  where there is something between two samples to find.
* The three that are bright are as loud as one another up to 15 kHz, to a tenth of a decibel.
  They differ in what is false at the top, which is 48, 89 and 96 dB down where each is worst.

What the numbers mean in a saved project or patch must stay: Eco is 0, Good 1, Best 2,
Vintage 3, Lo-fi 4 and Dull 5. The list is shown in another order, from the roughest to
the cleanest, which is nearly from the least work to the most.

## What to use when

| You have | Use |
|---|---|
| a recording, played at any pitch by a voice | `parts::read` with `MIDDLING`, or `LONG` if there are few; past an octave up, a copy at half the rate (`sampler::levels`) |
| a recording at one speed that is known beforehand, or a few places in it | `Care::Best.kernel(speed)` and `read_at` |
| a whole recording to be turned into another rate, off the audio thread | `applause_audio_file::rate::to_rate` |
| a delay whose time moves; a chorus; grains; a tape | `parts::line::Line`, or `Lift` and `weights` on a buffer of your own |
| the same, but with the pitch pushed far and few readers | the 6-sample version below |
| a flanger that closes to nothing | `Line` down to 9 samples and something else below |
| a comb or a string whose length stands still | an all-pass, or a fitted filter; not this |
| a delay on whole samples | nothing: copy it |

A line that is fed back loses its top a little each time round. For twenty times round,
moving, that is:

| | 5 kHz | 10 kHz | 15 kHz | 18 kHz |
|---|---|---|---|---|
| straight line | −7 dB | −29 | −61 | −81 |
| cubic | −0.5 | −7 | −29 | −48 |
| `Line` | 0 | −0.1 | −0.4 | −0.6 |

## Formulas

**How good can it be?** For soft weights over `W` samples, lifted, that are to be right up
to the frequency `v` (in parts of the rate, so 18 kHz at 44.1 kHz is 0.408), the false
tones are about

    −27.3 · W · √(1 − 2v)   dB

at the top of the band. This is the known limit for weights of a given length (they are
then close to a Kaiser–Bessel window, or to the "exponential of a semicircle"), and the
fits over 6 and 8 samples came close to it. So four samples more are worth 47 dB at 18 kHz of
44.1. It is what the *length* allows. Weights that are too simple get less: with cubics,
four samples stop at −40 dB at the usual rate, and at −55 at twice that, where the length alone
would allow −84.

**Fitted weights** (`parts::read`). Over `W` samples, `|t| < W/2`:

    φ(t) = h₀ + 2 Σ hₖ cos(2π k t / W)

`hₖ` is how much is let through of the frequency `k/W`. The ones well inside the band are
about 1 and the ones well outside are nothing, and the three or four in between are fitted
so that the worst of ripple and of false tones is as small as can be. The numbers are in the
source: 11, 15 and 20 of them for 16, 24 and 32 samples. Read `r` times as fast, `t`
becomes `t/r` and the sum is `r` times as long. Each row is then divided by its sum, so that
what is steady stays steady.

**Soft weights, 4 samples.** With `x = f − ½` between −½ and ½:

    near(x) = 0.435615846 − 0.215526288 x² + x (−0.355512469 + 0.194991988 x²)
    far(x)  = 0.064384154 + 0.215526288 x² + x (−0.217093143 − 0.046488205 x²)

The four count for `far(x), near(x), near(−x), far(−x)`. The lifting filter is symmetric, 17
long, from its middle out:

    3.5076526 −1.9317944 1.0447729 −0.5651042 0.2993179 −0.1509620 0.0697950 −0.0276681 0.0078167

**Soft weights, 6 samples.** Not in the source, since nothing uses them yet:

    1st(x) = 0.375851239 − 0.155207877 x² + 0.030710963 x⁴ + x (−0.206057256 + 0.093681839 x² − 0.018089041 x⁴)
    2nd(x) = 0.117827027 + 0.106616067 x² − 0.035400668 x⁴ + x (−0.217448975 + 0.030095891 x² + 0.005809693 x⁴)
    3rd(x) = 0.006321734 + 0.048591810 x² + 0.004689705 x⁴ + x (−0.028638815 − 0.037048290 x² + 0.011949147 x⁴)
    lift   = 10.228870 −7.751573 5.098708 −3.109677 1.771670 −0.929514 0.433958 −0.167199 0.042548, over 1.0067122

**Whole recordings** (`applause_audio_file::rate`): 64 samples of a sinc under a Kaiser window
with β = 9.5, times the speed if it is over 1, cut at half the lower rate.

**Where to read.** Count places in whole numbers of a sample's 2³²th. The next place is then
one addition from the last and not a chain of four. Add up four outputs' columns at a time,
turned on their side, rather than each output's eight by itself.

## The limits

* **The last bit of the top is given up.** The three fitted kernels are 1 to 3 dB down at 20
  kHz of 44.1 (0.9 with `LONG`), and nothing over 21 is worth the name. At its own pitch, on its
  samples, a recording is still copied bit for bit.
* **`Line` is not exact when it stands still.** On a whole sample it is up to 0.1 dB out up to
  15 kHz, and 0.2 at 18. Fed back, it has to lose a hundredth each time round.
* **`Line` does nothing about folding.** Read faster than one and a half, it needs a copy at half
  the rate, as the granular effect has.
* The 64-sample conversion keeps what is over the new rate 84 dB down where it folds to 20
  kHz, and further down below that.
* Speeds go to forty times (`Care::kernel`), sixteen for the sampler.

## Where it is used

`parts::read`: the sampler, SoundFonts, clips at another speed. `applause_audio_file::rate`: files at
another rate, packed songs, and the pitch of a clip that is stretched at `Best`, for which there
is time; with the other choices that is read by `parts::read` too. `parts::line`: the granular effect, and the synth's
chorus, which is Section Chorus too.

A file at another rate than the session is always turned into the session's by
`applause_audio_file::rate`, whatever is chosen. It is done once, before anything plays, so there
is nothing to save. And the choice would then be heard on every clip of a project opened at
another rate, also on the ones that are played as they were recorded.

What a voice or an effect costs altogether, in nanoseconds a sample, before and after:

| | before | after |
|---|---|---|
| sampler, at or under its pitch: Eco, Good, Best | 18, 20, 23 | 14, 15, 16 |
| sampler, over an octave up: Eco, Good, Best | 22, 24, 29 | 18, 21, 23 |
| sampler, Good, going up, without AVX2 | 25 | 26 |
| SoundFont voice: down, under an octave up, over an octave up | 47, 47, 47 | 58, 67, 86 |
| granular: one grain, sixty | 44, 470 | 53, 484 |
| the synth, one note with its chorus full | 55 | 58 |
| Section Chorus, a stereo sample | 34 | 39 |
| a stereo clip at another speed: slower, an octave up, two | 6, 6, 6 | 12, 17, 28 |

A second of one channel from 44.1 to 48 kHz takes 0.9 ms, where a straight line took 0.45 and
the long sinc that packed songs had took 2.

A SoundFont voice is dearer because the cubic had nothing against folding, and keeping out what
folds takes 32 samples and up to 128. A note of many harmonics an octave up had what lay
between them 22 dB under it, and now 93.

## What a voice costs besides reading

After all that, reading was no longer most of what a voice cost. Nanoseconds a sample, on
another and quicker machine than the figures above (`what_a_voice_costs` in
`tests/soundfont_realtime.rs`, and 32 stereo notes of the sampler), before and after:

| | before | after |
|---|---|---|
| SoundFont voice, as it comes | 17.9 | 10.1 |
| without the player's filter; with it at 24 dB | 14.1; 19.5 | 8.4; 11.4 |
| an octave up; two | 21.8; 30.5 | 13.9; 21.5 |
| sampler, Best, no filter | 12.6 | 12.6 |
| sampler, Best, with a filter of 24 dB | 23.9 | 18.7 |

What helped, the most first:

* **One thing at a time over sixteen samples**, and not everything for one sample and then
  the next. Reading was so already; four envelopes, two filters and a gain were not.
* **Envelopes without a chain.** Falling by the same part each sample is
  `level × [by, by², … by⁸]`, eight at once. Only the few samples in which one stage
  becomes another go step by step. The three envelopes that are only looked at once in
  sixteen samples are not worked out in between at all.
* **Working nothing out again that has not moved**: the pitch, both filters' coefficients
  and the gain are kept with what they came from, and the LFOs' shapes are left out where
  nothing asks for them. That was a tangent, three powers and two sines every sixteen samples.
* **A shorter way round a filter.** What the next sample waits for is the way from a
  state to the same state. Solved for the states, `a' = (2h − 1)a + 2gh(x − b)` and
  `b' = b + 2gh·a + 2g²h(x − b)` with `h = 1/(1 + g(g + k))`, that is three operations
  and not eight. The low is then `(b + b')/2` and the band `(a + a')/2`. `b` is added last, and
  not multiplied by something just under 1, so that low cutoffs stay where they are put.
* **The divisions first**, all sixteen, then the sound; and in the sampler both sides of
  both sections of a 24 dB filter in the four lanes of one register, the second section a
  sample behind the first.

What did not:

* **A filter that stands still, worked out eight samples ahead** (what comes out as a sum over
  the eight that go in and the two states): no quicker than the short way round, and it needs
  200 bytes a filter and whole blocks of sixteen. The processor already has the next stage
  under way while it waits for this one.
* **A table that has the slope from each row to the next**, which saves a subtraction in eight
  of a reading's sums: the same bits, a tenth of a nanosecond less with some lengths, up to
  one more with `LONG`. The table is twice as big and falls out of the nearest memory.
* **Room on the stack that is cleared for every sixteen samples**: the 2.5 kB that a SoundFont
  voice lays its source out in took 1.5 ns a sample to clear. It is cleared once a block.

What a SoundFont plays is what it was to within rounding, about 85 dB under it for whole
passages from a General MIDI bank, most of it from vibrato and envelopes on the pitch, whose
last bits add up to a slightly different place. With *Vintage* that now and then picks the
neighbouring sample.

## What is not done

These read as they did. What each would gain is taken from the tables above, not measured in
its place.

| Place | Reads by | With | Would gain |
|---|---|---|---|
| the fuller chorus, up to eight readings, fed back | cubic | `Line` | 1.6 dB at 15 kHz, and more each time round; false tones 23 dB lower there. Its flanger goes nearer than 9 samples and would have to stay |
| delay, when its time sways | cubic | `Line` | the same; twenty times round, 7 dB at 10 kHz |
| the plain chorus and flanger | straight line | `Line` | 3.4 dB at 15 kHz: another sound, and songs are held to this one. A matter of taste |
| glitch | cubic, and an average of up to 8 when fast | the granular effect's tape | the top, and what folds back when it is fast |
| smear in the granular effect, while its size moves | straight line | `Line` | the top while it moves |
| rotary speaker | cubic | `Line` | 2 dB at 15 kHz |
| tape and tuning | sinc, 16 | `MIDDLING` | 1.3 dB at 18 kHz, and false tones 28 dB lower at 15, for eight samples more |
| a looper's lap fitted to its length | straight line | `Care::Best.kernel` | 3.4 dB at 15 kHz |
| the analogue effects' lines, tapes and buckets | straight line, cubic | | nothing: how dull they are is part of what they are |
| the singing voices' grains | cubic | `parts::read` | little: there is not much up there |

Soft weights stretched by the speed, with one lifting after all the voices, would halve the
sums for a hundred voices at once. It was reckoned and not built.

## Sources

* L. R. Rabiner, B. Gold, C. A. McGonegal, "An approach to the approximation problem for
  nonrecursive digital filters", 1970: a filter given by a few of its frequencies.
* P. Thévenaz, T. Blu, M. Unser, ["Interpolation revisited"](https://bigwww.epfl.ch/publications/thevenaz0002.html),
  2000, and T. Blu, P. Thévenaz, M. Unser, ["MOMS: maximal-order interpolation of minimal
  support"](https://bigwww.epfl.ch/publications/blu0101.html), 2001: parting the two jobs.
* O. Niemitalo, "Polynomial interpolators for high-quality resampling of oversampled audio",
  2001: the same for sound at a higher rate. (Named from memory: the paper itself was not read.)
* A. Barnett, J. Magland, L. af Klinteberg, ["A parallel non-uniform fast Fourier transform
  library based on an 'exponential of semicircle' kernel"](https://arxiv.org/abs/1808.06736), 2019, and
  A. Barnett, ["Aliasing error of the exp(β√(1−z²)) kernel"](https://arxiv.org/abs/2001.09405), 2020: how good a kernel of a
  given length can be.
* ["Digital resampling using Farrow structures"](https://arxiv.org/abs/2503.09782), 2025: each sample kept with
  its slope from a long filter, and read by Hermite's polynomials. The figures in the
  table were worked out here, with slopes from 16 samples.
* J. O. Smith, ["Digital audio resampling"](https://ccrma.stanford.edu/~jos/resample/resample.pdf): the sinc, the window and the table.
* P. S. Heckbert, "Filtering by repeated integration", 1986.
* D. K. Wise, R. Bristow-Johnson, ["Performance of low-order polynomial interpolators in the
  presence of oversampled input"](https://www.aes.org/e-lib/browse.cfm?elib=8151), 1999.
