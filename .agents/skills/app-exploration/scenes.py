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


def multitrack_tempo(host, files):
    """The multitrack over a tempo that slows down and a meter that changes,
    from its file."""
    from clausters.document import Meter, Tempo
    from clausters.gui.editing import MultitrackFile
    path = files / "multitrack/edit_multitrack.clmt"
    held = MultitrackFile.open(str(path))
    for entry in (Tempo(0.0, 2.0), Tempo(8.0, 1.25)):
        held.multitrack.set_tempo(entry)
    for entry in (Meter(0.0, 4, 4), Meter(8.0, 3, 4)):
        held.multitrack.set_meter(entry)
    held.save(str(path))
    return host.open_app("multitrack", {"path": str(path)})


def multitrack_long(host, files):
    """Three minutes of the short multitrack's takes over nine tracks, from
    its file: more than a window shows either way."""
    from clausters.document import Content
    from clausters.gui.editing import MultitrackFile
    path = files / "multitrack/edit_multitrack.clmt"
    held = MultitrackFile.open(str(path))

    def take(source):
        return Content.onto({"source": {"source": source, "lifetime": "session",
                                        "generation": 0}, "start": 0.0, "duration": 2.0})

    tracks = held.multitrack.tracks
    for row, name in enumerate(["low", "mid", "high", "wind", "end"]):
        lane = tracks.add(name).active_take_lane
        for turn in range(6):
            at = 16.0 + 28.0 * turn + 5.0 * row
            lane.regions.add(at, 2.0, take(1 + (row + turn) % 4), name=f"{name} {turn + 1}")
    held.save(str(path))
    return host.open_app("multitrack", {"path": str(path)})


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


def audio(host, files):
    """A stereo take of four minutes from its file, as File > Open leaves it."""
    path = files / "take.wav"
    if not path.exists():
        _record(path)
    return host.open_app("audio", {"path": str(path)})


def audio_channels(host, files):
    """A take of a minute with twelve channels, a plucked phrase that moves
    from one to the next: more rows than a window shows."""
    import wave
    import numpy
    path, rate = files / "twelve.wav", 48000
    if not path.exists():
        take = numpy.random.default_rng(3).normal(0.0, 0.001, (60 * rate, 12))
        tone = numpy.arange(rate) / rate
        for k in range(56):
            at, f = int((2.0 + k) * rate), 330.0 * 2 ** ((k * 7 % 12) / 12)
            take[at:at + rate, k % 12] += 0.5 * numpy.sin(2 * numpy.pi * f * tone) * numpy.exp(-4 * tone)
        with wave.open(str(path), "wb") as out:
            out.setnchannels(12)
            out.setsampwidth(2)
            out.setframerate(rate)
            out.writeframes((take.clip(-1, 1) * 32767).astype("<i2").tobytes())
    return host.open_app("audio", {"path": str(path)})


def _record(path, minutes=4, rate=48000):
    """A take with what a take needs cleaned: five plucked phrases with room
    noise between them, a hum under all of it, clicks, one passage too quiet,
    the right channel lower than the left, and dead air at both ends."""
    import wave
    import numpy
    rng = numpy.random.default_rng(7)
    n = minutes * 60 * rate
    take = rng.normal(0.0, 0.0015, (n, 2))
    t = numpy.arange(n) / rate
    take += (0.004 * numpy.sin(2 * numpy.pi * 100.0 * t))[:, None]
    tone = numpy.arange(int(1.5 * rate)) / rate
    phrases = [(8.0, 0.30), (52.0, 0.26), (98.0, 0.05), (142.0, 0.32), (190.0, 0.28)]
    for start, level in phrases:
        for k in range(64):
            at = int((start + k * 0.5) * rate)
            f = 440.0 * 2 ** (float(rng.choice([0, 2, 4, 7, 9, 12])) / 12)
            pluck = sum(numpy.sin(2 * numpy.pi * f * h * tone) * numpy.exp(-tone * 3 * h) / h
                        for h in (1, 2, 3))
            pan = 0.5 + 0.2 * numpy.sin(k)
            take[at:at + len(tone), 0] += level * (1.0 - 0.4 * pan) * pluck
            take[at:at + len(tone), 1] += level * (0.4 + 0.4 * pan) * pluck
    for second in (21.37, 47.2, 110.81, 160.05):  # the clicks
        at = int(second * rate)
        take[at:at + 24] += 0.6 * numpy.hanning(24)[:, None]
    with wave.open(str(path), "wb") as f:
        f.setnchannels(2)
        f.setsampwidth(2)
        f.setframerate(rate)
        f.writeframes((take.clip(-1.0, 1.0) * 32767).astype("<i2").tobytes())


KEEP = []


def open_scene(name, host, files) -> int:
    return int(globals()[name](host, files))
