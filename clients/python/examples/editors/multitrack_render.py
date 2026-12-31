#!/usr/bin/env python3
"""Rendering a multitrack: a mixdown, a frozen track and an offline process.

A render plays the multitrack offline, the same score the transport plays,
and writes what it heard to files. What it plays (the session, a range, some
tracks, some regions), where it listens (a box's output, a track's after its
effects, the master) and where the files land (a file, a file per track, a
new track, in place) are three choices of one form, File > Render...; the
usual ones have a name of their own:

- **Mixdown** (File > Export > Mixdown...): the master, to one file.
- **Freeze** (the ``F`` toggle in a track's header): the track plays a render
  of itself, after its effects, and keeps its regions and its effects as they
  are, which unfreezing plays again.
- **Process** (the box's *processes* chain in the Effects panel): effects
  rendered into what a box reads, over the source it read before its first
  process. A list changed later renders again from that source, so nothing
  is rendered twice over itself.

The audio editor renders a take the same way: Process > Processes shows the
same browser and chain right of the take, heard on it as it plays, and Apply
renders that list over the selection.

The script sends a low-pass filter (``darken``), renders a take of a chord,
places it on a track and then, as a script: the mixdown, written in
``examples/out/``, and again at 44.1 kHz in 16 bits with its dither; the filter applied to the box as a process, its cutoff
low; the track frozen; the mixdown opened in the audio editor and the
filter applied to it there. Every render that changes the multitrack or the
take is one entry of its history.

What to do in the windows:

- **Play** the multitrack: the track plays its frozen render, the box
  darker than the chord in the mixdown.
- **Unfreeze** the track (``F`` in its header) and freeze it again; Ctrl+Z
  takes back each.
- Unfrozen, move the filter's *freq* in the box's *processes* chain, which
  the **Effects panel** shows: each move renders the box again from its
  source.
- In the **audio editor**, select a part of the mixdown, switch **Hear** on,
  play it and move the filter in the Processes panel, then stop and press
  Apply.

Run it as a script (``python multitrack_render.py``) or cell by cell
(``# %%``). Needs a display and a GPU adapter.
"""

# %%
import os
import sys

from clausters import Session, SoundFile, Synth, open_app
from clausters.defs import SynthDef, out
from clausters.defs.ugens import control, in_, lpf, replace_out, sine
from clausters.document import Effect
from clausters.gui.editing import MultitrackFile

SR = 48_000.0
TAKE_DUR = 4.0
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "out")
os.makedirs(OUT, exist_ok=True)

# %% [markdown]
# ## An effect
# It reads the bus its ``in`` names and writes the one its ``out`` names in
# place, which makes it an effect to the catalog, a process as much as an
# insert of a chain.

# %%
def effects(server) -> None:
    darken = SynthDef("darken", replace_out(
        control("out"),
        lpf(in_(control("in")),
            control("freq", 1200.0, min=200.0, max=8000.0, warp="exp", unit="Hz"))))
    darken.metadata = {"tags": ["filter"]}
    darken.send(server)


# %% [markdown]
# ## A take on disk
# A chord of three tones, written in `examples/out/`.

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
    path = os.path.join(OUT, f"multitrack_render-{name}.wav")
    SoundFile.write(path, list(stats.samples), 1, SR, sample_format="float")
    return path


CHORD = gentake("chord", (sine(523.25) + sine(659.25) + sine(783.99)) * 0.2)

# %% [markdown]
# ## The multitrack
# The effect sent to the session's server, which keeps it where the
# multitrack's engine finds it; the chord placed on a track.

# %%
saved = MultitrackFile()
saved.save(os.path.join(OUT, "multitrack_render.clmt"))

session = Session.live()
effects(session.server)
session.gui()          # the host, which holds the multitrack
editor = open_app(saved, title="render")

chord = editor.import_audio([CHORD], place=False)[0]
editor.place(chord, at=0.5)
track = editor.multitrack.tracks[0]
box = track.take_lanes[0].regions[0]

# %% [markdown]
# ## Renders, by a script
# The mixdown writes a file and changes nothing; the freeze and the process
# are each one entry of the history.

# %%
MIX = os.path.join(OUT, "multitrack_render-mix.wav")
print(editor.mixdown(MIX, tail=0.5)["files"])
# the same mix as an audio CD holds it, which the form asks as this does
print(editor.mixdown(os.path.join(OUT, "multitrack_render-cd.wav"), tail=0.5,
                     sample_rate=44_100, format="int16", dither="shaped")["files"])
editor.process(box, [Effect("darken", values={"freq": 600.0})])
print([(e.def_name, e.values) for e in box.processes])
editor.freeze(track)
print("frozen:", track.frozen)

editor.show_panel("effects")
editor.show_effects(box, processes=True)   # the box's processes, as the hand chooses them

# %% [markdown]
# ## The mixdown in the audio editor
# The same filter, applied to the whole take from the editor's own list of
# processes, which its panel shows.

# %%
audio = open_app(SoundFile.open(MIX), title="mixdown")
audio.select_all()                         # a process acts on what is selected
audio.process([Effect("darken")])
audio.show_panel("processes")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    audio.wait()
    session.close()
else:
    print("open -- play the multitrack, and apply the processes in the audio editor")
