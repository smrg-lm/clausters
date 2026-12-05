#!/usr/bin/env python3
"""A file browser: a folder changed from its window -- files and folders
made, renamed, moved and copied -- and a delete that goes to the desktop's
trash.

The browser is one `files` element, the host's own list of a folder, with the
tools its owner enables. It starts in a folder this example fills,
``out/files`` in the examples' own output folder, so there is something to try
them on:

- **New file**, **New folder** and **Rename** (F2) are the element's: the name
  is typed where the entry is, and a file made is said to be made;
- **Cut**, **Copy** and **Paste** (Ctrl+X, Ctrl+C, Ctrl+V while the list has
  the focus) are the element's too: what is pasted goes into the folder shown,
  moved or copied, a copy beside its original as ``name copy``. **Dragging**
  an entry onto ``old/`` moves it there. Nothing is written over: a move to a
  name ``old/`` already has is refused, and the line under the list says why;
- **Delete** is asked of the owner. The element deletes nothing by itself: it
  says which entry, this script asks in an alert dialog, and its ``Delete`` has
  the host carry the change out. The file or the folder, with everything in it,
  goes to **the desktop's trash** (the freedesktop.org one on Linux, the
  Recycle Bin on Windows), and is restored from there with the desktop's own
  file manager. What cannot go to the trash stays where it is, and the line
  under the list says why.

The same tools are in the menu the secondary button opens over an entry. Try
deleting ``take 1.wav``, running the cell that fills the folder again and
deleting it once more: the trash keeps the two.

No audio server is involved, so this boots only the GUI host.

This file is organized as ``# %%`` cells (the VS Code / Jupyter convention) and
**runs out of the box**. Install once, from the repo root::

    python -m venv .venv
    .venv/bin/pip install -e ./clients/python      # bundles the GUI binary

Run it cell by cell (Shift+Enter), or as a plain script --
``python clients/python/examples/panels/files.py``. It self-launches the
windowed host with `GuiHost().boot()`; by hand that is ``clausters-gui``. Needs
a display and a GPU adapter.
"""

# %%
import sys
from pathlib import Path

from clausters.gui import GuiHost, button, dialog, files, label, separator, toolbar, view

FOLDER = Path(__file__).resolve().parents[1] / "out" / "files"

# %% [markdown]
# ## A folder to try it on
# Some files and a folder with two more. Run this again to have back what was
# deleted; what is there is left as it is.


# %%
def fill():
    """Write the files that are not there."""
    for name in ("take 1.wav", "take 2.wav", "notes.txt", "old/kick.wav", "old/snare.wav"):
        path = FOLDER / name
        path.parent.mkdir(parents=True, exist_ok=True)
        if not path.exists():
            path.write_text(f"{name}, which the file browser's example wrote\n")


fill()

# %% [markdown]
# ## The window
# The list has the three tools a disk has, and the buttons over it ask for the
# same ones. The alert dialog is in the window from the start, closed, and its
# default button is the one that does nothing.

# %%
gui = GuiHost().boot()

win = view(
    toolbar(button(name="file", label="New file", icon="file-plus", flat=True),
            button(name="new", label="New folder", icon="folder-plus", flat=True),
            button(name="rename", label="Rename", icon="pencil", flat=True),
            separator(),
            button(name="delete", label="Delete", icon="trash", flat=True)),
    files(str(FOLDER), tools=["new_file", "new_folder", "cut", "copy", "paste", "rename", "delete"],
          name="browser", weight=1.0),
    label("", name="says", wrap=True, muted=True),
    dialog(toolbar(separator(weight=1.0, line=False),
                   button(name="keep", label="Cancel", variant="outline", default=True),
                   button(name="trash", label="Delete", variant="destructive")),
           alert=True, open=False, flow="col", name="ask"),
    title="Files", w=640, h=420, flow="col").open()

# %% [markdown]
# ## What the list says
# `"entry"` is the entry selected, empty for none, and is all a delete acts on:
# never the folder shown. `"delete"` comes from the list's own menu or the
# Delete key, `"changed"` says how a change went, with no reason when it went
# well, and `"made"` names a file made.

# %%
selected = ""
asked = ""


def ask(path):
    """Ask about `path` before it goes, and remember which it was."""
    global asked
    if path:
        asked = path
        win["ask"].set(title=f'Delete "{Path(path).name}"?',
                       description=f"It is in {Path(path).parent}. It goes to the trash.",
                       open=True)


def answer(yes):
    """The dialog answered: the entry it named goes, or nothing does."""
    global asked
    path, asked = asked, ""
    win["ask"].set(open=False)
    if yes and path:
        win["browser"].set(change={"op": "remove", "path": path})


def on_browser(tag, *payload):
    global selected
    if tag == "entry":
        selected = payload[0]
    elif tag == "delete":
        ask(payload[0])
    elif tag == "changed":
        win["says"].set(text=payload[0] or "Done.")
    elif tag == "made":
        win["says"].set(text=f"Made {Path(payload[0]).name}.")
    elif tag == "refused":
        win["says"].set(text=payload[1])


win["browser"].on_event(on_browser)
win["file"].on_click(lambda: win["browser"].set(tool="new_file", focus=1))
win["new"].on_click(lambda: win["browser"].set(tool="new_folder", focus=1))
win["rename"].on_click(lambda: win["browser"].set(tool="rename", focus=1))
win["delete"].on_click(lambda: ask(selected))
win["keep"].on_click(lambda: answer(False))
win["trash"].on_click(lambda: answer(True))
win["ask"].on_event(lambda tag, *payload: answer(False) if tag == "cancel" else None)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    try:
        win.wait()
    finally:
        gui.stop()
else:
    print("window up - fill() to have the files back, gui.stop() to end")
