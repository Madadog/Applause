"""**Where the numbers in `specs.rs` came from.**

    python3 drum_fit.py crash crash bloom 100
    python3 drum_fit.py snare snare snare 70 "Blonde_Bop,Fluid Jazz"

Takes an object by its name in `specs::NAMED`, the piece it is meant to be, a
set of its numbers to move and for how many rounds, and (if said) the only kits
to hold it up against. It moves those numbers until the hit is as near as it
can get to *all* of the recordings at once, six parts to the mean distance and
four to the nearest three, with a little taken off for a ragged curve. What
comes out is a list of `key=value` that the example `drum_fit` understands.

The search is a separable CMA-ES: two dozen guesses a round around a middle
that moves towards the better half of them. A round of a cymbal takes about a
second on twelve cores. Run `drum_score.py gather` first, and
`cargo build -p applause-dsp --example drum_fit`.
"""

import multiprocessing
import os
import struct
import subprocess
import sys

os.environ["OMP_NUM_THREADS"] = os.environ["OPENBLAS_NUM_THREADS"] = "1"

import numpy as np

from drum_score import SHARE, TARGET, Hit, apart, nearest, recordings

VOICE = os.path.join(TARGET, "debug", "examples", "drum_fit")


def row(name, n):
    return [f"{name}.{i}" for i in range(n)]


def moved(keys, how):
    return [(k, how) for k in keys]


# How a number is moved: "db" by three at a time, "time" by a quarter, "pitch"
# by a semitone, and the rest by (step, least, most).
NOISE = (
    moved(row("slap.level", 8), "db")
    + moved(row("slap.secs", 8), "time")
    + [("slap.rise", "time"), ("slap.tail", (0.05, 0, 0.5))]
)
MODES = NOISE + moved(row("ring", 9), "db") + moved(row("secs", 9), "time")
PLATE = MODES + [
    ("uneven", (1, 0, 9)),
    ("ragged", (0.15, 0, 1.2)),
    ("lean", (0.1, 0.15, 1)),
    ("low", (30, 240, 420)),
]
SKIN = MODES + [
    ("hz", "pitch"),
    ("bend", (0.05, 0, 0.8)),
    ("bendtime", "time"),
    ("contact", "time"),
    ("strike", (0.08, 0, 0.9)),
    ("under", (0.08, 1.02, 2.2)),
    ("undershare", (0.1, 0, 1)),
    ("ragged", (0.1, 0, 0.8)),
    ("uneven", (0.5, 0, 6)),
]
SETS = dict(
    noise=NOISE,
    stick=MODES + [("uneven", (1, 0, 9)), ("ragged", (0.15, 0, 1.2))],
    bar=MODES
    + [("hz", "pitch"), ("uneven", (1, 0, 9)), ("ragged", (0.1, 0, 0.8)), ("contact", "time")],
    plate=PLATE,
    bloom=PLATE + moved(row("bloom", 9), "db") + moved(row("open", 3), "time"),
    skin=SKIN,
    snare=SKIN
    + moved(row("wires.level", 8), "db")
    + moved(row("wires.secs", 8), "time")
    + [("wires.rise", "time"), ("wires.tail", (0.05, 0, 0.5)), ("chatter", (0.1, 0, 0.9))],
)


def numbers(spec):
    """What the spec has now."""
    out = subprocess.run([VOICE, "--list", spec], capture_output=True, text=True, check=True)
    return {k: float(v) for k, v in (w.split("=") for w in out.stdout.split())}


def at(keys, start, z):
    """The numbers `z` steps from where they started."""
    out = {}
    for (key, how), was, step in zip(keys, start, z):
        if how == "db":
            out[key] = float(np.clip(was + 3 * step, -75, 8))
        elif how == "time":
            most = 1e5 if key == "contact" else 1.2 if key == "open.2" else 9.0 if key.startswith("secs") else 2.5
            out[key] = float(np.clip(was * np.exp(0.25 * step), 5e-4, most))
        elif how == "pitch":
            out[key] = float(was * np.exp(0.06 * step))
        else:
            size, least, most = how
            out[key] = float(np.clip(was + size * step, least, most))
    return out


