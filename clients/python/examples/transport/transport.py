#!/usr/bin/env python3
"""The server's transport: one position that takes, notes and sounds obey.

A player of a buffer carries its own position, so moving it means starting it
again. A **transport** keeps the position in the engine, and what is made to
follow it is where the transport is: a take read by `transport_buf_rd`, the notes
of an event lane, or a whole group, which stops with it.

- a take played, located, held and looped without touching its reader;
- an event lane: notes the engine plays by position, and a loop sends nothing;
- two transports, each with its take;
- a cloud of grains frozen in the middle of a gesture, that goes on as it was.

It boots its own server and needs an audio device. Run it cell by cell
(``# %%``) or whole::

    python clients/python/examples/transport/transport.py
"""

# %%
import math
import sys
import time

from clausters import Session
from clausters.base import Routine
from clausters.defs import Buffer, DoneAction, Env, Group, Synth, SynthDef, control, env_gen, out
from clausters.defs.ugens import pan2, rlpf, transport_buf_rd, white_noise
from clausters.seq import Event

session = Session.live(latency=0.1).activate()
server = session.server
SR = int(server.query_info().nominal_sample_rate)

# %% [markdown]
# ## A take that follows
# Four tones of a second each, so a move is heard as another tone. The reader has
# no position and no loop of its own: both are the transport's.
#
# A transport **governs** a group, and what it stops is what is in it. Governing
# the root would stop everything the server plays.

# %%
TONES = [440.0, 554.37, 659.26, 880.0]


def tones(ratio: float) -> list[float]:
    """A second of each tone, faded at its ends: a join with a step would click."""
    fade = int(0.01 * SR)
    return [0.2 * min(1.0, i / fade, (SR - i) / fade)
            * math.sin(2.0 * math.pi * freq * ratio * i / SR)
            for freq in TONES for i in range(SR)]


SynthDef("follower", out(control("out", 0.0),
                         transport_buf_rd(control("bufnum", 0.0), 0.0))).send()
take = Buffer.alloc(len(TONES) * SR, 1)
take.set_samples(tones(1.0))

transport = server.transport_at(0)
governed = Group()
Synth("follower", {"bufnum": take.bufnum}, target=governed)
transport.group(governed)


def where(what: str, of=None):
    """The position the engine has reached, in seconds."""
    at = (of or transport).state()["position_sample"] / SR
    print(f"{at:5.2f} s  {what}")


# %%
transport.locate(0.0)
transport.play()
time.sleep(1.2)
where("played from the start")
transport.locate(2.5)
time.sleep(0.4)
where("moved into the third tone")
transport.pause()
time.sleep(0.5)
where("held, in silence")
transport.play()
time.sleep(0.5)
where("went on from there")

# %% [markdown]
# A loop is a span of the position. Its end is not played, so the second tone
# joins its own start with no frame twice.

# %%
transport.loop(1.0, 2.0)
transport.locate(1.0)
time.sleep(2.5)
where("looping the second tone")
transport.unloop()
time.sleep(0.8)
where("the loop off: past its end")
transport.pause()
governed.free()

# %% [markdown]
# ## An event lane
# A lane is a list of notes at samples of the position. The engine plays them, so
# a locate or a loop plays them again with nothing sent from here.
# `lane_set` replaces them all and `lane_amend` the ones it names, by their ids: a
# note given none has its place in the list.
#
# Its notes are made in a group the transport does **not** govern: a stop
# releases them, and the releases are heard.

# %%
LANE = 7
BEAT = SR // 2


def figure(ratio: float) -> dict:
    """One note a beat: start, end, def, controls, and how it ends."""
    return {"notes": [[i * BEAT, int((i + 0.8) * BEAT), "default",
                       {"freq": freq * ratio, "amp": 0.15}, "gate"]
                      for i, freq in enumerate(TONES)]}


governed = Group()
voices = Group()
transport.group(governed)
transport.lane_new(LANE, voices)
server.lane_set(LANE, figure(1.0))
transport.locate(0.0)
transport.play()
time.sleep(2.0)
print("the figure, once; now its first half, looped")
transport.loop(0.0, 1.0)
transport.locate(0.0)
time.sleep(2.0)
print("new notes in the middle of the loop: a fifth up from the next one on")
server.lane_set(LANE, figure(1.5))
time.sleep(2.0)
print("one note changed, and the other left as it was: the second, an octave up")
start, end, name, controls, ending = figure(3.0)["notes"][1]
server.lane_amend(LANE, {"notes": [[start, end, name, controls, ending, None, 1]]})
time.sleep(2.0)
transport.unloop()
transport.pause()
time.sleep(0.4)
server.lane_free(LANE)
voices.free()
governed.free()

# %% [markdown]
# ## Two transports
# A server has several, each with its group, its position and its loop. The take
# is on the left, and another one, a fifth up, on the right.

# %%
other = server.transport_new()
upper = Buffer.alloc(len(TONES) * SR, 1)
upper.set_samples(tones(1.5))

sides = [(transport, take, 0.0), (other, upper, 1.0)]
stages = []
for each, buffer, side in sides:
    stage = Group()
    Synth("follower", {"bufnum": buffer.bufnum, "out": side}, target=stage)
    each.group(stage)
    each.locate(0.0)
    each.play()
    stages.append(stage)
time.sleep(1.2)
other.pause()
time.sleep(0.6)
where("the left went on")
where("the right was held", other)
other.play(at=3.0)
time.sleep(0.6)
where("the right, from its fourth tone", other)
transport.pause()
other.pause()
for stage in stages:
    stage.free()
other.free()

# %% [markdown]
# ## Freeze
# A cloud of grains drawn as it goes has no beat to come back to: started again it
# would be another one. Stopping the transport that governs it **freezes** every
# grain in the middle of its envelope, and playing goes on from that sample. The
# clock of the routine that makes the grains is frozen with it.

# %%
freq = control("freq", 800.0)
grain = rlpf(white_noise(), freq, 0.1) * env_gen(
    Env.perc(0.01, 1.0), time_scale=control("dur", 0.4), done_action=DoneAction.FREE_SELF)
SynthDef("grain", out(0.0, pan2(grain * control("amp", 0.3), control("pan", 0.0)))).send()
server.sync()

cloud = Group()
transport.group(cloud)


def texture():
    i = 0
    while True:
        Event(instrument="grain", target=cloud.id, freq=500.0 + 110.0 * (i % 7),
              pan=0.25 * (i % 7) - 0.75, dur=0.6).play()
        yield 0.2
        i += 1


session.start()
transport.play()
grains = Routine(texture).play()
time.sleep(2.0)
session.clock.freeze()
transport.pause()
held = server.transport_state()["transport_sample"]
time.sleep(1.0)
still = server.transport_state()["transport_sample"]
print(f"frozen at sample {held}; a second later, {still}")
transport.play()
session.clock.thaw()
time.sleep(2.0)
grains.stop()
time.sleep(0.6)

# %% [markdown]
# A transport with no group governs nothing, and lets go of what it had.

# %%
transport.group(None)
cloud.free()

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    session.close()
else:
    print("up - run a cell again, session.close() to end")
