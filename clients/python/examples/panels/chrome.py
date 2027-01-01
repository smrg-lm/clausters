#!/usr/bin/env python3
"""The window of an application: menus, tools, pages, dialogs and a folder.

What is around the work in an application, each made of data:

- a menu bar, a toolbar and a menu on the right button, all of them names of verbs;
- a side panel whose sections fold, behind a divider; pages with tabs;
- choices, tables, a tree, a list that scrolls, pages turned;
- dialogs: one that asks, and the ones that open and save a file;
- a folder, with what can be done to its files.

Needs a display. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/panels/chrome.py
"""

# %%
import pathlib
import sys

from clausters import Session
from clausters.gui import (ICON, button, choice, dialog, entry, file_dialog, files, knob, label,
                           layout, menu, number, pager, panel, param, progress, row, scroll,
                           separator, slider, table, tabs, text, toggle, toolbar, view)

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"

session = Session.live().activate()
gui = session.gui()

# %% [markdown]
# ## Menus and tools
# An entry is a label and the name of what it does, its **verb**. One can have a
# mark, belong to a group of which one is chosen, or be out of reach. A key is given
# to a verb, not to an entry, and the menus write it beside each.

# %%
bar = menu(
    entry("File", menu=menu(
        entry("Open", "open"), entry("Save as", "save_as"),
        entry("Recent", menu=menu("take 1.wav", "take 2.wav")), "-",
        entry("Export", "export", enabled=False), "-", entry("Quit", "quit"))),
    entry("View", menu=menu(
        entry("Waveform", "view wave", group="view", checked=True),
        entry("Spectrogram", "view spectrum", group="view"), "-",
        entry("Rulers", "rulers", checked=True))),
    entry("Info", menu=menu(entry("About", "about"))))
gui.keys({"open": "Ctrl+O", "about": "F1"})

tools = toolbar(
    button(name="play", icon=ICON.play, flat=True, tip="Play from the cursor"),
    button(name="stop", icon=ICON.stop, flat=True, tip="Stop"),
    separator(),
    toggle(name="loop", label="loop", icon=ICON.loop, view="button", tip="Loop the selection"),
    separator(weight=1.0, line=False),
    button(name="more", label="tools", icon=ICON.menu, flat=True,
           menu=menu("Split", "Join", "-", entry("Quantize", "quantize")),
           tip="A button that opens a menu"),
    margin=2, gap=2)

# %% [markdown]
# ## The side and the pages
# A panel with a `title` folds if it says whether it is `collapsed`. A choice has
# several faces over one meaning: a list, tabs, radio buttons, a segmented button. A
# table asks to be ordered when a title is pressed, and the program orders it. A
# disabled panel disables what is in it.

# %%
WAVES = ["sine", "saw", "square", "noise"]
TAKES = [["kick", "0.4 s"], ["snare", "0.3 s"], ["pad", "8.0 s"], ["voice", "2.1 s"]]

side = panel(
    panel(knob(label="cutoff", min=20.0, max=20000.0, value=800.0, curve=4.0),
          slider(label="res", value=0.3), title="Filter", collapsed=False, frame=True, hug=True),
    panel(number(label="gain", min=-24.0, max=24.0, value=0.0, step=1.0, stepper=True),
          toggle(label="mute", view="switch"), title="Output", collapsed=True, frame=True, hug=True),
    flow="col", w=200.0)

amount = param(0.4, min=0.0, max=1.0)
choices = panel(
    panel(*(choice(WAVES, label=face, view=face)
            for face in ("combo", "segmented", "tabs", "pager")), flow="col"),
    choice(WAVES, label="radio", view="radio"), choice(WAVES, label="list", view="list"), flow="row")
values = panel(
    slider(amount, label="amount"), progress(amount, label="the same, as progress"),
    progress(label="nobody knows how much"),
    panel(button(label="disabled"), toggle(label="and this"),
          flow="row", enabled=False, title="A disabled group", frame=True, hug=True),
    text(value="Tab goes through the controls", label="a field"), flow="col")
data = panel(
    table(rows=TAKES, columns=["take", {"title": "length", "w": 80.0}], sort=[0, "up"],
          multiple=True, name="takes"),
    table(rows=[row("drums", depth=0, open=True), row("kick", depth=1), row("snare", depth=1),
                row("pads", depth=0, open=False), row("warm", depth=1)]),
    flow="row", split=True)
long_list = scroll(
    *(label(f"row {n + 1} of 40", x=8.0, y=8.0 + 28.0 * n, w=240.0, h=24.0) for n in range(40)),
    axis="y", zoom=False, bars=True)
turned = pager(*(label(f"page {n + 1}", align="center") for n in range(3)))

pages = tabs(data, choices, values, long_list, turned,
             titles=["data", "choices", "values", "a list", "turned"],
             context=menu(entry("Copy", "copy"), entry("Paste", "paste")), weight=1.0)

