#!/usr/bin/env python3
"""OSC in and out: what the server says, and what other programs do.

An `OscFunc` is a function called for each OSC message that matches it. What the
server reports arrives like that, and so does what any other program sends; and
any other program is a **destination**, with the same timing a synth has.

- a def that reports its onsets, each one answered with a note;
- what the server tells about its nodes and its transport;
- a message from another program that plays a note here;
- cues to another program, on the beat.

The other program is stood in for by a socket of this one. It boots its own
server and needs an audio device. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/io/osc.py
"""

# %%
import sys
import time

from clausters import Session
from clausters.base import OscReceiver, Routine
from clausters.defs import Synth, SynthDef, control
from clausters.defs.ugens import dust, send_reply, white_noise
from clausters.responders import OscFunc
from clausters.seq import Event

session = Session.live(latency=0.1).activate()
session.clock.set_tempo(2.0)
session.start()
server = session.server

# %% [markdown]
# ## A def that reports
# `send_reply` sends a message each time its trigger fires: the instant is the
# audio thread's and the values are signals. Here a random trigger reports a
# random weight, and the function plays it as a pitch.
#
# A receiver is the socket the messages arrive on, and `/server_notify` asks the
# server to send its news there. A responder is called on the receiver's thread,
# which is in no session, so it says the server it plays on.

# %%
receiver = OscReceiver(port=57121).start()
receiver.send(server.target, "/server_notify", 1)
SynthDef("reporter", send_reply(dust(control("density", 4.0)), white_noise(),
                                cmd="/onset", reply_id=1)).send()


def answer(message, when, source):
    weight = message[3]
    Event(freq=660.0 * 2.0 ** (round(weight * 12.0) / 12.0), dur=0.3, amp=0.12).play(server)
    print(f"/onset {weight:+.2f}")


onsets = OscFunc(answer, "/onset", recv=receiver)
reporter = Synth("reporter")
time.sleep(2.0)
reporter.free()
onsets.free()

# %% [markdown]
# ## What the server tells
# Once asked, the server tells of every node that starts or ends, and of every
# change of its transport. `arg_template` takes the messages with a value at its
# place: here, the nodes in the def just played. A client that follows a grid
# someone else sets has only this to go by.

# %%
ended = OscFunc(lambda message, when, source: print(f"node {message[1]} ended"),
                "/node_end", recv=receiver)


def regrid(message, when, source):
    _, origin, tempo, defined = message[:4]
    if defined:
        print(f"the grid: {tempo} beats a second from sample {origin}")


grid = OscFunc(regrid, "/transport_query.reply", recv=receiver)
Event(degree=4, dur=0.5, amp=0.12).play()
server.set_transport(0, 2.0)
time.sleep(1.0)
ended.free()
grid.free()

# %% [markdown]
# ## From another program
# The receiver's port is open to any program: `/note`, a pitch and a length, is a
# word of this example's own. The sender here is another socket.

# %%
def play_note(message, when, source):
    Event(midinote=message[1], dur=message[2], amp=0.15).play(server)
    print(f"/note {message[1]} from port {source[1]}")


notes = OscFunc(play_note, "/note", recv=receiver)
other = OscReceiver(port=57123).start()
for note in (69, 72, 76, 81):
    other.send(("127.0.0.1", 57121), "/note", note, 0.4)
    time.sleep(0.25)
time.sleep(0.5)

# %% [markdown]
# ## To another program
# A destination sends standard OSC. A message goes at once; a bundle carries the
# time of the beat it is sent on, as a synth's does, so a lamp and the note it
# goes with are meant for the same instant, whatever each takes to arrive. The
# program at the other end prints the time each one is for.

# %%
started = time.time()


def show(address, args, when, source):
    meant = "now" if when is None else f"for {when - started:.2f} s"
    print(f"    {address} {list(args)} {meant}")


other.add(show)
lights = session.destination("127.0.0.1", 57123)
lights.send_msg("/lamps/reset")


def cues():
    for i, colour in enumerate(("red", "amber", "green", "blue")):
        Event(degree=2 * i, dur=0.5, amp=0.15).play()
        lights.send_bundle(("/lamp", colour, 1.0))
        lights.send_bundle(("/lamp", colour, 0.0), delay_beats=0.5)
        yield 1.0


Routine(cues).play()
time.sleep(2.5)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    receiver.stop()
    other.stop()
    session.close()
else:
    print("listening on port 57121 - receiver.stop(), other.stop(), session.close() to end")
