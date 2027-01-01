#!/usr/bin/env python3
"""What a server keeps: defs and MIDI bindings, back after a restart.

A def sent to the server is written to its data directory, and so is a MIDI
binding, and the next run over that directory loads them: an instrument is set
up once, and after that a controller plays it with no program running.

The script runs two servers one after the other over a directory of its own.
The first is sent a SynthDef, a GraphDef, a FaustDef where the server has the
family, and is told to play the graph by MIDI channel 0. The second is sent
none of it: its defs are played, and a note comes in by channel 0, as
`/midi_ump` gives it and a keyboard would.

    python3 crates/clausters-server/examples/persistence.py

A server keeps them by default, in the folder its configuration names;
`--data-dir` names another and `--no-persist` keeps nothing. `/def_free` removes
a def with its file. A `boot.json` in that folder brings graphs up too
(`docs/configuration.md`). To play the binding by hand, connect a keyboard to
the server's MIDI input (`clausters`).
"""

import json
import tempfile
import time
from pathlib import Path

import json_client as osc  # the codec and the servers; finds the client next to it

#: A voice that writes a bus of the graph's, and what mixes them to the output.
TONE = {"name": "kept_tone",
        "controls": [{"name": "out", "default": 0.0}, {"name": "freq", "default": 440.0},
                     {"name": "level", "default": 0.2}],
        "ugens": [{"kind": "Sine", "inputs": [{"control": 1}]},
                  {"kind": "Mul", "inputs": [{"ugen": 0}, {"control": 2}]},
                  {"kind": "Out", "inputs": [{"control": 0}, {"ugen": 1}]}]}
MIX = {"name": "kept_mix",
       "controls": [{"name": "in", "default": 0.0}, {"name": "gain", "default": 0.5}],
       "ugens": [{"kind": "In", "inputs": [{"control": 0}]},
                 {"kind": "Mul", "inputs": [{"ugen": 0}, {"control": 1}]},
                 {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 1}]},
                 {"kind": "Out", "inputs": [{"const": 1.0}, {"ugen": 1}]}]}
KEYS = {"name": "kept_keys", "buses": [{"name": "mix", "rate": "audio"}],
        "members": [{"def": "kept_mix", "controls": {"in": "mix"}},
                    {"def": "kept_tone", "controls": {"out": "mix"}, "voice": True}],
        "surface": {"gain": [{"member": 0, "control": "gain"}],
                    "freq": [{"member": 1, "control": "freq"}],
                    "amp": [{"member": 1, "control": "level"}]},
        "defaults": {"gain": 0.5, "amp": 0.2}}
FAUST = 'import("stdfaust.lib"); process = os.osc(550) * 0.15 <: _, _;'


def done(client: osc.Client, addr: str, *args) -> bool:
    """Sends a command and reads whether it was carried out."""
    client.send(addr, *args)
    reply, values = client.reply(quiet=True)
    if reply == "/fail":
        print(f"  {addr}: {values[-1]}")
    return reply != "/fail"


def note(client: osc.Client, key: int, on: bool):
    """A MIDI 1.0 note of channel 0, as the packet a MIDI 2.0 port carries."""
    status, velocity = (0x90, 90) if on else (0x80, 0)
    client.send("/midi_ump", 0x2000_0000 | status << 16 | key << 8 | velocity)


def main():
    with tempfile.TemporaryDirectory(prefix="clausters-kept-") as data:
        print("the first server is sent everything")
        with osc.booted("--data-dir", data) as client:
            for kind, spec in (("synth", TONE), ("synth", MIX), ("graph", KEYS)):
                assert done(client, "/def_send", kind, json.dumps(spec))
            faust = done(client, "/def_send", "faust", "kept_faust", FAUST)
            client.send("/midi_bind", 0, "kept_keys")
            assert done(client, "/server_sync", 0)
        print("  it wrote:")
        for path in sorted(p for p in Path(data).rglob("*") if p.is_file()):
            print(f"    {path.relative_to(data)}")

        print("the second is sent nothing")
        with osc.booted("--data-dir", data) as client:
            # a FaustDef is compiled again behind the boot, or read from its cache
            client.send("/server_sync", 1)
            while client.reply(quiet=True)[0] != "/server_sync.reply":
                pass
            if faust:
                client.send("/synth_new", "kept_faust", 3001, 1, 0)
                time.sleep(0.6)
                client.send("/node_free", 3001)
                print("  played the FaustDef")
            client.send("/midi_query")
            addr, binding = client.reply(quiet=True)
            assert addr == "/midi_query.reply", "the binding is not there"
            client.reply(quiet=True)
            print(f"  channel {binding[1]} plays {binding[3]}")
            for key in (69, 73, 76):
                note(client, key, True)
                time.sleep(0.3)
                note(client, key, False)
            client.send("/server_status")
            assert client.reply(quiet=True)[0] == "/server_status.reply"


if __name__ == "__main__":
    main()
