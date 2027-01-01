#!/usr/bin/env python3
"""Patterns: descriptions you walk, compose with operators, and play together
-- and a voice whose notes go on into one another.

**A pattern is a description, walked by a loop.** ``pseq(steps) + 67`` is a
pattern of MIDI notes made from a pattern of steps and an operator, and a plain
``for`` over it gives its values, with no clock and no server. The steps come
from ``pyramid``, a list function: it reads the whole list before it becomes a
pattern, where an operator reads one value at a time.

**A voice is articulated by its legato.** The melody is a ``pvoice``: where a
note's ``legato`` is 1 it is joined to the next (the server keeps one synth and
sets its ``freq``, which has a lag, so the line glides), and where it is less the
next note attacks again.

**Patterns play together.** A counter-line from a ``pbind`` (``pxrand`` never
repeats a note, ``pstutter`` doubles its durations, ``pmeanrand`` keeps its level
near the middle) runs beside the voice under ``ppar``. The session is seeded, so
the draws are the same on every run.

It is rendered **offline** into ``clients/python/examples/out/``. Run it cell by
cell (``# %%``) or whole::

    python clients/python/examples/basics/patterns.py
"""

# %%
import pathlib

from clausters import Session, render
from clausters.base.builtins import pyramid
from clausters.defs import DoneAction, Env, SynthDef, control, dup, env_gen, out, sine
from clausters.seq import (INF, pbind, pmeanrand, ppar, pseq, pstutter, pvoice,
                           pxrand)

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)


# %% [markdown]
# ## The def
# A gated tone whose `freq` has a lag: a joined note of a voice glides to its
# pitch instead of jumping.

# %%
freq = control("freq", 440.0, lag=0.08)
fade = env_gen(Env.asr(0.01, 1.0, 0.2), gate=control("gate", 1.0),
               done_action=DoneAction.FREE_SELF)
tone = sine(freq) + sine(freq * 2.0) * 0.25
sig = tone * fade * control("amp", 0.1)
glider = SynthDef("glider", out(0.0, dup(sig)))

# %% [markdown]
# ## The patterns
# A list function first, then patterns made of it -- and a loop to see them.

# %%
steps = pyramid([0, 2, 4, 7], 1)          # 0  0 2  0 2 4  0 2 4 7
notes = pseq(steps) + 67                  # an operator: one value at a time
print("melody", [int(n) for n in notes])

melody = pvoice("glider",
                freq=notes.midicps(),
                dur=0.5,
                legato=pseq([1.0, 1.0, 0.6], INF),
                amp=0.12,
                has_gate=True,
                artic=True)

counter = pbind(instrument="glider",
                freq=(pxrand([0, 3, 5, 7], 10) + 62).midicps(),
                dur=pstutter(pseq([1.0, 0.5], INF), 2),
                amp=pmeanrand(0.04, 0.08),
                has_gate=True)

# %% [markdown]
# ## The joins
# The voice's joins as the sequence holds them: each joined note names the one
# it goes on from, the same data the server played.

# %%
written = melody.render_events().data()
joins = [(e["data"]["joins"], e["id"]) for e in written["events"] if "joins" in e["data"]]
print("joins (from, into)", joins)

# %% [markdown]
# ## Both lines
# Rendered together on an offline session's clock. The render goes on half a
# second after the last event, so the last note's release is heard to its end.

# %%
session = Session.nrt().activate()
session.clock.set_tempo(2.0)
session.seed(70)
path = OUT / "patterns.wav"
stats = render(ppar([melody, counter]), clock=session.clock, defs=[glider], tail=0.5, path=path)
print(f"{path.name}: {stats.duration:.2f} s, peak {max(stats.peak):.3f}")
session.close()
