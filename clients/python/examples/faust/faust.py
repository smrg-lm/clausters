#!/usr/bin/env python3
"""Faust: the three ways to write a def in it.

A `FaustDef` is compiled by the server to machine code, and then is a def like
any other: its sliders are controls, and patterns play it. What changes is how
it is said:

- as **boxes**: whole processors, put in series and in parallel, with Faust's
  libraries among them;
- as **signals**: the arithmetic of each sample, in Python expressions, for a
  filter or an oscillator nobody has written;
- as **source**: Faust itself, which here reads a buffer of the server.

What this renders, **offline**, into ``clients/python/examples/out/``, is a take
of each. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/faust/faust.py
"""

# %%
import math
import pathlib

from clausters import Session, render
from clausters.defs import Buffer, FaustDef
from clausters.defs import boxes as box
from clausters.defs import signals as sig
from clausters.seq import pbind, pseq

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

SR = 48000.0


def bounce(name: str, what, *defs: FaustDef, tail: float = 0.0):
    """Render ``what`` with the defs it names, to ``out/<name>.wav``."""
    path = OUT / f"{name}.wav"
    stats = render(what, defs=defs, tail=tail, path=path)
    print(f"{path.name}: {stats.duration:.2f} s, peak {max(stats.peak):.3f}")


# %% [markdown]
# ## Boxes: processors, and the libraries
# `box.faust` takes any expression of Faust as a box, its libraries included, and
# calling a box feeds it. This voice is four of them: an oscillator, an envelope,
# a low pass and a reverb. `ins` and `outs` say how many signals go in and out,
# which Python cannot read from the source.
#
# The envelope starts by itself: `1-1'` is 1 on the first sample and 0 after. A
# note of a Faust def is freed at its end, so `legato` leaves it time for its
# reverb.

# %%
freq = box.hslider("freq", 440.0, 20.0, 4000.0, 0.1)
cutoff = box.hslider("cutoff", 900.0, 50.0, 8000.0, 1.0)
amp = box.hslider("amp", 0.2, 0.0, 1.0, 0.001)

struck = box.faust("en.ar(0.005, 0.7, 1-1')", outs=1)
tone = box.faust("os.sawtooth", ins=1, outs=1)(freq) * struck * amp
dry = box.faust("fi.lowpass", 3, ins=2, outs=1)(cutoff, tone)
wet = box.faust("re.stereo_freeverb", 0.8, 0.7, 0.55, 23, ins=2, outs=2)(dry, dry)
left, right = wet.outs()
soft = FaustDef.from_box("soft", box.par(dry + left * 0.15, dry + right * 0.15))

bounce("faust_boxes", pbind(
    instrument="soft",
    degree=pseq([0, 2, 4, 7, 9, 7, 4, 2]),
    cutoff=pseq([600.0, 1000.0, 1400.0, 1800.0, 2200.0, 2600.0, 3000.0, 3400.0]),
    dur=0.25, legato=8.0, amp=0.15,
), soft, tail=0.2)

# %% [markdown]
# ## Signals: each sample
# Here an operator is arithmetic over samples. `sig.rec` is a signal that hears
# itself one sample late, which is enough for a counter, for a phase and for a
# filter; `sig.delay1` is the sample before.
#
# This voice has no library in it: the time since it began, an envelope made from
# that time, a saw, and a resonant low pass whose cutoff the envelope opens. The
# filter is the usual second-order one, with its coefficients worked out from the
# cutoff at each sample, in `sig.sr()`, the rate of the server it runs on.

# %%
def lowpass(x, cutoff, q):
    """A resonant low pass of two poles, from its textbook formulas."""
    w0 = cutoff * (sig.TAU / sig.sr())
    alpha = sig.sin(w0) / (q * 2.0)
    a0 = 1.0 + alpha
    b1 = (1.0 - sig.cos(w0)) / a0
    a1 = -2.0 * sig.cos(w0) / a0
    a2 = (1.0 - alpha) / a0
    w = sig.rec(lambda past: x - (a1 * past + a2 * sig.delay1(past)))
    return b1 * (0.5 * w + sig.delay1(w) + 0.5 * sig.delay1(sig.delay1(w)))


age = sig.rec(lambda n: n + 1.0) / sig.sr()
decay = sig.hslider("decay", 0.5, 0.05, 4.0, 0.001)
fall = sig.max(0.0, 1.0 - age / decay)
envelope = sig.min(1.0, age / 0.003) * fall * fall
pitch = sig.hslider("freq", 220.0, 20.0, 4000.0, 0.01)
phase = sig.rec(lambda p: (p + pitch / sig.sr()) % 1.0)
opening = 300.0 + sig.hslider("bright", 4000.0, 0.0, 12000.0, 1.0) * envelope
level = envelope * sig.hslider("amp", 0.2, 0.0, 1.0, 0.001)
plucked = lowpass(phase * 2.0 - 1.0, opening, 5.0) * level
pluck = FaustDef.from_signals("pluck", plucked, plucked)

bounce("faust_signals", pbind(
    instrument="pluck",
    freq=pseq([220.0, 220.0, 330.0, 220.0, 440.0, 330.0, 293.66, 246.94]),
    bright=pseq([1000.0, 2000.0, 4000.0, 8000.0], repeats=2),
    decay=0.45, dur=0.25, legato=2.0, amp=0.15,
), pluck)

# %% [markdown]
# ## Source: Faust, and a buffer of the server
# A def can be the text of a Faust program. `soundfile` is Faust's way to read
# samples, and here its name is the **number of a buffer**: what it reads is what
# the buffer holds when a note starts. It gives the length, the rate and then a
# signal for each channel, for a part and a frame.
#
# The buffer is three notes written from here, and each note of the pattern plays
# them at a speed of its own.

# %%
NOTE = int(0.18 * SR)
motif = [0.6 * math.exp(-5.0 * i / NOTE) * math.sin(2.0 * math.pi * f * i / SR)
         for f in (440.0, 554.37, 659.26) for i in range(NOTE)]

session = Session.nrt().activate()
buffer = Buffer.from_samples(motif, 1, SR)
FaustDef.from_source("reader", f"""
speed = hslider("speed", 1.0, 0.25, 4.0, 0.001);
amp = hslider("amp", 0.3, 0.0, 1.0, 0.001);
file(frame) = (0, frame) : soundfile("{buffer.bufnum}", 1);
length = file(0) : (_, !, !);
position = (+(speed) ~ _) - speed;
process = (file(int(min(position, length - 1))) : (!, !, _)) * (position < length) * amp <: _, _;
""").send()
session.play(pbind(instrument="reader", speed=pseq([1.0, 1.5, 0.75, 2.0]), dur=0.75, amp=0.5))
take = session.render(tail=0.2, path=OUT / "faust_source.wav")
session.close()
print(f"faust_source.wav: {take.duration:.2f} s, peak {max(take.peak):.3f}")
