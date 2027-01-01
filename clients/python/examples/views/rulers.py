#!/usr/bin/env python3
"""Rulers: the axes of a view, what they count in, and the views that share one.

- views linked by their time axis, which move and select as one;
- the unit of each axis, and a part of it;
- a tempo that changes, and the beats it makes of the seconds.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/views/rulers.py
"""

# %%
import sys

from clausters import Session, TempoMap, bar, beat_in_bar, render
from clausters.defs import sine
from clausters.gui import (
    bpf, choice, label, number, panel, spectrogram, table, timeruler, view, waveform)

# %% [markdown]
# ## One axis for several views
# Views with the same ``link`` have one time axis and one selection: what a hand does
# in one is seen in all, and is said once. A `timeruler` is an axis alone. Taken out
# of the group, a view keeps what it was showing; back in it, it takes the group's.

# %%
session = Session.live().activate()
session.gui()

SR = 48_000
take = render(sine(sine(0.5) * 220.0 + 660.0) * (sine(2.0) * 0.4 + 0.4), dur=8.0,
              sample_rate=SR, channels=1)
samples = take.samples
linked = view(
    timeruler(ruler="time", sample_rate=SR, link=1, h=20.0),
    waveform(name="wave", data=samples, sample_rate=SR, link=1, ruler="off"),
    spectrogram(name="bins", data=samples, sample_rate=SR, link=1, ruler="off"),
    title="One axis", w=800, h=400, layout="col").open()


def on_group(tag, *payload) -> None:
    """Where the group looks, or what is selected in it."""
    if tag in ("view", "selection"):
        print(tag, *(round(value) for value in payload[:2]))


linked["wave"].on_event(on_group)
linked["bins"].on_event(on_group)
linked["wave"].set(view_start=2.0 * SR, view_len=4.0 * SR)
linked["bins"].set(sel_start=3.0 * SR, sel_len=1.0 * SR)
linked["bins"].set(link=-1)
linked["wave"].set(view_len=1.0 * SR)
linked["bins"].set(link=1)

# %% [markdown]
# ## Units
# Time is counted in seconds, samples or beats, which need a ``tempo`` and the beats
# of a bar. The axis of a waveform is amplitude, decibels, bits or a percentage, and
# the one of a spectrogram has a scale. ``y_start`` and ``y_len`` are the part of it
# that is shown, from 0 to 1.

# %%
TIME = ["time", "samples", "beats"]
LEVEL = ["norm", "db", "bits", "percent"]
SCALE = ["log", "linear", "mel", "bark"]
TEMPO, BAR = 2.0, 4.0

units = view(
    panel(choice(TIME, name="time", label="time", index=2),
          choice(LEVEL, name="level", label="level", index=1),
          choice(SCALE, name="scale", label="frequency", index=2),
          layout="row", hug=True),
    waveform(name="wave", data=samples, sample_rate=SR, tempo=TEMPO, quant=BAR, bit_depth=16,
             ruler="beats", ruler_y="db"),
    spectrogram(name="bins", data=samples, sample_rate=SR, tempo=TEMPO, quant=BAR,
                ruler="beats", freq_scale="mel"),
    title="Units", w=800, h=480, layout="col").open()


def on_time(index) -> None:
    """Both views count in it."""
    for name in ("wave", "bins"):
        units[name].set(ruler=TIME[int(index)])


units["time"].on_event(on_time)
units["level"].on_event(lambda index: units["wave"].set(ruler_y=LEVEL[int(index)]))
units["scale"].on_event(lambda index: units["bins"].set(freq_scale=SCALE[int(index)]))
units["bins"].set(y_start=0.2, y_len=0.5)
print("beat 9.5 is in bar", bar(9.5, BAR) + 1, "on its beat", beat_in_bar(9.5, BAR) + 1)

# %% [markdown]
# ## A tempo that changes
# A `TempoMap` is where each beat falls. Given one, a ruler in beats draws them as far
# apart as they sound. The curve under it is the tempo, and moving a corner makes
# another map. The fields read and write the ruler named in `ruler`: its cursor, its
# tempo and its markers.

# %%
SECONDS = 60.0
RULER = 40


def tempo_of(corners: list[float], bpm: list[float]) -> TempoMap:
    """The map of a curve of tempos, its corners in seconds."""
    lengths = [b - a for a, b in zip(corners, corners[1:])]
    tempo = TempoMap(bpm[0] / 60.0)
    tempo.env(0.0, [value / 60.0 for value in bpm], lengths, ["lin"] * len(lengths), unit="seconds")
    return tempo


first = tempo_of([0.0, SECONDS], [30.0, 90.0])
print(f"{first.beats_at(SECONDS):.1f} beats, and the 9th at {first.secs_at(8.0):.2f} s")
curved = view(
    timeruler(id=RULER, name="beats", ruler="beats", link=2, sample_rate=SR, tempo=0.5,
              tempo_map=first, quant=1.0, markers=[(0.0, "start"), (24.0 * SR, "faster")]),
    bpf(name="tempo", points=[(0.0, 30.0, "lin"), (SECONDS * SR, 90.0, "lin")], min=30.0, max=90.0,
        duration=SECONDS * SR, weight=1.0,
        axes={"x": {"unit": "time", "sample_rate": SR, "link": 2}, "y": {"unit": "value"}}),
    panel(number(label="cursor", ruler=RULER, shows="playhead", w=160.0),
          label(ruler=RULER, shows="tempo", w=120.0), layout="row", hug=True),
    table(ruler=RULER, shows="markers", h=90.0),
    title="A tempo that changes", w=900, h=480, layout="col").open()


def on_curve(tag, *payload) -> None:
    """Make the map the curve says now, if its corners go forward from zero."""
    if tag != "points":
        return
    corners = [at / SR for at in payload[::4]]
    if corners[0] == 0.0 and all(a < b for a, b in zip(corners, corners[1:])):
        curved["beats"].set(tempo_map=tempo_of(corners, list(payload[1::4])).dump())


curved["tempo"].on_event(on_curve)
curved["beats"].on_event(print)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    curved.wait()
    session.close()
else:
    print("up - close the windows, or session.close() to end")
