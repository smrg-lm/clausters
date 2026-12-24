#!/usr/bin/env python3
"""Drive the server from a MIDI keyboard -- a MidiFunc turning notes into synths.

The MIDI counterpart of `osc_responder.py`: `MidiFunc` listens on a virtual MIDI
**input** port (other apps/devices route into it) and dispatches each message to
a callback. Here a note-on starts a synth on the Clausters server and the
matching note-off frees it -- the client-side mirror of the server's own direct
MIDI path (a server can be played by MIDI it receives itself, or by a client
that listens to MIDI and forwards `/synth_new`).

What is played is **recorded** too: every message is handed on to the server
(`Server.midi_ump`), which keeps what comes in while its transport rolls
(`Server.midi_record`) and writes it as a MIDI file at the end, under
``examples/out/``. A server started with ``--midi`` records its own port the
same way, with nobody forwarding.

Needs the live cdylib (the virtual input port):

    cargo build --release -p clausters-midi --features live

`Session.live` boots an audio server if none is up, so this runs on its own; it
opens a virtual MIDI input port named ``clausters-in``::

    python clients/python/examples/io/midi_responder.py [seconds]

That port is a loose cable until you wire a MIDI source into it. With the script
running, connect a keyboard (or any source) to it -- list ports with ``pw-link
-o`` / ``-i`` and wire them with ``pw-link``, or visually in qpwgraph; with raw
ALSA, ``aconnect``. Play: each key sounds a synth until released.

This file is organized as ``# %%`` cells (the VS Code / Jupyter convention),
which is how a responder wants to be met: bring the port up in one cell, then
play your keyboard and watch the notes arrive.
"""

# %%
import sys
import time
from pathlib import Path

from clausters import Session
from clausters.base import MidiReceiver
from clausters.responders import MidiFunc
from clausters.defs import Group, Synth

OUT = Path(__file__).resolve().parent.parent / "out"
OUT.mkdir(exist_ok=True)
TAKE = OUT / "midi_responder.mid"


# %% [markdown]
# ## The session and the virtual MIDI port
# `MidiReceiver` opens a virtual input any DAW or keyboard can be routed into.

# %%
session = Session.live(latency=0.05)
server = session.server

recv = MidiReceiver(port="clausters-in").start()
voices = {}  # active note number -> Synth

# %% [markdown]
# ## The recording
# A recording is on the time of a transport, which rolls once a group is bound
# to it; it goes on until `midi_record_stop` says where the file goes.

# %%
timeline = Group(server=server)
server.transport_group(timeline)
server.midi_record(1)
server.transport_play()


def keep(status, msg):
    """Hand a message on to the server: a MIDI 1.0 message in one packet."""
    server.midi_ump(0x2000_0000 | (status | msg["channel"]) << 16
                    | msg["note"] << 8 | msg["velocity"])


# %% [markdown]
# ## The responders
# One voice per held note, freed when the note-off arrives (or a note-on with
# velocity 0, which is running-status for the same thing).

# %%
def note_on(msg, src):
    if msg["velocity"] == 0:  # running-status note-off
        return note_off(msg, src)
    keep(0x90, msg)
    freq = 440.0 * 2 ** ((msg["note"] - 69) / 12)
    amp = msg["velocity"] / 127 * 0.3
    voices[msg["note"]] = Synth("default", {"freq": freq, "amp": amp},
                                    server=server)
    print(f"  note on  {msg['note']} ({freq:.1f} Hz)")


def note_off(msg, src):
    keep(0x80, msg)
    synth = voices.pop(msg["note"], None)
    if synth is not None:
        synth.free()
        print(f"  note off {msg['note']}")


MidiFunc(note_on, "note_on", recv=recv)
MidiFunc(note_off, "note_off", recv=recv)
print('listening on virtual MIDI port "clausters-in"; play your keyboard...')


# %%
def run(seconds: float = 20.0):
    """Hold the port open for ``seconds``, write what was played and free
    whatever is still sounding."""
    try:
        time.sleep(seconds)
    finally:
        server.midi_record_stop(1, TAKE, tempo=2.0)
        print(f"recorded {TAKE}")
        for synth in list(voices.values()):
            synth.free()


# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    try:
        run(float(sys.argv[1]) if len(sys.argv) > 1 else 20.0)
    finally:
        recv.stop()
        session.close()
else:
    print("port open - play your keyboard; run(0) writes the take; "
          "recv.stop(); session.close() to end")