# %% [markdown]
# ## The window
# Each part is a child of the view and the menu bar is a property of it. `split`
# puts a divider between the children of a row. A verb picked anywhere, a menu, a
# key or the right button, is an event of the window.

# %%
main = view(
    tools, panel(side, pages, flow="row", split=True, weight=1.0),
    label("ready", name="status", h=24.0), layout(h=0.0, name="dialogs"),
    title="An application", w=820, h=520, flow="col", margin=0, gap=0, menu=bar).open()


def say(line: str) -> None:
    """The line at the foot of the window."""
    main["status"].set(text=line)


def on_takes(tag, *payload) -> None:
    """Order the takes by the column whose title was pressed."""
    if tag == "sort":
        column, direction = payload
        main["takes"].set(rows=sorted(TAKES, key=lambda take: take[column],
                                        reverse=direction == "down"))


main["takes"].on_event(on_takes)
main["play"].on_click(lambda: say("playing"))
main["stop"].on_click(lambda: say("stopped"))
on_takes("sort", 0, "down")

# %% [markdown]
# ## Dialogs
# A dialog is defined into the window, over everything, and freed when it is
# answered: what it reports is `cancel`, or the button that was pressed. The ones
# that open and save answer with the files chosen, and do nothing to the disk.

# %%
def shown(element: dict, name: str, heard):
    """Put a dialog up, and take it away with its answer."""
    held = gui.define(main["dialogs"].id, layout(element, h=0.0))

    def on_answer(tag, *payload) -> None:
        heard(tag, *payload)
        held[name].free()

    held[name].on_event(on_answer)
    return held


def about():
    """Two lines and a button."""
    held = shown(dialog(
        label("Every part of a window.", align="center"),
        panel(separator(weight=1.0, line=False), button(name="ok", label="OK", w=80.0),
              flow="row", hug=True),
        title="About", flow="col", w=320.0, name="about"), "about", lambda tag, *payload: None)
    held["ok"].on_click(lambda: held["about"].free())
    return held


def chosen(tag, *payload) -> None:
    """The kind of file chosen, and its paths."""
    say(" ".join(map(str, payload)) if tag == "chosen" else "nothing chosen")


def on_verb(tag, *payload) -> None:
    """What was picked in a menu, or by its key."""
    if tag != "menu":
        return
    if payload[0] == "about":
        about()
    elif payload[0] == "open":
        shown(file_dialog(str(OUT), title="Open a file", open=True, name="open"), "open", chosen)
    elif payload[0] == "save_as":
        shown(file_dialog("take.wav", mode="save", kinds=[("WAV", ["wav"]), ("FLAC", ["flac"])],
                          open=True, name="save"), "save", chosen)
    elif payload[0] == "quit":
        main.close()
    else:
        say(payload[0])


main.handle().on_event(on_verb)
on_verb("menu", "about")

# %% [markdown]
# ## A folder
# `files` shows a folder, and its `tools` are what a hand may do in it. It reports a
# delete and does not do it: the program asks first, naming the file, and what goes
# is the file it asked about, to the trash of the desktop.

# %%
FOLDER = OUT / "files"
for name in ("take 1.wav", "take 2.wav", "notes.txt", "old/kick.wav"):
    (FOLDER / name).parent.mkdir(parents=True, exist_ok=True)
    (FOLDER / name).write_text(f"{name}, written by an example\n")

folder = view(
    files(str(FOLDER), tools=["new_file", "new_folder", "rename", "delete"], name="files",
          weight=1.0),
    label("", name="says", h=24.0),
    dialog(toolbar(separator(weight=1.0, line=False),
                   button(name="keep", label="Cancel", variant="outline", default=True),
                   button(name="trash", label="Delete", variant="destructive")),
           alert=True, open=False, flow="col", name="ask"),
    title="Files", w=480, h=320, flow="col").open()
asked = ""


def ask(path: str) -> None:
    """Ask about one file, and remember which."""
    global asked
    asked = path
    folder["ask"].set(title=f'Delete "{pathlib.Path(path).name}"?',
                      description="It goes to the trash.", open=True)


def answer(yes: bool) -> None:
    """The file that was asked about goes, or nothing does."""
    global asked
    path, asked = asked, ""
    folder["ask"].set(open=False)
    if yes and path:
        folder["files"].set(change={"op": "remove", "path": path})


def on_files(tag, *payload) -> None:
    """What the folder says was done, or could not be."""
    if tag == "delete":
        ask(payload[0])
    elif tag in ("made", "changed", "refused"):
        folder["says"].set(text=" ".join(map(str, payload)) or "done")


folder["files"].on_event(on_files)
folder["keep"].on_click(lambda: answer(False))
folder["trash"].on_click(lambda: answer(True))
folder["ask"].on_event(lambda tag, *payload: answer(False))
ask(str(FOLDER / "notes.txt"))

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    main.wait()
    session.close()
else:
    print("up - about() for the dialog; session.close() to end")
