#!/usr/bin/env python3
"""A multitrack's files: what is imported, where its samples are, and saving.

A multitrack holds no samples. Its file says where each source is, and the
window's arrangement with it:

- importing sound files and a MIDI file, as boxes or only as sources;
- the list of sources, and what is known of each: its format and its loudness;
- saving, what a saved file says and what it cannot, and opening it again.

In the window, File, Import does the first of these, and a row of the Sources
panel is dragged onto a track. Needs a display and a sound card. Run it cell by
cell (``# %%``) or whole::

    python clients/python/examples/editors/multitrack_files.py
"""

# %%
import pathlib
import sys

from clausters import Event, Session, open_app, render
from clausters.defs import sine
from clausters.defs.ugens import line, saw
from clausters.document import Multitrack, Source, Span
from clausters.gui.editing import MultitrackFile, MultitrackView
from clausters.seq import EventSequence

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

session = Session.live().activate()
session.gui()

GLIDE, BUZZ = OUT / "multitrack_files_glide.wav", OUT / "multitrack_files_buzz.wav"
render(sine(line(440.0, 660.0, 2.0)) * 0.4, dur=2.0, channels=1, path=GLIDE)
render(saw(330.0) * 0.2, dur=3.0, channels=1, path=BUZZ)
MELODY = OUT / "multitrack_files_melody.mid"
MELODY.write_bytes(EventSequence([
    (beat, Event(midinote=note, sustain=0.4, amp=0.2))
    for beat, note in [(0.0, 72), (0.5, 76), (1.0, 79), (1.5, 84)]]).to_smf())

# %% [markdown]
# ## Importing
# An audio file becomes a box on a track of its own, one under another; a MIDI
# file a box of notes for each of its tracks. A file is read where it is, unless
# `copy` puts one beside the multitrack. With `place=False` it only becomes a
# source, to be placed after.

# %%
saved = MultitrackFile()
saved.save(OUT / "multitrack_files.clmt")
editor = open_app(saved, title="Imported")
editor.import_audio(GLIDE, at=0.0)
editor.import_midi(MELODY, at=0.0)
editor.import_audio(GLIDE, copy=True, at=2.5, track=editor.multitrack.tracks[0])
buzz = editor.import_audio(BUZZ, place=False)[0]

editor.add_notes_track()
editor.add_notes(editor.multitrack.tracks[-1], 0.0, 4.0)

# %% [markdown]
# ## The sources
# The Sources panel lists them, used or not. What a file is, `file_info` reads from
# its header; its peaks and its loudness are measured when they are asked for.

# %%
editor.show_panel("sources")
editor.place(buzz, at=1.0)
info = editor.file_info(buzz)
print(info["name"], info["container"], info["sample_format"], info["rate"], info["seconds"])
measured = editor.analyze(buzz)
print(f"peak {measured['channels'][0]['peak']:.3f}, "
      f"{measured['loudness']['integrated']:.1f} LUFS")
editor.save()

# %% [markdown]
# ## What a saved file says
# It is read without a window. Each source has a location, and a path in it is
# relative to the file, so a folder can be moved whole.

# %%
reopened = MultitrackFile.open(OUT / "multitrack_files.clmt")
for id, source in sorted(reopened.sources.items()):
    print(f"source {id}: {source.location['at']} {source.location.get('path', '')}")
for track in reopened.multitrack.tracks:
    for region in track.active_take_lane.regions:
        print(f"{region.position:5.2f}  {track.name}: {region.name} ({region.length:.1f} s)")

# %% [markdown]
# ## What is not in it
# A source can be **volatile**: samples only in a server's memory. The file keeps
# its boxes, and what they look at is gone when it is opened. `dangling` is a
# source the multitrack names and the table has not. A program asks both before it
# trusts a file to be complete.
#
# The arrangement of a window, such as the height of a track, is beside the
# multitrack in the same file: it is how it is looked at.

# %%
sketch = Multitrack()
track = sketch.tracks.add("not recorded yet")
looked_at = MultitrackView(name="sketch", visible=Span(0.0, 8.0), quant=1.0)
looked_at.track_view(track).height = 96.0
partial = MultitrackFile(multitrack=sketch, views=[looked_at])
partial.sources[1] = Source.volatile()
partial.save(OUT / "multitrack_files_sketch.clmt")

again = MultitrackFile.open(OUT / "multitrack_files_sketch.clmt")
print(f"volatile {again.volatile()}, dangling {again.dangling()}, "
      f"{again.views[0].name!r} {again.views[0].track(again.multitrack.tracks[0]).height:.0f} high")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("up - drag a source onto a track; session.close() to end")
