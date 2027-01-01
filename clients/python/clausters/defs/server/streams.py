"""The subscriptions the server pushes without being asked again.

A stream is the network counterpart of reading the shared-memory segment: one
subscription per client, replaced on each call, cancelled by a period of zero.
The snapshots arrive on their own reply address, so they are received with an
`OscFunc` rather than returned from here -- what these calls block on is only
the ``/done`` ack.
"""

from typing import TYPE_CHECKING, Any

from ..bus import Bus


class ServerStreams:
    """The subscription half of `Server`; never instantiated on its own."""

    if TYPE_CHECKING:
        # What the `Server` this is a part of has, and these verbs use.
        def request(self, *args: Any, **kwargs: Any) -> Any: ...

    # ---- bus and tap subscriptions (one per client, over a set) ----

    def stream_buses(self, period_ms: int, *buses, timeout: "float | None" = None):
        """Subscribes this client to a periodic ``/bus_stream.reply`` snapshot of the
        given control buses (``/bus_stream``): the server sends one snapshot
        immediately and then one every ``period_ms`` (floor 10 ms; at most
        `ServerInfo.max_stream_buses` buses, which the server reports per
        carrier) with no further requests -- the network counterpart of reading
        the shared-memory segment, e.g. for meters over WebSocket. One
        subscription per client, replaced on each call; ``period_ms <= 0`` (or
        no buses) cancels it. Receive the snapshots with an `OscFunc` on
        ``/bus_stream.reply``. Blocks on the ``/done`` ack."""
        indices = [b.index if isinstance(b, Bus) else int(b) for b in buses]
        return self.request("/bus_stream", int(period_ms), *indices,
                            timeout=timeout, expect=("/done", "/fail"))

    def stream_levels(self, period_ms: int, *buses, timeout: "float | None" = None):
        """Subscribes this client to a periodic ``/bus_levelStream.reply`` snapshot
        of the **levels** of the given audio buses (``/bus_levelStream``): the
        peak the server publishes for each one every block, held with a decay,
        which is what a meter draws. It takes no tap, so any number of buses
        can be watched, up to `ServerInfo.max_stream_buses`. Everything else is
        as in `stream_buses`, and a client may have one subscription of each."""
        indices = [b.index if isinstance(b, Bus) else int(b) for b in buses]
        return self.request("/bus_levelStream", int(period_ms), *indices,
                            timeout=timeout, expect=("/done", "/fail"))

    def stream_buffers(self, period_ms: int, *buffers, bucket: int = 256,
                       timeout: "float | None" = None):
        """Subscribes this client to the **overview of the audio as it is
        written** (``/buffer_stream``): every ``period_ms`` (floor 10 ms) the
        server sends, per watched buffer whose write frontier moved, one
        ``/buffer_stream.reply bufnum startFrame bucket blob`` -- and nothing
        for one that did not, so a still buffer costs no traffic.

        The blob is **bucket-major, channel-minor**: for each bucket of
        ``bucket`` frames in order, for each channel, ``min``, ``max`` and
        **mean square** as raw little-endian ``float32``. That is the peak
        pyramid's own summary, so a client folds it into a picture without
        converting anything, and it is two orders of magnitude smaller than the
        audio it describes.

        What moves the frontier is a writing UGen (`RecordBuf`, `BufWr`): each
        publishes how far it has filled the buffer. A peer that can map the
        server's shared segment reads that number directly and needs no
        subscription; this is the same reading for whoever cannot.

        At most 32 buffers per subscription and 4096 buckets per report (the
        rest arrives in the next one); one subscription per client, replaced on
        each call; ``period_ms <= 0`` (or no buffers) cancels. A subscription
        watches what happens **next** -- it reports from the frontier as it
        stands now, not the overview of what is already there, which is a fetch
        (`get_range`). Receive the reports with an `OscFunc` on
        ``/buffer_stream.reply``. Blocks on the ``/done`` ack."""
        return self.request("/buffer_stream", int(period_ms), int(bucket),
                            *[b.bufnum if hasattr(b, "bufnum") else int(b) for b in buffers],
                            timeout=timeout, expect=("/done", "/fail"))

    def stream_taps(self, period_ms: int, frames: int, *buses, timeout: "float | None" = None):
        """Subscribes this client to a periodic ``/bus_tapStream.reply`` snapshot of the
        given audio **buses** (``/bus_tapStream``): every ``period_ms`` (floor
        10 ms) the server sends, per bus, its **newest** ``frames`` samples as
        ``/bus_tapStream.reply bus endPosition blob`` -- the bus, its stream position
        (total samples recorded) at the window's end, and the window as raw
        little-endian ``float32``. The network counterpart of reading the
        samples out of shared memory, e.g. for a browser oscilloscope or
        headless capture.

        The subscription **is** the watch: it starts recording each bus it
        lists and stops when it is replaced, cancelled or the connection dies,
        so a streaming client never calls `watch` itself. ``frames`` is clamped
        to 8192 and to half the server's ring; at most 8 buses per
        subscription; one subscription per client, replaced on each call;
        ``period_ms <= 0`` (or no buses) cancels. Receive the snapshots with an
        `OscFunc` on ``/bus_tapStream.reply``. Blocks on the ``/done`` ack."""
        return self.request("/bus_tapStream", int(period_ms), int(frames),
                            *[b.index if isinstance(b, Bus) else int(b) for b in buses],
                            timeout=timeout, expect=("/done", "/fail"))
