#!/usr/bin/env python3
"""Writing a SynthDef: envelopes, maths, controls, channels, ramps and tables.

A `SynthDef` is a graph of UGens with named controls, and this goes through
what one is written with, a sound for each part:

- an **envelope** that frees its synth (`env_gen`, `Env`, `DoneAction`);
- **maths** on signals: every operator and function of the numbers, on a graph;
- **controls** and their types: with a lag, a trigger, read once;
- **channels**: `dup`, a list of channels and `mix`, with no expansion;
- **ramps**, and the ways a synth ends;
- **wavetables**: buffers the server fills and an oscillator or a shaper reads.

Everything is rendered **offline**, with no server and no audio device, into
``clients/python/examples/out/``. Run it cell by cell (``# %%``), change a def
and render it again, or run it whole::

    python clients/python/examples/basics/synthdefs.py
"""

# %%
import pathlib
import random

from clausters import Routine, Session, builtins, exprand, rand2, render, scramble, seed, wchoose
from clausters.base.builtins import midicps
from clausters.defs import (
    Buffer,
    DoneAction,
    Env,
    Synth,
    SynthDef,
    chans,
    control,
    dup,
    env_gen,
    mix,
    out,
    rand,
    shaper,
    sine,
    vosc,
)
from clausters.defs.ugens import (
    free_self,
    free_self_when_done,
    lf_saw,
    line,
    lpf,
    saw,
    x_line,
)
from clausters.seq import pbind, pseq

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)


def bounce(name: str, what, *defs: SynthDef, tail: float = 0.0):
    """Render ``what`` with the defs it names, to ``out/<name>.wav``. The
    ``tail`` is the seconds that go on after its last event: a release."""
    path = OUT / f"{name}.wav"
    stats = render(what, defs=defs, tail=tail, path=path)
    print(f"{path.name}: {stats.duration:.2f} s, peak {max(stats.peak):.3f}")
    return stats


# %% [markdown]
# ## An envelope that frees its synth
# The envelope's `gate` is a control: held at 1 it sustains at half level, and
# at 0 it releases. Its done action frees the synth when the release ends, so
# nothing has to free it from here. `has_gate` is what closes the gate: each
# note sends ``gate 0`` after its ``sustain`` instead of freeing the node.

# %%
gate = control("gate", 1.0)
env = env_gen(Env.adsr(attack=0.02, decay=0.15, sustain=0.5, release=0.5),
              gate=gate, done_action=DoneAction.FREE_SELF)
sig = sine(control("freq", 440.0)) * env * control("amp", 0.2)
adsr_pad = SynthDef("adsr_pad", out(0.0, dup(sig)))

phrase = pbind(instrument="adsr_pad", has_gate=True,
               degree=pseq([0, 2, 4, 7], repeats=2), dur=0.25, sustain=0.18, amp=0.2)
bounce("synthdefs-envelope", phrase, adsr_pad, tail=0.5)

# %% [markdown]
# ## Maths on a graph
# A signal takes the operators and the functions a number takes, with
# SuperCollider's names and meanings: `midicps` turns a note into Hz inside the
# def, `linexp` maps an LFO onto a range whose ends are signals too, a power
# keeps the sign (a sine squares off instead of turning into NaN), `fold` bends
# back what goes past its bounds and `hanwindow` reads a ramp as a window.

# %%
freq = control("note", 69.0).midicps()
# a vibrato of 1% as a ratio: the same interval at every pitch
tone = sine(sine(5.0).linexp(-1.0, 1.0, freq * 0.99, freq * 1.01))
drive = sine(0.25).linlin(-1.0, 1.0, 1.0, 3.0)
bright = (tone.pow(0.35) * drive).fold(-0.6, 0.6)
pulses = lf_saw(4.0).linlin(-1.0, 1.0, 0.0, 1.0).hanwindow()
fade = env_gen(Env.asr(0.02, 1.0, 0.3), gate=control("gate", 1.0),
               done_action=DoneAction.FREE_SELF)
