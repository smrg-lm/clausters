#!/usr/bin/env python3
"""Several programs in time with each other, by one server's transport.

Two programs that play on the same server have a clock each, and two clocks
started by hand are never together. What they share is on the server: a **beat
grid** on its sample clock, and the position of its transport. Neither needs the
programs to know of each other.

- two clients that find the same next bar, to the sample, and play on it;
- a conductor that plays, locates and stops the timelines of both.

The clients here are two connections of one program, which is what two programs
would be to the server. It boots the server and needs an audio device. Run it
cell by cell (``# %%``) or whole::

    python clients/python/examples/transport/shared.py
"""

# %%
import math
import sys
import time

from clausters.base import IdShare, Routine, TempoClock
from clausters.defs import Group, Server
from clausters.seq import Event, Timeline

# %% [markdown]
# ## A conductor and two clients
# The conductor boots the server; the others `attach` to it, which fails where
# nothing answers. Each takes a **share** of the ids, so no two of them ever name
# a node alike.
#
# The conductor sets the grid: beat 0 at sample 0, two beats a second. A client
# makes its clock on the server's sample clock and joins the grid, which gives it
# the tempo too.

# %%
conductor = Server(share=IdShare(0, 3)).boot()
conductor.set_transport(0, 2.0)
SR = conductor.query_info().nominal_sample_rate


def client(share: IdShare) -> tuple[Server, TempoClock]:
    server = Server(share=share).attach(adopt_default=False)
    clock = TempoClock(1.0, timebase=server.sample_timebase())
    clock.join_transport(server)
    return server, clock


one, one_clock = client(IdShare(1, 3))
two, two_clock = client(IdShare(2, 3))
print(f"the clocks run at {one_clock.tempo} and {two_clock.tempo} beats a second")

# %% [markdown]
# ## The same bar
# The sample of the next bar is worked out from what both can read, so both get
# the same number. `quant=4` is that, done by the clock: each client plays one
# note on the next bar, and the two are one chord.

# %%
def next_bar(clock: TempoClock) -> int:
    origin, tempo = conductor.transport()
    beat = math.ceil(clock.grid_beat() / 4) * 4
    return round(origin + beat * SR / tempo)


bars = [next_bar(one_clock), next_bar(two_clock)]
print(f"the next bar: sample {bars[0]} and sample {bars[1]}")


def note(server: Server, freq: float):
    def routine():
        Event(freq=freq, dur=1.0, amp=0.15).play(server)
        yield 1.0
    return Routine(routine)


for server, clock, freq in ((one, one_clock, 440.0), (two, two_clock, 659.26)):
    clock.start()
    clock.play(note(server, freq), quant=4)
time.sleep(3.0)
one_clock.stop()
two_clock.stop()

# %% [markdown]
# ## One position
# A timeline put **on** a transport has no buttons of its own: it is where the
# transport is, and writes its items ahead on the transport's clock. The
# conductor plays, and both are playing; it locates, and both are there; it
# stops, and the group that holds their notes is frozen.

# %%
governed = Group(server=conductor)
conductor.transport_group(governed.id)


def follower(server: Server, freq: float) -> Timeline:
    timeline = Timeline(tempo=2.0)
    for beat in range(8):
        timeline.add(beat, Event(freq=freq * (1.0 + 0.25 * (beat % 4)), dur=0.5, amp=0.12,
                                 target=governed.id))
    timeline.transport = server
    return timeline


low = follower(one, 440.0)
high = follower(two, 660.0)


def places(what: str):
    beats = [f"{each.refresh().position():.2f}" for each in (low, high)]
    print(f"{what}: beats {beats[0]} and {beats[1]}")


conductor.transport_play()
time.sleep(1.5)
places("playing")
conductor.transport_locate_sample(0)
time.sleep(1.0)
places("located to the top, a second later")
conductor.transport_stop()
time.sleep(0.5)
places("stopped, half a second later")

# %%
def close():
    """The clients leave before the server they are on does."""
    for timeline, server in ((low, one), (high, two)):
        timeline.transport = None
        server.close()
    governed.free()
    conductor.close()


# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    close()
else:
    print("up - conductor.transport_play(), close() to end")
