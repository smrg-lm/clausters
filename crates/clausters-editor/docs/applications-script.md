# Applications from a script

Everything a hand does in an application, a script does too, with two
exceptions the [audio editor's page](audio-script.md#selecting-and-editing)
names. Each application is a set of verbs, and a menu entry, a key and a button are only ways to ask
for one; the script asks for the same verbs, and what it does goes into the
same history, drawn in the same window and undone with the same `Ctrl+Z`.

The examples are given in both languages: Python for the editor on the
desktop, JavaScript for the editor in a page. In the editor's session no host
needs to be named: the applications open in the editor's own window.

This page says what the four applications share. Each has a page of its own
with what it holds and what its handler does:
[the audio editor](audio-script.md), [the multitrack](multitrack-script.md),
[the notes editor](notes-script.md) and [the score editor](score-script.md).

## Opening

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
a panel beside the code (in the code editor, a tab over the documentation). It
answers the same object. A curve only opens this
way.

## The handler

What `open_app` and `edit` answer is the application's **handler**:
`AudioEditor`, `MultitrackEditor`, `NotesEditor` or `ScoreEditor`. They share
these members, spelled in JavaScript in camelCase and awaited:

| Member | What it does |
|---|---|
| `verb(name)` | performs any verb of the window by its name, as its key or its menu entry would |
| `undo()`, `redo()` | walk the document's history |
| `go_to_state(n)` | goes, in one step, to the state after `n` entries of the history; `0` is the one before them all |
| `cut()`, `copy()`, `paste()`, `delete()`, `select_all()` | the Edit menu |
| `view_all()`, `to_start()`, `to_end()`, `loop()` | the View and Transport menus |
| `zoom_time_in()`, `zoom_time_out()`, `zoom_height_in()`, `zoom_height_out()` | the View menu's steps of zoom, in time and down the views |
| `can_undo`, `can_redo`, `undo_label`, `redo_label` | what the Edit menu's Undo and Redo show |
| `history_entries`, `history_state` | the text of every entry of the history, oldest first, and how many of them are done |
| `new_file()`, `open_file(path)`, `close_file()` | the File menu; each application's page has its save |
| `read()`, `version` | a copy of what the window holds now, with its version |
| `actions` | every verb of the window as it reads now: whether it can be taken, and why not |
| `on_change` | a function called after each change, whoever made it |
| `release()` | lets go of the window and leaves it open |
| `close()` | closes the window without asking |
| `wait()`, `on_closed(func)`, `closed` | waits for the window to close, or is told when it does |
| `click`, `drag`, `press_key`, `type_text`, `capture` | a pointer, keys and a picture of the window, in pixels: tools for testing, not a way to edit |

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

**A verb returns once it is done**, renders and all: the next line of the
script finds its result, and a cut after a reverse cuts the reversed take.
**A verb the window cannot do now is refused**, as its key would be: the
status line says why, and the script is told the same reason, as a
`ValueError` in Python and a `RangeError` in JavaScript. Each verb's name, its default key and the member of each
client that asks for it are listed in the repository's
[verb table](https://github.com/smrg-lm/clausters/blob/main/docs/verbs.md); each
application's chapter lists its own.

## What the script holds is what the window edits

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

## Preferences

What the reader chose for each application ([Preferences](applications.md#preferences))
is read with `host.preferences()`, by application and key, and chosen with
`host.set_preferences({"audio": {"rms": False}})` (on the web
`host.setPreferences(...)`), `None` (`null`) giving one back to the
application's own. A request is taken whole or not at all: a key or a value
no preference takes raises `ValueError` (the page's promise rejects) and
nothing changes. A script that opens a window and names how it is drawn
(an audio editor's `layers`) gets what it names, whatever the preferences say.

`"engine"` is what the [engine of the applications](applications.md#the-audio-engine)
runs with, `output`, `input`, `rate`, `period`, `channels` and `workers`, and its
sizes, `buffers` and `nodes` (0 for its defaults), which the next start takes:

```python
host.set_preferences({"engine": {"rate": 96000, "period": 256}})
```

The call answers once the engine runs so. What the device does not take, or a
change while something records, raises `CommandError` with the reason (the page's promise rejects), and the engine
goes on as it was. A session on that engine (`Session.live(engine=host)`, on
the web `Session.live(undefined, { engine: host })`) goes on with it: its
clock, its defs and its buffers stay, `server.sample_rate` is the new one, and
the nodes it had are ended, each with its `/node_end`.

`"midi"` is the [fixed ports](applications.md#midi-ports) of the applications,
`inputs` and `outputs`: the names, or how many. The list given is the one there
is, so a name left out closes its port:

```python
host.set_preferences({"midi": {"inputs": ["Keys", "Pads"], "outputs": 1}})
print(host.midi_inputs(), host.midi_outputs())   # these, and the devices
```

They are of the desktop's host. A page has the browser's devices alone, and
what is asked for here is kept and opens nothing.

## Windows nobody holds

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
