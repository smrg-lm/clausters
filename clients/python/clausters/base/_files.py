"""A file written whole or not at all.

What is written goes to a temporary sibling, which takes the file's name once
it is all there: a write that fails leaves what was at the path as it was. The
rule the applications write by (`clausters_core::platform::files::Whole`),
where this client writes a file itself.
"""

import itertools
import os

_count = itertools.count()


def write_file(path, data: bytes) -> None:
    """Write ``data`` as the file at ``path``, replacing what was there once it
    is whole.

    A link is followed and stays a link, the permissions of a file replaced are
    kept, and one that may not be written is refused. Something other than a
    file (a device, a pipe), and a file in a folder that takes no new one, are
    written in place."""
    target = os.path.realpath(os.fspath(path))
    there = os.path.exists(target)
    if there and not os.path.isfile(target):
        return _in_place(target, data)
    if there:
        with open(target, "r+b"):
            pass
    folder, name = os.path.split(target)
    at = os.path.join(folder, f".{name[:60]}.{os.getpid()}.{next(_count)}.tmp")
    try:
        file = open(at, "xb")
    except PermissionError:
        # only a folder that takes no file: on a full disk, writing in place
        # would empty the file and then fail
        if there:
            return _in_place(target, data)
        raise
    except OSError as error:
        error.filename = os.fspath(path)
        raise
    try:
        with file:
            file.write(data)
            if there:
                # on the disk before it replaces what is there
                file.flush()
                os.fsync(file.fileno())
        if there:
            try:
                os.chmod(at, os.stat(target).st_mode & 0o7777)
            except OSError:
                pass  # a filesystem with no permissions to set keeps its own
        os.replace(at, target)
    except BaseException:
        try:
            os.remove(at)
        except OSError:
            pass
        raise


def _in_place(target: str, data: bytes) -> None:
    with open(target, "wb") as file:
        file.write(data)
