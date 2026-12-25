"""**How far the drum machine is from real drums**, in numbers.

    python3 drum_score.py gather            read the recordings on this machine
    python3 drum_score.py table 16,20       score two kits, a row to a piece
    python3 drum_score.py table 20 kick,ride
    python3 drum_score.py look 20 ride      band by band, where one is off

`gather` reads the kits Hydrogen, avldrums and FluidR3 install, where there are
any, and keeps what it found under `target/`. Nothing of them is in the
repository, and nothing here writes to them.

A row gives the mean distance to every recording of the piece, the distance to
the nearest three, and, beside them, the same two numbers for the recordings
against each other. That is what to aim at: being as far from the recordings as
they are from one another is as good as this can tell. It is a sign that
something is wrong when it is larger, and no proof of anything when it is not.

Needs numpy, scipy and ffmpeg, and the example `drum_render` built:
`cargo build -p applause-dsp --example drum_render`.
"""

import os
import pickle
import struct
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
from fractions import Fraction

import numpy as np

SR = 48_000
HERE = os.path.dirname(os.path.abspath(__file__))
TARGET = os.path.join(HERE, "..", "..", "..", "target")
CACHE = os.path.join(TARGET, "drum-recordings.pkl")
RENDER = os.path.join(TARGET, "debug", "examples", "drum_render")

HYDROGEN = "/usr/share/hydrogen/data/drumkits/"
AVL = os.path.expanduser("~/.lv2/avldrums.lv2/")
FLUID = "/usr/share/sounds/sf2/FluidR3_GM.sf2"

# The General MIDI note of a piece.
NOTE = dict(
    kick=36, stick=37, snare=38, rimshot=40, tomlow=41, tommid=47, tomhigh=50,
    hatclosed=42, hatpedal=44, hatopen=46, ride=51, bell=53, crash=49, splash=55,
    china=52, tambourine=54, cowbell=56, bongohi=60, bongolo=61, congamute=62,
    congahi=63, congalo=64, timbalehi=65, timbalelo=66, agogohi=67, agogolo=68,
    cabasa=69, maraca=70, clave=75, woodblock=76, trianglemute=80, triangle=81,
    shaker=82, clap=39,
)  # fmt: skip


# --- the recordings ----------------------------------------------------------


def decoded(path):
    raw = subprocess.run(
        ["ffmpeg", "-v", "error", "-i", path, "-f", "f32le", "-ac", "2", "-ar", str(SR), "-"],
        capture_output=True,
    ).stdout
    return np.frombuffer(raw, "<f4").reshape(-1, 2).T.copy()


def trimmed(x):
    """From a millisecond before it begins, or None if it never does."""
    m = np.abs(x).max(0)
    if not m.size or m.max() < 1e-4:
        return None
    return x[:, max(0, int(np.argmax(m > m.max() * 0.005)) - 48) :]


# Words in an instrument's name, the first that fit; None is not wanted.
WORDS = [
    ("choke|swish|flink|roll|hat free|hi hat free|tambourine pedal", None),
    ("rimshot|snarerim|rim shot", "rimshot"),
    ("sidestick|side stick|stick|rimclick|rim click", "stick"),
    ("semi|half", "hatopen"),
    ("pedal|foot", "hatpedal"),
    ("hat&open|hh&open", "hatopen"),
    ("hat|hh", "hatclosed"),
    ("bell&cow", "cowbell"),
    ("bell|cup", "bell"),
    ("splash", "splash"),
    ("china", "china"),
    ("crash", "crash"),
    ("ride", "ride"),
    ("floor|tom&low|low tom", "tomlow"),
    ("tom&high|tom&hi|tom 1|tom1", "tomhigh"),
    ("tom", "tommid"),
    ("kick|bass drum|bassdrum|bd", "kick"),
    ("snare|sd", "snare"),
    ("tambourine", "tambourine"),
    ("bongo&hi", "bongohi"),
    ("bongo", "bongolo"),
    ("maraca", "maraca"),
    ("clave", "clave"),
    ("block", "woodblock"),
    ("clap", "clap"),
    ("agogo&hi", "agogohi"),
    ("agogo", "agogolo"),
]


def piece_called(name):
    name = name.lower().replace("_", " ")
    for words, piece in WORDS:
        for way in words.split("|"):
            if all(w in name for w in way.split("&")):
                return piece
    return None


def hydrogen_kit(folder):
    """Every instrument of a Hydrogen kit, as `(piece, [soft .. hard])`."""
    root = ET.parse(os.path.join(folder, "drumkit.xml")).getroot()
    for e in root.iter():
        e.tag = e.tag.rsplit("}", 1)[-1]
    for inst in root.iter("instrument"):
        piece = piece_called(inst.findtext("name") or "")
        layers = []
        for layer in inst.iter("layer"):
            path = os.path.join(folder, layer.findtext("filename") or "")
            if os.path.isfile(path):
                layers.append((float(layer.findtext("min") or 0), path))
        if piece and layers:
            yield piece, [decoded(p) for _, p in sorted(layers)]


