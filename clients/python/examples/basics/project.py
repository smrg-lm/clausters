#!/usr/bin/env python3
"""A project: a folder with what one work uses in it, its defs included.

`Project.create` makes the folder a project by writing one file in it, a
``clausters-project.json``. What a server booted in the project is sent is kept
in the project's ``defs/`` and nowhere else, so the folder holds everything the
work needs to sound: a sequence saved beside them names its instrument, and the
next program that opens the project plays it without sending anything.

The example is two programs in one file. The first makes the project, sends it a
def and saves a sequence that names it. The second boots another server in the
same project, opens the sequence by its path in it, and plays.

It needs an audio device. The project is written to ``examples/out/project``:
look in it, open it with ``clausters-editor``, or move it somewhere else and
change the first line. This file is organized as ``# %%`` cells (the VS Code /
Jupyter convention): step through it with Shift+Enter, or run it as a plain
script from a venv where the client is installed
(``pip install ./clients/python``)::

    python clients/python/examples/basics/project.py
"""

# %%
import pathlib
import sys
import time

from clausters import Project, Session, play
from clausters.defs import DoneAction, Env, SynthDef, control, env_gen, out, sine
from clausters.seq import Event, EventSequence

OUT = pathlib.Path(__file__).resolve().parents[1] / "out"

# %% [markdown]
# ## The folder
# An empty folder with one file. Running the cell again answers the project that
# is there, with whatever it holds.

# %%
project = Project.create(OUT / "project")
print("the project is", project.root)

# %% [markdown]
# ## The first program: an instrument and a melody
# The server is booted in the project, so the def is kept in its
# ``defs/synthdefs/`` once it is sent. A script that is a file of the project
# says nothing to be in it: this one is outside, so it names it.

# %%
session = Session.live(project=project).activate()

gate = control("gate", 1.0)
env = env_gen(Env.asr(0.01, 1.0, 0.3), gate=gate, done_action=DoneAction.FREE_SELF)
sig = sine(control("freq", 660.0)) * env * control("amp", 0.1)
SynthDef("project_chime", out(0.0, sig), out(1.0, sig)).send()

# %% [markdown]
# The sequence says its instrument by name, and its file says no more: the def
# is in the project.

# %%
melody = EventSequence([
    (beat, Event(instrument="project_chime", midinote=note, dur=0.5, amp=0.1, has_gate=True))
    for beat, note in [(0.0, 76), (0.5, 79), (1.0, 83), (1.5, 81), (2.0, 79)]
])
melody.save(project.path("melody.clseq"))
session.close()

# %% [markdown]
# ## The second program
# Another server, which is sent nothing: it loads the defs of the project it is
# in. `Project.path` is a path in the project from wherever the program runs.

# %%
session = Session.live(project=project).activate()
[chime] = session.server.query_defs("project_chime")
print(chime.name, "is there" if chime.exists else "is not there")
opened = EventSequence.open(project.path("melody.clseq"))
play(opened)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    time.sleep(4.0)
    session.close()
else:
    print("playing - play(opened) for the melody again, session.close() to end")
