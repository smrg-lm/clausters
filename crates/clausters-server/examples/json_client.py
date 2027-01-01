#!/usr/bin/env python3
"""Example Python client: generates defs as JSON and drives Clausters over
OSC, from a socket of its own. The bytes are the Python client's codec, which
is the core's: every reader and writer of the wire goes through one encoder
and one decoder, and this file and the examples that import its helpers speak
that wire beneath the client (a socket, the shared-memory ring, the embed ABI,
a score file), so they reach the codec by its module, `clausters.base._osclib`,
rather than through the client's public surface. Run it from a checkout: it
finds the client next to it, and the client needs its native library
(`cargo build -p clausters-ffi`).

With no names it runs every demo, one after another, on a server of its own,
which it boots on a free port and quits at the end:

    python3 crates/clausters-server/examples/json_client.py
    python3 crates/clausters-server/examples/json_client.py ugen faust

`--port` names a server that is running already instead (`cargo run --release`),
and `quit` is then what ends it:

    python3 crates/clausters-server/examples/json_client.py --port 57110 status quit

`ugen`   defines an amplitude-modulated noise synth via /def_send synth and plays it.
`faust`  builds two Faust defs as JSON box trees via /def_send faust (needs the
         feature): a sine from primitives and one importing the Faust stdlib.
`soundfile` loads a WAV into a buffer and plays it from inside a Faust def
         via `soundfile("<bufnum>", n)` (needs the feature).
`wavetable` computes a 256-point table in Python and plays it through
         `waveform` + `rdtable` (needs the faust feature).
`bgen`   fills server buffers with `/buffer_gen` (sine1 wavetable, cheby transfer)
         and plays them through the `Osc` and `Shaper` UGens -- no Faust needed.
`buffer` writes a WAV, loads it with /buffer_allocRead, plays it with PlayBuf at
         the file's pitch (rate from /buffer_query.reply and /server_status), then frees it.
`disk`   records a sine straight to a WAV with DiskOut, then streams it back
         from disk with DiskIn (real-time disk I/O, no buffer load).
`bundle` schedules a melody in advance with NTP-timetagged bundles: the
         server fires each note sample-accurately on its own clock.
`feedback` plays a resonant comb built with LocalIn/LocalOut: the graph's
         one-block feedback delay makes a one-channel loop ring at
         sampleRate/64 (~ 750 Hz at 48 kHz).
`demand`  a demand-rate step sequencer: an Impulse-driven `Demand` pulls
         note frequencies from a `Dseq` (`"rate": "dr"`) into a Sine.
`signal` builds Faust defs with the **Signal API** (`{"signals": [...]}`): a
         sine from an explicit `recursion`/`self` phasor, and a one-pole
         lowpass on noise -- explicit sample-accurate feedback (needs the
         faust feature).
`commands` exercises the command-set completion: control-range setters
         (`/node_setRange`), value queries (`/synth_getRange`), tree reordering (`/group_head`),
         control-bus ranges (`/bus_setRange`/`/bus_getRange`), a server command (`/server_cmd`)
         and `/sched_clear` -- no Faust needed.
`score`  writes a binary OSC score of the same melody and renders it offline.
`replies` the side-effect UGens: an **output-less** def (no `Out` at all)
         whose `SendTrig`/`SendReply` fire on a trigger control; a `/server_notify`
         client receives the `/node_trigger` and custom-address replies.
"""

import argparse
import contextlib
import json
import math
import os
import socket
import struct
import subprocess
import sys
import tempfile
import time
import wave
from pathlib import Path
from typing import Any

# ---- OSC: the client's codec, which is the core's ----

sys.path.insert(
    0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "clients", "python"))
from clausters.base._osclib import (  # noqa: E402
    Int64, bundle, decode, message, score, score_bundle,
)

__all__ = ["Int64", "bundle", "decode", "message", "score", "score_bundle", "Client",
           "booted", "free_port", "server_binary", "OUT"]

ROOT = Path(__file__).resolve().parents[3]
#: Where the examples of this folder leave what they write.
OUT = Path(__file__).resolve().parent / "out"


# ---- A server of the script's own ----


def free_port() -> int:
    """A port nothing listens on, over UDP and TCP both."""
    while True:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp, \
                socket.socket(socket.AF_INET, socket.SOCK_STREAM) as tcp:
            udp.bind(("127.0.0.1", 0))
            try:
                tcp.bind(udp.getsockname())
            except OSError:
                continue
            return udp.getsockname()[1]


def server_binary() -> str:
    """The server to run: `CLAUSTERS_BIN`, else the newest build of the checkout."""
    if named := os.environ.get("CLAUSTERS_BIN"):
        return named
    built = [p for p in (ROOT / "target" / kind / "clausters" for kind in ("release", "debug"))
             if p.exists()]
    if not built:
        sys.exit("no server to run: build it with `cargo build --release`")
    return str(max(built, key=lambda p: p.stat().st_mtime))


