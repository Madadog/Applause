# Many waves at once

What makes the wavetable synth's oscillators quick, what was tried, and what is left.
Measured on an Intel server at 2.1 GHz with AVX2, 48 kHz, blocks of 256, everything held.

## What was found

* **Reading the table was a third of the work of a stack of copies, and only half of
  that was arithmetic.** With eight strands abreast every sample asks for sixteen
  pointers (two frames for each), and turns eight rows on their side twice. Then the
  copies are added up for each note, for which all is turned back again.
* **Closures over eight numbers.** One that the compiler leaves by itself is compiled
  without AVX2, so that every operation in it is a call. `parts::wide` says so already;
  it is easy to do all the same. The first try at what follows was 20 to 30 % *slower*
  than what it replaced for that alone. Write loops. `perf report` shows it at once: look
  for `_mm256_mul_ps`, or `Drain … wrap_mut`, as functions of their own.
* **Looking things up number by number.** Which note and which copy a strand is took two
  divisions for each, and each of a dozen numbers was gathered by a pass of its own.

## What is done

* **A wave that is only heard goes strand after strand** (`wavetable/alone.rs`), eight
  *samples* abreast. Its two frames are found once a tick, nothing is turned back, and a
  group with one strand in it costs one. The phase is a whole number, so where it is
  after `t` samples can be said without going there. The same to the bit.
* **Two frames are mixed before they are turned on their side** (`Eight::between`), so
  that there is one turn and not two. The same to the bit. The FM synth has it as well.
* **What a filter is asked and what it keeps is turned eight by eight**, not number by
  number. The same to the bit. That was more than the clean filters themselves.
* **A shape of 0.667 is a saw**, if it is only heard. It is where the knob begins, and was
  read as a saw less a thousandth of another. This is the one thing that is not the
  same: what is missing is 60 dB down.

## What it comes to

µs for a block of 256, before and now, eight notes unless it says otherwise:

| | before | now |
|---|---|---|
| one table | 48 | 43 |
| one table, one note | 28 | 17 |
| one table, five copies | 143 | 94 |
| a saw, five copies | 141 | 93 |
| three tables, two filters | 176 | 151 |
| the same, one note | 122 | 86 |
| the same, seven copies of each | 556 | 481 |
| the same, sixteen copies of each | 1,010 | 869 |

With SSE2 all the sounds together take a tenth less than before.

## What was left

* **The clean filters by increments**, which wait 20 cycles for themselves and not 32.
  The loop is a tenth of a voice with one clean filter in it, and what comes out would no
  longer be the same to the bit.
* **A partial from the two before it** (Chebyshev) in the harmonics module: four sums for
  each and not ten, but for a low note the mistakes grow to about −77 dB (reckoned, not
  measured).
* **Multiplying and adding in one step.** Every path is to come to the same bits, and SSE2
  has no such step.
* **A shape or a position that is moving** still goes sample by sample, eight strands
  abreast, whenever it is not between the same two frames all through the tick. So does
  whatever is warped or pushed.
