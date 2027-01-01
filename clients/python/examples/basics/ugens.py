#!/usr/bin/env python3
"""A tour of the UGens a sound is made with: oscillators and filters, noise,
delays and the stereo field.

- **Subtractive**: a band-limited saw through a resonant filter whose cutoff
  has an envelope, and a filter whose response is a signal.
- **Noise**: white, pink and brown, noise as an instrument, and the two sources
  that look like noise and are not.
- **Delays**: a comb and a chain of allpasses, which is a small room.
- **The field**: where a source is, how wide the image is, a crossfade between
  sources, a ring of six channels folded into two; and what each pan law does
  to the level, measured.

Rendered **offline** into ``clients/python/examples/out/``: no server and no
audio device. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/basics/ugens.py
"""

# %%
import pathlib

from clausters import render
from clausters.defs import AddAction, DoneAction, Env, Synth, SynthDef, control, dup, env_gen, out, sine
from clausters.defs.ugens import (
    allpass_c,
    balance2,
    brown_noise,
    clip_noise,
    comb_c,
    crackle,
    decay2,
    dust,
    hpf,
    impulse,
    in_,
    leak_dc,
    lf_noise1,
    lf_tri,
    lin_pan2,
    lpf,
    mid_side,
    pan2,
    pan_az,
    pink_noise,
    pulse,
    rlpf,
    saw,
    select_x,
    splay,
    stereo_width,
    svf,
    svf_morph,
    white_noise,
    xfade2,
)
from clausters.seq import pbind, ppar, pseq

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)


def bounce(name: str, what, *defs: SynthDef, tail: float = 0.0):
    """Render ``what`` with the defs it names, to ``out/<name>.wav``."""
    path = OUT / f"{name}.wav"
    stats = render(what, defs=defs, tail=tail, path=path)
    print(f"{path.name}: {stats.duration:.2f} s, peak {max(stats.peak):.3f}")
    return stats


def held(name: str, sig, seconds: float = 1.6) -> SynthDef:
    """A def that sounds ``sig`` for a while and frees itself."""
    env = env_gen(Env([0.0, 1.0, 1.0, 0.0], [0.05, seconds - 0.2, 0.15]),
                  done_action=DoneAction.FREE_SELF)
    return SynthDef(name, out(0.0, sig * env))


def in_turn(*defs: SynthDef, dur: float = 1.6):
    """The defs one after another: `instrument` is a pattern as any key is."""
    return pbind(instrument=pseq([d.name for d in defs]), dur=dur)


# %% [markdown]
# ## Subtractive
# A saw has every harmonic, and the filter decides which are heard. Its cutoff
# opens on the attack and closes over the tail, so a note is bright and then
# dark. `svf` gives the three responses of one filter as three gains, and
# `svf_morph` makes them of one position: lowpass, bandpass, highpass and every
# mix between, which is a signal here.

# %%
def pluck() -> SynthDef:
    freq = control("freq", 220.0)
    opening = env_gen(Env([8.0, 1.0], [0.6], "exp"))
    env = env_gen(Env.perc(0.01, 0.9), done_action=DoneAction.FREE_SELF)
    sig = rlpf(saw(freq), freq * opening, q=6.0) * env * control("amp", 0.2)
    return SynthDef("pluck", out(0.0, dup(sig)))


def morphing() -> SynthDef:
    position = lf_tri(0.7) + 1.0                 # 0..2: low, band, high
    env = env_gen(Env.perc(0.05, 1.2), done_action=DoneAction.FREE_SELF)
    sig = svf(pulse(control("freq", 220.0), 0.35), 900.0, 0.3, *svf_morph(position))
    return SynthDef("morphing", out(0.0, dup(sig * env * control("amp", 0.15))))


# %% [markdown]
# ## Delays
# A comb is an echo train that takes ``decaytime`` to fall 60 dB. An allpass
# scatters the phase and leaves the level of every frequency alone, so a chain
# of them, at delays with no common measure, is heard as a space. This synth
# reads the outputs and writes on them again, so it runs after the voices: at
# the tail of the root group.

# %%
def room() -> SynthDef:
    wet = comb_c(in_(0.0), 0.093, 2.5)
    for delay in (0.0043, 0.0071, 0.0113):
        wet = allpass_c(wet, delay, 1.6)
    return SynthDef("room", out(0.0, dup(lpf(wet, 4500.0) * 0.3)))


line = [220.0 * 2 ** (d / 12) for d in [0, 3, 5, 7, 10, 12, 10, 7]]
voices = ppar([pbind(instrument="pluck", freq=pseq(line), dur=0.25, amp=0.18),
               pbind(instrument="morphing", freq=pseq([165.0, 220.0]), dur=1.0, amp=0.12)])


def subtractive():
    Synth("room", action=AddAction.TAIL)
    voices.play()
    yield 2.0


bounce("ugens-subtractive", subtractive, pluck(), morphing(), room(), tail=2.5)

