#!/usr/bin/env python3
"""Spectral processing: what a def does to the bins of a signal.

`fft` opens a **chain**: once per hop it takes a frame of the signal and gives
its spectrum, the ``pv_*`` UGens change the bins in place, and `ifft` gives the
signal back. `pv_kernel` takes the rule from you, as an expression over each
bin, and `conv` is the same transform put to another use: a signal through the
response of a room.

What this renders, **offline**, into ``clients/python/examples/out/``:

- a low pass made of silenced bins, closing;
- one chord through several operations, one after the other;
- a gate written as an expression, whose threshold rises with the frequency;
- noise that takes the spectrum of a melody, and keeps its last note;
- a pluck through a synthetic room, a partitioned convolution.

Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/spectral/spectral.py
"""

# %%
import math
import pathlib
import random

from clausters import Session, render
from clausters.defs import Buffer, DoneAction, Env, SynthDef, control, env_gen, out, sine
from clausters.defs.pv_expr import bin_index, mag, nbins, param
from clausters.defs.ugens import (
    conv,
    dseq,
    duty,
    fft,
    ifft,
    impulse,
    line,
    partconv_frames,
    pv_bin_scramble,
    pv_bin_shift,
    pv_brick_wall,
    pv_diffuser,
    pv_kernel,
    pv_mag_freeze,
    pv_mag_mul,
    pv_mag_smear,
    pv_rect_comb,
    saw,
    white_noise,
)
from clausters.seq import pbind, pseq

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

SR = 48000.0


def bounce(name: str, what, *defs: SynthDef, dur: float = 1.0, tail: float = 0.0):
    """Render ``what`` with the defs it names, to ``out/<name>.wav``."""
    path = OUT / f"{name}.wav"
    stats = render(what, defs=defs, dur=dur, tail=tail, path=path)
    print(f"{path.name}: {stats.duration:.2f} s, peak {max(stats.peak):.3f}")


def fade(seconds: float):
    """A sound that starts or ends at full level clicks: this opens and closes it."""
    return env_gen(Env([0.0, 1.0, 1.0, 0.0], [0.02, seconds - 0.12, 0.1]),
                   done_action=DoneAction.FREE_SELF)


# %% [markdown]
# ## A wall of bins
# `pv_brick_wall` silences every bin above a point of the spectrum (a negative
# `wipe`) or below it (a positive one), so the cut has no slope. Here it closes
# from the whole spectrum down to its lowest tenth. The source is on the left and
# the filtered one on the right, one window later: that is the latency of a chain.

# %%
noise = white_noise() * 0.2
closing = pv_brick_wall(fft(noise, fft_size=1024), line(0.0, -0.9, 2.8))
wall = SynthDef("wall", out(0.0, noise * fade(3.0)), out(1.0, ifft(closing) * fade(3.0)))
bounce("spectral_wall", wall, dur=3.1)

# %% [markdown]
# ## One chord, several operations
# An operation is a function from a chain to a chain, so each of these is the
# same def with another one in the middle: as it is, magnitudes smeared over
# their neighbours, bins moved up, a comb of bands, the lowest bins scrambled,
# and random phases, which take the attacks away. The ones with a trigger draw
# again each time it fires.

# %%
STEP = 1.2

operations = {
    "plain": lambda chain: chain,
    "smeared": lambda chain: pv_mag_smear(chain, 8.0),
    "shifted": lambda chain: pv_bin_shift(chain, 1.5, 4.0),
    "combed": lambda chain: pv_rect_comb(chain, 12.0, line(0.0, 1.0, STEP), 0.4),
    "scrambled": lambda chain: pv_bin_scramble(chain, 0.6, 0.1, impulse(4.0)),
    "diffused": lambda chain: pv_diffuser(chain, impulse(0.0)),
}

chord = (saw(330.0) + saw(415.0) + saw(495.0)) * 0.08
family = []
for name, operation in operations.items():
    sig = ifft(operation(fft(chord, fft_size=2048))) * fade(STEP)
    family.append(SynthDef(name, out(0.0, sig), out(1.0, sig)))

bounce("spectral_family", pbind(instrument=pseq(list(operations)), dur=STEP), *family, tail=0.2)

