# The multitrack

The multitrack places sounds and sequences in time, on tracks, and mixes them.
It never changes the files it places: a box on a track (a **region**) is a
window onto a sound file or a sequence (its **source**), and moving, trimming or
fading the box changes only where and how much of the source is heard. Six
boxes over one sound file are six regions and one source.

A multitrack is saved as a `.clmt` file, which names its sources where they
are. In a project its `audio/`, `sequences/` and `peaks/` folders are the
project's ([Files](files.md#where-an-application-writes-what-it-makes)).

## The window

- **The tracks**, one row each, with a header on the left. Each track holds
  its boxes on the time axis, under the time ruler.
- **The header** has the track's name, its **mute** and **solo** switches,
  three dials for its **volume**, **pan** and **width**, and an **A** that
  shows or hides the track's automation rows under it. A dial turns with a
  drag up or down. A track's color is a strip down the left edge of its
  header, and its boxes that have no color of their own are tinted with it.
  A drag on the track's bottom edge makes it taller or shorter.
- **The sources** (View → Sources), a list on the left of every file the
  multitrack holds, whether a box uses it or not, with how many boxes use it.
  A `!` marks a file that is missing and a `*` one outside the multitrack's
  folder. The inspector under the list says what the source chosen is, and
  Process → Analyze statistics measures it. A double click opens the file in
  the audio editor.
- **The inspector** (View → Inspector), on the right: the boxes held as
  fields (where they are and how long, their level in dB, pan, fades, mute
  and color). A field the boxes disagree on says *varies* and shows the
  first's value. A value typed there moves every box held by what the shown
  value moved (**Relative**, on by default), so boxes at -6 and -12 dB, shown
  at -6, typed -3, end at -3 and -9; with Relative off, every box takes the
  value typed. Each change is one step of the history.

A box of samples is drawn as the audio editor draws its take, so it can be
zoomed in down to the samples; View → Waveform (`W`) and View → Spectrogram
(`S`) choose how. A double click on a box of notes opens its sequence in the
[notes editor](notes.md), as part of the same multitrack: one history for both.

## Boxes

| Gesture | What it does |
|---|---|
| Click on a box | selects it alone, and places the position cursor |
| `Alt` and a click on a box | adds it to the selection, or takes it out |
| Drag a box | moves it, with the rest of the selection, along the time and across tracks |
| Drag the edge of a box | trims it: its start or its end, without moving what it plays |
| Drag the fade drawn at a box's start or end | makes the fade in or out longer or shorter |
| Drag the top of the fade, between its corners, up or down | sets the box's level: its samples are drawn and heard turned down, before the track's level |
| Drag on empty space | selects the boxes the rectangle crosses |
| Click on empty space | places the position cursor, and lets go of the selection |
| Double click on a box of notes | opens its roll |

A box moved or trimmed with **Snap to grid** on (`G`, View → Snap to grid)
lands on the grid. A box dragged past the edge of the window scrolls it.

When two boxes on a track overlap, the one on top plays, and with **Edit →
Crossfade overlaps** on (the default) the overlap is crossfaded: each box fades
over it. Every box also fades in and out over 10 ms unless you set its fades.

The Edit menu acts on the selected boxes:

- **Split** (`E`) cuts the boxes under the position cursor in two.
- **Join** (`J`) makes touching boxes one box again.
- **Quantize** (`Q`) moves their starts onto the grid.
- **Cut**, **Copy**, **Paste** and **Delete**. A copy is of the boxes whole:
  their fades, level, pan, color, curves, mute and layer go with them. A
  paste lands at the position cursor, on the selected track (with no track
  selected, on the tracks it came from); a block of several tracks needs as
  many tracks from there down. Pasted into another multitrack, a box plays
  the same file there, and the paste is refused when that multitrack does not
  hold it.

## Tracks

- A click on the space beside a header's controls selects the track; `Delete`
  then removes it, with everything on it.
- A double click there adds a track after it; a double click under the last
  header adds one at the end. Track → Add track does the same.
- View → Reset track heights and View → Compact tracks set every track to its
  default height, or all small enough to fit the window.
- The secondary button over the tracks shows or hides each curve of a box or
  a track, one at a time, adds a curve over each control the box or the track
  has none over (**Add Volume Curve**, **Add Pan Curve**, **Add Width Curve**,
  **Add Mute Curve**), and adds a track.

**The wheel** over the tracks zooms the time. With `Shift` it scrolls the
tracks up and down, and with `Ctrl` it makes the row under the pointer taller
or shorter.

**Automation** is a curve over one control of a track (its volume, pan, width
or mute), drawn in a row under it, or over one control of a box, drawn inside
the box. Its points are edited as any curve's ([Curves](curves.md)). A mute's
curve only steps: a point lands on off or on, and holds until the next one.
The control a curve moves, such as the header's volume or pan, follows the
curve while it plays; holding the control takes over while you hold it, and
letting go gives it back to the curve. Holding a control writes nothing.

## Bringing files in

**File → Import → Audio file...** (`Ctrl+Shift+I`) and **MIDI file...** ask for
the files, then how to bring them in, and place them at the position cursor on
the selected track. A sound file dropped on the tracks is placed where it was
let go; one dropped on the list of sources is added to the sources only. Rows
of the list dragged onto the tracks place their whole files there.

## Keys

| Key | What it does |
|---|---|
| `Space` | play or stop |
| `L`, `Shift+L` | loop on or off, stop at end on or off |
| `Home`, `End` | go to start, go to end |
| `R` | zoom to fit |
| `E`, `J`, `Q` | split, join, quantize |
| `G` | snap to grid on or off |
| `W`, `S` | boxes of samples as waveform, as spectrogram |
| `Ctrl+Shift+I` | import audio files |
| `Ctrl+X`, `Ctrl+C`, `Ctrl+V`, `Delete` | cut, copy, paste, delete |
| `Ctrl+A` | select every box |
| `Ctrl+Z`, `Ctrl+Shift+Z` | undo, redo |
| `F1` | the key sheet |


## From a script

Everything this chapter shows a hand doing, a script does too:
[The multitrack from a script](multitrack-script.md).
