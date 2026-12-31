#!/usr/bin/env python3
"""Arranging a multitrack: takes comped, sections, curves, snapshots and
the master's loudness.

The **Track** menu holds what belongs to a track as a whole and to the
multitrack's time, and **View > Arrange** lists what it makes:

- **Comping**: a track holds several take lanes and plays one, its comp. A
  span of another lane is *promoted* into it, *Next alternate* (Alt+T)
  reads the box held from the next take over its span, and lanes become
  tracks (*Explode*) or tracks lanes (*Collapse*).
- **Sections**: named spans of the timeline. One is copied with everything
  it covers, every track and curve, the time after it moved on; a *chain*
  lists them in an order, which *Flatten* makes the timeline.
- **Curves**: a *trim* curve rides over a curve, added to it, until it is
  coalesced into it; a *curve region* makes a span of a curve an object,
  copied and linked so an edit of one reaches the other.
- **Automation modes**: in *Touch*, *Latch*, *Write* and *Trim* a hand on a
  fader or a pan writes into its curve while the transport rolls.
- **Snapshots** keep the strips' values and recall them, whole or one
  attribute; a **template** is a track saved without its regions.
- **Tempo and recording**: the multitrack's tempo and meter are changed in a
  panel (**View > Tempo and Meter**) or by their tags on the ruler, which a
  hand drags and a double click opens; the second one here **ramps** down to
  the third, a wedge on its tag, and the bar lines down the tracks spread with
  it (**View > Grid lines**). A **metronome** clicks their beats, and
  an **armed** track records the device's inputs, or a track of notes what is
  played at the MIDI input, counted in, and kept to a span by the **punch**,
  which the ruler shows and a drag of either end moves.
- The master's strip in the **mixer** shows its **loudness** in LUFS beside
  its fader: momentary, short-term, integrated and range.

The script renders two takes of a phrase, places them, collapses the two
tracks into the lanes of one, promotes the second take's middle into the
comp, cuts the timeline into two sections and copies the first after the
second, draws a gain curve with a trim over it and a curve region copied
and linked, takes a snapshot of the fader and recalls it, saves the track
as a template, puts the track in Touch and opens the Arrange panel and the
mixer. Each act is one entry of the history.

What to do in the window:

- **Play**: the comp reads take 1, then take 2 for a second, then take 1;
  the master's LUFS meter reads the phrase's loudness.
- In **Touch**, move the track's fader in its header while it plays and let
  go: the gain curve holds what the hand did, and returns to its own after.
- In the **Arrange panel**, choose a lane of the held box's track and press
  *Play*, or select a span and press *Promote*; add the sections to the
  chain and *Flatten* it; take a snapshot, move the fader, *Recall* it.
- **Record**: with headphones on, arm the track "voice" with the **R** of its
  header, which opens the device's input, and press Ctrl+R: a bar is counted,
  the multitrack plays, and what comes in from 1 s to 3 s lands on the track
  when Ctrl+R ends it. Nothing records before a hand arms the track.
- **Record notes**: arm "keys" instead, route a keyboard into the port
  ``clausters-gui``, which appears then, and press Ctrl+R: you hear what you
  play, and it lands as a box of notes.
- Ctrl+Z takes back each.

Run it as a script (``python multitrack_arrange.py``) or cell by cell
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
TAKE_DUR = 6.0
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "out")
os.makedirs(OUT, exist_ok=True)

# %% [markdown]
# ## Two takes on disk
# The same pulse played twice, on two different chords: two lanes of one
# track whose comp picks a span of each.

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
    path = os.path.join(OUT, f"multitrack_arrange-{name}.wav")
    SoundFile.write(path, list(stats.samples), 1, SR, sample_format="float")
    return path


PULSE = sine(2.0) * 0.5 + 0.5          # twice a second
TAKE1 = gentake("take1", (sine(659.25) + sine(783.99)) * PULSE * 0.15)
TAKE2 = gentake("take2", (sine(880.0) + sine(1046.5)) * PULSE * 0.15)

# %% [markdown]
# ## The multitrack
# Both takes placed, each on a track of its own, then collapsed into the
# lanes of the first: the track plays take 1, its comp, and holds take 2.

# %%
saved = MultitrackFile()
saved.save(os.path.join(OUT, "multitrack_arrange.clmt"))

session = Session.live()
session.gui()          # the host, which holds the multitrack
editor = open_app(saved, title="arrange")
multitrack = editor.multitrack

takes = editor.import_audio([TAKE1, TAKE2], place=False)
editor.place(takes, at=0.0)
editor.collapse_tracks(list(multitrack.tracks))
track = multitrack.tracks[0]
print("lanes:", len(track.take_lanes))

# %% [markdown]
# ## Comping
# Take 2's second from 2 s promoted into the comp: the comp reads take 1,
# take 2 there, and take 1 again.

# %%
editor.promote(track.take_lanes[1], 2.0, 3.0)
print("comp:", [(r.position, r.length) for r in track.take_lanes[0].regions])

# %% [markdown]
# ## Sections
# The timeline cut in two named spans, the first copied after the second
# with everything it covers.

# %%
editor.add_section(0.0, 3.0, "verse")
editor.add_section(3.0, 6.0, "chorus")
editor.copy_section(multitrack.sections[0], 6.0)
print("sections:", [(s.name, s.start, s.end) for s in multitrack.sections])

# %% [markdown]
# ## Curves
# A gain curve; a trim over it, flat at 0 dB, which a hand in Trim rides
# without redrawing the curve; and a curve region over its first two
# seconds copied to 6 s and linked to its copy.

# %%
curve = track.automation.add("gain", [(0.0, 1.0), (1.0, 0.6), (2.0, 1.0), (9.0, 1.0)])
editor.add_trim(curve)
editor.make_curve_region(curve, 0.0, 2.0)
editor.copy_curve_regions(curve.regions, 6.0)
editor.link_curve_regions(curve.regions)
print("curve regions:", [(r.start, r.end, r.link) for r in curve.regions])

# %% [markdown]
# ## A snapshot, a template, a mode
# The fader at half kept, moved, recalled by its level alone; the track
# saved without its regions; Touch, so a hand on the fader writes.

# %%
track.level = 0.5
editor.take_snapshot("half")
track.level = 1.0
editor.recall_snapshot(multitrack.snapshots[0], ["level"])
print("level:", track.level)
editor.save_template(track, os.path.join(OUT, "multitrack_arrange.cltrack"))
editor.automation_mode("touch", [track])

# %% [markdown]
# ## Tempo, and two tracks ready to record
# Two beats a second in 3/4, slowing from beat 12 to one and a half at beat 24,
# where the meter is 4/4: the change it ramps to is written first. A track that records the first input, kept from
# 1 s to 3 s, with a bar counted before; the metronome on. A second one, with
# an instrument, records notes, heard while they are played. Both are left for
# a hand to arm, which is what opens the device's input, or the MIDI one.

# %%
editor.set_tempo(2.0, 0.0)
editor.set_meter(3, 4, 0.0)
editor.set_tempo(1.5, 24.0)
editor.set_tempo(2.0, 12.0, ramp=True)
editor.set_meter(4, 4, 24.0)
editor.metronome()
voice = multitrack.tracks.add("voice")
editor.record_inputs(voice, [0])
keys = multitrack.tracks.add("keys")
keys.instrument = "default"
editor.monitor(keys, "auto")
editor.punch(1.0, 3.0)
editor.count_in(1)
print("armed:", editor.armed, "punch:", multitrack.punch)

editor.show_panel("arrange")
editor.show_panel("mixer")

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    editor.wait()
    session.close()
else:
    print("open -- play, and move the fader in Touch")
