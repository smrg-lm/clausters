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
- **The header** has the track's name, its **mute** and **solo** switches, its
  level, and an **A** that shows or hides the track's automation rows under
  it. A drag on the track's bottom edge makes it taller or shorter.
- **The sources** (View → Sources), a list on the left of every file the
  multitrack holds, whether a box uses it or not, with how many boxes use it.
  A `!` marks a file that is missing and a `*` one outside the multitrack's
  folder. The inspector under the list says what the source chosen is, and
  Process → Analyze statistics measures it. A double click opens the file in
  the audio editor.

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
- **Cut**, **Copy**, **Paste** and **Delete**. A paste lands at the position
  cursor, on the selected track; a block of several tracks needs as many
  tracks from there down.

## Tracks

- A click on the space beside a header's controls selects the track; `Delete`
  then removes it, with everything on it.
- A double click there adds a track after it; a double click under the last
  header adds one at the end. Track → Add track does the same.
- View → Reset track heights and View → Compact tracks set every track to its
  default height, or all small enough to fit the window.
- The secondary button over the tracks shows or hides each curve of a box or
  a track, one at a time, and adds a track.

**The wheel** over the tracks zooms the time. With `Shift` it scrolls the
tracks up and down, and with `Ctrl` it makes the row under the pointer taller
or shorter.

**Automation** is a curve over one parameter of a track, drawn in a row under
it. Its points are edited as any curve's ([Curves](curves.md)). The control of
that parameter, such as the header's level, follows the curve while it plays;
holding the control takes over while you hold it, and letting go gives it back
to the curve. Holding a control writes nothing.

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

`open_app` over a saved multitrack (`MultitrackFile.open(path)`) or over a
`Multitrack` opens the multitrack editor and answers a `MultitrackEditor`. Its
`multitrack` is the multitrack the window edits, as objects: tracks, take
lanes, regions, curves and markers. A change made through them is an edit of
the window.

```python
from clausters import open_app
from clausters.gui.editing import MultitrackFile

file = MultitrackFile.open("song.clmt")
multitrack = file.multitrack
editor = open_app(file)
drums = multitrack.tracks.add("drums")
editor.import_audio(["kick.wav"], at=0.0, track=drums)
with multitrack.history("quiet drums"):
    drums.muted = True
editor.transport.play(0.0, 8.0, looping=True)
editor.save()
```

```javascript
import { openApp } from "clausters";
import { MultitrackFile } from "clausters/gui/editing";

const file = await MultitrackFile.open("song.clmt");
const multitrack = file.multitrack;
const editor = await openApp(file);
const drums = multitrack.tracks.add("drums");
await editor.importAudio(["kick.wav"], { at: 0, track: drums });
multitrack.history.entry("quiet drums", () => {
  drums.muted = true;
});
await editor.transport.play(0, 8, { looping: true });
await editor.save();
```

What else the handler has, beside the members every application shares:

| Python | JavaScript | What it does |
|---|---|---|
| `multitrack`, `file`, `path` | the same | what the window edits, and its file |
| `transport.play(start, end, looping=...)`, `pause()`, `stop(mark)`, `locate(at)` | `transport.play(start, end, { looping })`, ... | the transport, in seconds |
| `selected`, `select(regions)`, `unselect()` | `selected()`, ... | the boxes the hand holds |
| `split()`, `join()`, `quantize()`, `stop_at_end()` | `split()`, ... | the Edit and Transport menus |
| `grid`, `snap_to_grid` | `grid()`, `setGrid`, `snapToGrid()`, `setSnapToGrid` | the grid, in beats |
| `import_audio(paths, ...)`, `import_midi(paths, ...)` | `importAudio`, `importMidi` | File → Import |
| `place(sources, at=..., track=...)` | `place(sources, { at, track })` | sources placed on the tracks |
| `open_roll(region)` | `openRoll(region)` | a box of notes in the notes editor |
| `sources_panel`, `analyze(source)`, `file_info(source)` | `sourcesPanel()`, ... | the list of sources |
| `reset_heights()`, `compact_tracks()` | `resetHeights()`, `compactTracks()` | the View menu |
| `view_wave()`, `view_spectrogram()` | `viewWave()`, `viewSpectrogram()` | how boxes of samples are drawn |
| `output` | `output()` | each track's level, and the samples played as silence |
| `save(path)` | `save(path)` | Save and Save As |

`open_app(app="multitrack")` (`openApp(null, { app: "multitrack" })`) opens
an empty, untitled one. The structure of a multitrack (its tracks, take lanes, regions, fades, automation,
tempo and markers) is explained in the client books:
[Python](https://clausters-python.readthedocs.io/en/latest/document.html) and
[JavaScript](https://clausters-web.readthedocs.io/en/latest/document.html).
