#!/usr/bin/env python3
"""The multitrack: tracks and boxes of audio and notes, written, edited and
played.

A `Multitrack` is data: tracks, their take lanes, and on them regions, each a
window onto a source. A program writes one and `open_app` opens it in the
multitrack editor, which edits that same one:

- tracks, regions, levels, colors and curves, written from here;
- what a region looks through to: a file, pieces of files joined, a sequence of
  notes;
- edits made to the data, which the window shows, with one undo for both;
- edits made through the editor, as its menus make them;
- a box of notes opened on its roll.

In the window: drag a box to move it and its edges to trim it, Ctrl and a drag
selects a span, S cuts at the cursor, the space bar plays, Ctrl+Z undoes, and a
double click opens what a box holds. ``multitrack_files.py`` has the files,
``multitrack_mix.py`` the mixer and ``multitrack_arrange.py`` the arranging; the
editor's manual has the rest.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/editors/edit_multitrack.py
"""

# %%
import pathlib
import sys
import time

from clausters import Event, Session, open_app, render
from clausters.defs import Env, env_gen, sine
from clausters.defs.ugens import line, pink_noise, saw
from clausters.document import Area, Content, Multitrack, Source
from clausters.gui.editing import MultitrackFile
from clausters.seq import EventSequence

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

SR = 48_000.0
DUR = 2.0
FRAMES = int(DUR * SR)

session = Session.live().activate()
session.gui()

# %% [markdown]
# ## The sources
# A multitrack names its sources by number, and a table of the file says what each
# one is: a sound file, a list of spans of other sources with a fade at each seam,
# or a sequence of events. The same source can be under many boxes, which copies
# nothing.

# %%
fading = env_gen(Env.perc(0.01, 1.9))
for name, sound in {
    "noise": pink_noise() * fading,
    "glide": sine(line(440.0, 880.0, DUR)) * 0.3,
    "saw": saw(440.0) * 0.15,
}.items():
    render(sound, dur=DUR, channels=1, path=OUT / f"edit_multitrack_{name}.wav")

multitrack = Multitrack()
saved = MultitrackFile(multitrack=multitrack)
NOISE, GLIDE, SAW, JOINED, KEYS = 1, 2, 3, 4, 5
for id, name in [(NOISE, "noise"), (GLIDE, "glide"), (SAW, "saw")]:
    saved.sources[id] = Source.file(f"edit_multitrack_{name}.wav").shaped(1, FRAMES, SR)


def part(source: int, start: int, end: int, **fades) -> dict:
    """A span of a source, as a list of spans names it."""
    return {"source": {"source": source, "lifetime": "session", "generation": 0,
                       "range": {"start": start, "end": end}}, **fades}


saved.sources[JOINED] = Source(location={"at": "segments", "parts": [
    part(GLIDE, 0, FRAMES // 2, fade_out=480),
    part(SAW, FRAMES // 2, FRAMES, fade_in=480),
]}).shaped(1, FRAMES, SR)
saved.sources[KEYS] = Source.events(EventSequence([
    (beat, Event(midinote=note, sustain=0.4, amp=0.2))
    for beat, note in [(0.0, 72), (0.5, 76), (1.0, 79), (1.5, 84)]]))

# %% [markdown]
# ## Tracks and boxes
# A region is where it is, how long, and the window it looks through. Levels are
# amplitudes and a pan goes from -1 to 1, on a track and on a box both.

# %%
def window(source: int) -> Content:
    """All of a source, from its start."""
    return Content.onto({"source": {"source": source, "lifetime": "session", "generation": 0},
                         "start": 0.0, "duration": DUR})


noise = multitrack.tracks.add("noise")
tone = multitrack.tracks.add("tone", level=0.7)
keys = multitrack.tracks.add("keys")

first = noise.active_take_lane.regions.add(0.0, DUR, window(NOISE), name="noise")
glide_box = tone.active_take_lane.regions.add(1.0, DUR, window(GLIDE), name="glide")
joined_box = tone.active_take_lane.regions.add(3.5, DUR, window(JOINED), name="two joined")
keys_box = keys.active_take_lane.regions.add(4.0, DUR, window(KEYS), name="keys")
glide_box.level = 0.5
glide_box.color = "#4a78d0"
tone.color = "#d07a4a"
print(f"{len(multitrack.tracks)} tracks, {multitrack.end:.1f} s")

# %% [markdown]
# ## Curves
# A track, a box and the master have curves over their level, their pan or an
# effect's parameter, and a track one that mutes it, whose values hold until the
# next. A box's curve goes with the box when it moves.

# %%
noise.automation.add({"port": "gain"}, [(0.0, 1.0), (4.0, 0.3)], name="gain", visible=True)
first.automation.add({"port": "gain"}, [(0.0, 0.2), (DUR, 1.0)], name="fade", visible=True)
tone.automation.add("pan", [(1.0, -1.0), (3.0, 1.0)], name="pan", visible=True)
HOLD = {"shape": 8}
noise.automation.add("mute", [{"at": 0.0, "value": 0.0, "data": HOLD},
                              {"at": 1.0, "value": 1.0, "data": HOLD},
                              {"at": 1.25, "value": 0.0, "data": HOLD}],
                     name="mute", visible=True)

# %% [markdown]
# ## The editor
# Saved first, the multitrack has a file, which is where its editor looks for the
# sources. From here on the window and the program are on the same data.

# %%
saved.save(OUT / "edit_multitrack.clmt")
editor = open_app(saved, title="A multitrack")
editor.show_panel("inspector")
editor.transport.play(0.0)
time.sleep(2.0)
editor.transport.stop()

# %% [markdown]
# ## Edits of the data
# An assignment or a call on the data is an edit, drawn at once, with its entry in
# the history the window's Ctrl+Z walks. An area is a span of time over some lanes,
# curves among them, and is copied and pasted whole.

# %%
tone.level = 0.5
tone.comment = "Half the level it was recorded at."
keys_box.place(keys.active_take_lane, position=5.5)
print("undo:", multitrack.history.undo_label)
multitrack.history.undo()

copied = multitrack.copy(Area.lanes(0.0, 2.0, [noise, *noise.automation]))
multitrack.paste(copied, multitrack.end, track=noise, mode="overwrite")

# %% [markdown]
# ## Edits as the menus make them
# The editor has a method for each entry of its menus, over the boxes it is given
# or the ones selected. Moved over its neighbour, a box crosses with it: here with
# a fade of another shape. Linked copies share what is done to one.

# %%
editor.nudge(-0.75, regions=[joined_box])
editor.fade_shape("in", "sin", regions=[joined_box])
editor.reverse(regions=[glide_box])
editor.repeat(2, linked=True, regions=[joined_box])
editor.unselect()
editor.verb("view_all")

# %% [markdown]
# ## Inside a box
# A box of notes opens on its roll, and one of audio in the audio editor: what is
# done there is in the box, with the multitrack's undo.

# %%
roll = editor.open_roll(keys_box)
roll.select(roll.sequence.events[:1])
roll.octave_up()

editor.save()

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("up - edit in the window, editor.save() writes it; session.close() to end")
