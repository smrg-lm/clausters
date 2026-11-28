"""setuptools shim that bundles the cargo-built artifacts into the wheel.

Configuration lives in ``pyproject.toml``; this file exists only to hook the
native build. Before the package files are collected, it builds the cdylibs, the
standalone server binary and the ``clausters-gui`` visual-server binary with
cargo and stages them in ``clausters/_libs/`` and ``clausters/_bin/`` (see
``build_native.py``), so the resulting wheel carries the embedded core, the
standalone server *and* the GUI, self-contained.

They travel as package data: the cdylibs back the in-process embedded server,
the standalone binary in ``clausters/_bin/`` is exposed by the ``clausters``
console-script (see ``clausters._cli``), and the ``clausters-gui`` binary beside
it is what the launcher (`clausters.launch`) runs. (Shipping a native binary
through the wheel's ``scripts=`` slot fails: setuptools' ``build_scripts`` parses
every script as Python source and chokes on the ELF.)

Because the wheel ships a compiled ``.so``/``.dylib``/``.dll`` (and a native
binary) it is *not* platform-independent: ``wheel_tag`` marks it so the
wheel gets the right ``linux_x86_64`` / ``macosx_*`` / ``win_amd64`` tag instead
of the bogus ``py3-none-any``.
"""

import os
import sys

from setuptools import setup
from setuptools.command.build_py import build_py

# The PEP 517 backend may exec this file without its directory on sys.path.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import build_docs
import build_native
import wheel_tag

class _BuildPy(build_py):
    """Stage the native cdylibs and the standalone binary before the normal
    package-file collection, so both ship as package data."""

    def run(self):
        # allow_skip: an isolated/copied build that cannot see the workspace
        # falls back to pre-staged artifacts instead of failing.
        build_native.build_and_stage(allow_skip=True)
        build_docs.stage()
        super().run()


setup(cmdclass=wheel_tag.cmdclass(build_py=_BuildPy))
