"""The OSC wire, through the shared core's codec.

Every byte of OSC this client sends or reads is written and read by the core
(`clausters_core::wire::osc`, reached through `clausters._native`): a message, a
bundle of packets, the one decoder every reader of the wire goes through, and
an OSC score file. What is left here is the language's half: which OSC type a
Python value is sent as, and the typed flat form the arguments cross the C
ABI in (the tags, one letter each, and the values packed little-endian at
their OSC widths), which one call of `struct` writes and reads. Every time
value goes through the core too: a bundle's timetag is packed there
(`clausters._native.unix_to_ntp` / ``ntp_timetag``, fraction *rounded*), so
identical instants produce identical bits in every client.

The higher-level destination abstraction (RT/NRT/MIDI interfaces, `NetAddr`)
sits on top of this in `base/_oscinterface.py`.
"""

import math
import struct
import time

from .. import _native


class Int64:
    """Marker for an OSC int64 (`h`) argument -- e.g. `/sched_at` sample targets."""

    def __init__(self, value: int):
        self.value = int(value)


class Float64:
    """Marker for an OSC float64 (`d`) argument: a number that must not be
    narrowed to a float, such as a frame of a take of hours."""

    def __init__(self, value: float):
        self.value = float(value)

    # it is the number it carries, to whoever reads the arguments back
    def __eq__(self, other):
        if isinstance(other, Float64):
            return self.value == other.value
        return self.value == other

    def __hash__(self):
        return hash(self.value)

    def __float__(self):
        return self.value

    def __repr__(self):
        return repr(self.value)


_INT32_MIN, _INT32_END = -(1 << 31), 1 << 31

#: The immediate timetag ``{0, 1}``, as its 64 bits.
_IMMEDIATE = 1


def message(addr: str, *args) -> bytes:
    """Encodes one OSC message. Supports int (`i`, or `h` past what an int32
    counts), `Int64` (`h`), float (`f`), `Float64` (`d`), str (`s`) and bytes
    (`b`) arguments, and an explicit ``[tag, value]`` pair of one of those tags
    where the value's own type would be read as another."""
    tags, layout, values = [], ["<"], []
    for a in args:
        if isinstance(a, (list, tuple)):
            a = _tagged(a)
        if isinstance(a, bool):
            raise TypeError("OSC has no bool tag here; use int")
        if isinstance(a, Int64):
            tags.append("h"); layout.append("q"); values.append(a.value)
        elif isinstance(a, Float64):
            tags.append("d"); layout.append("d"); values.append(a.value)
        # compared rather than `in range(...)`: a range answers an int subclass
        # (a window's handle) by walking every value before it
        elif isinstance(a, int) and not _INT32_MIN <= a < _INT32_END:
            # never wrapped and never refused: a frame of a take of hours
            tags.append("h"); layout.append("q"); values.append(a)
        elif isinstance(a, int):
            tags.append("i"); layout.append("i"); values.append(a)
        elif isinstance(a, float):
            tags.append("f"); layout.append("f"); values.append(a)
        elif isinstance(a, (str, bytes)):
            data = a.encode() if isinstance(a, str) else a
            tags.append("s" if isinstance(a, str) else "b")
            layout.append(f"I{len(data)}s"); values += [len(data), data]
        else:
            raise TypeError(f"unsupported OSC argument: {a!r}")
    packet = _native.osc_encode_message(
        addr.encode(), "".join(tags).encode(), struct.pack("".join(layout), *values))
    if packet is None:
        raise ValueError(f"the core could not encode a message to {addr!r}")
    return packet


_TAGS = {"i": int, "h": Int64, "f": float, "d": Float64, "s": str, "b": bytes}


def _tagged(pair):
    """The argument an explicit ``[tag, value]`` pair says."""
    tag, value = pair if len(pair) == 2 else (None, None)
    if not isinstance(tag, str) or tag not in _TAGS:
        raise TypeError(f"unsupported OSC argument: {pair!r}")
    return _TAGS[tag](value)


def _string(s: str) -> bytes:
    # An OSC string's bytes, for a test that writes a packet by hand: the
    # address of a message with no arguments, which ends in the four bytes of
    # its empty type tag string.
    return message(s)[:-4]


def _bundle(timetag: int, packets) -> bytes:
    bundle = _native.osc_encode_bundle(timetag, packets)
    if bundle is None:
        raise ValueError("the core could not frame the bundle")
    return bundle


