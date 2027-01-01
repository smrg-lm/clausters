#!/usr/bin/env python3
"""An instrument that runs by itself: a bundle written, and opened with no program.

A **bundle** is a folder with what an instrument is made of: its defs, its window
and the messages that start it. A program writes it once. After that the GUI host
opens it with a server inside, and a page mounts it as an element, and neither runs
any Python:

- a bundle described: its names, its def, its window, how it starts;
- its files, all of them text;
- the host on that folder alone.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/panels/bundle.py
"""

# %%
import pathlib
import subprocess
import sys
import time

from clausters.bundle import Bundle
from clausters.defs import SynthDef, control, out, sine
from clausters.defs.ugens import out_ctl
from clausters.gui import knob, meter, toggle, view

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"

# %% [markdown]
# ## What it is made of
# `param` is a value whoever opens it can give; `node` and `bus` are ids each
# opened one is given for itself, which is why two can sound at once. They are used
# by name in the window and in the messages. A def takes its buses as controls.

# %%
bundle = Bundle("slow-tone")
freq = bundle.param("freq", float, default=440.0, min=220.0, max=880.0)
title = bundle.param("title", str, default="A slow tone")
slow = bundle.bus("slow")
node = bundle.node("tone")

swell = sine(0.5) * 0.4 + 0.5
bundle.synthdef(SynthDef("tone", out(0, sine(control("freq", 440.0)) * swell * 0.2),
                         out(1, sine(control("freq", 440.0)) * swell * 0.2),
                         out_ctl(control("slow_bus", 0.0), swell)))
bundle.gui(view(
    knob(id=2, label="freq", min=220.0, max=880.0, value=freq, bind=["/node_set", node, "freq"]),
    meter(slow, rate="control", min=0.0, max=1.0, label="swell", w=64.0, id=3),
    toggle(id=4, label="play", value=True, bind=["/node_run", node]),
    title=title, w=420, h=220, layout="row"))
bundle.boot(["/synth_new", "slow-tone.tone", node, 0, 0, "freq", freq, "slow_bus", slow])
bundle.preset("high", freq=880.0)

# %% [markdown]
# ## Its files
# `files` has the whole folder in memory and `write` puts it on the disk. The
# ``index.js`` among them makes it an element of a page: a page that imports it
# writes ``<slow-tone freq="660"></slow-tone>``.

# %%
for path, text in bundle.files().items():
    print(f"{path}: {len(text)} characters")
folder = OUT / "bundle"
bundle.write(str(folder))

# %% [markdown]
# ## Opened
# ``clausters-gui --standalone <name> --data-dir <folder>`` is the instrument: the
# server is in the same program, and this one could end. The command is the client's,
# beside its Python.

# %%
command = pathlib.Path(sys.executable).with_name("clausters-gui")
running = subprocess.Popen([command, "--standalone", "slow-tone", "--data-dir", folder])
time.sleep(2.0)
print("it runs" if running.poll() is None else f"it ended: {running.returncode}")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    running.terminate()
    running.wait()
else:
    print("up - close its window, or running.terminate() to end")
