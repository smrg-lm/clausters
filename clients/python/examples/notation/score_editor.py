#!/usr/bin/env python3
"""The **score editor**: a document somebody else typed, operated on, edited
by hand, played, saved and rendered.

The notation example, whole. It opens a document in the score editor -- the
application the shared crate writes once, the same window a page opens and a
standalone host opens -- and goes through everything a score is here: a model
the script operates on, a page a hand edits, a sound the application plays, a file,
and a sequence a roll can take.

What it shows, in the order it does it:

* **A document becomes a model.** The phrase below is ABC. Read into the
  model (`clausters.notation.Score.sheet`), everything the model can do
  applies to it -- and the editor writes the page from that model when it
  opens, so a press on a note names an item of it at once.
* **What was typed once can be operated on.** The bass staff under the typed
  line is *made here*, with the model's operators: a copy transposed down two
  octaves, re-clefed and stacked under the line. The title, a double bar, a
  system break, a slur, a crescendo and two dynamics are written into the
  model the same way. These are the script's edits, made through the score
  before the window opens; the same operators are the window's Transform
  menu.
* **`open_app(score)` opens the editor over the very score the script holds.**
  It returns the editor, as `open_app` does for every structure; the edited data is
  read on the score passed in, which *is* the edited one.
* **The window is the application's.** Nothing in it is this script's:
  - the **menu bar** holds every action the editor has -- the file, the
    paper, the layout, the value a note is written with, the marks, the
    measures (a meter, a barline, a break), the transformations -- and an
    entry that ends in three dots opens a dialog over the window (the page's
    text, its margins, a transformation's parameter, a file's path);
  - the **toolbar** holds what a hand reaches for while it writes: the value
    the next note takes, its dot, whether it is a rest and its accidental (the
    input state, which is also `editor.value`, `editor.dotted`, `editor.rest`
    and `editor.next_accidental`), the articulations, a tie and a triplet for
    what is selected, the voice, the layout, and at the far edge the
    transport. Each tool is drawn with the engraver's own symbol, and with
    the editor's own drawing where the engraver's face has none (a tie, a
    barline, a hairpin);
  - the **palettes**, beside the page, are what can be written: a kind of
    element to a folding group -- accidentals, articulations, ornaments,
    lines, dynamics, measures -- each entry a verb over what is selected, and
    what it is said in a sentence when the pointer rests on it.
* **A gesture names a place; the editor names the note.** A click selects a
  note and the status line under the page says what it is. A drag moves it
  along the staff -- only a note drags; a slur or a time signature is selected
  and never displaced. A press on a staff selects the measure it fell in.
* **Writing is a mode, note entry**: N, or the toolbar's pencil, puts an edit
  cursor on what is selected, and Escape takes it away. A letter ``a`` to
  ``g`` writes that pitch at the cursor, of the value in hand (an eighth,
  below), over what was there -- nothing after it moves -- and the cursor goes
  on; Shift and a letter adds to the chord, the arrows move the cursor, and
  Ctrl+Alt+2 puts it in the second voice. A press on a staff writes at the
  time it fell at, or into the chord of the note there. Playing leaves it.
* **Several notes are selected at once.** Ctrl+click adds a note to the
  selection or takes it out; Shift+click extends the selection to the note
  clicked, in time and across the staves between.
* **Everything drawn can be picked, and a verb means what is picked.** A
  press on the slur, the crescendo or a dynamic selects it, and the status
  line says what it is; Delete takes away the slur and not its notes, and a
  dynamic from the palette replaces the one selected. Outside note entry the
  keys are the selection's: Delete, Up and Down for a step, Left and Right
  for the note beside it, Escape to let it go.
* **A selection is a stretch to play.** A measure pressed on its staff, a
  selection extended with Shift or several notes are played from the first
  to the end of the last, once, or over and over with the loop on (L, the
  toolbar's switch and the menu's are one switch); one note picked is where
  a play starts.
* **A pick and a method call are one path.** Every entry of the menu, every
  tool and every palette entry is one of the editor's verbs, and each verb is
  a method: the fermata on the last note is put there by this script
  (`select`, `ornament`), as the Ornaments palette would.
* **The score plays in the application, and the page's cursor follows it.** The
  space bar, the toolbar's transport and the Play menu play it from where the
  selection starts -- several notes selected are the stretch a loop repeats
  -- on a transport of its own (`editor.play`, `editor.stop`). An edit made
  while it plays is heard on from where the position is.
* **The paper is the score's, and the way of looking at it is the window's.**
  The score opens as pages of A4, fixed whatever the window's size: drag on
  blank paper to pan, turn the wheel with Ctrl to zoom. File, Paper lays it
  out on another (an edit like any other, written into the MEI); View switches
  to one continuous system and back, which edits nothing.
* **The page has text of its own.** The title and its subtitle, the composer,
  a copyright line and a footnote are fields of the score, each written in a
  cell of the page's head or foot. A click on one says which field it is on
  the status line, and a double click types over it where it is drawn (Enter
  writes it, Escape leaves it); File, Page text edits them all.
* **A score is saved as itself.** The script saves it once (`editor.save`),
  so the file is the score's and Ctrl+S, or File, Save, writes it again
  without asking; File, Open reads another document in its place, with a
  history of its own, and the window goes on as the host's.
* **A score is rendered into a sequence, one way.** `score.render_events()`
  is what plays, and `roll()` opens it in the notes editor: the notes, a
  channel to a voice, and the crescendo as each channel's automation. File,
  Export writes the same sequence as a MIDI file or a clip.
* **One undo order.** Ctrl+Z and Ctrl+Shift+Z over the window walk the
  editor's entries and the script's alike.
* **The chrome is optional, and the keys are not chrome.** `alone()` opens
  the same score with `edit`, which has no chrome: the page in its scroll over the
  status line, and nothing else composed around it -- the light window of a
  script that edits through the handle. The keys stay, and F1 shows them all
  on a sheet its close mark or Escape takes down. What a hand writes there is
  read where everything else is, on the score: `on_change` is told once per
  gesture, and prints the rows of the sequence the score renders into, a
  voice at a time.
  The whole window is closed first: a second editor over the score would draw
  on the first one's widgets, so `open_app` hands back the editor that is open.
* **Closing loses nothing.** The score is the script's: the window closes at
  once, by its close mark or File, Close, changes and all, and the score
  keeps them -- to save, read, or open again. Only a standalone host's
  window, the score's one holder, asks first.

The engraver is **libverovio**, which ships inside the installed package. In a
source checkout, build and stage it once (``third_party/BUILD-VEROVIO.md``)::

    third_party/build-verovio.sh
    python clients/python/build_native.py

Then, with the client importable::

    python clients/python/examples/notation/score_editor.py

**Click** a note to select it; the status line says what is selected.
**Ctrl+click** another to add it, **Shift+click** one to select everything up
to it. **Drag** a note up or down the staff to move it (which is not
transposition: it takes the key signature's alteration for the letter it lands
on). **Press N** to write: type ``c d e``, and they replace what was under
the cursor with eighths; **Shift+E** adds an E to the chord just written,
**Escape** leaves. The **space bar** plays and stops. **A score dragged from
the desktop's file manager onto the page** (MEI, MusicXML, ABC) opens in a
window of its own; this one is left as it is.
Close the window to stop. Needs an audio device, a display and a GPU. The file
it saves goes to ``clients/python/examples/out/``.

This file is organized as ``# %%`` cells (the VS Code / Jupyter convention):
step through it with Shift+Enter and the window stays up between cells, or run
it as a plain script.
"""

