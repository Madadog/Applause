# Making a recording longer without changing its pitch

And shorter; and, which is the same thing turned round, another pitch without another
length. This note says what is lost on the way by each of the ways there are, what that
was measured to be, and what [`parts::stretch`](../src/parts/stretch/mod.rs) does about it.

## In short

* **There are four things that can go wrong, and what cures one makes the next worse.** A
  hit is heard twice or washed out; a chord warbles; a voice goes hollow; a noise begins
  to ring. The usual ways each get one or two of them right.
* **An offline stretch may look at all of the recording first**, and the usual ways do not
  use it. Once the hits are known, a window can stand exactly on each of them and no other
  reach over it: the hit is then *copied*, not mended. What sounds before a hit can be
  turned so that it arrives there at the right angle. And how long the windows should
  be, which is what the usual ways leave to a setting, can be read off the sound.
* **Whether a sound is one voice can be asked in one line**: is there one shift in time that
  explains the angles of all of its partials? As far as there is, all of them are
  shifted by it. That is what keeps a voice from going hollow, and a chord is not
  touched by it.

**What came of it:** at every ratio from 0.5 to 3 `Spectral` is nearer to the right answer than `Wsola` and than each of the
usual ways, in hits, chords, stereo and loudness, and about level with `Wsola` in voices. The one thing a usual way does as well
is to keep partials steady. In stereo it takes a fourth to a seventh
of the time `Wsola` does, in mono a third to nearly a half, and less than that since: see
[A second round](#a-second-round). At a ratio of one it is a copy to the bit.

## How to read the numbers

Fourteen sounds were made of which it is known what they are at any length: sines, three
kinds of chord, a voice with vibrato, a glide, plucked strings, drums, noise, speech-like
pulses, hats over a pad, kicks over a bass, a wide stereo pair and a mix. So there is a
right answer to compare with. All at 48 kHz. Everything below is the mean over the
sounds it applies to.

* **Off**: how far the spectrum is from the right one, in dB, over all moments and bands,
  seen sharply in time (512 samples), in between (2048) and sharply in pitch (8192).
  Two of the *right* answers with other noise in them are 1.7 / 1.3 / 1.3 apart, so that
  is as good as it can be.
* **Level**: how far a third of an octave is off, on average and at the worst, in dB.
* **Hits**: how much less a hit rises than it should, on average and at the worst, in dB;
  and how many of them come more than 3 ms late.
* **Swell**: how much more every band goes up and down, 1.5 to 15 times a second, in parts of
  a hundred.
* **Partials**: how much a partial that should be steady goes up and down, in dB.
* **Voice**: how much less the pulses of a voice stand out than they should, in parts of a
  hundred. This is the hollow sound.
* **Stereo**: how far the difference in level between the sides is off, in dB, and their
  likeness, in parts of a hundred.
* **Ringing**: how much more uneven the spectrum of noise has become than noise's own, in dB.

## The candidates

A quarter longer (1.25), which is what a change of tempo might ask for:

| Way | Off | Level | Hits | Swell | Partials | Voice | Stereo | Ringing |
|---|---|---|---|---|---|---|---|---|
| *the right answer, twice* | 1.7 / 1.3 / 1.3 | 0.2, 0.9 | 0, 1; 1 % | 0.3 | 0.8 | 0 | 0.5, 7 | 0 |
| `Wsola`, each side alone | 4.3 / 4.6 / 7.7 | 2.3, 8.3 | 16, 25; 78 % | 4.8 | 5.3 | −3 | 1.7, 70 | 0 |
| phase vocoder, plain | 4.2 / 3.8 / 3.9 | 2.4, 4.8 | 19, 26; 88 % | 4.8 | 1.7 | −57 | 2.4, 77 | 0.3 |
| … one angle for each peak | 2.9 / 2.3 / 3.5 | 0.6, 3.2 | 10, 18; 53 % | 3.2 | 2.4 | −30 | 1.2, 93 | 0.2 |
| … angles from the loudest outwards (PGHI) | 3.0 / 2.2 / 2.7 | 0.4, 1.6 | 4, 9; 11 % | 3.2 | 1.2 | −50 | 1.0, 94 | 0.3 |
| tones and hits parted by median filters | 3.4 / 2.6 / 3.4 | 1.5, 3.7 | 5, 14; 10 % | 2.5 | 1.0 | −45 | 1.1, 59 | 0.4 |
| **`Spectral`** | 2.9 / 1.9 / 1.9 | 0.3, 1.2 | 0.0, 2.1; 3% | 0.9 | 1.2 | −5 | 0.9, 13 | 0.1 |

And `Wsola`, the best of the usual ways (PGHI) and `Spectral` at the other ratios:

| Ratio | Way | Off | Level | Hits | Swell | Partials | Voice | Stereo | Ringing |
|---|---|---|---|---|---|---|---|---|---|
| 0.5 | `Wsola` | 5.8 / 7.3 / 8.7 | 5.3, 13.5 | 6.8, 10.7; 66% | 7.3 | 6.1 | −8 | 2.8, 74 | 0.1 |
| 0.5 | PGHI | 3.5 / 2.6 / 3.2 | 1.3, 3.9 | 7.9, 12.6; 32% | 2.9 | 1.1 | −49 | 1.0, 92 | 0.0 |
| 0.5 | **`Spectral`** | 3.0 / 2.2 / 2.3 | 0.7, 2.5 | −0.6, 1.8; 0% | 2.1 | 1.7 | −8 | 0.9, 12 | 0.1 |
| 0.8 | `Wsola` | 4.4 / 4.9 / 7.8 | 3.1, 9.9 | 5.9, 15.5; 62% | 3.4 | 6.0 | −4 | 1.9, 68 | 0.1 |
| 0.8 | PGHI | 3.1 / 2.1 / 2.6 | 0.7, 2.6 | 5.4, 11.0; 12% | 1.7 | 1.1 | −53 | 1.0, 83 | 0.1 |
| 0.8 | **`Spectral`** | 2.9 / 1.9 / 1.9 | 0.4, 2.0 | −0.1, 1.8; 1% | 0.9 | 1.2 | −3 | 1.0, 13 | 0.1 |
| 0.95 | `Wsola` | 6.0 / 5.5 / 9.0 | 3.3, 9.7 | 2.6, 8.4; 6% | 2.6 | 5.1 | −1 | 3.3, 40 | 0.3 |
| 0.95 | PGHI | 2.9 / 1.8 / 2.3 | 0.4, 1.8 | 3.5, 8.3; 10% | 1.6 | 1.1 | −43 | 0.9, 95 | 0.2 |
| 0.95 | **`Spectral`** | 2.5 / 1.6 / 1.6 | 0.2, 1.2 | 0.2, 2.2; 0% | 0.6 | 1.1 | −2 | 0.9, 13 | 0.1 |
| 1.05 | `Wsola` | 6.0 / 5.3 / 8.8 | 3.4, 10.7 | 6.6, 14.3; 17% | 2.7 | 5.1 | 2 | 3.0, 39 | 0.2 |
| 1.05 | PGHI | 2.9 / 1.9 / 2.4 | 0.4, 2.2 | 3.5, 7.6; 5% | 2.0 | 1.1 | −49 | 0.9, 92 | 0.2 |
| 1.05 | **`Spectral`** | 2.5 / 1.6 / 1.6 | 0.2, 1.0 | 0.1, 2.1; 1% | 0.7 | 1.1 | −3 | 0.9, 13 | 0.2 |
| 1.5 | `Wsola` | 4.0 / 4.5 / 7.9 | 2.1, 8.4 | 20.4, 29.6; 99% | 8.0 | 6.5 | −3 | 1.9, 70 | 0.1 |
| 1.5 | PGHI | 3.1 / 2.4 / 3.0 | 0.5, 1.7 | 6.6, 13.4; 16% | 4.3 | 1.3 | −52 | 1.2, 103 | 0.4 |
| 1.5 | **`Spectral`** | 2.9 / 1.9 / 2.2 | 0.2, 0.9 | 0.5, 3.1; 3% | 1.0 | 1.3 | −3 | 1.1, 15 | 0.2 |
| 2.0 | `Wsola` | 3.7 / 4.2 / 8.3 | 1.9, 9.2 | 21.8, 30.7; 99% | 7.8 | 6.0 | 0 | 1.9, 67 | 0.3 |
| 2.0 | PGHI | 3.4 / 2.7 / 4.0 | 0.8, 2.7 | 9.6, 16.0; 28% | 5.7 | 1.3 | −59 | 1.4, 102 | 0.7 |
| 2.0 | **`Spectral`** | 2.9 / 2.0 / 2.5 | 0.3, 1.4 | 0.4, 4.2; 3% | 1.0 | 1.2 | −4 | 1.2, 14 | 0.3 |
| 3.0 | `Wsola` | 3.6 / 4.1 / 9.0 | 1.6, 7.9 | 22.3, 31.5; 92% | 6.9 | 5.2 | 5 | 1.6, 71 | 0.4 |
| 3.0 | PGHI | 3.9 / 3.4 / 4.8 | 1.3, 3.0 | 13.5, 20.8; 64% | 7.8 | 1.7 | −64 | 1.5, 104 | 1.1 |
| 3.0 | **`Spectral`** | 3.1 / 2.1 / 2.8 | 0.3, 1.3 | 0.7, 4.7; 4% | 1.1 | 1.0 | −5 | 1.1, 16 | 0.6 |

Then with sounds nobody made for the purpose: eight recordings of the instruments here (drums through a
limiter, a sung line, an electric piano, a reverb…), eight seconds of each, stretched and stretched back, against what they
were. Two passes, so what is wrong is there twice. The mean over the eight:

| There and back by | Way | Off | Level | Hits | Stereo | Swell |
|---|---|---|---|---|---|---|
| 0.8 | `Wsola` | 5.7 / 6.8 / 8.3 | 3.5, 9.7 | 4.5, 14.3 | 1.0, 52 | 3.9 |
| 0.8 | PGHI | 2.5 / 1.4 / 2.1 | 0.5, 1.1 | 6.6, 16.5 | 0.2, 68 | 1.3 |
| 0.8 | **`Spectral`** | 1.9 / 1.1 / 1.5 | 0.3, 1.1 | 0.8, 4.0 | 0.1, 2 | 0.9 |
| 1.05 | `Wsola` | 6.8 / 5.4 / 5.7 | 3.0, 10.0 | 8.4, 26.8 | 0.6, 33 | 1.0 |
| 1.05 | PGHI | 2.2 / 1.1 / 1.8 | 0.4, 0.8 | 5.8, 15.8 | 0.2, 74 | 1.0 |
| 1.05 | **`Spectral`** | 1.1 / 0.6 / 0.8 | 0.1, 0.4 | 0.3, 2.1 | 0.1, 1 | 0.5 |
| 1.25 | `Wsola` | 5.0 / 5.2 / 6.5 | 2.8, 6.4 | 4.4, 14.0 | 1.0, 54 | 3.6 |
| 1.25 | PGHI | 2.2 / 1.2 / 1.8 | 0.5, 0.9 | 5.8, 14.7 | 0.2, 81 | 0.9 |
| 1.25 | **`Spectral`** | 1.7 / 0.9 / 1.2 | 0.3, 1.0 | 0.3, 2.4 | 0.1, 2 | 0.7 |
| 2.0 | `Wsola` | 4.5 / 5.5 / 7.2 | 3.7, 8.3 | 9.3, 20.9 | 1.0, 59 | 3.7 |
| 2.0 | PGHI | 2.5 / 1.5 / 2.0 | 1.2, 2.3 | 6.3, 15.9 | 0.2, 73 | 1.1 |
| 2.0 | **`Spectral`** | 2.0 / 1.3 / 1.7 | 0.5, 1.4 | 0.4, 2.2 | 0.2, 3 | 1.2 |

And the pitch moved and moved back, up to 14 kHz:

| Semitones | Way | Off | Level | Stereo |
|---|---|---|---|---|
| 2 up or down | `Wsola` | 5.8 / 5.5 / 6.7 | 3.0, 7.5 | 0.7, 45 |
| | **`Spectral`** | 1.4 / 0.7 / 1.0 | 0.2, 0.8 | 0.1, 1 |
| 7 up | `Wsola` | 5.0 / 6.3 / 7.4 | 3.9, 10.1 | 1.1, 55 |
| | **`Spectral`** | 1.8 / 1.1 / 1.4 | 0.3, 0.9 | 0.1, 2 |


What else was tried on the way to it, and lost:

* **Four bands, each with its own windows and hits.** 3 to 5 dB are missing where two bands
  meet, because the partials there are turned differently on either side. One window over the
  whole spectrum and one choice for all of it is better by every number.
* **Pulling every angle a little towards 0**, which is the old cure for the hollow sound. It
  helps voices some and takes the steadiness from chords.
* **Choosing where to read** so that little has to be turned (the idea of WSOLA, for the whole
  recording at once by dynamic programming). It made noise steadier and hits a little safer
  when shortening; it made chords and voices worse near a ratio of one, and with noise made
  afresh and windows cut cleanly at the hits there was nothing left for it to do.
* **Only the spectrum's sparseness for choosing windows.** Voices then get windows that are too
  long for their vibrato: −12 at 1.25 and −28 at 2.0 where it is −5 and −4 now.
* **More windows over one another.** A quarter, a sixth and an eighth of a window apart come out
  the same as a third by every number, and cost more.
* **Windows that become shorter near a hit**, as in the newest paper on it (Akaishi, Holighaus,
  Yatabe 2026), were read about and not run: a window that ends at the hit is the same idea
  taken to its end, and needs none of the phase work it needs.

## A second round

Four things were asked of it again: hits hardly louder than what they are played over, a kick that
begins between two pulses of a bass, voices that are moved in pitch, and time. The sounds the tables above
were made with were not kept. These are others of the same kinds, and they stay:
`cargo run --release -p applause-dsp --example stretch_measure`.

**Hits.** Of each sound: how many hits are missed, how many are more than 2 ms off, and how many are found that are none.

| | hits | missed | off | too many |
|---|---|---|---|---|
| kicks in a bass | 20 | 0 → 0 | 3 → 1 | 5 → 7 |
| brush over a pad | 16 | 0 → 0 | 10 → 0 | 0 → 1 |
| ghost notes over a pad | 16 | 13 → 5 | 0 → 0 | 1 → 1 |
| plucks that take 12 ms to begin | 16 | 9 → 5 | 6 → 6 | 0 → 3 |
| drums; hats over a pad; a mix | 72 | 0 → 0 | 2 → 0 | 10 → 10 |
| nothing struck: chord, voice, noise, tremolo | 0 | | | 8 → 11 |

What that is worth is how much of the climb at a hit is lost, in the bands it raises. For the ghost notes it is off by 1.2 → 1.0 dB
at 0.8, 1.8 → 0.7 at 1.25 and 4.6 → 1.5 at 2.0; for the brush at 2.0 by 2.0 → 1.3, for hats at 2.0 by 3.2 → 2.1. **For kicks in a bass
it is as it was**, within what one such sound differs from another (3.3 → 3.8 at 1.25, 5.9 → 5.6 at 2.0): they
are in the right place now, and it is the bass around them that is not quite as it should be. Taken over whole sounds, the
spectra are as near as before: within 0.1 dB seen through 2048 and 8192 samples, and up to 0.9 dB either way
through 512, where the angle of a single pulse decides.

* **What is little has to last.** From 1.7 dB on a rise is a hit if the part is still 1 dB louder on average over
  the next 16 ms. Noise goes up as much all the time and comes down again. With this alone the false ones are gone again that
  the lower threshold brings (86 → 33 in the sounds tried), but for one kind: a tremolo of six a second had 32 of them.
* **And it has to be more than is usual there**: three times what nine looks of ten do not come to, 0.4 s about it. That leaves
  the tremolo 3. By itself, without the first, it does little.
* **The place is where the sound stops doing what it did.** 32 weights foretell each sample from those before it, and three
  more from one turn ago; both are fitted to the 50 ms before. The climb is then looked for in what is left. A bass's own pulses are foretold,
  a kick's first is not. Hits are now found 0.46 ms early nearly every time (which is half a millisecond's mean
  looking ahead) where it was anything from 0.2 to 0.5, and up to 4.6 before a kick that begins softly.
