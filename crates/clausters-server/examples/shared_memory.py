#!/usr/bin/env python3
"""A server reached through memory: no socket, and samples nobody sends.

A server run with `--shm <path>` publishes a **segment**, a file in memory that
another process maps. Three things are in it or beside it, and each part of
this script uses one:

- **commands and replies**, in a ring of bytes: the same OSC as over a socket;
- **what the engine is doing now**: the sample clock and the control buses,
  read and written in place with no command and no round trip;
- **the samples of each buffer**, a file of its own beside the segment, so a
  take is written and edited with no message. What a peer may write is samples:
  an *operation* over them (a gain, a fade, a render) is the server's and is
  asked for, however easy the memory makes the other thing.

The last part is what an editor is built on: **the samples outlive the process
that plays them.** The first server on a segment owns it and its takes; a second
one attaches to it and plays what the first owns. The player is killed and
another started, and the take is still there. The owner is killed then, which
leaves its files behind, and the next server to make a segment clears them: a
claim in the segment says which process owns it.

It boots every server it needs, and removes the folder it makes in memory:

    python3 crates/clausters-server/examples/shared_memory.py

It needs the Python client's native library (`cargo build -p clausters-ffi`).
Linux, where memory is a folder (`/dev/shm`).
"""

import math
import signal
import sys
import tempfile
import time
from pathlib import Path

import json_client as osc  # the codec and the servers; finds the client next to it
from clausters.ipc import ShmClient

SECONDS = 1.0
TAKE = 0  # the buffer


def asked(peer: ShmClient, addr: str, *args) -> list:
    """A command through the ring, and what it answered."""
    reply, values = osc.decode(peer.request(osc.message(addr, *args)))
    assert reply != "/fail", values
    return values


def player() -> bytes:
    """A def that plays the take once."""
    d = osc.SynthDefBuilder("shm_take")
    sound = d.add("PlayBuf", TAKE, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0)
    d.add("Out", 0, sound)
    d.add("Out", 1, sound)
    return d.blob()


def live(peer: ShmClient):
    """The clock read and a bus written, while a synth plays by it."""
    before = peer.clock
    time.sleep(0.25)
    print(f"  the clock went {peer.clock - before} samples in a quarter of a second")

    d = osc.SynthDefBuilder("shm_sine")
    sound = d.add("Mul", d.add("Mul", d.add("Sine", 440), 0.2), d.add("InCtl", 7))
    d.add("Out", 0, sound)
    d.add("Out", 1, sound)
    asked(peer, "/def_send", "synth", d.blob())
    peer.ctl_set(7, 0.0)
    peer.send(osc.message("/synth_new", "shm_sine", 4000, 1, 0))
    for level in (0.2, 0.6, 1.0, 0.4, 0.0):
        peer.ctl_set(7, level)
        time.sleep(0.2)
    print("  a tone rose and fell by control bus 7, written in place")
    peer.send(osc.message("/node_free", 4000))


def samples(peer: ShmClient):
    """A take allocated by a command, written and edited in place."""
    asked(peer, "/buffer_alloc", TAKE, int(SECONDS * peer.sample_rate), 1)
    asked(peer, "/def_send", "synth", player())
    with peer.map_buffer(TAKE) as take:
        step = 2.0 * math.pi * 440.0 / peer.sample_rate
        for i in range(take.frames):
            take.samples[i] = 0.3 * math.sin(step * i)
        print(f"  wrote {take.frames} frames with no message sent: a plain tone")
        peer.send(osc.message("/synth_new", "shm_take", 4100, 1, 0))
        time.sleep(SECONDS + 0.1)
        peer.send(osc.message("/node_free", 4100))

        for i in range(take.frames):
            take.samples[i] *= 1.0 - i / take.frames
        print("  the same buffer, faded out in place")
        peer.send(osc.message("/synth_new", "shm_take", 4101, 1, 0))
        time.sleep(SECONDS + 0.1)
        peer.send(osc.message("/node_free", 4101))
        # the samples said nothing, so whoever draws this take is told
        peer.send(osc.message("/buffer_touch", TAKE, 0, 0, take.frames))


def played_by_another(segment: Path):
    """A second server, which attaches to the segment and plays its take."""
    with osc.booted("--shm", str(segment), "--no-persist") as client:
        client.send("/buffer_attach", TAKE)
        addr, args = client.reply(quiet=True)
        assert addr == "/done", args
        client.send("/def_send", "synth", player())
        client.reply(quiet=True)
        client.send("/synth_new", "shm_take", 5000, 1, 0)
        time.sleep(SECONDS + 0.1)
        print(f"  the owner's take, played by process {client.process.pid}")
        client.process.kill()


def main():
    with tempfile.TemporaryDirectory(prefix="clausters-example-", dir="/dev/shm") as folder:
        segment = Path(folder) / "segment"
        with osc.booted("--shm", str(segment), "--no-persist") as owner:
            peer = ShmClient(str(segment))
            print(f"attached to {segment}: {peer.sample_rate:.0f} Hz")
            status = asked(peer, "/server_status")
            print(f"  asked through the ring: {status[3]} defs loaded")
            live(peer)
            print("a buffer's samples:")
            samples(peer)
            print("two players, one killed after the other:")
            played_by_another(segment)
            played_by_another(segment)
            peer.close()

            print("the owner killed:")
            owner.process.send_signal(signal.SIGKILL)
            owner.process.wait()
            left = sorted(p.name for p in Path(folder).iterdir())
            print(f"  it left {', '.join(left)}")
            with osc.booted("--shm", str(Path(folder) / "next"), "--no-persist"):
                there = {p.name for p in Path(folder).iterdir()}
                assert not there & set(left), there
                print("  the next server to make a segment cleared them")


if __name__ == "__main__":
    if not Path("/dev/shm").is_dir():
        sys.exit("this needs /dev/shm")
    main()
