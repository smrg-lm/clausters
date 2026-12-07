# The audio editor

The audio editor edits sound files: WAV, AIFF, FLAC and the other formats the
engine reads, compressed ones included (those are decoded first). It keeps a
list of open files, and shows one at a time.

## The window

- **The file list**, on the left (View → Files), lists the open files. A click
  on one shows it; the one playing is marked. Under the list, the
  **inspector** says what the file shown is: the file it was read from, its
  format, sample rate, channels, length, size and tags. **Analyze
  statistics**, at its head (also in the Process menu), measures the take as it is now:
  peak, true peak, DC offset and RMS of each channel, and the EBU R128
  loudness. Measuring is not an edit.
- **The take**, in the middle, with the time ruler under it. Each channel is a
  row, and a folded channel is a thin strip: a press on its name, in the value
  ruler on the right, unfolds it, and View → Show all channels unfolds them
  all.
- **The value ruler and the meter**, on the right. The meter shows the levels
  of the file shown while it plays.

**Each file keeps its own state**: its cursor, its selection, its gain curve
and its history. Switching files switches all of them, and an undo acts on the
file shown only. A file keeps playing when another one is shown, and Stop stops
it from any file.

## Views

The take is drawn as a waveform (`W`), a spectrogram (`S`), or both, one over
the other (`B`), from the View menu. They are pictures of the same take: every
key, gesture and command does the same in each. View → Spectrogram settings
opens a panel to change how it is analyzed (the analysis window and its
overlap) and drawn (the colours, the range of levels, smooth or not). The settings are the
window's, whatever file is shown.

Each view keeps its own vertical: the wheel over the value ruler zooms the
amplitude or the frequency, and a drag there moves it. The time axis is shared.

## Selecting and editing

| Gesture | What it does |
|---|---|
| Click | places the position cursor |
| Drag | selects a time range, across every channel |
| `Alt` and a drag | draws the samples, freehand |
| `Ctrl` and a drag on a sample | moves that one sample up or down |

Drawing and moving samples work only when zoomed in far enough that each sample
is drawn as a dot; otherwise the status line says to zoom in.

The Edit menu works on the selection: **Cut**, **Copy**, **Paste**, **Paste
mixed** (`Ctrl+Shift+V`, which adds what was copied to what is there),
**Delete** and **Select all**. A paste goes in at the position cursor, and the
cursor goes to the end of what was pasted. A paste needs the same number of
channels; a mix also needs the same sample rate. What was copied stays
available in every audio editor of the program, even after its window closed.

**A file is not edited while it plays.** Stop it first; another file of the
list can be edited meanwhile.

## The gain curve

Process → Edit gain envelope shows a gain curve over the take, and puts it in
your hand: the take cannot be edited until Process → Edit audio takes it back.

| Gesture on the curve | What it does |
|---|---|
| `Ctrl` and a click | adds a point |
| `Ctrl` and a click on a point | removes it |
| Drag a point | moves it |
| Vertical drag on a segment | bends the segment |

The curve changes nothing until **Process → Apply gain envelope**, which writes
it into the samples and puts the curve back at unity, hidden. One undo brings
the curve back.

**Process → Reverse** reverses the selection, or the whole take when nothing is
selected.

## New files and saving

**File → New...** asks the sample rate, the number of channels and the bit
depth (64 or 32-bit float, 32, 24, 16 or 8-bit), and adds an empty file to the
list: a paste or a drawn stroke puts samples in it. **Save** writes the file in
the depth it was made or opened in; **Save As...** asks the depth again, after
the path. A file whose depth no file is written in (a 20-bit FLAC) is saved in
the narrowest depth that holds it, and one that states none (an MP3) in 32-bit
float.

The audio editor works on copies: an edit renders new samples into a working
folder, and the file on the disk changes only when you save.

## Keys

| Key | What it does |
|---|---|
| `Space` | play or stop |
| `L` | loop on or off |
| `Home`, `End` | go to start, go to end |
| `R` | zoom to fit |
| `W`, `S`, `B` | waveform, spectrogram, both |
| `Ctrl+X`, `Ctrl+C`, `Ctrl+V` | cut, copy, paste |
| `Ctrl+Shift+V` | paste mixed |
| `Delete`, `Backspace` | delete |
| `Ctrl+A` | select all |
| `Ctrl+Z`, `Ctrl+Shift+Z` | undo, redo |
| `Ctrl+N`, `Ctrl+O`, `Ctrl+S`, `Ctrl+Shift+S` | new, open, save, save as |
| `F1` | the key sheet |

## From a script

`open_app` over a `SoundFile` opens the audio editor over it, and answers an
`AudioEditor`. The transport is `editor.transport`; a selection is its `span`,
in seconds.

```python
from clausters import SoundFile, open_app

editor = open_app(SoundFile.open("take.wav"))
editor.view_spectrogram()
editor.transport.span = (1.0, 2.5)      # select from 1 s to 2.5 s
editor.reverse()                        # one step of the history
stats = editor.analyze()
print(stats["loudness"]["integrated"], "LUFS")
editor.transport.play()
editor.save("take-reversed.wav", sample_format="int24")
```

```javascript
import { SoundFile, openApp } from "clausters";

const editor = await openApp(await SoundFile.open("take.wav"));
await editor.viewSpectrogram();
await editor.transport.setSpan([1.0, 2.5]);      // select from 1 s to 2.5 s
await editor.reverse();                          // one step of the history
const stats = await editor.analyze();
console.log(stats.loudness.integrated, "LUFS");
await editor.transport.play();
await editor.save({ path: "take-reversed.wav", sampleFormat: "int24" });
```

What else the handler has, beside the members every application shares:

| Python | JavaScript | What it does |
|---|---|---|
| `files`, `file` | `files()`, `file()` | the open files, and the one shown, as `SoundFile`s |
| `open_file(paths)`, `focus_file(i)`, `close_file(i)` | `openFile`, `focusFile`, `closeFile` | the file list |
| `new_file(channels, rate)` | `newFile` | adds an empty file |
| `view_wave()`, `view_spectrogram()`, `view_both()` | `viewWave()`, ... | the View menu |
| `spectrogram`, `set_spectrogram(...)` | `spectrogram()`, `setSpectrogram` | the spectrogram's settings |
| `fold_channel(c)`, `solo_channel(c)`, `show_all_channels()` | `foldChannel`, ... | the rows |
| `show_envelope()`, `envelope`, `set_envelope(points)`, `apply_envelope()` | `showEnvelope()`, ... | the gain curve, as time, value, shape and curve per point |
| `reverse()`, `mix()`, `analyze()`, `file_info()` | `reverse()`, ... | the Process menu and the inspector |
| `save(path, sample_format=...)` | `save({ path, sampleFormat })` | Save and Save As |

`read()` writes the file shown, as it is now, to a sound file and answers it;
the document is left as it was.

The client books go further:
[Python](https://clausters-python.readthedocs.io/en/latest/document.html) and
[JavaScript](https://clausters-web.readthedocs.io/en/latest/document.html).