* **Fewer partials for one voice**, from 5 to 9 or 3 to 5 where it is 8 to 14, so that a dull bass would be turned as one: nothing
  changes by any number.

**The throat.** How far a sung line, "ah" to "ee" with vibrato, is from the same sung higher or lower, in dB
through 2048 samples:

| from | −5 semitones | −3 | +3 | +5 | +7 |
|---|---|---|---|---|---|
| 90 Hz, `Spectral` | 7.3 | 4.9 | 4.2 | 7.6 | 9.6 |
| … **throat kept** | 1.2 | 1.0 | 0.9 | 1.3 | 1.3 |
| 140 Hz, `Spectral` | 7.5 | 5.1 | 4.8 | 8.3 | 10.5 |
| … **throat kept** | 1.8 | 1.7 | 1.3 | 1.7 | 1.6 |
| 220 Hz, `Spectral` | 8.2 | 5.8 | 4.7 | 7.8 | 9.8 |
| … **throat kept** | 2.2 | 2.2 | 2.0 | 2.5 | 2.5 |
| 330 Hz, `Spectral` | 8.2 | 6.0 | 5.2 | 8.8 | 11.0 |
| … **throat kept** | 5.1 | 4.0 | 3.1 | 4.1 | 3.8 |

The higher the voice, the fewer partials there are to see the throat by. The line over their tops is a "true envelope": smoothed, put
where it is higher, smoothed again. How fine it may be matters most. Half a turn, as the papers have it, with a Hamming window
left 4.7 dB on average (with the pitch moved by up to an octave), 0.8 of a turn with a window that ends at 0.6 leaves 2.7. More than six
rounds make it no better. In a chord of four pure notes there is no throat to see, and the line between them is
anyone's guess (one was 14 dB too loud): under 4 partials nothing is done, from 8 on all of it. Drums and noise come out as they
do without it, chords 0.5 to 3 dB louder. It is `Voice` for a clip, and `Spectral` is what it was.

