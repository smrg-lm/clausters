#!/usr/bin/env python3
"""The controls of a window: each one, what it reports, and a value they share.

A view is a tree of elements, and a window is that tree open:

- every control as it comes, in each layout;
- a window's controls by name: setting one, asking it, hearing it;
- one value with several controls over it;
- pages turned and a view scrolled with no program in between.

``instrument.py`` ties controls to what sounds and ``chrome.py`` has menus,
tables and dialogs. Needs a display. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/panels/controls.py
"""

# %%
import math
import sys
import time

from clausters import Routine, Session
from clausters.gui import (app_clock, button, choice, knob, label, number, panel, param, plot,
                           progress, separator, slider, spectrogram, stack, text, toggle, view,
                           waveform)

session = Session.live().activate()
session.gui()

# %% [markdown]
# ## As they come
# The same controls with nothing said but their kind, in a row, a low one, a grid
# and a column. A container gives room and each control draws itself in what it
# gets, unless it says the most it takes and where in its cell it stands.

# %%
def standard() -> tuple:
    """The standard controls, at their defaults."""
    return (
        label("a label"),
        button(label="button"),
        toggle(label="toggle"),
        choice(["one", "two", "three"], label="choice"),
        number(label="number", min=0.0, max=10.0, value=3.0),
        knob(label="knob", value=0.5),
        slider(label="slider", value=0.5),
        text(label="text", value="typed"),
        progress(0.4, label="progress"),
        separator(),
    )


view(
    panel(
        panel(*standard(), layout="row", title="row"),
        panel(*standard(), layout="row", title="row, h=28", h=28),
        panel(*standard(), layout="grid", cols=4, title="grid, 4 columns"),
        panel(*(button(label=side, max_w=90, max_h=32, anchor=side)
                for side in ("top_left", "top", "center", "bottom_right")),
              layout="grid", cols=4, title="grid, max_w=90 max_h=32, anchored", h=100),
        layout="col",
    ),
    panel(*standard(), layout="col", title="col", w=220),
    title="Every control, in every layout", w=1000, h=640, layout="row").open()

# %% [markdown]
# ## A window's controls
# A control is named in the view and reached by its name in the window. `set`
# changes what it shows, `query` asks the host what it is showing, and a function
# given to `on_event` is called with each change made by hand. One view opens as
# many windows as it is asked for, each with its own.

# %%
mixer = view(
    panel(knob(name="cutoff", label="cutoff", min=20.0, max=20000.0, value=800.0, curve=4.0),
          knob(name="res", label="res", min=0.0, max=1.0, value=0.3),
          number(name="gain", label="gain", min=-24.0, max=24.0, value=0.0, step=1.0),
          layout="row"),
    panel(slider(name="mix", label="mix", min=0.0, max=1.0, value=0.5),
          toggle(name="bypass", label="bypass"),
          button(name="reset", label="reset"),
          layout="row"),
    title="Filter", w=480, h=240, layout="col")

one = mixer.open()
other = mixer.open()
other.set(title="Filter, again")

one["cutoff"].set(value=2000.0)
print("one:", one["cutoff"].query().props["value"], "other:", other["cutoff"].query().props["value"])


def reset() -> None:
    """Back to where the view has them."""
    one["cutoff"].set(value=800.0)
    one["res"].set(value=0.3)


for name in ("cutoff", "res", "gain", "mix", "bypass"):
    one[name].on_event(lambda value, name=name: print(f"{name}: {value}"))
one["reset"].on_click(reset)

# %% [markdown]
# ## One value, several controls
# A `param` is a value with a range. Every control given it shows it, and a turn of
# one moves the others; a plot can have it as its upper bound. `on_change` says
# whose hand it was, so a program can correct what a hand leaves, here to quarters.

# %%
level = param(0.5, min=0.0, max=2.0, label="level")
shared = view(
    panel(knob(level), slider(level), number(level), layout="row", h=96.0),
    plot(data=[math.sin(i * 0.1) for i in range(200)], min=-2.0, max=level, weight=1.0),
    label("", name="says", h=24.0),
    title="One value", w=480, h=320, layout="col").open()


def owner(change) -> None:
    """Keep the value on quarters when a hand lets it go."""
    if change.by == "hand":
        level.value = round(level.value * 4) / 4
    shared["says"].set(text=f"{change.phase} by {change.by}: {level.value:.2f}")


level.on_change(owner)


def sweep():
    """The program's hand, on the clock of the windows."""
    for step in range(20):
        level.value = 1.0 + math.sin(step * 0.3)
        yield 0.05


app_clock().play(Routine(sweep))
time.sleep(1.2)

# %% [markdown]
# ## With no program in between
# A `stack` shows one of its children. The choice and the stack have one param for
# the page, and the slider and the waveform one for where the axis starts: the host
# moves them, and would with this program stopped. The two pages share their time
# axis by `link`.

# %%
SR = 48_000
TAKE = [0.8 * math.sin(2e4 * (math.exp(i / SR) - 1.0)) for i in range(SR)]
WINDOW = len(TAKE) / 4

page = param(0)
scroll = param(0.0, min=0.0, max=len(TAKE) - WINDOW)
pages = view(
    choice(["waveform", "spectrogram"], index=page, view="tabs", h=32.0),
    stack(waveform(name="wave", data=TAKE, sample_rate=float(SR), ruler="time", link=1,
                   axes={"x": {"start": scroll, "len": WINDOW}}),
          spectrogram(data=TAKE, sample_rate=float(SR), ruler="time", link=1),
          index=page, weight=1.0),
    panel(label("scroll", w=64.0), slider(scroll), layout="row", h=32.0),
    title="Pages", w=640, h=360, layout="col").open()
scroll.value = WINDOW
page.value = 1

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    pages.wait()
    session.close()
else:
    print("up - turn the controls, level.value = 1.5; session.close() to end")
