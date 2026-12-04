"""Where a path a script types leads, once another process is to open it."""

import ipaddress
import os


def loopback(host) -> bool:
    """Whether ``host`` is an address of this machine's own loopback."""
    if str(host).lower() == "localhost":
        return True
    try:
        return ipaddress.ip_address(str(host).strip("[]")).is_loopback
    except ValueError:
        return False


def same(a, b) -> bool:
    """Whether two paths this script holds name one file, however each is
    written. ``None`` names none."""
    return (a is not None and b is not None
            and os.path.abspath(str(a)) == os.path.abspath(str(b)))


def sent(path, interface, host) -> str:
    """``path`` as a command over ``interface`` names it to the process at
    ``host``: what every command that names a file sends.

    A relative path is this script's, so a process that has this machine's
    files gets it absolute, whatever folder it was started in. One on another
    machine gets it as typed, a path of its own disk, and so does an offline
    score, which is rendered where it is run."""
    path = os.fspath(path) if isinstance(path, os.PathLike) else str(path)
    reads = getattr(interface, "shares_files", None)
    return os.path.abspath(path) if reads is not None and reads(host) else path
