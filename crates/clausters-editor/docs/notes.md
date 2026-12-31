# The notes editor

The notes editor edits a sequence of notes on a **roll**: time across, pitch up
the keyboard on the left, a box for each note. It reads Standard MIDI Files,
MIDI 2.0 Clip Files, MEI scores and the sequences a multitrack holds, and a
script hands it any sequence it builds.

## Two modes

The roll shows a sequence in one of two modes, and which one is the window's: two
rolls over one sequence may be each in its own. **Notation → Notation mode**
goes from one to the other, and changes nothing in the sequence.

- **In events mode** a note is as it is played: its start and length, its
  velocity, its channel and its curves. Edit → Channel chooses the channel the
  roll edits; the others are drawn faint and not taken, and the lanes offered are
  that channel's curves and those of every channel.
- **In notation mode** the roll shows the page the sequence reads as: each note
  is on a staff and in a voice, a note lands on the grid of the reading and its
  length on a written value, and its velocity is shown and edited as the dynamic
  nearest it. The Notation menu chooses what is shown (the whole system, a part
  or a staff), the voice edited (`Ctrl+Alt+1` to `4`), how a note's colour tells
  them apart, and whether the parts write their polyphony in voices or with ties.

A sequence written as a page, as a score's file is, opens in notation mode, and
any other in events mode. **An edit in notation mode writes to the sequence what
it changed on the page and nothing else**: a take played by hand keeps every
time and velocity it was played with, except in the notes edited. What such a
note sounds then follows from what is written.

**Turning the mode on asks what the page needs and the sequence does not say**,
with what the notes suggest already filled in. What the sequence does say is
shown and not asked, and where it says all of it the mode is on at once. The
answer is kept in the sequence, as one step of its history, so it is asked once:

| Field | What it decides |
|---|---|
| Meter | the bars, as `3/4` |
| Key signature | the signs at the start of each staff, and how a note off them is spelled |
| Shortest value | the finest plain value a note starts on: a note between two is written at the nearer one |
| Tuplets | the tuplets a beat may be written in, where they fit its notes clearly better than the plain values, down to the shortest value: with `Sixteenth`, `Triplets` reads three eighths to a beat and six sixteenths |
| Polyphony | two voices a staff, one, or one with ties |

Tuplets is already chosen where the notes start on a triplet or a plain value,
as they do when they were drawn on a triplet grid, and a page opened over the
sequence is written with the same ones with nothing asked. What was played by
hand opens with `None`, since a swung or a loose beat would be read as a triplet:
choose it where the music has them.

## A sequence, or MIDI

A roll edits either a **sequence**, which holds everything a note may say here,
or notes written for a **MIDI** specification (MIDI 1.0, MPE or MIDI 2.0), which
hold what it says and are what a MIDI file opens as. The cell under the keyboard,
beside the lane's tabs, says which. Over MIDI, what the specification has no word for is refused, with
the conversion that gives it: it has no notation mode, no joins between pitches
and no curves but its own.

**Nothing the roll does changes one into the other.** File → Convert to
sequence, Convert to MIDI 1.0, to MPE and to MIDI 2.0 make a **copy**, opened in a
roll of its own; the notes you were editing are left as they were. Converted to
MIDI, a sequence leaves out its notation, the defs its notes play and the joins
between pitches. Neither does the page of the score editor opened over the same
sequence change it: a note written there is written as the sequence writes one.

**A note has two lengths**, and they may differ: the **written** one, `dur`, is
the time from its attack to the next, and the **sounding** one, `sustain`, is
how long it is heard. A staccato quarter is written as a quarter and sounds half
of it. A sequence holds both, so a pattern's legato is kept, and MIDI holds what
sounds, from the note on to the note off: its page takes the written lengths from
it. Dragging a note's edge changes the sounding one in events mode, which no page
shows, and the written one in notation mode, which it sounds from then on.

A velocity is read as the dynamic it stands for, 16 a `ppp`, 49 a `p`, 80 an
`mf`, 96 an `f` and 127 an `fff`, and a page's dynamics are written to MIDI at
the same velocities. Notes that start together on a staff have one dynamic, the
loudest one's. Notes all at one velocity, whatever it is, are written with no
dynamic. A page played is at an `mf` where it says none, the first of each bar a
little louder (88 for its 80), since a page played stresses its downbeats. A
sequence of events is converted at what it sounds, 127 times each amplitude, with
a dynamic written on it too; File → Export MIDI of its page is what writes the
page's velocities.

