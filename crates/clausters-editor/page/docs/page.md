# The editor in a page

The editor also runs as a page in a browser tab, for **JavaScript**: the same
editor, post window and documentation, drawn by the same GUI host across the
whole tab, with a JavaScript session where the desktop application has its
Python one. Its session plays on the
[clausters](https://clausters-web.readthedocs.io/) engine the page runs, and
draws on the same host.

What the page has not, the menus do not offer: environments (its session is
the page's worker), a documentation folder of your own, the system's fonts,
and Quit (the browser closes the tab, and asks first when a file has changes
that are not saved). The keys, the documentation and the window are the
editor's, the same as on the desktop: [The editor](editor.md).

## The session

The session is a worker of the page: every evaluation shares its global scope,
as in a console.

```javascript
const greeting = (name) => `Hello, ${name}`;
greeting("world")
```

- If the last statement is an expression, its value is shown after `->`, and
  is kept in `_`.
- What an evaluation declares at the top level -- `const`, `let`, `class`,
  `function` -- the next one sees, and **declaring it again redefines it**.
- `import` works at the top level, as in a module, and so does `await`.
  What is imported is the clausters package (`clausters`, and its subpaths
  `clausters/defs`, `clausters/seq`, `clausters/gui`...) and the page's own
  files (`./helper.mjs`, beside a saved document, and in a project beside
  `clausters-project.json` for one that is not saved).
- `console.log` and what a timer or a promise writes after its evaluation has
  ended go to the post window; so does an error nothing catches.
- **Restart** starts a new worker and clears every name.

With Session → Evaluate Contiguous Lines as a Block, `Ctrl+Enter` takes the
lines around the cursor that no blank line separates, as one block:

```javascript
const a = 1;
const b = 2;
a + b
```

A document with **cells**, lines starting with `// %%`, is evaluated a cell at
a time:

```javascript
// %% Setup
const x = 10;

// %% Use it
x * 2
```

The page keeps the engine and the GUI host, and the session reaches them with
no address named, as a Python session reaches the local server. The engine is
the host's applications' engine: what the session plays and what the
applications opened in the window play sound through one engine. The **startup
code** makes the session's clausters session, and runs before anything
evaluated meanwhile. Until it is edited it is the page's own:

```javascript
import * as clausters from "clausters";
import { ugens as ugn, signals as sig, boxes as box } from "clausters/defs";
import { builtins as bi } from "clausters";
Object.assign(globalThis, clausters, clausters.seq);

const session = (await Session.live()).activate();
const server = session.server;
const host = await session.gui();
```

`Object.assign(globalThis, ...)` is how JavaScript writes Python's `from
clausters import *`: every name of the library, and of `seq`, is a name of
the session, as in the desktop's startup code. **Session → Edit Startup
Code** (or **Edit...** in File → Preferences) opens it in a tab, as a file of
the page's storage, `/.config/clausters-editor/startup.mjs`, made from the
page's the first time; saved, it runs from the session's next start.

A name the library shares with the platform is the library's from then on:
the startup code shadows the platform's `Event` with the clausters `Event`,
and the post window says so after it runs (`Shadowed globals: Event`). Any evaluation that binds a
global of the platform to something else is told the same way.

**There is no server to boot**: the page's engine is up before the session
starts, and `Session.live()` attaches to it, so `server` is already that
engine's server (`server.status()`, `server.panic()`, a `Synth` on it). `await
new Server().attach()` reaches the same engine, and makes it the default
session's server if none is; `boot()` refuses, since the engine is the page's
and already running, as a Python `boot()` refuses where a server answers.
`host` is the page's GUI host, which the editor itself is drawn by: a window
the session opens there is a pane of the editor's window. Names the startup
code defines, and the ones it assigns to `globalThis`, are known to
completions and hover help in every document.

After it, `play`, a `Synth` or a pattern sound with nothing else named, and so
does a routine:

```javascript
import { play, Routine } from "clausters";

function* test() {
  for (let i = 0; i < 10; i++) {
    play({ freq: 440 });
    yield 1;
  }
}

const r = new Routine(test);
r.play();
```

The engine's audio starts at the page's first key or click, as a browser
requires.

A window the session opens is a pane of the editor's window, as on the
desktop, with a tab: drag a tab onto another pane to put the two in one group
or side by side, or drag the line between two panes to resize them. An
application the session opens (`edit()` of a pattern opens the notes editor)
is a pane like any other window. The session's windows go with the session,
but an application's: that one stays, with what was done in it, as the
host's own, and the next session finds it (`app_windows()`) and takes it
again (`open_app(window=...)`).

## Interrupting

`Ctrl+.` stops an evaluation that awaits something, and then calls the
interrupt hook of the packages the session imported, which for clausters stops
everything its sessions play. The session keeps its names.

Code that never lets go -- `for (;;) {}` -- cannot be told anything, so the key
**terminates the worker and starts a new one**: what was playing is silenced
from the page, and what the session had defined is gone, as after a restart.
The post window says which of the two happened.

## Files

A page's files are its own storage, which the browser keeps for the page (its
origin private file system, OPFS): File → Open and File → Save show it, in the
file dialog every application has.

**File → OPFS manages it**, from the editor's menu and from that of every
application (the multitrack, the audio editor, the roll and the score):

- **Upload** copies files from the disk into the folder shown.
- **Upload a folder** copies a whole folder from the disk into the one shown.
- **Download** hands each file selected back to the disk, and a folder as a
  `.zip` of it.
- **New folder** adds a folder to the list, its name typed there.
- **Rename** (or `F2`) types a new name over the file or folder selected.
- **Delete** deletes what is selected, files and folders with everything in
  them, after a dialog that names them is answered.

It selects as a file explorer does: `Ctrl`+click (`Cmd`+click on a Mac) adds or
takes away an entry, `Shift`+click or `Shift` and the arrows select a range,
`Ctrl+A` selects every entry, and a drag from where there is no entry draws a
rectangle that selects the entries it crosses; a click there selects nothing.
Download and Delete act on every entry selected, a delete of several asked once;
Rename is of one. An entry of the selection dragged onto a folder moves them all
there. `Enter` gives a name typed and `Escape` gives it up. Under the files it says how
much of the storage the browser gives the page is used, so deleting there is how
its room is freed. The Open dialog has the same tools, and a save has New folder
alone, as it has on the desktop.

## When the graphics card stops

The browser can take the graphics card away from a page: its driver started
again, or it ran out of memory. The page asks for it again and draws what was
open, with nothing lost. If it keeps happening, a line at the top of the page
says so and nothing more is drawn; what is open is still there, so save it with
`Ctrl+S` before reloading the page. What was not saved opens again after a
reload ([After a crash](applications.md#after-a-crash)).

## When memory or storage runs out

What does not fit is refused and says why, on the window's status line or as the
error of what a script called; what is open stays as it was. A save that finds
the storage full leaves the file it found. Free room by deleting what is not
needed in File → OPFS, or close windows with long takes.

## Projects

A [project](projects.md) of the page is a folder of its storage, opened
and made from the same menu, with the same tree. Its tree has the tools of File
→ OPFS besides, and its Delete is theirs: the storage has no trash, so what is
deleted goes for good, a folder with what it holds, and the dialog that asks
first says so.

The session runs in the project's folder: a relative path is read from there,
`Project.find()` answers the project, and the defs the session sends are kept
in the project's `defs/`, which the applications play too. Changing project
starts the session again.

**A project moves between the page and the disk as a folder.** File → OPFS shows
the whole storage: there, Download on the project's folder gives a `.zip` of it,
which unpacked is the same project for the desktop's programs, and Upload a
folder brings one in.

## Completions and help

Completions, signatures, hover help and `Ctrl+D` come from the TypeScript
language service, in a worker of its own, which reads the document, the
startup code and the type declarations of the clausters package; they answer
from the page's start, before the session has. A helper file of the page's
storage it does not read. `Ctrl+D` on a name no book documents shows what the
language service says of it.

## Serving the page

From the page's folder in the repository (`crates/clausters-editor/page`),
with the clausters web package built beside it (`./build.sh` in
`clients/web`):

```
npm ci
./build.sh
npm run serve
```

and open the address it prints. The page loads the clausters package from
`clausters/` beside it; `npm run serve` serves it there from `CLAUSTERS_WEB`
(the repository's `clients/web` by default), and a page built with
`VITE_CLAUSTERS` loads it from that address instead. `npm test` drives the
page in headless Chrome (`npm test -- firefox` in Firefox).

`./build.sh optimized` is the build to publish. It links each part whole,
optimized for speed as the ordinary build is, and passes every WebAssembly
module through binaryen's `wasm-opt` (a pinned release the build fetches
once, or the one `WASM_OPT` names); the modules are smaller and lose only the function names a
backtrace or a profiler shows. It goes to `dist-optimized/`, beside the
ordinary `dist/`, and is the whole site: the page, the clausters package at
`clausters/` and a `_headers` file asking the host for the two headers that
isolate the page, a file several static hosts read. `npm run serve --
--optimized` serves it as such a host would.

More: [The editor](editor.md)
