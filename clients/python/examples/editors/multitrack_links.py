#!/usr/bin/env python3
"""Links and a VCA: two tracks that move together, and a fader over both.

A **link** is tracks that share what is done to one of them: its **edit**
link holds the boxes of the others over the same time when one is held, so
a split, a move or a delete is made on all of them; its **mix** links carry
a fader, a pan, a mute or a solo moved on one member to the others, by the
same offset (relative) or to the same value. A **VCA** is a track of its
own with no audio, whose fader, mute and curve scale the tracks it holds
without moving their faders. Each is the document's, saved with it, and a
member moved by a script moves the others exactly as a hand's move does. A
link carries no signal: summing tracks is a bus track's, and holding them
a folder's.

The script renders two takes and places them on two tracks, then, as a
script: a link of the two sharing everything, the first track's fader
down (the second follows), and a VCA over both whose curve fades them out
at the end. View > Mixer (``Alt+M``) shows the strips and, under them, the
links with what each shares.

What to do in the window:

- **Move a fader** of the link's tracks in the mixer or in a header: the
  other moves by the same decibels. Switch **Rel** off on the link's row
  and it is set to the same value instead.
- **Hold a box** on one track: the other's box over the same time is held
  too. Split them at the cursor (``E``): both are split.
- **Move the VCA's fader**: both tracks are heard lower and their faders
  stay where they were. Its row draws its curve.
- **Quick link** (``Alt+L``) links the tracks of the boxes held, until it
  is turned off, and is not saved.

Run it as a script (``python multitrack_links.py``) or cell by cell
(``# %%``). Needs a display and a GPU adapter.
"""

# %%
import os
import sys

from clausters import Session, SoundFile, Synth, open_app
from clausters.defs import SynthDef, out
from clausters.defs.ugens import decay, impulse, sine
from clausters.gui.editing import MultitrackFile

SR = 48_000.0
TAKE_DUR = 6.0
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "out")
os.makedirs(OUT, exist_ok=True)

# %% [markdown]
# ## Two takes on disk
# Two pulses of two tones, written in `examples/out/`.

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
    path = os.path.join(OUT, f"multitrack_links-{name}.wav")
    SoundFile.write(path, list(stats.samples), 1, SR, sample_format="float")
    return path


HIGH = gentake("high", sine(987.77) * decay(impulse(2.0), 0.1) * 0.3)
LOW = gentake("low", sine(659.25) * decay(impulse(1.0), 0.2) * 0.3)

# %% [markdown]
# ## Two tracks
# Each take on a track of its own.

# %%
saved = MultitrackFile()
saved.save(os.path.join(OUT, "multitrack_links.clmt"))

session = Session.live()
session.gui()          # the host, which holds the multitrack
editor = open_app(saved, title="links")

high, low = editor.import_audio([HIGH, LOW], place=False)
editor.place([high, low], at=0.0)
first = editor.multitrack.tracks[0]
second = editor.multitrack.tracks[1]

# %% [markdown]
# ## A link and a VCA, by a script
# The link shares everything, relative: the first fader down moves the
# second by the same ratio. The VCA scales both, and its curve fades them
# out over the last two seconds.

# %%
editor.make_link([first, second], name="Pair")
first.level = 0.5
print("faders:", first.level, second.level)

editor.make_vca([first, second])
vca = editor.multitrack.tracks[2]
vca.automation.add("gain", [(0.0, 1.0), (4.0, 1.0), (6.0, 0.0)])
print("links:", editor.multitrack.links)

editor.show_panel("mixer")
editor.transport.play()

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("open -- move a fader of the pair, then the VCA's")
