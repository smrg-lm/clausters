"""The **audio editor**: a sound file edited as a list of parts over immutable
files, by the application the GUI host holds.

The editor is one program, and it is not this one. The GUI host opens it on a
file (`clausters.gui.host.GuiHost.open_app`), in a window of the host's, on an
engine of the application's own: what a gesture does to the take, the renders
that make new samples, the history, the working folder and the playback all
run in the host's process. This object is its **handler**: every member below
is one call to the application (`clausters.gui.host.GuiHost.call_app`), and
what it answers is read from there each time rather than kept here.

What it opens is **a sound file**, read where it is; nothing it was handed is
written until it is saved. A cut takes a span out of the list, a paste puts
the copied spans in, and an edit that makes new samples (a pencil stroke, a
mix, a gain curve applied, a reverse) renders them into a file of the
application's working folder, which the list then names. Nothing a history
entry names is written again, so an undo is the list before.
"""

#: The containers a part of a list reads in place; a file of any other codec
#: is not opened yet.
_STREAMED = ("wav", "w64", "rf64")

#: Why a verb that acts on a file is refused by an editor with none open.
from .hosted import HostedEditor, _Held

_NO_FILE = "no file is open"


def _written(sample_format: "str | None", sample_rate: "int | None",
             dither: "str | None") -> dict:
    """What a file is asked to be written in, saying only what was given."""
    asked = {"format": sample_format, "sample_rate": sample_rate, "dither": dither}
    return {name: value for name, value in asked.items() if value is not None}


class AudioTransport:
    """**The audio editor's transport**, as a script plays it: the verbs and
    the span a server's `clausters.defs.Transport` has, in the take's
    seconds, each one a call to the application. The span is the band a drag
    sweeps and the loop switch is `L`, so a script and a hand read and write
    one state. It is the editor's own: another window's play never moves it.
    """

    def __init__(self, editor):
        self._editor = editor

    def _state(self) -> dict:
        return self._editor._query("transport")

    @property
    def playing(self) -> bool:
        """Whether the take is playing."""
        return bool(self._editor._do("playing"))

    def play(self, at: "float | None" = None) -> "AudioTransport":
        """Roll, from ``at`` seconds when given, else from the cursor."""
        self._editor._do("play", **({} if at is None else {"at": float(at)}))
        return self

    def pause(self) -> "AudioTransport":
        """Hold where it is; a `play` goes on from there."""
        self._editor._do("pause")
        return self

    def stop(self) -> "AudioTransport":
        """Stop, and bring the file shown into focus at its cursor."""
        self._editor._do("stop")
        return self

    def locate(self, at: float) -> "AudioTransport":
        """Move the cursor to ``at`` seconds."""
        self._editor._do("locate", at=float(at))
        return self

    @property
    def span(self):
        """The time range ``(start, end)`` in seconds, or ``None``."""
        span = self._state()["span"]
        return None if span is None else (float(span[0]), float(span[1]))

    @span.setter
    def span(self, span) -> None:
        self._editor._do("span", show=True, span=None if span is None
                         else [float(span[0]), float(span[1])])

    @property
    def looping(self) -> bool:
        """Whether the loop switch is on: over the span, or the whole take."""
        return bool(self._state()["looping"])

    def loop(self, start: "float | None" = None, end: "float | None" = None) -> "AudioTransport":
        """**Loop**: with ``start`` and ``end``, set the `span` to them first;
        then turn the loop on, over the span or the whole take."""
        if start is not None and end is not None:
            self.span = (start, end)
        self._editor._do("looping", on=True)
        return self

    def unloop(self) -> "AudioTransport":
        """Turn the loop off; the `span` stays."""
        self._editor._do("looping", on=False)
        return self

    def wait(self, timeout: "float | None" = None) -> bool:
        """Block until the take stops playing, or ``timeout`` seconds pass.
        Answers whether it stopped."""
        import time

        deadline = None if timeout is None else time.monotonic() + float(timeout)
        while self.playing:
            if deadline is not None and time.monotonic() >= deadline:
                return False
            time.sleep(0.05)
        return True


