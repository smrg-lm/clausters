# Projects

A **project** is a folder with a file named `clausters-project.json` in it. File
→ Open Project opens one, as `clausters-editor <folder>` does, File → Open
Recent Project lists the ones opened last, and File → New Project makes a
folder one, which writes that file and nothing else. The editor needs none:
File → Close Project goes back to loose files.

In a project the session runs in the project's folder, and what the
applications make for their documents goes in it: a multitrack's `audio/`,
`sequences/` and `peaks/`, and the defs the session sends, in `defs/`, which
the applications play too.

## The project's tree

The folder is a tree in a panel of its own (View → Project). A file double
clicked opens in what edits it: a sound in the audio editor, MIDI in the roll, a
score in the score editor, a multitrack (`.clmt`) in the multitrack and a
sequence of events (`.clseq`) in the roll, and anything else as text. A file already open in that
application is shown, not opened twice, and one open in another application
stays there, with a line in the post window saying which. A text file in another language than the
session's (a `.md`, a `.toml`) is plain text: it is not coloured, nothing in it
is run, and the session is asked nothing about it. The secondary button offers
the rest: opening a score in the roll or as text, importing a sound or MIDI
file into a multitrack (**Import into** names each one open by its document,
and **New Multitrack** opens one with the file in it), and managing the folder.

The tree selects as a file explorer does: `Ctrl`+click (`Cmd`+click on a Mac)
adds or takes away an entry, `Shift`+click or `Shift` and the arrows select a
range, `Ctrl+A` selects every entry shown, and a drag from the empty part of
the tree draws a rectangle that selects the entries it crosses. What follows
acts on everything selected.

- **New file** and **New folder** (also the buttons over the tree) make one in
  the folder selected, or in the one the file selected is in, its name typed in
  a row of the tree; `Enter` gives the name and `Escape` gives it up. A new
  file opens as a new tab.
- **Rename** (or `F2`) types a new name over the file or folder selected,
  when only one is.
- **Cut**, **Copy** and **Paste** (`Ctrl+X`, `Ctrl+C`, `Ctrl+V` while the tree
  has the focus) move or copy the files and folders selected into the folder
  selected. A copy beside its original is called `name copy`.
- **Dragging** a file or a folder onto a folder moves it there, with the rest
  of the selection it is in; let go over the empty part of the tree, they go
  to the project's folder. A file dragged
  in from the desktop's file manager is **copied** into the folder under the
  pointer, whatever its kind; the tree opens nothing dropped on it.
- **Delete** (or the `Delete` key) asks first, once for everything selected,
  naming it, and then moves it to the desktop's trash, from where it can be
  restored. What
  cannot go to the trash stays where it is, and the editor says why.

Nothing is written over: a move or a rename to a name the folder already has is
refused, and a folder never goes into itself. The open tabs follow what is
renamed or moved. The tree is read again when the editor comes to the front,
after a save and after an evaluation.

## Changing project

Opening, making or closing a project first keeps what the editor has open as
the project it leaves: its files, the one on screen and how the panels are
arranged. Then one question asks about every unsaved change that would be
lost, the editor's files and the applications' documents together. Cancel
there changes nothing. Otherwise the editor closes its files and the
applications' windows, opens the files and the windows the new project was
left with, arranged as they were, and starts the session again in the new
folder.

## One program at a time

A project is open in one program at a time. The programs that open projects
are the code editor and the standalone GUI host (`clausters-gui`); a script's
own host opens none. When another program has the project open:

- **File → Open Project** says so, the editor stays where it was, and the
  program that has it comes to the front.
- **Starting the editor in it** brings that program to the front, and the new
  editor ends. If the editor was only going back to the project it had last,
  it starts in no project instead.

The project is let go of when its program changes project or ends, in any way:
a program that crashed does not keep it. In a page, a project another tab of
the same site has open is refused the same way, and that tab is told.

## What is kept, and where

The editor and its applications do not ask to save how things looked. What a
window shows and which windows were open is kept as it changes (when a gesture
ends, when a window closes, when the program ends) and found again the next
time. It is kept in three layers:

- **The application's**: how the window of each application looks, whatever
  document it holds. Its size, a panel folded and its width, where a divider
  is. It is the same for every document that application opens.
- **The document's**: the view of what the window works on, such as its zoom
  and its scroll. Where the document's file has room for it (a multitrack's
  file), it is written in the file. Where it has none (a sound file, a score, a
  MIDI file), the project keeps it by the file's path.
- **The project's**: which applications' windows were open over the project,
  in the order they opened, with the file each holds; and, for the code
  editor, its files, the one on screen and how the panels were arranged.

A view is not an edit: keeping it marks nothing unsaved and adds nothing to the
history. A file that is gone when the project opens again is left out, and the
editor says so.

**The project's layer is kept among your data, never in the project's
folder.** A project you share, or keep under version control, carries nobody's
windows. On Linux the files are these (other systems use their own
configuration and data folders):

| File | What it keeps |
|---|---|
| `~/.config/clausters/windows.json` | each application's windows: size, panels, dividers |
| `~/.local/share/clausters/projects.json` | each project's windows and documents' views, and the code editor's files in it |
| `~/.local/share/clausters/recent.json` | the files and projects of Open Recent, shared by every program |
| `~/.local/share/clausters/held/` | which program has each project open |
| `~/.config/clausters-editor/config.json` | the session's environment, the documentation folder |
| `~/.config/clausters-editor/startup.py` | the startup code, once it is edited ([The session](session.md)) |
| `~/.config/clausters-editor/settings.json` | the size of the text, the indentation, the window's size and place, and the files open outside a project |

In a page the same records are kept at the root of the page's storage.

**Reopening the last session** (File → Preferences, off by default) opens at
start what the editor had open when it ended: its files, the one on screen,
the panels as they were and the applications' windows over the project.
Started over no file and in no project, it goes back to the project it was in.
