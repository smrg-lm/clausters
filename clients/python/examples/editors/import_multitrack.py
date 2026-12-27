#!/usr/bin/env python3
"""``import_audio`` and ``import_midi``: files brought into a multitrack.

What File > Import does in the multitrack's window, done from the script: a
sound file or a MIDI file becomes a **source** of the multitrack and a **box** on
a track, every box starting at one instant, and the whole import is **one
entry of the history** -- one Ctrl+Z takes it back.

**Where they land.** The first file goes on the track named (``track=``), on
top of what it overlaps there; each further file on a new track of its own
right below it, named after its file and as wide as it. With no track named
every file goes on a new track at the end. In the window the track is the one
the hand holds, and the instant is the mark.

**A file is read where it is, and never written.** ``copy=True`` copies a
sound file into the multitrack's ``audio/`` folder first, and the multitrack reads
the copy; a compressed file (FLAC, Ogg, MP3...) is always decoded there, since
a box reads its samples in place. A MIDI file whole is a source as a sound
file is: the multitrack names the file itself, and an edit of its notes is saved
into the multitrack's ``sequences/`` folder, the user's file left as it was. With
``split`` (the default) each MIDI track that plays notes is a box of its own.

What to do in the window:

- **File > Import > Audio file...** (Ctrl+Shift+I): choose one file or several
  in ``clients/python/examples/out/`` -- the takes this file wrote -- then
  whether they are read where they are or copied into the multitrack's folder.
  Click a track header first and the first file lands on that track.
- **File > Import > MIDI file...**: choose
  ``import_multitrack-melody.mid``, then a track for each MIDI track or one
  box, and whose tempo map the ruler follows.
- **Track > Add track of notes** and **Add box of notes** begin a part with no
  file: the box goes on the track held, over the time range or a bar long.
- **Ctrl+Z** takes a whole import back, however many tracks it made.
- **Double click the melody's box** to open its roll; an edit there and a
  save (Ctrl+S) write ``sequences/import_multitrack-melody.mid`` beside the
  multitrack, and the file this script wrote stays as it was.

Run it as a script (``python import_multitrack.py``) or cell by cell
(``# %%``). Needs a display and a GPU adapter.
"""

# %%
import os
import sys

from clausters import Session, SoundFile, Synth, open_app
from clausters.defs import SynthDef, out
from clausters.defs.ugens import line, saw, sine
from clausters.gui.editing import MultitrackFile
from clausters.seq import EventSequence
from clausters.seq.event import Event

SR = 48_000.0
TAKE_DUR = 2.0
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "out")
os.makedirs(OUT, exist_ok=True)

# %% [markdown]
# ## The files to bring in
# Two takes rendered offline and written as sound files, and a melody written
# as a Standard MIDI File -- what a person would have on disk before opening
# the multitrack. They go to `examples/out/`, the git-ignored directory every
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
    path = os.path.join(OUT, f"import_multitrack-{name}.wav")
    SoundFile.write(path, list(stats.samples), 1, SR, sample_format="float")
    return path


GLIDE = gentake("glide", sine(line(440.0, 660.0, TAKE_DUR)) * 0.4)
BUZZ = gentake("buzz", saw(330.0) * 0.3)

MELODY = EventSequence([(beat, Event(midinote=note, sustain=0.4, amp=0.2))
                        for beat, note in [(0.0, 72), (0.5, 76), (1.0, 79),
                                           (1.5, 84)]])
MELODY.set_midi("1.0")
MELODY_FILE = MELODY.save(os.path.join(OUT, "import_multitrack-melody.mid"))

# %% [markdown]
# ## An empty multitrack, opened
# A multitrack with a file of its own, so an import has a folder to copy into.

# %%
saved = MultitrackFile()
saved.save(os.path.join(OUT, "import_multitrack.clmt"))

session = Session.live()
session.gui()          # the host, which holds the multitrack
editor = open_app(saved, title="import")

# %% [markdown]
# ## Sound files, read where they are
# Two files, no track named: two new tracks, `glide` and `buzz`, their boxes
# at the start. One entry of the history.

# %%
editor.import_audio([GLIDE, BUZZ], at=0.0)

# %% [markdown]
# ## A MIDI file
# The melody's file has one track, so it is one box, and the multitrack names the
# file itself. The multitrack already holds regions, so its ruler keeps its own
# tempo.

# %%
editor.import_midi(MELODY_FILE, at=0.0)

# %% [markdown]
# ## A copy, on the track named
# The glide again, copied into the multitrack's `audio/` folder and placed on the
# first track after its first box: the multitrack reads the copy.

# %%
editor.import_audio(GLIDE, copy=True, at=TAKE_DUR, track=editor.multitrack.tracks[0])

# %% [markdown]
# ## A part begun from nothing
# A track of notes, which records what is played at the MIDI input, and an empty
# box on it to write in: double click it to open its roll.

# %%
editor.add_notes_track()
editor.add_notes(editor.multitrack.tracks[-1], 0.0, 2 * TAKE_DUR)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("open -- File > Import brings in more; Ctrl+Z takes an import back")