class AudioEditor(HostedEditor):
    """**The audio editor the GUI host holds, and this script its handler.**

    `clausters.gui.edit` over a `clausters.SoundFile` answers one, open. Each
    member is a call to the application in the host's process, answered by
    it: a member that edits returns once the edit is made, renders and all,
    and one that reads asks the application again each time.

    **What is marked** (`selected`, `select`, `unselect`) is the samples a
    drag over the take covers, as a `clausters.segments.Segment` over `file`
    (its ``start`` a frame and its ``duration`` seconds), or ``None``. What
    is marked and the transport's `span` are one range.

    **An editor with no file open** is the application on its own:
    ``AudioEditor()`` opens one, and closing its last file leaves it so. A
    verb that acts on a file raises `ValueError` until one is added
    (`new_file`, `open_file`).

    Args:
        file: the `clausters.SoundFile` to edit, read where it is; one with
            no path (`clausters.SoundFile.empty`) is silence of its shape,
            not written anywhere yet, whose first save asks where. ``None``
            opens the editor with no file.
        title: the window's title.
        layers: what the picture measures, innermost last; the application's
            own when not given.
        chrome: ``False`` opens the take alone, with none of the
            application's chrome around it, the keys kept.
    """

    _app = "audio"
    # the window alone writes the file, so its close asks
    _keeps = False

    def __init__(self, file=None, *, title: str = "Audio", layers=None,
                 chrome: bool = True):
        super().__init__(title=title, chrome=chrome)
        self._file = file
        self._layers = layers
        self._holders = _Held()

    # ---- the window ----

    def _held(self) -> _Held:
        # a sound file is read where it is, by this window alone
        return self._holders

    def _options(self, beside) -> dict:
        if self._file is not None and self._file.path is not None:
            return {"path": str(self._file.path)}
        return {}

    def open(self, host=None):
        """**Ask the host to open the editor**, on ``host`` or the ambient
        one, and answer its window. An editor already open answers the window
        it has."""
        opening = self.closed
        window = super().open(host)
        if opening:
            # silence not written anywhere yet: a new file of its shape
            if self._file is not None and self._file.path is None:
                self._new(self._file.channels, self._file.frames, self._file.sample_rate)
            if self._layers is not None:
                self.layers = self._layers
        return window

    # ---- the door ----

    def _call(self, verb: str, **args) -> dict:
        """One verb of the editor, answered at once; ``ValueError`` when it
        needs a file and none is open."""
        answer = super()._call(verb, **args)
        if answer.get("error") == _NO_FILE:
            raise ValueError(_NO_FILE)
        return answer

    def _version(self) -> int:
        return int(self._query("history").get("version", 0))

    # ---- the window's verbs ----

    def mix(self) -> bool:
        """Paste onto what is there, mixed with it: the window's ``mix`` (`verb`)."""
        return self.verb("mix")

    def gain(self, db: float) -> bool:
        """**Raise the selection by ``db`` decibels**, or lower it with a
        negative one, rendered into a file the list then names: the window's
        ``gain``, which asks how much. The samples are 32-bit float, so what
        goes past full scale is kept until a save in integers cuts it. Raises
        `ValueError` with nothing selected; answers whether the take changed."""
        return self._edit("gain", db=float(db))

    def normalize(self, target: float = 0.0) -> bool:
        """**Move the selection's level so its loudest sample is at
        ``target``** dB, full scale by default: the window's ``normalize``,
        which asks where. Every channel edited moves by the same gain, the one
        its loudest sample needs. Raises `ValueError` with nothing selected;
        answers whether the take changed, which a silent selection does not."""
        return self._edit("normalize", db=float(target))

    def reverse(self) -> bool:
        """Play the selection backwards, rendered into a file the list then
        names: the window's ``reverse`` (`verb`). Refused with nothing
        selected."""
        return self.verb("reverse")

    def swap_channels(self) -> bool:
        """**Swap the left and the right of a stereo take**, all of it: the
        window's ``swap_channels``. Nothing is rendered, and an undo swaps
        them back. Raises `ValueError` for a take of any other width, whose
        channels `channel_matrix` orders; answers whether the take changed."""
        return self._edit("swap_channels")

    def to_mono(self) -> bool:
        """**Make the take mono**, the average of its channels, so it never
        clips: the window's ``to_mono``. It is of the whole take, whatever is
        selected. Raises `ValueError` for a take that is mono already; answers
        whether the take changed."""
        return self._edit("to_mono")

    def channel_matrix(self, matrix) -> bool:
        """**Make each channel of the take of the ones it has**: another
        order, fewer channels or more, up to 32. ``matrix`` says, for each
        channel of the result, which one of the take it is (``[1, 0]`` swaps a
        stereo one, ``-1`` is silence), or a row of gains over the take's
        channels (``[[0.5, 0.5]]`` is their average). An order is not
        rendered; gains are. The window's ``channel_matrix`` asks for it with
        a grid of ticks. Raises `ValueError` for a matrix that reads a channel
        the take does not have; answers whether the take changed."""
        rows = [[float(gain) for gain in row] if isinstance(row, (list, tuple)) else int(row)
                for row in matrix]
        return self._edit("channel_matrix", matrix=rows)

    def resample(self, rate: int) -> bool:
        """**Take the whole take to another sample rate**, in whole hertz: the
        same sound, as long, with what the new rate cannot hold taken out
        rather than folded back. The cursor, the selection and the markers
        stay at their instants, and a save writes the rate it is at. The
        window's ``resample``, which asks for the rate. Raises `ValueError`
        for no rate; answers whether the take changed."""
        return self._edit("resample", rate=float(rate))

    def convert_bit_depth(self, sample_format: str, *, dither: "str | None" = None) -> bool:
        """**Take the whole take's samples to another bit depth**, one of
        `save`'s, and make it the one a save writes: the window's
        ``convert_bit_depth``. An integer depth is heard as it will be in the
        file; a float one keeps every sample, since the take is held in 32-bit
        float.

        ``dither`` is what 16 and 8 bits are rounded with: ``None``, each
        sample to its nearest step; ``"triangular"``, a noise that leaves no
        distortion; ``"shaped"``, the same noise moved to where the ear hears
        least. Raises `ValueError` for a dither with any other depth, which
        takes none; answers whether the take changed."""
        return self._edit("convert_bit_depth", format=str(sample_format), dither=dither)

    # ---- the history: the order of the file in focus ----

    def undo(self) -> bool:
        """Step the file in focus back one edit. Answers whether anything was
        undone."""
        return self.can_undo and self._step("undo")

    def redo(self) -> bool:
        """Step the file in focus forward again. Answers whether anything was
        redone."""
        return self.can_redo and self._step("redo")

    def go_to_state(self, state: int) -> bool:
        """**Go to a state of the history of the file in focus**, in one step: the one after
        ``state`` of its entries (`history_entries`), ``0`` the one before them
        all. However many entries are between, what is drawn and what sounds
        change once. Whether anything moved."""
        history = self._query("history")
        if min(int(state), len(history["entries"])) == history["state"]:
            return False
        return self._step(f"go_to_state:{int(state)}")

    def _step(self, direction: str) -> bool:
        args = [int(self._opened()), 0, self._version(), direction]
        self._do("event", addr="/gui_event", args=args)
        return True

    # ---- the transport, and what is marked ----

    @property
    def transport(self) -> AudioTransport:
        """**The take's transport**: ``play``, ``pause``, ``stop``,
        ``locate``, ``loop``, ``wait`` and ``span``, in the take's seconds."""
        return AudioTransport(self)

    @property
    def sample_rate(self) -> float:
        """The rate of the file in focus, in hertz."""
        return float(self._call("binding").get("rate") or 0.0)

    @property
    def cursor(self) -> "float | None":
        """Where the cursor of the file in focus is, in seconds, or ``None``
        with no file open."""
        binding = self._call("binding")
        if binding.get("cursor") is None or not binding.get("rate"):
            return None
        return float(binding["cursor"]) / float(binding["rate"])

    @property
    def selected(self):
        """What is marked: a `clausters.segments.Segment` over `file`, or
        ``None``."""
        from ...segments import Segment

        span = self.transport.span
        if span is None:
            return None
        return Segment(self.file, round(span[0] * self.sample_rate), span[1] - span[0])

    def select(self, marked) -> None:
        """Mark ``marked``, a `clausters.segments.Segment` (its ``start`` a
        frame, its ``duration`` seconds); ``None`` marks nothing."""
        if marked is None:
            self.unselect()
            return
        start = float(marked.start) / self.sample_rate
        self.transport.span = (start, start + float(marked.duration))

    def unselect(self) -> None:
        """Mark nothing."""
        self.transport.span = None

    # ---- the files ----

    @property
    def file(self):
        """**The `clausters.SoundFile` the take is**, at its length now: the
        file it was opened from or last saved to, one with no path when it has
        not been written yet, and ``None`` with no file open."""
        from ...soundfile import SoundFile

        answer = self._call("file")
        path = answer.get("path")
        frames, channels = int(answer.get("frames", 0)), int(answer.get("channels", 1))
        rate = float(answer.get("rate") or 0.0)
        if path is None:
            return SoundFile(None, frames, channels, rate) if answer.get("untitled") else None
        return SoundFile(path, frames, channels, rate, answer.get("codec"),
                         answer.get("sample_format"))

    @property
    def files(self) -> tuple:
        """The open `clausters.SoundFile`s, in list order."""
        from ...soundfile import SoundFile

        return tuple(
            SoundFile(f["path"], int(f["frames"]), int(f["channels"]), float(f["rate"]),
                      f["codec"], f["sample_format"])
            if f["path"] is not None or f["untitled"] else None
            for row in self._call("files")["files"] for f in [row["file"]])

    @property
    def parts(self) -> list:
        """What the take is made of now: one ``dict`` per span of a file, in
        reading order -- its ``path``, the ``start`` and the ``frames`` of it
        read, and its fades and shape."""
        return list(self._call("segments").get("parts") or ())

    @property
    def dirty(self) -> bool:
        """**Whether the file in focus has edits its file does not hold.** A
        save that has not completed leaves it dirty; an undo back to what was
        written leaves it clean."""
        return bool(self._call("binding").get("dirty"))

    def save(self, path: "str | None" = None, *, sample_format: "str | None" = None,
             sample_rate: "int | None" = None, dither: "str | None" = None) -> str:
        """**Write the take as the edits have left it**: over the file it was
        opened from, or, given a ``path``, there, which a later `save` then
        writes over. Ctrl+S in the window is the same save. ``sample_format``
        is ``"float"``, ``"double"``, ``"int32"``, ``"int24"``, ``"int16"``
        or ``"int8"``; with none, the depth the take was converted to
        (`convert_bit_depth`), or ``"float"``. ``sample_rate`` is the file's,
        the take's when none is given, and ``dither`` what 16 and 8 bits are
        rounded with (`convert_bit_depth`): both are of the file, and the take
        stays as it is. Answers the path written, once the file is whole.
        With no ``path``, a file another program changed since it was read,
        or one holding more than this writes, is not written over: the save
        raises an error that says why, and naming the path, this one
        included, writes it.

        Raises:
            ValueError: the format is not one of those, or it takes no
                dither.
        """
        request = _written(sample_format, sample_rate, dither)
        if path is not None:
            request["path"] = self._sent(path)
        return str(self._do("save", request=request)["destination"]["path"])

    def read(self, path: "str | None" = None, *, sample_format: str = "float",
             sample_rate: "int | None" = None, dither: "str | None" = None):
        """**What the file in focus holds now, whole, and its version**:
        ``(sound_file, version)``, the take as the edits have left it written
        to a sound file, the document left as it was -- its file, its dirty
        mark and its history. Samples cross by disk, never by the wire:
        the file is what a buffer reads (`clausters.Buffer.read`).

        Written at ``path``, a file the take does not read, or, with none,
        in the host's folder for reads, which lasts as long as the host does
        (name a ``path`` to keep it). ``sample_format``, ``sample_rate`` and
        ``dither`` are `save`'s. What every application's editor answers (`HostedEditor.read`).

        Raises:
            ValueError: the format is not one of `save`'s, or ``path`` is a
                file the take reads.
        """
        from ...soundfile import SoundFile

        request = _written(sample_format, sample_rate, dither)
        if path is not None:
            request["path"] = self._sent(path)
        wrote = self._do("write", request=request)["destination"]
        held = SoundFile(str(wrote["path"]), int(wrote["frames"]), int(wrote["channels"]),
                         float(wrote["rate"]), None, str(sample_format))
        return held, int(wrote["version"])

    def new_file(self, channels: int, rate: float) -> None:
        """Add and focus a new file of ``channels`` at ``rate``, as File ->
        New... does: it has no samples until an edit puts them there, and is
        made and saved in 32-bit float."""
        self._new(channels, 0, rate)

    def _new(self, channels: int, frames: int, rate: float) -> None:
        """A file not written yet, of ``frames`` of silence."""
        self._do("newFile", shape={"channels": int(channels), "frames": int(frames),
                                   "rate": float(rate)})

    def open_file(self, paths) -> None:
        """Open a path or a list of paths in this editor, focusing the last.

        A file a window of the host already holds is not read again: in this
        editor it is focused, and in another window that window comes forward
        with it in focus.
        """
        self._do("openFile", paths=[self._sent(p) for p in paths]
                 if isinstance(paths, (list, tuple)) else self._sent(paths))

    def focus_file(self, index: int) -> None:
        """Focus the file at zero-based ``index``, with its cursor and selection."""
        self._do("verb", call={"verb": "focus_file", "index": int(index)})

    def close_file(self, index=None) -> None:
        """Close the file in focus, the file at zero-based ``index``, or
        each of several: ``close_file([0, 2])``."""
        if index is not None:
            several = isinstance(index, (list, tuple, range))
            index = [int(i) for i in index] if several else int(index)
        self._do("verb", call={"verb": "close_file",
                               **({} if index is None else {"index": index})})

    def close_unchanged_files(self) -> None:
        """**Close every open file with nothing to save**, but the one playing:
        the files with changes stay."""
        self._verb_with("close_unchanged_files", {})

    # ---- the inspector ----

    def file_info(self) -> dict:
        """**What the inspector under the file list shows of the file in
        focus**: ``name``, ``path`` (the file it was opened from, the
        compressed one a take was decoded from; ``None`` for one never
        written), ``container`` (``"WAV"``, ``"MP3"``...), ``sample_format``,
        ``rate``, ``channels``, ``frames``, ``seconds``, ``size`` (bytes on
        disk; ``missing`` when the file is not there), ``tags`` (the file's own
        fields, ``[name, value]`` pairs) and ``statistics``: what `analyze`
        measured, while the take is as it was measured, else ``None``.
        ``{"empty": True}`` with no file open."""
        return dict(self._call("file_info"))

    def analyze(self) -> dict:
        """**The statistics of the take as it is now**, measured -- what
        Process > Analyze statistics and the inspector's button measure:
        ``frames``, ``rate``, ``channels`` (per channel ``min``, ``max``,
        ``peak``, ``true_peak``, ``dc_offset`` and ``rms``, linear) and
        ``loudness`` (``integrated`` in LUFS, ``range`` in LU,
        ``momentary_max`` and ``short_term_max``). The document is left as
        it was: a measure is no edit. Answers them, and the inspector shows
        them."""
        return dict(self._do("analyze")["destination"]["statistics"])

    # ---- the spectrogram's settings ----

    @property
    def spectrogram(self) -> dict:
        """**How the spectrogram analyzes and draws the take**: ``window``
        (frames: 256, 512, 1024, 2048 or 4096), ``shape`` (the window's:
        ``"hann"``, ``"hamming"``, ``"blackman"``, ``"sine"``, ``"welch"`` or
        ``"rectangular"``), ``overlap`` (0, windows end to end, then 0.5,
        0.75, 0.875 or 0.9375, each halving the hop), ``scale``
        (``"linear"``, ``"log"``, ``"mel"``, ``"bark"`` or ``"note"``),
        ``tuning`` (the A4 of a note axis, in hertz), ``colormap``
        (``"viridis"``, ``"magma"`` or ``"gray"``), ``range`` (the decibels
        the colours span, 20 to 120), ``gain`` (how far their top is below
        full scale, 0 to 60 dB), ``interpolate`` (drawn smooth rather than in
        blocks of measured magnitudes) and ``normalize`` (each frequency band
        at its own scale). The window's, whichever file is in focus; a view
        state, outside the history."""
        return dict(self._call("spectrogram")["spectrogram"])

    def set_spectrogram(self, **settings) -> None:
        """Change the settings named (`spectrogram`), the others kept.
        ``ValueError`` names a value none of them takes, and then nothing
        changes."""
        result = self._view("set_spectrogram", **settings)
        reason = (result or {}).get("reason") if isinstance(result, dict) else None
        if reason:
            raise ValueError(reason)

    # ---- how the take is listened to ----

    @property
    def listening(self) -> dict:
        """**How the take is listened to**: ``gain`` (the factor it is heard
        at, ``0`` for silence, ``1`` as it is, up to 6 dB over it) and
        ``speed`` (times as fast as it was recorded, 0.25 to 4, at the same
        pitch). For the ear alone: the meter, a measure, a save and a render
        read the take as it is. A view state, outside the history, for
        whatever file is in focus."""
        return dict(self._call("listening")["listening"])

    def set_listening(self, **settings) -> None:
        """Change the settings named (`listening`), the other kept; what plays
        goes on from where it is. ``ValueError`` names a value outside its
        range, and then nothing changes."""
        self._channels("set_listening", **settings)

    # ---- a region of the spectrum ----

    @property
    def spectral(self) -> dict:
        """**The tool over the spectrogram and how a region of it is edited**:
        ``tool`` (what a drag over the spectrogram is: ``"time"``, ``"box"``,
        ``"lasso"`` or ``"brush"``), ``paint`` (what the brush does to what it
        passes over: ``"attenuate"``, ``"boost"``, ``"erase"`` or ``"fill"``),
        ``brush`` (its width, 2 to 200 pixels), ``db`` (how much an
        attenuation takes and a boost adds, 0 to 60) and ``window`` (the
        analysis an edit is made over, 256 to 16384 frames, or 0 for the
        spectrogram's own). A view state, outside the history."""
        return dict(self._call("spectral")["spectral"])

    def set_spectral(self, **settings) -> None:
        """Change the settings named (`spectral`), the others kept. The verbs
        ``brush_smaller`` and ``brush_larger`` step its width. A tool
        over the spectrogram shows one where the window has none.
        ``ValueError`` names a value none of them takes, and then nothing
        changes."""
        self._channels("set_spectral", **settings)

    @property
    def region(self) -> "dict | None":
        """**The region of the spectrum selected**, or ``None``: ``start`` and
        ``end`` in seconds, ``low`` and ``high`` in hertz, and ``mask``, the
        shape a lasso drew inside them as rows of cells from ``low`` up, or
        ``None`` for the whole of it. ``statistics`` is what `measure_region`
        answers, ``None`` until the region was rendered alone: measured, heard
        (`hear_region`) or copied."""
        said = self._call("region")["region"]
        return None if said is None else dict(said)

    def select_region(self, start: float, end: float, low: float = 0.0,
                      high: "float | None" = None, mask=None) -> None:
        """Select the band from ``low`` to ``high`` hertz (the top of the
        spectrum without ``high``) from ``start`` to ``end`` seconds, as a box
        swept over the spectrogram does. ``mask`` is a shape inside it: rows
        of cells, true or false, from ``low`` up, each from ``start`` on."""
        rows = None if mask is None else [[bool(cell) for cell in row] for row in mask]
        self._channels("select_region", start=float(start), end=float(end), low=float(low),
                       high=None if high is None else float(high), mask=rows)

    def spectral_attenuate(self, db: "float | None" = None,
                           window: "int | None" = None) -> bool:
        """Make the region selected ``db`` decibels quieter, as one undoable
        edit; ``db`` and ``window`` are those of `spectral` where they are not
        given. A stretch of time selected with no band is its whole spectrum.
        Answers whether the take changed."""
        return self._edit("spectral_attenuate", db=db, window=window)

    def spectral_boost(self, db: "float | None" = None, window: "int | None" = None) -> bool:
        """Make the region selected ``db`` decibels louder, as
        `spectral_attenuate` makes it quieter."""
        return self._edit("spectral_boost", db=db, window=window)

    def spectral_erase(self, window: "int | None" = None) -> bool:
        """Take the region selected out of the sound, what is around it kept:
        what Delete does over a region."""
        return self._edit("spectral_erase", window=window)

    def spectral_fill(self, window: "int | None" = None) -> bool:
        """Put in the region selected what the sound around it goes on as: a
        click, a cough or a dropout gone. A stretch longer than the window
        reaches is refused with a ``ValueError`` that says how long one may
        be."""
        return self._edit("spectral_fill", window=window)

    @property
    def hearing_region(self) -> bool:
        """Whether the region selected is heard alone as the take plays."""
        return bool(self._call("hearing_region")["on"])

    def hear_region(self, on: "bool | None" = None) -> None:
        """**Hear the region selected alone** as the take plays, the rest of
        it silent, or the take as it is; the other way with no argument. While
        it is on, every region selected is rendered alone as it is selected,
        and this returns once the one selected now is. The document is left as
        it was. Raises `ValueError` with no region selected."""
        self._channels("hear_region", on=on)

    def measure_region(self) -> dict:
        """**What the region selected measures alone**, the rest of the sound
        taken away: ``channels``, one a channel an edit acts on, each with
        its ``channel``, its ``peak`` and its ``rms``, both linear, and its
        ``energy``, the integral of its square in seconds (``10 * log10`` of
        it is decibels), all over the region's own time. The document is left as it
        was: a measure is no edit. Raises `ValueError` with no region
        selected."""
        return dict(self._do("measureRegion")["destination"]["statistics"])

    def retry_pending(self) -> None:
        """Retry failed repairs of this editor's files without repeating edits.

        Call after resolving the I/O failure. Raises
        `clausters.errors.CommandError` if repair fails again. Does nothing if
        none remain."""
        self._do("retry")

    # ---- what the picture shows ----

    @property
    def layers(self) -> tuple:
        """Visual layers, back to front: names or objects with `draw`,
        `visible`, `solo`, `alpha` and `y`. Two different domains cannot share
        the vertical axis; use `y="box"` for the overlaid amplitude layer."""
        return tuple(self._call("binding").get("layers") or ())

    @layers.setter
    def layers(self, stack) -> None:
        self._view("layers", stack=stack if isinstance(stack, str) else list(stack))

    def _view(self, verb: str, **args):
        return self._do("verb", call={"verb": verb, "version": self._version(), **args})

    @property
    def layer(self) -> str:
        """The active edit body, separate from the take's visual layers."""
        return self._call("layer")["layer"]

    @layer.setter
    def layer(self, name: str) -> None:
        self._view("layer", name=name)

    def show_layer(self, name: str) -> None:
        """Show a visual layer, appending it if absent."""
        self._view("show_layer", name=name)

    def hide_layer(self, name: str) -> None:
        """Hide a visual layer, keeping its place and settings."""
        self._view("hide_layer", name=name)

    def solo_layer(self, name: str) -> None:
        """Toggle a layer's solo; only visible soloed layers are drawn."""
        self._view("solo_layer", name=name)

    def layer_alpha(self, name: str, alpha: float) -> None:
        """Set a layer's opacity between zero and one."""
        self._view("layer_alpha", name=name, alpha=alpha)

    def view_wave(self) -> None:
        """Show the peak and RMS waveform in the take's lane."""
        self._view("view_wave")

    def view_spectrogram(self) -> None:
        """Show the spectrogram in the take's lane."""
        self._view("view_spectrogram")

    def view_both(self) -> None:
        """Show both, stacked: the waveform in the take's lane and the
        spectrogram in a lane under it, on one time axis."""
        self._view("view_both")

    def next_view(self) -> None:
        """Show the next of the three views, round them: the waveform, the
        spectrogram, both. The toolbar's button, whose icon is the one shown."""
        self._view("next_view")

    def view_rms(self, on: "bool | None" = None) -> None:
        """Draw the RMS level inside the waveform's peaks, or not; the other
        way with ``on`` left out. Kept for the waveform's next view while
        only the spectrogram shows."""
        self._view("view_rms", **({} if on is None else {"on": bool(on)}))

    @property
    def ruler(self) -> str:
        """**What the window's time ruler counts in**: ``"beats"`` (bars and
        beats, through the tempo map), ``"time"`` (minutes and seconds),
        ``"samples"``, or a timecode at a standard frame rate,
        ``"timecode_"`` and its rate (``"timecode_25"``,
        ``"timecode_29_97_drop"``; `clausters.timecode` writes one) -- the
        View menu's Ruler, the window's own and no edit. A take's ruler is under it, seconds until another
        is chosen; a take has no tempo, so ``"beats"`` is refused with why."""
        return self._ruler()

    @ruler.setter
    def ruler(self, unit: str) -> None:
        self._set_ruler(unit)

    @property
    def amplitude_ruler(self) -> str:
        """**What the value ruler beside a waveform counts in**: ``"norm"``
        (a fraction of full scale, until another is chosen), ``"percent"``,
        ``"db"`` (decibels below full scale) or ``"bits"`` (sample values, at
        the file's bit depth) -- the View menu's Amplitude ruler and the
        ruler's own menu, the window's own and no edit. What it counts beside
        a spectrogram is the ``scale`` of `set_spectrogram`."""
        return self._chosen("amplitude_")

    @amplitude_ruler.setter
    def amplitude_ruler(self, unit: str) -> None:
        self._choose("amplitude_", unit)

    @property
    def folded(self) -> list:
        """The channels drawn folded, in order. A view state, outside the
        history."""
        return list(self._call("folded")["folded"])

    def fold_channel(self, channel: int) -> None:
        """Fold channel ``channel`` (from 0) to a strip, or unfold it."""
        self._channels("fold_channel", channel=int(channel))

    def solo_channel(self, channel: int) -> None:
        """Show channel ``channel`` alone: every other channel folded."""
        self._channels("solo_channel", channel=int(channel))

    def show_all_channels(self) -> None:
        """Unfold every channel."""
        self._channels("show_all_channels")

    @property
    def edited_channels(self) -> list:
        """**The channels an edit acts on**, in order: every one of them until
        some are chosen (`edit_channels`), by the Edit menu's Edit channel or
        by a click on a channel's ruler. A view state, outside the history."""
        return list(self._call("edited_channels")["channels"])

    def edit_channels(self, channels=None) -> None:
        """Choose the channels an edit acts on, indices from 0; every one
        without ``channels``. What is copied is as wide as they are; a cut or
        a delete leaves silence in them, and a paste goes over what they
        hold, so the take keeps its length and the others are untouched."""
        chosen = [] if channels is None else [int(c) for c in channels]
        self._channels("edit_channels", channels=chosen)

    def _channels(self, verb: str, **args) -> None:
        result = self._view(verb, **args)
        reason = (result or {}).get("reason") if isinstance(result, dict) else None
        if reason:
            raise ValueError(reason)

    # ---- the markers ----

    @property
    def markers(self) -> list:
        """**The instants the take names**: ``(seconds, name, color)``
        triples in the order of their times, ``name`` ``None`` for one with
        none and ``color`` (``"#rrggbb"``) ``None`` for one its place on the
        ruler colours. They are the ones its time ruler shows, which a hand
        puts down with Ctrl+click there and edits with a double click on one,
        and a save writes into its file as cue points, which keep no colour.
        A cut takes the ones inside it and pulls the rest in; a paste pushes
        them out."""
        return [(float(at), name, color)
                for at, name, color in self._call("markers")["markers"]]

    def set_markers(self, markers) -> bool:
        """Set the take's markers, ``(seconds, name, color)`` triples or
        ``(seconds, name)`` pairs in any order, as one undoable edit. Answers
        whether they changed."""
        said = [[float(m[0]), None if m[1] is None else str(m[1]),
                 None if len(m) < 3 or m[2] is None else str(m[2])] for m in markers]
        return self._edit("setmarkers", markers=said)

    # ---- the gain envelope ----

    @property
    def envelope(self) -> list:
        """Gain envelope as time/value/shape/curve quads, with time in
        seconds. One is unity. Editing the curve is non-destructive;
        `apply_envelope` renders it into a new take, and while its panel is
        shown it is heard as the take plays (`hear_process`)."""
        return list(self._call("envelope")["points"])

    def set_envelope(self, points) -> bool:
        """Set gain quads as one undoable edit. Times never decrease; two points
        at one time are a jump."""
        return self._edit("setautomation", points=[float(p) for p in points])

    def show_envelope(self) -> None:
        """Show and select the gain curve over the take, and its panel
        beside it, as the process in hand (`in_hand`); `verb("envelope")`
        puts both away."""
        self._view("show_envelope")

    def apply_envelope(self) -> bool:
        """Render gain into a new take and reset the curve to unity, in one
        undo step."""
        return self._edit("apply_envelope")

    def process(self, processes=None) -> bool:
        """**``processes`` rendered over the selection**, refused with nothing
        selected (`select_all`), into a file the list then names: a list of
        effects (`clausters.document.Effect`, or def names), rendered offline
        as a multitrack's region renders its processes. The list becomes the
        one the processes' panel shows; with none, the panel's list is
        rendered. One undo step. Raises `ValueError` naming a def the engine
        does not hold."""
        if processes is None:
            return self._edit("process")
        from ...document import Effect
        from ...document._multitrack import _chain

        listed = [p if isinstance(p, Effect) else Effect(def_name=str(p)) for p in processes]
        return self._edit("process", processes=_chain(listed))

    # ---- the process in hand ----

    @property
    def in_hand(self) -> "str | None":
        """**The process in hand**, by its panel's name: ``"gain_envelope"``
        or ``"processes"``, whichever is shown, or ``None``. One is in hand at
        a time: showing one's panel puts the other's away."""
        return self._call("in_hand")["process"]

    @property
    def processes(self) -> list:
        """**The list of effects of the processes' panel**
        (`clausters.document.Effect`). Set it to put another there, which
        changes nothing in the take: it is heard as the take plays while the
        panel is shown (`hear_process`), and `apply` renders it."""
        from ...document._multitrack import _effects_of

        return _effects_of(self._call("in_hand")["processes"])

    @processes.setter
    def processes(self, effects) -> None:
        from ...document import Effect
        from ...document._multitrack import _chain

        listed = [p if isinstance(p, Effect) else Effect(def_name=str(p)) for p in effects]
        self._edit("set_processes", processes=_chain(listed))

    def presets(self, def_name: str) -> "list[str]":
        """**The presets of the def** ``def_name``, by name: the ones kept in
        the data folder, then a plugin's own programs."""
        return list(self._query("presets")["presets"].get(def_name, ()))

    def save_preset(self, effect: int, name: str) -> None:
        """**Keep what an effect of** `processes` **is set to as the preset**
        ``name`` of its def, ``effect`` its id in the list: every control's
        value and a plugin's own state, in the data folder, where every
        window finds it. One of that name is replaced."""
        self._edit("save_preset", effect=int(effect), preset=str(name))

    def load_preset(self, effect: int, name: str) -> None:
        """**Set an effect of** `processes` **to the preset** ``name`` of its
        def (`presets`), one kept or a program of its plugin. Raises
        `ValueError` for a name its def does not have."""
        self._edit("load_preset", effect=int(effect), preset=str(name))

    @property
    def hearing(self) -> bool:
        """Whether the process in hand is heard as the take plays."""
        return bool(self._call("in_hand")["hearing"])

    def hear_process(self, on: "bool | None" = None) -> None:
        """Hear the process in hand on the take as it plays, or the take as
        it is; the other way with no argument. A process is heard from the
        moment its panel is shown, and nothing is written; a list of
        effects over the selection alone, which is what `apply` renders.
        Applied, it is heard again once another span is selected. Raises
        `ValueError` with none in hand."""
        self._edit("hear_process", on=on)

    def apply(self) -> bool:
        """**Render the process in hand into the take**, in one undo step:
        the gain curve over the whole take, or the list of effects over the
        selection. A take that plays is stopped first. Raises `ValueError` with none in hand, or nothing to
        apply."""
        return self._edit("apply")

    def reset_process(self) -> bool:
        """The process in hand as it starts: a flat gain curve, or an empty
        list of effects. Its panel stays."""
        return self._edit("reset_process")

    def cancel_process(self) -> bool:
        """The process in hand reset (`reset_process`) and put away."""
        return self._edit("cancel_process")

    # ---- what a hand does to the take ----

    def draw(self, points, channel: int = 0) -> bool:
        """**A stroke through ``points``**, each a ``(frame, value)`` pair in
        the order drawn, on ``channel``: what Alt and a drag draw on the take.
        Between two points the samples are the straight line from one to the
        next, as a hand's stroke writes them, and the stroke is rendered into
        a file the list then names over the frames it covers. One undo step.
        Raises `ValueError` for a stroke outside the take."""
        drawn = [[int(round(float(frame))), float(value)] for frame, value in points]
        return self._edit("draw", channel=int(channel), points=drawn)

    def move_sample(self, frame: int, value: float, channel: int = 0) -> bool:
        """**Sample ``frame`` of ``channel`` set to ``value``**: what Ctrl and a
        drag do to a sample, a stroke of one. One undo step."""
        return self._edit("sample", channel=int(channel), frame=int(round(float(frame))),
                          value=float(value))

    def insert(self, segment, at: int) -> bool:
        """**A span of a file put in at frame ``at``**, as a paste of it puts
        one in: ``segment`` is a `clausters.segments.Segment` over a
        `clausters.SoundFile` that is written somewhere (its ``start`` a frame
        of the file, its ``duration`` seconds), and what was at ``at`` and
        after it comes later. The take reads the file where it is and no
        sample is carried; samples a script made go in through a file it
        wrote. One undo step. Raises `ValueError` for a span past the end of
        its file, or a file with no path."""
        from ...soundfile import SoundFile

        file = segment.source
        if not isinstance(file, SoundFile) or file.path is None:
            raise ValueError("a part reads a file: write the samples to one first")
        rate = float(file.sample_rate)
        part = {"path": self._sent(file.path), "start": int(round(float(segment.start))),
                "frames": int(round(float(segment.duration) * rate)),
                "source_channels": int(file.channels), "source_frames": int(file.frames),
                "source_rate": rate}
        return self._edit("insert", part=part, at=int(round(float(at))))

    def _edit(self, verb: str, **args) -> bool:
        result = self._do("act", call={"verb": verb, **args}) or {}
        if result.get("reason"):
            raise ValueError(result["reason"])
        return bool(result.get("changed"))


def reads_in_place(file) -> bool:
    """Whether the audio editor reads ``file``, a `clausters.SoundFile`,
    where it is: a PCM file on disk a part streams from. Any other file on
    disk (an MP3, a FLAC) is decoded into the editor's working folder when
    it opens, and its first save asks for a path."""
    return file.path is not None and file.codec in _STREAMED


__all__ = ["AudioEditor", "AudioTransport", "reads_in_place"]