**Time**, for a second of stereo, in milliseconds, on a machine about one and a half times as fast as that of the
table below, with four cores of which it takes three:

| | listening | 0.8 | 1.25 | 2.0 |
|---|---|---|---|---|
| before | 7.5 | 4.5 | 6.7 | 10.2 |
| now | 4.2 | 2.2 | 3.4 | 5.2 |
| … with the throat kept | 4.2 | 3.2 | 4.8 | 7.6 |

On one core the second part takes a quarter less, to the same bits: the sines of where windows part are only worked out where they
do, the transform's inner loop is all in one function, and peaks are found without guessing. Listening takes as long as before there,
since it does more. The rest is the cores. Windows are read side by side, turned one after the other, and laid down side by
side. It is the turning that has to wait for the one before, and it is half of what is left. What comes out is the same to
the bit on any number of cores. One is left free for the song, and under two seconds of sound no other is asked.

## How it goes

1. **Hits.** Look every 1.3 ms through 10.7 ms, in 22 bands. A band has risen by as much as it
   is louder than the loudest it has been for the last 4 to 32 ms. The mean of the rises over
   one of four parts of the spectrum (meeting at 350, 1600 and 6000 Hz), each band counting by
   the fourth root of its power, is a hit from 5 dB on, and from 1.7 dB if it lasts and is unusual there. The place is
   where the energy of half a millisecond, of what does not follow from the sound before, has made two fifths of its climb, on a log scale. All hits in the test sounds
   are found, 99 of a hundred to within a millisecond, most of them half a millisecond early.
