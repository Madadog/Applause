# Reverbs that do what the others could not

## The question

There were a Freeverb, a network of eight lines (Room, Hall, Plate), Dattorro's
plate, springs, and a convolution. What do the newer ideas about networks of delays,
their matrices, and models of a room's energy add to those? Each idea was built,
run beside what there was, and measured. Two were left out and three went in.

## How it was measured

A click, three seconds of decay, nothing damped, size 70 % and *Sway* 40 % where
not said otherwise, 48 kHz.

* **Colour**: how uneven the spectrum of the tail is, from 1 to 4 s, 200 Hz to
  6 kHz, with the decay taken out: the spread of its level in dB. Noise has 5.6.
  More is a tail with pitches of its own.
* **Dense after**: when the echoes are as many as in noise (Abel and Huang's
  measure passes 0.9).
* **Width of a note**: a note held for two seconds, and the range that holds 90 %
  of what is left of it afterwards.

| | colour, still | colour, swaying | dense after | 220 Hz | 3.5 kHz |
|---|---|---|---|---|---|
| Hall | 17.7 | 6.1 | 88 ms | 16 cents | 21 cents |
| Smooth | 11.6 | 7.8 | 55 ms | 8 cents | 1 cent |
| Smooth, *Sway* 100 % | | 6.4 | 55 ms | 32 cents | 3 cents |

## What went in

**Smooth: turn the matrix, not the lines.** The usual way to hide a network's
pitches is to let its lines get longer and shorter. That bends whatever is in them, and a line
read between two samples loses some of its top each time round: a Hall told to ring
for 3.0 s rang for 2.8. Here pairs of lines are turned into one another by an angle that
goes slowly to and fro, just before the Hadamard matrix. That neither loses nor
gains whatever the angle is, so 3.0 s is 3.0 s, frozen or not. It spreads a note by so many *Hertz*,
whatever its pitch, where a line that moves spreads it by so many *cents*: high notes gain
most. For the lowest the angles have to go slowly, so they take about four to eight
seconds there and back. Three times as fast was
smoother (6.7 and not 7.8), but wider than the Hall at 220 Hz (40 cents).

**Two rooms: a matrix in blocks.** Eight lines that ring briefly, eight that ring
long, and one angle that turns the one eight into the other: Das and Abel's grouped
networks, and one step of the Hadamard matrix with its angle left free (Coppola). The
decay has a knee, as in a hall with a side chapel. What is drawn comes from the energy
alone: two numbers, what each loses and what goes through the door, a second. It says
what is heard to within about 5 dB.

**Box: a matrix from energy.** Acoustic radiance transfer works a room out as light
is worked out, by how much of what each wall sees every other wall fills. That says how loud, not which
way up, and a network needs both. Others search for a lossless matrix near the one they want.
In a box none has to be searched for:

* a wall that scatters is the reflection 2vvᵀ − 1, where the squares of v are its form factors;
* a mirror is a reflection as well: it swaps the walls that face each other;
* those two look alike from a third wall, so the mirror leaves v alone, and the one
  can be *turned* into the other about v. Every angle in between is lossless.

That angle is *Rough*, and wandering, it is *Sway*. A wall costs nine multiplications and
not twenty-five. The first six echoes are exact.

A box of bare walls is sparse, and is meant to be. A large one with rough walls was
too: 360 ms before it was dense, at 26 m. Real roughness spreads an echo in time as well, so
the more rough the walls the more of what goes in is smeared first. Then it is 65 ms.

## What was left out

**A matrix that scatters in time** (Schlecht and Habets's velvet matrices): a
second Hadamard matrix behind short delays inside the loop. With nothing in front of the
network it halves the wait until it is dense, 330 to 180 ms. But four steps of the same thing in
front of it, outside the loop, come to 38 ms, and with those there it made no difference:
colour 13.9 without and 13.2 to 14.3 with, 38 ms either way. It would have cost
sixteen more delays.

**Velvet noise** (dark, interleaved) for a decay of any shape: gated, reversed, swelling. The
Convolution Reverb has those already, without latency.

**Matrices found by gradient descent** (Dal Santo and others) were read about and not
tried. They are fitted to one set of lengths, and here *Size* changes the lengths.

## Where it stops

* Small ones that are told to ring for seconds have a colour, as a small room of bare
  concrete has: 16.9 for a Box 3 m across and 16.0 for the first of the two rooms with the door
  shut, both at 3 s. More *Sway* helps.
* In the Box the way from a wall to the ear is counted before the wall and not after it. The
  first echoes are right; those after them are right on average.
* Nobody has listened to any of this yet. It is all measured.

## Read

* Das and Abel, *Grouped feedback delay networks for modeling of coupled spaces*;
  Das, Schlecht, De Sena, *Grouped feedback delay networks with frequency-dependent coupling*.
* Schlecht and Habets, *Scattering in feedback delay networks* (arXiv 1912.08888);
  *Time-varying feedback matrices in feedback delay networks*.
* Coppola, *Fast parametric matrices for lossless feedback delay networks* (DAFx26).
* De Sena, Hacıhabiboğlu, Cvetković, Smith, *Efficient synthesis of room acoustics via
  scattering delay networks* (arXiv 1502.05751).
* *Room acoustic rendering networks with control of scattering and early reflections*
  (arXiv 2312.14658); *MoD-ART* (arXiv 2412.04534): radiance transfer.
* Fagerström, Schlecht, Välimäki, *Non-exponential reverberation modeling using dark velvet
  noise* (arXiv 2403.20090). Dal Santo and others (arXiv 2402.11216).
