#!/usr/bin/env python3
"""Plugins: what is installed, an effect, its editors and an instrument.

The server loads the CLAP and VST3 plugins of its machine, each in a process of
its own, and a `PluginDef` makes one of them a def: its parameters are controls,
and its instances are nodes like any other.

- what the server found, and how one is picked from it;
- an effect over a tone, moved by its controls;
- its two editors: the window the plugin draws and the one built from its
  parameters;
- an instrument that is **one** node, played by live notes, by a pattern and by
  a lane the server keeps.

It uses the first modulation, delay or reverb and the first instrument it finds.
To name them, and a folder or a file outside the usual ones::

    PLUGIN="part of its name" INSTRUMENT="part of its name" \\
        PLUGIN_PATH=~/plugins python clients/python/examples/plugins/plugins.py

A sampler with nothing loaded is silent, so an instrument worth hearing is one
whose first preset sounds. With no plugins installed there is nothing to hear,
and it says so. Linux only, for now. In a checkout, ``scripts/refresh-bin.sh``
builds the helper the plugins run in.

Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/plugins/plugins.py
"""

# %%
import os
import sys
import time

from clausters import Group, PluginDef, Session, Synth, SynthDef, edit
from clausters.defs.ugens import out, saw
from clausters.errors import CommandError
from clausters.seq import pbind, pseq

#: A folder or a plugin's file to look in, instead of the usual folders.
PATHS = [os.path.expanduser(os.environ["PLUGIN_PATH"])] if os.environ.get("PLUGIN_PATH") else []

session = Session.live().activate()
session.start()
server = session.server

# %% [markdown]
# ## What is installed
# The server looks in the usual folders of each format, or in the ones it is
# given, and remembers what it found. `catalog` is what there is to search: by
# part of a name, by format, by vendor, by kind and by what it does.

# %%
try:
    catalog = server.plugins(*PATHS, timeout=60.0)
    effects = [p for tag in ("modulation", "delay", "reverb")
               for p in catalog.filter(kind="effect", tag=tag)
               if p.has_editor and p.channels == "stereo"]
    instruments = [p for p in catalog.instruments() if p.note_inputs]
except CommandError as error:
    print(f"this server loads no plugins: {error}")
    effects, instruments = [], []
print(f"{len(effects)} effects, {len(instruments)} instruments")

if os.environ.get("PLUGIN"):
    effects = [catalog.find(os.environ["PLUGIN"], kind="effect")]
if os.environ.get("INSTRUMENT"):
    instruments = [catalog.find(os.environ["INSTRUMENT"], kind="instrument")]

# %% [markdown]
# ## An effect
# `inputs` and `outputs` are the buses its ports read and write. The names of
# its parameters as controls are in `controls`, and what each one goes from and
# to is in `parameters`.
#
# The def's name begins with `tmp_`, which keeps it out of the server's data
# folder: it is for this session.

# %%
if effects:
    effect = effects[0]
    print(f"{effect.name} ({effect.format}), {len(effect.parameters)} parameters")
    print("  " + ", ".join(list(effect.controls)[:8]))
    SynthDef("tone", out(4.0, saw(440.0) * 0.06), out(5.0, saw(660.0) * 0.06)).send()
    PluginDef("tmp_effect", effect, inputs=4, outputs=0).send()
    source = Synth("tone")
    voice = Synth("tmp_effect")
    time.sleep(1.0)

# %% [markdown]
# ## Its editors
# The plugin's own window opens on the server's machine. `edit` opens another,
# made of its parameters as any node's is. Both are on the same node: what is
# moved in one is seen in the other.

# %%
editor = None
if effects:
    voice.open_plugin_editor()
    print(voice.query_plugin_editor())
    editor = edit(voice)
    time.sleep(1.0)

# %% [markdown]
# ## An instrument, which is one node
# A pattern whose `instrument` is a **node** plays notes on it, where a def's
# name would make a node for each. `plugin_event` is a note sent by hand: its
# `note_id` is what the note off names.

# %%
if instruments:
    instrument = instruments[0]
    print(f"{instrument.name} ({instrument.format})")
    PluginDef("tmp_keys", instrument).send()
    keys = Synth("tmp_keys")
    server.sync()
    note = {"source": 1, "note_id": 1, "channel": 0, "key": 60}
    keys.plugin_event({"kind": "note_on", **note, "value": 0.3})
    time.sleep(0.5)
    keys.plugin_event({"kind": "note_off", **note, "value": 0.0})
    pbind(instrument=keys, midinote=pseq([72, 74, 76, 79]), dur=0.25, amp=0.3).play()
    time.sleep(1.5)
    print(f"{server.status().synths} nodes")

# %% [markdown]
# ## The same node, from a lane
# An event lane is a list of notes the server keeps and plays by its transport.
# Its positions are samples, and what plays a note can be the plugin's node.

# %%
if instruments:
    SECOND = int(server.query_info().nominal_sample_rate)
    players = Group()
    server.set_transport(0, 2.0)
    server.transport_group(players)
    server.lane_new(3100, players)
    server.lane_set(3100, {"notes": [
        [0, SECOND // 2, {"node": keys.id}, {"key": 64, "velocity": 0.3}, "gate"],
        [SECOND // 2, SECOND, {"node": keys.id}, {"key": 69, "velocity": 0.3}, "gate"],
    ]})
    server.transport_play()
    time.sleep(1.5)
    server.transport_stop()
    server.lane_free(3100)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    if editor:
        editor.wait()
        voice.close_plugin_editor()
    session.close()
else:
    print("up - move the effect in either window, session.close() to end")