def font_zones(path, bank, program):
    """The samples of one SoundFont preset, as the few facts wanted here."""
    b = open(path, "rb").read()

    def chunks(at, end):
        while at + 8 <= end:
            n = struct.unpack("<I", b[at + 4 : at + 8])[0]
            yield b[at : at + 4], at + 8, n
            at += 8 + n + (n & 1)

    part = {}
    for name, at, n in chunks(12, len(b)):
        if name == b"LIST":
            part.update({c: (o, m) for c, o, m in chunks(at + 4, at + n)})

    def table(name, fmt):
        at, n = part[name]
        return list(struct.iter_unpack(fmt, b[at : at + n // struct.calcsize(fmt) * struct.calcsize(fmt)]))

    phdr, pbag, pgen = table(b"phdr", "<20sHHHIII"), table(b"pbag", "<HH"), table(b"pgen", "<HH")
    inst, ibag, igen = table(b"inst", "<20sH"), table(b"ibag", "<HH"), table(b"igen", "<HH")
    shdr = table(b"shdr", "<20sIIIIIBbHH")
    at, n = part[b"smpl"]
    sound = np.frombuffer(b, "<i2", n // 2, at)
    signed = lambda v: v - 65536 if v > 32767 else v
    for i, p in enumerate(phdr[:-1]):
        if (p[2], p[1]) != (bank, program):
            continue
        for bag in range(p[3], phdr[i + 1][3]):
            outer = dict(pgen[pbag[bag][0] : pbag[bag + 1][0]])
            if 41 not in outer:
                continue
            first, shared = True, {}
            for ib in range(inst[outer[41]][1], inst[outer[41] + 1][1]):
                g = dict(igen[ibag[ib][0] : ibag[ib + 1][0]])
                if 53 not in g:
                    shared = g if first else shared
                    first = False
                    continue
                first, g = False, {**shared, **g}
                s = shdr[g[53]]
                keys, force = g.get(43, 0x7F00), g.get(44, 0x7F00)
                root = g.get(58, 65535)
                yield dict(
                    low=max(keys & 255, outer.get(43, 0x7F00) & 255),
                    high=min(keys >> 8, outer.get(43, 0x7F00) >> 8),
                    force=(force & 255, force >> 8),
                    pan=signed(g.get(17, 0)),
                    quieter=signed(g.get(48, 0)) / 200 * 0.4,
                    root=s[6] if root > 127 else root,
                    tune=signed(g.get(51, 0)) + (signed(g.get(52, 0)) + s[7]) / 100,
                    scale=g.get(56, 100) / 100,
                    rate=s[5],
                    sound=sound[s[1] : s[2]],
                )


def font_kit(path, notes, bank, program):
    from scipy.signal import resample_poly

    zones = list(font_zones(path, bank, program))

    def played(z, key):
        up = (key - z["root"]) * z["scale"] + z["tune"]
        by = Fraction(SR / (z["rate"] * 2 ** (up / 12))).limit_denominator(480)
        x = z["sound"].astype(np.float32) / 32768 * 10 ** -z["quieter"]
        return resample_poly(x, by.numerator, by.denominator).astype(np.float32)

    for piece, key in notes.items():
        layers = {}
        for z in zones:
            if z["low"] <= key <= z["high"]:
                layers.setdefault(z["force"], []).append(z)
        hits = []
        for _, zs in sorted(layers.items()):
            left = next((z for z in zs if z["pan"] < 0), zs[0])
            right = next((z for z in zs if z["pan"] > 0), zs[0])
            a, b = played(left, key), played(right, key)
            n = min(len(a), len(b))
            hits.append(np.stack([a[:n], b[:n]]))
        if hits:
            yield piece, hits


def gather():
    found = {}

    def keep(kit, pieces):
        for piece, hits in pieces:
            hits = [h for h in map(trimmed, hits) if h is not None]
            if hits:
                found.setdefault(piece, []).append((kit, hits))

    for kit in ["GMRockKit", "The Black Pearl 1.0", "ForzeeStereo", "BJA_Pacific", "ColomboAcousticDrumkit",
                "Millo_MultiLayered2", "Millo_MultiLayered3", "Gimme A Hand 1.0"]:  # fmt: skip
        if os.path.isfile(HYDROGEN + kit + "/drumkit.xml"):
            keep(kit, hydrogen_kit(HYDROGEN + kit))
    avl = dict(kick=36, stick=37, snare=38, tomlow=41, tommid=45, hatclosed=42, hatpedal=44, hatopen=48,
               crash=49, ride=51, bell=53, tambourine=54, splash=55, cowbell=56)  # fmt: skip
    for font in ["Red_Zeppelin_4", "Blonde_Bop", "Blonde_Bop_HR"]:
        path = f"{AVL}{font}_LV2.sf2"
        if os.path.isfile(path):
            keep(font, font_kit(path, avl, 0, 0))
    if os.path.isfile(FLUID):
        keep("Fluid", font_kit(FLUID, {p: n for p, n in NOTE.items() if n != 40}, 128, 0))
        some = {p: NOTE[p] for p in ["kick", "snare", "tomlow", "tommid", "ride"]}
        for name, program in [("Power", 16), ("Jazz", 32), ("Brush", 40)]:
            keep("Fluid " + name, font_kit(FLUID, some, 128, program))
    os.makedirs(os.path.dirname(CACHE), exist_ok=True)
    pickle.dump(found, open(CACHE, "wb"))
    for piece in sorted(found):
        print(f"{piece:12} {', '.join(f'{k} ({len(h)})' for k, h in found[piece])}")


# --- the distance ------------------------------------------------------------


def ear(n, low, high):
    """The edges of `n` bands, each as wide as the next to an ear."""
    up = lambda hz: 21.4 * np.log10(1 + 0.00437 * hz)
    return (10 ** (np.linspace(up(low), up(high), n + 1) / 21.4) - 1) / 0.00437


def bank(edges, nfft):
    hz = np.fft.rfftfreq(nfft, 1 / SR)
    out = np.zeros((len(edges) - 1, len(hz)))
    for row, low, high in zip(out, edges, edges[1:]):
        inside = (hz >= low) & (hz < high)
        row[inside] = 1
        if not inside.any():  # narrower than a bin: a share of the nearest two
            at = (low + high) / 2 / SR * nfft
            i, share = int(at), (high - low) / SR * nfft
            row[i], row[i + 1] = (1 - at % 1) * share, at % 1 * share
    return out


LONG, SHORT, GRAIN = ear(40, 40, 19_500), ear(24, 60, 19_500), ear(20, 60, 19_000)
LONG_BANK, SHORT_BANK = bank(LONG, 2048), bank(SHORT, 512)
MIDDLE = np.sqrt(LONG[:-1] * LONG[1:])


def spectra(x, size, hop, nfft, count):
    window = np.hanning(size + 1)[:-1]
    x = np.concatenate([np.zeros(size // 2), x, np.zeros(size + hop * count)])
    at = np.arange(size)[None] + hop * np.arange(count)[:, None]
    return np.abs(np.fft.rfft(x[at] * window, nfft, axis=1)) ** 2 / np.sum(window**2)


class Hit:
    """What is kept of one hit: power by band and time, and how many lines of
    the spectrum each band's power is shared by, early and late."""

    def __init__(self, x, secs=2.0):
        middle = np.abs(x.sum(0)) if np.abs(x.sum(0)).max() > 0.1 * np.abs(x).max() else np.abs(x[0])
        x = x[:, max(0, int(np.argmax(middle > middle.max() * 0.0316)) - 24) :]
        x = x[:, : int((secs + 0.1) * SR)].astype(float)
        rows = int(secs * SR / 256)
        self.long = sum(spectra(c, 1024, 256, 2048, rows) for c in x) / 2 @ LONG_BANK.T
        self.first = sum(spectra(c, 256, 64, 512, 30) for c in x) / 2 @ SHORT_BANK.T
        weight = MIDDLE**2 / (MIDDLE**2 + 60**2) * (1 + 1.5 * MIDDLE**2 / (MIDDLE**2 + 1500**2))
        over = np.convolve((self.long * weight).sum(1), np.ones(9) / 9, "valid")
        self.loud = 10 * np.log10(over.max() + 1e-12)
        self.lines, self.level = [], []
        hz = np.fft.rfftfreq(32768, 1 / SR)
        for start, long, fade in [(0.0, 0.35, np.hanning(33600)[16800:]), (0.45, 0.7, np.hanning(33600))]:
            power = np.zeros(len(hz))
            for c in x:
                c = c[int(start * SR) :][: len(fade)]
                power += np.abs(np.fft.rfft(np.pad(c, (0, len(fade) - len(c))) * fade, 32768)) ** 2
            for low, high in zip(GRAIN, GRAIN[1:]):
                p = power[(hz >= low) & (hz < high)]
                self.lines.append(15 * np.log10((p.sum() + 1e-12) ** 2 / ((p**2).sum() + 1e-24) + 1))
                self.level.append(10 * np.log10(p.sum() + 1e-15))


def apart(a, b, floor=50.0):
    """Three distances in dB between two hits made equally loud: over the whole
    of them, over the first 40 ms, and in how tonal they are. What neither
    reaches within `floor` dB of the loudest is not counted, and what is louder
    counts for more."""

    def cells(p, q):
        p, q = (10 * np.log10(v + 1e-12) - h.loud for v, h in [(p, a), (q, b)])
        low = max(p.max(), q.max()) - floor
        p, q = np.maximum(p, low), np.maximum(q, low)
        weight = np.maximum(p, q) - low
        return (np.abs(p - q) * weight).sum() / max(1e-9, weight.sum())

    level = [np.array(h.level) - max(h.level) for h in (a, b)]
    weight = np.maximum(np.minimum(*level) + floor, 0)
    grain = (np.abs(np.array(a.lines) - b.lines) * weight).sum() / weight.sum()
    return np.array([cells(a.long, b.long), cells(a.first, b.first), grain])


SHARE = np.array([0.5, 0.3, 0.2])


def distance(a, b):
    return float(apart(a, b) @ SHARE)


def nearest(distances, n=3):
    return float(np.sort(distances)[:n].mean())


# --- the machine -------------------------------------------------------------


def rendered(lines):
    """`[(settings, hits, seconds)]` to stereo arrays."""
    with tempfile.TemporaryDirectory() as folder:
        script = "".join(
            f"out={folder}/{i} secs={secs} set={settings} hits={hits}\n"
            for i, (settings, hits, secs) in enumerate(lines)
        )
        subprocess.run([RENDER], input=script.encode(), check=True)
        return [np.fromfile(f"{folder}/{i}", "<f4").reshape(-1, 2).T for i in range(len(lines))]


_hits = {}


def recordings(piece):
    """The hardest hit of each kit."""
    if not _hits:
        if not os.path.isfile(CACHE):
            sys.exit("no recordings yet: run `drum_score.py gather` first")
        _hits.update(pickle.load(open(CACHE, "rb")))
    if piece in _hits and isinstance(_hits[piece][0][1], list):
        _hits[piece] = [(kit, Hit(hits[-1])) for kit, hits in _hits[piece]]
    return _hits.get(piece, [])


def one_hit(kit, piece):
    # No humanising: the same hit every time it is asked for.
    return f"0:{kit},9:0", f"0:{NOTE[piece]}:1.0", 2.2


def table(kits, pieces):
    played = iter(rendered([one_hit(kit, piece) for piece in pieces for kit in kits]))
    print(f"{'piece':12} {'recordings':>14} " + "".join(f"{'kit ' + k:>34}" for k in kits))
    print(f"{'':12} {'mean  near':>14} " + f"{'mean  near  [long attack grain]':>34}" * len(kits))
    for piece in pieces:
        real = recordings(piece)
        among = [[distance(a, b) for _, b in real if b is not a] for _, a in real]
        row = f"{piece:12} "
        if len(real) > 1:
            row += f"{np.mean(sum(among, [])):6.1f} {np.median([nearest(d) for d in among]):6.1f}  "
        else:
            row += f"{'-':>6} {'-':>6}  "
        for _ in kits:
            hit = Hit(next(played))
            each = np.array([apart(hit, b) for _, b in real]).reshape(-1, 3)
            if len(each):
                total, (long, first, grain) = each @ SHARE, each.mean(0)
                row += f"{total.mean():9.1f} {nearest(total):5.1f}  [{long:4.1f} {first:5.1f} {grain:5.1f}]"
        print(row)


def look(kit, piece):
    """The recordings' median, and how far over it the machine is."""
    hit = Hit(rendered([one_hit(kit, piece)])[0])
    real = [h for _, h in recordings(piece)]
    at = [0, 2, 5, 10, 20, 40, 80, 160, 300]
    level = lambda h: 10 * np.log10(h.long + 1e-12) - h.loud
    want = np.median([level(h) for h in real], 0)
    print(f"{'Hz':>7} " + "".join(f"{int(a * 256 / SR * 1000):>5} ms  " for a in at))
    for band in range(0, 40, 2):
        cells = [(want[a, band], level(hit)[a, band] - want[a, band]) for a in at]
        print(f"{MIDDLE[band]:7.0f} " + "".join(f"{w:5.0f}{max(min(d, 99), -99):+4.0f} " for w, d in cells))


if __name__ == "__main__":
    ask = sys.argv[1:] or ["help"]
    if ask[0] == "gather":
        gather()
    elif ask[0] == "table":
        chosen = ask[2].split(",") if len(ask) > 2 else [p for p in NOTE if recordings(p)]
        table(ask[1].split(","), chosen)
    elif ask[0] == "look":
        look(ask[1], ask[2])
    else:
        print(__doc__)