@contextlib.contextmanager
def booted(*flags: str, port: "int | None" = None, log=None):
    """Boots a server with `flags` and gives a `Client` of it; the server quits
    when the block ends. What it prints goes to the file `log`, or nowhere."""
    port = port or free_port()
    process = subprocess.Popen([server_binary(), "--port", str(port), *flags],
                               stdout=log or subprocess.DEVNULL, stderr=log or subprocess.DEVNULL)
    client = Client(port)
    client.process = process
    try:
        client.wait()
        yield client
        client.send("/server_quit")
        process.wait(5)
    finally:
        process.kill()
        process.wait()
        client.sock.close()


class Client:
    def __init__(self, port: int = 57110):
        self.server = ("127.0.0.1", port)
        self.process: Any = None  # the server, where the script booted it
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.sock.bind(("127.0.0.1", 0))
        self.sock.settimeout(5.0)

    def send(self, addr: str, *args):
        self.sock.sendto(message(addr, *args), self.server)

    def send_raw(self, packet: bytes):
        self.sock.sendto(packet, self.server)

    def wait(self, seconds: float = 10.0):
        """Waits until the server answers, asking again until it does."""
        self.sock.settimeout(0.1)
        for _ in range(int(seconds * 10)):
            if self.process is not None and self.process.poll() is not None:
                sys.exit("the server ended as it booted (is there an audio device?)")
            self.send("/server_status")
            try:
                self.reply(quiet=True)
                break
            except (TimeoutError, ConnectionError):
                time.sleep(0.05)
        else:
            sys.exit(f"no server answers at port {self.server[1]}")
        # one answer for each time it was asked: the late ones are let go
        with contextlib.suppress(TimeoutError):
            while True:
                self.reply(quiet=True)
        self.sock.settimeout(5.0)

    def reply(self, quiet: bool = False) -> tuple[str, list]:
        packet, _ = self.sock.recvfrom(65536)
        addr, args = decode(packet)
        if not quiet:
            print(f"  <- {addr} {args}")
        return addr, args


    def until(self, wanted: str) -> list:
        """The next message named `wanted`, past the notices of other nodes."""
        while True:
            addr, args = self.reply(quiet=True)
            if addr == wanted:
                print(f"  <- {addr} {args}")
                return args


# ---- /def_send synth: SynthDef JSON generation ----


class SynthDefBuilder:
    """Builds the /def_send synth wire format; see docs/schemas.md for the spec."""

    def __init__(self, name: str):
        self.name, self.controls, self.ugens = name, [], []

    def control(self, name: str, default: float) -> dict:
        self.controls.append({"name": name, "default": default})
        return {"control": len(self.controls) - 1}

    def add(self, kind: str, *inputs, **static) -> dict:
        """`static` carries non-signal fields (DiskIn/DiskOut `path`, `loop`,
        `format`); most UGens take only signal inputs."""
        resolved = [i if isinstance(i, dict) else {"const": float(i)} for i in inputs]
        self.ugens.append({"kind": kind, "inputs": resolved, **static})
        return {"ugen": len(self.ugens) - 1}

    def blob(self) -> bytes:
        spec = {"name": self.name, "controls": self.controls, "ugens": self.ugens}
        return json.dumps(spec).encode()


def demo_status(client: Client):
    """How the server is: its nodes, its load and its rates."""
    client.send("/server_status")
    client.reply()


def demo_ugen(client: Client):
    """Amplitude-modulated noise: WhiteNoise * (Sine(rate)*0.5 + 0.5) * amp."""
    d = SynthDefBuilder("amnoise")
    rate, amp = d.control("rate", 2.0), d.control("amp", 0.2)
    lfo = d.add("Mul", d.add("Add", d.add("Mul", d.add("Sine", rate), 0.5), 0.5), amp)
    signal = d.add("Mul", d.add("WhiteNoise"), lfo)
    d.add("Out", 0, signal)
    d.add("Out", 1, signal)

    print("ugen demo: /def_send synth amnoise")
    client.send("/def_send", "synth", d.blob())
    client.reply()
    print("  /synth_new amnoise 3000 (rate 6)")
    client.send("/synth_new", "amnoise", 3000, 1, 0, "rate", 6.0)
    time.sleep(1.5)
    print("  /node_set 3000 rate 1.5")
    client.send("/node_set", 3000, "rate", 1.5)
    time.sleep(1.5)
    client.send("/node_free", 3000)


# ---- /def_send faust: JSON -> Faust Box API generation ----


def box(op: str, *inputs) -> dict:
    return {"op": op, "in": list(inputs)}


