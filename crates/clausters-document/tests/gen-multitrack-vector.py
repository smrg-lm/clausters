"""Write the parity vector the Rust suite reads: a multitrack read and written
by the Python client's `clausters.document`, as it writes it.

Nothing checks that the two sides agree on the format unless something crosses
between them, and no build ever reaches this client's call sites. So the vector
is generated here, committed, and parsed by `tests/multitrack_parity.rs`: if
either side moves, that test fails instead of a user finding out with a session
that will not open.

What it deliberately covers is everything a whole-value comparison would not
name if it broke one of them: a track comped from three takes playing the
second, two regions overlapping with a crossfade and a layer order saying which
is on top, an automation curve on a
track and another on a region, whose point shapes nothing here reads, a tempo
map that ramps, a meter change,
markers sharing a beat, a loop and a punch, and a field a newer writer added.
Its ids are stated here, since both suites look things up by them: the
multitrack is read from data and written back through the client's handle,
which is what the client writes.
The session it also writes carries **two views** of that one multitrack, which is
where the presentation lives: parallel to the model, never inside it, and two
because a multitrack drawn in two windows has two and they disagree on purpose.

Run from the repo root, and commit whatever moves:

    python3 crates/clausters-document/tests/gen-multitrack-vector.py
"""

import json
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / "clients/python"))

from clausters.document import (Multitrack, Content, Effect, Fade, Send,  # noqa: E402
                                Meter, Span, Source, Tempo)
from clausters.gui.editing import MultitrackFile, MultitrackView  # noqa: E402


def window(source: int, start: float = 0.0, duration: float = 4.0) -> dict:
    """A window onto samples, the way the document names one."""
    return {
        "source": {"source": source, "lifetime": "session", "generation": 0},
        "start": start,
        "duration": duration,
    }


def build() -> Multitrack:
    multitrack = Multitrack.read({
        "tracks": [
            # Comped from three takes, playing the second.
            {"id": 10, "name": "vocals", "active": 1, "take_lanes": [
                {"id": 11 + index, "name": name, "regions": [
                    {"id": 20 + index, "name": f"vox {index}", "position": 0.0,
                     "length": 16.0,
                     "content": Content.onto(window(100 + index)).write()}]}
                for index, name in enumerate(("take 1", "take 2", "comp"))]},
            # Two regions overlapping, crossfaded, the layer saying which is on top.
            {"id": 30, "name": "guitars", "soloed": True, "take_lanes": [
                {"id": 31, "regions": [
                    {"id": 32, "position": 0.0, "length": 20.0,
                     "content": Content.onto(window(200)).write(),
                     "fade_out": Fade(length=4.0).write(),
                     # ...and a curve on the **region**, which is the other place
                     # one belongs: a track's runs the length of the track and is
                     # drawn beside it, this one runs the length of the region and
                     # is drawn inside it.
                     "automation": [
                         {"id": 35, "name": "gain", "target": {"ctl": "gain"},
                          "points": [{"at": 0.0, "value": 1.0, "data": {}},
                                     {"at": 20.0, "value": 0.0, "data": {}}]}]},
                    {"id": 33, "position": 16.0, "length": 16.0, "layer": 1,
                     "muted": True,
                     "content": Content.onto(window(201, start=2.0), playrate=1.5,
                                             args={"seed": 7}).write(),
                     "fade_in": Fade(length=4.0, shape="exp").write()}]}],
             "automation": [
                 {"id": 34, "name": "level", "target": {"ctl": "level"}, "visible": True,
                  "points": [{"at": 0.0, "value": 0.0, "data": {}},
                             {"at": 16.0, "value": 1.0, "data": {"shape": "exp"}}]}]},
            # A region with a field a newer writer added.
            {"id": 40, "name": "sections", "take_lanes": [
                {"id": 41, "regions": [
                    {"id": 42, "position": 32.0, "length": 16.0,
                     "content": Content.onto(window(200, duration=16.0)).write(),
                     "warp": {"mode": "beats"}}]}]},
            # The reverb's return: a track with no box, which a bus feeds.
            {"id": 36, "name": "verb", "take_lanes": [{"id": 37, "regions": []}]},
        ],
        "markers": [{"id": 1, "at": 0.0, "name": "intro"},
                    {"id": 2, "at": 32.0, "name": "B"}],
        # A field a newer writer added, on the multitrack.
        "groove": {"name": "mpc60"},
    })
    multitrack.set_tempo(Tempo(at=0.0, tempo=1.6))
    multitrack.set_tempo(Tempo(at=32.0, tempo=2.0, ramp=True))
    multitrack.set_meter(Meter(at=0.0, beats=4, unit=4))
    multitrack.set_meter(Meter(at=32.0, beats=7, unit=8))
    multitrack.loop_span = Span(start=0.0, end=32.0)
    multitrack.punch = Span(start=8.0, end=16.0)
    # Chains of effects: on a track, on a region and on the master, one
    # bypassed, one with its controls set.
    guitars = multitrack.tracks[1]
    # a plugin's effect keeps what makes its def again
    # (whole, as the server writes it)
    plugin = {"format": "clap", "path": "/plugins/verb.clap", "id": "org.example.verb",
              "inputs": [{"id": 0, "channels": 2, "bus": 0}],
              "outputs": [{"id": 0, "channels": 2, "bus": 0}], "state": [], "depth": 4}
    guitars.effects = [Effect("eq", values={"gain": -3.0}),
                       Effect("verb", bypass=True, plugin=plugin)]
    guitars.take_lanes[0].regions[0].effects = [Effect("chorus", name="wide")]
    # What plays a track's notes, a def with values of its own.
    guitars.instrument = Effect("lead", values={"cutoff": 800.0})
    multitrack.master.effects = [Effect("limiter", values={"ceiling": -1.0})]
    # Routing: a reverb return fed by a bus, the guitars sending to it
    # before the fader and the vocals going to it whole; the master's fader.
    verb = multitrack.add_bus(2, "verb")
    returned = multitrack.tracks[3]
    returned.feed = verb.id
    returned.solo_safe = True
    returned.output = "master"
    returned.meter_tap = "pre_fader"
    guitars.sends = [Send(verb.id, tap="pre_fader", level=0.5)]
    guitars.output = "none"
    multitrack.tracks[0].output = verb.id
    multitrack.master.level = 0.8
    # Groups: the guitars and the vocals linked in their mix, absolute; a
    # VCA's track over both.
    vca = multitrack.tracks.add("VCA")
    multitrack.add_link([guitars, multitrack.tracks[0]], edit=False,
                        mix=["gain", "mute", "sends"], relative=False, name="band")
    multitrack.add_link([guitars, multitrack.tracks[0]], edit=False, mix=[], vca=vca,
                        height=False, lanes=False)
    return multitrack


