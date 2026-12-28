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


def multitrack_plugins(host, files):
    """The short multitrack in an engine that holds effects which are native
    plugins, one of the machine's catalog for each thing an effect does."""
    from clausters import PluginDef, Session
    session = Session.live(engine=host)
    effects = [p for p in session.server.plugins(timeout=120.0).effects()
               if p.channels == "stereo" and len(p.outputs) == 1]
    for word in ("sidechain compressor", "filter", "chorus", "limiter", "gate", "artistic delay"):
        found = sorted((p for p in effects if p.name.lower().startswith(word)),
                       key=lambda p: len(p.parameters))
        if found:
            PluginDef(f"plugin {word}", found[0]).send(session.server, timeout=30.0)
            print(word, "is", found[0].name, len(found[0].parameters), flush=True)
    session.server.sync()
    KEEP.append(session)
    return host.open_app("multitrack", {"path": str(files / "multitrack/edit_multitrack.clmt")})


def multitrack_formats(host, files):
    """The short multitrack, with a folder "incoming" beside it of sound files
    of other rates, depths, channels and formats, to be imported."""
    _incoming(files / "multitrack/incoming")
    return multitrack(host, files)


def audio_formats(host, files):
    """The audio editor with nothing in it, and the same folder "incoming"."""
    _incoming(files / "incoming")
    return host.open_app("audio", {})


def _incoming(folder):
    """The same plucked scale, one note a second from the C at 261.6 Hz, in
    every format: a file that plays at a wrong speed shows a wrong length."""
    import subprocess
    import wave
    import numpy
    if folder.exists():
        return
    folder.mkdir(parents=True)
    rate = 48000
    at = numpy.arange(rate) / rate
    steps = (0, 2, 4, 5, 7, 9, 11, 12)
    notes = [numpy.sin(2 * numpy.pi * 261.626 * 2 ** (n / 12) * at) * numpy.exp(-4 * at) for n in steps]
    left = 0.6 * numpy.concatenate(notes)
    right = 0.3 * numpy.concatenate(notes[::-1])
    source = folder / "scale-48k-16.wav"
    with wave.open(str(source), "wb") as out:
        out.setparams((2, 2, rate, 0, "NONE", ""))
        out.writeframes((numpy.stack([left, right], 1) * 32767).astype("<i2").tobytes())
    for name, options in {
        "scale-44k-24.wav": ["-ar", "44100", "-c:a", "pcm_s24le"],
        "scale-96k-float.wav": ["-ar", "96000", "-c:a", "pcm_f32le"],
        "scale-22k-mono.wav": ["-ar", "22050", "-ac", "1"],
        "scale-8k-8bit.wav": ["-ar", "8000", "-ac", "1", "-c:a", "pcm_u8"],
        "scale-44k.aiff": ["-ar", "44100"],
        "scale-44k.flac": ["-ar", "44100"],
        "scale-44k.mp3": ["-ar", "44100", "-b:a", "192k"],
        "scale-48k.ogg": ["-c:a", "libvorbis"],
        "scale-51.wav": ["-ac", "6"],
    }.items():
        done = subprocess.run(["ffmpeg", "-v", "error", "-i", str(source), *options, str(folder / name)],
                              capture_output=True, text=True)
        if done.returncode:
            print("not made:", name, done.stderr[-200:], flush=True)
    (folder / "broken.wav").write_bytes(source.read_bytes()[:3000])
    (folder / "not-a-sound.wav").write_text("this is a text file\n")


def notes_midi(host, files):
    """A roll from a MIDI file of several channels, with programs, a pedal, a
    bend and a pressure in it, with an MPE file and a score beside it."""
    folder = files / "midi"
    folder.mkdir(exist_ok=True)
    _midi_files(folder)
    return host.open_app("notes", {"path": str(folder / "band.mid")})


