#!/usr/bin/env python3
"""One server over each of its sockets: UDP, TCP and WebSocket.

The commands are the same OSC whatever carries them, and so is the client:
`Server` is given the interface that talks to the server, and everything after
that line does not know which one it is.

- **UDP** (`OscUdpInterface`) is always on. A packet is a datagram: it has a
  size limit, and nothing says it arrived.
- **TCP** (`OscTcpInterface`) is on by default at the same port, and is what
  `Server()` opens by itself. Each packet goes as its length in four bytes
  (big-endian) and then its bytes, both ways, over one connection: ordered,
  with no size limit of a datagram.
- **WebSocket** (`OscWsInterface`) is asked for with `--ws`. Each packet is a
  binary message, so it needs no length. It is the one a browser can open, and
  a page does so by the web client (`clients/web/examples/io/servers.html`).

None of them changes *when* a command runs: that is said by a bundle's timetag
or by `/sched_at`. The one with no socket is in `shared_memory.py`.

It boots a server of its own and plays a note over each:

    python3 crates/clausters-server/examples/transports.py

It needs the Python client's native library (`cargo build -p clausters-ffi`).
"""

import time

import json_client as osc  # the server it boots; finds the client next to it
from clausters.base import OscTcpInterface, OscUdpInterface, OscWsInterface
from clausters.defs import Server, Synth, SynthDef, control, out, sine


def note(interface, freq: float, port: int = 57110):
    """Defines a synth, plays it and reads the server's status, by `interface`.
    `port` is for UDP, whose socket is connected to nobody."""
    server = Server(port=port, interface=interface.start())
    try:
        sig = sine(control("freq", 440.0)) * control("amp", 0.15)
        SynthDef("transports_beep", out(0.0, sig), out(1.0, sig)).send(server)
        node = Synth("transports_beep", {"freq": freq}, server=server)
        time.sleep(0.7)
        print(f"  {type(interface).__name__}: {server.status().synths} synth playing")
        node.free()
        server.sync()
    finally:
        server.close()


def main():
    ws = osc.free_port()
    with osc.booted("--ws", str(ws), "--no-persist") as client:
        host, port = client.server
        print(f"one server, at {port} and at {ws} for WebSocket:")
        note(OscUdpInterface(), 440.0, port)
        note(OscTcpInterface(host, port), 550.0)
        note(OscWsInterface(host, ws), 660.0)


if __name__ == "__main__":
    main()