sig = bright * pulses * control("amp", 0.2) * fade
folded = SynthDef("folded", out(0.0, dup(sig)))

# %% [markdown]
# The same vocabulary draws the phrase: seeded, it is the same draw every time.
# One synth plays it, and each `/node_set` goes out in a bundle stamped with the
# routine's beat, which is what places it in time.

# %%
MAJOR = [0, 2, 4, 5, 7, 9, 11]
seed(2026)
degrees = scramble([0, 2, 4, 5, 7, 9])
notes = [69.0 + builtins.degkey(d, MAJOR) for d in degrees]
lengths = [exprand(0.25, 1.0) for _ in notes]
levels = [wchoose([0.12, 0.2, 0.28], [1.0, 2.0, 1.0]) + rand2(0.02) for _ in notes]
print("drawn:", notes)


def drawn():
    lead = Synth("folded", {"note": notes[0], "amp": levels[0]})
    for note, length, level in zip(notes, lengths, levels):
        lead.server.send_bundle(("/node_set", lead.id, "note", note, "amp", level))
        yield length
    lead.server.send_bundle(("/node_set", lead.id, "gate", 0.0))


bounce("synthdefs-maths", drawn, folded, tail=0.4)

# %% [markdown]
# ## A control has a type
# `freq` has a **lag**, so a new note glides to its pitch. `gate` is a
# **trigger** (``rate="tr"``): a set holds for one block and the server puts it
# back, so every set plucks again. `detune` is read **once**, when the synth is
# made (``rate="ir"``): the set sent halfway through does nothing.

# %%
freq = control("freq", 220.0, lag=0.12)
gate = control("gate", 0.0, rate="tr")
detune = control("detune", 0.0, rate="ir")
env = env_gen(Env.perc(attack=0.005, release=0.2), gate=gate)
sig = sine(freq + detune) * env * control("amp", 0.2)
glide_lead = SynthDef("glide_lead", out(0.0, dup(sig)))


def glides():
    lead = Synth("glide_lead", {"detune": random.uniform(-4.0, 4.0)})
    for i, midi in enumerate([60, 67, 72, 75, 72, 67, 63, 60]):
        lead.server.send_bundle(
            ("/node_set", lead.id, "freq", midicps(midi), "gate", 1.0))
        if i == 3:
            lead.server.send_bundle(("/node_set", lead.id, "detune", 200.0))
        yield 0.25
    lead.server.send_bundle(("/node_free", lead.id), delay_beats=0.25)


bounce("synthdefs-controls", glides, glide_lead)

# %% [markdown]
# ## Channels
# A list of channels is a list: `dup` makes one by calling a function, once a
# channel, so each of the twelve voices draws its own detuning, and `mix` adds
# them. ``out`` lays a list on the buses from the one it names. A list is an
# expression, so it is rendered with no def at all.

# %%
VOICES = 12
freq = control("freq", 220.0)
env = env_gen(Env.asr(attack=0.2, release=0.6), gate=control("gate", 1.0),
              done_action=DoneAction.FREE_SELF)
bank = dup(lambda: sine(freq + rand(-3.0, 3.0)), VOICES)
sig = mix(bank) * env * control("amp", 0.1) / VOICES
unison = SynthDef("unison", out(0.0, dup(sig)))

chords = pbind(instrument="unison", has_gate=True, midinote=pseq([57, 64, 62]),
               dur=1.2, sustain=1.0, amp=0.4)
bounce("synthdefs-channels", chords, unison, tail=0.6)

pair = render(chans(sine(440.0) * 0.2, sine(660.0) * 0.2), dur=0.5)
print(f"a list of channels by itself: {pair.channels} channels, peaks "
      + " and ".join(f"{p:.2f}" for p in pair.peak))