def roughness(values):
    """How far the curves are from being drawn with one stroke, in dB."""
    total = 0.0
    for name, n in [("ring", 9), ("bloom", 9), ("secs", 9), ("slap.level", 8), ("slap.secs", 8),
                    ("wires.level", 8), ("wires.secs", 8)]:  # fmt: skip
        y = np.array([values.get(k, 0.0) for k in row(name, n)])
        y = 20 * np.log10(np.maximum(y, 1e-4)) if "secs" in name else np.maximum(y, -60)
        total += np.abs(np.diff(y, 2)).mean()
    return total


_voice = None


def played(words):
    global _voice
    if _voice is None:
        _voice = subprocess.Popen([VOICE], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    _voice.stdin.write((words + "\n").encode())
    _voice.stdin.flush()
    n = struct.unpack("<I", _voice.stdout.read(4))[0]
    return np.frombuffer(_voice.stdout.read(n), "<f4").reshape(-1, 2).T


def cost(job):
    spec, piece, only, secs, values = job
    words = " ".join(f"{k}={v:.5g}" for k, v in values.items())
    real = [h for kit, h in recordings(piece) if not only or kit in only]
    total = 0.0
    for dice in (1, 2):
        hit = Hit(played(f"spec={spec} for={secs} hit={dice} {words}"))
        each = np.array([apart(hit, b) @ SHARE for b in real])
        total += 0.6 * each.mean() + 0.4 * nearest(each)
    return total / 2 + 0.025 * roughness(values)


def search(ask, keys, start, rounds, pool):
    n, dice = len(keys), np.random.default_rng(0)
    guesses, best_half = 24, 12
    share = np.log(best_half + 0.5) - np.log(np.arange(1, best_half + 1))
    share /= share.sum()
    heft = 1 / (share**2).sum()
    cs = (heft + 2) / (n + heft + 5)
    cc = 4 / (n + 4)
    c1 = 2 / ((n + 1.3) ** 2 + heft) * (n + 2) / 3
    cmu = min(1 - c1, 2 * (heft - 2 + 1 / heft) / ((n + 2) ** 2 + heft) * (n + 2) / 3)
    usual = np.sqrt(n) * (1 - 1 / (4 * n))
    middle, spread, size = np.zeros(n), np.ones(n), 0.6
    path, drift = np.zeros(n), np.zeros(n)
    best = (np.inf, middle)
    for i in range(rounds):
        x = middle + size * dice.standard_normal((guesses, n)) * np.sqrt(spread)
        worth = np.array(pool.map(cost, [(*ask, at(keys, start, z)) for z in x]))
        order = np.argsort(worth)
        if worth[order[0]] < best[0]:
            best = (worth[order[0]], x[order[0]])
        steps = (x[order[:best_half]] - middle) / size
        step = share @ steps
        middle = middle + size * step
        path = (1 - cs) * path + np.sqrt(cs * (2 - cs) * heft) * step / np.sqrt(spread)
        drift = (1 - cc) * drift + np.sqrt(cc * (2 - cc) * heft) * step
        spread = (1 - c1 - cmu) * spread + c1 * drift**2 + cmu * (share @ steps**2)
        size *= np.exp(cs / (1 + cs) * (np.linalg.norm(path) / usual - 1))
        if i % 20 == 0:
            print(f"# {i:4} {best[0]:.2f}", file=sys.stderr, flush=True)
    end = cost((*ask, at(keys, start, middle)))
    return at(keys, start, middle if end < best[0] + 0.03 else best[1])


if __name__ == "__main__":
    if len(sys.argv) < 5:
        sys.exit(__doc__)
    spec, piece, which, rounds = sys.argv[1:5]
    only = tuple(sys.argv[5].split(",")) if len(sys.argv) > 5 else ()
    recordings(piece)
    keys, now = SETS[which], numbers(spec)
    # What does not ring for long need not be listened to for long.
    secs = 2.2 if which in ("plate", "bloom", "bar") and "closed" not in spec else 1.2
    with multiprocessing.Pool() as pool:
        found = search((spec, piece, only, secs), keys, [now[k] for k, _ in keys], int(rounds), pool)
    print(" ".join(f"{k}={v:.4g}" for k, v in found.items()))
    print(f"# {cost((spec, piece, only, secs, now)):.2f} before, "
          f"{cost((spec, piece, only, secs, found)):.2f} after", file=sys.stderr)  # fmt: skip
