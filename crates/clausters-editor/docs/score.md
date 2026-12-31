# The score editor

The score editor edits a symbolic score: staves, notes and the marks written
on them, engraved as pages. It saves MEI, and reads MEI, MusicXML, ABC and
Plaine & Easie.

A score of another format is converted as it opens, and the conversion does
not take everything: an ABC's first and second endings, or the tunes after the
first in a file of several. What was not read is said on the status line as the
window opens, so write it again before saving; the file you opened is left as
it is.

## The window

- **The page** is the score engraved on its paper, A4 until another is chosen,
  as fixed pages one under the other: resizing the window shows more or less
  of them and never moves the music. A drag on blank paper lets the
  selection go and pans, and `Ctrl` with the wheel zooms. View → Continuous shows the score as one long system
  with no pages, and View → Page goes back. Music smaller than the window, a
  short system or a page zoomed out, stands in the middle of it.
- **The toolbar** holds what you reach for while writing: the note values, the
  dot, the rest, the accidentals, the common articulations, a tie, a triplet,
  the voice, note entry, and at the end the transport.
- **The palettes**, beside the page, hold everything that can be written, each
  a [panel](applications.md#panels) that folds: notes, accidentals,
  articulations, ornaments, lines, text, dynamics, measures, repeats and
  jumps, keys and clefs, and staves. The notes open with the window and the
  others folded, since a column shares its height among the panels open in
  it; every one of them may be folded, and View → Palettes shows or hides
  each. An entry says what it is when
  the pointer rests on it, and acts on what is selected: a triplet divides
  the note into three in its own time ([Tuplets](#tuplets)), a line put on one note runs to the next one, an arpeggio goes on the chords selected, and a
  system or page break goes after the last measure selected, so the next
  one starts the line or the page. An entry refused says why on the status
  line.
- **The status line** says what is selected or under the pointer.

## Selecting and moving

| Gesture | What it does |
|---|---|
| Click on a note | selects it; on a notehead of a chord, that note alone, and on the chord's stem, the chord |
| Drag a note | moves it up or down its staff |
| Click on a staff, off the notes | selects the measure, an empty one too, on that staff |
| `Ctrl` and a click | adds a note to the selection, or takes it out |
| `Shift` and a click | extends the selection to there, across the staves between; from a measure to another, every measure between |
| Click on a slur, a dynamic, a hairpin, an ornament, a syllable or a tempo mark | selects it |
| Double click on a text of the page, a syllable, a fingering, a chord symbol, or a tempo, direction or rehearsal mark | types over it, where it is drawn, as a text field: a click in it places the caret, a double click selects a word, `Shift` and a click or a drag select, `Ctrl+Z` undoes the typing, `Enter`, `Tab` or a click elsewhere writes it and `Escape` leaves it as it was |

A tempo mark, a direction or a rehearsal mark stands at a point of the music:
writing over the note or the rest under it leaves it there. A measure selected
stays so when its meter changes, with the notes it holds then.

Only notes are dragged. A command acts on what is selected: with a slur
selected, `Delete` removes the slur and not its notes; with a dynamic
selected, another dynamic from the palette replaces it.

| Key | What it does |
|---|---|
| `Delete`, `Backspace` | leaves silence where the selected notes were, nothing after them moving; takes a selected note out of its chord, and a selected slur, dynamic or mark away. A slur or a hairpin whose first or last note goes stays over the notes left, and goes with them when one is left |
| `Up`, `Down` | moves the selected notes a step, onto the note of the key: an accidental stays behind |
| `Ctrl+Up`, `Ctrl+Down` | an octave |
| `Left`, `Right` | selects the item before or after |
| `Ctrl+2` to `Ctrl+9` | divides each selected item into a [tuplet](#tuplets) of that many |
| `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | [copy, cut and paste](#copying-and-pasting) |
| `Escape` | selects nothing |

The secondary button selects what is under it and opens the menu of what can be
done to it:

- on a note or a rest, the Edit, Notes and Notation entries;
- on a slur, a hairpin, a dynamic, a tuplet's bracket or any other mark, its
  deletion, and the marks that can take its place;
- on a measure, whether on its staff or on its clef, its key, its meter or its
  barline, the clipboard and the Measures entries;
- on the paper or the page's text, a paste, the page's setup and its text.

## Note entry

Writing is a mode, **note entry**: `N`, the toolbar's pencil or Notes → Note
entry turn it on, and `Escape`, `N` or a play turn it off. In it an edit cursor
stands on a staff, in a voice, at a time: on what was selected, where it was
last left, or at the first beat. What is written goes there, **over what was
there**: nothing after it moves, and a value longer than what is left of the
bar goes on into the next one, tied. What passes the end of the last bar is not
written, and the cursor stops there: writing adds no bars. To go on, add them
with Measures → Insert after, which in note entry adds one after the cursor's.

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
voice, it adds the pitch pressed to that chord. An accidental chosen with no
note selected, as after a rest, applies to the next note written. An undo takes
the note away and puts the cursor back where it was written.

## Changing a value

A note already written takes another value the way it was given its first: select
it and press `1` to `7`, or `.` for the dot, or choose the value on the toolbar.
Notes → Longer and Notes → Shorter double and halve it, and are how the note
just written is changed without leaving note entry, where the digits choose the
value of the next one.

**It is written again where it is**, and nothing else moves. Made shorter, it
leaves a rest after it; made longer, it takes the place of what follows, and
what passes the end of the last bar is not written. Several notes selected are
written one after another, so none of them covers the next.

To make a whole passage slower or faster and have the rest of the music move
along, use Transform → Augment, Diminish or Stretch....

## Tuplets

A **tuplet** divides a length into another number of equal values: three
eighths in the time of two, five sixteenths in the time of four. It is a space
of time as a bar is, and it is written in the same way.

In note entry, choose the value to divide and press `Ctrl` and the number:
`5`, a quarter, then `Ctrl+3` makes a triplet of three eighths at the cursor.
The tuplet is made of rests, the first of them the note that was already
there, if one was; **the cursor goes to its first rest and the eighth becomes
the value in hand**, so the letters fill it at once, each moving on by what an
eighth of the triplet lasts. Past the last one the cursor is out of it, on the
next beat. Outside note entry, `Ctrl` and the number divides the notes and
rests selected.

`Ctrl+2` to `Ctrl+9`, and Notes → Tuplet with the same names, choose the usual
proportion for the number. Notes → Tuplet → Other... takes any other: `11`, or
`7:8` for seven in the time of eight.

Every tuplet follows one rule, whatever its number:

- **Any value may be written in it**, not only its own: a quarter and an
  eighth fill a triplet of eighths. A value longer than what is left of the
  tuplet goes on into what follows, tied: a quarter on the last eighth of a
  triplet is that eighth and a plain one, or the first eighth of the next
  triplet.
- **Its rests are written over** like any other rest, by typing or by a press on
  the staff, and nothing outside it moves.
- **It may cross a barline.** It is drawn as a bracket on each side, with the
  note the barline cuts tied, and is still one tuplet: either bracket selects
  it.
- **It may hold another.** `Ctrl` and a number inside a tuplet divides the
  value in hand there, to any depth, and the cursor comes out of each where it
  ends. The status line names the tuplets the cursor is in.
- **Click on its number or its bracket and press `Delete` to take it away**:
  its first note has the whole length again.

## Beams

Notes shorter than a quarter are beamed as they are written, by **the groups of
their measure**: a quarter each in 2/4, 3/4 or 4/4, a dotted quarter in 6/8, 9/8
or 12/8, and 3 and 2 eighths in a 5/8. A rest or a longer note ends a beam.

Measures → Beam Groups... says others, from the first measure selected until the
next that says others or changes the meter: `2+3` in a 5/8, `2+2` in a 4/4 for a
beam to each half, `3+3+2/8` for lengths counted in eighths. `none` leaves every
note with its flag, as vocal music is often written, and `meter` goes back to
what the meter gives.

Notation → Beam, and the palette of lines, beam the notes selected by hand:

| Entry | What it does |
|---|---|
| Join | one beam from the first note selected to the last, over any group; with one note, to the next |
| Break Before | ends the beam before the note selected, and starts another at it |
| None | takes the notes selected out of their beam |
| By the Meter | gives the groups of the notes selected their measure's beams again |

What is beamed by hand stays so while the rest of the measure is written. The
document holds every beam there is, so a file opened from somewhere else has the
beams it was written with, and none where it says none: select the notes and
choose By the Meter to beam them.

## Copying and pasting

`Ctrl+C` copies the notes selected and `Ctrl+X` copies them and leaves silence.
`Ctrl+V` pastes them at the cursor in note entry, or where what is selected
starts: a note, a rest or a measure.

**A paste writes over what is there**, as writing a note does: the bars are
already on the page, and what is pasted fills them without moving anything
after it. To make room for something instead, insert the measures first
(Measures → Insert before or Insert after) and paste into them.

**What is pasted is what was copied**: its notes, its values and its marks,
whatever was under it. A tuplet it lands on is replaced whole, with a rest for
what of it was not covered, and a paste inside one starts where the tuplet
does. Copied from several staves, it goes on as many, from the one it is pasted
on down. What there is no room for, under the last staff or past the last
measure, is left out, since neither is added. A note goes in whole or not at
all, and so does a tuplet.

What is copied is the stretch from the first note selected to the last, with
the slurs, the marks and the lyrics of its notes. A note in the middle that is
not selected is pasted as a rest, and a tuplet is copied whole. Notes of one
voice go into the voice the cursor is in; a passage of several voices or
staves keeps them. In note entry the cursor goes on past what was pasted.

## Menus

| Menu | What it holds |
|---|---|
| File | New, Open..., Open Recent, Close File, Save, Save As..., Page Setup..., Page Text..., Paper, Orientation, Export MIDI..., Export Clip..., Close |
| Edit | undo, redo, cut, copy and paste, select all, delete, silence |
| View | Page or Continuous |
| Transport | the transport, Stop at end and the metronome |
| Notes | note entry, the value, a step or an octave, the length, a tie, a tuplet, the other voice |
| Notation | slur, crescendo, diminuendo, beams, dynamics, articulations, ornaments |
| Measures | insert and remove, the meter (**Other...** takes any, such as 7/8), the beam groups, the barline, a system or page break |
| Transform | transpose by an octave or a fifth, invert, retrograde, augment, diminish, repeat; Transpose..., Stretch... and Repeat... ask how much |

An entry that ends in `...` opens a dialog: the page's text (title, subtitle,
composer, lyricist and the rest, and the footnotes), the margins and the staff
height, the amount of a transformation. Nothing is written until OK, and then
it is one step of the history.

**File → New** makes a score of one staff in the treble clef, common time and
C major, with four empty bars and no file. **Export MIDI...** and **Export
Clip...** write what the score plays as a Standard MIDI File or a MIDI 2.0 Clip
File, under the score's own name unless you give another. A score read from another format is saved as MEI, so its first Save asks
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

Transport → **MIDI output** plays it out of a MIDI output, one of the
application's own or a device, in place of its instruments, for as long as the
window is open. **MIDI ports...** makes and closes the application's own
([MIDI ports](applications.md#midi-ports)).


## From a script

Everything this chapter shows a hand doing, a script does too:
[The score editor from a script](score-script.md).
