#!/usr/bin/env python3
"""Windows inside one window: a host that docks them, and applications there.

A GUI host opens each window on the desktop, or, docked, as a pane of its own:

- panes put beside others and as tabs, and the arrangement read and put back;
- the line at the foot of the window;
- pages, each with its panes;
- applications as pages, let go by a program and taken by another.

In the window: drag a pane by its tab to another edge, and a divider to resize.
Needs a display. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/panels/dock.py
"""

# %%
import sys

from clausters import app_windows, open_app
from clausters.gui import GuiHost, knob, label, slider, view
from clausters.seq import EventSequence

host = GuiHost().boot(dock=True)

# %% [markdown]
# ## Panes
# A view opened is a pane. `dock_call` says where it goes: joined to another as a
# tab, or beside it. `dock_layout` is the whole arrangement, as data that
# `dock_restore` puts back.

# %%
tone = view(slider(name="freq", value=0.4), title="tone", w=360, h=240).open()
level = view(knob(name="level", value=0.7), title="level", w=360, h=240).open()
note = view(label("another pane makes room for itself"), title="note", w=360, h=240).open()

host.dock_call({"verb": "join", "pane": note, "of": tone})
host.dock_call({"verb": "split", "pane": level, "side": "bottom", "of": tone})
arranged = host.dock_layout()
host.dock_call({"verb": "select", "pane": tone})
host.dock_restore(arranged)
print(arranged)

# %% [markdown]
# ## The foot of the window
# A view docked to the bottom with `status_items` is a line of them, the same under
# every pane, and a pane has its own, shown while it has the focus.

# %%
view(dock_edge="bottom", status_items=[
    {"key": "look", "icon": "sun-moon", "verb": "theme_toggle", "tip": "Light/Dark theme",
     "side": "left"},
    {"key": "name", "text": "an example", "dot": "success", "side": "left"},
]).open()
tone.set(status_items=[{"key": "pane", "text": "the tone", "side": "left"}])
level.set(status_items=[{"key": "pane", "text": "the level", "side": "left"}])

# %% [markdown]
# ## Pages
# A page is another arrangement in the same window. What is opened goes to the page
# in front, and a pane can be brought to it from another.

# %%
host.dock_call({"verb": "page", "name": "Mix"})
view(knob(name="pan", value=0.5), title="pan", w=360, h=240).open()
host.dock_call({"verb": "place", "pane": level})
host.dock_call({"verb": "page", "name": "Main"})
note.close()

# %% [markdown]
# ## Applications
# An application opens as a page. What it holds is the program's while it is open:
# `read` gives a copy and its version. A program that ends lets go of its windows,
# which `release` does by hand: they stay, with the work in them, and `app_windows`
# lists them for whoever takes them next.

# %%
melody = EventSequence.from_rows([(72, 1), (74, 0.5), (76, 0.5), (79, 1), (84, 1)])
editor = open_app(melody, title="a melody")
editor.select_all()
editor.octave_down()
held, version = editor.read()
print(version, held.to_rows("midinote", "dur", line=True))

editor.release()
free = [window for window in app_windows() if window.app == "notes" and not window.held]
editor = open_app(window=free[0])
print("taken again:", editor.title)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    host.wait()
    host.stop()
else:
    print("up - drag a pane by its tab; host.stop() to end")
