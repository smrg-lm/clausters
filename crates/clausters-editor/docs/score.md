# The score editor

The score editor edits a symbolic score: staves, notes and the marks written
on them, engraved as pages. It saves MEI, and reads MEI, MusicXML, ABC and
Plaine & Easie.

## The window

- **The page** is the score engraved on its paper, A4 until another is chosen,
  as fixed pages one under the other: resizing the window shows more or less
  of them and never moves the music. A drag on blank paper pans, and `Ctrl`
  with the wheel zooms. View → Continuous shows the score as one long system
  with no pages, and View → Page goes back.
- **The toolbar** holds what you reach for while writing: the note values, the
  dot, the rest, the accidentals, the common articulations, a tie, a triplet,
  the voice, note entry, and at the end the transport.
- **The palettes**, beside the page, hold everything that can be written, in
  groups that fold: notes, accidentals, articulations, ornaments, lines, text,
  dynamics, measures, keys and clefs, and staves. An entry says what it is when
  the pointer rests on it.
- **The status line** says what is selected or under the pointer.

## Selecting and moving

| Gesture | What it does |
|---|---|
| Click on a note | selects it |
| Drag a note | moves it up or down its staff |
| Click on a staff, off the notes | selects the measure |
| `Ctrl` and a click | adds a note to the selection, or takes it out |
| `Shift` and a click | extends the selection to there, across the staves between |
| Click on a slur, a dynamic, a hairpin, an ornament or a tempo mark | selects it |
| Double click on a text of the page | types over it, where it is drawn: a click in it places the caret, a double click selects a word, `Shift` and a click or a drag select, and a click elsewhere writes it |

Only notes are dragged. A command acts on what is selected: with a slur
selected, `Delete` removes the slur and not its notes; with a dynamic
selected, another dynamic from the palette replaces it.

| Key | What it does |
|---|---|
| `Delete`, `Backspace` | removes what is selected |
| `Up`, `Down` | moves the selected notes a step |
| `Ctrl+Up`, `Ctrl+Down` | an octave |
| `Left`, `Right` | selects the item before or after |
| `Escape` | selects nothing |

## Note entry

Writing is a mode, **note entry**: `N`, the toolbar's pencil or Notes → Note
entry turn it on, and `Escape`, `N` or a play turn it off. In it an edit cursor
stands on a staff, in a voice, at a time: on what was selected, where it was
last left, or at the first beat. What is written goes there, **over what was
there**: nothing after it moves, and a value longer than what is left of the
bar goes on into the next one, tied.

| Key | What it does |
|---|---|
| `A` to `G` | writes that note, in the octave nearest the one before, and moves on |
| `Shift` and `A` to `G` | adds that pitch to the chord just written |
| `1` to `7` | the value: 64th, 32nd, 16th, eighth, quarter, half, whole |
| `.` | dotted, on or off |
| `0` | writes a rest |
| `Up`, `Down`, `Ctrl+Up`, `Ctrl+Down` | the note just written, a step or an octave |
| `Left`, `Right` | the cursor back or forward a note |
| `Ctrl+Left`, `Ctrl+Right` | the cursor to the bar before or after |
| `Alt+Up`, `Alt+Down` | the cursor to the staff above or below |
| `Ctrl+Alt+1` to `4` | writes in that voice from here on |

A press on a staff writes at the time it fell at; on a note of the cursor's
voice, it adds the pitch pressed to that chord. An accidental chosen with
nothing selected applies to the next note written.

## Menus

| Menu | What it holds |
|---|---|
| File | New, Open..., Open Recent, Close File, Save, Save As..., Page Setup..., Page Text..., Paper, Orientation, Export MIDI..., Export Clip..., Close |
| Edit | undo, redo, the clipboard, select all |
| View | Page or Continuous |
| Transport | the transport, and Stop at end |
| Notes | note entry, the value, a step or an octave, the length, a tie, the other voice |
| Notation | slur, crescendo, diminuendo, dynamics, articulations, ornaments |
| Measures | insert and remove, the meter, the barline, a system or page break |
| Transform | transpose by an octave or a fifth, invert, retrograde, augment, diminish, repeat; Transpose..., Stretch... and Repeat... ask how much |

An entry that ends in `...` opens a dialog: the page's text (title, subtitle,
composer, lyricist and the rest, and the footnotes), the margins and the staff
height, the amount of a transformation. Nothing is written until OK, and then
it is one step of the history.

**File → New** makes a score of one staff in the treble clef, common time and
C major, with four empty bars and no file. **Export MIDI...** and **Export
Clip...** write what the score plays as a Standard MIDI File or a MIDI 2.0 Clip
File. A score read from MusicXML or ABC is saved as MEI, so its first Save asks
where.

## Playing

The score plays on the engine the applications share, and the page's cursor
follows it, at the score's tempo (120 quarters a minute where it states none).
Repeats, endings and jumps are played in order, the pedal holds, an octave
line or a transposing staff moves the pitch, a tremolo repeats its notes.

A selection is what plays: a measure, several notes, or everything, played once
or, with the loop on (`L`), over and over. One note selected is where the play
starts. With nothing selected it plays from the cursor to the end. Stop at end
is on, since a score ends with its last bar.

## From a script

`open_app` over a symbolic `Score` opens the score editor and answers a
`ScoreEditor`. The editor edits that very score: `score.sheet()` and
`score.mei()` read every edit, made by hand or by the script.

```python
from clausters import open_app
from clausters.notation import Score

score = Score.read("song.mei")
editor = open_app(score)
editor.set_text("title", "Eight bars")
editor.entry = True             # note entry
editor.value = (1, 8)           # eighths
for pitch in "CEGC":
    editor.write(pitch)
editor.transform("transpose", semitones=12)
editor.play()
editor.save()
editor.export("song.mid")
```

```javascript
import { notation, openApp } from "clausters";

const score = await notation.Score.read("song.mei");
const editor = await openApp(score);
await editor.setText("title", "Eight bars");
await editor.setEntry(true);    // note entry
await editor.setValue([1, 8]);  // eighths
for (const pitch of "CEGC") await editor.write(pitch);
await editor.transform("transpose", { semitones: 12 });
await editor.play();
await editor.save();
await editor.export("song.mid");
```

Each menu entry and palette entry is a member of the handler. Over the
selection: `move`, `scale`, `articulation`, `dynamic`, `ornament`, `grace`,
`accidental`, `clear_marks`, `tie`, `silence`, `delete`, `voice`, `mark`,
`lyric`, `beat_repeat`, `control`, `set_clef` and `spanner`. Over the measures
the selection covers: `insert_measures`, `remove_measures`, `set_barline`,
`set_break`, `set_meter`, `set_key`, `set_ending`, `navigation` and
`measure_repeat`; over its staves, `set_staff` and `group`. The page:
`set_page`, `layout`, `set_text`. Note entry: `entry`, `value`, `dotted`,
`rest`, `write`, `chord`, `enter_rest`, `entry_voice` and the cursor's moves.
The file: `new_file`, `open_file`, `close_file`, `save`, `export`, `unsaved`.
JavaScript spells them in camelCase, and sets a property with `setX(v)`.

`selected` is what is selected, as the score's item ids, and `select(ids)`
selects from the script by the page's element ids. `refused` says why the
last command was refused.

`open_app(sequence, view="score")` (`{ view: "score" }`) opens a sequence of
notes on a page: the score editor over the sequence, which an edit on the page
changes only where it changed the page.

The client books go further:
[Python](https://clausters-python.readthedocs.io/en/latest/document.html) and
[JavaScript](https://clausters-web.readthedocs.io/en/latest/document.html).
