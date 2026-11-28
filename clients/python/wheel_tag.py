"""The tag of a wheel that carries native code and no CPython extension.

Both wheels the repository builds are that kind: the client's (cdylibs and
binaries, bound with ctypes) and the code editor's (`crates/clausters-editor/
wheel`, a binary). Neither links CPython's ABI, so the wheel is
platform-specific but Python-version agnostic, ``py3-none-<plat>``, and on
Linux the platform is the build machine's glibc. Both setup scripts take
their ``bdist_wheel`` from here.

It lives beside the client's setup script, as ``build_native`` and
``build_docs`` do, because a build of the client from a copy of this
directory must still find it; the editor's wheel is built from the
repository and reaches it there.
"""

import os

try:  # modern setuptools ships its own bdist_wheel; older defers to `wheel`.
    from setuptools.command.bdist_wheel import bdist_wheel as _bdist_wheel
except ImportError:  # pragma: no cover
    try:
        from wheel.bdist_wheel import bdist_wheel as _bdist_wheel
    except ImportError:  # only when building an sdist
        _bdist_wheel = None


def manylinux(plat):
    """Map a bare ``linux_<arch>`` platform tag to ``manylinux_<glibc>``.

    PyPI rejects wheels tagged plain ``linux_*``; the accepted Linux tags are
    the ``manylinux_X_Y`` family, whose X.Y is the *oldest glibc the binaries
    run on*. The cdylibs are built on this very machine, so the honest bound
    is the build machine's own glibc version (PEP 600 says nothing about the
    non-glibc shared libs they link -- libasound/libpipewire are the user's
    system libraries, resolved at runtime like any audio app's). Non-glibc
    (musl) or non-Linux platforms keep their tag unchanged.
    """
    if not plat.startswith("linux_"):
        return plat
    try:
        libc = os.confstr("CS_GNU_LIBC_VERSION")  # e.g. "glibc 2.39"
    except (AttributeError, OSError, ValueError):
        libc = None
    if not libc or not libc.startswith("glibc "):
        return plat
    major, _, minor = libc.split()[1].partition(".")
    return f"manylinux_{major}_{minor}_{plat[len('linux_'):]}"


def cmdclass(**commands):
    """`commands` with the platform-tagged ``bdist_wheel`` beside them, when
    this setuptools can build a wheel at all."""
    if _bdist_wheel is None:
        return dict(commands)

    class PlatformWheel(_bdist_wheel):
        def finalize_options(self):
            super().finalize_options()
            # Has a compiled extension in spirit: force a platform-tagged wheel.
            self.root_is_pure = False

        def get_tag(self):
            _py, _abi, plat = super().get_tag()
            return "py3", "none", manylinux(plat)

    return {**commands, "bdist_wheel": PlatformWheel}
