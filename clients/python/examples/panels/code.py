#!/usr/bin/env python3
"""The parts of a code editor: the text, what it prints, and its books.

Three elements, each of use by itself, that together are an editor:

- `code` holds a text, and reports what is to be run and what is to be completed;
- `post` holds lines, of four kinds, as they arrive;
- `docs` holds a book and opens it where it is told.

Needs a display. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/panels/code.py
"""

# %%
import re
import sys

from clausters import Session
from clausters.gui import code, docs, post, view

session = Session.live().activate()
session.gui()

# %% [markdown]
# ## A text and what it prints
# Ctrl+Enter in the text reports the cell or the lines selected, and it is the
# program that runs them: here it only says them back. What is printed is `set` on
# the post window by its kind, and is added to what is there: `out`, `result`, `err`
# and `info`.

# %%
TEXT = '''from clausters import Session

def chord(root, *steps):
    """The notes of a chord over root."""
    notes = [root]
    for step in steps:
        notes.append(notes[-1] + step)
    return notes

with Session() as s:
    for note in chord(60, 4, 3):
        s.synth("default", note=note)
'''

main = view(
    code(TEXT, language="python", name="code", weight=2.0), post(name="post", weight=1.0),
    split=True, title="Code", w=720, h=480).open()
editor, output = main["code"], main["post"]

output.set(info="session started\n")
output.set(out="counting: ")
output.set(out="1 2 3\n")
output.set(result="42")
output.set(err="Traceback (most recent call last):\n  ValueError: not a number\n")

# %% [markdown]
# ## What it asks
# `complete` comes as a word is typed, with the text and where the caret is, and is
# answered with a list. Here it has the names the text already holds. `saved` takes
# the mark of a changed text away.

# %%
def completions(source: str, line: int, column: int) -> list:
    """The names the text has that begin as the word at the caret does."""
    typed = re.search(r"\w*$", source.split("\n")[line - 1][:column]).group()
    names = sorted(set(re.findall(r"[A-Za-z_]\w*", source)) - {typed})
    return [{"name": name, "kind": "name", "typed": len(typed)}
            for name in names if name.startswith(typed)]


def on_code(tag, *payload) -> None:
    """Answer the editor: run what it says, or complete a name."""
    if tag == "evaluate":
        source, line = payload
        output.set(info=f"to run, from line {line}:\n")
        output.set(out=source + "\n")
    elif tag == "complete":
        source, line, column, _explicit = payload
        editor.set(completions=completions(source, line, column))


editor.on_event(on_code)
on_code("evaluate", "chord(60, 4, 3)", 11)
print([found["name"] for found in completions(TEXT + "no", TEXT.count("\n") + 1, 2)])
editor.set(saved=1)

# %% [markdown]
# ## A book
# The books are a table of contents and their pages in Markdown. `help` opens the
# one that has a heading with that name, which is how an editor asks for a word.

# %%
BOOKS = [{"prefix": "", "title": "A small book", "parts": [{"title": None, "chapters": [
    {"title": "Getting started", "path": "start.md", "children": [
        {"title": "Buffers", "path": "buffers.md", "children": []}]}]}]}]
PAGES = {
    "start.md": """# Getting started

A **session** boots a server and plays *what you write*. Read about
[buffers](buffers.md#reading) next.

1. Boot it
2. Play a note

| Verb | What it does |
|---|---|
| `boot` | starts the server |
| `quit` | stops it |

> A quote reads quieter than the text around it.
""",
    "buffers.md": """# Buffers

A buffer holds samples.

## Reading

Read a file into one:

```python
from clausters import Buffer
b = Buffer.read("a.wav")  # the whole file
print(b.frames)
```
""",
}

book = view(docs(books=BOOKS, documents=PAGES, name="docs"), title="Docs", w=560, h=420).open()
book["docs"].on_event(print)
book["docs"].set(help={"name": "Reading"})

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    main.wait()
    session.close()
else:
    print("up - type in the text; session.close() to end")
