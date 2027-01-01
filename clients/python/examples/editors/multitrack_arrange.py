#!/usr/bin/env python3
"""Arranging a multitrack: takes, sections, tempo, curves, and what is recorded.

What is done to a multitrack once its boxes are there:

- several takes on one track, and the best of each brought up;
- sections, named and copied whole;
- a box stretched and transposed;
- tempo and meter, a metronome;
- curves cut into regions, snapshots of the mixer, a track kept as a template;
- tracks armed to record audio and notes, and where they begin and end.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/editors/multitrack_arrange.py
"""

# %%
import pathlib
import sys
import time

from clausters import Session, open_app, render
from clausters.defs import sine
from clausters.gui.editing import MultitrackFile

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

session = Session.live().activate()
session.gui()

# %% [markdown]
# ## Takes on one track
# Two recordings of the same thing, on two tracks. `collapse_tracks` makes them
# the lanes of one, and the first lane is what is heard. `promote` brings a span
# of another lane up to it.

# %%
pulse = sine(2.0) * 0.5 + 0.5
ONE, TWO = OUT / "multitrack_arrange_1.wav", OUT / "multitrack_arrange_2.wav"
render((sine(659.25) + sine(783.99)) * pulse * 0.15, dur=6.0, channels=1, path=ONE)
render((sine(880.0) + sine(1046.5)) * pulse * 0.15, dur=6.0, channels=1, path=TWO)

saved = MultitrackFile()
saved.save(OUT / "multitrack_arrange.clmt")
editor = open_app(saved, title="An arrangement")
multitrack = editor.multitrack
editor.place(editor.import_audio([ONE, TWO], place=False), at=0.0)
editor.collapse_tracks(list(multitrack.tracks))

track = multitrack.tracks[0]
editor.promote(track.take_lanes[1], 2.0, 3.0)
print([(region.position, region.length) for region in track.take_lanes[0].regions])

# %% [markdown]
# ## Sections
# A section is a span of time with a name, over every track. Copied, all that is
# under it goes along.

# %%
editor.add_section(0.0, 3.0, "verse")
editor.add_section(3.0, 6.0, "chorus")
editor.copy_section(multitrack.sections[0], 6.0)
print([(section.name, section.start, section.end) for section in multitrack.sections])
editor.show_panel("arrange")

# %% [markdown]
# ## Stretched and transposed
# A box stretched keeps its pitch, and one transposed its length. What is heard
# while it plays is computed as it goes; `render` with the `offline` tier does it
# as well as it can be done and puts the file on a new track.

# %%
phrase = OUT / "multitrack_arrange_3.wav"
render(sine(sine(0.5) * 110.0 + 660.0) * pulse * 0.2, dur=3.0, channels=1, path=phrase)
take = editor.import_audio([phrase], place=False)
editor.place(take * 2, at=0.0)
slow, high = (track.active_take_lane.regions[0] for track in multitrack.tracks[1:3])
editor.stretch(1.5, regions=[slow])
editor.transpose(5, regions=[high])
editor.keep_formants(True, regions=[high])
print(f"{slow.length:.2f} s at its pitch, and {high.pitch} semitones up")
editor.render(scope="regions", regions=[slow], tap="clip", destination="new_track",
              tier="offline")

# %% [markdown]
# ## Tempo and meter
# Each change has its place, and a tempo can be gone to gradually. The boxes stay
# where they are in time: the ruler, the grid and the metronome follow.

# %%
editor.set_tempo(2.0, 0.0)
editor.set_meter(3, 4, 0.0)
editor.set_tempo(1.5, 24.0)
editor.set_tempo(2.0, 12.0, ramp=True)
editor.set_meter(4, 4, 24.0)
editor.metronome()
editor.transport.play(0.0)
time.sleep(1.5)
editor.transport.stop()
editor.metronome()

# %% [markdown]
# ## Curves, snapshots and templates
# A span of a curve can be a region too, copied and linked so that the copies
# share their shape. A trim is a second curve that moves the first. A snapshot is
# the mixer as it was, and all of it or a part is recalled. The automation mode
# says what a fader does to its curve while it plays.

# %%
curve = track.automation.add("gain", [(0.0, 1.0), (1.0, 0.6), (2.0, 1.0), (9.0, 1.0)])
editor.add_trim(curve)
editor.make_curve_region(curve, 0.0, 2.0)
editor.copy_curve_regions(curve.regions, 6.0)
editor.link_curve_regions(curve.regions)

track.level = 0.5
editor.take_snapshot("half")
track.level = 1.0
editor.recall_snapshot(multitrack.snapshots[0], ["level"])
print("the level again:", track.level)
editor.save_template(track, OUT / "multitrack_arrange.cltrack")
editor.automation_mode("touch", [track])

# %% [markdown]
# ## Ready to record
# A track records inputs of the sound card, or the notes of a keyboard when it has
# an instrument. It records while it plays and the transport's record button is
# on, between the punch points if there are any, after a bar counted in.

# %%
voice = multitrack.tracks.add("voice")
editor.record_inputs(voice, [0])
keys = multitrack.tracks.add("keys")
keys.instrument = "default"
editor.monitor(keys, "auto")
editor.punch(1.0, 3.0)
editor.count_in(1)
editor.arm(voice)
editor.arm(keys)
print("armed:", [armed.name for armed in editor.armed], "punch:", multitrack.punch)
editor.verb("view_all")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("up - play, and move the fader in Touch; session.close() to end")
