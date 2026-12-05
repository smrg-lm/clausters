# The example pairs

Most Clausters examples exist twice: a script under `clients/python/examples`
and a page under `clients/web/examples`. The non-divergence rule in the
repository's `AGENTS.md` says the two are **one example in two languages** —
same material, same names, *the same calls to the same API in the same order* —
and until this file existed the only thing enforcing that was somebody reading
both files. Every divergence ever found was found by accident.

`scripts/audit-example-pairs.py` reads both files instead. It extracts each
one's **ordered sequence of calls on the client surface** — every call whose
name is one either client declares, in source order, with a named callback
inlined where it is handed over rather than where it is written — and compares
the two. Everything else (`mkdir`, `getElementById`, `toFixed`, a local helper,
a list method, the arithmetic TypeScript spells as `.mul()`) never enters the
sequence; the script's header says exactly what is dropped and why.

What is left over after that is what this file declares. It is the same posture
`bindings.md` takes for the ABI: the interesting question is never *are the two
identical*, it is **is each difference one somebody decided?** A difference with
a row here is a decision; a difference without one is a defect, and the audit
fails on it.

Run it before committing a change to either example directory:

```sh
scripts/audit-example-pairs.py                 # every pair
scripts/audit-example-pairs.py views/rulers    # one pair, by name
scripts/audit-example-pairs.py --verbose io    # with both sequences printed
```

It is not a CI job — nothing in this repository runs an example, and this does
not run one either; it reads them. `docs/contributing.md` lists it with the
other checks a person runs by hand.

## The pairs that are not spelled alike

A pair is found by its path: `views/rulers.py` is `views/rulers.html`, with
`_` becoming `-`. These are the ones where that does not hold.

| Python example | Page | Why |
|---|---|---|
| `panels/standalone` | `panels/standalone.mjs` | the page beside it is not this example's other half: `standalone.html` is the counterpart of *running* `clausters-gui --standalone`, in a tab. Authoring a bundle is a node script's job, because a page never writes one |
| `views/recording_mapped` | `views/recording.html` | the same three pictures, by the two data paths: the script's host **maps** the engine's memory and reads everything locally; the page's is sent the overview instead. That difference is the whole of both files, so they are one example |
| `panels/applications` | `panels/applications.js` | both are evaluated a cell at a time in an editor, the script in the native editor and its twin in the editor's page, so the twin is a file of the page's session rather than a page of its own |
| `io/osc_responder` | `io/responders.html` | the page is named for what it holds, since the other responder example a page can run (`io/midi-responder.html`) sits beside it |

## Examples with no twin

An example with no counterpart is a gap unless there is a reason it cannot have
one. Each row says which.

