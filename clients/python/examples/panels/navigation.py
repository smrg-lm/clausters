#!/usr/bin/env python3
"""Moving around in a window: planes that scroll, and what a drag does.

A container can show a part of something larger, and says what the pointer does in
it:

- a plane panned and zoomed, a list and a strip that only scroll;
- the gestures of a time axis, and another table of them for the same view.

Needs a display. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/panels/navigation.py
"""

# %%
import json
import sys

from clausters import Session, render
from clausters.defs import sine
from clausters.gui import (button, choice, knob, label, panel, scroll, timeruler, toggle, view,
                           waveform)

session = Session.live().activate()
session.gui()

# %% [markdown]
# ## Planes
# A `scroll` is a window onto its contents. On a free plane each child has its
# place, a drag pans and the wheel zooms; `axis` and `zoom` leave it only a
# direction to go in. Where it is looking is a property like any other, reported
# when a hand moves it and set from here.

# %%
plane = scroll(
    *(panel(label(f"node {i + 1}"), knob(label="amount", value=i / 8),
            layout="col", frame=True, x=60.0 + (i % 3) * 360.0, y=60.0 + (i // 3) * 260.0, w=240.0, h=180.0)
      for i in range(9)),
    name="plane", content_w=1200.0, content_h=900.0)
tracks = scroll(
    *(toggle(label=f"track {i + 1}") for i in range(20)),
    name="list", layout="col", axis="y", zoom=False, content_h=900.0)
bars = scroll(
    *(label(f"bar {i + 1}", x=i * 90.0, y=0.0, w=80.0, h=40.0) for i in range(24)),
    name="strip", axis="x", zoom=False, content_h=50.0)

planes = view(
    button(name="reset", label="back to the origin", h=32.0),
    panel(plane, panel(tracks, w=220.0), layout="row", weight=1.0),
    panel(bars, h=70.0),
    title="Planes", w=900, h=600, layout="col").open()


def reset() -> None:
    """The plane where it began, at the size its contents have."""
    planes["plane"].set(view_x=0.0, view_y=0.0, view_zoom=1.0)


def moved(tag, *payload) -> None:
    """Where a hand left the plane."""
    if tag == "view":
        print("looking at", *(round(value, 2) for value in payload))


planes["plane"].on_event(moved)
planes["reset"].on_click(reset)
planes["plane"].set(view_x=30.0, view_y=30.0, view_zoom=1.2)

# %% [markdown]
# ## What a drag does
# It is the container's to say. On a time axis a drag selects, with Shift it pans,
# and a press on the ruler sets the cursor. `gestures` is another table: the right
# column has the first two exchanged, and the choice changes it while the window is
# open. The ruler and the waveform of a column move together by `link`.

# %%
take = render(sine(sine(3.0) * 200.0 + 660.0) * (sine(0.5) * 0.4 + 0.4), dur=4.0, channels=1)
TABLES = {
    "as it comes": {},
    "a drag pans": {"drag": "pan", "shift": "select"},
    "a drag pans, Shift sets the cursor": {"drag": "pan", "shift": "locate"},
}


def column(name: str, link: int, gestures: dict) -> dict:
    """A ruler over a waveform of the take."""
    common = {"link": link, "sample_rate": take.sample_rate, "gestures": gestures}
    return panel(
        timeruler(name=f"{name}_ruler", h=20.0, **common),
        waveform(name=f"{name}_wave", data=take.samples, **common),
        layout="col")


drags = view(
    choice(list(TABLES), name="table", index=1, view="segmented", h=32.0),
    panel(column("left", 1, {}), column("right", 2, TABLES["a drag pans"]),
          layout="row", weight=1.0),
    title="A drag", w=900, h=300, layout="col").open()


def choose(index) -> None:
    """Give the right column another table."""
    table = json.dumps(list(TABLES.values())[index])
    for part in ("right_ruler", "right_wave"):
        drags[part].set(gestures=table)


drags["table"].on_event(choose)
drags["left_wave"].on_event(print)
drags["right_wave"].on_event(print)
choose(2)
drags["table"].set(index=2)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    drags.wait()
    session.close()
else:
    print("up - drag and turn the wheel over each; session.close() to end")
