#!/usr/bin/env python3
"""The node tree: what sounds, in what order, and how to act on it.

A server runs a **tree of nodes**: synths, and the groups that hold them. It is
walked front to back, so order has a meaning, and a group is a handle on all it
holds. This goes through what is done with them:

- reading the tree, and what one node reads and writes;
- a control that follows a **bus**, and one message for a whole **group**;
- pausing a node and resuming it where it was;
- a group's **order**, put by hand or by the server from the buses, and its
  independent members run in parallel;
- groups with a **name**, reached by path;
- `Voices`: an instrument that is one node, played by MIDI, by a pattern and by
  the client;
- **panic**: everything stopped at once, and what stays.

It boots its own server and needs an audio device. Run it cell by cell
(``# %%``), each one heard, or whole::

    python clients/python/examples/basics/nodes.py
"""

# %%
import sys
import time

from clausters import Event, Routine, Session, Voices, panic, play
from clausters.defs import AddAction, Bus, Group, Synth, SynthDef, control, in_, out, sine
from clausters.responders import OscFunc
from clausters.seq import pbind, pseq, pvoice

# %% [markdown]
# ## A session
# `workers` are threads the server can spread a parallel group over. The
# session's clock is started, so what is played on it sounds at once; a
# `time.sleep` is the time to hear each step.

# %%
session = Session.live(workers=2).activate()
session.start()
server = session.server

SynthDef("tone", out(control("bus", 0.0), sine(control("freq", 440.0))
                     * control("amp", 0.08, lag=0.05))).send()

# %% [markdown]
# ## The tree, read
# Printing a tree draws it, and it is data: every entry is a `NodeInfo`, so a
# walk finds the node whose control follows a bus without asking again. The
# second tone's `freq` is mapped to a control bus, so writing the bus is what
# tunes it, with no message to the node.

# %%
pair = Group()
low = Synth("tone", {"freq": 440.0}, target=pair, action=AddAction.TAIL)
high = Synth("tone", {"freq": 660.0}, target=pair, action=AddAction.TAIL)
pitch = Bus.control()
pitch.set(660.0)
high.map("freq", pitch)
server.sync()

tree = server.query_tree()
print(tree)
for node in tree.walk():
    if node.maps:
        print(f"node {node.id} follows a bus:", *node.maps)
time.sleep(0.6)
pitch.set(880.0)
time.sleep(0.6)

# %% [markdown]
# ## A group is a handle on all it holds
# A control set on a group is set on every node under it, however many they are.

# %%
for amp in (0.02, 0.05, 0.08):
    pair.set({"amp": amp})
    time.sleep(0.4)

# %% [markdown]
# ## Pause and resume
# A paused node keeps everything, its phase too, and goes on from there. It is
# not freed: the tree still has it.

# %%
low.pause()
server.sync()
print("paused:", low.info())
time.sleep(0.6)
low.resume()
time.sleep(0.6)
pair.free()
pitch.free()

# %% [markdown]
# ## Order
# Four voices each write a bus, and a mixer reads the four. Added first, the
# mixer runs before anything has written them: silence. `order` puts the voices
# before it, in one message; `auto_order` has the server do it, from the buses
# each def reads and writes, and keep it so whatever is added later. `parallel`
# runs the members that share no bus at the same time.
#
# The mixer has a control for each bus. One control and a sum would be a
# signal, which the server cannot read as a bus: that node would stay where it is.

# %%
CHORD = (440.0, 554.0, 660.0, 880.0)
together = sum((in_(control(f"b{n}")) for n in range(4)), start=0.0)
SynthDef("mixer", out(0.0, [together, together])).send()

bank = Group().parallel()
buses = [Bus.audio() for _ in CHORD]
mixer = Synth("mixer", {f"b{n}": bus.index for n, bus in enumerate(buses)}, target=bank)
voices = [Synth("tone", {"bus": bus.index, "freq": freq}, target=bank, action=AddAction.TAIL)
          for bus, freq in zip(buses, CHORD)]


