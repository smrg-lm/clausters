#!/usr/bin/env python3
"""A score made from data, and played from the page.

A `Timeline` of events (chords under a melody) is written as a score, drawn in a
window and read back to be heard:

- what an event can say of its note on the page: an articulation, a dynamic, an
  ornament, a spelling;
- from the timeline to a page;
- from the page to a timeline, which is what plays, with a cursor that follows.

What is heard is the **score** and not the events it came from: going out, the
times snap to written values, and coming back a symbol is read as an interpreter
reads it, which `clausters.notation.interpretation` lets a program change. The
page is only looked at here; ``score_editor.py`` edits one.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/notation/score_from_data.py
"""

# %%
import sys
import time

from clausters import Event, Session, TempoMap, notation
from clausters.gui import button, panel, score_view, view
from clausters.seq import Timeline

session = Session.live().activate()
session.start()
server = session.server
gui = session.gui()

# %% [markdown]
# ## The events
# Four bars: a chord under each, and a melody over them. The last field of a note
# of the melody is what it says on the **page**. A dynamic or a fermata is a fact
# of the music, so the same key is written when the timeline becomes a score and
# found again when the score becomes a timeline.
#
# The 73 near the end is a D flat and not the C sharp that its number would be
# written as in C major, and its sign is asked for.

# %%
source = Timeline()
for beat, chord in [(0, (60, 64, 67)), (4, (60, 65, 69)), (8, (62, 67, 71)), (12, (60, 64, 67))]:
    for pitch in chord:
        source.add(beat, Event(midinote=pitch, dur=4.0, amp=0.08))

for beat, pitch, dur, written in [
    (0, 72, 1.0, {"dynamic": "mf"}),
    (1, 74, 0.5, {"articulations": ["stacc"]}),
    (1.5, 76, 0.5, {"articulations": ["stacc"]}),
    (2, 77, 1.0, {}),
    (3, 76, 1.0, {}),
    (4, 74, 1.0, {"dynamic": "p"}),
    (6, 72, 1.0, {"sustain": 0.5}),
    (7, 74, 1.0, {}),
    (8, 76, 1.0, {"dynamic": "f", "articulations": ["marc"]}),
    (9, 79, 1.0, {}),
    (10, 77, 2.0, {"articulations": ["ten"]}),
    (12, 76, 1.0, {"dynamic": "mp"}),
    (13, 74, 0.5, {}),
    (13.5, 73, 0.5, {"spelling": "flat", "accidental": "written"}),
    (14, 72, 2.0, {"ornament": "fermata"}),
]:
    source.add(beat, Event(midinote=pitch, dur=dur, amp=0.14, **written))

# %% [markdown]
# ## To a page
# `sheet_from_timeline` decides what a reader would: events that start and end
# together are a chord, one that starts under another goes to a second voice, and
# a gap is a rest. `beat_unit` says which value a beat is, here a quarter. The
# sheet is the score's **model**: it is what is engraved, and what is read back.

# %%
sheet = notation.sheet_from_timeline(source, meter="4/4", key="C", beat_unit=4)
score = notation.Score(notation.to_mei(sheet), page_width=1600)
page = score.display_list()
print(f"{len(page['notes'])} notes drawn with {len(page['prims'])} primitives")

rate = server.query_info().nominal_sample_rate
win = view(
    panel(button(name="play", label="Play"), button(name="stop", label="Stop"),
          layout="row", h=34.0),
    score_view(page, name="score", width=880.0, sample_rate=rate),
    layout="col", title="A score made from data", w=920, h=270,
).open()

# %% [markdown]
# ## And back, to hear it
# `to_timeline` reads the symbols: the staccatos are shorter, the accent louder.
# The cursor is the view's own. It is told once the sample at which the score's
# beginning sounds, and follows the server's clock from there.

# %%
timeline = notation.to_timeline(sheet)
timeline.map = TempoMap(2.0)


def play():
    timeline.play(at=0.0, destination=server)
    _, args = server.request("/clock_query", expect=("/clock_query.reply",))
    win["score"].set(playhead_at=float(args[0]) + server.latency * rate)


def stop():
    timeline.stop()
    win["score"].set(playhead_at=-1.0, playhead=0.0)


win["play"].on_click(play)
win["stop"].on_click(stop)

play()
time.sleep(4.0)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    win.wait()
    session.close()
else:
    print("up - play() and stop(), or the window's buttons; session.close() to end")
