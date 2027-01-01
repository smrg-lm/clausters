#!/usr/bin/env python3
"""The audio editor over one take: what it does, said from a program.

`open_app` opens a `SoundFile` in the audio editor, and everything a menu, a key
or a tool of its window does is a method of what it returns:

- a selection, cut and pasted, and the spans of files the take is then made of;
- its level: a gain, a peak brought to a level, an envelope heard before it is
  applied;
- samples drawn, and the two pictures of a take;
- playing it: from where, a span over and over, slower;
- a region of the spectrum, measured, heard alone and cut;
- many channels: folded, edited one by one, mixed.

In the window: drag to select, Ctrl+X, Ctrl+C and Ctrl+V, the space bar to play,
the wheel with Ctrl to zoom, Ctrl+Z to undo. ``audio_files.py`` has several files
and windows, and the editor's manual the rest.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/editors/edit_audio.py
"""

# %%
import pathlib
import sys
import time

from clausters import Session, SoundFile, open_app, render
from clausters.defs import ChannelList, Env, env_gen, sine
from clausters.segments import Segment

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

session = Session.live().activate()
session.gui()

# %% [markdown]
# ## A take, and its editor
# Two seconds of a tone that fades, rendered to a file. `selected` is a `Segment`,
# a file with a start and a length, and is what a program selects with too. The
# take's own file is not touched until it is saved.

# %%
fading = env_gen(Env.perc(0.005, 1.9))
render(sine(440.0) * fading * 0.5, dur=2.0, channels=1, path=OUT / "edit_audio.wav")
take = SoundFile.open(OUT / "edit_audio.wav")
rate = take.sample_rate

editor = open_app(take, title="A take")
transport = editor.transport

# %% [markdown]
# ## Cut and paste
# An edit moves no samples: the take becomes a list of spans of files, in the
# order they play, which is why undoing one costs nothing. `parts` is that list.

# %%
editor.select(Segment(editor.file, 0, 0.25))
editor.cut()
transport.locate(1.0)
editor.paste()
editor.insert(Segment(take, 0, 0.1), int(0.5 * rate))
for part in editor.parts:
    print(f"{pathlib.Path(part['path']).name}: {part['start']} + {part['frames']} frames")
editor.undo()

# %% [markdown]
# ## Its level
# An edit is of what is selected. The envelope is drawn over the waveform, in
# seconds, and is only heard until `apply` makes it samples; `cancel_process` puts
# it away.

# %%
editor.select_all()
editor.normalize(-6.0)
editor.select(Segment(editor.file, int(1.0 * rate), 0.5))
editor.gain(3.0)
editor.unselect()
editor.show_envelope()
editor.set_envelope([0, 0, 3, 0, 0.5, 1, 1, 0, 2.0, 0.25, 1, 0])
editor.hear_process()
editor.apply()

# %% [markdown]
# ## Samples, and the spectrogram
# A stroke goes through the points it is given, a frame and a value each; the
# window draws one with Alt and a drag once the samples can be told apart. The
# spectrogram is another picture of the same take, alone or under the waveform.

# %%
at = int(0.5 * rate)
editor.draw([(at, 0.0), (at + 960, 0.6), (at + 1920, 0.0)])
editor.move_sample(at + 4800, -0.6)
editor.view_both()

# %% [markdown]
# ## Playing it
# The transport is the take's: a position, a span and whether it repeats. A span
# selected is what plays. `set_listening` is for the ear alone, a level and a
# speed at the pitch it has, and leaves the take as it is.

# %%
transport.play(0.0)
time.sleep(1.0)
editor.select(Segment(editor.file, int(0.5 * rate), 0.25))
transport.loop()
transport.play()
time.sleep(1.0)
transport.stop()
transport.unloop()
editor.unselect()
editor.set_listening(gain=0.5, speed=0.5)
transport.play(0.0)
time.sleep(1.0)
transport.stop()
editor.set_listening(gain=1.0, speed=1.0)

# %% [markdown]
# ## A region of the spectrum
# A whistle over a tone. The region is a time and a band of frequencies, which the
# pointer draws with the box, the lasso or the brush. It can be measured and heard
# by itself, and cutting it takes the whistle and leaves the tone.

# %%
whistle = sine(3000.0) * env_gen(Env([0.0, 1.0, 0.0], [1.0, 1.0], "sin")) * 0.2
render(sine(660.0) * 0.3 + whistle, dur=2.0, channels=1, path=OUT / "edit_audio_whistle.wav")
spectral = open_app(SoundFile.open(OUT / "edit_audio_whistle.wav"), title="A whistle over a tone")
spectral.set_spectral(tool="box", brush=48)
spectral.select_region(0.5, 1.5, 2700, 3300)
print(f"the whistle: {spectral.measure_region()['channels'][0]['rms']:.3f} RMS")
spectral.hear_region(True)
spectral.transport.play()
time.sleep(1.5)
spectral.transport.stop()
spectral.hear_region(False)
spectral.cut()

# %% [markdown]
# ## Eight channels
# A channel folded takes less room, and `edit_channels` says which ones the next
# edit is of: here the start of the first is pasted over the third.
#
# A matrix makes the channels anew. A list is an order; a list of lists says how
# much of each old one goes into each new one, and two rows make it a stereo take.

# %%
render(ChannelList([sine(440.0 * (1 + c / 4)) for c in range(8)]) * fading * 0.3,
       dur=2.0, channels=8, path=OUT / "edit_audio_8ch.wav")
wide = open_app(SoundFile.open(OUT / "edit_audio_8ch.wav"), title="Eight channels")
wide.fold_channel(1)
wide.fold_channel(4)
wide.edit_channels([0])
wide.select(Segment(wide.file, 0, 0.25))
wide.copy()
wide.unselect()
wide.edit_channels([2])
wide.transport.locate(1.0)
wide.paste()

wide.channel_matrix([7, 6, 5, 4, 3, 2, 1, 0])
wide.channel_matrix([[0.25, 0.0] * 4, [0.0, 0.25] * 4])
wide.swap_channels()
print(f"{wide.file.channels} channels")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("up - edit the take in its window; session.close() to end")
