# The audio editor

The audio editor edits sound files: WAV, AIFF, FLAC and the other formats the
engine reads, compressed ones included (those are decoded first). It keeps a
list of open files, and shows one at a time.

## The window

- **The file list**, on the left (View → Files), lists the open files. A click
  on one shows it, and the arrows go from one to the next; the one playing is
  marked. `Ctrl` or `Shift` with the click chooses several, and Close File
  closes them all, asking about each one with changes. Under the list, the
  **inspector** says what the file shown is: the file it was read from, its
  format, sample rate, channels, length, size and tags, which are the file's on
  the disk until a save writes the take over it. **Analyze
  statistics**, at its head (also in the Process menu), measures the take as it is now:
  peak, true peak, DC offset and RMS of each channel, and the EBU R128
  loudness. Measuring is not an edit.
  The right button over a file shows it and saves it, measures it or closes
  it; over the rest of the list it starts a new file, opens others, or closes
  every file with nothing to save, but the one playing (also in the File menu).
- **The take**, in the middle, with the time ruler under it. Each channel is a
  row with its number in the corner, and a folded channel is a thin strip: a press on its name, in the value
  ruler on the right, unfolds it, and View → Show all channels unfolds them
  all, as Unfold all and Unsolo all do in the Fold channel and Solo channel
  menus. A click on a channel's value ruler chooses that channel for editing
  ([Editing some of the channels](#editing-some-of-the-channels)).
- **The value ruler and the meter**, on the right. The meter shows the levels
  of the file shown while it plays. The **clip lamp** over each channel lights
  when something passed full scale, says by how many decibels, and stays lit
  after the playback ends or is stopped. A click on the meter puts the lamps
  out, during a playback or after it, and so does the next play.

### Listening to it

Two knobs beside the clock change how the take is heard, and nothing of the
take: a save and the statistics read it as it is.

- **Listening gain**, from silence (`-inf`) to +6 dB, after the meter, which
  goes on saying what the take is.
- **Playback speed**, from 0.25x to 4x, at the same pitch: to listen closely to
  a passage, or to go over a long one. **The meter reads what is heard**, and
  at another speed than 1x its peaks are not the take's: keeping the pitch
  puts the partials of the sound together with other phases, so a peak comes
  out higher or lower while the level heard is the same. A take mastered close
  to full scale can light the clip lamps by one to three decibels at 0.5x and
  have no peak over it. What is over full scale is cut by the sound card, and
  the listening gain brought down avoids it. The statistics read the take's own
  peaks.

The gain follows the knob. The speed changes when the knob is let go of, or when
the wheel over it stops, and what plays goes on from where it is; while paused,
the cursor stays where it is.

The field beside each says the value, and one can be typed there. A double
click on the knob puts it back: 0 dB, or 1x. Both are the window's, whatever
file is shown.

**Each file keeps its own state**: its cursor, its selection, its gain curve
and its history. Switching files switches all of them, and an undo acts on the
file shown only. A file keeps playing when another one is shown, and Stop stops
it from any file. `Space` plays the file shown, and whatever other one was
playing stops.

## Views

The take is drawn as a waveform (`W`), a spectrogram (`S`), or both, one over
the other (`B`), from the View menu, or from the button after the speed, whose
icon is the view shown and which goes on to the next one. They are pictures of the same take: every
key, gesture and command does the same in each. View → Spectrogram settings
opens a panel to change how it is analyzed (the analysis window and its
overlap) and drawn (the colours, the range of levels, smooth or not). The settings are the
window's, whatever file is shown; the panel's **Use as default** makes them
what new windows start with ([Preferences](applications.md#preferences)).
View → RMS level draws the level the signal held inside the waveform's
peaks, or takes it away.

The spectrogram's settings, the processes and the gain curve are
[panels](applications.md#panels), in one column to the right of the take,
whichever are shown, one under the other, the processes or the gain curve one
at a time; the file list stands on the left.

Each view keeps its own vertical: the wheel over the value ruler zooms the
amplitude or the frequency, and a drag there moves it. The secondary button
over it opens what it counts in, which the View menu has too: beside a
waveform **Amplitude ruler** (normalized, percent, decibels or sample values),
beside a spectrogram **Frequency scale** (linear, logarithmic, mel, Bark or
notes) and the spectrogram's settings, and beside both the vertical zoom. The
unit new windows start with is a [preference](applications.md#preferences). The time axis is shared:
the wheel over the take zooms it, and with `Shift` scrolls it.

## Selecting and editing

| Gesture | What it does |
|---|---|
| Click | places the position cursor |
| Drag | selects a time range, across every channel |
| Double click | selects the whole take, as **Select all** does |
| `Alt` and a drag | draws the samples, freehand |
| `Ctrl` and a drag on a sample | moves that one sample up or down |

Drawing and moving samples work only when zoomed in far enough that each sample
is drawn as a dot; otherwise the status line says to zoom in.

The Edit menu works on the selection: **Cut**, **Copy**, **Paste**, **Paste
mixed** (`Ctrl+Shift+V`, which adds what was copied to what is there),
**Delete** and **Select all**. A paste goes in at the position cursor, and the
cursor goes to the end of what was pasted or mixed, so the same again follows
it. A mix that runs past the end of the take makes it longer. What was copied
need not have as many channels as the take: one channel goes on every channel,
several pasted into a take of one are averaged, and otherwise they go one by one
from the first. A mix needs the same sample rate. What was copied stays
available in every audio editor of the program, even after its window closed.

**A file is not edited while it plays.** Stop it first; another file of the
list can be edited meanwhile. Its markers are the exception, and so is
**Apply**, which stops the file by itself.

### Editing some of the channels

An edit acts on every channel of the take until some are chosen. A click on a
channel's value ruler chooses that one, `Ctrl` and a click takes another
beside it or leaves it out, and a click on the only one chosen chooses them
all again; **Edit → Edit channel** does the same from the menu, where the ones
chosen are checked (the only way while the gain curve is over the take, since
its own scale stands where the rulers are), and **Edit all
channels** chooses them all. The channels left out are dimmed and outside the
selection.

With channels chosen, every edit acts on them and leaves the others as they
are:

- **Copy** takes as many channels as are chosen, and a paste goes over the
  ones chosen then: the left channel copied goes over the right one.
- **Cut** and **Delete** leave silence in them, and nothing after it moves.
- **Paste** goes over what they hold from the position cursor on, and moves
  no marker. One that runs past the end of the take makes it longer, the other
  channels silent there.
- **Paste mixed**, the processes, **Reverse** and the gain curve act on them
  alone, and a process or a curve heard before it is applied is heard on them
  alone.
- **The pencil and a sample moved by hand** write on the channel under them, so
  over one left out they are refused. A box, a lasso or the brush over the
  spectrogram says when and at which frequencies, and may be drawn over any
  row: the channels chosen say where.

Which channels are chosen is no step of the history, and is not saved.

### Editing a region of the spectrum

Over the spectrogram a drag can select frequencies too. The four tools of
the toolbar, also in **View → Spectrogram tool**, say what it does
there; over the waveform a drag always selects time.

| Tool | Key | A drag over the spectrogram |
|---|---|---|
| Time selection | `1` | selects a time range, across every frequency |
| Box selection | `2` | selects a time range by a band of frequencies |
| Lasso selection | `3` | selects what is inside the line you draw |
| Brush | `4` | edits what it passes over, as you let go |

The brush is a circle, shown at the pointer. The secondary button on its icon
lists its sizes (a small triangle in an icon's corner says it has such a list),
and `[` and `]` make it smaller and larger. A stroke is the area it covers,
even where it goes over the same place twice; another stroke edits again.

Taking a tool with only the waveform shown opens the spectrogram under it. With
a region selected, the status bar says its time, its band, and how far the
analysis windows at its edges reach: that is where the edit fades into what is
around it.

The Process menu edits the region and leaves the rest of the sound as it is:

- **Attenuate region** and **Boost region** make it quieter or louder, by 12 dB
  until the **Spectral edit** panel says another amount.
- **Erase region**, or `Delete`, takes it out down to the level of what is
  around it: a whistle, a chair, a note of a chord. The room's noise stays in
  its place, and what is no louder than it is left alone, so the region may be
  drawn wider than what it is to take. A narrow region is compared with what
  is beside it, so it takes a held note out; one over most of the spectrum is
  compared with what comes before and after, so it keeps the notes that go on
  past it. No time is removed. In a dense passage
  what is around it is loud, and little goes: to take a region out whatever is
  around it, attenuate it by 60 dB.
- **Fill region** forgets what the region held and carries on
  the sound on both sides of it: for a click, a cough or a dropout. It is the
  slowest of them, and is for short stretches; a longer one than it can do is
  refused with the length it can. On a time selection select what is damaged,
  from edge to edge: nothing outside it changes. In a band, take in all that
  the spectrogram shows of it. Where notes are held through it, choose a longer
  window.

Without a band, on a plain time selection, they act on every frequency. With
only the waveform shown a region cannot be seen, and what is selected is its
time: `Delete` then takes the time out.
**Process → Spectral edit**, also the button after the brush in the toolbar,
opens a panel with the amount in decibels, the
window the edit is made with (as shown, or another: a longer one separates
frequencies better, a shorter one instants), and what the brush does and its
width. Each edit is one step of the history, on the channels chosen.

A region is also a sound of its own:

- **Solo region** plays the take with everything else silent. It stays on
  until you turn it off, and each region you select is heard in its turn; with
  no region selected, the switch still on, the take is heard whole. The
  play button, the loop and the cursor work as always.
- **Copy** puts it on the clipboard, and **Cut** takes it out of the take as
  well, with no time removed. **Paste mixed** with the cursor at the region's
  start puts it back exactly where it was; **Paste** puts it in at the cursor,
  in this take, in another or in a new file.
- **Measure region** says its peak and its RMS over the region's time, or those
  of a plain time selection, in the
  **Spectral edit** panel, and its RMS in the status bar. A region of minutes
  takes about a minute, since it is rendered first; a time selection is
  measured as it is, in a second or two.

What you hear and copy reaches a little past the region, up to one analysis
window on each side, because the sound of its edges does.

**Gain**, **Normalize**, **Reverse** and the processes take whole stretches of time, so they are refused
while a region is selected. To process a region alone, copy it into a new file,
process it there, copy it whole and mix it back with the cursor at the region's
start: it lands where it was, since the block pasted remembers how much of it
comes before the region, as long as its beginning is not cut.

### Markers

The time ruler shows the take's **markers** in a lane of their own under
its ticks: each a numbered tag of its own colour pointing at its time, a
line from it up the take, and its name, if it has one, after the tag. A
name cut short by the next marker shows whole on a tab while the pointer is
on it; zoomed out, the tags overlap and keep their size. Drag a marker's tag to move it. `Ctrl`+click on
the ruler adds a marker there, with no text, or removes the one under the
pointer, and a double click on one opens its card where it was clicked: its name, its [time](applications.md#times) and its colour (`Auto` is the one its place gives it), which `OK` keeps and `Cancel`, `Escape` or a click off the card leave as they were: each is one step of
the file's history, and can be done while the file plays. A cut takes the
markers inside it, one at its very start too, and pulls the later ones in; a paste pushes the ones after
the cursor out by what it put in. **View → Markers** lists
them all ([The markers as a list](applications.md#the-markers-as-a-list)).

A WAV, RF64 or W64 opened brings its cue points as markers, and a save
writes the markers back into the file as its cue points, each with its name
(a cue point keeps no colour).

## The gain curve

Process → Gain envelope shows a gain curve over the take, from silence at the
bottom to the level the take has at the top (to make something louder, use
[Gain or Normalize](#gain-and-normalize)), puts it in your
hand, and shows its panel beside the take; the same entry puts the curve and
the panel away, and the hand edits the take again. A curve put away unapplied
is the one shown the next time. It follows what is cut and pasted, as the
markers do: its points stay over the sound they were put on.

| Gesture on the curve | What it does |
|---|---|
| `Ctrl` and a click | adds a point |
| `Ctrl` and a click on a point | removes it |
| Drag a point | moves it |
| Vertical drag on a segment | bends the segment |
| The right button on a segment | its shape: linear, exponential, S-curve, equal power, squared, cubed, hold or step |

The curve is a process in your hand ([below](#a-process-in-hand)): you hear it
as the take plays, and it changes nothing until it is applied, over the whole
take. Applied, it is written into the samples and the curve goes back to
unity, hidden, its panel with it. One undo brings the curve back, shown and in
your hand; so does the undo of a point, of a Reset or of a Cancel.

## Gain and Normalize

Both change the level of the selection, in one step of the history, and ask for
a number of decibels first.

- **Process → Gain...** raises the selection by that much, or lowers it with a
  number below 0.
- **Process → Normalize...** raises or lowers it so that its loudest sample is
  at the peak you ask for, `0` being full scale. Every channel you edit moves
  by the same amount, so their balance stays. A silent selection is left as it
  is, and the status bar says so.

A gain can take the sound past full scale. Nothing is lost while you edit, and
lowering it again gives back what was there; what is still past full scale is cut
when the take is saved in integers (16 or 24 bits), and kept in 32-bit float.

## The take's channels

**Process → Channels** changes which channels the take has. Its entries act on
the whole take, whatever is selected and whichever channels are chosen, and
each is one step of the history: an undo brings back the channels there were.

- **Swap left and right** exchanges the two channels of a stereo take.
- **Convert to mono** leaves one channel, the average of them all.
- **Channel matrix...** shows a grid of ticks, a row for each channel of the
  result and a column for each one of the take. It opens with each channel made
  of itself. Tick another column to put the channels in another order; tick
  several in a row to average them; leave a row empty for a silent channel.
  Empty rows at the end are left out, so ticking only the first row leaves a
  mono take, and a mono take has a second row to make it stereo. The grid has
  room for 16 channels; [a script](audio-script.md) orders those of a wider
  take, and gives each its own gain.

A save writes as many channels as the take has then.

## Sample rate and bit depth

Both can be changed in two places, which do different things.

**In the take**, from the Process menu, for the whole of it and in one step of
the history:

- **Process → Resample...** asks for a sample rate, any whole number of hertz.
  The take is the same sound and lasts as long; what the new rate cannot hold
  is taken out, not folded back as an alias. The cursor, the selection and the
  markers stay where they were in time.
- **Process → Convert bit depth...** asks for a depth and, in 16 and 8 bits, a
  dither. What you hear from then on is what the file will hold, and the next
  save writes that depth. A depth in floating point changes no sample.

**In the file alone**, from **File → Save As...**, which asks for the same
three things after the path. The file is written converted and the take you are
editing stays as it is; **Save** then writes the file the same way again.

### Dither and noise shaping

Rounding to 16 or 8 bits adds an error that follows the sound, heard as
distortion in quiet passages and at the end of a fade. A dither is a faint noise
that takes its place:

- **None** rounds each sample to the nearest step. It is right for a file that
  was in that depth already and was only cut or joined, whose samples then do
  not change.
- **Triangular** adds a steady noise and leaves no distortion.
- **Noise shaped** moves that noise to the frequencies the ear hears least. It
  measures louder and is heard less. Use it for the last version of a file and
  not for one that will be edited again.

24 and 32 bits and floating point need no dither, and the option is disabled
while one of them is chosen.

## Processes

**Process → Reverse** reverses the selection. A process acts on what is
selected and on nothing else: for the whole take, select it first, with a double
click on it or **Edit → Select all**.

**Process → Processes** shows a panel right of the take: the same
browser and chain the multitrack's effects panel shows, over a list of effects
in your hand. Insert, reorder, bypass and set them there; applied, the
selection is rendered through the list into a new file the take then reads,
leaving out what is bypassed (with everything bypassed there is nothing to
apply, and it says so). The
list stays, so the same processes can be applied to another selection. A region
of the multitrack is processed by the same render. **Plugin editor** opens a
plugin's own window over the effect as it is heard, where Ctrl+Z and
Ctrl+Shift+Z are the editor's, and an effect's settings
are kept as **presets** by name, the same ones [the multitrack](multitrack.md)
lists.

### A process in hand

The gain curve and the list of effects are worked the same way. One is in your
hand at a time: showing one's panel puts the other's away. The head of the
panel, and the Process menu, have the same four:

| Button | What it does |
|---|---|
| **Hear** | plays the take through the process, with nothing written, from the moment the panel is shown; off, you hear the take as it is |
| **Apply** | renders the process into the take, as one undo step; what an echo or a reverb goes on sounding past the end of the selection is cut there |
| **Reset** | a flat curve, or an empty list; the panel stays |
| **Cancel** | the same, and the panel is put away |

What you hear is what Apply writes. A list of effects is applied to the
selection, so it is heard over a selection: with nothing selected the take
sounds as it is, and **Select all** is how to hear it over the whole file. You
can move the curve's points and the effects' controls while the take plays, and
Apply stops it and renders. Once a list is applied Hear goes off, since the take
has it now, and goes back on when you select another span: select, listen,
apply, and on to the next. Hear turned off by you stays off. Hiding the panel by
its entry or its close mark keeps what you set for the next time.

The two differ in the history. The curve is the file's, and each change of it is
a step. The list is the window's, kept to be applied to one selection after
another and in any file: inserting an effect, moving a control and Reset are no
steps, so `Ctrl+Z` after them takes back the last edit of the file, which the
status line names. Save a preset of a setting you want back.

## New files and saving

**File → New...** asks the sample rate, the number of channels and the bit
depth (64 or 32-bit float, 32, 24, 16 or 8-bit), and adds an empty file to the
list: a paste or a drawn stroke puts samples in it. **Save** writes the file in
the depth it was made or opened in; **Save As...** asks the sample rate, the
depth and the [dither](#dither-and-noise-shaping) after the path. A file whose
depth no file is written in (a 20-bit FLAC) is saved in the narrowest depth that
holds it, and one that states none (an MP3) in 32-bit float. A take is written
as WAV, or as Wave64 or RF64, which hold more than 4 GB, so Save on an AIFF, a
FLAC or a compressed file asks where, offering its name as a `.wav` beside it.

The audio editor works on copies: an edit renders new samples into a working
folder, and the file on the disk changes only when you save. A save writes
the take's markers into the file as its cue points.

## Keys

| Key | What it does |
|---|---|
| `Space` | play or stop |
| `L` | loop on or off |
| `Home`, `End` | go to start, go to end |
| `Left`, `Right` | move the cursor, faster while held; sample by sample zoomed in |
| `Shift+Left`, `Shift+Right` | select from the cursor, or move the edge of the selection |
| `R` | zoom to fit |
| `W`, `S`, `B` | waveform, spectrogram, both |
| `1`, `2`, `3`, `4` | time, box, lasso and brush over the spectrogram |
| `[`, `]` | smaller brush, larger brush |
| `Ctrl+X`, `Ctrl+C`, `Ctrl+V` | cut, copy, paste |
| `Ctrl+Shift+V` | paste mixed |
| `Delete`, `Backspace` | delete, or erase the region of the spectrum selected |
| `Ctrl+A` | select all |
| `Ctrl+Z`, `Ctrl+Shift+Z` | undo, redo |
| `Ctrl+N`, `Ctrl+O`, `Ctrl+S`, `Ctrl+Shift+S` | new, open, save, save as |
| `F1` | the key sheet |


## From a script

A script does what this chapter shows a hand doing, except a freehand
stroke and a sample moved by hand:
[The audio editor from a script](audio-script.md).