def views(multitrack: Multitrack) -> list:
    """How the multitrack was being looked at: two windows over one multitrack.

    They disagree on purpose -- that is what a second window is for -- and the
    pair is here rather than one view because a format that could carry only one
    would push the second back to being anonymous, which is what the view
    objects exist to stop.
    """
    vocals, guitars = multitrack.tracks[0], multitrack.tracks[1]
    arranger = MultitrackView(name="arranger", visible=Span(0.0, 48.0), quant=4.0)
    arranger.selected = [20, 32]
    arranger.focused = 20
    arranger.track_view(vocals).height = 96.0
    arranger.track_view(vocals).take_lanes_shown = True
    arranger.track_view(guitars).color = "#4488cc"
    arranger.take_lane_view(vocals.take_lanes[1]).height = 32.0
    #: A field a newer window wrote and this build has no name for: carried, so
    #: an older reader opening the session and saving it does not lose it.
    arranger.extra["fold"] = "tracks"

    editor = MultitrackView(name="editor", visible=Span(8.0, 20.0), quant=0.25,
                  autofit=False, scroll=140.0)
    editor.selection = Span(8.0, 12.0)
    editor.detail = 42
    return [arranger, editor]


def saved() -> MultitrackFile:
    """The same multitrack as a **session**: the arrangement plus where its samples
    are, which is the half the multitrack deliberately does not carry.

    It covers the three states a table has to be able to say, because a save
    that could not say them would either block or decide for the person: a file
    that is there, samples nobody wrote down, and a working copy whose
    destructive edit is still open.
    """
    multitrack = build()
    session = MultitrackFile(multitrack=multitrack, provenance={"script": "make.py"},
                      views=views(multitrack), end="contents")
    for source in (100, 101, 102, 200):
        session.sources[source] = Source.file(f"takes/{source}.wav").shaped(
            2, 480_000, 48_000.0)
    session.sources[200].provenance = {"def": "sines"}
    session.sources[201] = Source.volatile()
    session.sources[300] = Source.file("scratch/300.wav", lifetime="temporary")
    session.sources[300].editing = {"from": 200, "confirmed": False}
    return session


if __name__ == "__main__":
    here = pathlib.Path(__file__).resolve().parent
    (here / "multitrack_vector.json").write_text(
        json.dumps(build().write(), indent=1) + "\n")
    (here.parents[1] / "clausters-apps/tests/multitrack_file_vector.json").write_text(
        json.dumps(saved().write(), indent=1) + "\n")
    print(f"wrote {here / 'multitrack_vector.json'} and its session")