# %%
import os
import sys

from clausters import Session, edit, open_app
from clausters import notation

# Eight bars in ABC -- a score as it usually arrives: typed by somebody else, in
# a format that is not ours. `M:` is the meter, `L:` the length a bare letter
# means, `K:` the key (E flat, so every B, E and A is flat and none of them
# carries a sign). A letter is a note, `/` halves it, a digit multiplies it and
# `|` bars it.
PHRASE = """X:1
T:Eight bars
M:4/4
L:1/4
K:Eb
G A B c | d2 c B | A G F G | E4 |
B c d e | f2 e d | c B A B | G4 |
"""

# Where the score is saved: the examples' own directory for what a run leaves.
SAVED = os.path.normpath(os.path.join(
    os.path.dirname(os.path.abspath(__file__)), os.pardir, "out", "eight_bars.mei"))

# %% [markdown]
# ## Open it, and read it
# The engraver reads ABC, MusicXML and MEI through one loader and normalizes
# what it loaded, so there is one input format by the time the model sees it.

# %%
score = notation.Score(PHRASE, page_width=1100)
typed = score.sheet()          # raises if the document could not be read
print(f"read {sum(len(v['items']) for s in typed['staves'] for v in s['voices'])} "
      f"items out of a document that was only text")

# %% [markdown]
# ## A second staff, made rather than typed
# verovio's ABC importer writes one staff whatever the source says, so the
# grand staff below is not in the document: it is the model's. A copy of the
# line goes down two octaves, takes the bass clef, and `stack` puts the two on
# one system -- a brace and one barline through both. `transpose` and `stack`
# are two of the model's operators; the window's Transform menu holds them all.

# %%
lower = notation.transpose(typed, -24)
lower["staves"][0]["clef"] = "F4"
score.apply({"op": "stack", "sheet": lower, "as_staff": True})

