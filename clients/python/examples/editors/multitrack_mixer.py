#!/usr/bin/env python3
"""The mixer: two tracks, a reverb bus fed by their sends, and the master.

Every track has a **strip**: what it is fed by (its regions, or a bus), its
effects, its **sends** (its signal carried to a bus at a tap: before the
effects, before the fader or after it), its pan, its fader and meter, its
mute, solo and solo safe, and where its **output** goes (the master, or a
bus). A **bus** of the session is what outputs and sends write and a track
fed by it reads: a track fed by a bus is the **bus's track**, a return. The
**master** sums every output that goes nowhere else, through its own
effects, pan and fader. All of it is the document's: a save keeps it, and a
fader moved in the mixer is the header's fader moved.

The script sends a reverb (``verb``), renders two takes, places them on two
tracks, and then, as a script: a bus named *Reverb* made from a send of
the first track, the reverb on it, the second track's send to it before
its fader, and the master a little down. View > Mixer (``Alt+M``) shows the
strips under the tracks; View > Routing (``Alt+R``) adds the grid of the
tracks against the master and the buses.

What to do in the window:

- **The same session by hand**: File > New, place the two takes, and in the
  first strip press the icon of its sends (the arrow), which opens them over
  the fader, and the **+** there, and choose *New bus*; in the bus's strip
  press the icon of its effects and the **+**, which opens its chain, and
  insert the reverb; in the second strip add a send to the bus, and in the
  menu of the send's name choose *Pre fader*, which puts a P after it. The
  **x**, or the icon again, shows the fader. Print
  ``editor.multitrack.buses`` and the tracks' ``sends`` against this
  script's: the same routing.
- **Solo** the first track: the bus stays heard, since the track reaches
  it; the second track is silent. Track > Exclusive solo makes a second
  solo let go of the first.
- **Move a fader** in the mixer: the header's moves with it, and Ctrl+Z
  takes it back. Down to nothing, the button under the strip's meter set
  to *Pre* still reads the take, and *Post* reads silence.
- **Drag the mixer's top edge**: the faders and the meters take what it is
  given, and the master's four loudness readings stay in view.
- **A cell of the routing grid** adds a send to that bus, or takes it away.
- **Master width**, the choice at its top: *Mono* folds the
  two tracks into one channel, heard in the middle, and *Stereo* puts them
  back; Ctrl+Z takes it back too.
- **A folder**: press the first track's header, Ctrl+press the second's,
  and Track > New folder: a folder over the two, which only holds them, so
  it has no strip in the mixer and no dials. Its mute silences both, and
  each keeps its own. Track > Sum the folder gives it a strip, and the two
  go to it; turned off, the strip goes. A header dragged out from under
  the folder takes its track out, and dragged back under it puts it in.
  The folder's ``-`` folds the two tracks out of the stack and its ``+``
  brings them back (Track > Fold/Unfold folders does it to every
  folder), no edit and nothing heard otherwise.

Run it as a script (``python multitrack_mixer.py``) or cell by cell
(``# %%``). Needs a display and a GPU adapter.
"""

# %%
import os
import sys

from clausters import Session, SoundFile, Synth, open_app
from clausters.defs import SynthDef, out
from clausters.defs.ugens import comb_c, control, decay, impulse, in_, replace_out, sine
from clausters.gui.editing import MultitrackFile

SR = 48_000.0
TAKE_DUR = 4.0
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "out")
os.makedirs(OUT, exist_ok=True)

# %% [markdown]
# ## A reverb
# Two combs of the signal it reads, written in place over the bus it is on:
# an effect, as the catalog reads one.

# %%
def reverb(server) -> None:
    dry = in_(control("in"))
    wet = comb_c(dry, 0.05, 1.8, max_delay=0.1) + comb_c(dry, 0.037, 1.6, max_delay=0.1)
    verb = SynthDef("verb", replace_out(
        control("out"), wet * control("mix", 0.5, min=0.0, max=1.0)))
    verb.metadata = {"tags": ["reverb"]}
    verb.send(server)


# %% [markdown]
# ## Two takes on disk
# Short tones a reverb is heard after, written in `examples/out/`.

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
    path = os.path.join(OUT, f"multitrack_mixer-{name}.wav")
    SoundFile.write(path, list(stats.samples), 1, SR, sample_format="float")
    return path


PULSE = decay(impulse(1.0), 0.15) * 0.3
HIGH = gentake("high", sine(880.0) * PULSE)
LOW = gentake("low", sine(659.25) * PULSE)

# %% [markdown]
# ## Two tracks
# The reverb sent to the session's server, where the multitrack's engine
# finds it; each take on a track of its own.

# %%
saved = MultitrackFile()
saved.save(os.path.join(OUT, "multitrack_mixer.clmt"))

session = Session.live()
reverb(session.server)
session.gui()          # the host, which holds the multitrack
editor = open_app(saved, title="mixer")

high, low = editor.import_audio([HIGH, LOW], place=False)
editor.place([high, low], at=0.5)
first, second = editor.multitrack.tracks

# %% [markdown]
# ## The routing, by a script
# A bus made from a send of the first track; the reverb on it; the second
# track's send to it before its fader; the master a little down. Each is one
# entry of the history.

# %%
editor.new_bus(first, name="Reverb")
bus = editor.multitrack.buses[0]
bus_track = editor.multitrack.tracks[2]
editor.insert_effect("verb", owner=bus_track)
editor.add_send(second, bus.id, tap="pre_fader", level=0.7)
editor.multitrack.master.level = 0.8
print("buses:", editor.multitrack.buses)
print("sends:", first.sends, second.sends, "bus track fed by", bus_track.feed)

editor.show_panel("mixer")
editor.transport.play()

# %% [markdown]
# ## A solo keeps its path
# The first track soloed: the bus it reaches is heard with it.

# %%
first.soloed = True

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("open -- move a fader in the mixer, solo a track, open View > Routing")