def hslider(label: str, init: float, lo: float, hi: float, step: float) -> dict:
    return {"op": "hslider", "label": label,
            "init": init, "min": lo, "max": hi, "step": step}


def faust(src: str) -> dict:
    """Escape hatch: embeds Faust source (stdlib available) as a box."""
    return {"op": "faust", "src": src}


def sine_def() -> str:
    """sin(2pi * phasor(freq)) * amp from primitives, no stdlib."""
    wrap = box("split", "_", box("sub", "_", box("floor", "_")))
    freq = hslider("freq", 440.0, 20.0, 20000.0, 0.01)
    phasor = box("rec", box("seq", box("add", "_", box("div", freq, 48000.0)), wrap), "_")
    sine = box("sin", box("mul", 6.283185307179586, phasor))
    return json.dumps(box("mul", sine, hslider("amp", 0.2, 0.0, 1.0, 0.001)))


def stdlib_def() -> str:
    """The same idea via the stdlib: os.osc embedded with the `faust` op."""
    osc = faust('import("stdfaust.lib"); process = os.osc(220);')
    return json.dumps(box("seq", osc, box("mul", "_", 0.15)))


def wavetable_def() -> str:
    """A wavetable oscillator whose table is *computed in Python* -- the
    first four harmonics of a saw -- and shipped inside a `waveform` box. No
    Faust source formatting, no server-side files."""
    n = 256
    table = [sum(math.sin(math.tau * k * i / n) / k for k in range(1, 5))
             for i in range(n)]
    peak = max(abs(x) for x in table)
    table = [x / peak for x in table]
    wrap = box("split", "_", box("sub", "_", box("floor", "_")))
    freq = hslider("freq", 220.0, 20.0, 20000.0, 0.01)
    phasor = box("rec", box("seq", box("add", "_", box("div", freq, 48000.0)), wrap), "_")
    idx = box("intcast", box("mul", phasor, n))
    read = {"op": "rdtable", "in": [{"op": "waveform", "values": table}, idx]}
    return json.dumps(box("mul", read, hslider("amp", 0.2, 0.0, 1.0, 0.001)))


def demo_wavetable(client: Client):
    print("wavetable demo: /def_send faust jwavetable (table computed client-side)")
    client.send("/def_send", "faust", "jwavetable", wavetable_def())
    addr, _ = client.reply()  # compilation is async: /done or /fail
    if addr == "/fail":
        print("  (is the server running with --features faust?)")
        return
    print("  /synth_new jwavetable 3003 (freq 220)")
    client.send("/synth_new", "jwavetable", 3003, 1, 0)
    time.sleep(1.5)
    print("  /node_set 3003 freq 330")
    client.send("/node_set", 3003, "freq", 330.0)
    time.sleep(1.5)
    client.send("/node_free", 3003)


def demo_faust(client: Client):
    for name, payload in [("jsine", sine_def()), ("jstdlib", stdlib_def())]:
        print(f"faust demo: /def_send faust {name}")
        client.send("/def_send", "faust", name, payload)
        addr, args = client.reply()  # compilation is async: /done or /fail
        if addr == "/fail":
            print("  (is the server running with --features faust?)")
            return

    print("  /synth_new jsine 3001 (freq 330)")
    client.send("/synth_new", "jsine", 3001, 1, 0, "freq", 330.0)
    time.sleep(1.0)
    print("  /node_set 3001 freq 550")
    client.send("/node_set", 3001, "freq", 550.0)
    time.sleep(1.0)
    print("  /synth_new jstdlib 3002 (mixes with jsine)")
    client.send("/synth_new", "jstdlib", 3002, 1, 0)
    time.sleep(1.5)
    client.send("/node_free", 3001)
    client.send("/node_free", 3002)


def demo_soundfile(client: Client):
    """A Faust def reads a server buffer through `soundfile("<bufnum>", n)`:
    load a WAV into buffer 5, then play it looping from inside the Faust DSP.
    Needs the faust feature."""
    client.send("/server_status")
    _, status = client.reply()
    server_sr = int(status[7])

    # Write the test tone at the server rate (soundfile does not resample).
    path = os.path.join("/tmp", f"clausters_sf_{os.getpid()}.wav")
    write_test_wav(path, freq=220.0, seconds=1.0, sample_rate=server_sr)
    client.send("/buffer_allocRead", 5, path)
    addr, _ = client.reply()
    if addr == "/fail":
        return

    # `soundfile("5", 1)` binds to buffer 5. Read the length from one instance,
    # loop a sample counter over it, and stream the channel from another.
    src = (
        'sf(p, i) = (p, i) : soundfile("5", 1);\n'
        "len = sf(0, 0) : (_, !, !);\n"
        "counter = (+(1) ~ _) - 1;\n"
        "idx = int(counter) % max(1, int(len));\n"
        "process = (sf(0, idx) : (!, !, _)) * 0.5;\n"
    )
    print("soundfile demo: /def_send faust sfplay (reads buffer 5 via soundfile)")
    client.send("/def_send", "faust", "sfplay", src)
    addr, _ = client.reply()
    if addr == "/fail":
        print("  (is the server running with --features faust?)")
        client.send("/buffer_free", 5)
        os.remove(path)
        return

    print("  /synth_new sfplay 3008 (loops the buffer from inside Faust)")
    client.send("/synth_new", "sfplay", 3008, 1, 0)
    time.sleep(2.5)
    client.send("/node_free", 3008)
    client.send("/buffer_free", 5)
    client.reply()
    os.remove(path)


