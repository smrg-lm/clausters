#!/usr/bin/env python3
"""One value with several views and several writers: a `param`.

A knob, a slider and a number over **one** parameter, and a plot whose ceiling
reads it. Drag any of the three and the others and the plot follow, in the host,
with nothing of this script in the way.

Then the two things a shared value has to get right:

- **The script's handler is its owner.** It is called with each change and the
  host is told the value as the handler left it, so one that writes another
  value is a **snap**: here to quarters, which is where the views stand when the
  hand lets go.
- **Several write it at once.** "sweep" has the script write it ten times a
  second. Put a hand on a control meanwhile: it holds under the hand, and goes
  back to the sweep as the hand leaves.

No audio server is involved, so this boots only the GUI host.

This file is organized as ``# %%`` cells (the VS Code / Jupyter convention) and
**runs out of the box**. Install once, from the repo root::

    python -m venv .venv
    .venv/bin/pip install -e ./clients/python      # bundles the GUI binary

Run it cell by cell (Shift+Enter), or as a plain script --
``python clients/python/examples/panels/parameter.py``. Needs a display and a GPU
adapter.
"""

# %%
import math
import sys

from clausters import Routine
from clausters.gui import (GuiHost, app_clock, button, knob, label, number, panel, param,
                           plot, slider, view)

# %% [markdown]
# ## The value
# What a control does not say is the parameter's: the range and the label are
# written once, here, so two views cannot disagree about the travel.

# %%
level = param(0.5, min=0.0, max=2.0, label="level")

# %% [markdown]
# ## The window: three controls that show it and a plot that reads it

# %%
gui = GuiHost().boot()

win = view(
    panel(knob(level), slider(level), number(level), layout="row", h=96.0),
    plot(data=[math.sin(i * 0.1) for i in range(200)], min=-2.0, max=level, weight=1.0),
    panel(button(label="sweep", name="sweep", mode="press"),
          label("", name="says", weight=1.0), layout="row", h=32.0),
    title="parameter: one value, many views", w=640, h=420, layout="col").open()

# %% [markdown]
# ## The owner
# `change.phase` says where in a gesture it is and `change.by` who wrote it. A
# hand's values snap to quarters; the script's own are left alone.

# %%
def owner(change):
    if change.by == "hand":
        level.value = round(level.value * 4) / 4
    win["says"].set(text=f"{change.phase} by {change.by}: {level.value:.2f}")


level.on_change(owner)

# %% [markdown]
# ## Another writer
# A routine on the application's clock writes it for four seconds.

# %%
def sweep():
    for step in range(40):
        level.value = 1.0 + math.sin(step * 0.3)
        yield 0.1


win["sweep"].on_click(lambda: app_clock().play(Routine(sweep)))

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    try:
        win.wait()
    finally:
        gui.stop()
else:
    print("parameter up - level.value = 1.5 to move it from here, gui.stop() to end")
