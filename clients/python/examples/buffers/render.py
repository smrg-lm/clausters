#!/usr/bin/env python3
"""From an algorithm to a file, and from the file to a server.

**Render** is the change of state: a pattern, which has no samples, becomes
samples, in a process with no server and no audio device. An offline session
plays what any session plays; its clock writes an OSC score, and the renderer
runs it as fast as it can.

- a phrase rendered to a file, and the seed that gives the same take again;
- its score read as events, changed, and rendered again;
- the file read back in this process;
- a take measured as broadcast measures it, in LUFS and dBTP;
- the file loaded in a server that is running, and played;
- what that server sounds, recorded into another file.

The files go to ``clients/python/examples/out/``. Only the last two parts need
an audio device. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/buffers/render.py
"""

# %%
import math
import pathlib
import sys
import time

from clausters import Session, SoundFile, data, play, render
from clausters.defs import Buffer
from clausters.render import channels
from clausters.seq import EventSequence, pbind, pn, pseq, pwhite

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

SR = 48000.0

# %% [markdown]
# ## A phrase, offline
# The same `pbind` as live, on an offline session. A render ends at the last
# thing its score does, which here is the last note's release beginning, so
# `tail` says how long to go on: with none, the end of the take is a click.
#
# A session has a seed for what its patterns draw, and a render another one for
# the noise inside the defs. `stats.seed` is the one it used: pass it back as
# ``seed=`` and the take is the same, sample by sample.

# %%
session = Session.nrt().activate()
session.clock.set_tempo(2.0)
session.seed(1)
session.play(pbind(
    degree=pseq([0, 2, 4, 7, 4, 2], repeats=2),
    dur=0.5,
    amp=pwhite(0.1, 0.2),
    pan=pwhite(-0.6, 0.6),
))
phrase = OUT / "phrase.wav"
stats = session.render(sample_rate=SR, channels=2, tail=0.5, path=phrase)
print(f"{phrase.name}: {stats.events} events, {stats.frames} frames, {stats.duration:.2f} s")
print(f"peak {max(stats.peak):.3f}, seed {stats.seed}")

# %% [markdown]
# ## The score as events
# What was rendered is an OSC score: commands at seconds. `from_osc_score` reads
# each synth started and released as a note, with its pitch and its length, and
# any other command as an event with its message. Here every note goes up a
# fifth, and `to_osc_score` writes the commands again.

# %%
take = EventSequence.from_osc_score(session.server.interface.score)
for event in take.events:
    if event.get("type") == "note":
        print(f"{event.at:5.2f} s  {event.get('freq'):7.2f} Hz  {event.get('sustain'):.2f} s")
        event["freq"] = event.get("freq") * 1.5
higher = render(take.to_osc_score().bytes(), sample_rate=SR, path=OUT / "phrase_higher.wav")
print(f"phrase_higher.wav: {higher.duration:.2f} s, a fifth up")
session.close()

# %% [markdown]
# ## The file, read back
# `SoundFile` reads it in this process, through the decoder the server uses, and
# `channels` takes the channels apart: samples travel interleaved everywhere.

# %%
audio = SoundFile.open(phrase)
left, right = channels(audio.read(), audio.channels)
peaks = [max(abs(s) for s in side) for side in (left, right)]
same = all(abs(a - b) < 1e-6 for a, b in zip(peaks, stats.peak))
print(f"{audio.frames} frames of {audio.channels} channels; the render's peaks: {same}")

# %% [markdown]
# ## How loud it is
# A peak says how close a signal came to full scale, and nothing about how loud
# it sounds. **Integrated loudness** does: the level a listener would say the
# take has, without its silences. The range is how much it moves, and the **true
# peak** is the wave's own between the samples.
#
# This take is a quiet verse and a loud chorus. With no `path` the samples stay
# here, and the functions that measure them are the ones the meters use. The
# last line is the gain that takes it to the level of a broadcast, -23 LUFS, and
# whether the true peak stays under its ceiling, -1 dBTP.

# %%
TARGET = -23.0
CEILING = -1.0

session = Session.nrt().activate()
session.clock.set_tempo(2.0)
session.play(pbind(
    freq=pseq([523.25, 659.25, 783.99, 1046.5, 783.99, 659.25], repeats=22),
    dur=0.25,
    amp=pseq([pn(0.03, 64), pn(0.3, 64)]),
))
stats = session.render(sample_rate=SR, channels=2, tail=0.5)
session.close()

measured = data.loudness(stats.samples, stats.channels, stats.sample_rate)
peak = max(data.true_peak(stats.samples, stats.channels, c) for c in range(stats.channels))
dbtp = 20.0 * math.log10(peak)
print(f"integrated {measured.integrated:.1f} LUFS, range {measured.range:.1f} LU")
print(f"short-term {measured.short_term_max:.1f} LUFS at most, true peak {dbtp:.1f} dBTP")
gain = TARGET - measured.integrated
print(f"to {TARGET:.0f} LUFS: {gain:+.1f} dB, a true peak of {dbtp + gain:.1f} dBTP, "
      f"{'under' if dbtp + gain <= CEILING else 'over'} {CEILING:.0f}")

# %% [markdown]
# ## In a server that is running
# A file is the way from one world to the other: the server reads it into a
# buffer, and the buffer plays. `play` takes its own player for one; `basics/`
# and `buffers/buffers.py` write theirs.

# %%
session = Session.live().activate()
buffer = Buffer.read(phrase)
info = buffer.info()
print(f"buffer {buffer.bufnum}: {info.frames} frames, {info.channels} channels, "
      f"{info.sample_rate:.0f} Hz")
play(buffer)
time.sleep(info.frames / info.sample_rate + 0.3)

# %% [markdown]
# ## What a server sounds, in a file
# A render is for what a score says. What a server plays as it goes, a hand on a
# control included, is **recorded**: `record` writes everything that reaches its
# outputs, whoever makes it, until `stop_recording`. `prepare_for_record` makes
# the node that records and leaves it waiting, so the take begins at once.

# %%
session.server.prepare_for_record(OUT / "recorded.wav")
session.server.record()
play(buffer)
time.sleep(info.frames / info.sample_rate + 0.3)
recorded = SoundFile.open(session.server.stop_recording())
print(f"recorded.wav: {recorded.frames} frames of {recorded.channels} channels")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    session.close()
else:
    print("up - play(buffer), session.close() to end")
