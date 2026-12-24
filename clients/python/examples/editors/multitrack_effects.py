#!/usr/bin/env python3
"""Effects in the multitrack: a chain on a track, on a box and on the master.

A track, a box and the master each have a **chain** of effects: what the box
plays, then its track's, then the master's, each effect working on what the
one before it made. An effect is a def the server holds -- a SynthDef here,
and a FaustDef, a GraphDef or a hosted plugin's def alike -- whose ``in`` and
``out`` controls name the bus it reads and the one it writes in place; its
other controls are what its panel sets. Every change of a chain is one entry
of the history, and the chains are saved with the multitrack.

The script sends four effects, a low-pass filter (``darken``), an echo
(``echo``), a ducker (``duck``) and an equalizer (``tone``), renders a take of
a chord and one of pulses and places each on a track. Then, as a script: the filter on the
chord's track, its cutoff set; the echo on the box; a copy of the track's chain
on the master; the ducker after the filter, listening to the pulses' track; the equalizer on
the pulses' track. View > Effects (``Alt+E``) shows the
panel right of the tracks.

What to do in the window:

- **Choose a chain** at the top of the Effects panel: the master, the track,
  or the box held (click the box first).
- **Move a control** of the effect chosen: the filter's *freq*, the echo's
  *mix*. It is heard as it moves, and Ctrl+Z takes it back.
- **Bypass** the filter: the chord is bright again, with no click.
- **Choose what the ducker listens to**: with *duck* chosen, *Sidechain* at
  *Its own input* leaves the chord steady, and at *Track: ...* the pulses
  lower it again. Mute the pulses' track: the chord goes on being lowered.
  **Gain reduction** shows how much, in dB, down from the top.
- **Drag a point of the equalizer's curve**: choose the pulses' track at the
  top of the panel. Across is the band's frequency, up and down its gain, and
  the wheel over a point its width; the sliders under it move with it, what the
  equalizer is given is drawn behind while it plays, and Ctrl+Z takes a drag
  back whole.
- **Insert** from the browser: choose a row (the kind first, then a tag or a
  family) and press *Insert*, or double click it.
- **Up**, **Down** and **Remove** reorder and take out the effect chosen;
  **Copy settings** and **Paste settings** carry its values to another of
  the same def.
- **A curve over a control**: the secondary button over the track offers
  *Add darken freq Curve* beside the strip's curves; draw on it, and the
  filter follows it as the multitrack plays.

Run it as a script (``python multitrack_effects.py``) or cell by cell
(``# %%``). Needs a display and a GPU adapter.
"""

# %%
import os
import sys

from clausters import Session, SoundFile, Synth, open_app
from clausters.defs import SynthDef, out
from clausters.defs.ugens import (
    amplitude, b_hi_shelf, b_low_shelf, b_peak_eq, comb_c, control, decay2,
    impulse, in_, lpf, out_ctl, replace_out, sine,
)
from clausters.gui.editing import MultitrackFile

SR = 48_000.0
TAKE_DUR = 4.0
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "out")
os.makedirs(OUT, exist_ok=True)

# %% [markdown]
# ## Four effects
# Each reads the bus its ``in`` names and writes the one its ``out`` names in
# place: that is what makes a def an effect to the catalog. Its other
# controls say how they are drawn, which is how its panel draws them; its
# ``metadata`` says what it does, which the browser's tags read.

# %%
def effects(server) -> None:
    darken = SynthDef("darken", replace_out(
        control("out"),
        lpf(in_(control("in")),
            control("freq", 1200.0, min=200.0, max=8000.0, warp="exp", unit="Hz"))))
    darken.metadata = {"tags": ["filter"]}
    darken.send(server)
    dry = in_(control("in"))
    echo = SynthDef("echo", replace_out(
        control("out"),
        dry + comb_c(dry, 0.25, 2.0, max_delay=0.5) * control("mix", 0.4, min=0.0, max=1.0)))
    echo.metadata = {"tags": ["delay"]}
    echo.send(server)
    # a second input, by the control named `sidechain`: what it listens to
    level = amplitude(in_(control("sidechain")), 0.005, 0.15)
    over = 1.0 + level * control("amount", 20.0, min=0.0, max=60.0)
    # and what it takes away, in dB, said on the bus of the control named
    # `reduction`: the panel shows it as a meter
    duck = SynthDef("duck", replace_out(control("out"), in_(control("in")) / over),
                    out_ctl(control("reduction"), over.ampdb() * -1.0))
    duck.metadata = {"tags": ["dynamics"]}
    duck.send(server)
    # an equalizer says which band each control is of, and which part of it:
    # the panel draws the bands' curve, with a point for each
    def freq(name, at, band):
        return control(name, at, min=30.0, max=16000.0, warp="exp", unit="Hz", band=band)

    def gain(name, band):
        return control(name, 0.0, min=-18.0, max=18.0, unit="dB", band=band)

    low = b_low_shelf(in_(control("in")), freq("low_freq", 200.0, "low freq low_shelf"),
                      1.0, gain("low_db", "low gain"))
    mid = b_peak_eq(low, freq("mid_freq", 1300.0, "mid freq peak"),
                    control("mid_rq", 0.7, min=0.1, max=2.0, band="mid rq"),
                    gain("mid_db", "mid gain"))
    tone = SynthDef("tone", replace_out(
        control("out"),
        b_hi_shelf(mid, freq("high_freq", 5000.0, "high freq high_shelf"),
                   1.0, gain("high_db", "high gain"))))
    tone.metadata = {"tags": ["eq"]}
    tone.send(server)


