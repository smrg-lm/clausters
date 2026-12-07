# The notes editor

The notes editor edits a sequence of notes on a **roll**: time across, pitch up
the keyboard on the left, a box for each note. It reads Standard MIDI Files,
MIDI 2.0 Clip Files, MEI scores and the sequences a multitrack holds, and a
script hands it any sequence it builds.

## Two modes

A sequence is written either as a **performance** (MIDI 1.0, MPE, MIDI 2.0, or
no MIDI format, for the engine alone) or as **notation** (a page). The roll
edits the first in **MIDI mode** and the second in **notation mode**; the mode
is the sequence's, so two rolls over one sequence are always in the same mode.

- **In MIDI mode** a note is what MIDI says it is: its start and length, its
  velocity, its channel and its curves. Edit → Channel chooses the channel the
  roll edits; the others are drawn faint and not taken.
- **In notation mode** each note is on a staff and in a voice, and the roll is
  a view of the page: a note lands on the grid of the reading and its length
  on a written value, its velocity is shown and edited as the dynamic nearest
  it, and what it sounds follows from what is written. The Notation menu
  chooses what is shown (the whole system, a part or a staff), the voice edited
  (`Ctrl+Alt+1` to `4`), how a note's colour tells them apart, and whether the
  parts write their polyphony in voices or with ties.

**Nothing the roll does changes the format.** File → Convert to notation...
(which asks the meter, the shortest value and the writing first), Convert to
MIDI 1.0, to MPE and to MIDI 2.0 make a **copy** in the new format, opened in a
roll of its own; the sequence you were editing is left as it was.

## Tools and gestures

What a plain press on the grid does is the window's **tool**, chosen with the
keys `1` to `5`, the toolbar or Edit → Tool:

| Gesture | Pointer (1) | Pencil (2) | Eraser (3) | Scissors (4) | Stretch (5) |
|---|---|---|---|---|---|
| Click on a note | selects it alone | as the pointer | removes it | cuts it where clicked | as the pointer |
| Drag a note | moves it, with the selection; by an edge, changes the length | as the pointer | erases every note crossed | | stretches the selection in time |
| Drag on empty grid | selects a time range and the notes in it | draws a note, the drag its length | erases every note crossed | as the pointer | as the pointer |
| Double click on empty grid | makes a note one grid step long | as a click | | | |

With any tool:

- `Ctrl` on empty grid makes a note, and on a note removes it; dragging on
  erases every note crossed.
- `Alt` and a click, or `Shift` and a click, add a note to the selection or
  take it out.
- `Shift` and a vertical drag on a note changes its velocity (its dynamic, in
  notation mode).

A note made is selected. With **Snap to grid** on (`G`) a note drawn or moved
lands on the grid.

**Edit monophonically** (`M`, Edit menu): a gesture never leaves two notes of
one line overlapping. A note lengthened or moved over the next shortens it, or
removes it if it covers it whole, in the same step of the history.

## Edit menu

| Entry | Key | What it does |
|---|---|---|
| Split | `E` | cuts each selected note under the cursor in two |
| Join | `J` | notes of one pitch that touch become one note; any other selection of a line is joined, each note going on into the next without a new attack |
| Unjoin | `Shift+J` | takes the joins among the selected notes away |
| Quantize | `Q` | moves the selected starts, or all of them, onto the grid |
| Step up, Step down | `Up`, `Down` | a semitone in MIDI mode, a step of the key in notation mode |
| Octave up, Octave down | `Ctrl+Up`, `Ctrl+Down` | an octave |
| Select by pitch, channel, voice or staff | | selects every note that shares it with a selected one |
| Curves | | adds a curve of the channel (modulation, expression, bend, pressure) or of each selected note (bend, pressure, timbre), as the format allows; removes the curve shown |

With nothing selected, a transposition moves every note the roll edits. A MIDI
format has no joins: there `J` makes notes of one pitch one note, and refuses
notes of different pitches.

## Notation menu

In notation mode it writes a page's marks over the selected notes, and they are
heard at once: **Slur** (`S`), **Slur joined or attacked** (`Shift+S`), **Tie**
(`T`), **Staccato** (`.`), **Tenuto** (`-`), **Accent** (`>`), **Marcato**
(`^`), **Breath** (`,`), **Pedal** (`P`), and a **Dynamic** from pp to ff. A
mark already on every selected note is taken off. In MIDI mode they are
refused.

## The lanes and the panels

