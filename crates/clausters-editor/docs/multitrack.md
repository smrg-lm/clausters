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
  its boxes on the time axis, under the time ruler. The ruler shows the
  multitrack's **markers** in a lane of their own over its ticks, each a
  numbered tag of its own colour pointing at its time, a line from it down
  the tracks, and its name, if it has one, after the tag (a name cut short
  by the next marker shows whole on a tab while the pointer is on it;
  zoomed out, the tags overlap and keep their size), and its **sections**, each a named box in a lane along its top:
  `Ctrl`+click on the ruler adds a marker there, with no text, or removes
  the one under the pointer, a drag of its tag moves it, and a double click on one opens its card where it was clicked: its name, its [time](applications.md#times) and its colour (`Auto` is the one its place gives it), which `OK` keeps and `Cancel`, `Escape` or a click off the card leave as they were.
  A drag of a section's edge in its lane moves that edge, and a double click
  on a section opens its card: its name, its start and its end
  ([times](applications.md#times)), which `OK` keeps. Each is one edit of the multitrack.
- **The header** has the track's name and, under it and in this order, a
  dial for its **volume**, its **mute** and **solo** switches, an **A** that
  shows or hides the track's automation rows under it, an **E** that opens the
  [effects panel](#effects) over it, an **R** that arms it for recording and an **I** for its
  input ([Recording](#recording)), and two dials for its **pan** and
  **width**, with its meter along the right, a clip lamp
  over each channel. A lamp lights when the track passed full scale and stays
  lit after the playback stops: a click on the meter puts it out, there and in
  the mixer, during a playback or after it, and the next play puts out every
  one. The status bar says by how many decibels it passed. Where the header is
  too narrow for all of them, the last are not drawn: a wider header shows
  them. View → Track Headers chooses which are shown at all, and the
  preferences which a new window starts with. The **A** is filled while the
  rows are shown, and has a thick coloured border while the track has
  automation, shown or hidden: a faint one while none of it is active. The **E** says the same of the
  effects: filled while they are heard, only its border coloured while they
  are bypassed, and plain on a track with none. On a track with no
  curve the **A** opens a volume lane, which draws the track's level as a dimmed
  resting line and automates nothing: the first point put on the line
  (Ctrl+click) or a point of it dragged starts the automation, and from
  then on the fader follows the curve. A curve added from a menu starts
  the same way. A dial turns with a
  drag up or down, and a double click puts it back at its default: unity
  for the volume and the width, the centre for the pan. A track's color is a strip down the left edge of its
  header, and its boxes that have no color of their own are tinted with it.
  A drag on the bottom edge of a header makes its row taller or shorter, a
  track's or an automation row's, and a drag on the right edge makes every
  header wider or narrower; the pointer changes over both.
- **The tracks** (View → Tracks), a list on the left of every track under
  the group or folder that holds it, with its colour, its name and what it is
  (a track, a bus, a group, a folder or a VCA): the index of a long
  multitrack. A click on a row holds that track and brings it into view,
  unfolding what is folded over it, and `Ctrl` and `Shift` hold several. A row
  dragged goes where the line shows, into the group of the row it is put
  before. The check of a row [hides its track or shows it](#hiding-tracks).
- **The sources** (View → Sources), a list on the left of every file the
  multitrack holds, of sound or of notes, whether a box uses it or not, with
  how many boxes use it.
  A `!` marks a file that is missing and a `*` one outside the multitrack's
  folder. The inspector under the list says what the source chosen is, and
  Process → Analyze statistics measures it. A double click opens a sound file
  in the audio editor and a file of notes in the piano roll.

  A source stays in the multitrack, and in the file saved, whether boxes use
  it or not: deleting its boxes, or undoing the import that brought it, leaves
  it in the list to be placed again.

  The right button over a source places the ones chosen at the position
  cursor, opens it, selects the boxes that use it, measures it, or removes it
  from the multitrack, as `Delete` does with the keys on the list. Over the rest
  of the list it imports files, and selects
  or removes the sources that nothing uses. File → Import and File → Sources
  have the same entries.

  A file that was moved is found again with Find missing file…, in the same
  menu: choose where it is now, and the other missing files in that folder are
  found with it. Save the multitrack to keep it.

  Removing is the only way a source leaves the multitrack, and it always asks
  first. One that boxes use takes those boxes with it, and one that a frozen
  track plays stays until the track is unfrozen. Undo does not bring a source
  back, except with a box that uses it: otherwise import its file again. The
  file on the disk is never touched. Notes not saved yet are in no file, and
  the question says so.
- **The inspector** (View → Inspector), on the right: the boxes held as
  fields (where they are and how long, their level in dB, pan, fades, their
  transposition in semitones, mute, whether they keep their pitch and their
  formants, and color, and the [shape of each fade](#fades)). Where they are, how long and their fades are
  [times](applications.md#times), written as the window's ruler counts. Over several boxes a field
  shows the value they share, or [how far they are
  moved](applications.md#several-things-at-once). A value typed is one step of the history, and so is a whole
  drag of a field: the boxes are counted from what they had as the hand took
  it, so a box dragged past another leaves it as it was. Where a curve of the
  box drives its pan or its mute, the field follows the curve and says
  *curve*. Holding the pan takes over as on any control a curve drives. A
  box's mute is played with its take, so a curve over it is edited on the
  box and not here: the field follows it and takes nothing, as every field
  does over several boxes of which one has a curve over it. A box's volume
  curve is an envelope over its level, which plays times the curve, so the
  level stays the box's own and is edited here as ever. Under the boxes is
  the [comment](#a-tracks-comment) of the track held.
- **The effects** (View → Effects, `Alt+E`), on the right with the
  inspector: the chain of the master, of a track or of the box held, chosen
  at its top. It opens over the track selected; the **E** of a track and of a
  box, and the effects button of a mixer's strip, the master's among them, open
  it over that one. See [Effects](#effects).

A box of samples is drawn as the audio editor draws its take, so it can be
zoomed in down to the samples; View → Waveform (`W`) and View → Spectrogram
(`S`) choose how. A double click on a box of notes opens its sequence in the
[notes editor](notes.md), as part of the same multitrack: one history for both.
The editor keeps to the part of the sequence the box plays ([Keep to the
box](notes.md#tools-and-gestures)), and a double click on another box of the same
sequence takes it there. The editor closes when the box is deleted or undone;
with the box back, a double click opens it again.

## Boxes

**An empty box of notes** is made with Track → **Add notes box**: over the
time range, or a bar long from the position cursor where none is selected. It
goes on the track selected, or on a new one, and a double click opens it in the
notes editor to write in it. Its beats and bars are the multitrack's where it
was made. Audio comes in by recording or from a file ([Bringing files
in](#bringing-files-in)).

A box held is drawn in the selection's color with a frame around it, over
whatever is drawn in it, so a box of a color of its own or under a long fade
still shows it is held.

| Gesture | What it does |
|---|---|
| Click on a box | selects it alone; the position cursor stays |
| `Ctrl` and a click on a box | adds it to the selection, or takes it out |
| `Shift` and a click on a box | selects every box in the rectangle from the selection to it, across tracks, as a drag over them would |
| Drag a box | moves it, with the rest of the selection, along the time and across tracks |
| Drag the edge of a box | trims it: its start or its end, without moving what it plays |
| `Ctrl` and a drag on the edge of a box | stretches it: what it plays fills its new length, at its pitch |
| Drag the corner of the fade drawn at a box's start or end | makes the fade in or out longer or shorter |
| Drag the slope of a fade up or down | bends it ([Fades](#fades)) |
| Drag the top of the fade, between its corners, up or down | sets the box's level: its samples are drawn and heard turned down, before the track's level |
| Drag on empty space | selects the boxes the rectangle crosses |
| Click on empty space | places the position cursor, and lets go of the selection |
| Double click on a box of notes | opens its roll |

The edges of a box carry no mark: the pointer's shape over one says what a
press there does, and changes as a modifier is held -- a two-way arrow for a
trim, an unfolding one for a stretch with `Ctrl`; over a box's body, the
plain arrow with `Ctrl` or `Shift`, which select. While the edge is held the pointer keeps the shape of what
the drag is doing.

A box moved or trimmed with **Snap to grid** on (`G`, View → Snap to grid)
lands on the grid; with **View → Relative grid** on it moves by whole grid
steps from where it was instead, keeping how far off a line it sat. An edge
brought near another box's edge, the position cursor or a marker lands on it.
A box dragged past the edge of the window scrolls it.

The grid is a note's length, a sixteenth unless **Preferences** says
another: choose it in **View → Grid** or in the toolbar, beside the magnet,
which shows the one in force (`1/16`, and `1/8 T` for a triplet's). It is
counted from the start of each bar, and its [lines](applications.md#zoom)
are drawn down the tracks.

When a box is placed over another, **Edit → Overlap** says what happens:
**Layer** keeps both as they are, and both are heard, whichever is drawn on
top; **Crossfade** (the default) fades each box over the overlap; **Replace** cuts the box
underneath away where the new one covers it. Layer and Crossfade are saved
with the multitrack; Replace is the window's.

**Every box fades in and out by itself**, over 15 ms, so that no edge clicks: a
box you add, and any other until you set its fades. **Edit → Automatic fades**
turns that off and on for the multitrack, which keeps it when it is saved, and
**Preferences** says how long the fades of a new multitrack are, 0 for none.

### Fades

A fade has a length and a shape. The secondary button on the line of a fade, or
on the corner at its end, opens the list of its shapes; over the rest of the
fade's span they are under **Fade in** or **Fade out**, before what is the
box's. They are also in the Region menu and in the inspector, and act on every
box held:

| Shape | How it goes up |
|---|---|
| **Equal power** | fast at first. Two different sounds that cross keep the loudness they had: the default |
| **Linear** | by the same amount all along. Two takes of one sound that cross keep the level they had |
| **S-curve** | slowly at both ends |
| **Squared**, **Cubed** | slowly at first, the second more so |

A fade out goes down as its fade in goes up. A slope dragged up or down bends
the shape it has, and the list of shapes in the inspector then says **Bent**,
which is how the fade is and not a shape to choose: the menus, which list only
what can be chosen, tick none.

A crossfade is a fade out and a fade in over the same time, each with its own
shape, which it keeps when a box is moved and the time they share changes. When
the boxes share no time any more, the crossfade goes and each has its own fade
back, in any of the three modes of **Overlap**. It is edited on the tracks,
zoomed in on the time the two share: the corner and the slope of each fade are
dragged, and the shape of each is in the menu over its line.
With **Edit → Automation follows edits** on, a box that is moved, copied or
pasted takes the stretch of its track's curves under it: where it lands, the
curve of the same parameter takes those values, and where it left, the curve
keeps the values on either side.

The Edit menu acts on the selected boxes:

- **Split** (`E`) cuts the boxes under the position cursor in two. The cut is
  not heard, unless it falls inside a fade: then the piece the fade is on keeps
  it, shortened to what the piece has beside the cut, and the two edges of the
  cut take the automatic fade. In a box of notes, **a note the cut falls inside
  of ends there**: a box plays the notes that start in it, and the piece after
  the cut does not start it again. Joining the pieces gives it its length back.
- **Join** (`J`) makes touching boxes one box again. A box read
  backwards, at another speed or around a loop is rendered first, as it
  plays, into the multitrack's folder, and the join lands once the render
  is written; a multitrack never saved has no folder, so it is saved
  first.
  Boxes of notes join only where each reads on from the one before,
  as the pieces of a split do.
- **Quantize** (`Q`) moves their snap points onto the grid: a box's start,
  unless **Region → Set the snap point** put it elsewhere. A group moves
  whole, by what its earliest box needs, so its boxes keep their distances.
- **Cut**, **Copy**, **Paste** and **Delete**. A copy is of the boxes whole:
  their fades, level, pan, color, curves, mute and layer go with them. A
  paste lands at the position cursor, on the selected track (with no track
  selected, on the tracks it came from); a block of several tracks needs as
  many tracks from there down. Pasted into another multitrack, a box plays
  the same file there, and the paste is refused when that multitrack does not
  hold it.

## Time ranges and areas

`Shift` and a drag on the ruler sweeps a **time range**. It is over every
track, its boxes and its curves alike, and over every track added while it
lasts: that is the **area** the Edit menu's time verbs act on. `Delete`,
`Ctrl+X` and `Ctrl+C` act on it too when no box is selected, whatever track is
held, and the range's own menu always does. A drag on the tracks never sweeps
one: it selects boxes.

- **Delete time** takes the area out and closes the gap on every track and
  its curves, and on the markers too with **Ripple all tracks**.
- **Insert time** opens as much time as the area is long at its start.
- **Crop to selection** keeps only what is inside it.
- **Delete** takes out what is in it; with **No
  ripple** the gap stays.
- **Cut**, **Copy** and **Paste**: a copy of an area takes its boxes cut at
  its edges and the stretch of each curve, and a paste writes each curve onto
  the curve of the same parameter on the track it lands on, and says on the
  status line which ones found none.

**Edit → Ripple** says what closes up behind a delete or a cut, of the boxes
selected or of a time range:

- **No ripple**: nothing moves, and the gap stays.
- **Ripple per track**: on each track that lost something, what comes after
  moves back by the time left empty; its curves too, while **Automation
  follows edits** is on.
- **Ripple all tracks**: what comes after moves back on every track, with the
  curves, the markers and the sections; a marker inside the time that closes
  goes.

A box deleted under a ripple closes only the time no other box of its track
covers, and never cuts or removes a box you did not select. Moving a box and
dragging its edges never ripple.

**Edit → Paste mode** says what a paste does to
what is under it: **Merge** goes over it, **Overwrite** clears the span
first, **Insert** opens time for it and moves on what is after.

Where time opens, closes or is cropped, every take lane of a track goes with
it, the ones it does not play as well, so a take stays under the version made
from it. What is taken out leaving its gap, copied or pasted is of the lane
that plays alone.

## The Region menu

The **Region** menu acts on the selected boxes. A box of a group is selected
with its group, so every verb acts on the group whole, and each verb is one
step of the undo history. The same menu opens with the secondary button over
a box. A verb that finds nothing to change says so in the status bar.

- **Nudge earlier**, **Nudge later** (`Alt+Left`, `Alt+Right`) move the boxes
  by one step of the grid. **Spot to cursor** puts their start at the
  position cursor; **Spot to original time** puts each one back where its
  recording was made, when the file says when that was: a Broadcast Wave's
  time reference, counted from a timeline that starts at midnight.
- **Duplicate** (`Ctrl+D`) puts a copy right after the boxes; **Repeat...**
  asks how many copies, and whether they are linked to the boxes; **Fill
  range** repeats them up to the end of the time range. The copies are what is
  selected afterwards, so a second `Ctrl+D` goes on from the first.
- **Mute** (`M`).
- **Lock** holds a box's position, its length, or everything: a locked box
  shows a padlock before its name, refuses what would change what it holds,
  and the verbs over many boxes leave it out. **Unlock** lets go.
- **Trim to range**, **Trim start to cursor**, **Trim end to
  cursor**. **Slip content earlier**, **later** (`Alt+Shift+Left`,
  `Alt+Shift+Right`) slide what a box plays under it, the box staying where
  it is.
- **Align starts to cursor**, **ends** or **snap points**.
  **Set snap point at cursor** marks the instant of the box that
  lands on the grid when it is moved or quantized. The position cursor is
  always somewhere: a multitrack opens with it at the start, so a verb to
  the cursor acts there until a click moves it.
- **Split at grid**, **Split at transients** (where something starts
  in its samples) and **Strip silence...**, which asks what is silent: a
  threshold, the minimum silence and a pad kept at each edge of what stays.
  A silence at the start or the end of a box goes whole, and a box that is
  silent throughout goes with it.
- **Fade in** and **Fade out** choose the shape of the boxes' fades
  ([Fades](#fades)).
- **Reverse** plays the box backwards, and draws its picture mirrored;
  what is written over the picture (a peak figure, a ruler, the loudness
  numbers) still reads forwards.
  **Keep pitch** makes a change of its speed (a stretch, a change of
  tempo on a box fixed on the beats, stretched) change how long it lasts and
  not how high it sounds; off, the box plays as a tape does, higher when
  faster. A stretch turns it on. The inspector's **Pitch** transposes the
  box by semitones whatever its speed, and **Keep formants** keeps the
  colour of a voice where it was when it is transposed. A box whose pitch is
  not its speed is heard while it plays, from wherever the transport is,
  through the algorithm **Real-time stretch** chooses for the whole
  multitrack: the **phase vocoder, real-time variant**, or **WSOLA**, a
  simpler algorithm at about half the cost and well below in quality (a
  chord roughened, an attack doubled), which moves the formants with the
  pitch. A render may read with the **phase vocoder's offline variant** (see
  [Rendering](#rendering)): the same algorithm as the real-time variant,
  which costs a little more and keeps the formants more closely.
  **Channels** chooses how its channels reach the track: as recorded,
  swapped, both into one, the left only or the right only, and the box
  draws its channels as they reach the track (a swapped box shows the
  right channel on top, a box of the left only shows one row); **Invert
  polarity** turns its samples upside down. A box whose channels are mixed
  (both into one, a polarity inverted) is drawn as recorded and its label
  says `(mix)`. **Normalize** sets its level so
  its loudest sample reaches full scale.
- **Paste attributes** writes the level, the fades and the curves of the box
  copied last onto the selected ones; **Propagate to same source** writes
  them onto every box that plays the same file. **Replace source** makes
  the boxes play the file chosen in the sources list instead;
  **everywhere**, every box that played theirs.
- **Group** (`Ctrl+G`) makes the boxes one group, **Ungroup**
  (`Ctrl+Shift+G`) undoes it and **Regroup** makes the group last undone
  again. **Link copies** makes an edit to what one box plays (reverse,
  channels, polarity, slip, its source) reach the others; **Make unique**
  undoes it. A copy is independent until it is linked.
- **Timebase** says what a change of tempo does to the boxes: nothing
  (**Fixed in time**), move them with their beat (**Fixed on beats**), or
  move and stretch them (**Fixed on beats, stretched**).

## Tracks

- A click on the space beside a header's controls holds the track, and lets
  go of the boxes held; `Ctrl` and a click adds a track to the ones held, or
  lets go of it. A click on a box lets go of the tracks. `Delete` with no box
  held and no time range removes the tracks held, with everything on them,
  and leaves none held; **Delete** in the menu over a header removes them
  with a range there too.
- A click on a group's or a folder's header holds it alone. What it holds is
  drawn with a fainter wash, since it goes where the group goes: deleting,
  hiding or freezing the group does the same to every track in it.
- A click on the header of an automation row holds that curve, and lets go of
  the tracks; `Ctrl` and a click adds a curve or lets go of it, and `Delete`
  removes the curves held with their points.
- A drag from that space carries the track up or down the stack, and lands
  it where it is let go, one step of the history.
- A double click there holds the track and opens its name in a field over
  it, selected whole: what is typed replaces it, `Enter` or a click
  elsewhere gives it, and `Escape` leaves it as it was. A name left empty
  gives the track its default, `Track N`, `Group N` or `Folder N`, which is
  also what a track, a group or a folder is called when it is made. Tracks
  are added from the empty space under the last header, where a double
  click adds one at the end, or from a track's menu, above or below it.
  Track → Add track adds one after the held track, or at the end with none
  held.
- View → Reset track heights and View → Compact tracks set every track to its
  default height, or as low as its header can be used, so that the most tracks
  are in view; where there are more, the rest are scrolled to.
- The secondary button opens the menu of what it is over, and only that,
  holding it as a click would (a box or a track already held keeps the rest
  of the selection, so the menu acts on all of it). Over a box it has what
  edits it: **Cut**, **Copy**, **Paste**, **Delete**, **Split**, **Join**,
  **Glue**, **Render in Place** and **Quantize**, then the **Region** menu.
  Over a track, a group or a folder it has **Rename**, which types its name
  over the header, **Paste**, **Delete** and the **Track** menu. They are the
  same entries the menu bar has. Before those, under **Curves** over a box and
  at the top over a track, it shows or hides each of its curves, one at a
  time, and adds a curve over each control it has none over (**Add Volume
  Curve**, **Add Pan Curve**, **Add Width Curve**, **Add Mute Curve**, and
  one per control of its instrument and of each of its effects, named by the
  instrument or the effect and the control, starting at the control's value); over a track it also makes a
  **New Track**, a **New Notes Track**, a **New Group** or a **New Folder** **Above** or **Below**
  it, at its level (below a group, after what the group holds; below a
  group's last track, still in the group), and puts the track in a group or
  takes it out. Under the last track it makes a **New Track**, a **New
  Notes Track**, a **New Group** or a **New Folder** (over the tracks held, or empty) at the end,
  and sets the rows' heights. Over a curve's own row, its header with it, the
  menu is that curve's: **Curve Active** turns it on or off, **Hide Curve**
  puts its row away, **Remove Curve** removes it, and after them comes the
  Track menu's **Curves**, over the curves held; the menu of a box or a track does the same for each of its curves
  under **Active Curves** and **Remove Curve**. Over a curve's point it
  starts with **Remove Point** (`Ctrl` and a click on it does the same; a
  curve keeps two points, so of two neither is removed). Over a point, or over
  the line of a curve, on its row or on a box, come the **shapes** of the
  segment there, the one it has marked: **Linear**, **Exponential**,
  **S-curve**, **Equal power**, **Squared**, **Cubed**, **Hold** (the value stays
  until the next point) and **Step** (it goes to the next point's at once). The
  segment of a point is the one that leaves it, and of the last point the one
  that ends there. **Exponential** goes by ratios, so it is not offered from or to
  zero nor across it, and **Squared** not below zero; a bent segment has none
  marked, and a curve of steps (a mute's) has no shapes. Over the line of a
  curve on a box what follows is the curve's (**Curve Active**, **Hide Curve**,
  **Remove Curve**), and the box's menu is beside the line. Over a knob of a header with
  **Reset** it (to unity, or the centre). Over a take lane's row the Track
  menu's **Take lanes** come before the Track menu.
- Inside the **time range** the menu is the range's, over its boxes and its
  curves' rows as over the space between, but over a curve's point, which
  keeps its own: **Play/Stop**, **Loop**, **Zoom to Selection**
  (`Shift+R`), **Cut**, **Copy**, **Delete**, **Delete Time**, **Insert
  Time**, **Crop to Selection**, **Section From Selection**, **Curve
  Region From Selection**, and the boxes held trimmed to it or filled
  across it. Nothing held is let go.
- Over a **section** on the ruler, after its own entries (see
  [The time ruler](applications.md#the-time-ruler)), **Copy Section to
  Cursor** and **Delete Section** act on that section, wherever the
  position cursor is.

**The wheel** over the tracks zooms the time, and with `Shift` it scrolls the
time sideways. Over the headers it scrolls the tracks up and down, and with
`Ctrl` it makes every row taller or shorter at once, in proportion. One row
alone is made taller or shorter by dragging the bottom edge of its header.

**Automation** is a curve over one control of a track (its volume, pan, width
or mute, or a control of its instrument or of one of its effects), drawn in a row under it, or over
one control of a box, drawn inside the box, from the lowest value the control
takes to the highest: a frequency's row has as much room for each octave, as
its slider turns. Its points are edited as any curve's ([Curves](curves.md)). A mute's
curve only steps: a point lands on off or on, and holds until the next one.
Every control a curve moves follows the curve while it plays: the header's
dials and its mute, the strip's fader, pan and mute, a send's level, an
effect's controls and the inspector's pan and mute of a box. Holding the control
takes over while you hold it, and letting go gives it back to the curve.
What is held is written into the curve only when the curve is armed.

**Recording a gesture into a curve.** The header of an automation row has two
switches: **A**, whether the curve is active, and **W**, whether it is armed
to be written.

1. Show the curve (the track's **A**, or **Add ...** in its menu) and press
   its **W**. Arming turns the curve on, and gives one with no points yet the
   line it rests at.
2. Play. There is nothing to arm for recording and no **Record** to press:
   the **R** of a track and **Record** are for sound and notes, and an armed
   curve has nothing to do with them.
3. Move the control: the header's dial, the mixer's fader, a control of the
   effect. From where you take it to where you let go, the curve takes what
   your hand does, and past it the curve is as it was. The curve changes on
   the screen as you move. Each pass is one step of the history.

A switch (a mute, an effect's on or off) has no let-go, so a click on it
holds until the playback stops. What happens after the hand lets go of any
other is the track's mode, **Track → Automation**: in *Read* an armed curve is
written as *Touch* does, and *Touch*, *Latch*, *Write* and *Trim* arm every
curve of the track at once, each **W** lit ([Time, takes and snapshots](#time-takes-and-snapshots)).

A curve over a control of the track's **instrument** moves it in every note
the instrument plays, while the note sounds, whatever value the note says of
it; a curve in the box's own notes over the same control wins over it. In the
panel the control follows the curve and is not held by hand, except in a
plugin, which is one instrument for all its notes.

A curve **turned off** stays where it is, drawn in quieter colours with
*(off)* after its name, and is edited as any other, but it moves nothing:
the control plays its own value again until the curve is turned on. A
track whose **Automation** is *Off* plays its own values the same way, and
its controls stop following its curves. **Remove Curve** takes the curve
away with its points; Undo brings it back.

## Effects

A track, a box and the master each have a **chain** of effects: what the
box plays, then the track's, then the master's, each effect working on what
the one before it made. The effects panel shows one chain at a time. To open it over a
track press the **E** of its header; over a box, the **E** beside its name, or
**Effects** in its menu while it has none; over the master, the effects button
of its strip in the mixer. View → Effects opens it over the track selected.
Another chain is chosen at the panel's top, among the master, the tracks and the
box held.

- **The browser** lists every def the engine holds that an effect can be:
  its kind first (**Effects**, **Instruments**, **Note effects**,
  **Analyzers**), then what it does (its tags, *reverb*, *eq* ...), its
  family (SynthDef, FaustDef, GraphDef or plugin) and its name. **Insert**,
  or a double click on a row, adds the one chosen at the end of the chain.
  Plugins (CLAP and VST3) are available only on Linux for now.
- **The chain** lists its effects in the order they work. **Up** and
  **Down** move the one chosen, **Remove** takes it out with the curves
  over its controls (one undo brings them all back), and **Bypass** lets
  what it is given through as it is, faded so it does not click; a
  bypassed effect costs nothing while it is. **Bypass Effects**, in the menu
  the secondary button opens over a track's header or a box, bypasses the whole
  chain, and a second time gives it back as it was: an effect bypassed by
  itself before stays so.
- **An effect copied** (**Copy**) is put after the one chosen, in this chain or
  in any other of the multitrack, by **Paste**; **Paste settings** carries its
  values onto another effect of the same def. **Replace**, beside **Insert**,
  puts the def chosen in the browser in the place of the effect chosen in the
  chain, bypassed if that one was; the curves over the other's controls go
  with it, and one undo brings it all back. The menu the secondary button opens
  over an effect of a mixer's strip has the same: **Copy effect**, **Paste
  effect**, **Replace effect...**, which opens the panel to choose the def, and
  **Replace with copied effect**.
- **Sidechain**, for an effect whose def has one, says what the effect
  listens to beside what it processes, as a compressor that lowers one track
  while another sounds: a bus, or a track. A track chosen is sent, before its
  fader, to a bus of its own (*Sidechain* and its name) that nothing plays,
  so its fader, its mute and a solo elsewhere change what is heard of it and
  not what the effect listens to; the send is one more of its strip and of
  the routing grid, to be moved or turned down there, and goes with its bus
  when the effect listens to something else or is removed. A bus no track
  writes says so in the list (*nothing feeds it*). With **Own input**
  the effect listens to what it is given, and a plugin with **None** does
  what it does with nothing connected. A stereo bus into a mono sidechain is
  listened to as the average of its sides. A freeze or a render of the track
  alone hears the sidechain still.
- **Gain reduction**, for an effect whose def says it, is a meter of what the
  effect takes away, in decibels: it hangs from the top, empty while nothing
  is taken, with a column for each channel the def says it for. It moves as
  the multitrack plays. In the audio editor's panel of processes it moves
  while the process in hand is heard. What a def writes to have one is in
  the server's book, with `/def_query`.
- **An equalizer's curve**, for an effect whose def says which of its controls
  are a band's, is drawn over the controls: what the bands do together from the
  lowest frequency to the highest, in decibels, with a point for each. Drag a
  point across to change its frequency and up or down to change its gain; one
  that has no gain, as a high pass, moves across alone. The wheel over a point
  narrows or widens its band. The sliders under the curve are the same
  controls and move with it, and a drag is one step of the history. While the
  multitrack plays, the spectrum of what the equalizer is given is drawn behind,
  before the equalizer changes it; in the audio editor's panel of processes,
  while the process in hand is heard. A band switched off is drawn dim and does
  nothing to the curve. A plugin has its curve where its parameters are named
  as an equalizer's and are in hertz and decibels, which a VST3 plugin's are
  not. How a def says its bands is in the server's book, with `/def_query`.
- **The presets** of the effect chosen are listed under the chain, by name:
  the ones kept for its def, then the programs a VST3 plugin brings of its
  own. Choosing one sets the effect to it, one step of the history; the list
  says **No preset** while the effect is set to anything else. Type a name
  and press **Save preset** to keep what the effect is set to, a plugin's own
  state included; the button says **Replace preset** when there is one of
  that name. A preset is a file, `presets/<def>/<name>.json`, kept where the
  defs are: in the project's data folder, or in yours outside a project.
  Every window lists it, and to remove one you remove its file.
- **Plugin editor** opens the window a plugin draws for itself, when the
  effect chosen is one: what you move there is the effect's value, as in
  the panel, and a drag is one step of the history. A curve drives it there
  too, and holding a control of that window takes over as the panel's
  does. What the plugin keeps besides its controls (a preset it loaded,
  a setting with no control) is read from it when the multitrack is saved
  or rendered: the file keeps it, a render plays it, and the plugin is in
  it again when the multitrack is opened. Undo and redo (Ctrl+Z,
  Ctrl+Shift+Z) in that window are the multitrack's, as in its own, and the
  plugin does not get those keys; a plugin that opens a window of its own
  making instead keeps them.
- **The effect** chosen shows its controls, each as its def describes it: a
  slider over its range, a switch, a list, or a number with arrows. Moving
  one sets the effect's value, which is saved with the multitrack. A slider
  or a number a curve drives follows the curve as it plays, shows its own
  reading and says *Curve* beside it; holding it takes over while you
  hold it, as a track's fader does, and letting go gives it back. A switch
  or a list a curve drives follows it the same way, and a click on it
  while the multitrack plays holds it until the transport stops.

**A track's instrument** is the first row of its chain, over the effects:
what plays the notes of its boxes, those that name none of their own (or the
*default*, which is the same). With
an instrument chosen in the browser, **Set instrument** or a double click
puts it there, and **Remove** goes back to the default. It is not
moved nor bypassed, and a chain without that row refuses an instrument: it
is no effect. Its controls are the track's: a note that says one of
them keeps its own value, and pitch, level and length are always the note's.
A plugin is one instrument for the whole track, with its own editor, and is
heard through the track's effects and fader. What a box adds to its own sound
(its level, its fades, its effects) does not reach a plugin's notes; a box
muted plays none. The row is not shown on a track that holds only samples.

Each change of a chain is one step of the history. A curve can drive any
control of an effect, as it drives a track's volume; one over a switch or a
list goes in steps, as a mute's does, and lands on the values it has. An
effect that is not heard is listed under the chain with the reason: the
engine has no def of that name, or it has more channels than a track or box
that is not mono. A render that would leave one out is refused with the same
reason, unless the effect is bypassed. A plugin that stops while it plays is
named on the status bar.

An effect made for one channel on a wider track or box works on each channel
apart. An effect of two channels on a mono one is given the same on both, and
what it makes of them is averaged back to one.

## The mixer

**View → Mixer** (`Alt+M`) shows a **strip** for each track along the foot
of the tracks, the master's first, on the left. The mixer, the **Routing**
and the **Links** are the tabs of one [band](applications.md#panels), each
shown by its View entry, one at a time: the band stands over the tracks,
which keep their size under it, never taller than the tracks, and scrolls sideways when the page is wider than the window.
Drag its edge for more or less of it: the faders and the meters take what
there is, and where the strips no longer fit the mixer scrolls down to their
foot as well: the wheel goes down, and `Shift`
with the wheel goes sideways.
A strip is the track itself, never a copy:
moving its fader moves the header's, in every window over the multitrack,
and each change is one step of the history. A double click on a fader, a
pan or a send's level puts it back at its default: unity, or the centre.

**A strip is as tall whatever its track holds.** Under the name, a line of
icons says what the track is fed by, how many effects it has and how many
sends. Each has its color, green, violet and blue: an icon is filled with it
while its section is open, has its **outline** in it while something is set
there, and is dimmed with nothing behind it. **Press an icon** and its section
opens over the pan and the fader, leaving the mute, the solo, the level and the
output in view; another icon takes its place, and the **×**, or the icon
again, shows the fader. A section longer than the strip scrolls. The secondary
button on an icon or in a section opens a menu of what it does, and on an
effect or a send, what is done to that one.

- **Input**, the first icon: a waveform for a track that plays its audio, a
  keyboard for one that plays notes with an instrument, a folder for a group
  and an arrow going in for one fed by a bus. In its section, what the track
  plays: *Audio* or *Notes*, what its boxes hold, or a **bus**. A track that
  holds boxes plays them and has no other input, and so has a group, which
  plays the *Tracks* it sums; an empty track may be given a bus, which is any
  but a group's own. A group is made a folder in the track's menu, never here.
  A track fed by a bus is the **bus's track** (a return): it plays whatever
  the tracks sending to that bus give it. Deleted, it takes with it its bus
  and the sends to it, unless another track or an effect's sidechain listens
  to that bus, and a track whose output was that bus goes to its parent.
- **Instrument**, in the same section: what plays the track's notes; the
  button opens the effects panel over the track with the instruments to choose
  from ([Effects](#effects)). A track that holds only samples, and one fed by a
  bus, have none.
- **Effects**: each effect of the track's chain, in its order; pressed, it
  opens the chain in the effects panel at that effect, and the **+** opens it
  to add one. One that is bypassed is dimmed. Its menu has **Edit**,
  **Bypass**, **Remove effect** and what copies, pastes and replaces it
  ([Effects](#effects)), and the section's has **Add effect...**, **Paste
  effect** and **Bypass effects**. A frozen track's icon is a snowflake.
- **Sends**: each send carries the track to a bus at its own level, in one
  line: the dial of its level, which its tip and the status bar say, and the
  name of the bus. Pressed, the name opens the send's menu: its **tap**, *Pre
  effects*, *Pre fader* (heard whatever the fader says) or *Post fader*, and
  **Remove send**. A **P** after the name says that the send is taken
  before the fader. The **+** adds one: to a bus there is, or to a
  **New bus**, which makes a bus, a track fed by it and the send to it in one
  step. The section's menu has **Remove all sends** too.
- In one row **M** (mute), **S** (solo) and the shield (**solo safe**: a solo
  elsewhere never silences it), and under them the **pan**, its value beside
  its dial.
- The **fader** beside the **meter**, at one height in every strip and as tall
  as the panel lets them: make the panel taller and they grow, or lower and
  they shrink, the numbers further apart. The fader goes
  from silence at its foot to 6 dB over unity, its levels marked at its
  groove, the longest mark at unity: around unity a decibel takes the same
  travel all along, and less the further down it is. The numbers beside it are
  the meter's, whose clip lamps are the header's: they stay until a click on
  the meter or the next play, the master's too. The field under it says the level and is typed into:
  click it, type a level in decibels (`-6`, `0`, `-inf` for silence) and
  press `Enter`. A level a curve is driving is not typed over: the field says
  so, and the fader, held, writes over the curve. The fader's handle is held
  where you take it, and a click beside it brings it there. A send's level, a
  header's volume dial and a volume lane go by the same scale and read in
  decibels too.
  Beside it is where the meter reads the track, at the taps a send reads at:
  *Post* fader (the default, what the track gives the mix), *Pre* fader
  (what its fader is given, whatever the fader says) or *Pre FX*
  (what its regions or its bus give it). It changes what is read, never
  what is heard, and is saved with the multitrack.
- **Output**, at its foot: where the track goes after its fader. The first
  entry is its **parent**, the group that sums it or, outside one, the
  master, and a track moved into a group or out of it follows. *Master*
  sends a track of a group past the group's sum and leaves it in the group; a
  bus sends it there; and *None* sends it nowhere, so it is heard by its
  sends alone, or not at all. The master sums every output that reaches it,
  through its own effects, pan and fader.
- **Master width**, the choice at the top of the master: *Mono*, *Stereo*,
  *3.0*, *Quad*, *5.0*, *5.1*, *7 channels* or *7.1*. Every track's output
  is mixed into it (a stereo track into 5.1 by its pan, a 5.1 track into
  stereo by the standard downmix), and a render of the multitrack writes
  that many channels. A master wider than the device you listen through is
  folded down to it by the same table, so a 5.1 mix is heard whole on two
  speakers; the render still writes all of its channels. One edit, which
  Ctrl+Z takes back.
- **Loudness**, in the lines where the other strips have their switches and
  their output, so its four numbers are in view at any height: how loud what it plays is, in LUFS, as
  ITU-R BS.1770 and EBU R 128 measure it, a number each: **M**, the momentary
  reading (the last 400 ms); **S**, the short-term one (the last 3 s); **I**,
  the **integrated** one, the loudness of everything played since playback
  started; and **LRA**, the **loudness range** over the same time, in LU, how
  far apart its soft and its loud parts are. They are not the left and the
  right: each measures every channel together, and M follows every hit while S
  moves slowly, or stands still over a steady rhythm. I and LRA start again
  each time you play from the cursor, go on where they were after a pause, and
  stand still while nothing plays, so playing a song from its start to its end
  reads the song. The number is green under -23 LUFS, the programme loudness
  EBU R 128 aims at, amber from it and red from 5 LU over it. Silence reads
  -70, the least the measure counts, and adds nothing to I.
  A master past stereo is measured by its layout: a surround counts for more
  than a front channel, and the LFE does not count.

**A track is as wide as its widest box**, and one of mono boxes plays two
channels while one of them is panned: that box goes where its pan says, and the
others stay in the centre at the level they had. In a mono mix no pan is heard.

**In a surround master a mono or a stereo track is on the front pair**, the
left and the right, where its pan puts it, and on no other channel. A track or a
master of more than two channels has no pan: its dial in the mixer is dimmed.

**A pass begins from silence.** What an echo or a reverb was still sounding
where you stopped is not heard when you play again; after a pause it goes on.

**A parameter is one value wherever it is shown.** A track's volume is
its header's dial, its strip's fader and the curve in its lane, and all
three stand at one value, a point of the curve as far up its lane as the
fader is up its groove. However long you drag one, **one Undo puts it
back** where the drag began, with the tracks a link moved along. Where a
curve moves the parameter, the dial and the fader follow the curve as it
plays; a hand on either holds the parameter at its value, the other
follows the hand, and letting go gives it back to the curve (a track in
*Touch* or *Latch* writes what the hand did). A send's level, an
effect's control and the master's volume and pan work the same way, and
a track's mode writes what a hand does to its sends and to the effects
of its chain. A switch over a curve (a mute, an effect's on/off or a
list of its modes) follows the curve too, and has nothing to let go of:
a click while the multitrack plays holds it at the new value until the
transport stops, written as a step where the track's mode writes; with
the transport stopped it is refused, and the status line says why.

**Every control of a strip names itself**: resting the pointer on one shows
what it is (*Mute*, *Level*, *Meter point*, a routing cell's *Track 1 to
Master*), and the status line says what was just done to it by that name
and its value: *Mute on*, *Level -6.0 dB*, *Meter point: Pre fader*.

**A solo keeps the path**: the soloed track is heard through the bus tracks
it reaches, and a bus track soloed is heard with the tracks that feed it.
**Track → Exclusive solo** makes a solo let go of every other one. A track's
own mute is kept under a solo.

**View → Routing** (`Alt+R`) adds the **routing grid** as a tab of its
own, chosen as it is shown: a row per track against a column per destination, the master and
each bus, each named over its column; a cell is lit where the track
reaches that destination, by its output or a send. Turning a bus's cell on adds a
send after the fader; turning it off takes the send away. Turning off the
cell its output lights, the master's or its group's, leaves the output at
*None* and the sends as they are, and turning it on brings the output back:
a bus the output went to until then stays lit, reached by a send.
A cell that sends a track back to a bus it is fed by makes a loop, and what
goes round it is heard again and again: turn a level in it under unity first,
or it grows.

**Links.** A link is tracks that share what is done to one of them; it
carries no signal, which is a bus track's. **Track → Link selected tracks**
makes one of the tracks held by their headers, or, with none, of the tracks
of the boxes held; the Links tab lists them as a table, a row per link
under the names of what it may share, each switched on in its
column:

- **Edit**: a box held on one member holds the boxes of the others over the
  same time, so a split, a move or a delete is made on all of them.
- **Height**: a member's row resized, by its edge, resizes the
  others'.
- **Lanes**: a member's take lanes shown or hidden as rows shows or hides
  the others'.
- **Gain**, **Pan**, **Mute**, **Solo**: moving one on a member moves it on
  the others, by the same offset (**Rel** on: a fader by the same decibels,
  a pan by the same amount) or to the same value (**Rel** off).
- **Sends**: a send's level or mute moved on a member moves the others'
  sends to the same bus, by the same ratio with **Rel** on.
- **Inserts**: a control of an effect set on a member sets the same
  control of the effect at the same place in the others' chains, where it
  is an effect of the same def, to the same value.
- **On**: the link acts; off it keeps its tracks and shares nothing.

**Track → VCA for selected tracks** adds a **VCA**: a track of its own,
with no audio, whose fader, mute and curve scale the tracks it holds
without moving their faders. A VCA can be held by another, and soloing it
solos what it scales. Its row draws its curve, as any track's does, and
**Remove** on its row takes its track away with it. A link made by hand
is named `Link 1`, `Link 2`, ..., the first number no link is called
by.

**Track → Quick link** (`Alt+L`) links the tracks of the boxes held for as
long as it is on, sharing everything, and is never saved.

**Track → Add bus** adds a bus of the session: a track fed by it is a
**bus track**, where the tracks that reach the bus are summed and processed.

**Groups and folders.** A **group** holds tracks and sums them: a bus of its
own feeds it, the tracks it holds are heard through it unless their output says
otherwise, and it is a bus track with its strip, its effects and its fader.
A **folder** is a group that does not sum: it only holds its tracks, has no
strip in the mixer, and its header has no dials, meter or automation. Both
show, hide, mute, solo and select what they hold together, and a group or a
folder can hold others, so groups inside a group are submixes summed into
it. **Track → New group** and **Track → New folder** make one over the
tracks held by their headers (or the tracks of the boxes held), above the
first of them, and an empty one after every track when nothing is held. A
track goes into one and out of it:

- **by dragging its header**: dropped right under a group's header, or
  between two of the tracks it holds, it goes in; dropped after a group's
  last track, among tracks no group holds or in the empty space under the
  last track, it comes out. A group dragged carries the tracks it holds,
  and goes into another group by the same rule.
- **by its menu** (the secondary button over its header): **Put in Group**
  lists the groups and folders it can go in, and **Take Out of** names the
  one it is in.
- **Track → Remove from group** takes the tracks held out of theirs.

A press on a group's header holds it, and draws what it holds with it. Its mute
and its solo reach every track it holds, at any depth, and leave each
track's own toggles as they were.

**A group becomes a folder, and a folder a group**: **Convert to Folder**
and **Convert to Group** in its menu, or **Track →
Convert group/folder**. Converted to a folder, it only holds its tracks again, and its bus
goes when nothing else uses it, as it does when the group is deleted. A track
that names an output keeps it, in a group or a folder, and sends to other buses
as any track does. A track stops
feeding the group and stays in it with its **output**: *Out: Master* past the
group, or *Out: None* to be heard by its sends alone, and a group inside a
group does the same with its own.

**The nesting band** down the left of the headers says what holds each
track. Every track has a thin column with its number, by its place among
the tracks of its kind whatever its name: `t1`, `t2` for tracks, `g1` for
groups, `f1` for folders. A group's or a folder's column goes on down as a
thin strip over every row it holds, and each of those has its own column to
the strip's right, so the columns nest as the groups do. The columns take their width from the
headers, never from the tracks, so grouping moves nothing on the time axis.
A press on a group's strip, beside any track it holds, is a press on the
group: it holds it, carries it and opens its menu.

Under a group's or a folder's number is its fold toggle, `-` while it is
open: a press folds it, `+`, and the tracks it holds (and those their
groups hold) leave the stack, the tracks under them moving up; a second
press brings them back.
**Track → Fold/Unfold folders** folds every folder where any is
open, and unfolds them all where all are folded. A fold is the window's,
like the zoom: it changes nothing that plays and is no edit.

### A track's comment

Hold a track, by its header or by a box of it, and write about it in the
inspector's **Comment** (View → Inspector): which microphone, which take, what
is left to do. It is free text of as many lines as it takes, saved with the
multitrack, and changes nothing that sounds. What is typed in one go is one
step of the history. While the field is typed in, `Ctrl+Z` undoes in the field.
With no track held, or several, the field takes nothing.

### Hiding tracks

**Track → Hide Selected Tracks**, or the check of a row in the list of the
tracks (View → Tracks), takes a track out of sight: its row leaves the stack
and its strip leaves the mixer, and so do those of what it holds. **A hidden
track sounds as it did.** Its row in the list stays, dimmed, with its check
off: the check brings it back, and **Track → Show All Tracks**, or the button
under the list, brings back all of them. With several rows chosen, the check
of one is the check of all. Hiding is an edit, undone as any other and saved
with the multitrack.

### What a group's row shows

The row of a group or a folder has two views, its **sum** and its
**minimap**. A group opens on its sum and a folder on its minimap; **Track →
Sum/Minimap**, or the entry of the row's own menu, switches
the ones held. The view is the window's, as a fold is: it is no edit and
changes nothing of what is heard.

**The sum** is what reaches the group, drawn in grey, a row for each of its
channels, each the sum of what is sent to that channel, at its level, its pan
and its fader: the tracks and the groups whose output is the group, and the sends to
it, whether the group holds them or not. A track it holds whose output is
elsewhere is no part of it. It shows no boxes and none is
edited there; they are edited on their own tracks. It is drawn from the peaks
of the boxes, so an effect, a width and a curve over a fader, a pan or a mute
do not show in it, and in the spectral view the row draws no samples, since spectra
do not add.

**Track → Measure Sum** renders what reaches the group, with all of that
in it, and draws it in the place of the added peaks: in the color of any other
samples, and in the spectral view too. It is measured before the group's own
effects and fader. An edit that changes what reaches the group puts the grey
sum back, until it is measured again or the edit is undone. The notes of a
track with an instrument are not in it, as they are not in a render.

**The minimap** is a strip for each box of the tracks the row's track
holds, folded or open, in its track's band and at its own time. Each strip
is that box: a click holds it, a drag moves it in time on its own track,
`Ctrl` and `Shift` select as on a box, a sweep across the row holds the
boxes it crosses, and its menu is the box's. A folded folder is edited
this way without opening it.

**A box goes on a track that plays it.** A bus track, a folder and a VCA
have no take of their own, so a box dragged over one of them stays on the
last track that plays boxes, files or sources dropped on one land nowhere,
and a paste, an import or a script that would put a box there is refused,
with the reason. For the same reason, a track that holds boxes is not made
a bus track, a folder or a VCA.

## Rendering

A render plays what the multitrack plays, through the server's offline
render, and writes it: the same effects, the same curves and the same mix
as the transport sounds, sample for sample. **Process → Render...** asks for
it along these axes, and every other render is the same form with its axes
already chosen:

- **Range**: *Entire multitrack*, *Time range*, *Selected tracks* (those of
  the boxes selected too) or *Selected boxes*, each track then over the span
  its boxes cover.
- **Signal**, where in its path the sound is taken: *Dry sources*; *Boxes with
  effects*, their fades and level included; *Tracks pre-fader*; *Tracks
  post-fader*, after the whole strip; *Tracks through master*, each one's part
  of the mix, as a solo of it sounds; or *Master*.
- **Destination**: *Single file*, *File per track* or *File per box*, into a
  folder; or onto the multitrack: *In place* of what it rendered, on a *New
  track* below each track, or on a *New take lane* of each, the one that
  plays.
- **Originals**: *Keep*, *Mute* or *Remove* what was rendered.
- **Tail**: how long it goes on past the end, for what rings on.
- **File type**: WAV, or Wave64 and RF64, which hold more than 4 GB. It is
  asked where files are written, as the three after it are. One file can still
  change its type in the dialog that asks where it goes, or by the extension
  typed there.
- **Sample rate (Hz)**: any whole number of hertz. It starts at the one the
  multitrack plays at.
- **Bit depth**: every one the audio editor saves in. A file of integers holds
  nothing past full scale: what is louder is cut at it, and the status bar
  says by how much.
- **Dither**: for 16 and 8 bits, with or without noise shaping
  ([what each does](audio.md#dither-and-noise-shaping)).
- **Stretch mode**: *Real-time* reads the stretched and transposed boxes as
  the transport does, with the algorithm **Region → Real-time stretch** chose,
  so the render is what was heard; *Offline* reads them with the phase
  vocoder's offline variant, which the render is then knowingly not. A render
  that reads such a box says with what in its progress (*Render, stretched
  with the phase vocoder, offline variant*).

What lands on the multitrack is what was taken in, and nothing else is
touched:

- Only what was rendered is muted or removed: the boxes held and not their
  whole track, or, over a time range, what of each box is inside it, cut at
  its ends. A curve that would undo the mute is turned off and kept.
- A new take lane also holds a copy of the boxes that were not rendered, so
  the track goes on playing them.
- The master lands on one new track, *Mix*, or in a file.
- **Nothing is heard twice.** A render taken after a track's effects or its
  strip is not put back in front of them: in place, or on a new lane, it is
  refused where they do something, and the form stays open saying what to ask
  for instead, which is a new track or the boxes themselves.

**File → Export → Mixdown...** renders the master over everything to one
file, and **Stems...** each track through the master, a file each, aligned
from the start: the tracks held, or every one where none is. A VCA's track and
a folder that sums nothing have no signal and no file; a group has one, which
is the sum of its tracks', so the files of everything add up to more than the
mix where there are groups. Each file is named after its track, numbered where
two share the name (`Bass.wav`, `Bass-2.wav`). Files of the same name in the
folder are asked about before they are replaced, and a render never writes over a sound the
multitrack plays. **Edit → Render in place...** renders the boxes held where
they are, muting them, and **Edit → Glue** makes them one box per track, as
they sound. What lands on the multitrack is one step of the history, its
files in the multitrack's folder.

**Freezing a track.** **Freeze** in a track's menu (or **Process → Freeze
track** for the tracks held, or those of the boxes held) renders the track after its
effects and plays it from that render: what it costs to play is one reader.
Its boxes, its effects and its curves stay as they were, and **Unfreeze**
plays them again. A track with effects, or of notes, is rendered up to the end
of the multitrack, so an echo that goes on past its last box is in the render.
The fader, the pan and the sends after the render still
work. A group's or a folder's **Freeze** freezes every track it holds that
plays something and is not frozen yet, its own effects and fader staying
live, and its **Unfreeze** unfreezes every frozen track it holds; the menu
offers each only where there is something to do. Over one of several tracks
held, it does it to all of them. A frozen track has a snowflake
before its name, its strip in the mixer says *Frozen*, and so does its chain in
the effects panel, which can still be changed: what is changed there, or in the
track's boxes and curves, is heard once the track is unfrozen.

**Processing a box offline.** The effects panel lists, for the box held,
the chain of its **processes** beside its effects. An effect inserted there
is rendered into the box's source: the box then reads the render, a second
past each edge kept for a later trim. The list stays: changing an effect in
the middle of it, removing one or reordering them renders the box again
from the source it read before the first, and emptying it reads that source
again. **Process → Clear processes** keeps what the box sounds like and
forgets the source under it.

## Time, takes and snapshots

The **Track** menu holds what belongs to a track as a whole and to the
multitrack's time. Each entry acts on the tracks of the boxes held, and
each is one entry of the history.

- **Timebase** says which axis a track's boxes are fixed on when the tempo
  changes, each box that says none of its own (Region → Timebase): in time,
  on the beats, or on the beats and stretched with them. The curves of a track
  fixed on the beats move with its boxes; the markers and the sections are the
  multitrack's and stay in time.
- **Automation** sets what a track's curves do while it plays. *Off* plays
  the strip's own values and leaves the curves as they are; *Read* plays the
  curves, and writes only into those armed by themselves (the **W** of a
  curve's row). In the other modes a hand on a control a curve moves (a header's
  fader or pan, a strip's fader or send, a control of an effect in the
  track's chain) writes into the curve while the transport rolls: *Touch*
  while it holds the control, the curve as it was once it lets go; *Latch*
  from the first touch until the transport stops, holding the last value;
  *Write* the same, from where it took the control; *Trim* while it holds
  it, into the port's trim curve, as an offset from the curve. Each pass is
  one entry of the history.
- **Record inputs...** asks which inputs of the device the track records,
  counted from 1.
- **Curves** act on the curves held by their rows' headers, or, with none,
  on those shown on the tracks held: *Enable/Disable curves*, *Arm
  curves* and *Remove curves* are a row's own. *Add trim curve* puts a second curve on the port of each
  curve, added to it (in decibels over a level), so a level is moved
  over existing automation without redrawing it; *Coalesce trims* folds
  it into the curve. *Curve region from selection* makes the selected
  span of the curves shown an object, drawn as a named band along the top
  of the curve's row over the span; *Copy curve regions to cursor*
  writes their points there, each copy independent; *Link* makes an edit of
  the points in one reach the others; *Dissolve* takes the regions away and
  keeps the points.
- **Take lanes**: *Play next take lane* has the track play its next
  lane, *Next alternate* (Alt+T) reads the box held of the comp from the
  next take that covers its span, whole or a part of a take, cycling through
  them, *Explode take lanes* makes each lane the track does not
  play a track of its own, *Collapse tracks into lanes* makes the held
  tracks, with every lane they hold, the lanes of the first of them from the
  top, and *Crop to comp* takes away the lanes
  it does not play. *Show/Hide take lanes* draws the lanes the held
  tracks do not play as rows under them (every track's, with none held);
  a track that holds such lanes has an `L` toggle in its header that does
  the same for it, and a link that shares its lanes shown shows them on
  every member. A lane's boxes are veiled: they are takes to choose from,
  not what plays. A drag over a lane promotes the span it sweeps into the
  comp, its ends caught by the lane's box edges, and a click on a box of a
  lane promotes the whole box. What the comp held there and no lane has is
  kept, in a lane of its own. Which lanes are shown is kept with the file.
- **Sections**: *Section from selection* names a span of the timeline;
  *Copy section to cursor* takes the section under the position
  cursor there with everything it covers, every track and curve, the
  take lanes a track does not play as well as the one it plays (each copied
  into its own lane, so the copy has its alternates to comp from), its
  markers, the time after it moved on; *Delete section* takes it out
  and closes the gap. *Play chain* is a switch: with it on, playing with
  nothing selected goes through the sections the chain lists, in its order,
  and the timeline stays as it is, the play cursor going from one section to
  the next. It starts at the position cursor where a section of the chain is
  under it, and at the first of the chain otherwise; it stops at the end of
  the last one, or starts over with **Loop** on. Recording and rendering are
  of the timeline. *Flatten chain* lays the sections the chain lists one
  after another from the start, as an edit.
- **Snapshots**: *Take snapshot* keeps the strips' values (faders, pans,
  widths, mutes, solos, the sends' levels, pans and mutes, the controls of
  the effects and of the instruments, and the master), *Recall last
  snapshot* puts them back. Where the signal goes is not one of them: a
  track's output, whether a send leaves before or after the fader and what a
  meter reads stay as they are now.
- **View → Arrange** shows a panel right of the tracks with four lists:
  the sections (*Copy to cursor*, *Delete*, *Add to chain* over the one
  chosen), the chain (*Play chain*, *Clear*, *Flatten*), the snapshots (*Take*, *Recall*,
  *Remove*) and the take lanes of the track of the box held, the one it
  plays marked (*Play* the lane chosen, *Promote* the selection's span of
  it into the comp, *Explode*, *Crop to comp*). Each button is the menu's
  verb over the row chosen.
- **View → Markers** shows the ruler's markers as a list, where a click goes
  to one and its name and time are edited
  ([The markers as a list](applications.md#the-markers-as-a-list)).
- **View → Tempo and Meter** shows the changes of the tempo and the meter and
  edits them, as their tags on the ruler do
  ([The tempo and the meter](applications.md#the-tempo-and-the-meter)).
  A tempo moves the boxes fixed on the beats, by their **Timebase**, and no
  other; a meter moves nothing. Boxes it brings one over another are
  crossfaded, unless overlaps are set to replace, and even then it cuts none
  of them. With **Automation follows edits** on, the curves under a box go
  with it.
- **Save as template...** writes the held track, its strip, effects,
  routing and curves, with nothing placed, to a file; **New track from
  template...** makes a track of one, finding the buses it names by their
  name or adding them.

## Recording

A track records what comes in at the inputs of the audio device. Track →
Record inputs... says which of them, counted from one; a track that names none
records the first ones, as many as it plays: one on a mono track. An input the
device does not have is said as the track is armed.

1. **Save the multitrack.** What is recorded goes in the `audio` folder beside
   its file, in a file per track named by the track and by the date and time
   (`Guitar-20270101-153012.wav`), so one that was never saved has nowhere to
   record into.
2. **Arm the tracks**: the **R** of their headers, or `Alt+A` for the tracks
   held. The device's input is open from the start; in a page the browser asks
   for the microphone with the first track armed. While nothing plays, an
   armed track's meter shows its input. Arming belongs to the window: it is no
   edit, and a file opened again has nothing armed.
3. **Record** (`Ctrl+R`, or the round tool of the transport row). The transport
   plays from the cursor, or goes on from a pause, and each armed track draws
   the span being written, with the notes as they are played and the sound a
   second at a time. **Preferences** makes that piece shorter or longer, from
   half a second to ten: longer pieces are less work with many tracks
   recording at once, and change nothing of what is recorded. A time range selected bounds the recording: it
   begins at the range's start and ends at its end. `Ctrl+R` again ends the recording and lets the transport play on; `Space`
   ends both. Pressed while the transport plays, `Ctrl+R` begins there. A track
   armed or let go of meanwhile is so for the next recording.

What was recorded lands as a box where it was played: what the device takes to
be heard and to be read is taken off, as the device states it, and the start of
the box may be dragged to the left to show what came in before. The recording
is one step of the history. The box takes a moment to land, and an undo pressed
meanwhile is refused. While it is being recorded an undo takes back what was
done since the recording began, and nothing before it. The file of a track
removed meanwhile stays in **Sources**.

A save, or a File entry that leaves the multitrack, ends the recording first:
the save waits for the box and holds it, and a close asks about it as about any
change not saved.

**A track that already holds boxes keeps them.** The recording goes to a take
lane of its own and the track plays it over its span, so the earlier take is
one promotion away ([Tracks](#tracks)). With the **loop** on, each pass is a
take lane and the last one played to its end is the one heard.

**Punch** (Transport → Punch in) keeps what falls in the
time selected and nothing outside it, so the transport may play from before
and on after it. While the time range it was made from is still selected, a
recording begins there: let the selection go (a click beside it)
to begin at the cursor. The same entry over the same selection, or with nothing
selected, takes the punch away. The punch is kept with the multitrack, and the
ruler shows it over its ticks, in the colour of what is being recorded, whatever
is selected: drag either end to move it, each drag one edit. A recording that
would begin past its end is refused.

The status bar says which tracks a recording is on as it begins, and again when
its boxes have landed. A hidden track that is armed is recorded too, and is
named there as hidden.

**Count in** counts a bar with the metronome's click before the multitrack
starts; **Pre-roll** plays a bar's length before the place the recording starts
at.
Both are switches of the transport row and of the Transport menu, and both
work with the metronome off.

**Hearing the input.** The **I** of a header goes through three states: off,
**auto**, which sounds the input while the track is armed and does not play
what it holds, and **on**, which always sounds it. In a page, a file opened
with an **I** on does not ask for the microphone by itself: the **I** is lit as
in auto until a press over it, or arming a track, asks for it. The input goes through the
track, its effects, its sends, its level and its pan, playing or stopped, and
is heard as loud as what is recorded of it will be. It is as late as the device
and the effects of its own track are, and no later for the effects of another:
an effect that takes time, a linear phase equalizer say, is best put on the
track being recorded once the take is made. **Use headphones**: a microphone that hears the
loudspeakers it is sounded on howls. With an interface or a mixer that already
sounds the microphone, leave it off.

Track → **Record safe** keeps a track from being armed, and lets go of one that
was; a padlock before its name says so. A folder, a track that
plays a bus and a frozen track cannot be armed either.

**A track of notes records a MIDI input** instead: what is played on it, as a
file in the `sequences` folder and a box of notes, which counts its bars as the
tracks do, by the tempo and the meters of the multitrack. It is a track with an
instrument, or one that holds boxes of notes and no other: Track → **Add notes
track** makes one with the server's own instrument, and another is set in
its chain ([Effects](#effects)). It takes every keyboard and controller
connected, those plugged in later included: Track → **MIDI input** lists them
and chooses one for the tracks held, or all of them again. The choice is kept
in the file, and an input that is not connected stays chosen and is said. On
the desktop the list has the application's own input ports too, which another
program plays into ([MIDI ports](applications.md#midi-ports)); in a page the
inputs are the browser's, which it asks for as the first of these tracks is
armed or monitored, or the list is opened. The **I** of its header sounds what is played
through the track's instrument and effects. Everything above holds for it: the
loop, the punch and the count.

**Notes can play out of a MIDI output** in place of an instrument, for a
synthesizer or another program to sound them. Track → **MIDI output** (in the
menu of the secondary button over the track too, with **MIDI input**) lists
the outputs: **Instrument**, which is how a track begins, the
application's output ports and every device connected. Region → **MIDI
output** says it for the boxes of notes held alone, on a track of notes or of
sound: **Same as Track** until one is chosen. A track armed or monitored sends
what is played on it to its output as it comes. Mute, solo and the loop hold
for these notes, and a stop lets go of the ones that sound; the level, the
pan, the effects and the meter are of the sound, which is not here. A render
or a bounce has nothing of them. The choice is kept in the file, and an output
that is not connected stays chosen and is said. **MIDI ports...**, under both
lists, makes and closes the application's own ports.

## Bringing files in

**File → Import → Audio file...** (`Ctrl+Shift+I`) and **MIDI file...** ask for
the files, then how to bring them in, and place them at the position cursor on
the selected track. For audio, **Files** is *Reference in place* or *Copy to
multitrack folder*, and **Placement** is *Tracks, at position cursor* or
*Sources only*; for a MIDI file, **MIDI tracks** is *One track per MIDI track* or
*Single box*, and **Tempo map** is the *Multitrack*'s own or the *File*'s.
**Reference in place** uses the file itself, which only a
WAV, a W64 or an RF64 can be: any other kind is decoded into the project's
`audio` folder. In a multitrack with no file yet, one of those three is placed
without asking, since there is no folder to copy it into, and any other kind is
refused: save the multitrack first to choose. The files chosen come in together
or not at all, and the reason names the one that could not be read. A sound file
brought in twice is one source. A sound file dropped on the tracks is placed
where it was let go; one dropped on the list of sources is added to the sources
only, on no track. Rows of the list dragged onto the tracks place their whole
files there.

## Keys

| Key | What it does |
|---|---|
| `Space` | play or stop |
| `L`, `Shift+L` | loop on or off, stop at end on or off |
| `K` | the metronome on or off |
| `Ctrl+R` | record, or end the recording |
| `Alt+A` | arm the held tracks, or let them go |
| `Home`, `End` | go to start, go to end |
| `Left`, `Right` | move the cursor, faster while held; sample by sample zoomed in |
| `Shift+Left`, `Shift+Right` | select time from the cursor, or move the edge of the time selected |
| `R` | zoom to fit: the time from the start to the end of the last box, and the tracks as tall as the window shares out |
| `E`, `J`, `Q` | split, join, quantize |
| `Alt+Left`, `Alt+Right` | nudge the boxes earlier, later |
| `Alt+Shift+Left`, `Alt+Shift+Right` | slip what the boxes play earlier, later |
| `Ctrl+D` | duplicate the boxes |
| `M` | mute or unmute the boxes |
| `Ctrl+G`, `Ctrl+Shift+G` | group, ungroup the boxes |
| `G` | snap to grid on or off |
| `W`, `S` | boxes of samples as waveform, as spectrogram |
| `Alt+E` | the effects panel |
| `Alt+M`, `Alt+R` | the mixer, the routing grid |
| `Alt+L` | quick link the held tracks |
| `Ctrl+Shift+I` | import audio files |
| `Ctrl+X`, `Ctrl+C`, `Ctrl+V`, `Delete` | cut, copy, paste, delete |
| `Ctrl+A` | select every box |
| `Ctrl+Z`, `Ctrl+Shift+Z` | undo, redo |
| `F1` | the key sheet |


## From a script

Everything this chapter shows a hand doing, a script does too:
[The multitrack from a script](multitrack-script.md).