# ---- /buffer_*: buffers and PlayBuf ----


def write_test_wav(path: str, freq: float, seconds: float, sample_rate: int):
    """A mono int16 sine, written with the stdlib `wave` module."""
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(sample_rate)
        n = int(seconds * sample_rate)
        samples = (
            int(0.3 * 32767 * math.sin(2 * math.pi * freq * i / sample_rate))
            for i in range(n)
        )
        w.writeframes(b"".join(struct.pack("<h", s) for s in samples))


def demo_buffer(client: Client):
    path = os.path.join("/tmp", f"clausters_demo_{os.getpid()}.wav")
    write_test_wav(path, freq=330.0, seconds=1.0, sample_rate=22050)

    print(f"buffer demo: /buffer_allocRead 10 {path}")
    client.send("/buffer_allocRead", 10, path)
    addr, _ = client.reply()  # async: /done /buffer_allocRead 10
    if addr == "/fail":
        return
    client.send("/buffer_query", 10)
    _, info = client.reply()  # /buffer_query.reply: bufnum, frames, channels, sampleRate
    file_sr = info[3]
    client.send("/server_status")
    _, status = client.reply()
    server_sr = status[7]

    # PlayBuf's rate is frames per output sample: 1.0 plays at the server
    # rate, so the file's pitch needs file_sr / server_sr.
    d = SynthDefBuilder("bplayer")
    rate = d.control("rate", 1.0)
    d.add("Out", 0, d.add("PlayBuf", 10, 0, rate, 1, 0, 0, 0))
    client.send("/def_send", "synth", d.blob())
    client.reply()

    pitch_true = file_sr / server_sr
    print(f"  /synth_new bplayer 3003 (rate {pitch_true:.3f}: the file's pitch)")
    client.send("/synth_new", "bplayer", 3003, 1, 0, "rate", pitch_true)
    time.sleep(2.0)
    print("  /node_set 3003 rate *1.5 (a fifth up)")
    client.send("/node_set", 3003, "rate", pitch_true * 1.5)
    time.sleep(2.0)
    client.send("/node_free", 3003)
    client.send("/buffer_free", 10)
    client.reply()  # /done /buffer_free 10
    os.remove(path)


def demo_bgen(client: Client):
    """Table oscillators: fill server buffers with `/buffer_gen` and read them
    with `Osc` (wavetable) and `Shaper` (cheby waveshaping). No Faust needed --
    this is the UGen-world counterpart of the `wavetable` demo above."""
    # 1. A wavetable: buffer 20 = a 1024-point table (2048 samples), built from
    #    the first few harmonics with sine1 (flags 7 = normalize+wavetable+clear).
    print("bgen demo: /buffer_alloc 20 then /buffer_gen sine1")
    client.send("/buffer_alloc", 20, 2048)
    if client.reply()[0] == "/fail":  # async: /done /buffer_alloc 20
        return
    client.send("/buffer_gen", 20, "sine1", 1 + 2 + 4, 1.0, 0.5, 0.3, 0.25)
    client.reply()  # /done /buffer_gen 20

    osc = SynthDefBuilder("wtosc")
    freq = osc.control("freq", 220.0)
    osc.add("Out", 0, osc.add("Mul", osc.add("Osc", 20, freq, 0.0), 0.2))
    client.send("/def_send", "synth", osc.blob())
    client.reply()
    print("  /synth_new wtosc 3050 (a bright harmonic tone)")
    client.send("/synth_new", "wtosc", 3050, 1, 0)
    time.sleep(1.5)
    client.send("/node_set", 3050, "freq", 330.0)
    time.sleep(1.0)
    client.send("/node_free", 3050)

    # 2. A cheby transfer table for Shaper: buffer 21. Coefficients weight the
    #    Chebyshev polynomials (here mostly T_3), so a clean sine comes out as a
    #    richer waveshaped timbre; drive it with a swelling amplitude.
    client.send("/buffer_alloc", 21, 2048)
    client.reply()
    client.send("/buffer_gen", 21, "cheby", 1 + 2 + 4, 1.0, 0.0, 1.0, 0.0, 0.5)
    client.reply()
    shp = SynthDefBuilder("wtshaper")
    drive = shp.control("drive", 0.9)
    tone = shp.add("Mul", shp.add("Sine", 220.0), drive)
    shp.add("Out", 0, shp.add("Mul", shp.add("Shaper", 21, tone), 0.2))
    client.send("/def_send", "synth", shp.blob())
    client.reply()
    print("  /synth_new wtshaper 3051 (waveshaped through a cheby transfer table)")
    client.send("/synth_new", "wtshaper", 3051, 1, 0, "drive", 0.3)
    time.sleep(0.8)
    client.send("/node_set", 3051, "drive", 1.0)  # more drive -> more harmonics
    time.sleep(1.2)
    client.send("/node_free", 3051)

    client.send("/buffer_free", 20)
    client.send("/buffer_free", 21)
    client.reply()
    client.reply()


