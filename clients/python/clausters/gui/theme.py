"""A theme: a look of the GUI host as one file, which a script reads, builds and
hands to a host.

The file is TOML::

    name = "Harbor"         # what a menu calls it; without it, the file's name
    look = "dark"           # the look it is built on

    [theme]                 # colors, in either look
    accent = "#4cc7f2"
    [theme.multitrack]      # one application's
    lane = "#102a43"

    [metrics]               # sizes, by the same rules
    scale = 0.95

    [dark]                  # what differs by look, an application's
    playhead = "#ffd166"    # as [dark.multitrack]
    [light]
    playhead = "#b45309"

A flat table of colors reads too, as one of ``[theme]``. The roles are the ones
`clausters.gui.GuiHost.theme` and `clausters.gui.GuiHost.metrics` take.

`clausters.gui.GuiHost.lay_theme` puts one in force on a host, and
`clausters.gui.GuiHost.style` reads the tables in force back. A file in the
``themes`` folder beside the user's configuration is listed by the host in the
Theme menu of every window, and ``clausters-gui --theme <file>`` starts in one.
"""

from __future__ import annotations

import os
from dataclasses import dataclass, field
from typing import Any

from .. import _native

__all__ = ["Theme"]


@dataclass
class Theme:
    """A theme: a ``name``, the ``look`` it is built on (``"dark"``,
    ``"light"``, or ``None`` for one that holds in both), its colors
    (``theme``) and sizes (``metrics``) by role, and the colors that hold in one
    look alone (``dark``, ``light``). In each table an application's own are a
    table under its name."""

    name: "str | None" = None
    look: "str | None" = None
    theme: "dict[str, Any]" = field(default_factory=dict)
    metrics: "dict[str, Any]" = field(default_factory=dict)
    dark: "dict[str, Any]" = field(default_factory=dict)
    light: "dict[str, Any]" = field(default_factory=dict)

    @classmethod
    def parse(cls, text: str) -> "Theme":
        """The theme a file's ``text`` says. Raises `ValueError` with the
        reason it says none."""
        return cls(**_native.theme_file({"parse": text}))

    @classmethod
    def read(cls, path: "str | os.PathLike") -> "Theme":
        """The theme of the file at ``path``."""
        with open(path, encoding="utf-8") as file:
            return cls.parse(file.read())

    def data(self) -> dict:
        """The theme as a plain table, of the shape of its file: what
        `clausters.gui.GuiHost.lay_theme` sends."""
        tables = {"theme": self.theme, "metrics": self.metrics,
                  "dark": self.dark, "light": self.light}
        named = {"name": self.name, "look": self.look}
        return {**{k: v for k, v in named.items() if v is not None},
                **{k: dict(v) for k, v in tables.items() if v}}

    def text(self) -> str:
        """The text of its file. Raises `ValueError` for a theme that cannot be
        written as one."""
        return _native.theme_file({"text": self.data()})["text"]

    def write(self, path: "str | os.PathLike") -> None:
        """Writes its file at ``path``, over what was there."""
        text = self.text()
        with open(path, "w", encoding="utf-8") as file:
            file.write(text)
