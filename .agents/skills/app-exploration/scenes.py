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


def multitrack_sounds(host, files):
    """The short multitrack in an engine that holds three instruments and three
    effects a script sent it, each with controls of its own."""
    from clausters import Session
    from clausters.defs import SynthDef, control, in_, out
    from clausters.defs.ugens import Env, comb_n, env_gen, rlpf, saw, sine
    session = Session.live(engine=host)

    def send(name, kind, tags, left, right):
        bus = control("out", 0.0)
        made = SynthDef(name, out(bus, left), out(bus + 1.0, right))
        made.metadata = {"kind": kind, "tags": tags}
        made.send(session.server)

    def instrument(name, wave, env, stretch):
        freq, amp, gate = control("freq", 440.0), control("amp", 0.1), control("gate", 1.0)
        sound = wave(freq) * env_gen(env, gate=gate, time_scale=stretch, done_action=2) * amp
        send(name, "instrument", ["synthesizer"], sound, sound)

    def effect(name, work, tags):
        source = control("in", 0.0)
        send(name, "effect", tags, work(in_(source)), work(in_(source + 1.0)))

    instrument("bell", lambda f: sine(f + sine(f * 2.76) * f * control("bright", 1.5, min=0.0, max=6.0)),
               Env.perc(0.005, 1.0), control("decay", 0.6, min=0.05, max=3.0, warp="exp"))
    instrument("reed", lambda f: rlpf(saw(f), control("cutoff", 1800.0, min=200.0, max=8000.0, warp="exp"), 0.4),
               Env.adsr(0.03, 0.1, 0.7, 0.2), 1.0)
    instrument("glass", sine, Env.asr(0.05, 1.0, 0.4), control("softness", 1.0, min=0.1, max=4.0))
    effect("tone filter", lambda x: rlpf(x, control("freq", 1200.0, min=100.0, max=10000.0, warp="exp"), 0.7),
           ["filter"])
    effect("echo", lambda x: x + comb_n(x, control("time", 0.25, min=0.05, max=0.5), 1.5, max_delay=0.5)
           * control("mix", 0.3, min=0.0, max=1.0), ["delay"])
    effect("drive", lambda x: (x * control("amount", 2.0, min=1.0, max=20.0)).tanh() * 0.5, ["distortion"])
    session.server.sync()
    KEEP.append(session)
    return host.open_app("multitrack", {"path": str(files / "multitrack/edit_multitrack.clmt")})


def _studio(host):
    """Effects a script sent the engine that say more than their controls: a
    compressor with a sidechain and a meter of what it takes, an equalizer
    whose bands draw a curve, and a filter and an echo beside them."""
    from clausters import Session
    from clausters.defs import SynthDef
    from clausters.defs.ugens import (amplitude, b_hi_shelf, b_low_shelf, b_peak_eq, comb_c, control,
                                      in_, lpf, out_ctl, replace_out)
    session = Session.live(engine=host)

    def send(name, tags, *graph):
        made = SynthDef(name, *graph)
        made.metadata = {"tags": tags}
        made.send(session.server)

    def band(name, at, low, high, unit, word, warp="linear"):
        return control(name, at, min=low, max=high, unit=unit, band=word, warp=warp)

    given = in_(control("in"))
    over = 1.0 + amplitude(in_(control("sidechain")), 0.005, 0.15) * control("amount", 20.0, min=0.0, max=60.0)
    send("compressor", ["dynamics"], replace_out(control("out"), given / over),
         out_ctl(control("reduction"), over.ampdb() * -1.0))
    low = b_low_shelf(given, band("low_freq", 200.0, 30.0, 16000.0, "Hz", "low freq low_shelf", "exp"), 1.0,
                      band("low_db", 0.0, -18.0, 18.0, "dB", "low gain"))
    mid = b_peak_eq(low, band("mid_freq", 1300.0, 30.0, 16000.0, "Hz", "mid freq peak", "exp"),
                    band("mid_rq", 0.7, 0.1, 2.0, "", "mid rq"),
                    band("mid_db", 0.0, -18.0, 18.0, "dB", "mid gain"))
    high = b_hi_shelf(mid, band("high_freq", 5000.0, 30.0, 16000.0, "Hz", "high freq high_shelf", "exp"), 1.0,
                      band("high_db", 0.0, -18.0, 18.0, "dB", "high gain"))
    send("equalizer", ["eq"], replace_out(control("out"), high))
    send("low pass", ["filter"], replace_out(control("out"), lpf(
        given, control("freq", 1200.0, min=200.0, max=8000.0, warp="exp", unit="Hz"))))
    send("echo", ["delay"], replace_out(control("out"), given + comb_c(given, 0.25, 2.0, max_delay=0.5)
                                        * control("mix", 0.4, min=0.0, max=1.0)))
    session.server.sync()
    KEEP.append(session)


def multitrack_studio(host, files):
    """The short multitrack in an engine that holds `_studio`'s effects."""
    _studio(host)
    return host.open_app("multitrack", {"path": str(files / "multitrack/edit_multitrack.clmt")})


def audio_studio(host, files):
    """The take of `audio` in an engine that holds `_studio`'s effects."""
    _studio(host)
    return audio(host, files)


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