def demo_disk(client: Client):
    """Streaming disk I/O: record a sine straight to a WAV with DiskOut, then
    stream it back from disk with DiskIn (no buffer load). Both stream in real
    time, so the file can be arbitrarily long."""
    path = os.path.join("/tmp", f"clausters_diskdemo_{os.getpid()}.wav")

    # 1. DiskOut: Sine(440)*0.2 -> mono float WAV. No Out, so it only records.
    rec = SynthDefBuilder("drec")
    sig = rec.add("Mul", rec.add("Sine", 440.0), 0.2)
    rec.add("DiskOut", sig, path=path, format="float")
    client.send("/def_send", "synth", rec.blob())
    client.reply()
    print(f"disk demo: recording 440 Hz to {path} for ~1.2 s (DiskOut)")
    client.send("/synth_new", "drec", 3006, 1, 0)
    time.sleep(1.2)
    # Freeing the synth joins the writer thread, which finalizes the WAV.
    client.send("/node_free", 3006)
    time.sleep(0.3)

    # 2. DiskIn: stream the file back (looping) to both outputs.
    play = SynthDefBuilder("dplay")
    streamed = play.add("DiskIn", 0.0, path=path, loop=True)
    play.add("Out", 0, streamed)
    play.add("Out", 1, streamed)
    client.send("/def_send", "synth", play.blob())
    client.reply()
    print("  streaming it back from disk for ~2 s (DiskIn, looping)")
    client.send("/synth_new", "dplay", 3007, 1, 0)
    time.sleep(2.0)
    client.send("/node_free", 3007)
    time.sleep(0.2)
    os.remove(path)


# ---- timed bundles ----


def demo_bundle(client: Client):
    """An arpeggio scheduled entirely up front: every /synth_new and /node_free
    travels now inside a timetagged bundle, and the server fires them
    sample-accurately -- note the machine-steady rhythm."""
    notes = [330.0, 440.0, 550.0, 660.0, 880.0]
    print(f"bundle demo: scheduling {len(notes)} notes 0.4 s apart")
    for i, freq in enumerate(notes):
        when = 0.5 + i * 0.4
        node = 3100 + i
        on = message("/synth_new", "default", node, 1, 0, "freq", freq, "amp", 0.3)
        off = message("/node_free", node)
        client.send_raw(bundle(when, on))
        client.send_raw(bundle(when + 0.3, off))
    time.sleep(0.5 + len(notes) * 0.4 + 0.2)


# ---- /def_send faust: the Signal API (JSON signal tree) ----


def sig(op: str, *inputs) -> dict:
    return {"op": op, "in": list(inputs)}


def sig_slider(label: str, init: float, lo: float, hi: float, step: float) -> dict:
    return {"op": "hslider", "label": label,
            "init": init, "min": lo, "max": hi, "step": step}


def signal_sine_def() -> str:
    """sin(2pi*phasor(freq))*0.2 via the Signal API: the phasor is the explicit
    recursion `phasor = wrap(self + freq/SR)` (no point-free wires here)."""
    freq = sig_slider("freq", 330.0, 20.0, 20000.0, 0.01)
    acc = sig("add", {"op": "self"}, sig("div", freq, 48000.0))
    phasor = {"op": "recursion", "in": [sig("sub", acc, sig("floor", acc))]}
    sine = sig("sin", sig("mul", 6.283185307179586, phasor))
    return json.dumps({"signals": [sig("mul", sine, 0.2)]})


def signal_lowpass_def() -> str:
    """A one-pole lowpass `y = (1-a)*x + a*y'` reading audio input 0 -- the
    `self`/`recursion` feedback is one sample, sample-accurate (a UGen graph
    cannot do this across nodes; see the `feedback` demo's one-block limit)."""
    a = sig_slider("a", 0.9, 0.0, 0.999, 0.001)
    x = {"op": "input", "index": 0}
    body = sig("add", sig("mul", sig("sub", 1.0, a), x), sig("mul", a, {"op": "self"}))
    return json.dumps({"signals": [{"op": "recursion", "in": [body]}]})