## Tools and gestures

What a plain press on the grid does is the window's **tool**, chosen with the
keys `1` to `5`, the toolbar or Edit → Tool:

| Gesture | Pointer (1) | Pencil (2) | Eraser (3) | Scissors (4) | Stretch (5) |
|---|---|---|---|---|---|
| Click on a note | selects it alone | as the pointer | removes it | cuts it where clicked | as the pointer |
| Drag a note | moves it, with the selection; by an edge, changes the length | as the pointer | erases every note crossed | | stretches the selection in time |
| Drag on empty grid | selects the notes in the rectangle | draws a note, the drag its length | erases every note crossed | as the pointer | as the pointer |
| Double click on empty grid | makes a note one grid step long | as a click | | | |

With any tool:

- `Ctrl` and a click adds a note to the selection or takes it out, and
  `Shift` and a click selects every note in the rectangle of time and pitch
  from the selection to it: the keys the multitrack's boxes are selected
  with.
- `Alt` on empty grid makes a note, and on a note removes it; dragging on
  erases every note crossed. A note made is as loud as the one nearest it in
  time, and has a velocity of 100 where there is none.
- `Shift` and a vertical drag on a note changes its velocity (its dynamic, in
  notation mode). In a sequence of events a note may state an amplitude and no
  velocity, as a pattern's do: the roll shows 127 times the amplitude and writes
  the change as one, so the default, 0.1, is shown as 13. A page reads that
  amplitude as the dynamic it is played at, near an `mf`, and not as a velocity of
  13.
- `Shift` and a drag on the ruler selects a time range; a drag on the grid
  never does.
- The wheel over the grid zooms the time, and with `Shift` scrolls it.

