#!/usr/bin/env python3
"""The audio editor over many files: a list, two windows, and saving.

A window of the audio editor holds a list of files. Each has its own cursor,
selection and undo, and only one is in view:

- several files in a window, and going from one to another;
- a second window, and a copy carried between them;
- what a file is when it is written: its rate, its format, its dither;
- what was changed and not saved, and a save that cannot be;
- the engine the applications play on, and what a window does at rest.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/editors/audio_files.py
"""

# %%
import pathlib
import sys
import time

from clausters import Session, SoundFile, open_app, render
from clausters.defs import ChannelList, Env, env_gen, sine
from clausters.errors import CommandError
from clausters.segments import Segment

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

session = Session.live().activate()
host = session.gui()


def tone(name: str, freq: float, channels: int) -> SoundFile:
    """A tone that fades, a little higher in each channel."""
    fading = env_gen(Env.perc(0.005, 1.9)) * 0.4
    render(ChannelList([sine(freq * (1 + c / 8)) for c in range(channels)]) * fading,
           dur=2.0, channels=channels, path=OUT / name)
    return SoundFile.open(OUT / name)


# %% [markdown]
# ## A list of files
# `open_file` adds to the window's list, and `focus_file` is what a press on a name
# does. The list is a panel, which can be hidden.

# %%
first = open_app(tone("files_a.wav", 440.0, 1), title="Three files")
first.open_file([tone("files_b.wav", 660.0, 2).path, tone("files_c.wav", 880.0, 6).path])
first.focus_file(0)
second = open_app(tone("files_d.wav", 550.0, 1), title="Another window")


def status():
    for editor in (first, second):
        names = [pathlib.Path(f.path).name for f in editor.files if f is not None]
        print(f"{editor.title}: {pathlib.Path(editor.file.path).name} of {names}, "
              f"{editor.file.frames} frames, {editor.file.channels} channels, "
              f"{'changed' if editor.dirty else 'saved'}")


status()

# %% [markdown]
# ## Each file has its undo, and the clipboard is one
# What is cut in a window is undone in that window and in no other. A copy goes
# wherever it is pasted: into another window, or onto every channel of a file with
# more of them. It outlives the file it came from.

# %%
second.select(Segment(second.file, int(0.5 * second.sample_rate), 0.1))
second.cut()
status()
second.undo()

first.select(Segment(first.file, int(0.2 * first.sample_rate), 0.3))
first.copy()
second.paste()
first.close_file(0)
first.focus_file(0)
first.paste()
status()

# %% [markdown]
# ## Written as something else
# The editor works in 32 bits at the file's rate. Saving is where a rate and a
# format are chosen, and a file of 16 bits or fewer can be dithered, with its
# noise shaped or not. `convert_bit_depth` does it to the take in hand, so that
# what it costs is heard; an undo takes it back.

# %%
first.save(OUT / "files_cd.wav", sample_format="int16", sample_rate=44_100, dither="shaped")
written = SoundFile.open(OUT / "files_cd.wav")
print(f"{written.sample_rate:.0f} Hz, {written.sample_format}")

second.convert_bit_depth("int8", dither="triangular")
second.undo()

# %% [markdown]
# ## Saved, and not
# Any edit after a save leaves the file changed again, and a window closed by hand
# with one asks first. A save that cannot be is an error, and changes nothing.

# %%
second.save(OUT / "files_saved.wav")
status()
try:
    second.save(OUT / "no such folder" / "d.wav")
except CommandError as error:
    print("refused:", error)

# %% [markdown]
# ## What it runs on
# The applications play on an engine of the window's program, whose rate is a
# preference; `None` is the sound card's own. And a window nobody touches does
# nothing: it draws when something changes or plays.

# %%
chosen = host.set_preferences({"engine": {"rate": None}})
print("the engine runs at", chosen["engine"]["rate"] or "the sound card's rate")
time.sleep(1.0)
doing = second.activity()
print(f"{doing['whole']} frames drawn so far, ticking for {', '.join(doing['demand']) or 'nothing'}")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    first.wait()
    session.close()
else:
    print("up - status() reads the two windows; session.close() to end")
