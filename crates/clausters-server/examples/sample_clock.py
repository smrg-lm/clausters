#!/usr/bin/env python3
"""The sample clock: a server's sample counter as the time a client plays by.

The clock of the operating system and the crystal of the audio device drift
apart (tens of ppm, milliseconds a minute), so an event timed on the one and
played on the other is placed again each time it is sent. This client asks the
server where its sample counter is with `/clock_query`, models

    sample(t_local) = a + b * t_local

from pairs of local time and counter (a least-squares line over a sliding
window, in the spirit of a delay-locked loop) and sends every event to an
**absolute sample** with `/sched_at`. Two properties follow:

- How long a query takes does not matter: an anchor only needs *bounded*
  uncertainty, and the round trip brackets the read. Its error moves the whole
  grid by a constant.
- The distance between events is exact *by construction*: two targets N samples
  apart sound N samples apart, with no conversion between them.

It boots a server of its own and does three things:

1. models the counter, and compares the model with the counter itself, which a
   client on the same machine reads in the server's memory (Linux);
2. plays eight notes on the sample clock;
3. puts an impulse of one sample every half second, has the server record them
   to a file (`DiskOut`) and measures in it where each one is.

Run it whole, or longer for a real measure of the drift:

    python3 crates/clausters-server/examples/sample_clock.py
    python3 crates/clausters-server/examples/sample_clock.py --seconds 3600

What the server records is what it computes. What the device plays is measured
in a recording made outside (of the machine's output, or through a cable) while
the script runs, by its impulses; the drift is then the recorder's against the
server:

    python3 crates/clausters-server/examples/sample_clock.py --analyze take.wav

See `docs/sample-clock.md` for the protocol. The Python client does all this by
itself: `TempoClock(timebase=server.sample_timebase())`.
"""

import argparse
import contextlib
import sys
import tempfile
import time
import wave
from array import array
from pathlib import Path

import json_client as osc  # the codec and the server it boots; finds the client next to it
from clausters.ipc import ShmClient

NOTES = [440.0, 550.0, 660.0, 880.0, 660.0, 550.0, 440.0, 330.0]
BEAT_SECONDS = 0.3  # made samples once; the spacing is then exact
NOTE_SECONDS = 0.2
LEAD_SECONDS = 0.3  # how long before its target a /sched_at is sent
PERIOD_SECONDS = 0.5  # between impulses
TAKE_BUS = 20  # where the impulses go to be recorded
RECORDER = 3900


class SampleClock:
    """sample(t_local) = a + b*t_local, fitted from `/clock_query` anchors."""

    def __init__(self, client: osc.Client, window: int = 64):
        self.client = client
        self.window = window
        self.anchors: list[tuple[float, int]] = []  # (t_local, samples)
        self.rate = 48_000.0  # nominal, replaced by the first reply
        self.a = 0.0
        self.b = self.rate

    def anchor(self) -> float:
        """One `/clock_query` round trip; returns the anchor's uncertainty (s)."""
        t0 = time.monotonic()
        self.client.send("/clock_query")
        addr, args = self.client.reply(quiet=True)
        t1 = time.monotonic()
        if addr != "/clock_query.reply":
            raise RuntimeError(f"expected /clock_query.reply, got {addr} {args}")
        samples, self.rate = args[0], args[1]
        # The counter was read somewhere inside [t0, t1]: it is paired with the
        # midpoint, and the half-width bounds the error. The counter also moves
        # in jumps of a device buffer, which is bounded noise of the same kind:
        # the slope means something once the anchors span a while.
        self.anchors.append(((t0 + t1) / 2, samples))
        self.anchors = self.anchors[-self.window:]  # forgetting
        self._fit()
        return (t1 - t0) / 2

    def _fit(self):
        """Least squares over the window, or the nominal rate with one anchor."""
        t_ref, s_ref = self.anchors[-1]
        if len(self.anchors) < 2:
            self.a, self.b = s_ref - self.rate * t_ref, self.rate
            return
        n = len(self.anchors)
        t_mean = sum(t for t, _ in self.anchors) / n
        s_mean = sum(s for _, s in self.anchors) / n
        var = sum((t - t_mean) ** 2 for t, _ in self.anchors)
        cov = sum((t - t_mean) * (s - s_mean) for t, s in self.anchors)
        self.b = cov / var
        self.a = s_mean - self.b * t_mean

    def now(self) -> int:
        """Where the server's counter should be."""
        return round(self.a + self.b * time.monotonic())

    def local_time_of(self, sample: int) -> float:
        """The inverse: when (monotonic) the counter reaches `sample`."""
        return (sample - self.a) / self.b

    def wait_for(self, sample: int, lead: float = 0.0):
        """Sleeps until `lead` seconds before the counter reaches `sample`."""
        time.sleep(max(0.0, self.local_time_of(sample) - lead - time.monotonic()))


