# clausters-editor

A Python editor with a **persistent interactive session**: the code you
evaluate stays alive in the session, and its output appears in the *post* window.
It also runs as a page in a browser tab, for JavaScript on the clausters engine:
[The editor in a page](page.md).

## Shortcuts

| Shortcut | Action |
|---|---|
| `Shift+Enter` | Evaluates the selection or the current line |
| `Ctrl+Enter` | Evaluates the selection or the top-level block under the cursor (a whole `def`, `for`, `class`), then moves to the line after it |
| `Ctrl+.` | Interrupts the execution (`KeyboardInterrupt`), then stops what the imported packages are playing ([Interrupting](session.md#interrupting)) |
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

## Try it

Each code block in the documentation has a copy button in its corner. Copy
this one, paste it in the editor and evaluate it with `Ctrl+Enter`:

```python
def greeting(name):
    return f"Hello, {name}"

greeting("world")
```

After evaluating it, `greeting` stays defined in the session: type
`greeting("again")` in the editor and press `Shift+Enter`.

Session → Evaluate Contiguous Lines as a Block makes `Ctrl+Enter` take the lines
around the cursor that no blank line separates, as one block:

```python
a = 1
b = 2
print(a + b)
```

A file with **cells** -- lines starting with `# %%`, as VS Code and Jupyter write
them -- is evaluated a cell at a time: `Ctrl+Enter` evaluates the cell the cursor
is in and moves to the next one.

```python
# %% Setup
x = 10

# %% Use it
x * 2
```

Hovering over a name already defined in the session (a variable, a function, a
method) shows its signature and its documentation; typing `(` or `,` inside a
call shows its parameters, with the current one highlighted. While typing, the
suggestions include what the session holds -- the names a `from module import *`
brought in, an object's attributes after its `.`, what a call returns
(`Server().boot(` shows `boot`'s parameters). All of it comes from
[Jedi](https://jedi.readthedocs.io/), which reads the file and the session together:
it is installed with the editor's package and in every environment the editor
creates; in another environment, `pip install jedi` turns it on.

`Ctrl+D` opens the entry for the name in the books: `r.play` on a routine is
`Stream.play`, the method its class inherits, and `r.clock` is the attribute
as the class declares it, not whatever value it holds right now. A method or an
attribute is looked for as itself and never by its bare name, so `play` after a
`.` never opens the `play` verb. When no book has an entry for it, `Ctrl+D`
shows the `pydoc` help taken from the live session, so it also works with your
own functions and imported modules.

The documentation is hidden with the x on its bar (or View → Documentation) and
comes back with `F1` or `Ctrl+D`. `F1` and the house button open its start page,
which lists the chapters of every book the editor has: its own, and those of the
packages installed in the session's environment. The bar says which book and
chapter is on screen; the book's name there opens its whole table of contents.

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
before those changes are lost. Undoing back to the saved text clears the dot.

More: [how the session works](session.md)
