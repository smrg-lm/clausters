"""What a graph reads from and writes to: buses, replies, disk, feedback.

The bus pair (`in_`/`out`, with their control-rate and replacing forms), the
side-effect UGens that emit an OSC reply or a console post instead of audio (a
def may hold only these and no `out` at all), streaming disk I/O, and the
`local_in`/`local_out` feedback pair.
"""

from ..expr import SynthExpr

from .graph import ChannelList, Ugen, _Node
from ._generated.io import *  # noqa: F403 -- the builders that mirror the wire


def _out_channels(kind, bus, signal, *between):
    """One writer per channel on consecutive buses (``bus``, ``bus+1``, ...) --
    the point where a channel list becomes buses. A constant ``bus`` is
    offset here; a control (or any single-channel node) takes the first
    channel itself and an ``Add`` of the offset for each one after, which the
    server reads as a bus it can still order the node by."""
    if isinstance(bus, bool) or not isinstance(bus, (int, float, _Node)):
        raise TypeError(
            f"a multichannel {kind} lays its channels on consecutive buses "
            f"from one bus -- a number or a single-channel node -- got {bus!r}"
        )
    sig = ChannelList(signal)
    if isinstance(bus, _Node):
        return ChannelList(
            [Ugen(kind, [bus if i == 0 else bus + float(i), *between, s])
             for i, s in enumerate(sig.items)]
        )
    return ChannelList(
        [Ugen(kind, [float(bus) + i, *between, s]) for i, s in enumerate(sig.items)]
    )


def out_ctl(bus, signal) -> SynthExpr:
    """Writes ``signal``'s latest per-block value to a **control** ``bus`` -- the
    write side of `in_ctl`, so a node reading that bus (via ``/node_map`` or
    `in_ctl`) tracks it. Passes ``signal`` through as its output. A channel
    list writes its channels to consecutive buses, from a number or from a
    control alike."""
    if isinstance(signal, (ChannelList, list, tuple)):
        return _out_channels("OutCtl", bus, signal)
    return Ugen("OutCtl", [bus, signal])


def out(bus, signal) -> SynthExpr:
    """Sums ``signal`` into the audio ``bus`` (output happens only here). A
    channel list writes its channels to consecutive buses: ``out(0,
    dup(sig))`` is a stereo output, and so is ``out(control("out", 0.0),
    dup(sig))``, which follows the control wherever a note sets it."""
    if isinstance(signal, (ChannelList, list, tuple)):
        return _out_channels("Out", bus, signal)
    return Ugen("Out", [bus, signal])


def offset_out(bus, signal) -> SynthExpr:
    """`out` under scsynth's name for a sample-accurate start: a synth starts
    at its bundle's sample here, so the two are one writer. A channel list
    writes consecutive buses."""
    if isinstance(signal, (ChannelList, list, tuple)):
        return _out_channels("OffsetOut", bus, signal)
    return Ugen("OffsetOut", [bus, signal])


def x_out(bus, xfade, signal) -> SynthExpr:
    """Crossfades ``signal`` into the audio ``bus``: ``bus + xfade (signal -
    bus)``, 1 replacing it and 0 leaving it. A channel list crossfades
    consecutive buses."""
    if isinstance(signal, (ChannelList, list, tuple)):
        return _out_channels("XOut", bus, signal, xfade)
    return Ugen("XOut", [bus, xfade, signal])


def shared_out(bus, signal) -> SynthExpr:
    """Writes a control bus, as `out_ctl` does: the server's control buses are
    the memory a client in another process maps, scsynth's shared controls.
    A channel list writes consecutive buses."""
    if isinstance(signal, (ChannelList, list, tuple)):
        return _out_channels("SharedOut", bus, signal)
    return Ugen("SharedOut", [bus, signal])


def replace_out(bus, signal) -> SynthExpr:
    """Overwrites the audio ``bus`` with ``signal`` instead of summing. A
    channel list overwrites consecutive buses, from a number or from a
    control alike."""
    if isinstance(signal, (ChannelList, list, tuple)):
        return _out_channels("ReplaceOut", bus, signal)
    return Ugen("ReplaceOut", [bus, signal])


# ---- side-effect UGens: reply / observe, no `out` required ----
# These emit OSC replies or console posts on a trigger instead of audio. A
# SynthDef may contain only these and no `out(...)` at all. Pass them as roots
# of the `SynthDef` (they have no consumer to reach them otherwise). A trigger
# fires on a crossing from ``<= 0`` up to ``> 0``.


def send_reply(trig, *values, cmd="/reply", reply_id=-1) -> Ugen:
    """On each trigger of ``trig``, sends the OSC message ``cmd nodeID reply_id
    value...`` to ``/server_notify`` clients (``cmd`` defaults to ``/reply``). ``values``
    is the arbitrary-arity payload. Output is silence; pass it as a `SynthDef`
    root."""
    return Ugen("SendReply", [trig, reply_id, *values], label=cmd)