def sched(client: osc.Client, target: int, addr: str, *args):
    """`/sched_at`: runs one command at an absolute sample."""
    client.send_raw(osc.message("/sched_at", osc.Int64(target), osc.message(addr, *args)))


def model(client: osc.Client, memory: "ShmClient | None") -> SampleClock:
    """Anchors the model, and says how far it is from the counter."""
    clock = SampleClock(client)
    uncertainty = 0.0
    for _ in range(20):
        uncertainty = max(uncertainty, clock.anchor())
        time.sleep(0.05)
    print(f"the model: {clock.rate:.0f} Hz, anchors within +/-{uncertainty * 1e3:.2f} ms")
    if memory is not None:
        off = []
        for _ in range(50):
            off.append(clock.now() - memory.clock)
            time.sleep(0.007)
        print(f"  against the counter in memory: {min(off)} to {max(off)} samples "
              "(it moves a device buffer at a time)")
    return clock


def play(client: osc.Client, clock: SampleClock):
    """Eight notes, each sent a little before its sample."""
    step, dur = round(BEAT_SECONDS * clock.rate), round(NOTE_SECONDS * clock.rate)
    start = clock.now() + round(0.5 * clock.rate)
    print(f"eight notes {step} samples apart, from sample {start}")
    for i, freq in enumerate(NOTES):
        target = start + i * step
        clock.wait_for(target, LEAD_SECONDS)
        sched(client, target, "/synth_new", "default", 3100 + i, 1, 0, "freq", freq, "amp", 0.2)
        sched(client, target + dur, "/node_free", 3100 + i)
        clock.anchor()  # the model is kept fresh while it plays
    clock.wait_for(start + len(NOTES) * step)


def defs(client: osc.Client, path: Path):
    """An impulse of one sample, heard and sent to a bus, and that bus's recorder.

    `Impulse` at frequency 0 is a single 1.0 on the synth's first sample, and a
    `/sched_at` splits the block at its target, so that sample *is* the target."""
    mark = osc.SynthDefBuilder("clock_mark")
    sig = mark.add("Mul", mark.add("Impulse", 0.0), 0.3)
    for bus in (0, 1, TAKE_BUS):
        mark.add("Out", bus, sig)
    take = osc.SynthDefBuilder("clock_take")
    take.add("DiskOut", take.add("In", TAKE_BUS), path=str(path), format="int16")
    for d in (mark, take):
        client.send("/def_send", "synth", d.blob())
        addr, args = client.reply(quiet=True)
        if addr != "/done":
            sys.exit(f"the server refused a def: {args}")