def demo_signal(client: Client):
    print("signal demo: /def_send faust ssine (Signal API recursion/self sine)")
    client.send("/def_send", "faust", "ssine", signal_sine_def())
    addr, _ = client.reply()
    if addr == "/fail":
        print("  (is the server running with --features faust?)")
        return
    print("  /synth_new ssine 3010 (freq 330 -> 440)")
    client.send("/synth_new", "ssine", 3010, 1, 0)
    time.sleep(1.2)
    client.send("/node_set", 3010, "freq", 440.0)
    time.sleep(1.0)
    client.send("/node_free", 3010)

    # Explicit-feedback filter: a UGen noise source on bus 4, a Signal-API
    # one-pole reading it via its reserved `in` control.
    print("  one-pole lowpass on noise (explicit feedback filter)")
    noise = SynthDefBuilder("noise4")
    noise.add("Out", 4, noise.add("Mul", noise.add("WhiteNoise"), 0.3))
    client.send("/def_send", "synth", noise.blob())
    client.reply()
    client.send("/def_send", "faust", "siglp", signal_lowpass_def())
    if client.reply()[0] == "/fail":
        return
    client.send("/synth_new", "noise4", 3011, 1, 0)
    client.send("/synth_new", "siglp", 3012, 1, 0, "in", 4.0, "out", 0.0)
    time.sleep(1.5)
    print("  /node_set 3012 a 0.99 (tighter lowpass)")
    client.send("/node_set", 3012, "a", 0.99)
    time.sleep(1.5)
    client.send("/node_free", 3011)
    client.send("/node_free", 3012)


def demo_feedback(client: Client):
    """A resonant comb from LocalIn/LocalOut feedback. The graph is a DAG, so
    the loop goes through a synth-private feedback bus with one control block
    (64 samples) of delay -- a one-channel loop therefore rings at
    sampleRate/64 (~ 750 Hz at 48 kHz). A quiet 3 Hz impulse train re-excites
    it; the 0.98 feedback gain sets the decay. (LocalIn must come before
    LocalOut -- the builder adds them in call order, so it does.)"""
    d = SynthDefBuilder("fbcomb")
    fb = d.add("LocalIn", 0)                          # channel 0, previous block
    exc = d.add("Mul", d.add("Impulse", 3.0), 0.3)   # 3 Hz excitation
    mix = d.add("Add", exc, fb)
    d.add("Out", 0, mix)
    d.add("Out", 1, mix)
    d.add("LocalOut", 0, d.add("Mul", mix, 0.98))    # feed back, decaying

    print("feedback demo: /def_send synth fbcomb (LocalIn/LocalOut resonant comb)")
    client.send("/def_send", "synth", d.blob())
    client.reply()
    print("  /synth_new fbcomb 3005 -- rings at sampleRate/64 ~ 750 Hz")
    client.send("/synth_new", "fbcomb", 3005, 1, 0)
    time.sleep(3.0)
    client.send("/node_free", 3005)


def demo_demand(client: Client):
    """A demand-rate melody. A `Dseq` holds a list of note frequencies and
    yields the next one only when *pulled*; a `Demand` driver pulls it on each
    tick of a 4 Hz `Impulse`, holding the frequency between ticks. That held
    (control-like) signal drives a `Sine`, so the sine hops through the
    sequence -- a step sequencer with no per-note `/synth_new`. The `"rate": "dr"`
    on the `Dseq` marks it demand-rate; the compiler then only lets it feed
    something that *pulls* it -- a driver, or another demand ugen nesting it.
    `repeats` 0 is the endless stream. This is the smallest member of a family
    of fourteen (`Duty`, `Dwhite`, `Dstutter`, ...); `clients/python/examples/basics/demand.py` shows
    the rest from Python."""
    d = SynthDefBuilder("dseqmelody")
    trig = d.add("Impulse", 4.0)  # 4 steps per second
    seq = d.add(
        "Dseq", 0.0, 330.0, 392.0, 440.0, 587.0, 440.0, 392.0, rate="dr"
    )  # repeats=0 -> loop
    freq = d.add("Demand", trig, 0.0, seq)  # held note frequency
    osc = d.add("Mul", d.add("Sine", freq), 0.2)
    d.add("Out", 0, osc)
    d.add("Out", 1, osc)

    print("demand demo: /def_send synth dseqmelody (Impulse -> Demand -> Dseq)")
    client.send("/def_send", "synth", d.blob())
    client.reply()
    print("  /synth_new dseqmelody 3013 -- a 4 Hz step sequence looping 6 notes")
    client.send("/synth_new", "dseqmelody", 3013, 1, 0)
    time.sleep(3.0)
    client.send("/node_free", 3013)


