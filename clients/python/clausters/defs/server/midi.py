"""What the server's MIDI plays, and what of it is recorded.

A **binding** is routing: a MIDI channel (or an MPE zone) writes its notes and
channel messages on an **event bus**, and whatever reads that bus plays them
-- a `clausters.defs.Voices` node, a plugin's node, or several. The binding is
the server's, not this handle's: the same binding hears the server's live
MIDI input (``--midi``) and the MIDI messages a transport's event lane plays
(`ServerTransport.lane_set`'s ``midi`` and ``ump`` lists), and a server with a
data directory keeps it across restarts. So a binding is made once, wherever
the notes come from, and `midi_query` reads back what a server already has.

`midi_ump` plays MIDI 2.0 packets now, as the live input plays its messages.
`midi_record` keeps what comes in while a transport rolls, bound or not, and
`midi_record_stop` writes it as a MIDI file.
"""

import json
from dataclasses import dataclass, field
from typing import TYPE_CHECKING, Any

from ...base import _osclib
from ...errors import CommandError
from ..node import ROOT_NODE_ID, AddAction, _target_id


@dataclass
class MidiBinding:
    """One binding, as `Server.midi_query` reads it back.

    ``kind`` is ``"channel"`` for a binding of one channel and ``"zone"`` for
    an MPE zone, whose ``channel`` is its master and whose ``members`` is how
    many member channels the device last said it has (0 for a channel).
    ``instrument`` is the def an instrument binding made its node of, empty
    for a channel routed to a bus. ``controls`` maps each selector that names
    a control -- ``note``, ``vel`` and ``gate``, then ``bend``, ``pressure``,
    ``poly``, ``timbre``, ``lift`` and ``ccN`` where mapped -- to the name it
    drives. ``timbre_cc`` is a zone's timbre controller, ``None`` on a
    channel. ``bus`` is the event bus the binding writes, and ``node`` the
    node an instrument binding made (``None`` for a routed one, and for a
    GraphDef's, whose notes are its voice slots)."""

    kind: str
    channel: int
    members: int
    instrument: str
    target: int
    action: int
    gate: bool
    controls: "dict[str, str]" = field(default_factory=dict)
    timbre_cc: "int | None" = None
    bus: "int | None" = None
    node: "int | None" = None

    def __str__(self) -> str:
        where = (f"zone on {self.channel} ({self.members} members)"
                 if self.kind == "zone" else f"channel {self.channel}")
        mapped = ", ".join(f"{k} -> {v}" for k, v in self.controls.items())
        what = self.instrument or f"bus {self.bus}"
        return f"{where}: {what} [{mapped}]"


def parse_midi_binding(args) -> "MidiBinding | None":
    """One ``/midi_query.reply``: ``kind channel members instrument target
    addAction gate``, then ``selector name`` pairs, a zone's ``timbreCc
    <int>``, the ``bus <int>`` it writes and an instrument binding's ``node
    <int>``. A ``"none"`` reply -- a channel asked for and bound to
    nothing -- is ``None``."""
    if str(args[0]) == "none":
        return None
    binding = MidiBinding(kind=str(args[0]), channel=int(args[1]), members=int(args[2]),
                          instrument=str(args[3]), target=int(args[4]),
                          action=int(args[5]), gate=bool(int(args[6])))
    i = 7
    while i + 1 < len(args):
        selector = str(args[i])
        if selector == "timbreCc":
            binding.timbre_cc = int(args[i + 1])
        elif selector == "bus":
            binding.bus = int(args[i + 1])
        elif selector == "node":
            binding.node = int(args[i + 1])
        else:
            binding.controls[selector] = str(args[i + 1])
        i += 2
    return binding


def _int32(word: int) -> int:
    """A packet's 32-bit word as the signed int32 OSC carries, the same bits."""
    word = int(word) & 0xFFFFFFFF
    return word - (1 << 32) if word >= 0x80000000 else word


