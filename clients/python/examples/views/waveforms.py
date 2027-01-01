#!/usr/bin/env python3
"""Waveforms: a take drawn, from wherever its samples are.

A waveform and a spectrogram draw the same things and take their samples the same
ways. What is drawn is a summary of them, so a long take costs what a short one
does:

- samples of the program, changed by it and by a hand;
- files, which the host reads by itself: raw samples, their summary, and pieces of
  one in another order;
- a buffer that plays under its picture, a selection, and a copy of one.

``rulers.py`` has their axes and ``measures.py`` what else they can draw.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/views/waveforms.py
"""

# %%
import array
import json
import math
import pathlib
import sys
import time

from clausters import Buffer, Session, Synth, SynthDef, render
from clausters.defs import control, out, sine
from clausters.defs.ugens import play_buf
from clausters.gui import (
    peaks_cache_file, samples_to_file, source, spectrogram, view, waveform)

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

# %% [markdown]
# ## Samples of the program
# A `source` holds them, and given others, every view of it draws those. Close
# enough to tell them apart, a sample is a point a hand can drag: the view says
# which one and where to, and draws it when the program has changed it. ``ack``
# says that it did.

# %%
session = Session.live().activate()
gui = session.gui()


def decay(cycles: float) -> list[float]:
    """A sine that dies away."""
    return [math.sin(2 * math.pi * cycles * i / 8000) * math.exp(-3 * i / 8000)
            for i in range(8000)]


held = source(decay(120.0))
points = [0.8 * math.sin(i * math.tau / 32) for i in range(64)]
given = view(
    waveform(data=held, label="given others while it is open"),
    waveform(data=points, gestures={"drag": "sample"}, name="points", label="drag a sample"),
    title="Samples of the program", w=720, h=360, layout="col").open()
held.set(decay(40.0))


def on_sample(tag, *payload) -> None:
    """Put the sample where the hand left it, and give the picture back."""
    if tag == "sample":
        _channel, frame, value, _before = payload
        points[int(frame)] = value
        given["points"].set(data=points)
        gui.ack(gui.last_seq)


given["points"].on_event(on_sample)
on_sample("sample", 0, 16, -0.5, 0.0)

# %% [markdown]
# ## Files
# The host reads a file by its path, and nothing is sent. ``samples_to_file`` writes
# the samples and ``peaks_cache_file`` the summary of them alone, which has the peaks
# and the level within. `segments` is a take made of pieces of files, each with its
# fades: here the halves of one, changed over.

# %%
SR = 48_000
swell = sine(sine(3.0) * 220.0 + 660.0) * (sine(0.25) * 0.4 + 0.45)
path = str(OUT / "waveforms.w64")
take = render(swell, dur=4.0, sample_rate=SR, channels=1, path=path)
samples = render(swell, dur=4.0, sample_rate=SR, channels=1).samples
raw = samples_to_file(samples, str(OUT / "waveforms.f32"))
peaks = peaks_cache_file(samples, str(OUT / "waveforms.peaks"))


def piece(start: int, frames: int, fade_in: int = 0, fade_out: int = 0) -> dict:
    """So many frames of the take, from one of them on."""
    return {"path": path, "start": start, "frames": frames, "fade_in": fade_in,
            "fade_out": fade_out, "source_channels": 1, "source_frames": take.frames,
            "source_rate": SR}


half = take.frames // 2
swapped = {"channels": 1, "sample_rate": SR,
           "parts": [piece(half, half, fade_out=480), piece(0, half, fade_in=480)]}
files = view(
    waveform(path=raw, sample_rate=SR, label="raw samples"),
    waveform(cache=peaks, sample_rate=SR, measure="peak rms", label="their summary"),
    waveform(segments=swapped, sample_rate=SR, label="its halves, changed over"),
    spectrogram(segments=swapped, sample_rate=SR, label="the same"),
    title="Files", w=720, h=560, layout="col").open()

# %% [markdown]
# ## A take that plays
# The line of the cursor is given the sample of the server's clock where the take
# began, and follows it by itself. A drag selects, and with Ctrl, a height too. Ctrl+C
# copies the selection with nobody being asked; Ctrl+V asks the program, with what was
# copied, and here it is heard.

# %%
buffer = Buffer.read(path)
which = control("buf", 0.0, "ir")
SynthDef("waveforms_player", out(0, [play_buf(which, 0) * 0.4] * 2)).send()
session.server.sync()
PLAN = {"drag": "select", "shift": "pan", "ctrl": "select_box select"}
playing = view(
    waveform(name="wave", buffer=buffer.bufnum, sample_rate=SR, link=1, gestures=PLAN),
    spectrogram(name="bins", buffer=buffer.bufnum, sample_rate=SR, link=1, gestures=PLAN,
                db_floor=-70.0, colormap=1),
    title="A take that plays", w=720, h=420, layout="col").open()


def hear(what: Buffer) -> float:
    """Play a buffer, and answer the sample of the clock it began at."""
    _, args = session.server.request("/clock_query", expect=("/clock_query.reply",))
    Synth("waveforms_player", {"buf": what.bufnum})
    return float(args[0])


def on_wave(tag, *payload) -> None:
    """A selection, or a paste with what was copied."""
    if tag == "selection":
        print("selected:", *(round(value, 3) for value in payload))
    elif tag == "paste" and payload[1] == "samples":
        block = json.loads(payload[2])["content"]
        hear(Buffer.from_samples(array.array("f", bytes(payload[3])), int(block["channels"])))


playing["wave"].on_event(on_wave)
playing["wave"].set(playhead_at=hear(buffer))
playing["wave"].set(sel_start=float(SR), sel_len=float(SR))
time.sleep(1.5)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    playing.wait()
    session.close()
else:
    print("up - close the windows, or session.close() to end")