# %% [markdown]
# ## Two takes on disk
# A chord of three tones and a pulse twice a second, written in
# `examples/out/`.

# %%
def gentake(name: str, expr, secs: float = TAKE_DUR) -> str:
    """Render ``expr`` for ``secs`` seconds offline, write it in ``out/``,
    and hand back the file's path."""
    session = Session.nrt()          # beats == seconds
    server = session.server
    SynthDef(name, out(0.0, expr)).send(server)
    node = Synth(name, server=server)
    server.send_bundle_after(secs, ("/node_free", node.id))
    stats = session.render(sample_rate=SR, channels=1)
    path = os.path.join(OUT, f"multitrack_effects-{name}.wav")
    SoundFile.write(path, list(stats.samples), 1, SR, sample_format="float")
    return path


CHORD = gentake("chord", (sine(523.25) + sine(659.25) + sine(783.99)) * 0.2)
PULSE = gentake("pulse", sine(1318.5) * decay2(impulse(2.0), 0.005, 0.2) * 0.4)

# %% [markdown]
# ## The multitrack, and its chains
# The effects sent to the session's server, which keeps them where the
# multitrack's engine finds them; each take placed on a track.

# %%
saved = MultitrackFile()
saved.save(os.path.join(OUT, "multitrack_effects.clmt"))

session = Session.live()
effects(session.server)
session.gui()          # the host, which holds the multitrack
editor = open_app(saved, title="effects")

chord, pulse = editor.import_audio([CHORD, PULSE], place=False)
editor.place(chord, at=0.5)
editor.place(pulse, at=0.5)
track, pulses = editor.multitrack.tracks
box = track.take_lanes[0].regions[0]

# %% [markdown]
# ## Chains, by a script
# The filter on the track, its cutoff low; the echo on the box; the track's
# chain copied to the master. Each is one entry of the history. What the filter
# is set to is kept as a preset of its def, which any effect of that def takes
# by its name, here and in the panel.

# %%
editor.insert_effect("darken", owner=track)
darken = track.effects[0].id
editor.set_effect(darken, "freq", 600.0, owner=track)
editor.insert_effect("echo", owner=box)
editor.copy_effects("master", owner=track)
editor.save_preset(darken, "muffled", owner=track)
editor.set_effect(darken, "freq", 3000.0, owner=track)
editor.load_preset(darken, "muffled", owner=track)
print(editor.presets("darken"), track.effects[0].values)
print([e.def_name for e in track.effects], [e.def_name for e in box.effects],
      [e.def_name for e in editor.multitrack.master.effects])

# %% [markdown]
# ## A sidechain
# The ducker on the chord's track listens to the pulses' track: the chord goes
# down at each pulse. The pulses' track is sent to a bus of its own for it,
# before its fader, so muting that track leaves the chord as it is.

# %%
editor.insert_effect("duck", owner=track)
editor.set_sidechain(track.effects[-1].id, track=pulses, owner=track)
print(pulses.sends, track.effects[-1].sidechain)

# %% [markdown]
# ## An equalizer
# On the pulses' track, its middle band up: the panel draws the curve its
# controls make, and a point dragged there sets them as this does.

# %%
editor.insert_effect("tone", owner=pulses)
editor.set_effect(pulses.effects[0].id, "mid_db", 9.0, owner=pulses)

editor.show_panel("effects")
editor.show_effects(track)
editor.transport.play()

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("open -- choose a chain in the Effects panel and move its controls")
