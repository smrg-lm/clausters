#!/usr/bin/env python3
"""How a window looks: its colors, its text, and a picture of its own.

The host draws everything from one table of colors and sizes, a theme, and any part
of a window can have another:

- themes: the host's, an application's, a group's, one control's;
- text: its size, its lines, its side, and the alphabets it is written in;
- a canvas, whose picture is a shader the program sends.

Needs a display. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/panels/style.py
"""

# %%
import math
import sys
import time

from clausters import Session
from clausters.defs import Bus
from clausters.gui import (Theme, button, canvas, choice, knob, label, panel, slider, text, toggle,
                           view)

session = Session.live().activate()
gui = session.gui()

# %% [markdown]
# ## Themes
# A theme names colors and sizes, and what it leaves out it takes from the one
# around it. The host's is for every window. One laid for an application is for the
# windows whose `keys` say it, and answers what it came to. A panel's `theme` is for
# what is inside, and a control's `color` for that control.

# %%
gui.theme({"accent": "#e08840", "accent_dim": "#8a5428", "hilite": "#f0a060"})
DECK = Theme.parse("""
name = "Deck"
[theme]
series_2 = "#c0b040"
[metrics]
pad = 8
gap = 8
[dark]
background = "#14100c"
[light]
background = "#fbf6ef"
""")
laid = gui.lay_theme(DECK, scope="deck")
print(laid["name"], laid["look"], laid["theme"]["accent"], laid["metrics"]["pad"])

COOL = {"accent": "#4090e0", "accent_dim": "#285a8a", "hilite": "#60b0f0", "panel": "#10141cbf"}
NESTED = {"panel": "#0a0d12", "text": "#8098b0"}


def controls(tag: str) -> dict:
    """A row of controls, in the colors that reach it."""
    return panel(label(tag, w=180.0), slider(label="amp", value=0.6),
                 knob(label="freq", min=20.0, max=2000.0, value=440.0),
                 toggle(label="on", value=True), layout="row")


themed = view(
    controls("the host's"),
    panel(controls("a group's"), panel(controls("one inside it"), layout="col", theme=NESTED),
          name="group", layout="col", theme=COOL),
    panel(label("a control's", w=180.0), slider(name="a", label="a", value=0.3, color="#e04060"),
          slider(label="b", value=0.5, color="#40c080"),
          slider(label="c", value=0.7, color="series_2"), layout="row"),
    panel(panel(label("rounded", w=110.0), toggle(label="on", value=True), layout="row", radius=10.0),
          panel(label("faded", w=110.0), slider(label="amp", value=0.4),
                name="faded", layout="row", radius=10.0, opacity=0.35), layout="row"),
    title="Themes", w=800, h=520, layout="col", keys="deck").open()

themed["group"].set(theme='{"accent": "#b060e0", "accent_dim": "#6a3a8a", "panel": "#161020bf"}')
themed["a"].set(color="#40d0d0")
themed["faded"].set(opacity=0.6)

# %% [markdown]
# ## Text
# `text_size` is a multiple of the size the interface is written in, `wrap` breaks a
# label into lines and `align` says to which side. A label that does not fit is cut
# short. The host writes any alphabet, and a line can have two that run opposite
# ways.

# %%
LOREM = ("a wrapped label lays its words out on their own measured width, drops the lines that "
         "overflow its rect, and aligns each line start, center or end")

written = view(
    label(name="title", text="title", text_size=3.0, align="center", h=40.0),
    panel(*(label(f"{size} times", text_size=size) for size in (1.0, 1.5, 2.0, 3.0)), layout="row", h=48.0),
    panel(*(label(LOREM, wrap=True, align=side) for side in ("start", "center", "end")),
          layout="row"),
    panel(label("canción, año, ¿qué? ¡olé! crème brûlée, Grüße"), label("مرحبا بالعالم"),
          label("שלום עולם"), label("नमस्ते दुनिया, किताब"),
          text(name="mixed", value="play שלום twice, then stop", label="a field"),
          layout="col", h=180.0),
    panel(slider(label="a deliberately long slider label", value=0.4),
          knob(label="cutoff", value=0.3, text_size=2.0), button(label="a very wordy button face"),
          choice(["sine", "sawtooth"], label="wave", text_size=2.0), layout="row"),
    title="Text", w=800, h=640, layout="col").open()
written["title"].set(text="set while it is open", text_size=2.0)

# %% [markdown]
# ## A picture of its own
# A `canvas` runs a shader in WGSL: a function from a point to its color. `u.time`
# is the host's, and `u.params` are four values that are set from here or read from
# a control bus on every frame, which is how a picture follows what sounds.

# %%
SHADER = """
fn shade(uv: vec2<f32>, frag: vec4<f32>) -> vec4<f32> {
    let p = uv * 2.0 - vec2<f32>(1.0, 1.0);
    let d = length(p);
    let ring = sin(d * 14.0 - u.time * 3.0 + u.params.x * 6.2831);
    let color = vec3<f32>(0.5 + 0.5 * ring, u.params.y, 0.5 + 0.5 * sin(u.time + uv.x * 3.0));
    return vec4<f32>(color * (1.0 - 0.5 * d), 1.0);
}
"""

green = Bus.control()
drawn = view(canvas(name="shader", shader=SHADER, buses=[-1, green.index]),
             title="A canvas", w=400, h=400).open()
for step in range(40):
    drawn["shader"].set(param0=0.5 + 0.5 * math.sin(step * 0.1))
    green.set(0.5 + 0.5 * math.cos(step * 0.15))
    time.sleep(0.04)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    themed.wait()
    session.close()
else:
    print("up - themed['a'].set(color=...); session.close() to end")
