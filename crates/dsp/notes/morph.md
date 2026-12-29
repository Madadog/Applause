# From echoes to a reverb, on one knob

The Delay's *Morph*. The question was what lies between a delay and a reverb, other
than some of each.

## What it does

An echo that comes round gives up a part of itself: what stays is the cosine and what
goes is the sine of the same angle, so together they are all there was. What goes ends
up in the network of the reverb's *Smooth* mode (`reverb/pair.rs`), and nothing comes
back from there, so neither can make the other grow. From 35 % on what is played goes
into the tail straight away as well, and at 100 % nowhere else.

Before that the echoes blur. Four all-passes a side are inside the loop, so that each
echo is more smeared than the one before it.

## Two things that made it work

**An echo's middle does not move.** An all-pass spreads a click over time, but the
middle of its energy comes out as late as its delay is long, *whatever its coefficient*.
So the line is read as much earlier as the four are long, and the echoes stay on the beat
and widen to both sides of it. At nothing the four are plain delays and the whole is the
delay it was, so they can be put in without a sound: they are filled from what is in the
line.

**The tail rings as long as the echoes do.** Echoes that keep `g` every `t` seconds are
60 dB down after `-3t / log g`. The network is told that, for the bottom, the middle and the
top, with what the cuts take. A click's energy in echoes is `1 / (1 - g²)`, and the tail
is made as loud as that. So *time* and *feedback* mean the same all the way: how big, and how long.

Measured with a click, 48 kHz, stereo:

| time, feedback | Morph | loudness | 60 dB down after |
|---|---|---|---|
| 0.3 s, 70 % | 0 | 5.93 dB | 5.7 s |
| | 40 % | 5.95 dB | 5.9 s |
| | 75 % | 5.95 dB | 5.8 s |
| | 100 % | 5.94 dB | 5.8 s |
| 1 s, 40 % | 0 | 3.77 dB | 6.9 s |
| | 100 % | 3.79 dB | 7.6 s |

What comes from the formula is 5.8 and 7.5 s; echoes that far apart go down in steps,
which is why their own number is off.

## What was not done

* **Fading from a Delay into a Reverb.** Half way there are two effects, and no echo is
  any softer.
* **One network whose lines go from all alike to all different.** Half way the lines are neither
  the length of a beat nor of a room, so the echoes come off the beat, and a line that
  changes its length bends what is in it.
* **Reading one line at two places, near and far.** The two add up where they agree, and a
  high feedback runs away.

## Where it stops

* Past about 25 % an echo has no front any more: a click is 7 dB lower at its highest there, and
  17 dB at 40 %, as loud as before but spread over some 200 ms.
* With a feedback of nothing the tail is a burst of some 100 ms.
* In ping-pong the echoes still begin on the left. The tail is in the middle.
* *Drive* is in the echoes and in what goes into the tail, but not in the tail each time
  round, so a driven tail does not go on getting dirtier.
* When the time is changed a tail that is sounding slides to its new size, as it does with the
  reverb's *Size*.
* 0.8 % of a core more once it is off nothing, and nothing at all while it is at nothing.
* Nobody has listened to it yet. It is all measured.