def poll(trig, signal, trig_id=-1, *, label="poll") -> Ugen:
    """On each trigger of ``trig``, posts ``label: value`` (the ``signal``
    value) to the server console and, when ``trig_id >= 0``, also sends ``/node_trigger
    nodeID trig_id value``. ``signal`` passes through the output, so ``poll``
    can sit mid-chain.

    ``label`` is a **static** field and is keyword-only, so the positional
    parameters are the wire's three inputs in the wire's order."""
    return Ugen("Poll", [trig, signal, trig_id], label=label)

# ---- streaming disk I/O (self-contained: one I/O thread + ring each) ----


def disk_in(chan=0.0, *, path, loop=False, start=0) -> Ugen:
    """Streams a file from disk, one file frame per server sample (no
    resampling -- pitch follows the sample-rate ratio). Mono per UGen: ``chan``
    picks the channel, a stereo file is two `disk_in`\\ s. ``start`` is the
    frame of the file the stream begins at (its top by default), and ``loop``
    restarts at the file's top at the end of the stream. For a handful of
    streams, not per-voice (each spawns its own I/O thread).

    ``path``, ``loop`` and ``start`` are **static** fields and are
    keyword-only -- ``disk_in(path="take.wav")`` -- so the one positional
    parameter is the one input the wire has."""
    static = {"path": str(path), "loop": bool(loop)}
    if start:
        static["start"] = int(start)
    return Ugen("DiskIn", [chan], static=static)


def vdisk_in(chan=0.0, rate=1.0, *, path, loop=False, start=0) -> Ugen:
    """`disk_in` at a variable ``rate``: ``rate`` frames of the file a sample
    (0 holds it; none backwards), read with cubic interpolation. ``path``,
    ``loop`` and ``start`` are `disk_in`'s **static** fields, keyword-only."""
    static = {"path": str(path), "loop": bool(loop)}
    if start:
        static["start"] = int(start)
    return Ugen("VDiskIn", [chan, rate], static=static)


def disk_out(signal, *, path, format="int16") -> Ugen:
    """Streams ``signal``, or each of a list of them as a channel, to one sound
    file at ``path`` (``format`` is
    ``"int16"``, ``"int8"``, ``"int24"``, ``"int32"``, ``"float"`` or
    ``"double"``) and passes ``signal`` (the first of a list) through as
    its output: a WAV, closed as an RF64 if the take outgrew 4 GB, or a W64
    or an RF64 when the path ends in ``.w64`` or ``.rf64``.

    ``path`` and ``format`` are **static** fields and are keyword-only, so the
    one positional parameter is the one input the wire has.

    It delivers audio out of the graph, so it is a valid def root on its own:
    ``play(disk_out(sig, path=path))`` records **without sounding**. To record
    and hear the same take, route it yourself -- ``out(0, disk_out(sig,
    path=path))``, which is what the pass-through output is for."""
    signals = list(signal) if isinstance(signal, (list, tuple)) else [signal]
    return Ugen("DiskOut", signals, static={"path": str(path), "format": str(format)})




def send_peak_rms(*signals, reply_rate=20.0, peak_lag=3.0, cmd="/reply", reply_id=-1) -> Ugen:
    """``reply_rate`` times a second, sends ``cmd nodeID reply_id`` and each
    signal's peak and RMS over the interval -- the peak held and falling back
    by ``peak_lag`` seconds to -60 dB, a meter's ballistics. Up to eight
    signals. Output is silence; pass it as a `SynthDef` root."""
    return Ugen("SendPeakRMS", [reply_rate, peak_lag, reply_id, *signals], label=cmd)

#: What `lufs` reads, by name.
_LOUDNESS = {"momentary": 0.0, "short_term": 1.0, "integrated": 2.0, "range": 3.0}


def lufs(*channels, reading="momentary", reset=0.0, gate=1.0) -> Ugen:
    """The **loudness** of a signal of any width, as ITU-R BS.1770 and EBU
    R 128 define it: the K-weighted energy of ``channels``, given in the
    field's order (L, R, C, LFE, Ls, Rs for six) and weighted as that layout
    is, a surround at 1.41 and the LFE left out.

    ``reading`` is ``"momentary"`` (the last 400 ms), ``"short_term"`` (the
    last 3 s), ``"integrated"`` or ``"range"``, the last two over everything
    since ``reset`` last rose above zero. A stereo tone at -23 dBFS reads
    -23 LUFS. With ``gate`` at or under zero the meter takes nothing and every
    reading holds, so what is measured can be one part of what sounds.

    One number a block, in LUFS (the range in LU), a loudness floored at the
    absolute gate, -70 LUFS, so silence reads the floor. Hand it to a control
    bus and a ``meter`` widget at ``rate="control"`` with a plain scale in
    LUFS."""
    return Ugen("Lufs", [_LOUDNESS[reading], reset, gate, *channels])


from ._generated import io as _wire  # noqa: E402 -- its list, read below

#: **What this family names**: the builders written here, then the ones
#: generated from the server's catalog (`_generated`).
__all__ = [
    "out_ctl",
    "out",
    "offset_out",
    "x_out",
    "shared_out",
    "replace_out",
    "send_reply",
    "poll",
    "disk_in",
    "vdisk_in",
    "disk_out",
    "send_peak_rms",
    "lufs",
]
__all__ += _wire.__all__
