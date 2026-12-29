#!/usr/bin/env python3
"""``open_app(saved)``: a multitrack of audio and notes, drawn, edited and played.

The fourth structure, and the one that holds the other three: a
`clausters.document.Multitrack` -- the document the three applications share --
saved as a file and opened with `clausters.gui.open_app` like a sound file.
**One verb, and the editor is the application**: the GUI host opens the
multitrack in a window of its own, reads its takes from their files and plays
them on an engine of its own; the picture, the gestures, the history and the
transport are all its, so this script writes the file and hands it over.

What to do in the window:

- **Move a box**, drag its edge to trim it, drag it onto another track, sweep a
  block and move it as one. **Click** a box to select it, **e** to split it at
  the position cursor, **j** to join a touching run, **q** to quantize. A
  **run** is two boxes or more on one track that touch *and read on from each
  other*, so two halves put back in the other order do not join -- and the
  **status bar** along the bottom says which of those it was, for every verb
  that finds nothing to do.
- **Click the ruler** -- or the slack between boxes -- to place the **position
  cursor**, which is where the next play starts. The playhead is never placed:
  stopped, it stands on the mark.
- **Reach a tall multitrack**: over the headers the wheel **scrolls the
  stack**, so a track that fell off the bottom comes back, and `Ctrl`+wheel
  **zooms every row at once**. One row alone, a track or an automation, is
  zoomed by dragging its header's **bottom edge**. Over the tracks the wheel
  is the time axis'.
- **Reach a long multitrack**: View > Overview (``editor.overview = True``)
  shows the **overview** over the ruler, every box from the start to the end, a
  row for each track. Drag its rectangle to scroll and an edge of it to zoom,
  turn the wheel over a place to zoom there, or press where you want to go.
- **`A` in a track's header** shows and hides that track's **automation rows** --
  and on a track that has none, the first press **makes** one: a `gain` curve,
  flat at unity across the multitrack, heard like any other. The same shape the
  double click that adds a track has, the verb making the thing rather than
  asking about it. Try it on **bass**, which this file gives no automation.
- **A header has three dials**: the track's volume, its pan and its width,
  each turned by a vertical drag. **A curve moves the control of what it
  automates.** Press **A** on **bass** and draw its `gain` curve: the volume
  dial follows the curve at the play cursor, playing or stopped. Turn the dial
  while it plays and the hand is what is heard while it holds; let go and the
  curve has it again, with nothing written. The **tone** track's pan dial
  follows its pan curve the same way.
- **The secondary button over a track** opens its **context menu**, holding
  the track as a click does: each of its curves, to show or hide one at a
  time -- the `A` shows or hides them all -- a track added above or below it,
  then the **Track** menu of the bar. Over a box, it holds the box and lists
  **the box's own curves**, then the **Region** menu: pick *Lock > Lock the
  Position* and a padlock comes before the box's name. Below the curves, the
  menu offers **a curve over each port** the track or the box has none over:
  *Add Volume Curve*, *Add Pan Curve*, *Add Width Curve*, *Add Mute Curve*. A
  mute's curve only steps: a point dragged lands on off or on. Under the last
  track, the menu adds a track and sets the rows' heights as a whole: **Reset
  track heights** takes every zoom back, **Compact tracks** fits the stack.
- **The secondary button over the ruler** opens the ruler's menu: *Add a
  Marker Here*, the cursor placed there, and the ruler's units -- pick
  *Timecode > Timecode, 25 fps* and it counts `HH:MM:SS:FF`. Over a marker it
  edits or removes it. **Shift and a drag on the ruler** sweeps a time range;
  the secondary button inside it opens the range's menu: *Zoom to the
  Selection*, *Delete Time*, *Section From the Selection* -- and over that
  section on the ruler, *Delete the Section* deletes it.
- **The menu bar** names every verb of the window -- File, Edit, View,
  Transport, Track, Help -- with its key beside it, and the **toolbar** under
  it holds the transport and Split, Join and Quantize. A tool acts on what the
  keys act on, so **select a box and press Split**; **F1** lists the keys.
- **rewind**, **play/pause** and **stop** head the toolbar. A pause
  freezes the readers where they stand, so playing again continues rather than
  starting over; stop goes back to the mark rather than to the top; and rewind
  puts the **mark** back at the top, which is the cursor's verb and not the
  transport's. **The space bar is play/stop**, so the play cursor comes back
  to the mark every time, and **Home** and **End** put the mark at the start
  and where the last region ends. **Alt and a drag** anywhere marks a time
  range, as in the audio editor: the space bar plays it, and **L** loops it.
  **Shift+L** is the other switch of a pass, Stop at end in the Transport
  menu: off, the transport rolls on past the last region until it is stopped;
  on, it stops where the contents end and goes back to the mark.
- **Alt and a drag down the stack is an area**: the time range over the rows
  it crossed, a track's boxes and its curves alike, drawn over those rows
  only. With no box selected, **Delete** takes out what is in it, and **Edit >
  Delete time** closes the gap too, on every track (curves and markers included) with
  **Edit > Ripple > All tracks**. **Ctrl+C** copies the area, its boxes cut
  at its edges and the stretch of each curve, and **Ctrl+V** writes each curve
  onto the curve of the same port where it lands. **Edit > Overlap** says what
  a box dropped over another does to it (layer, replace, crossfade), and with
  **Edit > Automation follows edits** a box moved takes its track's curves
  along.
- **Drop a box over the end of another on its track** and they crossfade.
  **View > Crossfade** shows the two large, each with its fade: drag a corner
  for the length, a slope to bend it, or choose a shape in the lists, there or
  with the secondary button over a fade. `crossfade()` does it from here.
- **Double click the box on the keys track** to open its **roll**. That box
  holds notes -- an `EventSequence` -- and the roll opens over the very same
  sequence, in the multitrack's undo order: drag a note there and the box redraws
  it, play and it is heard where it now is, and `Ctrl`+`Z` in either window walks
  one history. A box of samples opens nothing on a double click: the multitrack
  edits where things are, never a take.
- **A box is a region whole.** The top of a box's fade envelope is its
  **level**: drag it down and the box's samples are drawn and heard turned
  down, before the track's fader. **Ctrl+C** and **Ctrl+V** copy boxes with
  everything they are (fades, level, pan, color, curves, mute) onto the
  track selected at the position cursor, or where they came from with no
  track selected. **View > Inspector** shows the boxes held as fields: type a
  value and each box held moves by what the shown value moved, or with
  *Relative* off every box takes it. The **saw** box is the one this file
  turns down, pans left and colors.
- **Watch the meters** while it plays: the strip in each track's header is one
  column per channel, in decibels, over what that track produces *after* its
  clips, its curves and its fader -- with the peak it reached held beside it.

**The takes are rendered here and the multitrack is written plainly**, which is all
this file is: five takes written as files, a join of two of them, a sequence of
notes, four tracks, seven boxes and four curves, saved as one file. Everything
after that is `open_app`.

**The keys track is notes.** Its box is a window onto an `EventSequence` the
multitrack holds in the file itself: it draws the notes its window reads and plays
them from the transport's own event lane, so a locate, a loop and a stop are the
transport's. **A note sounds into its box and through the track's strip**, as a
take does: pull the keys track's fader down while it plays, or draw a gain
curve under it, and the notes follow -- its mute and its meter are over them
too. What plays a note is the def its events name, the built-in `default` here.

**The last box is loud on purpose**, so the meter has something to fill: it
reaches full scale and the top of the column is red, where the boxes before it
sit in the green and the amber.

**The curves are heard.** The row under the first track is a track automation
and the line inside the first box is a clip envelope; each names the ``gain``
port of what it sits on -- the same port the header's knob writes -- so a point
dragged while the multitrack plays is heard where it is drawn. Every port of a
strip is a curve target: the **tone** track's pan curve sweeps it from left to
right, and the **noise** track's mute curve silences it for a second, in two
steps.

**The comp box is a join**: a source whose samples are spans of two takes,
crossfaded at the seam, which is what a comping pass cut by hand is. The multitrack
states it as its parts, and the application reads it from the two files.

**The script's multitrack is the window's while it is open**: a cell
moves the bass track's fader from here, and the window's knob moves with it --
one edit of the window's, which its Ctrl+Z takes back.

``area()`` copies the first two seconds of the noise track and its curves
(an `Area` over its lanes) and pastes them after the last region,
overwriting what is there: one entry of the window's history.

``regions()`` reads the saw box backwards and repeats it twice, the copies
linked to it: the Region menu's verbs, each one entry of the window's
history, over the box named rather than the boxes held.

``roll()`` opens from the script what a double click on the keys box opens
(``editor.open_roll(keys_box)``), the box's roll as its notes editor, and moves
its first note an octave up: Ctrl+Z in either window takes it back. Split the
keys box in the multitrack and double-click either half: the roll goes to what
that half plays, with a line at each end of it and the other half's notes
faint, until Edit > Keep to the box is turned off.

The multitrack is written to ``clients/python/examples/out/``, so
``clausters-gui --multitrack clients/python/examples/out/edit_multitrack.clmt``
opens the same multitrack with no Python behind it, and ``load_multitrack.py``
reopens it from a script.

Run it as a script (``python edit_multitrack.py``) or cell by cell (``# %%``).
Needs a display and a GPU adapter.
"""

