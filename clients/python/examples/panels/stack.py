#!/usr/bin/env python3
"""Tabs with no script in the loop: a ``stack`` and a control over one parameter.

Two things meet here. A `stack` shows **one child at a time** -- the one its
``index`` names -- and everything else it holds is neither laid out nor drawn
while it is away. And a `param` is **one value that several props name**
(`clausters.gui.param`): a control writes it, any other prop reads it, and the
host moves them together with no round-trip through this process. Put together, a
choice and a stack's ``index`` over one parameter *are* a tab bar: the pages flip
inside the host, and nothing prints here while you click.

The two pages are the same take seen twice -- its waveform and its spectrogram,
the pair the `stack` exists for. Both are **heavy** views, which is what makes
the switch worth watching: a hidden one keeps its GPU slot, so coming back to it
is instant rather than a re-upload. Flip back and forth as fast as you can and
see that neither ever rebuilds.

The bottom half is the same thing over an ordinary prop: a slider and the
waveform's window share a parameter, so the slider scrolls it. It moves **both**
pages, not the one that happens to be showing, because the two name the same
``link`` -- a navigation group, where the window, the selection and the playhead
are the *axis'* and not any one view's. So the slider works on whatever page you
are looking at, and switching pages keeps the position.

That is also why the slider drives a horizontal prop and not a vertical one:
the y axis is deliberately **per view** (a waveform's is amplitude, a
spectrogram's is frequency), so no single number could shift "the center" of
both. What the views genuinely share is time.

No audio server is involved, so this boots only the GUI host.

This file is organized as ``# %%`` cells (the VS Code / Jupyter convention) and
**runs out of the box**. Install once, from the repo root::

    python -m venv .venv
    .venv/bin/pip install -e ./clients/python      # bundles the GUI binary

Run it cell by cell (Shift+Enter), or as a plain script --
``python clients/python/examples/panels/stack.py``. It self-launches the windowed
host with `GuiHost().boot()`; by hand that is ``clausters-gui``. Needs a display
and a GPU adapter.
"""

# %%
import math
import sys

from clausters.gui import (GuiHost, choice, label, panel, param, slider, spectrogram, stack,
                           view, waveform)

SR = 48_000

# %% [markdown]
# ## The take both pages show
# One sweep, in memory: the pages are two views of the *same* samples, which is
# what makes the switch worth having.

# %%
def sweep(seconds: float = 2.0) -> list:
    """A log sine sweep, 40 Hz -> 8 kHz."""
    n = int(seconds * SR)
    phase = 0.0
    out = []
    for i in range(n):
        f = 40.0 * (8000.0 / 40.0) ** (i / n)
        phase += 2.0 * math.pi * f / SR
        out.append(math.sin(phase) * 0.8)
    return out


TAKE = sweep()

#: The window the two pages start zoomed to, and how far the slider can scroll
#: it: a quarter of the take on screen, the rest to the right of it.
WINDOW = len(TAKE) // 4
SCROLL = float(len(TAKE) - WINDOW)

# %% [markdown]
# ## Launch the GUI host

# %%
gui = GuiHost().boot()

# %% [markdown]
# ## The two parameters, and the window over them
# The `choice`'s options are the page names and its index *is* the stack's index,
# which is exactly why one value is both and there is no event handler. The
# slider states no range: it takes the parameter's.
#
# Both views name `link=1`: one navigation group, so the time window belongs to
# the axis rather than to either page. The waveform opens zoomed in, so there is
# room to scroll.
#
# The stack has no arrangement to make -- a page fills it -- so it takes only a
# `margin`. Its `weight` gives it the leftover, the way any work surface takes
# the room the chrome does not.

# %%
page = param(0)
scroll = param(0.0, min=0.0, max=SCROLL)

win = view(
panel(label("view:", w=48.0),
 choice(["waveform", "spectrogram"], name="picker", index=page),
 layout="row", h=32.0),
stack(waveform(name="wave", data=TAKE, sample_rate=float(SR), ruler="time", link=1,
          axes={"x": {"start": scroll, "len": float(WINDOW)}}),
 spectrogram(data=TAKE, sample_rate=float(SR), ruler="time", link=1),
 name="pages", index=page, weight=1.0),
panel(label("scroll:", w=64.0), slider(scroll, name="scroll"),
 layout="row", h=32.0),
title="stack: tabs with no script in the loop", w=900, h=560, layout="col").open()
print("page: picker + pages.index, scroll: slider + the axis' start; "
      "flip the pages and drag the slider -- nothing prints here "
      "(no script round-trip)")

# %% [markdown]
# ## Drive it
# The script holds the same two values: `page.value = 1` from a REPL shows the
# spectrogram and moves the picker with it.
#
# Panning or zooming a page with the pointer prints, though: a view reports its
# new window as an event. What reads a parameter does not write it, so the
# slider stays where the hand left it.

# %%
win["wave"].on_event(
    lambda tag, *payload: print(f"the axis moved by hand: {tag} {payload}")
    if tag == "view" else None)


# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    try:
        win.wait()
    finally:
        gui.stop()
else:
    print("stack up - page.value = 1 to switch from here, gui.stop() to end")