2. **A map** of when what is heard: evenly from hit to hit, but 1:1 from 4 ms before each to
   20 ms after. The beginning is a hit too, since what has been cut to size mostly begins with one.
3. **A window for every tenth of a second**, 1024, 2048, 4096 or 8192. Two things are asked of
   each. How much room the sound takes up in it: the mean magnitude over the root of the mean
   square, by half octaves. And how much of the sound one angle for each peak does *not*
   explain when the window is read an eighth of its length later, which is exactly what will be
   asked of it. The least sum of both wins; going to the next size costs 0.02.
4. **Windows are laid down a third apart**, or closer where a cut has left little of them, one of them exactly
   on every hit. One that reaches over a hit is cut off there, unless it is read from where the hit is read from too.
5. **Angles.** `D = Σ Z · conj(X)` over the sides, times what the last window was turned by. `X` is
   the window, `Z` the recording at the *last* place and on by one step of the output. The angle
   of `D` at a peak is what all bins round it are turned by. Nothing is unwrapped and no
   frequency worked out. Where nothing is stretched, `Z` is `X`, and what comes out is a copy.
6. **One voice?** Transform `D/√|D|` below 7 kHz back. Its greatest value, over the sum of `√|D|`, is how
   much of the sound agrees on one shift: 0.8 to 1 for a voice, 0.3 to 0.5 for chords and for noise.
   From 0.5 to 0.9 `D` is drawn by degrees towards the angles of that shift. But for a few partials there
   is always some shift that nearly explains them, whatever they are, and drawing them to it makes them wander by
   5 cents. So it also takes many: from 8 to 14 of them that are no more than 30 dB under the loudest. A voice has 15 to 30.
