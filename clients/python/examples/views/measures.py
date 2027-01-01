#!/usr/bin/env python3
"""Measures: what a view can draw of a signal besides its samples.

- layers, several pictures in one view;
- loudness as the ear has it, over a take and over a bus;
- the peak a signal has between its samples.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/views/measures.py
"""

# %%
import math
import sys
import time
from array import array

from clausters import Buffer, Session, Synth, SynthDef, data
from clausters.defs import control, out, sine
from clausters.gui import panel, scope, slider, spectrogram, view, waveform

# %% [markdown]
# ## Layers
# A view of a signal is a list of pictures, the first at the back: each with how much
# it shows, and whether it is read on the axis or fills the box. One layer has the
# axis, and the ruler is its own, so a list where two ask for it is refused and the
# view keeps what it had.

# %%
session = Session.live().activate()
session.gui()

RATE = 16_000
sweep = array("f", (
    (0.9 if i < 2 * RATE else 0.25) * math.sin(4000.0 * (math.exp(i / RATE / 2.0) - 1.0))
    for i in range(4 * RATE)))
take = Buffer.from_samples(sweep, 1)
shown = {"spectrogram": 1.0, "peak": 0.7, "rms": 0.5}


def layers() -> list[dict]:
    """The pictures, back to front, with the axis to the one at the back."""
    return [{"draw": name, "alpha": alpha, "visible": alpha > 0.0,
             "y": "axis" if name == "spectrogram" else "box"} for name, alpha in shown.items()]


stacked = view(
    spectrogram(buffer=take.bufnum, sample_rate=RATE, name="stack", layers=layers(),
                window_size=512, freq_scale="linear", weight=1.0),
    panel(*(slider(name=name, label=name, value=alpha) for name, alpha in shown.items()),
          layout="row", h=56.0),
    title="Layers", w=800, h=420, layout="col").open()


def fade(name: str, alpha: float) -> None:
    """One picture, more or less of it."""
    shown[name] = alpha
    stacked["stack"].set(layers=layers())


stacked["spectrogram"].on_event(lambda alpha: fade("spectrogram", alpha))
stacked["peak"].on_event(lambda alpha: fade("peak", alpha))
stacked["rms"].on_event(lambda alpha: fade("rms", alpha))
stacked["peak"].set(value=0.4)
fade("peak", 0.4)
stacked["stack"].set(layers=["spectrogram", "peak"])

# %% [markdown]
# ## Loudness
# The same tone at two levels, and the curve of how loud it is, in LUFS: over the last
# 400 ms with ``momentary``, over three seconds with ``short``. ``loudness_stats``
# writes the numbers of the take, or of the selection. A scope draws the same measure
# of what sounds now.

# %%
SLOW = 8_000
quiet, loud = (10 ** (db / 20) for db in (-30.0, -17.0))
steps = array("f", (
    (quiet if i < 3 * SLOW else loud) * math.sin(2 * math.pi * 1000.0 * i / SLOW)
    for i in range(6 * SLOW)))
tone = Buffer.from_samples(steps, 1)
breath = sine(control("freq", 440.0)) * (sine(0.5) * 0.1 + 0.12)
SynthDef("measures_breath", out(0, [breath, breath])).send()
session.server.sync()

loudness = view(
    waveform(buffer=tone.bufnum, sample_rate=SLOW, measure="peak momentary",
             overlay=True, loudness_stats=True, label="a take"),
    scope(0, channels=2, measure="peak momentary", window_ms=80.0, overlay=True, label="a bus"),
    title="Loudness", w=800, h=420, layout="col").open()
breathing = Synth("measures_breath")
time.sleep(2.0)
breathing.free()

# %% [markdown]
# ## Between the samples
# A tone at a quarter of the sample rate can have all its samples at full scale and its
# crests past it, where what plays it clips. With ``signal`` among its measures, and close
# enough to see the samples, the view draws the curve through them and marks where it
# goes over; `data.true_peak` is the
# number.

# %%
over = array("f", (1.0 if i // 2 % 2 == 0 else -1.0 for i in range(240)))
clean = array("f", (value * 0.5 for value in over))


def decibels(value: float) -> float:
    """A level from 0 to 1, in decibels."""
    return round(20 * math.log10(value), 2)


for name, samples in (("over", over), ("clean", clean)):
    print(name, decibels(data.channel_stats(samples, 1, 0)[0]),
          decibels(data.true_peak(samples, 1, 0)))
crests = view(
    waveform(data=over, name="over", measure="peak signal", label="at full scale"),
    waveform(data=clean, name="clean", measure="peak signal", label="6 dB under it"),
    title="Between the samples", w=800, h=360, layout="col").open()
crests["over"].set(view_start=100.0, view_len=24.0)
crests["clean"].set(view_start=100.0, view_len=24.0)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    crests.wait()
    session.close()
else:
    print("up - close the windows, or session.close() to end")
