#!/usr/bin/env python3
"""Scopes: what a bus carries, as it sounds.

A scope reads a bus of the server and draws it as it changes:

- ``scope`` opens one: the signal, two channels against each other, the spectrum;
- a trigger, which holds a wave still;
- a window of several, with a spectrum to move along and the last seconds kept.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/views/scopes.py
"""

# %%
import math
import sys
import time

from clausters import Session, Synth, SynthDef, scope
from clausters.defs import control, lag, out, sine
from clausters.gui import panel, phasescope, signal, view
from clausters.gui import scope as scope_element
from clausters.gui import spectrum as spectrum_element

# %% [markdown]
# ## Three ways of looking at a bus
# The first is the signal over the last milliseconds. ``phase`` draws the left
# channel against the right: a line is mono, and an open field, two signals. The
# spectrum has the scale of its axis and the length of its analysis.

# %%
session = Session.live().activate()
session.gui()

freq = control("freq", 440.0, lag=0.05)
spread = lag(control("spread", 0.0), 0.1)
amp = lag(control("amp", 0.1), 0.1)
left = sine(freq)
right = left * (1.0 - spread) + sine(freq * 1.5) * spread
SynthDef("scopes_drone", out(0, left * amp), out(1, right * amp)).send()
session.server.sync()
drone = Synth("scopes_drone")

wave = scope(0, channels=2)
wave.set(window_ms=5.0, overlay=1)
field = scope(0, view="phase")
drone.set({"spread": 1.0})
bins = scope(0, view="spectrum", channels=2)
bins.set(freq_scale="mel", fft_size=4096)
time.sleep(1.0)

# %% [markdown]
# ## A wave held still
# A trace begins where the signal crosses ``trigger`` upwards. At zero a wave
# stands still while its pitch moves; at a level it never reaches, each trace
# begins anywhere.

# %%
held = view(
    scope_element(0, window_ms=15.0, trigger=0.0, label="from zero up"),
    scope_element(0, window_ms=15.0, trigger=9.0, label="from anywhere"),
    title="A trigger", w=560, h=360, layout="col").open()
for step in range(50):
    drone.set({"freq": 440.0 + 110.0 * math.sin(step * 0.13)})
    time.sleep(0.03)

# %% [markdown]
# ## An analyzer
# The same readings as elements of one window. ``navigable`` lets a hand zoom an
# axis and move along it, and it is set from here too. With a ``retention`` the
# spectrogram keeps that many seconds, to be looked at as a file is.

# %%
analyzer = view(
    panel(phasescope(0, label="left against right"),
          spectrum_element(0, name="spectrum", fft_size=2048, log_freq=True, peak_hold=True,
                           navigable=True, label="left"),
          layout="row", h=220),
    signal(view="spectrogram", bus=0, retention=8.0, navigable=True, name="waterfall",
           window_size=1024, freq_scale="log", label="the last seconds of left",
           axes={"x": {"ruler": "time"}, "y": {"ruler": "hz"}}),
    title="An analyzer", w=760, h=560, layout="col").open()


def on_spectrum(tag, *payload) -> None:
    """The part of the axis that is shown, as a hand moves it: from 0 to 1."""
    if tag == "view_x":
        print("shown:", *(f"{value:.2f}" for value in payload))


analyzer["spectrum"].on_event(on_spectrum)
for step in range(60):
    angle = math.pi * step / 60
    drone.set({"spread": math.sin(angle), "freq": 440.0 * 2.0 ** math.sin(angle)})
    time.sleep(0.03)
drone.set({"spread": 0.6})
analyzer["spectrum"].set(view_start=0.4, view_len=0.6)
analyzer["waterfall"].set(retention=4.0)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    analyzer.wait()
    session.close()
else:
    print("up - close the windows, or session.close() to end")
