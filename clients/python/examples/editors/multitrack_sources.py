#!/usr/bin/env python3
"""The multitrack's sources: a list to place from, and an inspector.

A multitrack keeps the sound files it reads as its **sources**, whether or not
a region reads them yet. View > Sources shows them in a list left of the
tracks: a row each, with how many regions read it (*Used*) and its shape --
the rate, the depth, the channels and the length. Under the list the
**inspector** says what the chosen file is: where it is, its container and
sample format, its size and the tags its header carries. Its *Analyze* button
measures the file -- per channel the peak and the true peak, the DC offset and
the RMS, and the loudness of the whole -- without editing anything.

**Placing.** Drag rows of the list onto the tracks: each source lands as a
region of its whole take where it was let go, the first on the track under
the pointer and each further one on the track below (a new track where there
is none). One drop is one entry of the history. A file dragged from the
project's file tree, or from the desktop's file manager, is imported there
the same way (onto a page it is copied first into the page's storage, in
``dropped/``). From a script the same is ``editor.place(sources, at=,
track=)``.

The script renders two takes -- a tone at a known level and a chord --
imports them into the sources only (``place=False``), shows the list, places
the tone, and measures it.

What to do in the window:

- **Drag the chord's row** onto the tracks, beside the tone: a box lands where
  it is let go. Ctrl+Z takes it back.
- **Select both rows** (Ctrl+click) and drag them together: two boxes, on the
  track under the pointer and the one below, one Ctrl+Z.
- **Click a row**: the inspector shows its file; *Analyze* (or Process >
  Analyze statistics) measures it. The tone reads a peak of -6 dBFS, an
  average RMS of -6 dB (AES17, which reads a sine's RMS at its peak) and an
  integrated loudness of -9 LUFS.
- **Double click a row**: its file opens in the audio editor.
- **Drag a sound file from the desktop's file manager** onto a track: it is
  imported where it is let go, as a source of the list and a box there.
- **Drag a sound file onto the list** instead: it is imported into the
  sources only, a row of the list on no track.

Run it as a script (``python multitrack_sources.py``) or cell by cell
(``# %%``). Needs a display and a GPU adapter.
"""

# %%
import os
import sys

from clausters import Session, SoundFile, Synth, open_app
from clausters.defs import SynthDef, out
from clausters.defs.ugens import sine
from clausters.gui.editing import MultitrackFile

SR = 48_000.0
TAKE_DUR = 3.0
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "out")
os.makedirs(OUT, exist_ok=True)

# %% [markdown]
# ## Two takes on disk
# A 997 Hz tone at half of full scale (a peak of -6 dBFS), and a chord of
# three tones. They go to `examples/out/`, the git-ignored directory every
# generator in this tree writes to.

# %%
def gentake(name: str, expr, secs: float = TAKE_DUR) -> str:
    """Render ``expr`` for ``secs`` seconds offline, write it in ``out/``,
    and hand back the file's path."""
    session = Session.nrt()          # beats == seconds
    server = session.server
    SynthDef(name, out(0.0, expr)).send(server)
    node = Synth(name, server=server)
    server.send_bundle_after(secs, ("/node_free", node.id))
    stats = session.render(sample_rate=SR, channels=1)
    path = os.path.join(OUT, f"multitrack_sources-{name}.wav")
    SoundFile.write(path, list(stats.samples), 1, SR, sample_format="float")
    return path


TONE = gentake("tone", sine(997.0) * 0.5)
CHORD = gentake("chord", (sine(523.25) + sine(659.25) + sine(783.99)) * 0.2)

# %% [markdown]
# ## The multitrack, and its sources
# Both files brought in as sources only: no track yet, the list shows them.

# %%
saved = MultitrackFile()
saved.save(os.path.join(OUT, "multitrack_sources.clmt"))

session = Session.live()
session.gui()          # the host, which holds the multitrack
editor = open_app(saved, title="sources")

tone = editor.import_audio([TONE, CHORD], place=False)[0]
editor.show_panel("sources")

# %% [markdown]
# ## Placed, and inspected
# The tone placed at one second, as a drop of its row places it; then what the
# inspector shows of it, and its statistics.

# %%
editor.place(tone, at=1.0)

info = editor.file_info(tone)
print(info["name"], info["container"], info["sample_format"], info["rate"], info["seconds"])

statistics = editor.analyze(tone)
peak = statistics["channels"][0]["peak"]
print(f"peak {peak:.3f}, integrated {statistics['loudness']['integrated']:.2f} LUFS")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("open -- drag the list's rows onto the tracks; a double click edits one")
