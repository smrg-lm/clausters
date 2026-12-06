# The editor

What follows is the same in the desktop application and in the page: the keys,
how code is evaluated, the documentation and the window. What the session is
differs, and its own chapter says it.

## Shortcuts

| Shortcut | Action |
|---|---|
| `Shift+Enter` | Evaluates the selection or the current line |
| `Ctrl+Enter` | Evaluates the selection or the top-level block under the cursor (a whole function, loop or class), then moves to the line after it |
| `Ctrl+.` | Interrupts the evaluation, then stops what the imported packages are playing |
| `Ctrl+D` | Help on the name under the cursor |
| `Ctrl+Shift+Space` | Shows the parameters of the call the cursor is in (`Esc` closes it) |
| `Ctrl+Space` | Completes the name being typed: from the file, and from what the session holds |
| `Ctrl+F` | In the documentation: finds text in the page (`Enter` / `Shift+Enter`: next / previous) |
| `Ctrl+Shift+F` | Searches every document for a text (the selection, if there is one); the find bar's *Page* / *All documents* switches between the two |
| `Ctrl+N` / `Ctrl+O` / `Ctrl+S` | New / open / save (`Ctrl+Shift+S`: save as) |
| `Ctrl+W` | Close tab |
| `Ctrl+Shift+P` | Clears the post window |
| `Tab` / `Shift+Tab` | `Tab` inserts one indentation level at the cursor, or indents the selected lines; `Shift+Tab` unindents. What a level is -- a tab, 2 or 4 spaces (the default) -- is in File → Preferences |

File → Open Recent reopens the files of its language last opened or saved, in
the editor or in another program of the project, and File → Preferences can
open the last session's files and project at startup.

## Evaluating

What an evaluation defines stays in the session, and the next one sees it.
`Shift+Enter` evaluates the line, `Ctrl+Enter` the block the cursor is in.

Session → Evaluate Contiguous Lines as a Block makes `Ctrl+Enter` take the lines
around the cursor that no blank line separates, as one block.

A file with **cells** -- lines starting with `# %%` in Python and `// %%` in
JavaScript, as VS Code and Jupyter write them -- is evaluated a cell at a time:
`Ctrl+Enter` evaluates the cell the cursor is in and moves to the next one.

## Projects

A **project** is a folder with a file named `clausters-project.json` in it. File
→ Open Project opens one, as `clausters-editor <folder>` does, File → Open
Recent Project lists the ones opened last, and File → New
Project makes a folder one, which writes that file and nothing else. The editor
needs none: File → Close Project goes back to loose files. Changing project
closes the open tabs and the applications' windows (asking first about
changes that are not saved), opens the tabs the project was left with, as
they were arranged, and starts the session again. A project is open in one
program at a time: one that another editor has open is not opened twice,
and that editor comes to the front instead.

The folder is a tree in a panel of its own (View → Project). A file double
clicked opens in what edits it: a sound in the audio editor, MIDI in the roll, a
score in the score editor, a multitrack or a sequence saved as `.json` in its
application, and anything else as text. A text file in another language than
the session's (a `.md`, a `.toml`) is plain text: it is not coloured, nothing in
it is run, and the session is asked nothing about it. The secondary button offers the rest:
opening a score in the roll or as text, importing a sound or MIDI file into a
multitrack (**Import into** names each one open by its document, and **New
Multitrack** opens one with the file in it), and managing the folder.

- **New file** and **New folder** (also the buttons over the tree) make one in
  the folder selected, or in the one the file selected is in, its name typed in
  a row of the tree; `Enter` gives the name and `Escape` gives it up. A new
  file opens as a new tab.
- **Rename** (or `F2`) types a new name over the file or folder selected.
- **Cut**, **Copy** and **Paste** (`Ctrl+X`, `Ctrl+C`, `Ctrl+V` while the tree
  has the focus) move or copy the file or folder selected into the folder
  selected. A copy beside its original is called `name copy`.
- **Dragging** a file or a folder onto a folder moves it there; let go over
  the empty part of the tree, it goes to the project's folder. A file dragged
  in from the desktop's file manager is **copied** into the folder under the
  pointer, whatever its kind; the tree opens nothing dropped on it.
- **Delete** (or the `Delete` key) asks first, naming the file or folder, and
  then moves it to the desktop's trash, from where it can be restored. What
  cannot go to the trash stays where it is, and the editor says why.

Nothing is written over: a move or a rename to a name the folder already has is
refused, and a folder never goes into itself. The open tabs follow what is
renamed or moved. The tree is read again when the editor comes to the front,
after a save and after an evaluation.

## The documentation

`Ctrl+D` opens the entry for the name under the cursor in the books, and
hovering over a name shows its signature and its documentation. A method or an
attribute is looked for as itself and never by its bare name, so `play` after a
`.` never opens the `play` verb. When no book has an entry for the name,
`Ctrl+D` shows the help the session gives for it.

The documentation is hidden with the x on its bar (or View → Documentation) and
comes back with `F1` or `Ctrl+D`. `F1` and the house button open its start page,
which lists the chapters of every book the editor has: its own, and those of the
packages the session uses. The bar says which book and chapter is on screen;
the book's name there opens its whole table of contents.

## The window

The window holds its panels side by side and one over another: the editor, the
documentation, the post window and, with View → Split Editor, a second editor
beside the first (View → Move Tab to Other Editor moves the current file across).
The windows the session opens are panels of it too. Any panel can be dragged by
its tab, or by the handle at the start of its bar, onto another panel, to join
its tabs or to go beside it; the places it can go to are shown while dragging,
and the line between two panels is dragged to resize them. The editor opens with
the panels where they were left.

A file dragged from the desktop's file manager or the project's tree onto the
**tabs** (or onto the panel shown while no file is open) opens in a tab where it
was let go, unless an application reads it (a sound, a score, MIDI), which is
refused there. Let go over a file's **text**, its path is written where it
landed, from the project's folder for a file in the project and whole for any
other.

The buttons at the end of the bar open a new multitrack, score, notes or audio
editor, each on a page of its own; the strip of pages switches between them,
and an application's menu takes the bar's place while its page is shown,
with the session's tools (evaluate, interrupt, restart) put away until the
editor's page is shown again.

A tab with unsaved changes shows a dot; closing it, or closing the window, asks
before those changes are lost. On closing the window, the question lists every
document with changes, the applications' too, from the tab on screen on: untick
the ones to leave out, and the rest are saved one by one, each shown as it is
saved and asked where when it has no file yet. Cancelling there keeps the editor
open at that tab, with nothing lost; the changes of the unticked ones are lost
only when the editor closes. Undoing back to the saved text clears the dot.

Every tab can be closed, the last one too: where the tabs were, a panel says
that no file is open, and the next file opened or made takes its place.