# %%
import os
import sys

from clausters import Session, SoundFile, Synth, open_app
from clausters.defs import SynthDef, out
from clausters.defs.ugens import line, pink_noise, saw, sine, white_noise
from clausters.document import Area, Content, Multitrack, Source
from clausters.gui.editing import MultitrackFile
from clausters.seq import EventSequence
from clausters.seq.event import Event

SR = 48_000.0
TAKE_DUR = 2.0
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "out")
os.makedirs(OUT, exist_ok=True)

# %% [markdown]
# ## The takes, rendered offline and written as files
# Five signals, so that one track is told from the next by ear. They are
# written as floats, because the last one is hot on purpose and a 16-bit file
# would clip it into a different take. The files go to `examples/out/`, the
# git-ignored directory every generator in this tree writes to.

# %%
def gentake(name: str, expr, secs: float = TAKE_DUR) -> str:
    """Render ``expr`` for ``secs`` seconds offline, write it beside the
    multitrack, and hand back the file's name."""
    session = Session.nrt()          # beats == seconds
    server = session.server
    SynthDef(name, out(0.0, expr)).send(server)
    node = Synth(name, server=server)
    server.send_bundle_after(secs, ("/node_free", node.id))
    stats = session.render(sample_rate=SR, channels=1)
    file = f"edit_multitrack-{name}.wav"
    SoundFile.write(os.path.join(OUT, file), list(stats.samples), 1, SR,
                    sample_format="float")
    return file