def notes_played(host, files):
    """Two measures of triplets and plain values as a hand plays them, each
    note some hundredths of a beat off, on a roll."""
    from clausters import open_app
    from clausters.seq import EventSequence
    from clausters.seq.event import Event
    third = 1.0 / 3.0
    written = [(0.0, 67), (third, 69), (2 * third, 71), (1.0, 72), (2.0, 71), (2.0 + third, 69),
               (2.0 + 2 * third, 67), (3.0, 64), (4.0, 65), (4.5, 67), (5.0, 69),
               (5.0 + third, 71), (5.0 + 2 * third, 72), (6.0, 74), (7.0, 72)]
    off = [0.0, 0.02, -0.02, 0.01, -0.01, 0.03, -0.01, 0.02, 0.0, -0.02, 0.01, 0.02, -0.02, 0.01, 0.0]
    tune = EventSequence([(max(b + d, 0.0), Event(midinote=n, sustain=0.28, velocity=80))
                          for (b, n), d in zip(written, off)])
    tune.set_midi("1.0")
    roll = open_app(tune, host=host, title="played")
    KEEP.extend([tune, roll])
    return _id(roll)


def goniometer(host, files):
    """A script's window: a stereo tone, its controls, and a goniometer over it
    with a short trail and with a long one."""
    from clausters import Session
    from clausters.defs import Synth, SynthDef, control, out, sine
    from clausters.gui import panel, phasescope, slider, toggle, view
    session = Session.live(engine=host)
    freq = control("freq", 220.0, min=55.0, max=880.0, lag=0.05)
    level = control("level", 0.5, min=0.0, max=1.0, lag=0.05)
    side = control("side", 0.0, min=0.0, max=1.0, lag=0.05)
    turn = control("invert", 0.0, min=0.0, max=1.0, lag=0.05)
    left = sine(freq)
    right = (left * (1.0 - side) + sine(freq * 1.5) * side) * (1.0 - 2.0 * turn)
    SynthDef("stereo", out(0.0, left * level), out(1.0, right * level)).send(session.server)
    tone = Synth("stereo", server=session.server)
    window = view(
        panel(phasescope(0, name="short", label="trail 100 ms"),
              phasescope(0, name="long", label="trail 1 s", window_ms=1000.0), layout="row"),
        panel(slider(freq, name="freq", label="frequency"), slider(level, name="level", label="level"),
              slider(side, name="side", label="width: mono to wide"),
              slider(turn, name="invert", label="right channel: as it is to inverted"),
              toggle(name="hold", label="hold"), layout="col", h=230),
        title="stereo image", w=760, h=640, layout="col").open(host=host)
    window.bind(tone)
    window["hold"].on_event(lambda on, *_: [window[n].set(hold=int(on)) for n in ("short", "long")])
    KEEP.extend([session, tone, window])
    OWN.append({"window": int(window), "app": "script", "title": "stereo image"})
    return int(window)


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


def audio_noises(host, files):
    """A stereo take of forty seconds, a phrase with what does not belong in it:
    a whistle over two notes, a chair that slides, a cough on the right channel
    alone, a click, a dropout, and a phone's tones in a silence."""
    import wave
    import numpy
    path, rate = files / "noises.wav", 48000
    if not path.exists():
        rng = numpy.random.default_rng(11)
        n = 40 * rate
        take = rng.normal(0.0, 0.0008, (n, 2))

        def put(at, sound, left=1.0, right=1.0):
            i = int(at * rate)
            take[i:i + len(sound)] += sound[:, None] * [left, right]

        def seconds(length):
            return numpy.arange(int(length * rate)) / rate

        def swell(length):
            return numpy.sin(numpy.pi * seconds(length) / length) ** 0.3

        for k in range(60):
            if 24 <= k < 32:  # a silence from 14 to 18 s
                continue
            t, f = seconds(1.2), 220.0 * 2 ** ((0, 3, 7, 10, 12, 7, 3, 5)[k % 8] / 12)
            note = sum(numpy.sin(2 * numpy.pi * f * h * t) * numpy.exp(-t * 2.5 * h) / h for h in range(1, 6))
            put(2.0 + 0.5 * k, 0.22 * note, 0.9, 0.7)
        t = seconds(1.6)
        put(6.2, 0.08 * swell(1.6) * numpy.sin(2 * numpy.pi * (3100.0 * t + 6.0 * numpy.sin(9.0 * t))))
        t = seconds(0.9)
        put(10.4, 0.10 * swell(0.9) * numpy.sin(2 * numpy.pi * (900.0 * t + 700.0 * t * t)), 0.5, 1.0)
        for k in range(3):
            t = seconds(0.25)
            tones = numpy.sin(2 * numpy.pi * 1477.0 * t) + numpy.sin(2 * numpy.pi * 852.0 * t)
            put(15.0 + 0.5 * k, 0.09 * swell(0.25) * tones)
        t = seconds(0.35)
        put(21.3, 0.5 * rng.normal(0.0, 0.5, len(t)) * numpy.exp(-t * 14.0), 0.0, 1.0)
        put(26.1, 0.7 * numpy.hanning(30))
        take[int(29.70 * rate):int(29.74 * rate)] = 0.0
        with wave.open(str(path), "wb") as out:
            out.setnchannels(2)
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
#: The windows a script opened that are no application's, as `app_windows` says one.
OWN = []


def open_scene(name, host, files) -> int:
    return int(globals()[name](host, files))
