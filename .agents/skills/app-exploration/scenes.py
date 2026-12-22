"""What a session opens with: a function per scene, by its name.

Each is given the host and the session's own copy of the material, and answers
the window a step acts on first. What it opens is held in KEEP, since a window
whose editor nobody holds has nobody to answer it.
"""


def _id(editor) -> int:
    return int(getattr(editor.window, "id", editor.window))


def multitrack(host, files):
    """A short multitrack from its file, as File > Open leaves it."""
    return host.open_app("multitrack", {"path": str(files / "multitrack/edit_multitrack.clmt")})


def multitrack_new(host, files):
    """The multitrack editor with nothing in it."""
    return host.open_app("multitrack", {})


def score_new(host, files):
    """The score editor with nothing in it."""
    return host.open_app("score", {})


def notes(host, files):
    """A short tune, on a roll and on a page: one sequence in two windows."""
    from clausters import open_app
    from clausters.seq import Timeline
    from clausters.seq.event import Event
    tune = Timeline([(float(b), Event(midinote=n, dur=1.0)) for b, n in
                     enumerate([60, 64, 67, 72, 71])]).render_events()
    roll = open_app(tune, host=host, title="tune, roll")
    page = open_app(tune, host=host, view="score", division=8, title="tune, page")
    KEEP.extend([tune, roll, page])
    return _id(roll)


def notes_l1(host, files):
    """A pattern of quarters with a legato of 1, on a roll and on a page."""
    from clausters import open_app
    from clausters.seq import Timeline
    from clausters.seq.event import Event
    tune = Timeline([(float(b), Event(midinote=n, dur=1.0, legato=1.0)) for b, n in
                     enumerate([60, 64, 67])]).render_events()
    roll = open_app(tune, host=host, title="l1, roll")
    page = open_app(tune, host=host, view="score", title="l1, page")
    KEEP.extend([tune, roll, page])
    return _id(roll)


def multitrack_py(host, files):
    """The multitrack held by a script, not by the host."""
    from clausters import open_app
    from clausters.gui.editing import MultitrackFile
    ed = open_app(MultitrackFile.open(str(files / "multitrack/edit_multitrack.clmt")), host=host)
    KEEP.append(ed)
    return _id(ed)


def notes_vel(host, files):
    """Notes of several velocities, a chord of two among them, and a curve."""
    from clausters import open_app
    from clausters.seq import EventSequence
    from clausters.seq.event import Event
    tune = EventSequence([(b, Event(midinote=n, sustain=0.8, velocity=v)) for b, n, v in [
        (0.0, 60, 40), (1.0, 64, 90), (2.0, 67, 110), (2.0, 60, 50), (3.0, 72, 70), (4.0, 71, 100)]])
    tune.set_midi("1.0")
    tune.automation.add({"cc": 1}, [(0.0, 20.0), (2.0, 100.0), (4.0, 40.0)])
    roll = open_app(tune, host=host, title="velocities")
    KEEP.extend([tune, roll])
    return _id(roll)


KEEP = []


def open_scene(name, host, files) -> int:
    return int(globals()[name](host, files))