def hear(what: str) -> None:
    server.sync()
    print(f"\n{what}\n{server.query_tree(bank)}")
    time.sleep(1.0)


hear("the mixer first: silence")
mixer.order(*voices, action=AddAction.BEFORE)
hear("the voices put before it by hand: the chord")
mixer.before(voices[0])
hear("the mixer first again: silence")
bank.auto_order()
hear("the group orders itself: the chord")
print(server.dump_graph(bank))

bank.free()
for bus in buses:
    bus.free()

# %% [markdown]
# ## Names
# A group is made with a name, and its path finds it from any program. The name
# is a label: renamed, it is the same node and its whole branch has another path.

# %%
desk = Group("mixer")
for name, freq in (("left", 440.0), ("right", 660.0)):
    channel = Group(name, target=desk, action=AddAction.TAIL)
    Synth("tone", {"freq": freq, "bus": 0.0 if name == "left" else 1.0}, target=channel)
server.sync()
right = server.group_at("/mixer/right")
for amp in (0.15, 0.02, 0.08):
    right.set({"amp": amp})
    time.sleep(0.5)
desk.rename("board")
print("/board/right is node", server.group_at("/board/right").id,
      "and /mixer/right is", server.group_at("/mixer/right"))
desk.free()

# %% [markdown]
# ## One instrument, one node
# A `Voices` node makes its own voices from the events on a bus, so a note never
# makes a node. Three writers play it: the MIDI input (here, the messages a
# keyboard would send), a pattern, and notes written on the bus one by one.

# %%
notes = server.event_buses.alloc()
keys = Voices("default", 8, {"notes": notes})
server.midi_bind(0, notes)
server.sync()

for key in (69, 73, 76):
    server.midi_ump(0x4090_0000 | key << 8, 0x2000_0000)      # note on, MIDI 2.0
time.sleep(1.0)
for key in (69, 73, 76):
    server.midi_ump(0x4080_0000 | key << 8, 0)                # note off
time.sleep(0.5)

pbind(instrument=keys, midinote=pseq([72, 76, 79, 84, 79, 76]), dur=0.2, amp=0.15).play()
time.sleep(1.5)
# one voice that moves through its notes
pvoice(keys, midinote=pseq([72, 74, 76, 77, 79]), dur=0.3, amp=0.15).play()
time.sleep(1.8)


def by_hand():
    for i, key in enumerate((81, 76, 72)):
        server.bus_event(notes, {"kind": "note_on", "key": key, "velocity": 0.15,
                                 "note_id": i + 1})
        yield 0.3
    server.bus_event(notes, *({"kind": "note_off", "note_id": i + 1} for i in range(3)))


Routine(by_hand).play()
time.sleep(1.5)
print("synths on the server:", server.status().synths)
server.midi_unbind(0)
keys.free()
server.event_buses.free(notes)

# %% [markdown]
# ## Panic
# A drone is a node, an arpeggio is a routine that makes notes, and two
# responders wait for messages. `panic` frees the nodes and takes the routines off
# their clocks, so nothing comes back; it frees the responders that are not
# `permanent`. The server and the session are as they were: the next note sounds.

# %%
drone = play(sine(660) * 0.04)


def arpeggio():
    while True:
        for freq in (880.0, 1100.0, 1320.0, 1760.0):
            Event(freq=freq, legato=0.4, amp=0.05).play()
            yield 0.2


Routine(arpeggio).play()
ping = OscFunc(lambda msg, time, src: print("ping", msg), "/ping")
fader = OscFunc(lambda msg, time, src: print("fader", msg), "/fader", permanent=True)
time.sleep(2.0)

panic()
time.sleep(0.3)
print(f"after the panic: {server.status().synths} synths, {session.clock.queued} routines, "
      f"/ping is answered: {ping.enabled}, /fader is answered: {fader.enabled}")
fader.free()
Event(freq=1320.0, sustain=0.6, amp=0.08).play()
time.sleep(1.0)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    session.close()
else:
    print("up - run any cell again, session.close() to end")