TAKES = {"white": gentake("white", white_noise() * 0.5),
         "glide": gentake("glide", sine(line(220.0, 440.0, TAKE_DUR)) * 0.5),
         "saw": gentake("saw", saw(110.0) * 0.5),
         "pink": gentake("pink", pink_noise() * 0.5),
         #: Deliberately hot, to have something that fills a meter: centred, a
         #: mono take comes out 3 dB down a side (the pan law), so 1.4 reads as
         #: full scale on the track's meter and the last box is the red one.
         "loud": gentake("loud", sine(330.0) * 1.4)}

# %% [markdown]
# ## A sequence of notes
# The one source that is not samples: events with ids, in beats -- one beat a
# second here, since it states no tempo map. The multitrack holds it in the file.

# %%
KEYS = EventSequence([(beat, Event(midinote=note, sustain=0.4, amp=0.2))
                      for beat, note in [(0.0, 60), (0.5, 64), (1.0, 67),
                                         (1.5, 72)]])

# %% [markdown]
# ## The multitrack
# Four tracks, one take lane each, seven boxes. A **source id** is what the
# document names -- never a path -- because a multitrack must open in a program
# that has no Python in it. Where each source is, is the file's table below.

# %%
#: source id -> the take it names, so the multitrack and the table below are
#: written against one list.
SOURCES = {1: "white", 2: "glide", 3: "saw", 4: "pink", 5: "comp",
           6: "loud"}