| Example | Why |
|---|---|
| `basics/server_load` | reads `/server_load`, whose whole content is time the server measured on itself -- and an engine in a page cannot: it runs in an AudioWorklet, whose scope has no clock fine enough to time a block. So the engine a page boots reports no seconds at all (`busy` is `null`, and so are `/server_status`'s CPU figures), and what it still counts is how many times each role ran. The *surface* is ported (`Server.load`, `formatLoad`, `loadName`, covered in `tests/server.test.ts` against a native server and in `tests/info.test.ts` and `tests/defs.html` for the untimed reading); what a page cannot do is have a load to look at. Decided in `clients/web/PLAN.md`, Future directions: an engine in a page has no clock |
| `basics/server_profile` | reads `/server_profile`, the detail of `/server_load` and timed the same way, so it has no page twin for the same reason: the engine a page boots reports every `busy` as `null` and only its counts are real. The *surface* is ported (`Server.profile`, `formatProfile`, covered in `tests/info.test.ts`) |
| `editors/multitrack_file` | drives the GUI host as a **separate process** over the session's transport, which is what a page has instead of, not as well as: its host is a canvas in the same page |
| `io/embedded` | the in-process embedded server through the bundled native library — the page's engine is that same server compiled to wasm, so every page is this example |
| `io/live_udp` | a UDP socket to a server process; a tab has no UDP, and `io/servers.html` shows the same two-server split over its own carriers |
| `io/osc_destination` | sends OSC to a **foreign** application over UDP; same reason |
| `panels/files` | a delete that goes to the desktop's trash, which a page's storage does not have; the same element over that storage is the **OPFS** entry of every application's File menu |
| `views/recording` | the stress-test form of the first of `views/recording.html`'s three pictures: a take count and a follow-block off the command line, so the same file is a demonstration and a load test. The picture itself is in the pair above |
| `views/bulk` | maps a multi-gigabyte take through the bulk cache with an mmap; a page fetches ranges instead |
| `basics/demand.html` | demand-rate UGens, written page-first while the def DSL was being ported; the script twin is named in `clients/python/PLAN.md` |
| `basics/engine.html` | booting the wasm engine in an AudioWorklet — the page's half of `io/embedded.py`, with no script counterpart for the same reason |
| `basics/worker.html` | a session in a Worker on the page's engine, and ending one that hangs. A script is a process of its own already: the same separation is any script attached with `Session.live` to a server something else booted |
| `basics/synth.html` | the smallest page there is: one def, one node, one slider. It is the web book's opening example and has no script twin by design |
| `components/authored.html` | the `<clausters-bundle>` custom element over an authored bundle — a browser element, so there is nothing to port |
| `components/demo.html` | as above |
| `components/lifecycle.html` | as above |
| `editors/document/index.html` | the document host as a page application, with its own bundle |
| `panels/piano/index.html` | the **other** mapping path: a bundle whose keyboard is bound to a `voice` the host instances, with no script between the key and the sound. `panels/piano.html` is the twin of `panels/piano.py`, which programs the voices from the `note` events |
| `panels/piano/make_bundle.mjs` | the authoring half of the bundle above, the way `panels/standalone.mjs` authors its own |
| `panels/graph-controls/index.html` | a bundle page, like `components/*`: the script side is the `make_bundle.mjs` beside it |
| `panels/host.html` | the GUI host on a canvas in this page — what `editors/multitrack_file.py` is on the other side |
| `panels/standalone.html` | a standalone bundle booted with no server; `panels/standalone.py` authors one, and the two are a pair the audit reads through `panels/standalone.mjs` |
| `panels/two-hosts.html` | two hosts in one page, which is a page's shape of the two-window example |
| `transport/sequencing.html` | the sequencing overview page of the web book; the script side is spread over `transport/timeline.py` and `basics/tempo_canon.py` |
| `views/window.html` | opening a host window from a page, the page's half of `panels/shell.py` |

## The idiom table

The same capability, spelled the way each language spells it. A row pairs two
names; a row with `—` on one side drops the other, because that side has
nothing to pair it with. The verdicts read as they do in `bindings.md`:
`idiom` (shaped for the language, nothing to do), `n/a` (deliberately absent,
with the reason), `gap` (present on one side and nobody has decided). The audit
applies every row whichever verdict it carries; the verdict is for the reader
deciding what to do about it, and `gap` is the one that says somebody still has
to.

| Python | Web | Note |
|---|---|---|
| `Session.live` | `Session.embed` | `idiom` — the real-time session. A script boots a server process and talks to it over a socket; a page *is* the process, with the engine in an AudioWorklet. `Session.live` exists in the web client too, for a `--ws` server, and a page that means that one says so |
| — | `widget` | `idiom` — addressing a widget by name. Python subscripts the window (`win["wave"]`), which is no call at all; TypeScript has no `__getitem__`, so it spells the same reach as a method and the audit drops it |
| `close` | — | `n/a` — teardown. A script must give back what it opened before it exits; a page's session, server and host live as long as the tab, and the ones that do close something (an offline render's session, say) are not saying anything the script's last lines say. Dropped on **both** sides for that reason: keeping it on one would invent a difference wherever the other happens to tear down |
| — | `close` | `n/a` — the other half of the row above |
| `wait` | — | `n/a` — the script's ending. A script *blocks* on the window so the process does not exit while it is on screen; a page is already alive, and where it awaits the same verb it is a promise, not a stop. Dropped on **both** sides, for the same reason `close` is |
| — | `wait` | `n/a` — the other half of the row above |
| — | `formatWidgetInfo` | `idiom` — a `WidgetInfo`'s readable line. Python's is the record's own `__str__`, reached by printing it, which is no call; TypeScript has no `__str__`, so the same text is the free function `gui.formatWidgetInfo` |
| — | `makeDirectory` | `idiom` — a directory for a file a server writes. A script makes it with the standard library (`os.makedirs`, `Path.mkdir`), which is no client call; a page's storage has no standard library, so the page spells the same step as `opfs.makeDirectory`. No write makes one -- the server's (`/buffer_write`, a save) or the client's (`SoundFile.write`, `render({ path })`), on a disk or in a tab |
| — | `loadCore` | `n/a` — the shared core's wasm module, which has to be loaded before the first call into it. A script needs no such line: ctypes opens its library on first use |
| `Score` | `open` | `idiom` — a score is engraved when it is built, and libverovio in a page is fetched asynchronously; a TypeScript constructor cannot await, so the same act is the static factory `Score.open` |
| — | `call` | `idiom` — applying a Faust box to its inputs. Python's `Box` is callable, so an unapplied fragment is wired up by writing `box.faust("os.osc")(freq)`; TypeScript has no callable object and spells the same application `.call(freq)` |
| `segments` | `tempoSegments` | `idiom` — every segment of a tempo map, in order. Same reason as the row below: the wasm `TempoMap` cannot grow a method, so the wrapper takes the map |
| `env` | `tempoEnv` | `idiom` — writing a tempo envelope onto a map. The Python client's `TempoMap` carries the method; the wasm one is a handle with no room for it, so the same act is the free function `tempoEnv(map, …)` |
| — | `at` | `idiom` — the last element of a list. Python subscripts it (`upper[-1]`), which is no call at all; JavaScript has no negative index and spells the same reach `.at(-1)` |
| — | `sub` | `idiom` — a number minus a signal. Python's `__rsub__` makes `1.0 - spread` an operator like any other; TypeScript has no reversed operator, so the free function takes both operands |
| `IdShare` | — | `idiom` — the slice of an id space two clients divide. Python's is a class that validates its pair; TypeScript's is an **interface**, so the same value is the object literal it describes (`{ index: 0, of: 2 }`) and there is nothing to construct |
| `subscribe` | `onMessage` | `idiom` — listening to every inbound host message, ahead of the per-widget callbacks. A script hands over a function of `(addr, args)`, the decoded pair its OSC layer already carries; a page's host carries whole `OscMessage` objects and hands one over, so the same seam takes the message rather than its two halves |
| `samples_to_file` | `source` | `idiom` — handing a take to a view. A script writes a `.f32` file the host maps and names the path; the page's host maps no file -- the page's storage is not the host's -- so a page hands the samples straight over as a `gui.source`. One call either way, in the same place |
| — | `writeFile` | `idiom` — writing a file a page keeps. A page's files live in its origin private file system, through the client's `opfs`; a script writes its file with the language's own `pathlib`, which is no call on the client surface |
| — | `readFile` | `idiom` — the other half of the row above: reading that file back |
| — | `item` | `idiom` — an event of a sequence by its index. Python subscripts the live collection (`notes.events[1]`), which is no call; TypeScript has no `__getitem__`, so the same reach is `events.item(1)` |
| — | `setSpan` | `idiom` — setting a transport's span. A script assigns the property (`t.span = (1.0, 3.0)`), which is no call; in a page the setter reaches the engine and the host and has to be awaited, and a setter cannot be, so the same act is a method (`bindings.md`, the client surface's two shapes) |
| — | `setValue` | `idiom` — setting the value a score editor enters notes with. A script assigns the property (`editor.value = (1, 8)`), which is no call; in a page the window is the host's application, so the setter is awaited, and a method. |
| — | `selected` | `idiom` — what a roll's or a multitrack's hand marked. A script reads the property, which asks the host and blocks for the answer; a page awaits the answer, so the same read is a method. The audio editor's `selected` reads no host and is a property in both |
| — | `files` | `idiom` — the files open in an audio editor: a read of the application the GUI host holds. A script reads the property, which asks the application and blocks for the answer; a page awaits it, so the same read is a method (`bindings.md`, the client surface's two shapes) |
| — | `dirty` | `idiom` — whether the file in focus has edits it does not hold: a read of the application the GUI host holds. A script reads the property, which asks the application and blocks for the answer; a page awaits it, so the same read is a method (`bindings.md`, the client surface's two shapes) |
| — | `undoLabel` | `idiom` — what the file's undo would take back: a read of the application the GUI host holds. A script reads the property, which asks the application and blocks for the answer; a page awaits it, so the same read is a method (`bindings.md`, the client surface's two shapes) |
| — | `sampleRate` | `idiom` — the rate of the file in focus: a read of the application the GUI host holds. A script reads the property, which asks the application and blocks for the answer; a page awaits it, so the same read is a method (`bindings.md`, the client surface's two shapes) |
| — | `span` | `idiom` — an audio editor's transport's span: a read of the application the GUI host holds. A script reads the property, which asks the application and blocks for the answer; a page awaits it, so the same read is a method (`bindings.md`, the client surface's two shapes) |
| — | `parts` | `idiom` — the parts an audio editor's take is made of: a read of the application the GUI host holds. A script reads the property, which asks the application and blocks for the answer; a page awaits it, so the same read is a method (`bindings.md`, the client surface's two shapes) |
| — | `setLayer` | `idiom` — the layer an audio editor's hand edits. A script assigns the property (`editor.layer = "take"`), which is no call; in a page the setter reaches the application and has to be awaited, so the same act is a method, as `setSpan` is |
| — | `setTool` | `idiom` — the tool a roll's plain press uses. A script assigns the property (`editor.tool = "draw"`), which is no call; in a page the setter reaches the application and has to be awaited, so the same act is a method, as `setLayer` is |
| — | `tool` | `idiom` — the tool a roll's plain press uses: a read of the application the GUI host holds. A script reads the property, which asks the application and blocks for the answer; a page awaits it, so the same read is a method (`bindings.md`, the client surface's two shapes) |
| — | `setDisplayPanel` | `idiom` — the roll's display panel shown or hidden. A script assigns the property (`roll.display_panel = True`), which is no call; in a page the setter reaches the application and has to be awaited, so the same act is a method, as `setLayer` is |

## What one side of a pair says alone

Per pair, and only for what the platform makes impossible on the other side. A
row is a decision; anything not listed here is a defect the audit reports. A
row drops the **last** call of that name on that side, since what is declared is
almost always the file's ending; `×2` in the call cell drops the last two, and
`(first)` counts from the start instead. A row that finds nothing to drop fails the
audit: the file it was written about has moved on, and left in place it would
hide the next real difference of that name.

The right answer is almost always to **fix the example**, not to add a row —
the pairs below are the ones where fixing it is not available. Most of them say
the same thing, and it is worth saying once here: **a script has an ending and a
page does not.** A script that opened a window blocks on it and then gives back
what it took — it frees the node it made, stops the host it launched, closes the
session — because the process is about to exit and nothing else will. A tab
holds all of that until it is closed, and a page that spelled the same teardown
would be tearing down the thing the reader is still looking at. `close` and
`wait` are dropped globally for that reason; the verb each script ends on
(`free`, `stop`) is named per pair, because those same verbs are ordinary work
in the middle of an example.

### `editors/edit_curve`

| Only in | Call | Why |
|---|---|---|
| python | `MonotonicTimebase` | nothing here plays, so the script boots no server, and with no server there is no sample clock for its session's clocks: it names wall-clock time. A page's session always has its in-page engine, whose clock it keeps |

### `editors/audio_lifecycle`

| Only in | Call | Why |
|---|---|---|
| web | `file` ×5 | the file in focus, read of the application the GUI host holds: the script reads the property (`editor.file`), which asks the application and blocks for the answer; a page awaits it, so the same read is a method. Declared per pair rather than in the idiom table because `Source.file` shares the name |

### `transport/conductor`

| Only in | Call | Why |
|---|---|---|
| web | `refresh` (first) | a follower's timeline put on the transport: the script's `timeline.transport = server` reads the transport's state before it returns, and a setter in TypeScript cannot await, so the page awaits the same read |

### `transport/sync`

| Only in | Call | Why |
|---|---|---|
| web | `refresh` | the timeline put on the transport, as in `transport/conductor` |

### `panels/oscsend`

| Only in | Call | Why |
|---|---|---|
| python | `free` | the script's ending: it frees the synth it made before closing the session |

### `panels/skeleton`

| Only in | Call | Why |
|---|---|---|
| python | `stop` | the script's ending: it launched a headless `clausters-gui` process and stops it before exiting. The page's host is the tab |

### `panels/chrome`

| Only in | Call | Why |
|---|---|---|
| python | `stop` | the script's ending, as in `panels/skeleton` |

### `panels/code`

| Only in | Call | Why |
|---|---|---|
| python | `query` | the script's ending: it prints the text the editor held when its window was closed. A page's window goes with the tab, and nobody is there to read it |
| python | `stop` | the script's ending, as in `panels/skeleton` |

### `panels/post`

| Only in | Call | Why |
|---|---|---|
| python | `stop` | the script's ending, as in `panels/skeleton` |

### `panels/docs`

| Only in | Call | Why |
|---|---|---|
| python | `query` | the script's ending: where the panel was when its window was closed, as in `panels/code` |
| python | `stop` | the script's ending, as in `panels/skeleton` |

### `panels/dock`

| Only in | Call | Why |
|---|---|---|
| python | `stop` | the script's ending, as in `panels/skeleton` |

### `panels/stack`

| Only in | Call | Why |
|---|---|---|
| python | `stop` | the script's ending, as in `panels/skeleton` |

### `panels/workspace`

| Only in | Call | Why |
|---|---|---|
| python | `stop` | the script's ending, as in `panels/skeleton` |

### `views/nodetree`

| Only in | Call | Why |
|---|---|---|
| python | `free` | the script's ending: it frees the group it made before closing the session |

### `views/plot`

| Only in | Call | Why |
|---|---|---|
| python | `stop` | the script's ending, as in `panels/skeleton` |

### `views/scope`

| Only in | Call | Why |
|---|---|---|
| python | `free` | the script's ending: it frees the synth it made before closing the session |

### `views/window`

| Only in | Call | Why |
|---|---|---|
| python | `stop` | the script's ending, as in `panels/skeleton` |

### `io/midi_responder`

| Only in | Call | Why |
|---|---|---|
| web | `requestMidiPorts` | a browser has no **virtual** port to create: the script opens one named `clausters-in` and asks the user to route into it, where a page must ask the browser for access and pick from the ports that already exist |
| web | `stop` (first) | the port picker above re-listens, which stops the receiver it had. Only a page has that picker |
| web | `free` | the page's stop button frees the responders it registered; the script's process exit does that for it |

### `editors/patch2`

| Only in | Call | Why |
|---|---|---|
| python | `GuiHost` | a script launches a `clausters-gui` process to draw into and closes it after; the page's host is the tab, and `plotDef` resolves the ambient one |
| python | `boot` | the other half of the row above |
| web | `onClosed` | the script blocks on `PatchWindow.wait` until the view is closed and then opens the other one. A page may not block, so the same sequencing is the callback |

### `io/servers`

| Only in | Call | Why |
|---|---|---|
| python | `Server` | the refused second boot: the script boots a handle on a port that is already busy to show that `boot` will not adopt a server it did not start. A tab has no ports and each `boot` is an engine of its own, so there is no busy address to collide with |
| python | `boot` | the other half of the row above |

### `panels/bind`

| Only in | Call | Why |
|---|---|---|
| python | `free` | the script's ending: it frees the synth the panel drove before closing the session |

### `faust/boxes_library`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `panels/panel`

| Only in | Call | Why |
|---|---|---|
| python | `stop` | the script's ending, as in `panels/skeleton` |

### `panels/shell`

| Only in | Call | Why |
|---|---|---|
| python | `set` | the script's ending: it closes the gate on whatever voice is still sounding before the session goes. Closing the tab takes the engine with it |

### `basics/envelope`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `spectral/convolution`

| Only in | Call | Why |
|---|---|---|
| python | `read` (first) | the impulse response, read from the WAV the script writes with Python's own `wave` module, which no client wraps. The page puts the same samples straight into a buffer |
| web | `fromSamples` | the other half of the row above |
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `spectral/cross`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `spectral/kernel`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `transport/freeze`

| Only in | Call | Why |
|---|---|---|
| web | `stop` (first) | the page's stop button ends the routine that drives the sound; the script's process exit ends it |

### `basics/typed_controls`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `basics/graph_maths`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `basics/sc_vocabulary`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `basics/patterns`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `basics/multichannel`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `basics/wavetables`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `basics/pause_resume`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `panels/attach`

| Only in | Call | Why |
|---|---|---|
| python | `gui_is_up` | the launcher's probe: it asks whether a host **process** is still answering on a port after the guest handle let go. A page has neither a process nor a port -- its host is the tab, and the two windows on screen are the same answer |

### `buffers/offline_render`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `buffers/loudness`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |

### `views/loudness`

| Only in | Call | Why |
|---|---|---|
| web | `onClosed` | the script holds the window with `win.wait()` and frees its synth after it, which the page cannot do -- a tab may not block -- so the close is a callback there |

### `views/meters`

| Only in | Call | Why |
|---|---|---|
| python | `send_msg` | `/buffer_allocRead`: the script writes a WAV to a temp file with Python's own `wave` module, which no client wraps, and asks the server to read it. The page makes the same samples and writes them into the buffer it allocated |
| web | `setSamples` | the other half of the row above |
| web | `onClosed` | the script's animation loop asks `win.closed` on every turn, which is a property and no call at all; a page's interval has to be told when to stop |

### `views/truepeak`

| Only in | Call | Why |
|---|---|---|
| web | `onClosed` | the script holds the window with `win.wait()`, which the page cannot do -- a tab may not block -- so the close is a callback there |

### `views/vumeter`

| Only in | Call | Why |
|---|---|---|
| web | `onClosed` | the script's ramp loop asks `win.closed` on every turn, which is a property and no call at all; a page's interval has to be told when to stop |

### `spectral/chain`

| Only in | Call | Why |
|---|---|---|
| web | `deactivate` | the page's ending: it gives up the ambient session when the render is done, where the script's process exit does it |
| web | `Server` | the page's `pw-play`. The script renders to a path and prints `listen with: pw-play out.wav`; a page has no shell, so hearing the take is booting an engine, reading the file into a buffer and playing that |
| web | `boot` | the other half of the row above |
| web | `read` | the other half of the row above |
| web | `play` | the other half of the row above |

### `io/osc_responder`

| Only in | Call | Why |
|---|---|---|
| python | `send` ×2 | a receiver with a socket of its own sends from it: once to register `/server_notify`, once as the second socket standing in for an outside application. A page's receiver is the one connection it already has |
| web | `notify` | the first half of the row above: registering for the server's notifications is the server's own verb here, since there is no second socket to register from |
| python | `OscReceiver` | the feeder: a second socket the self-demo sends `/note` from. A tab has none |
| python | `start` | the other half of the row above |
| python | `stop` (first) | the feeder socket, stopped |
| web | `SynthDef` | nothing outside a page can send into it, so the sender is the engine: a def whose only job is to report its own onsets |
| web | `sendReply` | the other half of the row above |
| web | `dust` | the other half of the row above |
| web | `control` ×2 | the other half of the row above |
| web | `send` | the reporter def, sent |
| web | `Synth` | the reporter, instanced -- the script's `feeder.send("/note", ...)` loop |
| web | `free` | the reporter, freed where the script stops its feeder socket |

### `views/editor`

| Only in | Call | Why |
|---|---|---|
| python | `peaks_cache_file` | a peak cache written beside the take, for a host that **maps** it. A page's host maps nothing: it is sent the overview instead, and builds its pyramid from that |
| python | `free` ×3 | the script's ending: it frees the clipboard voice, the clipboard buffer and the take before closing the session |

### `editors/edit_multitrack`

| Only in | Call | Why |
|---|---|---|
| web | `set` ×3 | an entry of the saved file's source table: the table is a `Map`, so the page sets it with `Map.set`, which the audit reads as a node's `set`. The script assigns a dict key, which is no call |

### `editors/span_selected`

| Only in | Call | Why |
|---|---|---|
| web | `set` ×2 | an entry of the saved file's source table: the table is a `Map`, so the page sets it with `Map.set`, which the audit reads as a node's `set`. The script assigns a dict key, which is no call |
| web | `file` | the file in focus, read as in `editors/audio_lifecycle` |

### `basics/verbs`

| Only in | Call | Why |
|---|---|---|
| web | `set` | a key of an event, written while it plays: the script assigns it (`notes.events[1]["degree"] = 4`), which is no call; TypeScript has no `__setitem__`, so the page writes `.set("degree", 4)`, which the audit reads as a node's `set` |


### `panels/applications`

| Only in | Call | Why |
|---|---|---|
| python | `embed` | audit false positive: the global `Session.live`/`Session.embed` idiom normalizes the script's live call; the twin runs in the editor page's session, a worker, where `Session.live` attaches to the page's engine, so both actually call `Session.live` |
| web | `live` | the other half of the row above |


### `plugins/editor`

| Only in | Call | Why |
|---|---|---|
| python | `embed` | audit false positive: the global `Session.live`/`Session.embed` idiom normalizes the script's live call; this pair explicitly attaches the page to a native server, so both actually call `Session.live` |
| web | `live` | the other half of the row above: the page explicitly names the native server WebSocket URL |


### `plugins/persistent`

| Only in | Call | Why |
|---|---|---|
| python | `embed` | audit false positive: the global `Session.live`/`Session.embed` idiom normalizes the script's live call; this pair explicitly attaches the page to a native server, so both actually call `Session.live` |
| web | `live` | the other half of the row above: the page explicitly names the native server WebSocket URL |