def _midi_files(folder):
    def ticks(n):
        out = [n & 0x7F]
        while n := n >> 7:
            out.insert(0, 0x80 | n & 0x7F)
        return bytes(out)

    def track(name, events):
        data, now = b"\x00\xff\x03" + ticks(len(name)) + name.encode(), 0
        for when, message in sorted(events, key=lambda e: e[0]):
            data += ticks(when - now) + message
            now = when
        data += b"\x00\xff\x2f\x00"
        return b"MTrk" + len(data).to_bytes(4, "big") + data

    def write(path, tracks):
        path.write_bytes(b"MThd" + (6).to_bytes(4, "big") + (1).to_bytes(2, "big")
                         + len(tracks).to_bytes(2, "big") + (480).to_bytes(2, "big") + b"".join(tracks))

    def note(channel, key, at, length, velocity=90):
        return [(int(at * 480), bytes([0x90 | channel, key, velocity])),
                (int((at + length) * 480), bytes([0x80 | channel, key, 0]))]

    def bend(channel, at, value):
        value = 8192 + int(value * 8191)
        return (int(at * 480), bytes([0xE0 | channel, value & 0x7F, value >> 7]))

    tempo = [(0, b"\xff\x51\x03" + (500000).to_bytes(3, "big")), (0, b"\xff\x58\x04\x04\x02\x18\x08"),
             (3840, b"\xff\x51\x03" + (600000).to_bytes(3, "big")), (3840, b"\xff\x06\x05verse")]
    lead = [(0, bytes([0xC0, 73]))]
    for i, key in enumerate((72, 74, 76, 79, 76, 74, 72, 67, 72, 76, 79, 84, 79, 76, 74, 72)):
        lead += note(0, key, i, 0.9, 60 + 4 * i)
    lead += [bend(0, 3.0 + i / 8, i / 8) for i in range(8)] + [bend(0, 4.0, 0.0)]
    bass = [(0, bytes([0xC1, 33]))]
    for i in range(8):
        bass += note(1, (36, 41, 43, 36)[i % 4], 2 * i, 1.8)
    keys = [(0, bytes([0xC2, 4]))]
    for i in range(4):
        for key in (60, 64, 67):
            keys += note(2, key + (0, 5, 7, 0)[i], 4 * i, 3.5, 70)
        keys += [(1920 * i, bytes([0xB2, 64, 127])), (1920 * i + 1700, bytes([0xB2, 64, 0]))]
    keys += [(480 + 60 * i, bytes([0xD2, 10 * i])) for i in range(12)] + [(1300, bytes([0xD2, 0]))]
    drums = []
    for i in range(16):
        drums += note(9, 36 if i % 2 == 0 else 38, i, 0.1, 100) + note(9, 42, i + 0.5, 0.1, 60)
    write(folder / "band.mid", [track("band", tempo), track("lead", lead), track("bass", bass),
                                track("keys", keys), track("drums", drums)])
    # MPE: the lower zone's configuration, then a channel of its own per note.
    mpe = [(0, bytes([0xB0, 101, 0])), (0, bytes([0xB0, 100, 6])), (0, bytes([0xB0, 6, 15]))]
    for i, key in enumerate((60, 64, 67, 71, 72, 67, 64, 60)):
        channel = 1 + i % 5
        mpe += [bend(channel, i, 0.0)] + note(channel, key, i, 1.5)
        mpe += [bend(channel, i + j / 8, j / 8 * 2 / 48) for j in range(1, 9)]
        mpe += [(int((i + j / 8) * 480), bytes([0xD0 | channel, 15 * j])) for j in range(8)]
        mpe += [(int((i + j / 8) * 480), bytes([0xB0 | channel, 74, 64 + 7 * j])) for j in range(8)]
    write(folder / "slides-mpe.mid", [track("slides", tempo[:2] + mpe)])


def multitrack_new(host, files):
    """The multitrack editor with nothing in it."""
    return host.open_app("multitrack", {})


def score_files(host, files):
    """A score of two staves from a MusicXML file of another program's kind,
    with a tune in ABC beside it."""
    folder = files / "scores"
    folder.mkdir(exist_ok=True)
    (folder / "duet.musicxml").write_text(_duet())
    (folder / "jig.abc").write_text(
        "X:1\nT:A jig\nC:Traditional\nM:6/8\nL:1/8\nQ:3/8=110\nK:D\n"
        "|:DFA dAF|GBd gdB|A2F DEF|1 E2C A,3:|2 EDC D3|]\n"
        "|:f2d AFA|g2e cde|~f3 afd|1 ecA d3:|2 ecA d2z|]\n")
    return host.open_app("score", {"path": str(folder / "duet.musicxml")})


