#!/usr/bin/env python3
"""The simplest possible sound: boot a server, play a note.

No `Session`, no clock. ``Server().boot()`` launches a server and makes it the
**default session**'s, so ``play`` finds it on its own. An event outside any
clock plays at once and frees itself after its sustain.

It needs an audio device. Run it cell by cell (``# %%``), each one a line for a
prompt, or whole::

    python clients/python/examples/basics/hello_note.py
"""

# %%
import sys
import time

from clausters import Server, Event, play
from clausters.seq import pbind, pseq

# %% [markdown]
# ## Boot
# Launches a process, which ends with the interpreter.

# %%
server = Server().boot()

# %% [markdown]
# ## One note, right now
# Resolved against the default session, with no clock in sight.

# %%
play(Event(degree=0))           # or: Event(degree=0).play()
time.sleep(1.0)

# %% [markdown]
# ## A short phrase
# With no clock in context, `play` uses the default session's clock, created and
# started for you.

# %%
play(pbind(instrument="default", degree=pseq([0, 2, 4, 7]), dur=0.4))
time.sleep(2.0)
print("played; synths freed themselves after their sustain")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    server.close()
else:
    print("server up - play(Event(degree=4)) for another note, server.close() to end")
