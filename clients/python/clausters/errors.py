"""Library-specific exception types.

A small hierarchy so callers can catch *what* went wrong concretely instead of
guessing from a stray ``AttributeError`` or a generic ``OSError``. Everything
derives from `ClaustersError`, and each leaf *also* derives from the
builtin it used to be raised as (``OSError``, ``RuntimeError``,
``BufferError``, ``TimeoutError``, ``ValueError``) -- so existing
``except OSError:`` / ``except RuntimeError:`` code (and the test-suite skips)
keep working unchanged while new code can be precise. `ClaustersError` -- the
one you catch when you do not care which -- is re-exported at the top level;
the leaves are named through this module:

    from clausters import errors

    try:
        stats = clausters.render(score)
    except errors.LibraryFeatureError as e:
        print(e.symbol, "needs", e.feature)   # build it with the right feature
    except clausters.ClaustersError:
        ...                                    # any other library failure
"""

__all__ = [
    "AbiMismatchError",
    "AllocationError",
    "CaptureError",
    "ClaustersError",
    "CommandError",
    "CommandRingFull",
    "LibraryError",
    "LibraryFeatureError",
    "LibraryNotFoundError",
    "RenderError",
    "ReplyTimeout",
    "SegmentError",
    "ServerError",
]


class ClaustersError(Exception):
    """Base class for every error this library raises on purpose."""


# ---- the embed cdylib (loading / ABI) ----


class LibraryError(ClaustersError):
    """A problem with the native ``libclausters`` shared library itself."""


class LibraryNotFoundError(LibraryError, OSError):
    """The ``libclausters`` cdylib could not be located on disk."""


class LibraryFeatureError(LibraryError, OSError):
    """The cdylib loaded but a required FFI symbol is missing -- it was built
    without the Cargo feature that exports it.

    The concrete cause behind the otherwise cryptic ``undefined symbol`` /
    ``AttributeError``: a plain ``cargo build`` produces a ``libclausters.so``
    with the FFI surface compiled out. `symbol` and `feature` say
    exactly what is missing and what to rebuild with.
    """

    def __init__(self, message: str, *, symbol: str, feature: str):
        super().__init__(message)
        #: the missing C symbol (e.g. ``"clausters_abi_version"``)
        self.symbol = symbol
        #: the Cargo feature(s) that export it (e.g. ``"embed,realtime"``)
        self.feature = feature


class AbiMismatchError(LibraryError, OSError):
    """The cdylib's ABI version does not match this binding's."""

    def __init__(self, message: str, *, got: int, expected: int):
        super().__init__(message)
        #: ABI version reported by the loaded cdylib
        self.got = got
        #: ABI version this Python binding speaks
        self.expected = expected


# ---- runtime failures ----


class RenderError(ClaustersError, RuntimeError):
    """The offline ``render`` call failed (the core reported an error)."""


class AllocationError(ClaustersError, RuntimeError):
    """A finite server resource (node ids, buses, buffers, widget ids) is
    exhausted, or a handle was released twice -- the registry refuses either
    rather than handing out an id that may still be alive."""


class ServerError(ClaustersError, RuntimeError):
    """The embedded server could not be opened (no audio device, etc.)."""


class CommandError(ClaustersError, RuntimeError):
    """A server command was answered with a ``/fail`` reply."""


class CaptureError(ClaustersError, RuntimeError):
    """The GUI host answered a window's capture with the reason it wrote no
    file."""


class SegmentError(ClaustersError, ValueError):
    """The shared-memory segment is not a valid clausters segment."""


class CommandRingFull(ClaustersError, BufferError):
    """The command ring stayed full: the server is not reading it, and the
    command was not sent."""


class ReplyTimeout(ClaustersError, TimeoutError):
    """No reply arrived within the timeout."""
