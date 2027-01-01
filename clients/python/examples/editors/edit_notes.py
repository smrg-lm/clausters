#!/usr/bin/env python3
"""The notes editor: a sequence on a roll, edited, marked, played and filed.

`open_app` opens an `EventSequence` in the notes editor, and the sequence is the
one the program goes on holding. What the window does, a program says:

- a sequence and its curves, seen in semitones, in hertz and on a page;
- the verbs of its menus: a grid, quantize, copy, paste, split, join;
- marks as a page has them, and how they are drawn;
- playing it, over a span and out of a MIDI port;
- a MIDI file with a curve for each note, written and read.

In the window: a drag moves a note and its edges change its length, the pencil
makes one, Ctrl and a drag selects, the space bar plays, Ctrl+Z undoes. The
editor's manual has the rest.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/editors/edit_notes.py
"""

# %%
import pathlib
import sys
import time

from clausters import Event, Session, open_app
from clausters.seq import EventSequence, OscItem, Timeline

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

session = Session.live().activate()
host = session.gui()

# %% [markdown]
# ## A sequence, and its curves
# A `Timeline` is rendered into a sequence, which is a list of events that can be
# edited. What a roll does not draw, such as the instrument of a note or an OSC
# message among them, stays where it was.
#
# A curve belongs to a channel or to one note: here a level over the whole, and a
# bend that is the first note's own. `midi_in` lets a keyboard play through the
# window.

# %%
timeline = Timeline([
    (0.0, Event(midinote=72, dur=1.0)),
    (1.08, Event(midinote=76, dur=1.0)),
    (1.94, Event(midinote=79, dur=2.0)),
    (3.0, OscItem("/bus_set", 100, 0.5)),
    (4.06, Event(midinote=84, dur=1.0, instrument="default", amp=0.3)),
])
notes = timeline.render_events()
notes.automation.add({"control": "amp", "channel": 0}, [(0.0, 0.05), (4.0, 0.3)], name="level")
notes.events[0].automation.add({"bend": True}, [(0.0, 0.0), (0.5, 2.0), (1.0, 0.0)])

editor = open_app(notes, title="Notes", midi_in=True)
hertz = open_app(notes, y_axis="hz", title="The same notes, in hertz")
page = open_app(notes, view="score", division=8, title="The same notes, on a page")

# %% [markdown]
# ## What the menus do
# Every entry of a menu is a method of the editor, or `verb` with its name, and
# acts on what is selected. The three windows are on one sequence: each shows what
# is done here.

# %%
first = notes.events[0]
editor.locate(0.5)
editor.select([first])
editor.split()
editor.select_pitch()
editor.octave_up()
print(f"{len(editor.selected)} notes moved together")

editor.grid = 0.5
editor.select_all()
editor.quantize()
editor.copy()
editor.locate(6.0)
editor.paste()
editor.select(notes.events[2:4])
editor.join()
editor.unselect()
editor.verb("view_all")
print(f"wrote {editor.capture(OUT / 'edit_notes.png')}")

# %% [markdown]
# ## What is in the sequence now
# The data is where it always was. `pitch_line` is the pitch that sounds, the
# bends and the joined notes included.

# %%
for event in notes.events:
    item = event.event
    if item.get("type") == "osc":
        print(f"{event.at:5.2f}  {item['addr']} {list(item['args'])}")
    else:
        print(f"{event.at:5.2f}  {item.midinote():5.1f}  {item.get('instrument', '')}")
for run in notes.pitch_line():
    print(f"{len(run['notes'])} notes in a line, {len(run['points'])} points of pitch")

# %% [markdown]
# ## Marks
# A sequence can have a meter, and its notes what a page says of them: accents, a
# breath, a dynamic, a slur. `notated` reads a sequence that way. They are heard,
# and a roll draws them over the notes or as a page would.

# %%
phrase = timeline.render_events().notated({"meter": "4/4", "division": 8})
marked = open_app(phrase, title="A phrase, with its marks")
one, two, three = phrase.events[:3]
marked.select([one, two])
marked.accent()
marked.select([two])
marked.breath()
marked.select([one])
marked.dynamic("mf")
marked.select([one, two, three])
marked.slur()
marked.unselect()
marked.set_display(slurs="band", marks="stacked", marks_place="inside")

# %% [markdown]
# ## Playing it
# Each window has a transport. A span is what plays, and repeats with the loop on.
# An edit made meanwhile is heard from where the position is. The notes go to
# their instruments, or to a MIDI port of the machine.

# %%
transport = editor.transport
transport.play(0.0)
time.sleep(1.5)
transport.stop()
transport.span = (1.0, 3.0)
transport.loop()
transport.play()
time.sleep(1.5)
transport.stop()
transport.loop(on=False)
transport.span = None
print("MIDI ports to play out of, with editor.set_midi_output(name):", host.midi_outputs())

# %% [markdown]
# ## A MIDI file, with a curve for each note
# In MPE each note has a channel of its own, so a bend or a pressure is that
# note's. `set_midi` says what the sequence is written as, and the file read again
# has its curves on its notes. MIDI 2.0 says the same with no channels to spare,
# in a clip file.

# %%
chord = EventSequence([(0.0, Event(midinote=pitch, dur=4.0)) for pitch in (72, 76, 79)])
low, middle, top = chord.events
low.automation.add({"bend": True}, [(0.0, 0.0), (2.0, 1.0)])
middle.automation.add({"pressure": True}, [(0.0, 0.2), (3.0, 1.0)])
top.automation.add({"bend": True}, [(1.0, 0.0), (3.0, -0.5)])
chord.automation.add({"cc": 7}, [(0.0, 90.0), (4.0, 120.0)], name="volume")

chord.set_midi("mpe")
(OUT / "edit_notes.mid").write_bytes(chord.to_smf())
read = EventSequence.from_smf((OUT / "edit_notes.mid").read_bytes())
for event in read.events:
    print(f"{event['midinote']:.0f}: {[list(curve.target)[0] for curve in event.automation]}")

chord.set_midi("2.0")
(OUT / "edit_notes.midi2").write_bytes(chord.to_clip())
print(EventSequence.from_clip((OUT / "edit_notes.midi2").read_bytes()).midi)

mpe = open_app(read, title="A chord from an MPE file")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("up - edit in any of the windows; session.close() to end")