# %% [markdown]
# ## Noise
# White is flat, pink falls 3 dB an octave and brown 6, at the same nominal
# level. A hi-hat is `clip_noise` through a highpass with a `decay2` for its
# shape: the impulse is the note. The wind under it is brown noise through a
# filter that an `lf_noise1` moves: the LF noises are modulation.
#
# `dust` is random in **time**: a mean density, with clusters and gaps.
# `crackle` has no random generator at all, and gives the same signal each time;
# it is one-sided, so `leak_dc` takes its offset away.

# %%
def kit():
    hat = hpf(clip_noise(), 7000.0) * decay2(impulse(8.0), 0.001, 0.06) * 0.25
    wind = rlpf(brown_noise(), lf_noise1(0.4) * 500.0 + 800.0, q=3.0) * 0.6
    return dup((hat + wind) * 0.4)


def grit():
    sparks = dust(12.0) * decay2(dust(12.0), 0.001, 0.09)
    return dup((sparks + leak_dc(crackle(1.7)) * 0.6) * 0.4)


noises = [held("white", dup(white_noise() * 0.25)), held("pink", dup(pink_noise() * 0.25)),
          held("brown", dup(brown_noise() * 0.25)), held("grit", grit()), held("kit", kit())]
bounce("ugens-noise", in_turn(*noises), *noises, tail=0.1)

# %% [markdown]
# ## The stereo field
# `pan2` gives two channels, a list, and its position is a signal read at every
# sample. `splay` spreads a bank across the field. `stereo_width` moves nothing:
# it scales what differs between the channels, 0 mono and 2 wide, and `mid_side`
# is its matrix, to do something between the two halves (here, dull the centre
# and leave the sides). `select_x` crossfades along a list of sources and
# `xfade2` between two. `pan_az` places a source on a ring of any size, six
# channels here, each then panned by hand into two.

# %%
def crossing():
    voice = rlpf(saw(220.0), lf_noise1(0.5) * 400.0 + 1200.0, q=2.0) * 0.25
    return pan2(voice, lf_tri(1.5))


def bank():
    pulses = [pulse(330.0 * (1 + 0.01 * k), 0.3 + 0.05 * k) for k in range(6)]
    return splay(pulses, level=0.1)


def sides():
    return [rlpf(saw(freq), 1600.0, q=1.5) * 0.2 for freq in (220.0, 222.0)]


def dulled():
    left, right = sides()
    mid, side = mid_side(left, right + pink_noise() * 0.3)
    return mid_side(rlpf(mid, 700.0, q=0.9), side)


def sources():
    voice = select_x(lf_tri(0.35) + 1.0, sine(330.0), pulse(330.0, 0.25), saw(330.0))
    return pan2(xfade2(voice, rlpf(voice, 2600.0, q=4.0), lf_tri(0.6)) * 0.25, -0.4)


def ring():
    source = rlpf(pulse(440.0, 0.2), 2400.0, q=3.0) * 0.4
    speakers = pan_az(6, source, lf_tri(0.4), level=0.5, orientation=0.0)
    placed = [pan2(channel, -1.0 + 2.0 * k / 5.0) for k, channel in enumerate(speakers)]
    return sum(placed[1:], start=placed[0])


near, far = sides()
places = [held("crossing", crossing()), held("bank", bank()),
          held("width", stereo_width(near, far, lf_tri(0.5) + 1.0)),
          held("dulled", dulled()), held("sources", sources()), held("ring", ring())]
bounce("ugens-field", in_turn(*places), *places, tail=0.1)

# %% [markdown]
# ## What a pan law does to the level
# One steady tone, and what is left of it in each channel and in their sum over
# two, against the tone with no panner. Equal power (`pan2`) keeps the loudness
# across the field and makes the centre 3 dB louder in mono; constant amplitude
# (`lin_pan2`) is exact in mono and dips at the centre; `balance2` takes 3 dB
# from a pair that is already where it should be. The width changes the channels
# and never the mono.

# %%
tone = sine(440.0) * 0.4
near, far = pan2(tone, -0.3)
laws = {
    "no panner": dup(tone),
    "pan2, centre": pan2(tone, 0.0),
    "pan2, left": pan2(tone, -1.0),
    "lin_pan2, centre": lin_pan2(tone, 0.0),
    "lin_pan2, left": lin_pan2(tone, -1.0),
    "balance2, centre": balance2(tone, tone, 0.0),
    "width 1": stereo_width(near, far, 1.0),
    "width 2": stereo_width(near, far, 2.0),
    "width 0": stereo_width(near, far, 0.0),
}


def rms(samples) -> float:
    return (sum(s * s for s in samples) / len(samples)) ** 0.5


reference = 0.4 / 2 ** 0.5
print(f"\n{'':18} left  right   mono")
for law, pair in laws.items():
    take = render(pair, dur=0.1).samples
    left, right = take[0::2], take[1::2]
    mono = [(a + b) / 2 for a, b in zip(left, right)]
    print(f"{law:18} {rms(left) / reference:.2f}   {rms(right) / reference:.2f}   "
          f"{rms(mono) / reference:.2f}")
