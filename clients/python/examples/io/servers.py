#!/usr/bin/env python3
"""Where the server is: in this process, in one of its own, or somebody else's.

What plays is the same in the three; what changes is who starts the engine and
who stops it.

- **embedded**: the engine is a library in this process, and ends with it;
- **booted**: a process of its own, which this program starts and stops;
- **attached**: one that is running already, which this program leaves running.

A `Session` is a server with a clock, and `Session.embed` and `Session.live` are
the first two. The second half does it with `Server` alone, and has two of them
at once.

It boots its own servers and needs an audio device. Run it cell by cell
(``# %%``) or whole::

    python clients/python/examples/io/servers.py
"""

# %%
import sys
import time

from clausters import Server, Session, play
from clausters.defs import sine
from clausters.seq import pbind, pseq

phrase = pbind(degree=pseq([0, 2, 4, 7]), dur=0.25, amp=0.15)

# %% [markdown]
# ## In this process
# Nothing to start and no port: this is what a program that only wants sound
# uses. It ends with the program.

# %%
session = Session.embed()
session.play(phrase)
session.start()
time.sleep(1.3)
session.close()
print("played by an engine in this process")

# %% [markdown]
# ## In its own
# `boot` starts a server as a process. It outlives an error here, other programs
# can play on it, and `clausters status` reads it from a terminal. Here are two,
# a fifth between them, with a port each.

# %%
one = Server().boot()
two = Server(port=57130).boot()
low = play(sine(440.0) * 0.1, server=one)
high = play(sine(660.0) * 0.1, server=two)
print(f"two servers, on ports {one.target.port} and {two.target.port}")
time.sleep(1.0)

# %% [markdown]
# A port has one server. `boot` refuses one that is taken, since what answers
# there is not what it was asked to start.

# %%
try:
    Server(port=57130).boot()
except Exception as e:
    print(f"refused: {e}")

# %% [markdown]
# ## Somebody else's
# `attach` takes the one that is running and asks it what it has: its rate, its
# channels, the nodes it can hold. Closing this handle leaves the server playing.

# %%
other = Server(port=57130).attach()
info = other.query_info()
print(f"attached: {info.nominal_sample_rate:.0f} Hz, {info.channels} channels, "
      f"{info.max_nodes} nodes")
other.free_all()
time.sleep(1.0)
other.close()
print(f"closed, and it is still there: {two.status().synths} synths")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    one.close()
    two.close()
else:
    print("up - `clausters status --port 57130` in a terminal; one.close(), two.close() to end")