class ServerMidi:
    """The MIDI half of `Server`; never instantiated on its own.

    The bindings are sent and not awaited, like `clausters.defs.node.Node.map`:
    the server takes them in order, so a lane set after a bind plays through
    it, and one it refuses -- an instrument it does not hold, a channel a zone
    covers -- answers ``/fail``."""

    if TYPE_CHECKING:
        # What the `Server` this is a part of has, and these verbs use.
        transport_id: int
        def send_msg(self, *args: Any, **kwargs: Any) -> Any: ...
        def request(self, *args: Any, **kwargs: Any) -> Any: ...
        def _sent(self, path: Any) -> str: ...
        def _request_batch(self, *args: Any, **kwargs: Any) -> Any: ...

    def midi_bind(self, channel: int, instrument: "str | int", target=ROOT_NODE_ID,
                  action: AddAction = AddAction.HEAD):
        """Route MIDI ``channel`` (``/midi_bind``), 0-255: 16 for each of the
        server's MIDI ports (`ServerOptions.midi`), the first's 0-15 and the
        second's 16-31, or for each group of a MIDI 2.0 packet.

        Given an event bus (an int), the channel writes there and makes
        nothing: whatever reads that bus plays it -- a `clausters.defs.Voices`
        node or a plugin's node whose ``notes`` names it, or several. Given a
        def's name, the binding makes the reader too, at ``target`` by
        ``action``, on an event bus of its own, and frees it with the binding:
        a ``Voices`` node of 16 voices of a SynthDef or a FaustDef (its voice
        map is the binding's `midi_map`), or a plugin's node. A GraphDef is the
        exception: each note is one more of its voice slots. The binding
        reaches both the live input and a transport lane's MIDI messages;
        binding a channel again replaces it. Returns ``self``."""
        if isinstance(instrument, int):
            self.send_msg("/midi_bind", int(channel), int(instrument))
        else:
            self.send_msg("/midi_bind", int(channel), str(instrument),
                          _target_id(target), int(action))
        return self

    def midi_bind_zone(self, master: int, members: int, instrument: "str | int",
                       target=ROOT_NODE_ID, action: AddAction = AddAction.HEAD):
        """Route an **MPE zone** (``/midi_bindZone``) as `midi_bind` routes a
        channel: the lower zone on master channel 0 (members ascending from 1)
        or the upper on 15 (descending from 14), ``members`` member channels,
        0 to wait for the device's own layout -- which wins when it arrives.
        Each note's own channel's bend, pressure and timbre are its own: a
        ``Voices`` node's voice starts with ``freq``, ``amp``, ``press`` (the
        pressure) and ``slide`` (the timbre) -- the built-in ``default``'s
        controls -- so a def with those controls plays all three with no
        `midi_map`. Refused when the zone would reach a channel `midi_bind`
        holds. Returns ``self``."""
        if isinstance(instrument, int):
            self.send_msg("/midi_bindZone", int(master), int(members), int(instrument))
        else:
            self.send_msg("/midi_bindZone", int(master), int(members), str(instrument),
                          _target_id(target), int(action))
        return self

    def midi_unbind(self, channel: int):
        """Remove ``channel``'s binding (``/midi_unbind``), freeing the node an
        instrument binding made; on a zone's master, the zone's binding.
        Returns ``self``."""
        self.send_msg("/midi_unbind", int(channel))
        return self

    def midi_map(self, channel: int, selector: str, name: str, cc: "int | None" = None):
        """Route one kind of message on an instrument binding's ``channel`` to
        the control ``name`` of the node it made (``/midi_map``) -- on a
        ``Voices`` node, an entry of its voice map (`clausters.defs.Voices.voice_map`).
        ``selector`` is ``"note"`` (the frequency control), ``"vel"`` (the
        amplitude), ``"gate"`` (the gate control), ``"bend"``, ``"pressure"``
        (channel aftertouch), ``"poly"`` (per-note aftertouch, to the note's
        voice), ``"lift"`` (note-off velocity) or ``"ccN"`` (control change
        ``N``); on a zone's master, ``"timbre"`` too, with ``cc`` the
        controller that carries it (74 unless given). A channel routed to a bus
        has nothing to map: map on the node that reads it. Returns
        ``self``."""
        args = [int(channel), str(selector), str(name)]
        if cc is not None:
            args.append(int(cc))
        self.send_msg("/midi_map", *args)
        return self

    def midi_ump(self, *words: int):
        """Play MIDI 2.0 packets now (``/midi_ump``), each int one 32-bit word
        of a Universal MIDI Packet, as the live input plays its messages: a
        note, controller, pressure, bend or program change through its
        channel's binding at its own resolution (a 16-bit velocity, 32-bit
        values), and a per-note bend or controller to the voice sounding on
        its channel and key. Any other packet plays nothing. Returns
        ``self``."""
        self.send_msg("/midi_ump", *[_int32(w) for w in words])
        return self

    def midi_record(self, recording: int, position: "int | None" = None, *,
                    transport: "int | None" = None,
                    timeout: "float | None" = None):
        """Record the MIDI that comes in while a transport rolls
        (``/midi_record``): the live input's messages and `midi_ump`'s, on
        every channel, bound to something or not. ``recording`` is a number of
        yours that names it until `midi_record_stop`; one under way raises.

        The time is the transport's, as it is for a `disk_out` in the group it
        governs: the time it spends stopped is left out and the passes of a
        loop follow one another, so notes and sound recorded together stay
        together. The file starts the first time the transport is at
        ``position``, in samples, or where it is now. ``transport`` is this
        handle's unless given. Returns ``self``."""
        args: "list[Any]" = [int(recording),
                             self.transport_id if transport is None else int(transport)]
        if position is not None:
            args.append(_osclib.Int64(int(position)))
        addr, rargs = self.request("/midi_record", *args, timeout=timeout,
                                   expect=("/done", "/fail"))
        if addr == "/fail":
            raise CommandError(f"/midi_record {recording} failed: {rargs}")
        return self

    def midi_record_stop(self, recording: int, path=None, *, tempo=None, late: int = 0,
                         timeout: "float | None" = None):
        """End a recording and write it to ``path`` as a Standard MIDI File
        (``/midi_recordStop``), or throw it away with none.

        ``tempo`` is what the file's beats are counted by from its start: a
        `clausters.TempoMap`, or beats a second. With none it is the
        transport's own (`transport_set`), or 120 a minute; it moves no
        message in time. ``late`` is how many samples earlier than it came each
        message is written: what the player was hearing was that late. A key
        still down is let go at the end of the file. The path is one of the
        server's disk, and a relative one is `Buffer.read`'s. Returns
        ``self``."""
        if tempo is None:
            tempo = ""
        elif isinstance(tempo, (int, float)):
            tempo = json.dumps([{"beats": 0.0, "tempo": float(tempo)}])
        else:
            tempo = tempo.dump()
        addr, rargs = self.request("/midi_recordStop", int(recording),
                                   "" if path is None else self._sent(path), tempo,
                                   _osclib.Int64(int(late)), timeout=timeout,
                                   expect=("/done", "/fail"))
        if addr == "/fail":
            raise CommandError(f"/midi_recordStop {recording} failed: {rargs}")
        return self

    def midi_query(self, *channels: int,
                   timeout: "float | None" = None) -> "dict[int, MidiBinding]":
        """The server's MIDI bindings (``/midi_query``), by channel: every one,
        or those of ``channels``, a channel bound to nothing left out. A zone
        is listed under its master. Blocking, RT only -- never call it from a
        routine."""
        rows = self._request_batch("/midi_query", *[int(c) for c in channels],
                                   reply="/midi_query.reply", timeout=timeout)
        out = {}
        for row in rows:
            binding = parse_midi_binding(row)
            if binding is not None:
                out[binding.channel] = binding
        return out
