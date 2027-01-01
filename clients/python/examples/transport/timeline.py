#!/usr/bin/env python3
"""A timeline: items at their beats, played from anywhere.

A pattern goes forward and nowhere else: it is an algorithm, and its second note
exists once the first one has. A `Timeline` is a **list** of items at beats, so
it has what a tape has: a position, which can be moved, looped and held.

- items added by hand, and a pattern put at a beat;
- play, locate, loop, pause and stop;
- an item changed while it plays;
- the same timeline rendered to a file.

It boots its own server and needs an audio device. Run it cell by cell
(``# %%``) or whole::

    python clients/python/examples/transport/timeline.py
"""

# %%
import pathlib
import sys
import time

from clausters import Session, render
from clausters.seq import Event, Timeline, pbind, pseq

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

session = Session.live().activate()

# %% [markdown]
# ## Items at beats
# Four notes, half a beat apart, and an accent over the first. A pattern is an
# item like any other: it starts at its beat and plays its events from there. The
# tempo is the timeline's own, two beats a second here, and its length is the beat
# of its last item.

# %%
timeline = Timeline(
    [(0.5 * i, Event(degree=degree, dur=0.5, amp=0.15)) for i, degree in enumerate([0, 2, 4, 7])],
    tempo=2.0,
)
timeline.add(0.0, Event(degree=7, octave=6, dur=0.5, amp=0.15))
timeline.add(2.0, pbind(degree=pseq([9, 7, 4, 2]), dur=0.5, amp=0.15))
timeline.add(4.0, Event(degree=0, dur=1.0, amp=0.15))
print(f"{len(timeline)} items, {timeline.duration():.0f} beats")

# %% [markdown]
# ## Play, and locate
# `locate` while it plays goes on from the new beat.

# %%
timeline.play(at=0.0)
time.sleep(1.2)
print(f"after 1.2 s, beat {timeline.position():.2f}")
timeline.locate(1.0)
time.sleep(1.0)
print(f"a second after locating to beat 1, beat {timeline.position():.2f}")

# %% [markdown]
# ## Loop, pause, stop
# The loop is a span of beats. `pause` holds the position where it is; `stop`
# goes back to where the last `play` started. What is added while it plays is
# heard the next time its beat comes.

# %%
timeline.loop(0.0, 2.0).play(at=0.0)
time.sleep(2.0)
timeline.add(1.75, Event(degree=11, dur=0.25, amp=0.15))
print("looping two beats, with one note more from the third pass on")
time.sleep(1.7)
timeline.pause()
print(f"paused at beat {timeline.position():.2f}")
timeline.stop()
print(f"stopped, at beat {timeline.position():.2f}")
timeline.unloop()

# %% [markdown]
# ## Rendered
# A list of items that plays is also one that renders, offline, whatever is
# playing here.

# %%
stats = render(timeline, tail=0.5, path=OUT / "timeline.wav")
print(f"timeline.wav: {stats.duration:.2f} s, peak {max(stats.peak):.3f}")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    session.close()
else:
    print("up - timeline.play(at=0.0), timeline.locate(1.0), session.close() to end")
