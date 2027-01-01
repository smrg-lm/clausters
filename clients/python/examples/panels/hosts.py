#!/usr/bin/env python3
"""The program that draws: a host with no window, one shared, and two at once.

Windows are drawn by a GUI host, a program of its own that a `GuiHost` talks to. A
session starts one when it is asked for (`Session.gui`); here they are made by
hand:

- a host asked what it is showing;
- a second program's handle on a host already running;
- two hosts, each with its windows.

Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/panels/hosts.py
"""

# %%
import sys

from clausters.base import IdShare
from clausters.gui import GuiHost, knob, label, slider, view

# %% [markdown]
# ## A host, asked
# `boot` starts it. What a window holds is the host's to answer: a control by its
# name, or the whole window. A host booted with `--headless` shows nothing and
# answers the same, which is how a program is checked where there is no screen.

# %%
owner = GuiHost(share=IdShare(0, 2)).boot()
first = view(
    knob(name="cutoff", label="cutoff", min=20.0, max=20000.0, value=800.0),
    slider(name="res", label="res", min=0.0, max=1.0, value=0.2),
    title="The owner's", w=360, h=180, layout="row").open(host=owner)
first["cutoff"].set(value=1200.0)
asked = first["cutoff"].query()
print(asked.type, asked.props["value"])
print("the window is a", owner.query(first).type)

# %% [markdown]
# ## The same host, from another program
# `attach` takes a host that is running, by its port, and does not own it: `stop`
# lets go and leaves it there. Each handle has a share of the ids, so that what one
# opens is never what the other did.

# %%
guest = GuiHost(port=owner.target[1], share=IdShare(1, 2)).attach()
second = view(label("opened by the handle that came after"),
              title="The guest's", w=360, h=120).open(host=guest)
print("windows", int(first), "and", int(second))
guest.stop()
print("still there:", owner.query(first).type)

# %% [markdown]
# ## Two hosts
# Two programs, on two ports, with a window each. Nothing of one is seen in the
# other, and the ids can be the same.

# %%
other = GuiHost(port=owner.target[1] + 1).boot()
third = view(label("drawn by another host"), title="Another host's", w=360, h=120).open(host=other)
print("another host:", other.query(third).type)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    first.wait()
    other.stop()
    owner.stop()
else:
    print("up - owner.stop() and other.stop() to end")
