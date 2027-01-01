#!/usr/bin/env python3
"""Sequencing inside a def: the demand UGens.

A ``d*`` UGen is a **stream**: it has no samples, only a next value, and gives
it when something asks. `demand` asks at each trigger, `duty` after each
duration, which is a stream too. Streams nest: a slot of a `dseq` can be another
stream, drained and then started again on the next pass. So a whole sequencer is
one synth, sent once, with nothing to send while it plays.

What this renders, **offline**, into ``clients/python/examples/out/``:

- six short sequences, one idea each;
- a sequencer with a bass, two synths that share a clock and cannot drift;
- what each stream gives, as numbers: every line is a render whose samples are
  the values of the stream.

Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/basics/demand.py
"""

# %%
import pathlib

from clausters import render
from clausters.defs import DoneAction, Env, Synth, SynthDef, control, dup, env_gen, out, sine
from clausters.defs.ugens import (
    dbrown,
    decay2,
    demand,
    drand,
    dseq,
    dseries,
    dshuf,
    dstutter,
    dswitch1,
    duty,
    dxrand,
    impulse,
    latch,
    line,
    lpf,
    pan2,
    pulse_divider,
    rlpf,
    saw,
    tduty,
    toggle_ff,
    white_noise,
)
from clausters.seq import pbind, pseq

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)


def bounce(name: str, what, *defs: SynthDef, tail: float = 0.0):
    """Render ``what`` with the defs it names, to ``out/<name>.wav``."""
    path = OUT / f"{name}.wav"
    stats = render(what, defs=defs, tail=tail, path=path)
    print(f"{path.name}: {stats.duration:.2f} s, peak {max(stats.peak):.3f}")


# %% [markdown]
# ## Six sequences
# - `melody`: five pitches against three durations, two streams that meet again
#   after fifteen notes.
# - `phrase`: a stream whose slots are streams: four rising notes, two drawn from
#   a set, one fixed.
# - `stutter`: each note repeated, how many times drawn too.
# - `riff`: `dshuf` shuffles once and repeats that order, so it is learned.
# - `walk`: a stream that is no pitch: a cutoff that walks, folded at its bounds.
# - `accents`: `tduty` puts each value on one sample, a trigger with a level.

# %%
SECONDS = 2.4


def section(name: str, sig, pan: float = 0.0) -> SynthDef:
    env = env_gen(Env([0.0, 1.0, 1.0, 0.0], [0.05, SECONDS - 0.2, 0.15]),
                  done_action=DoneAction.FREE_SELF)
    return SynthDef(name, out(0.0, pan2(sig, pan) * env))


# `repeats=0` keeps a stream going for as long as its synth lives
pitches = dseq([74, 77, 81, 84, 79], repeats=0)
durations = dseq([0.25, 0.25, 0.5], repeats=0)
nested = dseq([dseries(4, 72, 2), drand([84, 87, 91], repeats=2), 72], repeats=0)
stuttered = dstutter(drand([1, 2, 4], repeats=0), drand([76, 79, 83, 88], repeats=0))
riff = dshuf([60, 67, 63, 72], repeats=0)
cutoff = duty(0.125, level=dbrown(repeats=0, lo=600.0, hi=5000.0, step=900.0))
hits = tduty(dseq([0.125, 0.125, 0.25], repeats=0),
             level=dseq([1.0, 0.3, 0.5, 0.3], repeats=0))

parts = [
    section("melody", lpf(saw(duty(durations, level=pitches).midicps()), 3000.0) * 0.15, -0.3),
    section("phrase", sine(duty(0.2, level=nested).midicps()) * 0.2, 0.3),
    section("stutter", rlpf(saw(duty(0.08, level=stuttered).midicps()), 2400.0, q=3.0) * 0.1),
    section("riff", lpf(saw(duty(0.25, level=riff).midicps()), 1200.0) * 0.2),
    section("walk", rlpf(saw(220.0), cutoff, q=6.0) * 0.12, -0.15),
    section("accents", decay2(hits, 0.005, 0.12) * sine(1800.0) * 0.3, 0.4),
]
in_turn = pbind(instrument=pseq([p.name for p in parts]), dur=SECONDS)
bounce("demand-sequences", in_turn, *parts, tail=0.1)

