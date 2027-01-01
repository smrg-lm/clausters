#!/usr/bin/env python3
"""Tempo: the map that turns beats into seconds, and clocks that share a second.

A beat is a place, not a length of time. What turns it into a second is every
tempo before it, and that is a function, a `TempoMap`:

- a map with no clock and no server: a step, an accelerando, and what each
  answers, in both directions;
- a `Timeline` played by that map;
- a **tempo canon**: ten clocks that start at ten tempos, accelerate to ten
  others and arrive at the same instant, which only a width in **seconds** gives.

The last two boot a server and need an audio device. Run it cell by cell
(``# %%``) or whole::

    python clients/python/examples/basics/tempo.py
"""

# %%
import math
import sys
import time
from functools import partial

from clausters import Session, TempoMap
from clausters.base import Routine, TempoClock, rrand
from clausters.seq import Timeline
from clausters.seq.event import Event

# %% [markdown]
# ## A map
# `push` writes a step at a beat, and `ramp` a stretch between two. Both are
# kept, so a beat before a change is still converted by the tempo it had.

# %%
tempo = TempoMap(1.0)                   # beats per second
tempo.push(2.0, 2.0)                    # twice as fast from beat 2 on
tempo.ramp(8.0, 16.0, 2.0, 4.0)         # and faster still over beats 8 to 16

for beat in (2.0, 8.0, 16.0):
    print(f"beat {beat:4.0f} falls at {tempo.secs_at(beat):.3f} s")
print(f"second 5 is beat {tempo.beats_at(5.0):.0f}")

# %% [markdown]
# ## A length in beats has no duration of its own
# The same eight beats last what the tempo says where they are, so seconds come
# from **two positions**. The accelerando is a logarithm: the mean of its two
# tempos is a tenth of a second out.

# %%
print(f"beats 0 to 8 last  {tempo.span_secs(0.0, 8.0):.3f} s")
print(f"beats 8 to 16 last {tempo.span_secs(8.0, 16.0):.3f} s, "
      f"which is ln(4/2) / (2/8) = {math.log(2.0) / 0.25:.3f}, and not {8.0 / 3.0:.3f}")

# %% [markdown]
# ## A timeline played by it
# A note a beat, a pitch for every four. The map is the timeline's own data, as
# its notes are: assigned, it is what the timeline is played by.

# %%
session = Session.live().activate()

line = Timeline()
for beat in range(16):
    pitch = [440.0, 554.4, 660.0, 880.0][beat // 4]
    line.add(float(beat), Event(freq=pitch, dur=1.0, legato=0.5, amp=0.1))
line.map = tempo

line.play(at=0.0)
for _ in range(4):
    time.sleep(2.0)
    beat = line.position()
    print(f"beat {beat:5.2f} at {line.map.tempo_at(beat):.2f} beats a second")
line.stop()

# %% [markdown]
# ## A canon: ten tempos, one arrival
# A clock with no timeline writes on its own map, from the beat it is on, with
# `set_tempo`: a step, or a change ``over`` some beats or some seconds. Beats
# would not do here: eight beats of a fast voice are shorter than eight of a
# slow one, and the ten would arrive at ten moments. The seconds are all they
# have in common, as the two columns say.

# %%
SPREAD = 8.0                                        # seconds of accelerando
STARTS = [rrand(0.5, 2.0) for _ in range(10)]       # drawn again on each run
TARGETS = [rrand(6.0, 9.0) for _ in range(10)]
PITCHES = [220.0 * (i + 2) for i in range(10)]      # one partial each

print("  from     to   over 8 seconds     over 8 beats")
for start, target in zip(STARTS, TARGETS):
    seconds, beats = TempoMap(start), TempoMap(start)
    seconds.env(0.0, [start, target], [SPREAD], unit="seconds")
    beats.ramp(0.0, 8.0, start, target)
    end = seconds.segment(1)[0]
    print(f"{start:6.2f} {target:6.2f}   {seconds.secs_at(end):.2f} s, beat {end:4.1f}"
          f"   {beats.secs_at(8.0):.2f} s, beat 8")

# %% [markdown]
# A clock made while a session is active is on that session's time and is kept
# in it, so `start` starts the ten together. The line is a note a beat and knows
# nothing of the tempo. With no ``sustain`` of its own, a note lasts a part of
# its beat, and shortens with it.

# %%
def pulse(pitch: float):
    while True:
        Event(freq=pitch, legato=0.1, amp=0.03).play()
        yield 1.0


clocks = []
for start, target, pitch in zip(STARTS, TARGETS, PITCHES):
    clock = TempoClock(tempo=start)
    clock.set_tempo(target, over=SPREAD, unit="seconds")
    Routine(partial(pulse, pitch)).play(clock)
    clocks.append(clock)

session.start()
for _ in range(5):
    time.sleep(2.0)
    print("beats", *(f"{clock.beats():5.1f}" for clock in clocks))
session.stop()
print("arrived", *(f"{clock.tempo:5.2f}" for clock in clocks))

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    session.close()
else:
    print("up - line.play(at=0) or session.start() to hear them again, session.close() to end")