7. **At a hit**, partials that are twice as loud after it as before are not turned at all, and the angle
   that leaves is spread back over 0.6 s, though not into a window that still has the hit before in
   it. Partials that go on through it go on. The first five milliseconds of a hit in silence are a copy
   to within a rounding (under −85 dB).
   **The end** is treated like a hit with which everything begins: so a recording cut in two and
   stretched by halves joins, and so does a loop with its own beginning.
8. **Noise** has magnitudes as uneven as Rayleigh's in every window: mean over root mean square is
   √(π/4) = 0.886. From 0.80 to 0.85 it is taken for noise by degrees. Where the length changes by
   more than 1.1 to 1.35, it is replaced by new noise (but not in the window on a hit), as loud as the old within ±200 Hz, on each side
   and in what they have in common.

   A window seen through a pinhole says nothing about it, so half octaves below 340 Hz are left
   alone.

Windows, and everything counted in samples, are for 48 kHz and go by powers of two with the rate.

## What it costs

Milliseconds of one core for a second of sound: ten seconds of a mix, the least of five, turn and turn about:

| | `Resample` | `Wsola` | `Spectral` | of which listening |
|---|---|---|---|---|
| stereo, 1.25 | 1.0 | 128 | 23 | 12 |
| stereo, 0.8 | 0.6 | 123 | 18 | 11 |
| stereo, 2.0 | 1.6 | 127 | 29 | 12 |
| stereo, up 3 semitones | 0.7 | 130 | 23 | 12 |
| mono, 1.25 | 0.5 | 63 | 22 | 11 |