# %% [markdown]
# ## A sequencer in one synth
# One `impulse` is the clock and everything reads it as a **trigger**: the
# pitches (`demand`), an accent one step in four (`pulse_divider`), the filter
# that opens every other step (`toggle_ff`), the noise it samples and holds
# (`latch`). There is no envelope generator: `decay2` makes a note of each
# impulse, as loud as the impulse is. The bass is the same clock divided by four,
# in another synth, so the two never part.

# %%
def sequencer() -> SynthDef:
    clock = impulse(control("tempo", 6.0))
    degree = demand(clock, 0.0, dseq([0, 3, 5, 7, 10, 12, 10, 3], repeats=0))
    accent = pulse_divider(clock, 4.0, 3.0)      # from the first step, not the fourth
    env = decay2(clock + accent, 0.004, 0.22)
    held = latch(white_noise() * 1500.0 + 2500.0, clock) * (1.0 + toggle_ff(clock))
    sig = rlpf(saw((degree + 57.0).midicps()), held, q=5.0) * env * control("amp", 0.18)
    return SynthDef("sequencer", out(0.0, dup(sig)))


def bass() -> SynthDef:
    clock = pulse_divider(impulse(control("tempo", 6.0)), 4.0, 3.0)
    degree = demand(clock, 0.0, dseq([0, 5], repeats=0))
    sig = lpf(saw((degree + 45.0).midicps()), 900.0) * decay2(clock, 0.01, 0.5)
    return SynthDef("bass", out(0.0, dup(sig * control("amp", 0.2))))


def both():
    voices = [Synth("sequencer"), Synth("bass")]
    yield 4.0                                    # four seconds, and nothing sent
    for voice in voices:
        voice.server.send_bundle(("/node_free", voice.id))


bounce("demand-sequencer", both, sequencer(), bass())

# %% [markdown]
# ## What each stream gives
# A `duty` on a slow clock with nothing after it writes the values themselves, so
# a sample in the middle of a slot is the value of that slot, and the silence
# after them is the end of the stream.

# %%
SLOT = 0.01
RATE = 48_000


def values(stream, slots: int = 12) -> "list[float]":
    """The first values of ``stream``, read from its samples."""
    ends = line(0.0, 1.0, slots * SLOT, DoneAction.FREE_SELF)
    steps = duty(SLOT, level=stream, done_action=DoneAction.FREE_SELF)
    probe = SynthDef("probe", out(0.0, steps), ends)
    take = render(probe, dur=slots * SLOT, channels=1).samples
    read = [take[int((k + 0.5) * SLOT * RATE)] for k in range(slots)]
    return [round(v, 2) for v in read[:read.index(0.0) if 0.0 in read else slots]]


for what, stream in [
    ("dseq counts its passes", dseq([1, 2, 3], repeats=2)),
    ("drand counts its items", drand([4, 5, 6], repeats=2)),
    ("a nested stream is drained and restarted", dseq([dseries(3, 1, 1), 9], repeats=2)),
    ("dstutter repeats each item", dstutter(3, dseries(3, 1, 1))),
    ("dswitch1 takes one item and leaves the others",
     dswitch1(dseq([0, 1, 0, 1], repeats=1), dseries(4, 1, 1), dseries(4, 10, 10))),
    ("dshuf repeats the order it drew", dshuf([1, 2, 3, 4], repeats=2)),
    ("dxrand never repeats a value", dxrand([1, 2, 3], repeats=0)),
    ("dbrown walks and folds at a bound", dbrown(repeats=0, lo=2.0, hi=5.0, step=0.5)),
]:
    print(f"{what}:", *(f"{v:g}" for v in values(stream)))
