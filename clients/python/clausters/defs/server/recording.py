"""What the server sounds, recorded.

A recording is a **node**: a synth with a `clausters.defs.ugens.disk_out` in
it, which a thread of the server writes to a file while the audio goes on. Any
signal of a def is recorded that way. What is here makes that node for the
commonest signal, **everything the server plays**: its outputs, as they sound,
whoever makes the sound and wherever in the tree it is made.
"""

import threading
import time
from dataclasses import dataclass, field
from typing import TYPE_CHECKING, Any

from ... import _native
from ...errors import CommandError, ReplyTimeout
from ..node import AddAction, Group, Synth
from ..synthdef import SynthDef
from ..ugens import disk_out, in_previous

#: The def the node is made from, sent for each recording and freed behind it.
_RECORDER = "clausters_recorder"


@dataclass
class _Recorder:
    """A recording: the group it is paused by, its node, the file, whether the
    server said each is gone, and why the node was not made."""

    group: Group
    node: Synth
    path: str
    ended: threading.Event = field(default_factory=threading.Event)
    emptied: bool = False
    begun: bool = False
    refused: "str | None" = None

    def heard(self, addr: str, args) -> None:
        """A notice of the server's: of either node's end, or of a refusal."""
        named = int(args[0]) if addr == "/node_end" else int(args[2])
        if named == self.group.id:
            self.emptied = True
        elif named == self.node.id:
            if addr == "/fail":
                self.refused = str(args[1])
            self.ended.set()


class ServerRecording:
    """Recording what the server sounds; see `Server`."""

    #: What is being recorded, or is prepared to be.
    _recorder: "_Recorder | None" = None

    if TYPE_CHECKING:
        # What the `Server` this is a part of has, and these verbs use.
        interface: Any
        timeout: float
        def _sent(self, path: Any) -> str: ...
        def _shape(self) -> dict: ...
        def _hear(self) -> None: ...
        def free_def(self, *names: str) -> Any: ...
        def sync(self, timeout: "float | None" = None) -> int: ...

    def prepare_for_record(self, path=None, channels: "int | None" = None,
                           format: str = "float") -> str:
        """Makes the node that records what the server sounds, **paused**, and
        answers the path of its file: `record` then starts it at once, with no
        def to compile. The file is made as it starts.

        The node is at the head of the root group and reads each output as the
        block before left it, so it records everything that sounds there,
        whatever is added to the tree after it and wherever. **It follows no
        transport**: it records in real time, whether one rolls, stops or jumps.
        Arming a track is another thing, which is the multitrack's and records
        an input on its timeline.

        Args:
            path: the file, on the server's disk: a WAV, or a W64 or an RF64
                by its extension. One that is there is written over. ``None``
                names it by the local time, ``clausters-20270101-153012.wav``,
                in the current folder.
            channels: how many outputs, from the first; every one unless given.
            format: the samples' format, as `clausters.defs.ugens.disk_out`
                takes it. ``"float"`` keeps what goes over full scale.

        Raises `RuntimeError` where one is prepared or recording already, and
        on an offline score, which is rendered to a file as it is.
        """
        if getattr(self.interface, "time_mode", "unix") == "score":
            raise RuntimeError("an offline score is rendered to a file, not recorded: render()")
        if self._recorder is not None:
            raise RuntimeError(f"already recording into {self._recorder.path}: "
                               "stop_recording() first")
        if path is None:
            path = f"clausters-{_native.file_stamp()}.wav"
        path = self._sent(path)
        if channels is None:
            channels = self._shape()["outputs"]
        outputs = [in_previous(float(bus)) for bus in range(int(channels))]
        SynthDef(_RECORDER, disk_out(outputs, path=path, format=format)).send(self)
        # paused before the node is in it, so nothing is written until `record`
        group = Group("recorder", action=AddAction.HEAD, server=self)
        group.pause()
        node = Synth(_RECORDER, target=group, server=self)
        self.free_def(_RECORDER)
        self._recorder = _Recorder(group, node, path)
        return path

    def record(self, path=None, channels: "int | None" = None, format: str = "float") -> str:
        """Records everything the server sounds, from now until
        `stop_recording`, and answers the path of the file. It makes the node
        itself where `prepare_for_record`, whose arguments these are, did not,
        and goes on with the same file after `pause_recording`."""
        if self._recorder is None:
            self.prepare_for_record(path, channels, format)
        elif path is not None:
            raise RuntimeError(f"already recording into {self._recorder.path}: "
                               "stop_recording() first")
        self._recorder.begun = True
        self._recorder.group.resume()
        return self._recorder.path

    def pause_recording(self):
        """Leaves what sounds from here on out of the file, until `record`.
        Returns ``self``."""
        if self._recorder is not None:
            self._recorder.group.pause()
        return self

    def stop_recording(self, timeout: "float | None" = None) -> "str | None":
        """Ends the recording and answers the path of its file, closed and
        whole; ``None`` where there is none, or one was prepared and never
        begun, which leaves no file. What frees every node
        (`free_all`, `panic`) ends one too, and this then answers its path."""
        if self._recorder is None:
            return None
        recorder = self._recorder
        self._hear()
        # what frees every synth (`free_all`) leaves the group
        if not recorder.emptied:
            recorder.group.free()
        # the file is closed as the server lets go of the node
        until = time.monotonic() + (self.timeout if timeout is None else timeout)
        while not recorder.ended.wait(0.005):
            self._hear()
            if time.monotonic() > until:
                raise ReplyTimeout(f"the recording into {recorder.path} never ended")
        self._recorder = None
        if recorder.refused is not None:
            raise CommandError(f"nothing was recorded into {recorder.path}: {recorder.refused}")
        self.sync(timeout=timeout)
        return recorder.path if recorder.begun else None
