#!/usr/bin/env python3
"""Plots: looking at a def, an envelope, a pattern or notes.

``plot`` opens a window on whatever it is given, and is also an element of a view:

- a def rendered offline, and the spectrum of a graph of them;
- an envelope, and a pattern as the values it gives;
- a sequence of notes, as a roll and as a page;
- samples of the program in a plot of a view, beside another.

``scopes.py`` looks at what sounds now and ``waveforms.py`` at a take.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/views/plots.py
"""

# %%
import sys

from clausters import EventSequence, Session, plot, render
from clausters.defs import DoneAction, Env, GraphDef, SynthDef, control, env_gen, out, sine
from clausters.gui import plot as plot_element
from clausters.gui import source, view
from clausters.seq import pwhite

# %% [markdown]
# ## What a def sounds like
# A def is rendered offline, with no server, and its signal drawn. `view` and the
# scale of an axis are properties of the window, changed while it is open. A
# `GraphDef` is sent nowhere either: `defs` has the ones it names.

# %%
session = Session.live().activate()
session.gui()

env = env_gen(Env.perc(0.01, 0.4), done_action=DoneAction.FREE_SELF)
tone = sine(control("freq", 660.0)) * env * 0.4
ping = SynthDef("ping", out(0, [tone, tone]))
drawn = plot(ping, dur=0.6, channels=2)

chain = GraphDef("ping_chain")
chain.add("ping", {"freq": 880.0})
spectrum = plot(chain, defs=[ping], dur=0.6, channels=2, view="spectrum", freq_scale="log")
spectrum.set(freq_scale="mel")

# %% [markdown]
# ## Values
# An envelope is the curve its UGen plays. A pattern, a list or a generator is
# values over their index, as many as ``n`` says; the axis fits them until it is
# given an end, and ``"auto"`` fits it again.

# %%
curve = plot(Env.adsr(0.05, 0.2, 0.6, 0.4))
curve.set(min=-1.0)

values = plot(pwhite(40.0, 4700.0), n=100_000)
values.set(min=-4700.0)
values.set(min="auto")

# %% [markdown]
# ## Notes
# An `EventSequence` is drawn as a roll that is not edited, or engraved.

# %%
melody = EventSequence.from_rows([[note, 0.5] for note in (72, 74, 76, 77, 79, 77, 76, 74, 72)])
roll = plot(melody)
page = plot(melody, view="score")

# %% [markdown]
# ## In a view
# The element takes its samples from a ``source``, which every element given it
# follows: given others, all of them draw those.

# %%
take = render(sine(660.0) * sine(3.0) * 0.5, dur=0.5, channels=1)
samples = source(take.samples)
both = view(
    plot_element(data=samples, min=-1.0, max=1.0, label="the signal"),
    plot_element(data=samples, view="spectrum", sample_rate=take.sample_rate, label="its spectrum"),
    title="Two plots of one source", w=720, h=360, layout="row").open()
samples.set(render(sine(1320.0) * sine(6.0) * 0.5, dur=0.5, channels=1).samples)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    both.wait()
    session.close()
else:
    print("up - close the windows, or session.close() to end")