# %% [markdown]
# ## A rule of your own
# `pv_kernel` takes an expression over one bin, with the numbers of `pv_expr`:
# its magnitude, its phase, its index. This one reads as the rule it is: keep a
# bin whose magnitude is over a threshold that is `thresh` at the bottom of the
# spectrum and five times that at the top. `mag >= tilt` is 1 or 0, so the
# product **is** the gate.
#
# Magnitudes are sums over the window, not levels from 0 to 1: this noise spreads
# them from about 0.5 to 5 in a window of 1024. The threshold rises through that
# range, so the noise thins out from the top until only grains of it are left.

# %%
source = white_noise() * 0.25
tilt = param(0) * (1 + 4 * bin_index / nbins)
gated = pv_kernel(fft(source, fft_size=1024), mag=mag * (mag >= tilt),
                  params=[line(0.0, 3.0, 2.8)])
gate = SynthDef("gate", out(0.0, source * fade(3.0)), out(1.0, ifft(gated) * fade(3.0)))
bounce("spectral_gate", gate, dur=3.1)

# %% [markdown]
# ## Two chains
# `pv_mag_mul` scales the bins of one chain by the magnitudes of another, which
# has to have the same size: the noise takes the spectrum of three partials, and
# their melody is heard in it. Then `pv_mag_freeze` holds the magnitudes it has,
# so the melody goes on and the noise stays on the fourth note. The melody is on
# the left and the noise on the right.
#
# A product of two spectra has the scale of both, so the result needs a gain that
# is found by measuring it.

# %%
freq = duty(0.6, 0.0, dseq([440.0, 523.25, 659.25, 587.33, 440.0, 392.0]))
melody = sine(freq) + sine(freq * 2.0) * 0.5 + sine(freq * 3.0) * 0.25
crossed = pv_mag_mul(fft(white_noise(), fft_size=1024), fft(melody, fft_size=1024))
held = pv_mag_freeze(crossed, duty(dseq([2.3, 10.0]), 0.0, dseq([0.0, 1.0])))
cross = SynthDef("cross", out(0.0, melody * 0.08 * fade(3.6)),
                 out(1.0, ifft(held) * 0.01 * fade(3.6)))
bounce("spectral_cross", cross, dur=3.7)

# %% [markdown]
# ## Through a room
# A convolution plays a signal through an **impulse response**: what a room
# answers to a click. This one is made here, a noise that dies away. The server
# turns it once into the spectra of its parts (`prepare_partconv`, away from the
# audio thread), and `conv` reads that kernel, half a window late.
#
# The gain of a convolution is the energy of the response, which here is large,
# so the wet side is brought down. The pluck is on the left and the room on the
# right.

# %%
FFT_SIZE = 1024

rng = random.Random(2026)
frames = int(SR * 0.7)
response = [(rng.random() * 2.0 - 1.0) * math.exp(-5.0 * k / frames) * 0.4
            for k in range(frames)]
partitions = math.ceil(frames / (FFT_SIZE / 2))

session = Session.nrt().activate()
server = session.server
ir = Buffer.from_samples(response, 1, SR, server=server)
kernel = Buffer.alloc(partconv_frames(frames, FFT_SIZE), 1, server=server)
kernel.gen("prepare_partconv", FFT_SIZE, ir.bufnum)

pluck = sine(control("freq", 440.0)) * env_gen(Env.perc(0.002, 0.25)) * 0.5
wet = conv(pluck, kernel.bufnum, fft_size=FFT_SIZE, partitions=partitions)
# the room is in the synth, so the synth lives until its tail is over
opened = fade(1.2)
SynthDef("room", out(0.0, pluck * 0.6 * opened), out(1.0, wet * 0.04 * opened)).send(server)

session.play(pbind(instrument="room", freq=pseq([440.0, 329.63, 493.88, 440.0]), dur=0.8))
take = session.render(tail=1.0, path=OUT / "spectral_room.wav")
session.close()
print(f"spectral_room.wav: {take.duration:.2f} s, peak {max(take.peak):.3f}, "
      f"{partitions} partitions")
