#!/usr/bin/env python3
"""The score editor: a score that was typed, operated on, edited by hand, heard
and saved.

It opens the application, the same window a page and a standalone host open, over
a score the script goes on holding:

- a text in ABC becomes a model, and the model gets what the text had not: a bass
  staff made from the line, a title, a double bar, a slur, a crescendo;
- `open_app` opens the editor on it, and every menu, tool and palette of the
  window is a method of `editor`;
- the score is saved, opened as a roll of notes, and opened again with no menus
  around it, printing what each gesture leaves.

In the window: **click** a note to select it (Ctrl adds, Shift extends), **drag**
it along the staff, **N** to write with the letters ``a`` to ``g`` and Escape to
leave, the **space bar** to play and stop, Ctrl+Z to undo and **F1** for every
key. The editor's manual has the rest.

Needs a display and a sound card, and in a checkout the engraver, built once
(``third_party/BUILD-VEROVIO.md``). Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/notation/score_editor.py
"""

# %%
import pathlib
import sys

from clausters import Session, edit, notation, open_app

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

session = Session.live().activate()
session.gui()

# %% [markdown]
# ## A text becomes a model
# Eight bars in ABC, as a score often arrives: in a format that is not ours. `M`
# is the meter, `L` the length a letter alone means and `K` the key. ABC, MusicXML
# and MEI are read through one door, and `sheet()` is what was read, as data.

# %%
PHRASE = """X:1
T:Eight bars
M:4/4
L:1/4
K:Eb
G A B c | d2 c B | A G F G | E4 |
B c d e | f2 e d | c B A B | G4 |
"""

score = notation.Score(PHRASE, page_width=1100)
typed = score.sheet()
print(f"{sum(len(v['items']) for s in typed['staves'] for v in s['voices'])} items read")

# %% [markdown]
# ## A second staff, made from the first
# The line two octaves down, in the bass clef, stacked under itself. `transpose`
# and `stack` are two of the model's operators; the window's Transform menu has
# them all.

# %%
lower = notation.transpose(typed, -24)
lower["staves"][0]["clef"] = "F4"
score.apply({"op": "stack", "sheet": lower, "as_staff": True})

# %% [markdown]
# ## What the writer decides
# The page's text, a double bar between the halves, and a break so that the second
# one begins a line. A slur and a crescendo go from a note to another, by their
# ids, and a dynamic belongs to one.

# %%
score.apply({"op": "set_header", "header": notation.header(
    title="Eight bars", subtitle="a text, and its model",
    composer="typed, then operated on", copyright="an example of clausters",
    notes=["* the bass staff was made, not typed"])})
score.apply({"op": "set_barline", "measure": 4, "kind": "dbl"})
score.apply({"op": "set_break", "measure": 5, "kind": "system"})

top = [item["id"] for item in score.sheet()["staves"][0]["voices"][0]["items"]]
score.apply({"op": "add_spanner", "kind": "slur", "from": top[0], "to": top[3]})
score.apply({"op": "add_spanner", "kind": "crescendo", "from": top[0], "to": top[7]})
score.apply({"op": "set_marks", "id": top[0], "marks": notation.marks(dynamic="p")})
score.apply({"op": "set_marks", "id": top[7], "marks": notation.marks(dynamic="f")})

# %% [markdown]
# ## The editor
# It opens over the score the script holds: from here on `score` reads what the
# window has, and what is done to either is in one history. `value` is what the
# next note written lasts, an eighth.

# %%
editor = open_app(score, title="Eight bars", width=1100, height=800)
editor.value = (1, 8)

# %% [markdown]
# ## What the window does, said from here
# A fermata on the last note, as the Ornaments palette puts one on what is
# selected. Ctrl+Z in the window takes it away.

# %%
editor.select([top[-1]])
editor.ornament("fermata")
editor.select([])

# %% [markdown]
# ## Its file, and its notes
# Saved once, the score has a file, and Ctrl+S writes it again without asking. It
# is MEI, with the marks, the page and its text.
#
# `render_events` is the score as a sequence, a channel to a voice, with the
# crescendo as the channels' automation. It is what the space bar plays, and the
# notes editor opens it. What is done there stays in that sequence.

# %%
print(f"saved to {editor.save(str(OUT / 'eight_bars.mei'))}")
roll = open_app(score.render_events(), title="The score, as a roll")

# %% [markdown]
# ## The page with nothing around it
# `edit` opens the score with no menus and no tools, for a script that has the
# methods at hand; the keys are the same. `on_change` is called once for each
# gesture, and prints each voice as rows of a pitch and a duration. A score has
# one editor, so the first is closed.

# %%
editor.close()
page = edit(score, title="The page alone", width=900, height=600)


def rows():
    for voice in score.render_events().separate("voice"):
        print(voice.to_rows("midinote", "dur", line=True))


page.on_change = rows
rows()

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    page.wait()
    session.close()
else:
    print("up - edit in either window, session.close() to end")