# %% [markdown]
# ## Ramps, and the ways a synth ends
# `x_line` moves in equal ratios, as a pitch does. In `zap` the envelope is not
# in charge of the end: `free_self_when_done` reads the pitch ramp's **done
# flag**. In `sweep` the ramp frees the synth itself, and runs at control rate:
# one value a block, for the same second. In `cut` an ordinary signal ends it:
# `free_self` frees the node while its input is above zero, and is a root of the
# def beside the ``out``, since nothing else reads it.

# %%
falling = x_line(3520.0, 440.0, 0.35)
sig = saw(free_self_when_done(falling)) * env_gen(Env.perc(0.005, 0.4)) * 0.2
zap = SynthDef("zap", out(0.0, dup(sig)))

cutoff = line(400.0, 6000.0, 1.2, DoneAction.FREE_SELF).at_rate("kr")
fade = env_gen(Env([0.0, 1.0, 1.0, 0.0], [0.05, 1.05, 0.1]))
sig = lpf(saw(220.0), cutoff) * fade * 0.15
opening = SynthDef("sweep", out(0.0, dup(sig)))

ends = free_self(line(0.0, 1.0, 0.8) - 0.75)      # above zero from 0.6 s on
sig = saw(330.0) * env_gen(Env([0.0, 1.0, 1.0], [0.05, 2.0])) * 0.15
cut = SynthDef("cut", out(0.0, dup(sig)), ends)

endings = pbind(instrument=pseq(["zap", "zap", "zap", "sweep", "cut"]),
                dur=pseq([0.4, 0.4, 0.6, 1.4, 0.8]))
bounce("synthdefs-ramps", endings, zap, opening, cut)

# %% [markdown]
# ## Wavetables
# `/buffer_gen` fills a buffer on the server: here a sine, eight partials of a
# saw, and a Chebyshev curve. `vosc` reads between two tables that stand side by
# side, so its position is the timbre, and `shaper` passes a signal through one:
# the louder the sine goes in, the more harmonics come out.

# %%
#: /buffer_gen flags: normalize (1), wavetable (2), clear (4).
WAVETABLE = 7


env = env_gen(Env.asr(attack=0.05, release=0.5), gate=control("gate", 1.0),
              done_action=DoneAction.FREE_SELF)
sig = vosc(control("pos", 0.0, lag=1.0), control("freq", 220.0)) * env * 0.1
morph = SynthDef("morph", out(0.0, dup(sig)))

driven = sine(control("freq", 330.0)) * control("drive", 0.1, lag=0.75)
sig = shaper(control("table"), driven) * env * 0.1
shaped = SynthDef("shaped", out(0.0, dup(sig)))

# %% [markdown]
# `render` makes an offline session of its own. Made by hand, what is sent
# before the clock starts (the buffers, the defs) is at the front of the score.

# %%
session = Session.nrt().activate()
# 2048 frames hold a table of 1024 points; `vosc` reads `pos` and `pos + 1`
round_ = Buffer.alloc(2048, 1)
bright = Buffer.alloc(2048, 1)
curve = Buffer.alloc(2048, 1)
round_.gen("sine1", WAVETABLE, 1.0)
bright.gen("sine1", WAVETABLE, *(1.0 / k for k in range(1, 9)))
curve.gen("cheby", WAVETABLE, 1.0, 0.0, 0.6, 0.0, 0.3)
morph.send()
shaped.send()


def tables():
    server = session.server
    voice = Synth("morph", {"pos": round_.bufnum})
    yield 0.5
    server.send_bundle(("/node_set", voice.id, "pos", bright.bufnum))
    yield 1.5
    server.send_bundle(("/node_set", voice.id, "gate", 0.0))
    yield 0.25
    answer = Synth("shaped", {"table": curve.bufnum})
    server.send_bundle(("/node_set", answer.id, "drive", 0.9))
    yield 1.0
    server.send_bundle(("/node_set", answer.id, "gate", 0.0))


Routine(tables).play()
stats = session.render(tail=0.6, path=OUT / "synthdefs-tables.wav")
print(f"synthdefs-tables.wav: {stats.duration:.2f} s, peak {max(stats.peak):.3f}")
session.close()