A note made is selected. With **Snap to grid** on (`G`) a note drawn or moved
lands on the grid. The grid is a note's length, a sixteenth unless
**Preferences** says another: choose it in **View → Grid** or in the toolbar,
beside the magnet, which shows the one in force (`1/16`, and `1/8 T` for a
triplet's). Its lines are drawn down the roll, and **View → Grid lines** hides
them.

The ruler shows the sequence's **markers** in a lane of their own over its
ticks: each a numbered tag of its own colour pointing at its time, a line
from it down the roll, and its name, if it has one, after the tag. A name
cut short by the next marker shows whole on a tab while the pointer is on
it; zoomed out, the tags overlap and keep their size. Drag a marker's tag to move it. `Ctrl`+click on the
ruler adds a marker there, with no text, or removes the one under the
pointer, and a double click on one opens its card where it was clicked: its name, its [time](applications.md#times) and its colour (`Auto` is the one its place gives it), which `OK` keeps and `Cancel`, `Escape` or a click off the card leave as they were: each is one step of
the history.
A marker stands on a beat, so it keeps its place in the music when the tempo
changes. **View → Markers** lists
them all ([The markers as a list](applications.md#the-markers-as-a-list)).

**View → Tempo and Meter** shows the changes of the tempo and the meter and
edits them, as their tags on the ruler do
([The tempo and the meter](applications.md#the-tempo-and-the-meter)):
how fast the notes play, and where the bars of the ruler and the grid fall.
The notes stay on their beats. The meters are the ones a page written from the
sequence has. In a sequence written as notation the meter is part of its page
and is changed there ([the score editor](score.md)); the tempo is changed here
too, and changes how it plays and not the marks written on the page.

**Edit monophonically** (`M`, Edit menu): a gesture never leaves two notes of
one line overlapping. A note lengthened or moved over the next shortens it, or
removes it if it covers it whole, in the same step of the history.

**Keep to the box** (Edit menu): a roll opened from a box of a multitrack edits
the part of the sequence that box plays, such as one pass of a recording under a
loop or one half of a box that was split. It opens there, with a line where the
part starts and another where it ends. The notes that begin outside it are drawn
faint and are not taken, and an entry that acts on every note with nothing
selected, such as Quantize, leaves them as they are. A double click on another
box of the same sequence moves the roll to that box's part. Turn the entry off
to edit the whole sequence.

## Edit menu

| Entry | Key | What it does |
|---|---|---|
| Split | `E` | cuts each selected note under the cursor in two |
| Join | `J` | notes of one pitch that touch become one note; any other selection of a line is joined, each note going on into the next without a new attack |
| Unjoin | `Shift+J` | takes the joins among the selected notes away |
| Quantize | `Q` | moves the selected starts, or all of them, onto the grid |
| Step up, Step down | `Up`, `Down` | a semitone in events mode, a step of the key in notation mode, onto the note of the key |
| Octave up, Octave down | `Ctrl+Up`, `Ctrl+Down` | an octave |
| Select by pitch, channel, voice or staff | | selects every note that shares it with a selected one |
| Curves | | adds a curve of the channel (modulation, expression, bend, pressure) or of each selected note (bend, pressure, timbre), as the format allows; removes the curve shown |

**Copy, cut and paste** carry the whole note: its keys, its curves and its
joins, to another place or to another roll. Pasted into a sequence of another
format a note is written as that format says it, and a paste into MIDI 1.0 leaves
the curves of a note it cannot say, and says so. A **Convert to** that the
sequence's curves have no spelling in is disabled, with the reason.

With nothing selected, a transposition moves every note the roll edits, and
`Ctrl+A` selects those: the channel's, or the voice's. The
view follows the selected notes where one takes them past the pitches shown. A MIDI
format has no joins: there `J` makes notes of one pitch one note, and refuses
notes of different pitches.

## Notation menu

**Notation mode** goes in and out of the mode. In it, the menu writes a page's
marks over the selected notes, and they are heard at once: **Slur** (`S`), **Slur joined or attacked** (`Shift+S`), **Tie**
(`T`), **Staccato** (`.`), **Tenuto** (`-`), **Accent** (`>`), **Marcato**
(`^`), **Breath** (`,`), **Pedal** (`P`), and a **Dynamic** from pp to ff. A
mark already on every selected note is taken off. In events mode they are
disabled.

## The lanes and the panels

Under the roll, a lane shows one thing at a time, chosen by its tabs: the
velocities or one of the sequence's curves. All of them are drawn as curves.
The velocities' passes through a point at each note's start, and each note
takes the curve's value there; where several notes start together it passes
through the loudest, and the others hang from it. A point is dragged to change
the notes that start there at that velocity (the selection's together, when it
is selected), and a drag across the lane draws a ramp; with the pencil it
draws freehand.

A curve of the sequence is drawn the same way: a drag across its lane, off the
curve, draws a ramp over what it crosses, and with the pencil it draws freehand,
in as few points as follow the hand. The curve outside the stroke keeps its
values. It is edited by its points too: a drag moves one, `Ctrl` and a click adds
one or takes one away, a click with the pencil adds one, and a vertical drag on
the curve itself bends it there, and the right button on it chooses the shape
of that segment.

**View → Display settings** draws the velocities as a bar for
each note instead.

A sustain pedal (controller 64) is heard as one: a note that ends while it is
down, at 64 or more, sounds until it is let go or its key is struck again. The
note keeps the length it is drawn with. Any other controller is heard only
where it names a control of the instrument.

The divider over the lane is dragged to make it taller or shorter, as a
panel's is, and the lane keeps that height as the window is resized.

**View → Events and inspector** shows a [panel](applications.md#panels) beside the roll: the inspector
of the selected notes (each value they share, or [how far they are
moved](applications.md#several-things-at-once); the time and
the length are [times](applications.md#times), written as the ruler counts), where a
value set reaches every selected note (a drag of a field, or a value typed, is
one step of the history), and the list of every event, its time as bar and beat. A row chosen in the list selects its note.

**View → Display settings** shows a panel that chooses how the roll draws what is beyond its
boxes: the slurs, a note's marks, the line of the pitch it sounds, the notes'
curves, the velocities as a curve or as bars, the lane's height (0 for its
share of the roll), and which lanes are offered. Its **Use as default** makes them what
new rolls start with ([Preferences](applications.md#preferences)).

## Files and playing

A roll opened over a file has a file of its own: New, Open..., Close File,
Save and Save As...

| Opened | Edited as | Save writes |
|---|---|---|
| a Standard MIDI File or a MIDI 2.0 Clip File | MIDI | the same file |
| a sequence (`.clseq`) | a sequence | the same file |
| a score: MEI, MusicXML, ABC | a sequence, in notation mode | a `.clseq`, asking for its name; the score is left as it was |

A score is opened **as it is played**: a passage it repeats, an ending and a jump
are written out, each time in bars of its own with their meter, their key and
their marks, so what is edited in one pass is not edited in the other. Saved as
MEI, that is the page it gives.

**Save As... writes any of them**, whatever the roll edits: the type chosen, or
the extension typed, says which. The roll's own kind is first, and saved so the
file is the window's from then on. Any other is a **copy**: the roll goes on with
its own file, and with what it has not saved in it.

| Type | Keeps | Leaves out |
|---|---|---|
| Sequence (`.clseq`) | everything | nothing |
| MIDI file (`.mid`) | what is played: the notes, their velocities, the curves MIDI 1.0 says, or MPE where the notes have curves of their own, the tempo, the meters, the key signature and the markers | the notation, the defs the notes play and the keys they give them, the joins, the other curves |
| MIDI 2.0 clip (`.midi2`) | the same, with every curve of a note and no markers | the notation, the defs, the joins, the curves over a def's control |
| MEI (`.mei`) | what is written: the page, its marks and its tempo | how each note was played, the curves, the markers, the defs |

Where part of what this roll holds would be left out, a dialog says what before
the copy is written: **Write the copy**, **Save as...** for another type, or
Cancel.

A Standard MIDI File opened brings its tempo, its meters, its key signature and
its markers, and one saved writes the sequence's; saved over the file it was
opened from, what changed of them is replaced and the rest of what the file held
stays. Its tempo only steps, so a ramp is written as a step where it starts. An
MEI file keeps the tempo as marks with no text, each on the note or the rest
nearest to the change, and a ramp as a step too.

A roll over a multitrack's box is a view of the multitrack's document and has no
file verbs; nor has the second of two windows over one sequence, a roll or its
page, which is a view of what the first one opened: that one keeps its file and
saves it.

The roll plays on the engine the applications share, each note on the def its
`instrument` names (`default` when none). The defs are looked up when a play
starts, in the project and then in your data folder; a name nobody has is said
on the status line, and the other notes sound. An edit while it plays is heard
at once.

## Recording

**Record** (`Ctrl+R`, or the round tool of the transport row) plays from the
position cursor and writes into the sequence what is played on a MIDI
keyboard, each note where it was heard, beside the notes that were there. The
notes are drawn as they are played, and may be edited once it ends. On
the desktop every keyboard and controller connected is heard, those plugged in
later included, and what another program plays into the application's own input
ports ([MIDI ports](applications.md#midi-ports)); in a page they are the
browser's inputs, which it asks for as a roll is armed or the list is opened.
Transport → **MIDI input** lists them and chooses one for this roll, or all of
them again.

`Ctrl+R` again ends the recording and lets the transport play on; `Space`, and
anything else that moves the transport, ends it too. Pressed while the
transport plays, `Ctrl+R` begins there. With the **loop** on, each pass adds to
the ones before. A sustain pedal, a wheel or a pressure is written over the
curve of its lane, as the last pass that moved it did: from its first movement
to where the recording ends, the points that were there go. A pedal still down as the
recording ends is let go there, or goes back to what its curve had. The
recording is one step of the history, and while it goes on an undo takes back
nothing done before it. In the roll of a box of the multitrack,
notes recorded past the end of the box are kept and not played by it, and the
status line says so.

A note played inside another of the same pitch, as playing over a tune makes,
is kept with its own length. A MIDI file does not say which of the two a note
off ends, so once saved and opened again the two may have each other's.

**Arm** (`Alt+A`, Transport menu) sounds what is played with nothing recorded,
through what the sequence's last note plays. A recording arms the roll by
itself, and it stays armed until `Alt+A` again; **Arm** is checked in the menu
meanwhile.

Transport → **MIDI output** plays the roll out of a MIDI output, one of the
application's own or a device, in place of its notes' instruments: the notes,
the curves of its controllers, and what is played while it is armed. **The
Instrument** goes back. The choice is the window's and is in no file; in the
roll of a box of the multitrack, the box's own output is in the multitrack's
Region menu.

Notes are recorded in events mode, as they are played: turn the notation mode
off to record.

## Keys

| Key | What it does |
|---|---|
| `Space` | play or stop |
| `Ctrl+R`, `Alt+A` | record, arm |
| `L`, `Shift+L` | loop, stop at end |
| `K` | the metronome |
| `Home`, `End` | go to start, go to end |
| `Left`, `Right` | move the cursor, faster while held |
| `Shift+Left`, `Shift+Right` | select time from the cursor, or move the edge of the time selected |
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

Everything this chapter shows a hand doing, a script does too:
[The notes editor from a script](notes-script.md).