def window(source: int) -> Content:
    """The whole of one source, from its start."""
    return Content.onto({"source": {"source": source, "lifetime": "session",
                                    "generation": 0},
                         "start": 0.0, "duration": TAKE_DUR})


multitrack = Multitrack()
noise = multitrack.tracks.add("noise")
tone = multitrack.tracks.add("tone")
#: **The fader is the track's own field**, like its width: what a multitrack
#: sounds like is the multitrack's, so it is saved with it and reopens as it was.
bass = multitrack.tracks.add("bass", level=0.7)
keys = multitrack.tracks.add("keys")

#: Each track starts with one take lane, and a box is placed on it: where it
#: starts, how long it is, and the source it is a window onto. The multitrack
#: names every box, so the script holds the box and never its number.
first = noise.active_take_lane.regions.add(0.0, TAKE_DUR, window(1), name="white")
noise.active_take_lane.regions.add(6.0, TAKE_DUR, window(4), name="pink")
tone.active_take_lane.regions.add(2.0, TAKE_DUR, window(2), name="glide")
tone.active_take_lane.regions.add(8.0, TAKE_DUR, window(5), name="comp")
loud_box = tone.active_take_lane.regions.add(10.0, TAKE_DUR, window(6), name="loud")
saw_box = bass.active_take_lane.regions.add(4.0, TAKE_DUR, window(3), name="saw")
#: **A box's own level, pan and color**: the level before the track's fader,
#: so the two multiply, and drawn as the top of the box's fade envelope.
saw_box.level = 0.5
saw_box.pan = -0.5
saw_box.color = "#4a78d0"
#: **A box of notes** is a box like any other: a window onto source 7, which
#: is the sequence above rather than a take.
keys_box = keys.active_take_lane.regions.add(12.0, TAKE_DUR, window(7), name="keys")

#: **A track automation**: a row of its own under the track, as long as the
#: timeline, because a track's gain does not begin and end with a box. The
#: target names the **port** it drives on whatever it is on.
noise.automation.add({"port": "gain"}, [(0.0, 1.0), (8.0, 0.2)],
                     name="gain", visible=True)

#: **A clip envelope**: a layer drawn inside its box, lasting exactly as long as
#: the box does. Its time is the box's own, from zero, and its port is the clip's.
first.automation.add({"port": "gain"}, [(0.0, 0.2), (TAKE_DUR, 1.0)],
                     name="fade", visible=True)

#: **Every port of the strip is a curve target**, named by its holder and its
#: port: the tone track's image sweeps from left to right ...
tone.color = "#d07a4a"
tone.automation.add("pan", [(2.0, -1.0), (2.0 + TAKE_DUR, 1.0)], name="pan",
                    visible=True)
#: ... and the noise track is silenced for a second. A mute is a toggle, and a
#: toggle's curve only steps: each segment holds its value (shape 8, a hold).
HOLD = {"shape": 8}
noise.automation.add("mute", [{"at": 0.0, "value": 0.0, "data": HOLD},
                              {"at": 1.0, "value": 1.0, "data": HOLD},
                              {"at": 2.0, "value": 0.0, "data": HOLD}],
                     name="mute", visible=True)

# %% [markdown]
# ## The file
# The multitrack and where its sources are: every take as a file, named
# relative to the file, which keeps the folder movable; the join as the
# parts it is made of; the notes in the file itself.

# %%
FRAMES = int(TAKE_DUR * SR)
HALF = FRAMES // 2
FADE = int(0.010 * SR)
ID = {take: id for id, take in SOURCES.items()}