So about three quarters of a minute of stereo in a second. One side costs as much as two: two go through one transform.

It is linear in the length, and nothing in it wants more memory than the recording, what comes out
and 0.6 s of spectra. `Heard` keeps what was found out, so that asking for another length (a clip's
edge being dragged) costs the second part only. It can be cut anywhere: each piece ends as it was
recorded, and so they join, though a sound that goes on through the cut is nudged there. At a hit is the
place where that is not heard.

## What to use when

| For | Use |
|---|---|
| Tape: pitch and length together | `Resample` |
| Anything that should sound like itself, longer or shorter | `Spectral` |
| A single dry voice, two or three times as long | `Spectral`; `Wsola` keeps the pulses slightly better (0 against −4) and everything else worse |
| The stutter and doubling of an old sampler, on purpose | `Wsola` |
| A project made with `Wsola` | what it was made with: its sound must not change |

`Spectral` was not better than `Wsola` by two numbers: a voice's pulses (they stand out by up to 4 parts of a
hundred less, at 2.0) and the ringing of noise (up to 0.2 dB more from 1.25 on). By all others it was, at every ratio from 0.5 to 3.

## Live

Nothing in it needs the future but two things: `bring`, which spreads what is left over at a hit back over the
half second before it, and the choice of windows. So there are two live forms.

* **A sampler whose loop follows the tempo.** The recording is in memory, so hits and windows are found when it
  is loaded, off the audio thread, and the windows are read as far ahead as they reach: **no latency**. The
  ratio may change from window to window, since each is turned from the last one and nothing else. Without
  `bring`, what goes on through a hit goes on by its own angle and what begins there begins as recorded; what is lost is
  the exact phase of what went on *and* got louder. The work comes in lumps of one window, up to 8192
  samples each 2730: it wants spreading over the blocks between.
* **A pitch shifter for what is played now.** The last window over a sample ends one window after it, so
  **the latency is one window**: 21 ms at 1024, 43 ms at 2048, at 48 kHz. A hit is known about 10 ms after it
  happens, half a look and the search for the exact place, which is within that.

Neither is built. What there is was made so that it can be: `Lens`, `Between`, `Regions` and `hits::find`
know nothing of the whole recording.

## What else the pieces are for

