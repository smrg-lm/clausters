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
open the last session's files at startup.

## Evaluating

What an evaluation defines stays in the session, and the next one sees it.
`Shift+Enter` evaluates the line, `Ctrl+Enter` the block the cursor is in.

Session → Evaluate Contiguous Lines as a Block makes `Ctrl+Enter` take the lines
around the cursor that no blank line separates, as one block.

A file with **cells** -- lines starting with `# %%` in Python and `// %%` in
JavaScript, as VS Code and Jupyter write them -- is evaluated a cell at a time:
`Ctrl+Enter` evaluates the cell the cursor is in and moves to the next one.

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