def demo_fft(client: Client):
    """A frequency-domain chain: FFT -> PV_* -> IFFT. A noisy source is
    windowed and transformed by `FFT`, a `PV_BrickWall` low-passes it in the
    spectral domain (zeroing the top bins), and `IFFT` resynthesises audio by
    overlap-add. No buffer is allocated -- the spectral frame is synth-private
    scratch (SuperCollider's `LocalBuf` model). Only the `FFT` names the window
    size; the compiler propagates it down the chain. Then `/node_ugenCmd` swaps the
    analysis window live."""
    d = SynthDefBuilder("fftbrick")
    src = d.add("Mul", d.add("WhiteNoise"), 0.4)
    # fft_size/hop/wintype are static fields, given only on the FFT.
    chain = d.add("FFT", src, 1.0, fft_size=1024, hop=0.5, wintype=0)
    chain = d.add("PV_BrickWall", chain, -0.7)  # low pass: keep the low 30% bins
    audio = d.add("IFFT", chain)
    d.add("Out", 0, audio)
    d.add("Out", 1, audio)

    print("fft demo: /def_send synth fftbrick (WhiteNoise -> FFT -> PV_BrickWall -> IFFT)")
    client.send("/def_send", "synth", d.blob())
    client.reply()
    print("  /synth_new fftbrick 3020 -- spectrally low-passed noise")
    client.send("/synth_new", "fftbrick", 3020, 1, 0)
    time.sleep(1.5)
    # /node_ugenCmd <node> <ugenIndex> window <wintype>: ugen index 2 is the FFT.
    print("  /node_ugenCmd 3020 2 window 4 -- switch the FFT to a Blackman window")
    client.send("/node_ugenCmd", 3020, 2, "window", 4.0)
    time.sleep(1.5)
    client.send("/node_free", 3020)


def demo_score():
    """Writes a binary score file (the same arpeggio as the bundle demo) for
    the offline renderer, and renders it: the server run with `--nrt`, which
    opens no device and answers nobody."""
    OUT.mkdir(exist_ok=True)
    path, rendered = OUT / "score.osc", OUT / "score.wav"
    notes = [330.0, 440.0, 550.0, 660.0, 880.0]
    packets = []
    for i, freq in enumerate(notes):
        when = 0.1 + i * 0.4
        node = 3100 + i
        packets.append(
            score_bundle(
                when, message("/synth_new", "default", node, 1, 0, "freq", freq, "amp", 0.3)
            )
        )
        packets.append(score_bundle(when + 0.3, message("/node_free", node)))
    # The render ends at the last bundle's time: this one sets the duration.
    packets.append(score_bundle(0.1 + len(notes) * 0.4, message("/node_free", 3100)))
    with open(path, "wb") as f:
        f.write(score(*packets))
    print(f"score demo: wrote {path} ({len(packets)} bundles)")
    print(f"  clausters --nrt {path} {rendered}")
    subprocess.run([server_binary(), "--nrt", str(path), str(rendered)], check=True,
                   stderr=subprocess.DEVNULL)


def demo_commands(client: Client):
    """OSC command-set completion: control ranges, value queries, tree
    reordering, control-bus ranges, a server command, and /sched_clear."""
    print("commands demo: /group_new 1 with three quiet synths")
    client.send("/group_new", 1, 1, 0)
    for i, nid in enumerate((1001, 1002, 1003)):
        client.send("/synth_new", "default", nid, 1, 1, "freq", 300.0 + 110 * i, "amp", 0.05)
    time.sleep(0.5)

    # /node_setRange sets a consecutive control range (freq@0, amp@1) in one message.
    print("  /node_setRange 1001 0 2 660 0.08  (freq + amp as one range)")
    client.send("/node_setRange", 1001, 0, 2, 660.0, 0.08)
    # /synth_getRange reads a range back -> /node_set 1001 0 2 <freq> <amp>.
    client.send("/synth_getRange", 1001, 0, 2)
    print("  /synth_getRange ->", client.reply(quiet=True))

    # Reorder the group: move 1003 to the head, then query the child order.
    print("  /group_head 1 1003, then /group_queryTree")
    client.send("/group_head", 1, 1003)
    client.send("/group_queryTree", 1, 0)
    print("  tree ->", client.reply(quiet=True))

    # Control-bus range: set buses 10..12, read them back with /bus_getRange.
    client.send("/bus_setRange", 10, 3, 0.1, 0.2, 0.3)
    client.send("/bus_getRange", 10, 3)
    print("  /bus_getRange ->", client.reply(quiet=True))

    # A typed, discoverable server-wide command.
    client.send("/server_cmd", "ping")
    print("  /server_cmd ping ->", client.reply(quiet=True))

    time.sleep(0.5)
    client.send("/node_free", 1)  # frees the group and its synths
    # /sched_clear would flush any pending timed bundles (none scheduled here).
    client.send("/sched_clear")
    print("  /sched_clear ->", client.reply(quiet=True))