def bundle(seconds_ahead: float, *packets: bytes) -> bytes:
    """An RT bundle timetagged `seconds_ahead` from now (wall clock)."""
    return bundle_at(time.time() + seconds_ahead, *packets)


def bundle_at(unix_seconds: float, *packets: bytes) -> bytes:
    """An RT bundle timetagged at an absolute Unix instant (wall clock)."""
    return _bundle(_native.unix_to_ntp(unix_seconds), packets)


def immediate_bundle(*packets: bytes) -> bytes:
    """A bundle with the immediate timetag ``{0, 1}`` -- used as the ``/sched_at``
    payload, where the server ignores the inner timetag and fires it at the
    scheduled sample."""
    return _bundle(_IMMEDIATE, packets)


def score_bundle(seconds: float, *packets: bytes) -> bytes:
    """A bundle for an NRT score: the timetag counts seconds from the start of
    the render, not wall-clock time."""
    return _bundle(_native.ntp_timetag(seconds), packets)


def score(*bundles: bytes) -> bytes:
    """Frames bundles into the binary NRT score (`[i32 len][packet]...`), in
    the order given: every bundle at one instant, which the core's stable
    order keeps as it is."""
    return timed_score((0.0, b) for b in bundles)


def timed_score(bundles) -> bytes:
    """Frames ``(seconds, bundle)`` pairs into the binary NRT score, in the
    order of their times; two at one instant keep the order they came in."""
    return _native.osc_score(bundles)


_U32 = struct.Struct("<I")
_HEAD = struct.Struct("<dI")
#: A fixed-width argument's packing in the flat form, and its width.
_FIXED = {t: (struct.Struct(f), struct.calcsize(f))
          for t, f in (("i", "<i"), ("h", "<q"), ("f", "<f"), ("d", "<d"), ("t", "<d"))}
#: The arguments that carry no bytes.
_EMPTY = {"N": None, "T": True, "F": False}


def _messages(answer: bytes) -> list:
    """The core's decoded packet, read out of the flat form."""
    (count,) = _U32.unpack_from(answer, 0)
    at, out = 4, []
    for _ in range(count):
        when, n = _HEAD.unpack_from(answer, at); at += _HEAD.size
        addr = answer[at:at + n].decode(); at += n
        (n,) = _U32.unpack_from(answer, at); at += 4
        tags = answer[at:at + n].decode(); at += n
        args = []
        for t in tags:
            fixed = _FIXED.get(t)
            if fixed is not None:
                args.append(fixed[0].unpack_from(answer, at)[0]); at += fixed[1]
            elif t in "sb":
                (n,) = _U32.unpack_from(answer, at); at += 4
                data = answer[at:at + n]; at += n
                args.append(data.decode() if t == "s" else data)
            else:
                args.append(_EMPTY[t])
        out.append((addr, args, None if math.isnan(when) else when))
    return out


def decode(packet: bytes) -> tuple[str, list]:
    """Decodes a single OSC message into ``(addr, args)``. Enough for the
    server's replies (`/done`, `/fail`, `/server_status.reply`, ...); a
    bundle is not a reply, and is refused.

    `T` and `F` are `True` and `False`, a timetag is Unix seconds; an array,
    and a type no reply here carries (`I`, `c`, `r`, `m`), is one `None`, as
    the web client reads them."""
    if packet[:8] == b"#bundle\x00":
        raise ValueError("a bundle is not one message")
    ((addr, args, _),) = decode_packet(packet)
    return addr, args


def decode_packet(packet: bytes, time=None) -> list:
    """Decodes an incoming OSC packet into a flat list of ``(addr, args,
    time)`` messages, unwrapping bundles recursively. A bundle's NTP timetag is
    decoded to Unix seconds and carried as each contained message's ``time``
    (``None`` for the immediate timetag ``{0,1}``); a bare message carries the
    ``time`` passed in. The single entry point for received packets -- the
    core's ``osc::decode_packet``, the one every reader of the wire goes
    through -- so the responder layer handles bundles transparently."""
    answer = _native.osc_decode_packet(packet)
    if answer is None:
        raise ValueError("not an OSC packet the core decodes")
    messages = _messages(answer)
    if packet[:8] != b"#bundle\x00":
        return [(addr, args, time) for addr, args, _ in messages]
    return messages
