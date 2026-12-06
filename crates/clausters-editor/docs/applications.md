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
- A script opens one over what it holds, as [From a script](#from-a-script)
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

The status line also says what is under the pointer: a note's pitch, a
sample's value, what a box is.

## The transport

Every application plays on a transport of its own: playing one window moves
nothing in another. The toolbar has the same five buttons in each, and the
Transport menu the same entries:

| Button or key | What it does |
|---|---|
| Go to start (`Home`) | puts the position cursor at the start |
| Play or pause; `Space` plays or stops | plays from the position cursor; a pause stays where it is, and play goes on from there |
| Stop | stops, and goes back to the position cursor |
| Go to end (`End`) | puts the position cursor at the end |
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

A pass that reaches its end stops by itself, and the window stops too: going
to the start afterwards moves the cursor and plays nothing.

`Ctrl+.` in the code editor stops everything the engine plays, the
applications included. They recover at once: the next play sounds.

## The time ruler

The multitrack, the roll and the audio editor have a time ruler along their
time axis. **View → Ruler** chooses what it counts: bars and beats, minutes and
seconds, or samples. Bars and beats is the default of the multitrack and the
roll; the audio editor counts seconds, and has no bars since a sound file has
no tempo.

A click on the ruler places the position cursor, and `Alt` with a drag on it
selects a time range. A click anywhere else lets go of the range.

**Zoom.** `R` (View → Zoom to fit) shows everything. The wheel over the view
zooms the time around the pointer, and `Shift` with a drag pans it.

## Undo and redo

Each document has its own history: `Ctrl+Z` undoes, `Ctrl+Shift+Z` or `Ctrl+Y`
redoes. Two windows over the same document (a roll and a score over one
sequence, a box of notes and its roll) share its history: an undo in either
takes back the last edit, whichever window made it.

What changes the document is in the history: a cut, a paste, a note moved, a
point of a curve. What changes only the view is not: the zoom, the scroll, a
panel shown, the selection, the ruler's unit, the snap switch. While a text
field has the keyboard, `Ctrl+Z` undoes the typing in the field and not the
document.

## The clipboard

`Ctrl+C`, `Ctrl+X` and `Ctrl+V` copy, cut and paste what is selected: samples
in the audio editor, boxes in the multitrack, notes in the roll. A paste lands
at the position cursor, and is offered only where what was copied fits: as
many channels for samples, for instance.

## Asking before work is lost

Every application's window asks before a close loses unsaved work, however it
is closed: its page's close mark, File → Close, or the code editor's Quit, which
asks once for everything. [Files](files.md) says what else asks first.

## Long work

A long process (a reverse, an applied gain curve) shows a progress panel over
the window. Its **Cancel** button, or `Escape`, stops it: the edit does not
happen and nothing it wrote is left.

## From a script

Everything a hand does in an application, a script does too. Each application
is a set of verbs, and a menu entry, a key and a button are only ways to ask
for one; the script asks for the same verbs, and what it does goes into the
same history, drawn in the same window and undone with the same `Ctrl+Z`.

The examples are given in both languages: Python for the editor on the
desktop, JavaScript for the editor in a page. In the editor's session no host
needs to be named: the applications open in the editor's own window.

### Opening

`open_app` (`openApp` in JavaScript) opens the application over what it edits,
with its menus, toolbar and status line, on a page of its own. What it opens
depends on what it is given:

| Given | Opens |
|---|---|
| a `SoundFile` | the audio editor |
| a saved multitrack (`MultitrackFile`) or a `Multitrack` | the multitrack |
| an `EventSequence` | the notes editor |
| a symbolic `Score` | the score editor |
| nothing, with the application's name | that application, with no file |

```python
from clausters import SoundFile, open_app

editor = open_app(SoundFile.open("take.wav"))
empty = open_app(app="multitrack")
```

```javascript
import { SoundFile, openApp } from "clausters";

const editor = await openApp(await SoundFile.open("take.wav"));
const empty = await openApp(null, { app: "multitrack" });
```

`edit` opens the same editor without its menus and toolbar: the view alone, as
a panel beside the code. It answers the same object. A curve only opens this
way.

### The handler

What `open_app` and `edit` answer is the application's **handler**:
`AudioEditor`, `MultitrackEditor`, `NotesEditor` or `ScoreEditor`. They share
these members, spelled in JavaScript in camelCase and awaited:

| Member | What it does |
|---|---|
| `verb(name)` | performs any verb of the window by its name, as its key or its menu entry would |
| `undo()`, `redo()` | walk the document's history |
| `cut()`, `copy()`, `paste()`, `delete()`, `select_all()` | the Edit menu |
| `view_all()`, `to_start()`, `to_end()`, `loop()` | the View and Transport menus |
| `new_file()`, `open_file(path)`, `close_file()`, `save(path)` | the File menu |
| `read()` | a copy of what the window holds now, with its version |
| `on_change` | a function called after each change, whoever made it |
| `release()` | lets go of the window and leaves it open |
| `close()` | closes the window without asking |
| `wait()` | waits until the window is closed |

```python
editor.verb("view_all")     # the R key
editor.select_all()
editor.copy()
editor.on_change = lambda: print("changed:", editor.version)
```

```javascript
await editor.verb("view_all");     // the R key
await editor.selectAll();
await editor.copy();
editor.onChange = async () => console.log("changed:", await editor.version());
```

**A verb the window cannot do now is refused**, as its key would be, and the
status line says why. Each verb's name, its default key and the member of each
client that asks for it are listed in the repository's
[verb table](https://github.com/smrg-lm/clausters/blob/main/docs/verbs.md); each
application's chapter lists its own.

### What the script holds is what the window edits

The script and the window work on one structure. While the window is open, a
change the script makes through its objects is an edit of the window's, drawn
there and undone with `Ctrl+Z`, and an edit made by hand is read by the
script at once. A run of changes becomes one step of the history:

```python
with multitrack.history("tidy"):
    for track in multitrack.tracks:
        track.muted = False
```

```javascript
multitrack.history.entry("tidy", () => {
  for (const track of multitrack.tracks) track.muted = false;
});
```

When the window closes, the structure holds what the window left it as.

### Windows nobody holds

A window opened from the bar or the tree belongs to the host, not to a script.
`app_windows()` (`appWindows()`) lists every application's window, and
`open_app(window=...)` takes one that no script holds, answering its handler.
`release()` does the opposite: the window stays open as the host's, and asks
before a close loses its work. When the session restarts, its scripts let go
of their windows in the same way, and the next session can take them again.

```python
from clausters import app_windows, open_app

for w in app_windows():
    print(w.window, w.app, w.path)
editor = open_app(window=app_windows()[0].window)
```

```javascript
import { appWindows, openApp } from "clausters";

for (const w of await appWindows()) console.log(w.window, w.app, w.path);
const editor = await openApp(null, { window: (await appWindows())[0].window });
```

The client books explain each structure and its editor at length:
[Python](https://clausters-python.readthedocs.io/en/latest/document.html) and
[JavaScript](https://clausters-web.readthedocs.io/en/latest/document.html).
