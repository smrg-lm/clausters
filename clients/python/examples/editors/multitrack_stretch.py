#!/usr/bin/env python3
"""Stretching and transposing a box of a multitrack, heard while it plays
and rendered offline.

A box read the way a tape is changes its pitch with its speed. A box
**kept at its pitch** changes how long it lasts and not how high it
sounds, and a box **transposed** sounds higher or lower and lasts as long:

- **Ctrl and a drag on a box's edge** stretches it: what it plays fills its
  new length, at its pitch. The pointer's shape over an edge says which
  gesture a press makes there: a trim, a stretch with Ctrl.
- The inspector's **Pitch** transposes a box by semitones, and **Keep the
  formants** keeps the colour of a voice where it was; the Region menu's
  **Keep the pitch** turns the stretch on and off.
- While the multitrack plays, a stretched or transposed box is read from
  wherever the transport is by the algorithm the Region menu's **Stretch
  while playing** chooses for the whole multitrack: the **phase vocoder,
  real-time variant**, or **WSOLA**, a simpler algorithm, about half the
  cost and well below in quality. A **render** may read it with the **phase
  vocoder's offline variant** instead, the same algorithm at its best:
  Process > Render... asks how stretched boxes are read, and the render
  says with what.

The script renders a phrase (a glide pulsing twice a second), places it on
three tracks, stretches the second to one and a half times its length,
transposes the third up a fourth keeping its formants, and renders the
stretched box offline onto a new track below its own. Each act is one entry
of the history.

What to do in the window:

- **Play**: the first track pulses twice a second; the second pulses
  slower at the same pitch; the third, the render, is the second read by
  the offline variant; the last pulses as fast as the first, a fourth
  higher.
- **Region > Stretch while playing > WSOLA**, and play again: the second
  and the last tracks roughen, the render does not.
- **Ctrl** and a drag on the end of a box: it stretches as the hand pulls.
  Without Ctrl the same drag trims it.
- Ctrl+Z takes back each.

Run it as a script (``python multitrack_stretch.py``) or cell by cell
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
PHRASE_DUR = 4.0
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "out")
os.makedirs(OUT, exist_ok=True)

# %% [markdown]
# ## A phrase on disk
# A glide around 660 Hz, pulsing twice a second: the pulse is the tempo a
# stretch changes, the glide the pitch a transposition moves.

# %%
def genphrase(name: str, expr, secs: float = PHRASE_DUR) -> str:
    """Render ``expr`` for ``secs`` seconds offline, write it in ``out/``,
    and hand back the file's path."""
    session = Session.nrt()          # beats == seconds
    server = session.server
    SynthDef(name, out(0.0, expr)).send(server)
    node = Synth(name, server=server)
    server.send_bundle_after(secs, ("/node_free", node.id))
    stats = session.render(sample_rate=SR, channels=1)
    path = os.path.join(OUT, f"multitrack_stretch-{name}.wav")
    SoundFile.write(path, list(stats.samples), 1, SR, sample_format="float")
    return path


PULSE = sine(2.0) * 0.5 + 0.5          # twice a second
PHRASE = genphrase("phrase", sine(sine(0.5) * 110.0 + 660.0) * PULSE * 0.2)

# %% [markdown]
# ## The multitrack
# The phrase on three tracks, one box each.

# %%
saved = MultitrackFile()
saved.save(os.path.join(OUT, "multitrack_stretch.clmt"))

session = Session.live()
session.gui()          # the host, which holds the multitrack
editor = open_app(saved, title="stretch")
multitrack = editor.multitrack

takes = editor.import_audio([PHRASE], place=False)
editor.place(takes * 3, at=0.0)
plain, slow, high = (track.take_lanes[0].regions[0] for track in multitrack.tracks)
print("plain:", plain.length)

# %% [markdown]
# ## Stretched and transposed
# The second box one and a half times as long at its pitch; the third a
# fourth up, as long as it was, its formants kept.

# %%
editor.stretch(1.5, regions=[slow])
editor.transpose(5, regions=[high])
editor.keep_formants(True, regions=[high])
print("slow:", slow.length, "kept at its pitch:", slow.keep_pitch)
print("heard while playing with:", multitrack.real_time_stretch)
print("high:", high.pitch, "semitones, formants kept:", high.formants)

# %% [markdown]
# ## Rendered offline
# The stretched box rendered with its effects onto a new track below its
# own, read by the phase vocoder's offline variant; the answer says with
# what.

# %%
answer = editor.render(scope="regions", regions=[slow], tap="clip",
                       destination="new_track", tier="offline")
print("rendered, stretched", answer.get("stretched"))

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("open -- play, and pull an edge with Ctrl")
