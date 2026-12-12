# The Python session

The session is a single Python process that starts with the editor: the
active environment's, else `python3` -- or, when the editor was installed with
`pip`, the Python of the environment it was installed in. Every
evaluation shares the same namespace, as in a console.

- If the last statement is an expression, its value is shown after `->`.
- Errors show the line number **in the file**, not in the fragment.
- Code from a saved document runs with `__file__` set to that document's
  path, as when Python runs the file, so a path a script resolves from it
  lands in the same place either way. An unsaved document defines none.
- The modules beside a saved document can be imported from it, as when Python
  runs the file.
- In a [project](projects.md) the session runs in the project's folder:
  a relative path starts there, its modules can be imported from any document,
  and the servers and windows it launches are in the project too.
- `input()` is not available: standard input is used by the editor.
- **Restart** creates a new process and clears every variable.
- The **startup code** runs every time the session starts, before anything
  evaluated meanwhile, and is shown in the post window.
- An evaluation that binds the name of a built-in to something else (a
  `from numpy import *` that brings its own `sum`, an `id = 3`) shadows the
  built-in, and the post window says which ones it shadowed, the first time
  (`Shadowed built-ins: sum`).

## The startup code

Until it is edited, the startup code is the editor's own, which imports every
name of the library and makes the session the editor's engine and window:

```python
from clausters import *
from clausters.seq import *
from clausters.defs import ugens as ugn
from clausters.defs import signals as sig
from clausters.defs import boxes as box
from clausters import builtins as bi

session = Session.live().activate()
server = session.server
host = session.gui()
```

So `play`, a `Synth` or a pattern sound with nothing else written, and
`session`, `server` and `host` are there to use. **Session → Edit Startup
Code** (or **Edit...** in File → Preferences) opens the startup code in a tab,
as a file of your own, `startup.py` in the editor's configuration folder
(`~/.config/clausters-editor` on Linux), made from the editor's the first
time. Save it, and it runs from the session's next start (Session → Restart
Session).

To use another interpreter (for instance, one in a virtual environment), start
the editor with the `CLAUSTERS_EDITOR_PYTHON` variable:

```
CLAUSTERS_EDITOR_PYTHON=~/project/.venv/bin/python clausters-editor
```

## The engine a session plays on

The applications opened in the editor (the audio editor, the multitrack, the
roll, the score) play on one engine of the editor's, and a session plays on it
too: `Session.live()` with no server named is made on that engine, over its
shared memory and on its sample clock. So what a script plays and what an
application plays sound through one engine, with one node tree and one set of
buses and buffers, and `session.gui()` is the editor's window.

It is only the default. A script that names a server
(`Session.live(host, port)`, or one it boots) plays there instead, and the
applications keep playing on the editor's engine.

**The engine lives as long as the editor.** Restarting the session starts a
new interpreter and leaves the engine as it was, and a script cannot stop
it: `server.quit()` raises an error saying an application holds the
engine, and nothing stops. What a script plays there is silenced with
`Ctrl+.` (below). A session closed with `session.close()` or
`server.close()` lets go of the engine, and a new `Session.live()` reaches
it again.

**One session plays on the engine at a time.** The startup code's session
holds it, so a second `Session.live()` beside it is refused, with an error
that says so. Another server is always at hand: `Server(port=57111).boot()`
starts one of its own, and `Session.live(host, port)` reaches one already
running.

## Interrupting

An infinite loop is stopped with `Ctrl+.`:

```python
import time
while True:
    time.sleep(0.1)
```

The key also stops what the session's packages are still doing on their own:
after interrupting the code, the editor calls the interrupt hook of every
package imported in the session that registers one. With clausters imported,
that is a panic: every session stops sounding -- its clocks, its timelines, its
server -- and the responders not marked `permanent` are freed.

A package registers its hook as an entry point in the
`clausters_editor.interrupt` group, a function called with no arguments:

```toml
[project.entry-points."clausters_editor.interrupt"]
mypackage = "mypackage._editor:interrupt"
```

The hook is called only when the package is already imported, so the key never
imports anything; one that fails is reported in the post window and does not
stop the others.

[Back to the start](index.md), and [the editor](editor.md)
