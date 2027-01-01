#!/usr/bin/env python3
"""A buffer while it sounds: read, written, recorded into and looped.

What is in a buffer can change at any moment, whoever is playing it; only its
shape is fixed. So the client can read its samples, edit them and write them
back, and one synth can write where another reads.

- a table edited from here while an oscillator scans it;
- what a write out of the buffer does;
- a looper: a phrase recorded, held, layered and left to fade;
- a one-shot that is triggered again and frees itself;
- a delay whose line is a buffer, written to a file at the end.

It boots its own server and needs an audio device. Run it cell by cell
(``# %%``) or whole::

    python clients/python/examples/buffers/buffers.py
"""

# %%
import pathlib
import sys
import time

from clausters import Session
from clausters.defs import Buffer, DoneAction, Env, Group, Synth, SynthDef, control, env_gen, out, sine
from clausters.defs.ugens import (
    buf_comb_c,
    buf_rd,
    detect_silence,
    impulse,
    phasor,
    play_buf,
    record_buf,
)
from clausters.errors import CommandError

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

session = Session.live().activate()
server = session.server
SR = server.query_info().nominal_sample_rate

# %% [markdown]
# ## A table, edited while it sounds
# `buf_rd` reads where it is told, so a `phasor` going round 512 frames makes an
# oscillator of them. The def never changes: what is heard is the edit.
#
# `gen` has the server compute the table, `get_samples` brings it here and
# `set_samples` writes it back. A fade carved into one period leaves a step where
# it wraps, and a step is harmonics. `set_sample` writes a single one: put at the
# crest of the sine, far from its neighbours, it is a click in every period.

# %%
FRAMES = 512

table = Buffer.alloc(FRAMES, 1)
table.gen("sine1", 5, 1.0)               # normalized and cleared first
samples = list(table.get_samples())
print(f"read {len(samples)} samples, peak {max(abs(s) for s in samples):.3f}")

position = phasor(0.0, control("freq", 440.0) * FRAMES / SR, 0.0, FRAMES)
SynthDef("scan", out(0.0, buf_rd(control("bufnum", 0.0, "ir"), 0.0, position, 1.0)
                     * control("amp", 0.15))).send()
voice = Synth("scan", {"bufnum": table.bufnum})
time.sleep(1.0)
table.set_samples([s * (1.0 - i / FRAMES) for i, s in enumerate(samples)])
time.sleep(1.0)
table.set_samples(samples)               # the sine again
time.sleep(1.0)
table.set_sample(FRAMES // 4, -1.0)
time.sleep(1.0)
voice.free()

# %% [markdown]
# A read past the end gives what there is. A write past it is refused, because
# leaving samples out in silence would be a loss told as a success.

# %%
print(f"asked for 100 samples at the end, got {len(table.get_samples(FRAMES - 4, 100))}")
try:
    table.set_samples([0.0] * 100, start=FRAMES - 4)
except CommandError as e:
    print(f"refused: {e}")
table.free()

# %% [markdown]
# ## A looper
# `record_buf` writes a frame per sample and `play_buf` reads at the same rate,
# started after it, so the reader follows the writer and never meets it. What is
# written is `rec_level` times the new plus `pre_level` times what was there.
#
# The phrase is a note with silence after it, started by an `impulse` at the
# loop's own rate. **Every change is made in that silence**: what is written
# changes where the samples are zero, so no edge is ever stored, and the loop
# does not click.

# %%
LOOP = 2.0                               # the buffer, in seconds
NOTE = 1.5                               # the phrase in it

loop = Buffer.alloc(int(LOOP * SR), 1)
window = env_gen(Env([0.0, 1.0, 1.0, 0.0], [0.05, NOTE - 0.35, 0.3]), gate=impulse(1.0 / LOOP))
phrase = sine(control("freq", 330.0)) * window * control("amp", 0.2)
SynthDef("record", record_buf(control("bufnum", 0.0), 0.0, phrase, rec_level=control("rec", 1.0),
                              pre_level=control("pre", 0.0), loop=1.0)).send()
held = env_gen(Env.asr(0.05, 1.0, 0.3), gate=control("gate", 1.0),
               done_action=DoneAction.FREE_SELF)
played = play_buf(control("bufnum", 0.0), 0.0, 1.0, 1.0) * held * control("amp", 0.8)
SynthDef("loop", out(0.0, played), out(1.0, played)).send()
server.sync()

stage = Group()
recorder = Synth("record", {"bufnum": loop.bufnum}, target=stage)
player = Synth("loop", {"bufnum": loop.bufnum}, target=stage)
print("recording")
time.sleep(NOTE + (LOOP - NOTE) / 2)     # from here on, every step is in the silence
print("held: nothing new, what was there kept")
recorder.set({"rec": 0.0, "pre": 1.0})
time.sleep(LOOP)
print("a fifth on top, one pass")
recorder.set({"freq": 495.0, "rec": 1.0})
time.sleep(LOOP)
print("each pass fainter than the last")
recorder.set({"rec": 0.0, "pre": 0.5})
time.sleep(2 * LOOP)
recorder.set({"pre": 1.0})
time.sleep(LOOP)
recorder.free()

# %% [markdown]
# ## A one-shot
# This player does not loop: it goes from `start_pos` to the end, and its
# `done_action` frees the node there. Its trigger is the envelope's too, so a new
# one starts the grain again. The grain is shorter than the time between
# triggers, so the jump is made in silence.

# %%
trig = control("trig", 1.0, "tr")
shape = env_gen(Env([0.0, 1.0, 1.0, 0.0], [0.02, 0.15, 0.15]), gate=trig)
grain = play_buf(control("bufnum", 0.0), 0.0, 1.0, 0.0, trig, control("start_pos", 0.0),
                 DoneAction.FREE_SELF) * shape
SynthDef("oneshot", out(0.0, grain), out(1.0, grain)).send()
server.sync()

player.set({"gate": 0.0})                # the loop fades, then frees itself
time.sleep(0.5)
shot = Synth("oneshot", {"bufnum": loop.bufnum, "start_pos": 0.4 * SR}, target=stage)
time.sleep(0.4)
shot.set({"trig": 1.0})
time.sleep(0.4)
print(f"while it plays: {server.status().synths} synth")
time.sleep(1.4)
print(f"past its end: {server.status().synths}, it freed itself")

# %% [markdown]
# ## A delay whose line is a buffer
# `comb_c` keeps its line to itself; `buf_comb_c` keeps it in a buffer, where
# anything can read it. Once the echo has died away (`detect_silence` frees the
# synth) the line is written to a file like any other buffer.

# %%
line = Buffer.alloc(int(SR / 2), 1)
struck = sine(control("freq", 660.0)) * env_gen(Env.perc(0.01, 0.3)) * 0.3
echo = buf_comb_c(control("bufnum", 0.0), 0.0, struck, 0.18, 2.0)
SynthDef("echo", out(0.0, echo), out(1.0, echo),
         detect_silence(echo, 0.0005, 0.2, DoneAction.FREE_SELF)).send()
server.sync()
Synth("echo", {"bufnum": line.bufnum}, target=stage)
time.sleep(1.5)
line.write(OUT / "delay_line.wav", sample_format="float")
print("delay_line.wav: the line, with the echo in it")
time.sleep(1.5)
stage.free()

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    session.close()
else:
    print("up - Synth('loop', {'bufnum': loop.bufnum}), session.close() to end")
