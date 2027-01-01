#!/usr/bin/env python3
"""A GraphDef: several defs wired together, stored and played as one.

A `SynthDef` is one node. A `GraphDef` is a **patch** of them: its members, the
private buses between them, and a surface of named ports, which is all that is
seen from outside. The server keeps it, and each instance has buses of its own.

- a patch of two tones and a gain, one port moving both tones;
- a patch with **voices**: a shared part once, and a part for each note;
- a patch that mixes both def families and reads a buffer, wired **by hand**
  first, and then as a GraphDef;
- the same patch on another server, with nothing sent: the definitions are kept
  in a project.

The first two are rendered offline into ``clients/python/examples/out/``. The
others boot a server and need an audio device. Run it cell by cell (``# %%``)
or whole::

    python clients/python/examples/basics/graphdefs.py
"""

# %%
import json
import math
import pathlib
import sys
import time

from clausters import Project, Session, SoundFile, render
from clausters.defs import (
    AddAction,
    Buffer,
    Bus,
    FaustDef,
    GraphDef,
    Group,
    Synth,
    SynthDef,
    control,
    in_,
    out,
    play_buf,
    sine,
)
from clausters.defs import signals as sig

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

# %% [markdown]
# ## One port, two tones
# Two tones write a private bus, and a gain reads it. The port `freq` moves both,
# the second a fifth up. Set on the instance, a port is found on the surface: the
# nodes inside are nobody's business.

# %%
tone = SynthDef("tone", out(control("out"), sine(control("freq", 440.0)) * control("level", 0.15)))
read = in_(control("in")) * control("gain", 0.4)
gain = SynthDef("gain", out(0.0, [read, read]))

duo = GraphDef("duo")
mix = duo.bus("mix")
first = duo.add("tone", out=mix)
second = duo.add("tone", out=mix)
level = duo.add("gain", **{"in": mix})
duo.port("freq", first["freq"], second["freq"].scaled(1.5), default=440.0)
duo.port("gain", level["gain"], default=0.4)
print(json.dumps(duo.spec(), indent=2))


def duet():
    patch = Group.graph("duo")
    for freq in (440.0, 494.0, 392.0, 440.0):
        patch.server.send_bundle(("/node_set", patch.id, "freq", freq))
        yield 0.5
    patch.server.send_bundle(("/node_free", patch.id))


stats = render(duet, defs=[tone, gain, duo], path=OUT / "graphdefs-ports.wav")
print(f"graphdefs-ports.wav: {stats.duration:.2f} s, peak {max(stats.peak):.3f}")

# %% [markdown]
# ## A part for each note
# A member with ``voice=True`` is not in the instance: each `/graph_newVoice` adds
# one, onto the instance's own bus. The gain is there once, whatever number of
# notes overlap.

# %%
poly = GraphDef("poly")
mix = poly.bus("mix")
level = poly.add("gain", **{"in": mix})
voice = poly.add("tone", out=mix, voice=True)
poly.port("gain", level["gain"], default=0.3)
poly.port("freq", voice["freq"], default=440.0)
poly.port("amp", voice["level"], default=0.2)


def notes():
    patch = Group.graph("poly")
    server = patch.server
    for freq in (440.0, 554.0, 660.0, 880.0):
        note = server.nodes.alloc()
        server.send_bundle(("/graph_newVoice", patch.id, note, "freq", freq, "amp", 0.2))
        server.send_bundle(("/node_free", note), delay_beats=0.6)
        yield 0.3
    yield 0.6
    server.send_bundle(("/node_free", patch.id))


stats = render(notes, defs=[tone, gain, poly], path=OUT / "graphdefs-voices.wav")
print(f"graphdefs-voices.wav: {stats.duration:.2f} s, peak {max(stats.peak):.3f}")

# %% [markdown]
# ## By hand
# A Faust sine and a player of a buffer, each on a bus of its own, and a mixer
# that reads both. The two groups fix the order: what is in `sources` runs before
# what is in `output`. The sine's pitch follows a control bus.
#
# The session is in a project, a folder where the server keeps the defs it is
# sent.

# %%
project = Project.create(OUT / "graphdefs")
session = Session.live(project=project).activate()
server = session.server
rate = server.query_info().nominal_sample_rate

freq = sig.hslider("freq", 440.0, 20.0, 20000.0, 0.01)
phasor = sig.rec(lambda s: (s + freq / sig.sr()) % 1.0)
FaustDef.from_signals("fsine", sig.sin(phasor * sig.TAU) * 0.1).send()
SynthDef("player", out(control("out"), play_buf(control("bufnum"), rate=control("rate", 1.0),
                                                loop=1.0) * control("amp", 0.4))).send()
both = in_(control("a")) + in_(control("b"))
SynthDef("mixer", out(0.0, [both, both])).send()

pluck = [0.6 * math.exp(-4.0 * i / rate) * math.sin(2 * math.pi * 660.0 * i / rate)
         for i in range(int(0.7 * rate))]
SoundFile.write(project.path("pluck.wav"), pluck, 1, rate)
take = Buffer.read(project.path("pluck.wav"))

sources, output = Group(), Group(action=AddAction.TAIL)
of_voice, of_take, pitch = Bus.audio(), Bus.audio(), Bus.control()
pitch.set(440.0)
Synth("fsine", {"out": of_voice.index}, target=sources).map("freq", pitch)
player = Synth("player", {"bufnum": take.bufnum, "out": of_take.index}, target=sources)
Synth("mixer", {"a": of_voice.index, "b": of_take.index}, target=output)
for freq_, rate_ in ((440.0, 1.0), (554.0, 0.75), (660.0, 1.5)):
    pitch.set(freq_)
    player.set({"rate": rate_})
    time.sleep(0.6)
sources.free()
output.free()

# %% [markdown]
# ## The same, as one def
# What was four handles and three buses is a name with two ports. The buffer is
# named by its number: it is the server's memory, and not part of the def.

# %%
patch = GraphDef("patch")
of_voice, of_take = patch.bus("voice"), patch.bus("take")
voice = patch.add("fsine", out=of_voice)
player = patch.add("player", out=of_take, bufnum=take.bufnum)
patch.add("mixer", a=of_voice, b=of_take)
patch.port("freq", voice["freq"], default=440.0)
patch.port("rate", player["rate"], default=1.0)
patch.send()


def drive() -> None:
    instance = Group.graph("patch")
    for freq_, rate_ in ((440.0, 1.0), (554.0, 0.75), (660.0, 1.5)):
        instance.set({"freq": freq_, "rate": rate_})
        time.sleep(0.6)
    instance.free()


drive()
session.close()

# %% [markdown]
# ## Another server
# In the same project. Nothing is sent but the buffer, and the patch plays: its
# def, and the ones of its members, are read when the server boots.

# %%
session = Session.live(project=project).activate()
server = session.server
take = Buffer.read(project.path("pluck.wav"))
print("the server has:", *(d.name for d in server.query_defs()))
drive()

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    session.close()
else:
    print("up - drive() to hear the patch again, session.close() to end")