def _duet() -> str:
    """Eight measures for a flute and a cello: slurs, ties, dynamics, words
    under the notes, a repeat, a change of key and one of meter."""
    kinds = {1: "eighth", 2: "quarter", 4: "half", 6: "half", 8: "whole"}

    def note(name, octave, length, extra="", marks="", words=""):
        step, alter = (name[0], {"#": "1", "b": "-1"}.get(name[1:], ""))
        pitch = "<rest/>" if name == "R" else (
            f"<pitch><step>{step}</step>" + (f"<alter>{alter}</alter>" if alter else "")
            + f"<octave>{octave}</octave></pitch>")
        dot = "<dot/>" if length == 6 else ""
        return (f"<note>{pitch}<duration>{length}</duration>{extra}<voice>1</voice>"
                f"<type>{kinds[length]}</type>{dot}"
                + (f"<notations>{marks}</notations>" if marks else "")
                + (f"<lyric><syllabic>single</syllabic><text>{words}</text></lyric>" if words else "") + "</note>")

    def loud(word):
        return (f"<direction placement=\"below\"><direction-type><dynamics><{word}/></dynamics>"
                "</direction-type></direction>")

    start, stop = '<slur type="start" number="1"/>', '<slur type="stop" number="1"/>'
    first = ("<attributes><divisions>2</divisions><key><fifths>{}</fifths></key>"
             "<time><beats>4</beats><beat-type>4</beat-type></time>"
             "<clef><sign>{}</sign><line>{}</line></clef></attributes>")
    waltz = "<attributes><key><fifths>-1</fifths></key><time><beats>3</beats><beat-type>4</beat-type></time></attributes>"
    back = '<barline location="right"><bar-style>light-heavy</bar-style><repeat direction="backward"/></barline>'
    flute = [
        first.format(1, "G", 2) + loud("p") + note("G", 4, 2, marks=start, words="Slow") + note("A", 4, 2)
        + note("B", 4, 2, marks=stop, words="the") + note("D", 5, 2, words="night"),
        note("E", 5, 4) + note("D", 5, 4),
        note("C", 5, 2) + note("B", 4, 1) + note("A", 4, 1) + note("G", 4, 4, '<tie type="start"/>', '<tied type="start"/>'),
        note("G", 4, 4, '<tie type="stop"/>', '<tied type="stop"/>') + note("R", 0, 4) + back,
        waltz + loud("f") + note("F", 5, 2) + note("E", 5, 2) + note("D", 5, 2),
        note("Bb", 4, 4) + note("C", 5, 2), note("A", 4, 2, marks="<articulations><staccato/></articulations>")
        + note("G", 4, 2, marks="<articulations><accent/></articulations>") + note("E", 4, 2), note("F", 4, 6)]
    cello = [
        first.format(1, "F", 4) + note("G", 2, 4) + note("D", 3, 4), note("C", 3, 4) + note("G", 2, 4),
        note("A", 2, 4) + note("D", 3, 4), note("G", 2, 8) + back,
        waltz + note("D", 3, 6), note("G", 2, 6), note("C", 3, 6), note("F", 2, 6)]
    parts = "".join(f'<part id="P{i}">' + "".join(f'<measure number="{n}">{body}</measure>'
                    for n, body in enumerate(measures, 1)) + "</part>"
                    for i, measures in ((1, flute), (2, cello)))
    return ('<?xml version="1.0" encoding="UTF-8"?>\n<score-partwise version="4.0">'
            "<work><work-title>Duet</work-title></work>"
            '<identification><creator type="composer">Nobody</creator></identification><part-list>'
            '<score-part id="P1"><part-name>Flute</part-name></score-part>'
            '<score-part id="P2"><part-name>Cello</part-name></score-part></part-list>'
            f"{parts}</score-partwise>\n")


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


def audio_two(host, files):
    """The take of `audio_noises` in one window and the one of `audio` in
    another."""
    noises = audio_noises(host, files)
    audio(host, files)
    return noises


def multitrack_late(host, files):
    """The short multitrack in an engine that holds a plugin whose sound comes
    out late, as one that looks ahead does."""
    from clausters import PluginDef, Session
    session = Session.live(engine=host)
    effects = [p for p in session.server.plugins(timeout=120.0).effects()
               if p.channels == "stereo" and len(p.outputs) == 1]
    late = sorted((p for p in effects if p.name.lower().startswith(("limiter", "parametric equalizer"))),
                  key=lambda p: len(p.parameters))
    for name, plugin in (("late limiter", next(p for p in late if p.name.lower().startswith("limiter"))),
                         ("late equalizer", next(p for p in late if p.name.lower().startswith("parametric")))):
        PluginDef(name, plugin).send(session.server, timeout=30.0)
    session.server.sync()
    KEEP.append(session)
    return multitrack(host, files)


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
