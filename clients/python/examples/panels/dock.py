#!/usr/bin/env python3
"""One window for every window: a GUI host booted with ``dock=True``.

A GUI host opens a window of the platform for each window a script opens. Booted
with ``dock=True`` it opens **one**, and every window is a **pane** of it, side
by side: the panes share its width, and a pane opened later makes room for
itself. A pane is a window in everything but its frame -- it keeps its def, its
events and its picture -- so the script below is the one it would be without the
dock, and a press or a key reaches the pane it lands in.

Every pane is a panel with a bar: a grip, its title, a menu and a close mark.
Drag a panel by its grip onto another -- into its middle to put the two in one
panel, which then shows a tab for each, near one of its edges to stand beside
it -- and drag the line between two panels to give one more room. The panel's
menu splits, moves and closes its window. The same moves are verbs a script
calls, and the arrangement they leave is data it can read and put back.

A window along the dock's bottom edge that holds nothing is its **footer**,
and the footer's status bar is the dock's one bar, saying what the pane with
the keyboard says.

Along the dock's bottom is a strip of **pages**, each an arrangement of its own: a
window opens on the page shown, the strip switches them, and a tab dropped on a
page's tab moves its pane there. Switching a page frees nothing.

This file is organized as ``# %%`` cells (the VS Code / Jupyter convention) and
**runs out of the box**. Install once, from the repo root::

    python -m venv .venv
    .venv/bin/pip install -e ./clients/python      # bundles the GUI binary

Run it cell by cell (Shift+Enter), or as a plain script --
``python clients/python/examples/panels/dock.py``. No audio server is
involved, so this boots only the GUI host. Needs a display and a GPU adapter.
"""

# %%
import sys

from clausters.gui import GuiHost, knob, label, slider, view

# %% [markdown]
# ## A host with a dock
# One window of the host's own, which every window opened on it joins.

# %%
host = GuiHost().boot(dock=True)

# %% [markdown]
# ## Three windows, three panes
# Each is opened as it would be without the dock; the panes share the width.

# %%
tone = view(slider(name="freq", value=0.4), title="tone", w=360, h=240).open(host=host)
level = view(knob(name="level", value=0.7), title="level", w=360, h=240).open(host=host)
note = view(label("a third pane makes room for itself", name="note"),
            title="note", w=360, h=240).open(host=host)

# %% [markdown]
# ## Each pane answers its own hand
# Drag the slider or the knob: the event names the widget it came from.

# %%
tone["freq"].on_event(lambda *payload: print("freq", *payload))
level["level"].on_event(lambda *payload: print("level", *payload))

# %% [markdown]
# ## One status bar
# A window along the dock's bottom that holds nothing is the dock's
# **footer**, and its status bar is the dock's: what the footer says stands
# at its two ends, and between them is what the pane with the keyboard says
# and the last thing done in it -- press in ``tone``, then in ``level``.
# Click the last thing done for the ones before it, and right-click the bar
# to choose what it shows; the button at its left end switches between
# light and dark, in every window.

# %%
view(dock_edge="bottom", status_items=[
    {"key": "look", "icon": "sun-moon", "verb": "theme_toggle", "tip": "Light/Dark theme",
     "side": "left"},
    {"key": "example", "text": "dock example", "dot": "success", "side": "left"},
]).open(host=host)
tone.set(status_items=[{"key": "pane", "text": "the tone pane", "side": "left"}])
level.set(status_items=[{"key": "pane", "text": "the level pane", "side": "left"}])

# %% [markdown]
# ## Tabs and splits
# The moves a hand makes on the tabs, by name: ``note`` among ``tone``'s tabs
# (and shown), then ``level`` under ``tone``.

# %%
host.dock_call({"verb": "join", "pane": note, "of": tone})
host.dock_call({"verb": "split", "pane": level, "side": "bottom", "of": tone})

# %% [markdown]
# ## The arrangement is data
# What ``dock_layout`` answers, ``dock_restore`` puts back: a press on
# ``tone``'s tab shows it, and the layout read before shows ``note`` again.

# %%
layout = host.dock_layout()
print(layout)
host.dock_call({"verb": "select", "pane": tone})
host.dock_restore(layout)

# %% [markdown]
# ## Pages
# A page is made as it is first shown, and a window opens on the page shown:
# ``mix`` on one of its own. ``tone`` is put on it too, beside ``mix``, and the
# first page is shown again as it was left -- ``mix`` waits on its page, open.

# %%
host.dock_call({"verb": "page", "name": "Mix"})
mix = view(knob(name="pan", value=0.5), title="mix", w=360, h=240).open(host=host)
host.dock_call({"verb": "place", "pane": tone})
host.dock_call({"verb": "page", "name": "Main"})

# %% [markdown]
# ## Closing a pane gives its room back
# ``tone`` is shown again in the group ``note`` leaves.

# %%
note.close()

# %% [markdown]
# ## Keep it open
# Close the dock's window (or every pane) to end the run.

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    try:
        host.wait()
    finally:
        host.stop()
else:
    print("the dock is up - host.wait(10) to hold it, host.stop() to end")
