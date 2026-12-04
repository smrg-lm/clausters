"""A project: a work folder, with what one work uses in it.

A folder is a project because it holds a ``clausters-project.json``, which
`Project.create` writes. It repeats part of the user's data folder and goes
first: the defs sent from a script of the project are kept in the project's
``defs/``, and they are the ones its names mean. It is also the base of the
relative paths of what is in it. Everything in it but the folders programs
write (``defs/``, ``audio/``, ``sequences/``, ``peaks/``) is arranged as you
like: a project may be one script and nothing else.

    project = Project.find()
    take = Buffer.read(project.path("takes", "voice.wav"))

A script has nothing to say to be in one: the server and the GUI host it boots
are in the project the script's file is in, found as `Project.find` finds it.
Without a project every program works on its own, with the user's data folder.
"""

import sys
from pathlib import Path

from . import _native

__all__ = ["Project"]


class Project:
    """A project's folder. Get one with `Project.find` or `Project.create`."""

    def __init__(self, root):
        self._root = Path(root)

    @classmethod
    def find(cls, start=None) -> "Project | None":
        """The project a program is in, or ``None``.

        It is the folder ``$CLAUSTERS_PROJECT`` names, when it is set, else the
        nearest folder with a ``clausters-project.json`` walking up from
        ``start``. The server, the GUI host and the code editor follow the same
        rule.

        Args:
            start: the folder to look from; ``None`` looks from the folder of
                the script that is running, and then from the working
                directory.

        Raises:
            ValueError: ``$CLAUSTERS_PROJECT`` names a folder that is no
                project.
        """
        return _found(None, start)[0]

    @classmethod
    def create(cls, folder) -> "Project":
        """Make ``folder`` a project, and answer it.

        The folder is made when it is not there, and what it holds is left as
        it is: only a ``clausters-project.json`` is written. A folder that is a
        project already is answered unchanged.
        """
        return cls(_native.project({"create": str(folder)})["root"])

    @property
    def root(self) -> Path:
        """The project's folder, absolute."""
        return self._root

    def path(self, *parts) -> Path:
        """A path in the project, from wherever the script runs:
        ``project.path("takes", "voice.wav")``. Nothing is read or made."""
        return self._root.joinpath(*parts)

    def __eq__(self, other):
        return isinstance(other, Project) and other._root == self._root

    def __hash__(self):
        return hash(self._root)

    def __repr__(self):
        return f"Project({str(self._root)!r})"


def _starts() -> "list[Path]":
    """Where this program is: the folder of the script that is running, when
    it is a file, and then the working directory."""
    script = getattr(sys.modules.get("__main__"), "__file__", None)
    folders = [Path(script).absolute().parent] if script else []
    return [*folders, Path.cwd()]


def _found(project, start=None) -> "tuple[Project | None, Path | None]":
    """The project ``project`` says -- a `Project` or a folder, ``False`` for
    none, ``None`` for the one this program is in -- and the folder the
    configuration is searched from when that is a project's."""
    if isinstance(project, Project):
        project = project.root
    if project is not None and project is not False:
        project = str(project)
    starts = _starts() if start is None else [Path(start)]
    place = _native.project({"find": {"project": project,
                                      "starts": [str(s) for s in starts]}})
    if place["root"] is None:
        return None, None
    if place["problem"]:
        print(f"clausters: {place['problem']}", file=sys.stderr)
    return Project(place["root"]), Path(place["start"])


def _flags(project) -> "list[str]":
    """The flags that put a launched program in the project ``project`` says,
    read as `_found` reads it."""
    if project is False:
        return ["--no-project"]
    found, _ = _found(project)
    return ["--project", str(found.root)] if found else []