Under the roll, a lane shows one thing at a time, chosen by its tabs: the
velocities, a bar per note, or one of the sequence's curves. A bar is dragged
to change its note (the selection's together, when it is selected), and a drag
across the lane draws a ramp; with the pencil it draws freehand.

**View → Events and inspector** shows a panel beside the roll: the inspector
of the selected notes (each value, or that it varies among them), where a
value typed is written on every selected note, and the list of every event,
its time as bar and beat. A row chosen in the list selects its note.

**View → Display settings** chooses how the roll draws what is beyond its
boxes: the slurs, a note's marks, the line of the pitch it sounds, the notes'
curves, and which lanes are offered.

## Files and playing

A roll opened over a file has a file of its own: New, Open..., Close File,
Save and Save As... Save writes the format's file: MEI for notation, a
Standard MIDI File for MIDI 1.0 and MPE, a Clip File for MIDI 2.0, and a
`.clseq` file for a sequence of events, whose notes name the def they play and
every key they give it, which no MIDI file says. A roll over
a multitrack's box, or opened beside another window over the same sequence, is
a view of that document and has no file verbs.

The roll plays on the engine the applications share, each note on the def its
`instrument` names (`default` when none). The defs are looked up when a play
starts, in the project and then in your data folder; a name nobody has is said
on the status line, and the other notes sound. An edit while it plays is heard
at once.

## Keys

| Key | What it does |
|---|---|
| `Space` | play or stop |
| `L`, `Shift+L` | loop, stop at end |
| `Home`, `End` | go to start, go to end |
| `R` | zoom to fit |
| `1` to `5` | pointer, pencil, eraser, scissors, stretch |
| `G`, `M` | snap to grid, edit monophonically |
| `E`, `J`, `Shift+J`, `Q` | split, join, unjoin, quantize |
| `Up`, `Down`, `Ctrl+Up`, `Ctrl+Down` | a step or an octave up or down |
| `Ctrl+Alt+1` to `4` | the voice edited, in notation mode |
| `S`, `Shift+S`, `T`, `.`, `-`, `>`, `^`, `,`, `P` | the notation marks |
| `Ctrl+X`, `Ctrl+C`, `Ctrl+V`, `Delete` | cut, copy, paste, delete |
| `Ctrl+A` | select all |
| `Ctrl+Z`, `Ctrl+Shift+Z` | undo, redo |
| `F1` | the key sheet |

## From a script

`open_app` over an `EventSequence` opens the notes editor and answers a
`NotesEditor`. A `Timeline` is rendered into a sequence first. The sequence the
script holds is the one the window edits: an edit by hand is in it at once, and
an edit through its objects is drawn in the window and undone with `Ctrl+Z`.

```python
from clausters import open_app
from clausters.seq import Timeline
from clausters.seq.event import Event

notes = Timeline([
    (0.0, Event(midinote=60, dur=1.0)),
    (1.0, Event(midinote=64, dur=1.0)),
    (2.0, Event(midinote=67, dur=2.0)),
]).render_events()
roll = open_app(notes)
roll.select_all()
roll.step_up()                  # one step of the history
roll.monophonic = True
print(roll.selected)            # the events marked on the roll
roll.play()
page = open_app(notes, view="score")    # the same sequence as a page
```

```javascript
import { openApp } from "clausters";
import { Event, Timeline } from "clausters/seq";

const notes = await new Timeline([
  [0.0, new Event({ midinote: 60, dur: 1.0 })],
  [1.0, new Event({ midinote: 64, dur: 1.0 })],
  [2.0, new Event({ midinote: 67, dur: 2.0 })],
]).renderEvents();
const roll = await openApp(notes);
await roll.selectAll();
await roll.stepUp();            // one step of the history
await roll.setMonophonic(true);
console.log(await roll.selected());     // the events marked on the roll
await roll.play();
const page = await openApp(notes, { view: "score" });   // the same sequence as a page
```

What else the handler has, beside the members every application shares. Where
Python reads or sets a property, JavaScript calls `x()` to read and `setX(v)`
to set:

| Python | What it does |
|---|---|
| `sequence`, `mode` | what the roll edits, and whether it is `"midi"` or `"notation"` |
| `play(beat)`, `pause()`, `resume()`, `stop()`, `locate(beat)`, `playing`, `end` | the transport, in beats |
| `selected`, `select(events)`, `unselect()` | the notes marked |
| `tool`, `grid`, `snap_to_grid`, `monophonic`, `channel` | how a hand edits |
| `split()`, `join()`, `unjoin()`, `quantize()` | the Edit menu |
| `step_up()`, `step_down()`, `octave_up()`, `octave_down()` | transpositions |
| `select_pitch()`, `select_channel()`, `select_voice()`, `select_staff()` | selections by what notes share |
| `add_curve(kind)`, `add_note_curve(kind)`, `remove_curve()`, `lane` | the curves and the lane shown |
| `voice`, `scope`, `color_by`, `writing` | notation mode's view and writing |
| `slur()`, `slur_join()`, `tie()`, `staccato()`, `tenuto()`, `accent()`, `marcato()`, `breath()`, `pedal()`, `dynamic(name)` | the Notation menu |
| `to_notation(meter=..., division=..., writing=...)`, `to_midi(spec)` | the conversions, as copies |
| `events_panel`, `display_panel`, `display`, `set_display(...)` | the panels and the display settings |

`open_app(notes, midi_in=True)` (`{ midiIn: true }`) writes the notes played on
a MIDI keyboard into the roll. `y_axis="hz"` (`yAxis: "hz"`) draws the pitch in
hertz instead of on keys.

The client books explain sequences and their events:
[Python](https://clausters-python.readthedocs.io/en/latest/document.html) and
[JavaScript](https://clausters-web.readthedocs.io/en/latest/document.html).