def measure(client: osc.Client, clock: SampleClock, seconds: float) -> bool:
    """Impulses a period apart, recorded by the server and looked for."""
    osc.OUT.mkdir(exist_ok=True)
    path = osc.OUT / "sample_clock.wav"
    defs(client, path)
    period = round(PERIOD_SECONDS * clock.rate)
    count = max(2, round(seconds / PERIOD_SECONDS))
    begin = clock.now() + round(0.5 * clock.rate)  # the recording's first frame
    first = begin + period
    print(f"{count} impulses {period} samples apart, recorded from sample {begin}")
    sched(client, begin, "/synth_new", "clock_take", RECORDER, 1, 0)
    for k in range(count):
        target = first + k * period
        clock.wait_for(target, LEAD_SECONDS)
        node = 4000 + k % 1000  # freed long before its id comes round
        # at the head, so it is before the recorder within the block
        sched(client, target, "/synth_new", "clock_mark", node, 0, 0)
        sched(client, target + 100, "/node_free", node)
        clock.anchor()
    clock.wait_for(first + count * period)
    client.send("/node_free", RECORDER)
    time.sleep(0.5)  # the recorder's thread closes the file
    print(f"  the clocks: {(clock.b / clock.rate - 1) * 1e6:+.1f} ppm over the last "
          f"{clock.anchors[-1][0] - clock.anchors[0][0]:.0f} s (minutes make it a measure)")

    found = analyze(path, clock.rate)
    expected = [first - begin + k * period for k in range(count)]
    exact = found == expected
    print("  every impulse is on its exact sample" if exact else
          f"  NOT where they were sent: {len(found)} found, {count} sent")
    return exact


def chunks(take: wave.Wave_read):
    """A file's first channel, in parts: an hour of it is never whole in memory."""
    kind = {2: "h", 4: "i"}.get(take.getsampwidth())
    if kind is None:
        sys.exit("only 16 and 32-bit integer WAVs are read")
    while raw := take.readframes(1 << 18):
        yield array(kind, raw)[::take.getnchannels()]


def analyze(path: Path, rate: float) -> list[int]:
    """Finds the impulses of a recording, and says how evenly they are spaced."""
    with wave.open(str(path), "rb") as take:
        recorded = take.getframerate()
        peak = max((max(abs(min(c)), abs(max(c))) for c in chunks(take)), default=0)
        take.rewind()
        # One edge for each: whatever rings after it is inside the quiet gap.
        gap = round(PERIOD_SECONDS * recorded / 2)
        found: list[int] = []
        at = 0
        for chunk in chunks(take):
            if peak and max(abs(min(chunk)), abs(max(chunk))) >= peak * 0.3:
                for i, x in enumerate(chunk, at):
                    if abs(x) >= peak * 0.3 and (not found or i - found[-1] >= gap):
                        found.append(i)
            at += len(chunk)
    print(f"  {path}: {at / recorded:.1f} s at {recorded} Hz, {len(found)} impulses")
    if len(found) > 1:
        gaps = [b - a for a, b in zip(found, found[1:])]
        mean = (found[-1] - found[0]) / len(gaps)
        wanted = round(PERIOD_SECONDS * rate) * recorded / rate
        print(f"  {min(gaps)} to {max(gaps)} samples apart, {mean:.3f} on average, "
              f"{(mean / wanted - 1) * 1e6:+.1f} ppm from {wanted:g}")
    return found


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--seconds", type=float, default=5.0, help="how long the impulses go on")
    parser.add_argument("--analyze", metavar="WAV", type=Path, help="only measure a recording")
    parser.add_argument("--rate", type=float, default=48_000.0,
                        help="the rate of the server that played it, for --analyze")
    args = parser.parse_args()
    if args.analyze:
        sys.exit(0 if len(analyze(args.analyze, args.rate)) > 1 else "no impulses in it")

    shared = Path("/dev/shm").is_dir()
    with tempfile.TemporaryDirectory(
            prefix="clausters-example-", dir="/dev/shm" if shared else None) as folder:
        segment = str(Path(folder) / "segment")
        flags = ("--shm", segment) if shared else ()
        with osc.booted("--no-persist", *flags) as client, \
                (contextlib.closing(ShmClient(segment)) if shared
                 else contextlib.nullcontext()) as memory:
            clock = model(client, memory)
            play(client, clock)
            exact = measure(client, clock, args.seconds)
    sys.exit(0 if exact else 1)


if __name__ == "__main__":
    main()
