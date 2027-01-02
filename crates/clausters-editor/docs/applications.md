# What every application shares

The editor opens four applications: the [audio editor](audio.md), the
[multitrack](multitrack.md), the [notes editor](notes.md) and the
[score editor](score.md). A curve has an editor too, which is a view and not an
application ([Curves](curves.md)). They are drawn by the same GUI host as the
editor, so they behave alike, and what this chapter says holds for all of them.

## Opening one

- The buttons at the end of the editor's bar open a new multitrack, score,
  notes or audio editor, with no file.
- A file double clicked in the [project's tree](projects.md#the-projects-tree)
  opens in the application that reads it.
- A script opens one over what it holds, as [Applications from a script](applications-script.md)
  below says.

Each application opens on a page of its own in the editor's window, with its
menu in the editor's bar while that page is shown. The strip of pages switches
between them and the code.

## Menus, keys and tools

The menus come in the same order everywhere: File, Edit, View, Transport, then
the application's own (Process, Track, Notation, Measures...), and Help where
there is one.

A menu entry, its key and its toolbar button are the same command: they do the
same thing, and when the command cannot be done now, the entry is disabled, the
button does not light, and the key says why on the status line at the foot of
the window. **F1** (Help → Keyboard shortcuts) shows a sheet of every key the
window answers.

The keys are a table you can change, in the `[gui.keys]` section of the
configuration (see the server book's
[configuration](https://clausters.readthedocs.io/en/latest/configuration.html)).

The status line says the last thing done, by the name its menu gives it, or in
a few words for what you did with the pointer; an undo and a redo name what they
took back or did again. A refusal is written there in
red with its reason, until the next edit. A line longer than the window is read
whole by resting the pointer on it, or by clicking it, which lists the ones
before it too.

The status line also says what is under the pointer, in every application:
the time and the value (or the frequency, over a spectrogram) in the audio
editor, a note's pitch, velocity and channel in the notes editor, the value
of a curve in the multitrack, and in the score editor what the element is --
a note's pitch, its value and its measure. Over a button, a switch or a
fader it says what the control is and what it holds.

In the code editor there is one status line, at the foot of the editor's
window, and it speaks for the pane you are working in: the session's state
stays at its left end whatever pane that is, and beside it is what that
pane says of itself and the last thing done in it. Clicking the last thing
done lists the ones before it, over the status line. Right-clicking the
status line lists what it can show, each with a check; what you uncheck is
hidden in every application and stays hidden the next time.

The look, light or dark, is the same in every application and chosen from
any of them: View → Theme (Light, Dark, or the system's), at the end of
the View menu, or the button at the left end of the status line, which
switches between light and dark. It is kept for the next time, and it can
be chosen with no file open.

**Your own themes are listed under them.** A theme is a file of colors and
sizes in the `themes` folder beside your configuration
(`~/.config/clausters/themes/` on Linux), and Theme lists every one there by
its name: one you choose is in force in every window, and *No Theme* goes back
to the look alone. *This Application Only* lists them again for the application
you are in, so the multitrack can be in one theme and the rest in another; *As
Every Window* takes it back. Both choices are kept. What a file holds is in the
[widget protocol](https://clausters.readthedocs.io/en/latest/gui-protocol.html#a-theme-is-a-file).

What each says of itself there: the audio editor, the sample rate, bit depth
and format of the file shown; the multitrack, the sample rate it works at and
the bit depth of the files it writes; a file of code, the line and column of
the caret. At the right end, the server: its sample rate, how much of its time
it is using and how many synths it runs. Clicking it lists every figure the
server gives -- its synths, groups, UGens and defs, its average and peak
load, the blocks it finished late, its rates and the samples a disk stream
missed -- which keep up to date while the list is open.

## Panels

What stands beside an application's work is a **panel**: the audio editor's
file list, its spectrogram settings, its processes and its gain curve; the
notes editor's inspector and display settings; the score editor's palettes;
the multitrack's sources, inspector, effects and arrange, and its mixer,
routing and links; the [markers](#the-markers-as-a-list) of all but the
score editor; the [tempo and the meter](#the-tempo-and-the-meter) of the
multitrack and the roll; and the [history](#the-history-as-a-list) of every one. An application's panels are arranged inside its page as
the editor's own panels are in [its window](editor.md#the-window), and each
has the same bar along its top:

- the **handle** at its start, which drags the panel to another side of the
  work, or onto another panel's bar to join its tabs; the places it can go
  are shown while dragging, and the line between two panels is dragged to
  resize them;
- its **title**, or the **tabs** of the panels gathered in it, one shown at a
  time;
- its **fold**, which leaves the panel as its bar alone, and a press again
  opens it;
- its **menu** (its tabs, Split Right and Split Down, Close Other Tabs and
  Close) and its **close** mark.

A closed panel is hidden, not lost: shown again, from the View menu or by a
script, it comes back where it stood. The View entry of a panel behind
another's tab, or its key, brings it to the front, and hides it from there. A
column of panels shares its height
among the ones open in it. The work itself is no panel: it has no bar, and
it neither folds nor closes.

In a [project](projects.md), where the panels stand is kept with it: the
next window of the same application opens with each panel where you left
it, among the same tabs and folded or not, as soon as it is shown. Another
project keeps its own.

The multitrack's mixer, routing and links are a **band**, tabs of one panel
along the foot of the tracks. A band stands over the work rather than beside
it: the tracks keep their size under it, it is as tall as what its tab shows
(never taller than the tracks), and a drag of its top edge makes it shorter
or taller. A press on the tracks leaves it shown; its close mark, its View
entry or a script hides it. A band's panels go only among the band's tabs,
and the panels beside the work never into a band.

A script shows, hides or switches a panel by its name, the same in every
application ([Applications from a script](applications-script.md)).

## The transport

Every application plays on a transport of its own: playing one window moves
nothing in another. The toolbar has the same five buttons in each, and the
Transport menu the same entries:

| Button or key | What it does |
|---|---|
| Go to start (`Home`) | puts the position cursor at the start, and the view goes there with it ([Preferences](#preferences)) |
| Play/Pause; `Space` plays or stops | plays what is selected, from its start to its end, and with nothing selected from the position cursor; a pause stays where it is, and play goes on from there |
| Stop | stops, and goes back to the position cursor |
| Go to end (`End`) | puts the position cursor at the end, and the view goes there with it |
| Loop (`L`) | repeats the selection, or everything when nothing is selected |

There are two cursors. The **position cursor** is where you put it: a click,
the start of a selection, where an edit landed. The **play cursor** moves while
it plays, and stands on the position cursor otherwise. Moving the position
cursor while it plays moves the music there.

The multitrack, the roll and the score also have **Stop at end** (`Shift+L`):
on, a pass stops where the last region, note or bar ends; off, it rolls on
past them. The score starts with it on, the multitrack and the roll with it
off. A sound file always ends with its last sample, so the audio editor does
not have it.

The same three have the **Metronome** (`K`): a click on every beat while it
plays, a higher one where a bar starts, at the tempo and in the meter of the
document. It is heard on the device only: it moves no meter and is in no
render.

A pass that reaches its end stops by itself, and the window stops too: going
to the start afterwards moves the cursor and plays nothing.

`Ctrl+.` in the code editor stops everything the engine plays, the
applications included. They recover at once: the next play sounds.

The applications play on one engine, which runs a multitrack's tracks side
by side on several cores when one is not enough. It wakes the others only
while what plays needs them, so a light multitrack costs the CPU of one
core. `clausters-editor --workers <n>` names how many it may use, `0` for
none; by default half the machine's threads, at most four.

## The time ruler

The multitrack, the roll and the audio editor have a time ruler along their
time axis. **View → Ruler** chooses what it counts: bars and beats, minutes and
seconds, samples, or **timecode** — hours, minutes, seconds and frames,
`HH:MM:SS:FF`, at the frame rate its **Timecode** submenu names (23.976, 24,
25, 29.97, 30, 50, 59.94 or 60 frames a second, and 29.97 and 59.94 drop
frame, written `HH:MM:SS;FF`). Bars and beats is the default of the
multitrack and the roll; the audio editor counts seconds, and has no bars
since a sound file has no tempo. A script writes and reads a timecode with
`clausters.timecode` and `clausters.timecode_secs` (`timecode` and
`timecodeSecs` on the web), the same rule the ruler counts by.

A click on the ruler places the position cursor where it falls, whether the snap
is on or not, and `Shift` with a drag on it
selects a time range; both are also typed, on the toolbar ([The clock and the
selection's figures](#the-clock-and-the-selections-figures)). A click anywhere else lets go of the range.

**Following the cursor.** **View → Follow** chooses what the views do while
the transport plays: **Off** leaves them where they were, and the
cursor walks off their edge; **By page** turns a page when the cursor
reaches the right edge, the cursor at the start of the new page; and
**Continuous** keeps the cursor still at the middle while the lanes, the
ruler and the take move under it. Zooming while they play keeps them
following, with the play cursor where it stands on screen; pressing and
dragging on the views holds them while the button is down, and they follow
again when it comes up. Nothing else stops them: the mode ticked in the menu
is what they do. Each window follows
its own way, and none is the default but **Off**.

**The ruler's menu.** The secondary button over the ruler opens what is
under it: over a marker, **Edit Marker...** (its card, as a double click
opens it), **Remove Marker** and **Move Cursor to Marker**; over a
section, **Edit Section...**, **Select Section** and **Move Cursor to
Start**, then the multitrack's verbs over that section; anywhere else,
**Add Marker Here** and **Move Cursor Here**. Every one of them ends
with the units of View → Ruler, the Timecode submenu, Follow and Zoom to Fit.

### The markers as a list

**View → Markers**, in the multitrack, the roll and the audio editor, shows a
panel with every marker of the ruler in the order of their times: its number on
its color, its name and its [time](#times).

| In the list | Does |
|---|---|
| Click on a marker, or the up and down arrows | puts the cursor at it and brings it into view |
| `Ctrl`+click, `Shift`+click | chooses one more, or all up to it, and leaves the cursor |
| Double click on a name or a time | edits it there. `Enter` keeps it, `Escape` leaves it as it was. `F2` edits the name |
| Double click on a number | opens the marker's card, where its color is |
| `Delete` | removes the ones chosen, in one step of the history |
| Secondary button | the marker's menu, as over its tag on the ruler |

The other keys are a list's: `Home` and `End` go to the first marker and the
last, and `Space` still plays.

A time typed moves the marker there, and the list puts it in its new place. A
click elsewhere keeps what was typed too, and then does what a click there
does, unless the time typed moves the rows under it.
Markers are added on the ruler.

### The tempo and the meter

**View → Tempo and Meter**, in the multitrack and the roll, shows a panel with
the changes of the tempo and of the meter in the order they come, each with the
bar and the beat it stands at. What the window counts by before the first
change of each is dimmed: 60 beats a minute and 4/4 where nothing says
otherwise.

| In the panel | Does |
|---|---|
| Click on a change | puts it in the fields under the list |
| **Tempo** | a tempo change at the position cursor, at the tempo there |
| **Meter** | a meter change at the start of the cursor's bar, with the meter there |
| **Remove** | takes the change chosen away: the one before it goes on |
| **Position** | the [time](#times) of the change chosen, which moves it. The first one stays where the timeline starts, and a place where another change of its kind stands is refused |
| **Tempo (BPM)** | its tempo, any figure: `123.45` is kept as typed, and the arrows step by a tenth |
| **Ramp to next tempo** | goes gradually to the next change rather than holding up to it; dimmed on the last tempo |
| **Beats per bar**, **Beat value** | its meter: 7 and 8 are 7/8 |

Changing the fields of a dimmed row writes the first change, at the start. A beat
is always a quarter, whatever the meter, so a bar of 7/8 is three and a half.

**The ruler shows the same changes** in a lane of their own, each a tag where it
stands: `120`, `3/4`. What the window counts by with nothing stated is there
too, dimmed. A tempo that ramps to the next has a wedge after its figure, tall on
the side where it is faster, and the bar lines spread or crowd up to the next
tag.

| On the ruler | Does |
|---|---|
| Click on a tag | goes to the change and chooses it in the panel |
| Double click | opens the panel on it |
| Drag | moves it: a tempo to the nearest line of the grid, or anywhere with **Snap to grid** off, and a meter to the nearest bar. The first one stays |
| Secondary button | edits it, removes it, or puts the cursor there |

**To ramp from one tempo to another**, write both: the first where the ramp
starts, the second where it ends. Choose the first, by its row or its tag, and
turn on **Ramp to next tempo**. The tempo goes from the first figure to the
second over the time between them, and holds the second from there on. To hold
the first for a while before it moves, write it again where the ramp is to start.

A tempo stands on its beat and a meter on its bar: a meter written over earlier
bars leaves the later changes on the bars they start. Each change is one step of
the history. The position cursor stays on its beat when the tempo changes.

### Times

A time in a field (a marker's in its card, a box's or a note's in the
inspector, a render's tail) is written and typed in the unit the window's ruler
counts in, and follows it when the unit changes:

| The ruler counts | A place | A length |
|---|---|---|
| Bars and beats | `3:2.500`: bar 3, halfway through beat 2 | `1:0.500`: a bar and half a beat |
| Minutes and seconds | `1:02.500` | `1:02.500` |
| Samples | `204000` | `204000` |
| Timecode | `00:01:02:12` | `00:01:02:12` |

A place is counted from bar 1, beat 1, and a length from zero. Where the tempo
changes, a length's bars and beats are the ones it covers where it lies: a fade
in from the start of its box, a fade out up to its end.

- **The whole time**: `Tab` to the field, or `Ctrl+A` with a part marked, and
  type it, in full (`3:2.5`) or only
  its first part (`3`, the start of bar 3); in minutes and seconds, `62.5` is
  `1:02.500`. `Enter`, or a click elsewhere, sets it, and in a card `Enter` is
  also its `OK`. What is not a time, or falls before the start, sets nothing.
- **One part of it**: a click on a part (the bar, the beat, its thousandths; the
  minutes, the seconds) marks it, and what is typed replaces that part alone.
  `:`, `.`, `←` and `→` go on to the next, `Home` and `End` to the first and the
  last; the time is set at the end, by `Enter` or a click elsewhere. `Delete`
  empties the marked part. `Escape` gives up what is typed, in every part, then
  the mark.
- **Turning a part**: `↑` and `↓` and the field's arrows move the marked part by
  one, `Shift` by ten; a drag up or down from a part turns it, faster with
  `Shift` and finer with `Alt`; and the wheel turns the part under the pointer.
  A bar turned keeps its beat.

`Ctrl+C` copies the time as it is shown and `Ctrl+V` reads one.

### The clock and the selection's figures

The toolbar of the multitrack, the roll and the audio editor shows the
window's times, in the unit its ruler counts:

- **The clock**, large, after the transport's buttons: where the play cursor
  is, running while it plays. In the multitrack the **tempo** and the **meter**
  at the play cursor are beside it.
- **Start**, **End** and **Length**, at the right end: the time selected. With
  nothing selected, the first two are at the position cursor and the length is
  zero. In a narrow window these are the first the toolbar leaves out.

Each is a [time](#times), so it is typed over, turned with the wheel or
dragged, and moves what it reads:

| A time set in | Moves |
|---|---|
| the clock | the position cursor, and what plays goes on from there |
| the start or the end | that edge. Past the other one, both go: to select from 7 to 8 seconds, type the start and then the end, wherever the selection was |
| the length | the end. With nothing selected, it selects from the position cursor; zero lets the selection go |

A time in the clock is a click on the ruler: it lets go of the time selected. A
sound file's selection stops at the end of the file, a place before the start is
no time and sets nothing, and a place out of sight is brought into view.

A number is worked the same way: a click selects it, and what is typed takes its
place, or `Delete` empties it. Once a time or a number is set with `Enter`, out of
a dialog, the keys are the window's again: the tools' (`1`, `2`), `Space`, `Home`,
and `Delete`, copy, cut and paste, which act on what is selected there.

### Several things at once

An inspector over several boxes or notes has one field for each value. Where all
of them have the same one, the field shows it. Where they differ, **Relative**
at the top of the panel says what the field does:

| Relative | The field shows | What is set there |
|---|---|---|
| On, as it starts | `+0`, how far they are moved | moves all of them by the same: notes at 60, 64 and 67 with `+1` are at 61, 65 and 68 |
| Off | `--`, no value | is every one's: with `62`, all three are at 62 |

- **A change is typed as an amount**, `5` or `+5` up and `-5` down, or stepped
  and dragged as any value. It counts from where they were when they were
  selected, so `0` puts them back. A time is moved by a length: `+1:0.000` is a
  bar later.
- **They stop together.** Velocities of 40, 90 and 120 moved by `+20` end at 47,
  97 and 127, and the field shows `+7`: what is between them stays.
- An undo, or an edit made elsewhere, starts the count at `+0` again.

Boxes keep the seconds between them and notes the beats, where the tempo changes
along the way. A switch or a list over several (a mute, a color) says *varies* in
its label instead, and what is chosen there is every one's.

### Zoom

`R` (View → Zoom to fit) shows everything, and `Shift+R` (View →
Zoom to selection) the time selected. The wheel over the view zooms the
time around the pointer, and `Shift` with a drag pans it.

Both axes zoom by steps too, from the View menu, the last four buttons of the
toolbar and the keys:

| | In | Out |
|---|---|---|
| the time | `Ctrl++` | `Ctrl+-` |
| down the view | `Alt++` | `Alt+-` |

A step in time stays on the position cursor where it is in view, and on the
middle of the view otherwise. Down the view, the multitrack's tracks grow and
shrink together, the selected one, or the selected box's, staying where it is
on the screen; a sound's amplitude is enlarged around its zero, a spectrogram
shows fewer frequencies and the roll fewer pitches. Every view of the window
takes the step.

**A bar on the right edge** says that a view holds more than it shows from top
to bottom: the multitrack's tracks, a sound's channels, the roll's pitches.
Drag it, press beside it to bring it there, or turn the wheel over it. With
everything in view there is no bar.

**The overview**, the strip over the views of the multitrack, the roll and the
audio editor, shows everything there is from the start to the end, in small: a
sound's outline, the multitrack's boxes with a row for each track, the roll's
notes. The rectangle on it is the part the views show, and it is held:

- drag its middle to scroll, and either edge to zoom, the other edge staying
  where it is;
- press anywhere else on the strip to go there, and keep dragging to go on;
- turn the wheel over it to zoom on what is under the pointer, as over the
  view, and with `Shift` to scroll. Near either end of the strip the view stays
  against that end.

None of it moves a cursor or changes the document. **View → Overview** shows
the strip and hides it. The audio editor opens with it, the multitrack and the
roll without it, and **Preferences** says so for each.

**The menu over what a view holds.** The secondary button opens what can be
done to what is under it, held as a click holds it:

- over a take, the Edit verbs over the selection and the Process menu;
- over a roll's note, or its bar in the velocity lane, the roll's Edit verbs,
  its curves and its notation; over a curve's lane, or a curve drawn in a
  note, the removal of the point under it and the curves that can be added;
- over a page, what [the score editor](score.md#selecting-and-moving) lists for a note, a
  mark, a measure or the paper;
- over a multitrack, what [its own page](multitrack.md) lists for a box, a
  track, a take lane, a curve or a time range.

**The grid's lines** run down the multitrack's tracks and the roll, behind the
boxes and the notes: one where each bar starts, as the ruler numbers them, and a
fainter one at each step of the grid in force (**View → Grid**). They follow the
tempo and the meter, and there are fewer of them the farther out the view is. A
box or a note moved with **Snap to grid** on lands on a step of the grid even
where its line is left out. **View → Grid lines** hides them and shows them, and
**Preferences** says how a window opens.

## Undo and redo

Each document has its own history: `Ctrl+Z` undoes, `Ctrl+Shift+Z` or `Ctrl+Y`
redoes. Two windows over the same document (a roll and a score over one
sequence, a box of notes and its roll) share its history: an undo in either
takes back the last edit, whichever window made it.

What changes the document is in the history: a cut, a paste, a note moved, a
point of a curve. What changes only the view is not: the zoom, the scroll, a
panel shown, the overview, the grid's lines, the selection, the ruler's unit, how the views
follow the cursor, the snap switch. Two things of a multitrack's picture are
its own, since they are part of opening it again as it was left: which tracks
are hidden and which curves are shown, so changing them is an edit. While a text
field has the keyboard, `Ctrl+Z` undoes the typing in the field and not the
document.

### The history as a list

**View → History**, in every application, shows the history as a panel: what
was done, oldest first, under **Start**, the state before the first of them.
The state the document is in is the row selected; what was undone stands after
it, greyed, until a new edit takes its place. The row the file was last saved
at says so.

**Click a row to go to its state**, however far back or ahead: the document
goes there in one step. The up and down arrows go one row at a time. As in
every list of a panel, the letters, `Home` and `End` stay the window's.

Two windows that share a history show the same list. Where it holds changes to
several documents (a multitrack and the notes of its boxes), a column says
which one each changed, and going to a row takes every one of them there. In
the audio editor the list is of the file in focus. It keeps the last 256
changes: with more, **Start** is the state before the oldest one kept.

## The clipboard

`Ctrl+C`, `Ctrl+X` and `Ctrl+V` copy, cut and paste what is selected: samples
in the audio editor, boxes in the multitrack, notes in the roll and in the
score. A paste lands at the position cursor, or in a score where the notes are
[written](score.md#copying-and-pasting), and is taken only where what was
copied fits: samples in a take, notes in a roll or a score.

## Asking before work is lost

Every application's window asks before a close loses unsaved work, however it
is closed: its page's close mark, File → Close, or the code editor's Quit, which
asks once for everything. A window over what a script holds hands its changes
back to the script instead. [Files](files.md) says what else asks first.

## After a crash

The code editor keeps a copy of what is not saved, its own files and the
applications' documents, a few seconds after each change. If it ends without
closing (a crash, a power cut, a page reloaded), the next one opens them again as
they were, marked as not saved, and says so on the status line and in the post
window. Save them, or close them to let them go.

- The history starts again: an undo does not go back past the crash.
- A recording that was under way is not brought back.
- A document whose file was changed since by another program opens with no file,
  so its first Save asks where.
- One that makes the editor crash as it opens is tried twice and then left where
  it is, in the folder the log names.

## Long work

A long process (a reverse, an applied gain curve) shows a progress panel over
the window. Its **Cancel** button, or `Escape`, stops it: the edit does not
happen and nothing it wrote is left. Closing the window stops it as well, and
asks only about edits already made. A save stopped by a close leaves the file as
it was, and one that ends while the window asks closes it.

## Preferences

File → Preferences... (`Ctrl+,`) chooses how each application starts. The
window lists its sections at the side and shows the one chosen beside them;
what changes there is in force at once, and each section has **Restore
defaults**. Preferences are each application's own: the window opened from
an audio editor shows the audio editor's, the one opened from a roll the
notes editor's, and so on. The code editor's own File → Preferences... is
the same window over the editor's settings.

A preference is **in force as it is chosen**: every window of the
application open then changes as its View menu would change it, and every
window opened after starts with it. A window's own View menu or toolbar
changes that window alone, until the preference is chosen again; a document
that keeps a setting of its own opens with it; and a script that asks for
something as it opens a window gets it.

| Application | Sections and what they hold |
|---|---|
| Audio editor | *Playback*: the space bar, following the playing cursor, scrolling to the position cursor. *Display*: the view a file opens in (waveform, spectrogram or both), the RMS level inside the waveform, the time ruler's unit, the overview. *Spectrogram*: every setting of the spectrogram's panel |
| Multitrack | *Playback*: the space bar, following the playing cursor, scrolling to the position cursor, stopping at the end of the contents, exclusive solo. *Editing*: the grid, snapping to it, a relative grid, how long a new multitrack's automatic fades are. *Display*: the view of the audio boxes, the time ruler's unit, the overview, the grid's lines |
| Notes editor | *Playback*: the space bar, following the playing cursor, scrolling to the position cursor, stopping at the end of the contents. *Editing*: the grid, snapping to it. *Display*: the time ruler's unit, the overview, the grid's lines and every setting of the display panel |
| Score editor | *Playback*: the space bar, scrolling to the position cursor, stopping at the end of the contents. *Display*: pages or a continuous system |
| Multitrack, notes and score editors | *MIDI*: the [ports of the applications](#midi-ports), on the desktop |
| Every application | *Audio engine*: the [engine they all play on](#the-audio-engine) |

**The space bar** plays or stops (the default), or plays or pauses. In every
window of its application the menus, the tools'
tips and the key sheet (`F1`) show the space beside the verb it performs. A
key bound to `play` in `[gui.keys]` stands over it.

**Scroll to position cursor** (on by default) says whether the view goes
to the position cursor where something other than a click on the view puts it
out of sight: Go to start and Go to end, their keys, a time typed in the
clock, a marker chosen in the list, a script's `locate`. The view keeps its
zoom, and does not move where the cursor is already seen. A click never moves
the view. It is apart from following the playing cursor, which moves the view
only while it plays.

### The audio engine

Every application plays on one engine, apart from any server a script boots.
The *Audio engine* section is the same in all of them and says what it runs with:

| Preference | What it is |
|---|---|
| Output, Input | the device everything is heard on and the one a track records from, by name, or the machine's default |
| Sample rate | a rate in Hz, or the device's own |
| Period | how many frames are computed at a time, or the device's own. A shorter one is heard sooner and may crackle |
| Outputs | how many channels are played; 0 is the device's own |
| Threads | how many threads compute the tracks beside the device's own; -1 is as many as suit the machine |
| Buffers | how many buffers the engine has: a track and an open file take one for each of their channels |
| Nodes | how many effects, instruments and groups may play at once |

The buffers and the nodes are taken the next time the program starts. Any other
change **boots the engine again**, which is over in a moment. What was
playing is paused, and every open window goes on from where it was: its
takes, its tracks and their effects, its position, its loop. Nothing edited
is lost and there is nothing to undo. What the device does not take is
refused, and so is any change while something records: the engine goes on as
it was, and the section says why.

The right end of the status bar says how that engine is: its sample rate, how
much of its time the sound takes and how many synths play. A click on it opens
the rest of its figures.

When the applications start, a device that is not there or a rate it no
longer has gives way to the machine's own, so they are heard all the same.

When the device goes away while they are open (an interface unplugged), the
engine goes on over the same one if it is back, or the machine's default, and
every window says which. What was playing is paused, and a recording ends there
with what came in kept on its track. With no device left the windows say *no
audio device*; open the preferences once there is one, and the engine takes it.
When a take finds no buffer free its window says *out of buffers*: close what is
not needed, or choose more here.

In a page the devices are the browser's: it names them once the page was
given the microphone, some browsers play on the system's output only, and
everything is computed on one thread.

### MIDI ports

The applications share one MIDI client, `clausters-gui`, apart from the ports
of a server a script boots. It has two kinds of port:

- **Fixed ports**, inputs and outputs, for other programs to be wired to. The
  *MIDI* section makes, names and closes them, and is the same in the three
  applications that use MIDI: a number says how many there are, and each has
  its name and a **Close port** button. They are open from the start, one
  input, `MIDI In 1`, and one output, `MIDI Out 1`, until they are closed
  there, whatever windows are open. A new name keeps the port, and the wires
  made to it; closing it cuts them.
- **A port for each device connected**, an input, an output or both by what it
  has, under the device's name and for as long as it is plugged in. Nothing
  has to be wired.

A track, a box, a roll or a score chooses among them in its **MIDI input** and
**MIDI output** menus, where **MIDI ports...** opens this section. In a page
there are only the browser's devices, and no section: a page can make no port.
The browser asks for its permission, once for all of them, the first time
something looks for them: one of the two lists opened, a track or a roll armed
or monitored, something played out of an output. The list says it is waiting,
and names the devices as soon as they are given; one plugged in later comes in
by itself. After a refusal it says so, and opening it again asks again. A
browser that keeps a refusal answers for itself then: the permission is given
back in its own settings for the site.

A panel of settings (the spectrogram's, the roll's display) ends with **Use
as default**, which makes what it shows the preferences new windows start
with.

The host keeps the preferences in `preferences.json` beside the user
configuration (in a page, in the page's storage), only what was chosen. A
file with a mistake in it is not written over: the applications start as
they would with no file, and the choices made meanwhile last until the
program ends. A script reads and chooses them through the host
([Applications from a script](applications-script.md)).

## From a script

What a script does with every application, and how it opens one:
[Applications from a script](applications-script.md).
