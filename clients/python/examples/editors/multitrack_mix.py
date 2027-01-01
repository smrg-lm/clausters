#!/usr/bin/env python3
"""Mixing a multitrack: buses, effects, links, and the mix as a file.

Every track has a strip with its level, its pan, its sends and its effects, and
so has the master. A mixer is those strips side by side, and all of it is data
the program has too:

- a bus with a reverb, fed by two tracks;
- effects, which are defs of the server: on a track, on one box, with their
  presets, and one that listens to another track;
- tracks linked, and a fader over several;
- the mix written to a file, a track frozen, and a process over one box.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/editors/multitrack_mix.py
"""

# %%
import pathlib
import sys
import time

from clausters import Session, SynthDef, open_app, render
from clausters.defs import control, in_, sine
from clausters.defs.ugens import (amplitude, comb_c, decay2, impulse, lpf, out_ctl,
                                  replace_out)
from clausters.document import Effect
from clausters.gui.editing import MultitrackFile

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

session = Session.live().activate()
session.gui()

# %% [markdown]
# ## Effects are defs
# An effect is a def that reads the bus `in` and writes over the bus `out`. Its
# other controls are its parameters, drawn as the def says. The tag says where the
# menus list it. A `sidechain` is one more bus to read, and a `reduction` one to
# write with how much is being taken away, which the strip shows.

# %%
dry = in_(control("in"))

reverb = SynthDef("mix_reverb", replace_out(control("out"), (
    comb_c(dry, 0.05, 1.8, max_delay=0.1) + comb_c(dry, 0.037, 1.6, max_delay=0.1)
) * control("mix", 0.5, min=0.0, max=1.0)))
reverb.metadata = {"tags": ["reverb"]}

darken = SynthDef("mix_darken", replace_out(control("out"), lpf(
    dry, control("freq", 1200.0, min=200.0, max=8000.0, warp="exp", unit="Hz"))))
darken.metadata = {"tags": ["filter"]}

over = 1.0 + amplitude(in_(control("sidechain")), 0.005, 0.15) * control("amount", 20.0, min=0.0, max=60.0)
duck = SynthDef("mix_duck", replace_out(control("out"), dry / over),
                out_ctl(control("reduction"), over.ampdb() * -1.0))
duck.metadata = {"tags": ["dynamics"]}

for sdef in (reverb, darken, duck):
    sdef.send()

# %% [markdown]
# ## Two tracks, and a bus for both
# `new_bus` makes a bus with a track of its own and a send to it from the track
# given; `add_send` sends from another, here before its fader. The bus's track has
# the reverb.

# %%
CHORD, PULSE = OUT / "multitrack_mix_chord.wav", OUT / "multitrack_mix_pulse.wav"
render((sine(523.25) + sine(659.25) + sine(783.99)) * 0.12, dur=4.0, channels=1, path=CHORD)
render(sine(1318.5) * decay2(impulse(2.0), 0.005, 0.2) * 0.3, dur=4.0, channels=1, path=PULSE)

saved = MultitrackFile()
saved.save(OUT / "multitrack_mix.clmt")
editor = open_app(saved, title="A mix")
editor.place(editor.import_audio([CHORD, PULSE], place=False), at=0.0)
chord, pulse = editor.multitrack.tracks

editor.new_bus(chord, name="Reverb")
bus = editor.multitrack.buses[0]
space = editor.multitrack.tracks[2]
editor.insert_effect("mix_reverb", owner=space)
editor.add_send(pulse, bus.id, tap="pre_fader", level=0.7)
editor.multitrack.master.level = 0.8
editor.show_panel("mixer")
print("sends:", chord.sends, pulse.sends)

# %% [markdown]
# ## A chain, its presets and its sidechain
# A track, a box and the master have a chain each. An effect is set by the name of
# its control, and a set of values kept as a preset for any other of its kind. One is
# copied to another chain, and replaced by another def where it stands, as the menu of
# an effect in its strip does. The duck takes the chord down each time the other track sounds.

# %%
editor.insert_effect("mix_darken", owner=chord)
dark = chord.effects[0].id
editor.set_effect(dark, "freq", 600.0, owner=chord)
editor.save_preset(dark, "muffled", owner=chord)
editor.set_effect(dark, "freq", 3000.0, owner=chord)
editor.load_preset(dark, "muffled", owner=chord)
print(editor.presets("mix_darken"), chord.effects[0].values)

editor.copy_effect(dark, owner=chord)
editor.paste_effect(owner=pulse)
print("copied:", pulse.effects[0].values)
editor.replace_effect(pulse.effects[0].id, "mix_reverb", owner=pulse)

editor.insert_effect("mix_duck", owner=chord)
editor.set_sidechain(chord.effects[-1].id, track=pulse, owner=chord)
editor.show_panel("effects")
editor.show_effects(chord)

editor.transport.play(0.0)
time.sleep(1.5)
pulse.soloed = True
time.sleep(1.0)
pulse.soloed = False
editor.transport.stop()

# %% [markdown]
# ## Faders that go together
# A link is tracks that share what is done to one: a move of a fader moves the
# others by as much. A VCA is a fader over several that leaves theirs where they
# are, and has curves like any track, here a fade at the end.

# %%
editor.make_link([chord, pulse], name="Pair")
chord.level = 0.5
print(f"chord {chord.level:.2f}, pulse {pulse.level:.2f}")
editor.make_vca([chord, pulse])
over_both = editor.multitrack.tracks[3]
over_both.automation.add("gain", [(0.0, 1.0), (3.0, 1.0), (4.0, 0.0)])

# %% [markdown]
# ## The mix, as a file
# What plays is rendered offline, as 32-bit floats or as anything a sound file
# can be, with a tail for the reverb. `freeze` renders a track, its effects
# included, and plays the file in its place until it is thawed. `process` puts
# effects over what a box holds, before its chain, and renders them.

# %%
print(editor.mixdown(OUT / "multitrack_mix.wav", tail=0.5)["files"])
print(editor.mixdown(OUT / "multitrack_mix_cd.wav", tail=0.5,
                     sample_rate=44_100, format="int16", dither="shaped")["files"])

box = pulse.active_take_lane.regions[0]
editor.process(box, [Effect("mix_darken", values={"freq": 900.0})])
print([(effect.def_name, effect.values) for effect in box.processes])
editor.freeze(chord)
print("frozen:", chord.frozen)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("up - move a fader, or a control of an effect; session.close() to end")
