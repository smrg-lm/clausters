#!/usr/bin/env python3
"""The ambient verbs: one ``play`` and one ``render`` for everything.

``play`` sounds whatever it is handed: an event or a plain dict, a generator, an
expression of UGens or a Faust box, a named def, an event that carries its
curves, a curve over a channel, a timeline, a sequence, a buffer. ``render`` takes
an expression or a pattern and gives samples, or a file. This goes through every
kind, heard, and ends by rendering a phrase to a file, reading it back as a
buffer and playing it.

Everything is played in the **active** session, which is why no line below names
a server or a clock. The verbs that draw are in ``views/plots.py``.

It needs an audio device. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/basics/verbs.py
"""

# %%
import pathlib
import sys
import time

from clausters import Event, Session, play, render
from clausters.defs import Buffer, Env, SynthDef, boxes as box, control, env_gen, out, sine
from clausters.document import Automation
from clausters.seq import Timeline, pbind, pseq

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

# %% [markdown]
# ## The session
# `Session.embed` runs the server in this process; `Session.live` would open the
# same session on a server it talks to, with nothing below changed. A session
# starts its own clock when it is told: a generator played on a clock that does not
# run is queued and never wakes.

# %%
session = Session.embed().activate()
session.start()

#: Seconds between steps that are heard.
PAUSE = 1.2

# %% [markdown]
# ## An event, and a plain dict
# The dict becomes an event.

# %%
play(Event(degree=0, dur=0.5))
time.sleep(PAUSE)
play({"degree": 4, "dur": 0.5, "amp": 0.15})
time.sleep(PAUSE)

# %% [markdown]
# ## A generator
# Made a routine on the session's clock. Each ``yield`` is the beats to the next
# wake.

# %%
def arpeggio():
    for degree in (0, 2, 4):
        play(Event(degree=degree, dur=0.3))
        yield 0.35


play(arpeggio)
time.sleep(PAUSE + 1.0)

# %% [markdown]
# ## A bare expression
# The verb wraps it in a def (with its `out`), sends it and instances it. What
# `play` answers knows how to end what it started.

# %%
node = play(sine(330.0) * 0.15)
time.sleep(PAUSE)
node.free()

# %% [markdown]
# ## A Faust box
# The other family of defs takes the same door.

# %%
freq = box.hslider("freq", 440.0, 20.0, 2000.0, 0.01)
node = play(box.faust("os.osc")(freq) * 0.15)
time.sleep(PAUSE)
node.free()

# %% [markdown]
# ## A named def, and a note that is cut
# A def is instanced with controls. A played event can be acted on too: `free`
# cuts it and `release` ends it as its envelope does, before its time.

# %%
beep = SynthDef("verbs_beep", out(0.0, sine(control("freq", 440.0)) * 0.15))
node = play(beep, controls={"freq": 660.0})
time.sleep(PAUSE)
node.free()
long_note = play(Event(degree=0, dur=30.0))   # would sustain ~24 s...
time.sleep(PAUSE)
long_note.free()                              # ...cut now

# %% [markdown]
# ## A curve inside an expression
# An `Env` played by `env_gen` sweeps the frequency from within the node. Its
# segments are in seconds, whatever any clock is doing. Freeing the node cuts it
# wherever it is.

# %%
node = play(sine(env_gen(Env([440.0, 1760.0, 440.0], [1.5, 1.5]))) * 0.15)
time.sleep(1.5)
node.free()                 # cut at the top of the sweep
time.sleep(0.5)

# %% [markdown]
# ## A curve on an event
# `automation` is a list of curves, each over one control of the note, its points
# in beats from the note's start: a swell here, and a bend up a tone. The note is
# the synth it always was, and the client sets the control, one value a block, from
# its start to its off.

# %%
play(Event(degree=0, dur=2.0, legato=1.0, automation=[
    Automation({"control": "amp"}, [(0.0, 0.0), (1.0, 0.3), (2.0, 0.0)]),
    Automation({"bend": True}, [(0.0, 0.0), (2.0, 2.0)]),
]))
time.sleep(2.0 + PAUSE)

# %% [markdown]
# ## A curve on a channel
# A playable of its own: it sets its control on every note of its channel, those
# sounding and those to come, and holds its last value past its end. The phrase
# says nothing of its level; the curve fades it in.

# %%
fade = play(Automation({"control": "amp", "channel": 0}, [(0.0, 0.02), (1.6, 0.3)]))
play(pbind(instrument="default", degree=pseq([0, 2, 4, 7]), dur=0.4))
time.sleep(PAUSE + 1.0)
fade.stop()

# %% [markdown]
# ## A timeline, and a sequence
# A timeline plays itself on a clock of its own. `render_events` gives its events
# as data, and that sequence is played on the server's transport: an edit while it
# plays is heard where it lands.

# %%
tl = Timeline()
tl.add(0.0, Event(degree=0, dur=0.5))
tl.add(0.5, Event(degree=7, dur=0.5))
play(tl)
time.sleep(PAUSE + 1.0)

notes = tl.render_events()      # its events, as data
transport = play(notes)         # a lane on the server's transport, and that Transport
notes.events[1]["degree"] = 4   # an edit while it plays is heard where it lands
transport.wait()                # back when the last note ends

# %% [markdown]
# ## Render
# The change of state: a pattern into samples, or into a file with ``path``, with
# no server and no audio device.

# %%
wav = OUT / "verbs.wav"
render(pbind(instrument="default", degree=pseq([0, 4, 7, 12]), dur=0.25),
       tail=1.0, path=wav)

# %% [markdown]
# ## A session that never sounds
# `Session.nrt` is the same change of state as an **environment**: several things
# played into one score and rendered together, by the same verbs.

# %%
offline = Session.nrt()
offline.clock.set_tempo(2.0)
offline.play(pbind(instrument="default", degree=pseq([0, 4, 7]), dur=0.25))
stats = offline.render(channels=1)
print(f"  offline session -> {stats.frames} frames, {stats.duration:.2f} s, "
      f"peak {max(stats.peak, default=0.0):.3f}")

# %% [markdown]
# ## And back
# The rendered file, read into a buffer and played by an instrument the client
# has for it.

# %%
take = Buffer.read(wav)
play(take, controls={"amp": 0.8})
time.sleep(2.0)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    session.close()
else:
    print("up - play(anything) to hear it, session.close() to end")