def demo_replies(client: Client):
    """Side-effect UGens: an output-less def (no Out) that replies over OSC.
    SendTrig and SendReply fire on a trigger control; a /server_notify client receives
    the /node_trigger and custom-address messages the audio thread emits."""
    client.send("/server_notify", 1)
    client.reply(quiet=True)  # /done registering

    d = SynthDefBuilder("replies")
    # A trigger control: a /node_set holds it for one block, so it fires once.
    d.controls.append({"name": "t", "default": 0.0, "rate": "tr"})
    trig = {"control": 0}
    # No Out anywhere: the def exists purely for its side effects.
    d.add("SendTrig", trig, 7.0, 0.5)  # -> /node_trigger node 7 0.5
    d.add("SendReply", trig, 42.0, 1.5, 2.5, label="/custom")  # -> /custom ...

    print("replies demo: /def_send synth replies (no Out -- side-effect only)")
    client.send("/def_send", "synth", d.blob())
    client.reply(quiet=True)  # /done
    client.send("/synth_new", "replies", 3200, 1, 0)
    client.until("/node_start")
    time.sleep(0.2)

    print("  /node_set 3200 t 1  -> fires SendTrig then SendReply")
    client.send("/node_set", 3200, "t", 1.0)
    client.until("/node_trigger")  # 3200 7 0.5
    client.until("/custom")  # 3200 42 1.5 2.5

    client.send("/node_free", 3200)
    client.until("/node_end")
    client.send("/server_notify", 0)
    client.until("/done")


def demo_serverinfo(client: Client):
    """Boot-time configuration: discover the server's pool sizes and I/O
    channels with /server_query, then, if the server was started with --inputs,
    pass live device input straight to the output through an In -> Out synth."""
    client.send("/server_query")
    _, info = client.reply(quiet=True)
    # [audio_buses, control_buses, out_ch, block, nom_sr, act_sr, in_ch,
    #  max_nodes, max_buffers, max_graph_children, max_ugen_inputs]
    labels = [
        "audio_buses",
        "control_buses",
        "output_channels",
        "block_size",
        "nominal_sr",
        "actual_sr",
        "input_channels",
        "max_nodes",
        "max_buffers",
        "max_graph_children",
        "max_ugen_inputs",
    ]
    print("server_info:")
    for name, value in zip(labels, info):
        print(f"  {name:20} {value}")

    outputs = int(info[2])
    inputs = int(info[6])
    if inputs <= 0:
        print("  (no live input -- start the server with `--inputs 1` to hear it)")
        return

    # Input channels live just above the outputs: bus `outputs` is input 0.
    in_bus = float(outputs)
    print(f"  passthru: In(bus {int(in_bus)}) -> Out(bus 0) for 3 s")
    b = SynthDefBuilder("passthru")
    b.add("Out", 0.0, b.add("In", in_bus))
    client.send("/def_send", "synth", b.blob())
    client.reply(quiet=True)
    client.send("/synth_new", "passthru", 3100, 1, 0)
    time.sleep(3.0)
    client.send("/node_free", 3100)


#: The demos, by the name each is asked for; those that need no server last.
DEMOS = {
    "status": demo_status, "serverinfo": demo_serverinfo, "ugen": demo_ugen,
    "bgen": demo_bgen, "buffer": demo_buffer, "disk": demo_disk, "bundle": demo_bundle,
    "feedback": demo_feedback, "demand": demo_demand, "fft": demo_fft,
    "commands": demo_commands, "replies": demo_replies, "faust": demo_faust,
    "signal": demo_signal, "wavetable": demo_wavetable, "soundfile": demo_soundfile,
}


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("demos", nargs="*", choices=[*DEMOS, "score", "quit", []],
                        metavar="demo", help="the demos to run, every one with none")
    parser.add_argument("--port", type=int, help="a server that is running already")
    args = parser.parse_args()
    demos = args.demos or [*DEMOS, "score"]
    if "score" in demos:
        demo_score()
    live = [demo for demo in demos if demo in DEMOS]
    if args.port is None and live:
        with tempfile.TemporaryDirectory(prefix="clausters-demos-") as data, \
                booted("--data-dir", data) as server:
            # a client each, so none reads what answers another
            for demo in live:
                DEMOS[demo](Client(server.server[1]))
    elif args.port is not None:
        for demo in live:
            DEMOS[demo](Client(args.port))
        if "quit" in demos:
            client = Client(args.port)
            client.send("/server_quit")
            client.reply()


if __name__ == "__main__":
    try:
        main()
    except TimeoutError:
        sys.exit("no reply -- is the server running at that port?")