* **`Heard::hits`**: slicing a loop to pads, snapping a warp marker, quantising a recording; and where to cut
  one without a click. To the half millisecond.
* **The looper.** A lap that has to become another length joins with its own beginning, because the end
  is as recorded, and it is exactly as long as asked. `Wsola` needs the sound around the lap for that.
* **Holding a sound.** At forty times the length the spectrum of noise is as even as that of new noise (it varies by 0.40 dB
  where new noise does by 0.29), and nothing clicks.
* **A synth that plays a recording as partials.** `Regions` and `D` give every partial its place and its
  angle without a frequency being worked out.
* **"Is this one voice?"** (step 6) is a number between 0 and 1 for each window: a tuner may want to know it before it
  tunes, and a vocoder before it takes something for speech.
* **"Is this noise?"** (step 8) is one for each half octave: for a denoiser, or to leave breath alone.

## What it cannot do

* A hit under 1.7 dB over what was there is not seen as one, nor under 5 dB if it takes long to begin or is gone within
  16 ms. It is smeared over the window that happens to be there: soft strings.
* A kick over a loud bass, with nothing of a click in it, is not always seen (four of six
  were missed in the worst case tried).
* One window at a time for the whole spectrum. A bass under a hat is given a compromise. Four bands were worse.
* Two hits closer than 18 ms are one. A flam stays as wide as it was, which is mostly what is wanted.
* A voice keeps its throat when the pitch is shifted only if that is asked for (`Voice`), and above some 300 Hz only
  about half of it.
* Two strings a little apart beat, and the beating is slowed with everything else, as it is by every way in the table. In the
  right answer it goes on at its old speed, so such a chord is off by 3 to 4 dB at any ratio but those close to one.
* Something that is not a number in what goes in is one in what comes out too, for as long as a window reaches (a tenth
  of a second or two) and no longer.
* Nobody has listened to it. All of this is measured.

## Sources

Read for this: Moliner and others 2023, and Akaishi and others 2026. Looked through for its formulas and sizes: Průša and
Holighaus. The rest, those of the second round among them, were not opened, and are named for what is generally known of them.

* J. Laroche, M. Dolson, "Improved phase vocoder time-scale modification of audio", 1999: one angle for each peak.
* Z. Průša, N. Holighaus, "Phase Vocoder Done Right", 2017 (arXiv 2202.07382): the angles put together from the loudest bin
  outwards. The best of the usual ways here.
* W. Verhelst, S. Roelands, "Overlap-add methods for time-scaling of speech", 1993: WSOLA.
* A. Röbel, "A new approach to transient processing in the phase vocoder", 2003, and "A shape-invariant phase
  vocoder for speech transformation", 2010: partials that begin are not turned; a voice moves as one.
* T. Quatieri, R. McAulay, "Shape invariant time-scale and pitch modification of speech", 1992.
* J. Driedger, M. Müller, S. Ewert, "Improving time-scale modification of music signals using harmonic-percussive
  separation", 2014.
* D. Jones, T. Parks, "A high resolution data-adaptive time-frequency representation", 1990: the window in which the sound
  takes up the least room.
* E. Moliner, L. Fierro, A. Wright, M. Hämäläinen, V. Välimäki, "Noise Morphing for Audio Time Stretching", 2023 (arXiv
  2312.14586): noise made afresh.
* L. Fierro, V. Välimäki, "Enhanced Fuzzy Decomposition of Sound Into Sines, Transients, and Noise", 2022 (arXiv 2210.14041).
* J. Makhoul, "Linear prediction: a tutorial review", 1975: what follows from the sound before.
* S. Imai, Y. Abe, "Spectral envelope extraction by improved cepstral method", 1979, and A. Röbel, X. Rodet, "Efficient spectral
  envelope estimation and its application to pitch shifting and envelope preservation", 2005: the line over the partials.
* N. Akaishi, N. Holighaus, K. Yatabe, "SELEBI: Percussion-aware Time Stretching via Selective Magnitude Spectrogram Compression by
  Nonstationary Gabor Transform", 2026 (arXiv 2602.16421).

Ours, as far as we know: reading the window again an eighth later to see whether one angle for each peak will do, and
choosing windows by it; one move for a voice found from the same `D` the angles come from; the end treated as a hit.