# %% [markdown]
# ## The decisions that are the writer's, not the engraver's
# A title, a double bar dividing the two halves, a system break so the second
# half starts a line -- and two spans that no single note could carry: a slur
# over the opening figure and a crescendo under it. None of these changes a
# note; all of them are statements, and a statement is stored.

# %%
score.apply({"op": "set_header",
             "header": notation.header(title="Eight bars",
                                       subtitle="a document, and its model",
                                       composer="typed, then operated on",
                                       copyright="an example of clausters",
                                       notes=["* the bass staff was made, not typed"])})
score.apply({"op": "set_barline", "measure": 4, "kind": "dbl"})
score.apply({"op": "set_break", "measure": 5, "kind": "system"})

top = [item["id"] for item in score.sheet()["staves"][0]["voices"][0]["items"]]
score.apply({"op": "add_spanner", "kind": "slur", "from": top[0], "to": top[3]})
score.apply({"op": "add_spanner", "kind": "crescendo",
             "from": top[0], "to": top[7]})
score.apply({"op": "set_marks", "id": top[0],
             "marks": notation.marks(dynamic="p")})
score.apply({"op": "set_marks", "id": top[7],
             "marks": notation.marks(dynamic="f")})

# %% [markdown]
# ## The editor
# The window is the application's, whole: the menu bar, the toolbar, the
# palettes beside the page, the status line under it. It runs in the GUI host,
# with the engraver and the playback, and this script is its handler: from here
# on `score` reads and writes what the window holds, and when the window goes it
# holds what the window left it as.

# %%
session = Session.live().activate()
session.gui()          # the host the editor opens on

editor = open_app(score, title="Score editor (a document, and its model)",
              width=1100, height=800)
editor.value = (1, 8)          # note entry writes eighths

# %% [markdown]
# ## A pick and a method call are one path
# The Ornaments palette puts a fermata on what is selected. So does this: the
# last note of the line is selected and given one, as one step of the history
# -- Ctrl+Z over the window takes it back.

# %%
editor.select([f"n{top[-1]}"])
editor.ornament("fermata")
editor.select([])

# %% [markdown]
# ## The score's file
# Saved once, the file is the score's: Ctrl+S and File, Save write it again
# without asking. It is the score itself, as MEI -- notes, marks, the slur and
# the crescendo, the page and its text -- and reading it back is the same page.

# %%
os.makedirs(os.path.dirname(SAVED), exist_ok=True)
print(f"saved to {editor.save(SAVED)}")


# %%
editor.on_closed(lambda: print("window closed"))
print("click a note to select it (Ctrl adds, Shift extends), drag one up or "
      "down the staff, N to write (a to g, Escape leaves); the space bar "
      "plays, and the menus, the toolbar and the palettes act on the selection")


# %% [markdown]
# ## The score as a roll
# `render_events` renders the score into a sequence, one way: the notes, each
# on its voice's channel, and the crescendo as the automation of both staves'
# channels. It is what the space bar plays, and `roll()` opens it in the notes
# editor -- where what is done to it stays in that sequence.

# %%
def roll():
    """The score as it stands, rendered and opened as a roll."""
    return open_app(score.render_events(), title="The score, rendered")


# %% [markdown]
# ## The page alone, and the notes back in the script
# The chrome is how a hand reaches what the editor does when nothing else can:
# a standalone host has only the window. A script has the handle, so it can
# open the same score with none of it -- `edit` is the page in its
# scroll over the status line, with nothing else composed around it and so
# nothing to send or to keep current. The keys are not chrome and stay: N and
# the letters write, the arrows and Delete act on the selection, the space bar
# plays, Ctrl+Z walks back, and F1 lists them all. What a hand writes there is read on the score, like everything else:
# `on_change` is told once per gesture, and what it prints is the score as the
# code would take it on -- each voice of the sequence it renders into
# (`separate`) as rows of `(midinote, dur)` played back to back (`to_rows`): a
# chord is a list, a silence `None`.
# The whole window is closed first: `open_app` over a score with an editor open on
# it hands that one back, since a second window over the score would draw on
# the first one's widgets.

# %%
def alone():
    """The same score in a window with no chrome, which prints the rows it
    renders into, a voice at a time, after each gesture."""
    editor.close()
    page = edit(score, title="The page alone", width=900, height=600)

    def rows():
        voices = score.render_events().separate("voice")
        return [voice.to_rows("midinote", "dur", line=True) for voice in voices]

    page.on_change = lambda: print(rows())
    return page


# %%
def run():
    """Hold the window open until it is closed. Nothing is driven here: the
    host's event loop delivers every gesture to the editor."""
    editor.wait()


# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    try:
        run()
    finally:
        session.close()
else:
    print("editor up - run() to hold the window, roll() to see the score as a "
          "roll, alone() for its page with no chrome, session.close() to end")