saved = MultitrackFile(multitrack=multitrack)
for id, take in SOURCES.items():
    if take != "comp":
        saved.sources[id] = Source.file(TAKES[take]).shaped(1, FRAMES, SR)


def part(take: str, start: int, frames: int, **fades) -> dict:
    """One span of a take, as the join names it: the source, the frames it
    contributes, and the fade at its seam."""
    return {"source": {"source": ID[take], "lifetime": "session", "generation": 0,
                       "range": {"start": start, "end": start + frames}},
            **fades}


#: **The join is its recipe, not its samples**: half of the glide and the second
#: half of the saw, with a ten-millisecond crossfade at the seam. Two spans that
#: do not continue each other make a step, and a step is a click however well
#: the frames are read.
saved.sources[ID["comp"]] = Source(location={"at": "segments", "parts": [
    part("glide", 0, HALF, fade_out=FADE),
    part("saw", HALF, HALF, fade_in=FADE),
]}).shaped(1, 2 * HALF, SR)

saved.sources[7] = Source.events(KEYS)

print(f"wrote {saved.save(os.path.join(OUT, 'edit_multitrack.clmt'))}")

# %% [markdown]
# ## One verb
#
# A saved multitrack opens in the GUI host's multitrack editor, and
# `open_app` answers its handler, a `clausters.gui.editing.MultitrackEditor`.

# %%
session = Session.live()
session.gui()          # the host, which holds the multitrack
editor = open_app(saved, title="multitrack")
#: **The inspector of the boxes held**, right of the tracks: select a box.
editor.show_panel("inspector")

# %% [markdown]
# ## The script's multitrack is the window's
# A change made here is an edit of the window's: the bass fader moves in the
# window, and Ctrl+Z there takes it back. So is the comment written about the
# track, which the inspector shows with the track held: click its header.

# %%
bass.level = 0.5
bass.comment = "Half the level it was recorded at."

# %% [markdown]
# ## An area, from the script
# The first two seconds of the noise track, with the stretch of its curves,
# pasted again after the last region over what is there: the window's policies
# are the script's arguments, and the paste is one entry of the window's
# history.

# %%
def area():
    """The noise track's first two seconds and its curves, pasted at the end."""
    lanes = [noise, *noise.automation]
    copied = multitrack.copy(Area.lanes(0.0, 2.0, lanes))
    end = max(r.end for t in multitrack.tracks for r in t.active_take_lane.regions)
    return multitrack.paste(copied, end, track=noise, mode="overwrite")

# %% [markdown]
# ## The Region menu, from the script
# The saw box read backwards, then repeated twice with its copies linked: a
# reverse of one copy now reaches the others. Each verb is one entry of the
# window's history.

# %%
def regions():
    """The saw box reversed, and two linked copies after it."""
    editor.reverse(regions=[saw_box])
    editor.repeat(2, linked=True, regions=[saw_box])

# %% [markdown]
# ## A crossfade, from the script
# The loud box nudged half a second into the one before it, which crossfades
# them, and the panel that shows the two where they cross. The shape of each
# fade is the box's: the loud one comes in along an S-curve, and keeps it when
# a hand moves the box further in.

# %%
def crossfade():
    """The loud box over the end of the one before it, in the crossfade's panel."""
    editor.nudge(-0.5, regions=[loud_box])
    editor.fade_shape("in", "sin", regions=[loud_box])
    editor.select([loud_box])
    editor.show_panel("crossfade")

# %% [markdown]
# ## The box's roll, from the script
# What a double click on the keys box opens, `open_roll` opens from here: the
# same window, answered as the roll's notes editor, over the multitrack's
# sequence. Its verbs are the roll's, in the multitrack's history, so Ctrl+Z
# in either window takes back what `roll` did.

# %%
def roll():
    """The keys box's roll, its first note an octave up."""
    notes = editor.open_roll(keys_box)
    notes.select(notes.sequence.events[:1])
    notes.octave_up()
    return notes

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("open -- edit it in the window; editor.save() writes the file")
