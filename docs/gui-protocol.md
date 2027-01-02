# The GUI protocol (`/gui_*`)

The GUI host is a **separate peer**, not part of the audio server: it owns the
windows, the widgets and the GPU, and a script drives it over OSC — the same
encoding the audio server speaks, only the vocabulary differs. Its default port
is **57210** (clear of the audio server's 57110/57120), on **UDP and TCP
alike**: like the audio server, the host accepts length-prefixed OSC over TCP
by default (`--no-tcp` disables it, `--max-frame` sets the frame ceiling,
default 16 MiB), and the Python `GuiHost` connects over TCP by default — so a
`/gui_def` tree with its blobs, the largest payload in the system, is not
bounded by a UDP datagram. A third, opt-in carrier is **WebSocket** (`--ws
[port]`, default 57220, the same flag the audio server takes): one OSC packet
per binary message, browser-reachable — the carrier the TypeScript client uses
to drive a *native* host from a page, exactly as it drives a `clausters --ws`
audio server.

This page is the wire reference. The *why* behind it — the host's two roles, the
declarative protocol, the GPU substrate, the editor views — is in
[Clients and language bindings](clients.md); its internals and the recipe for
adding a widget are in [Architecture](architecture.md).

## Commands

| Message | Meaning |
|---|---|
| `/gui_def id json [blob…]` | Build a whole widget tree in one message. `json` is the GuiDef document (below); trailing blobs carry bulk data a widget references by index. Re-sending an existing id **redefines** it (the old subtree is freed first), exactly as re-sending a `SynthDef` replaces it — and `id` names **any** widget, not only a window: a def of a widget inside an open window replaces that subtree **in place**, and everything outside it keeps what it had. That is what a structural edit is for. A widget that appeared has no other channel (there is no insert), and sending the *window* for one rebuilds every widget in it, so an edit in one track would take the zoom, the scroll and the selection of every other. **A def over a tree the host is already drawing says what to look like, not what to destroy**: the two trees are walked side by side, a widget is matched to the widget it was (by `id` wherever it moved to, by position for the bodies the wire does not address, and only where the type agrees), and what the host itself put on one that survived is carried across — its window on the axis, its selection, which layer is active, what is hidden. The def still wins on every key it states, which is the wire's own rule: **nothing said is nothing written**, so a script that wants to move a view says `view_start` and one that does not leaves the reader's window where it is. The one thing a def must ask for rather than restate is **bulk**: `"data": "keep"` names the samples the host is already drawing (see the source props below). A **server buffer** the host loaded itself needs no word: a widget naming the same buffer again keeps the summary it holds, and so does one whose layers change (a texture and a trace are the same resource), until the server announces a write over it or its owner says `reload`, which is what an undo over it sends. A match is by `id` anywhere in the tree, so a container a client numbers afresh on every def does not stop the walk from reaching the widgets inside it. |
| `/gui_set id key value …` | Update one live widget's properties. Types are preserved (an OSC int stays an int), and **a number is never narrowed**: both clients send a fraction as a double and an integer past what an `int32` counts as an `int64`, and the host reads every width, so a frame of a take of hours arrives whole. A float holds a whole frame only up to 2^24 of them, under six minutes at 48 kHz. A value that is logically an array (a curve's break-points, a patch's wires) rides as its **JSON string**, since an OSC key/value is a scalar — with one exception: a **blob** value is bulk samples, the same raw little-endian `f32` a `/gui_def`'s trailing blobs carry, and it expands to exactly the array the inline `data` prop would have held. That is how a client past the inline ceiling changes what a live view draws: a native one can rewrite the file it spilled to and re-`reload`, a page has no file. A length that is not whole `f32`s is dropped rather than read short. **A widget set is the widget built with it**: a bound moved past a control's value brings the value in. A prop the widget reads only as it is built (a plot's `navigable`, a number's `ruler`), one it does not have, or a value that is none of its is refused: the host's log says which, and `/gui_query` goes on answering what the widget is. To change one of those, define the widget again. |
| `/gui_free id` | Free a widget and its subtree. Freeing a `window`-rooted def closes its window. |
| `/gui_query id` | Ask for a widget's state. Replies `/gui_info id type key value …` — **what the widget is now**, which is the def's props with **every edit the user has made since** laid over them: a dragged control's value, a moved clip's `offset`/`dur`, a track's mute/solo/level, a plane's `view_x`/`view_y`, an edited curve's `points`, a roll's `notes` and its `selected`, a multitrack's held clips (`selected`), a score's `selected`. (A `/gui_set` needs no such correction — it is already the document.) The reply is flat OSC arguments, so it carries **scalars only**: a structural prop nothing edits (`theme`, `boxes`, `data`) is not reported, and asking for one means keeping the tree that was sent — but an **edited** structure is reported as the JSON **string** its own `/gui_set` already accepts (`points`, `notes`, `osc`), so what a query gives back is what a set would take. The `axes` pair is recorded **flat** (`ruler`, `view_start`, `min`, …) precisely so a query can answer it, while the node's `type` is kept as the tree wrote it. An **empty type** (`""`) means no such widget — the host answers either way, as the audio server replies even on a miss. |
| `/gui_bind id "server" address prefix…` | Forward this widget's value **straight to the audio server**, bypassing the script: on every change the host sends `address` with the fixed `prefix` arguments followed by the value (e.g. `"/node_set" 1001 "freq"` makes the widget send `/node_set 1001 freq <value>`). A bound widget stops emitting `/gui_event`. **A binding to a node's control is read back**: a few times a second (every 200 ms) the host asks the server for what each binding of an open window writes, with the address's read form — `/synth_get node control...` for `/node_set`, `/synth_getText node control...` for `/node_setText` — and the answer, which is the binding's own message (`/node_set node control value`), sets the widget's value: a control's, a toggle's (its `on` or `off`), a `choice`'s (the option nearest, by its `values`, or its index), a text field's, a parameter's, or a `label`'s `text` — so a label bound to `/node_setText` shows a control as text and writes nothing. **A binding names one value**: what a hand writes on one control shows at once on every other bound to the same address and prefix, in any window, without waiting for the server to be read (a text is the server's to say, and waits). The widget a hand is holding and the field the keyboard is in are left alone, and a value it already shows changes nothing. |
| `/gui_ack seq docVersion [source generation…] [reason]` | **Answer the edits this host emitted, up to `seq`.** The reply `/gui_event` never had, and the thing that lets a host draw an edit before it is confirmed without lying about it. There is no success flag: the values the owner decided ride as ordinary `/gui_set`s **in the same bundle**, and *applied*, *applied transformed* and *refused* are one message — a refusal is simply the previous value pushed back. Send it **always**, including when nothing changed. `seq` is monotonic, so one number retires every edit at or below it and a lost acknowledgement is harmless; `docVersion` is the document's version after applying, left out by an answer that is about no document (a parameter's), which leaves it where it was; each `source generation` pair reports samples whose *content* changed while its identity stayed put (a destructive edit), which is the only thing that can tell a reader its copy is stale; `reason` is informational — nothing in the *mechanism* reads it, and the host's **status bar** does (see "The status bar"), which is the whole of what it is for: an edit that springs back with nothing said teaches that it sometimes does not work. |
| `/gui_bind id` | (no target) Remove the binding; the widget emits events again. |
| `/gui_load name` | Instantiate a **persisted** GuiDef by name (the host replays it as its saved `/gui_def`). Needs a data directory -- natively the host's, in a page the page's storage, where a named GuiDef is kept under the same `defs/guidefs`. |
| `/gui_font blob [family]` | Draw text with this typeface from now on — a raw TrueType/OpenType file (no WOFF2). It carries **no id**: a face is a property of the host, not of a window, so every window it has open and every one it opens later draws with it. Loading one **relayouts nothing** (the size table never followed the typeface), which is what makes a late hand-over safe: the same tree comes up the same size, and only `text_size` stops being quantized to half-steps of the bitmap cell. A host built without a rasterizer, or handed bytes it cannot read, says so and keeps drawing with its embedded bitmap face — the floor every build draws on. The launch-time spelling is the host's own `--font <path>`. A second argument names the **family** the face draws instead of the interface: `mono` is code's face (the `code`, `post` and `docs` elements' code, and a call's help) and `mono_bold` its bold weight, which the host otherwise draws in the JetBrains Mono it carries; an empty blob with a family gives it that face back. |
| `/gui_theme json` | Draw the chrome from these colors from now on — a partial `{"role": "#rrggbb[aa]"}` object (the roles are listed under [The look](#the-look-color-and-size-roles)), the same table a container's `theme` prop takes, scoped to the **host** instead of to a subtree. It carries **no id** for that reason: a look is a property of the host, as a typeface is. It is the base every theme group is resolved over, so every open window re-resolves its groups against the new table and redraws — a group overlays what it *inherits*, so changing the base changes what a group means. The reserved `look` key (`"dark"`, the default, or `"light"`) is the look under every role laid, so `{"look": "light"}` alone is the light look and keeps the colors the host was given before it. **A value that is itself a table is an application's**, and `null` gives a role, or an application's table, up ([below](#a-theme-by-application)). Unknown roles and unreadable colors are reported and skipped; a payload that is not a JSON object is ignored whole. The launch-time spelling is `--theme <file.toml>` / the `[gui.theme]` config table. |
| `/gui_headClock id which [transport]` | Draw the playheads of `id` from this counter from now on — `"device"` or `"transport"`, followed on `transport` by which transport's position (an `int32`, 0 unless given, since a server has several). `id` is a **window or a widget**, and it is not optional: an integer may follow the word, so an id that could be missing could not be told from a transport. **The choice is per view**: a widget draws from the counter named on it or on its nearest ancestor, then its window's, then the host's default (`--clock`) — so one window can hold two views that play two timelines, each on its own transport. `device` (the default) is the engine's sample clock, which never stops: what a host watching a live server wants, since its meters, scopes and taps are all on that axis. `transport` is a transport's **position** — it holds while the transport is stopped, jumps wherever `/transport_locate` puts it and wraps at a loop's end, all inside the engine. Natively that number is a row of the shared segment; in a page the host polls `/transport_query` for each transport a visible playhead reads, on the same tick as `/clock_query`. **What it changes for a client**: a view drawing it needs no anchor of its own (`playhead_at` of `0`) and no message per frame, because seeking, looping and pausing are transport commands rather than a line the script keeps in step — which is what lets an editor hand playback to the server and stop computing time. A word the host does not know, or an id no window holds, is reported and ignored, so a typo leaves the line drawing what it was drawing; what was named on a widget goes when the widget is freed. The launch-time spelling of the default is `--clock <device|transport>`, and `--multitrack` implies `transport`. (The verb is `headClock` and not `clock` because both clients already have a `clock` — their application clock — and one word for two things is how a reader loses an afternoon.) |
| `/gui_metrics json` | Lay out with these sizes from now on — the theme's counterpart for lengths, a partial `{"role": number}` object over the metrics every widget reads its paddings, strips and hit slop from. The reserved `scale` key generates the whole set at a density, under every role laid; a table under an application's name is that application's, and `null` gives a size up, as in a theme. The roles are listed under [The look](#the-look-color-and-size-roles). Every canvas re-resolves the roles at its own scale and redraws. Same rules for what it does not understand, and the launch-time spelling is the `[gui.metrics]` config table. |
| `/gui_style seq [json]` | **The tables in force, read, and a whole theme laid.** With no `json` it reads the host's own; `{"scope": name}` reads the ones an application's windows are drawn from. `{"lay": theme}` first puts a theme in force there, in place of the one that was: the JSON of a [theme's file](#a-theme-is-a-file), the name of one the reader keeps, or `null` for the one the reader chose. Answered by `/gui_app_reply seq` with `{"ok": {"look", "theme", "metrics", "name", "themes", "warnings"}}`: every color role with its hexadecimal, every size role in logical pixels, the name of the theme in force (`null` for none), the names of the ones the reader keeps, and what of a theme just laid could not be read, which was skipped. Refused as `value` for a name there is no theme by and for a table that is no theme. Both clients: `host.style(scope)` and `host.lay_theme(theme, scope)` / `host.layTheme(theme, scope)`. |
| `/gui_keys json` | Perform these verbs on these keys from now on — a partial `{"verb": "chord"}` object over the host's **key table**, a value being one chord (`"Ctrl+Shift+Z"`, `"Space"`, `"F1"`) or a list of them, and `[]` unbinding the verb; a value that is itself an object is a **scope**'s table (`{"note_entry": {"pitch_c": "C"}}`). A chord means one verb within its scope, so binding it takes it from whatever had it there. It carries **no id**: the table is the host's, as its look is. Unreadable chords are reported and skipped; a payload that is not a JSON object is ignored whole. The launch-time spelling is `--keys <file.toml>` / the `[gui.keys]` config table, which is where a user changes them. What the table holds and how a key reaches a verb is under "The keys are a table" below. |
| `/gui_motion on` | Whether what opens over a window **comes in** — `1` (the default) or `0`. On, a list, a tip, a hover card and a dialog fade in and grow from 95 % of their size over 100 ms, a list, a tip or a card sliding the last `motion_slide` from the side of what it opens off and a dialog growing from its middle with its scrim fading in; off, each appears at once. Only the coming in is drawn: what closes goes at once. Frames are drawn only while something comes in, never at rest, and a `/gui_capture` always draws each part standing. It carries **no id**: motion is the host's. The launch-time spelling is `--no-motion` / `motion = false` under `[gui]`. |
| `/gui_verb id verb` | Perform `verb` on window `id` as its key, its menu entry or its tool would — **the window's verbs are an API, and this is its door**. It reaches the one dispatch a key and a tool end in, with no pointer: the verb is offered to the focused element, the window's `main` element and the window, and one none of them performs goes to the window's owner as the window would tell it (the *verb* row above) — unless the window publishes its `actions` (an application's) and has none for the name: that is no verb of the window, and its status bar says so instead of the owner hearing a name it does nothing with. So a verb a script asks for does exactly what the same verb does from the window — `select_all` holds every note of a roll, `split` cuts what is held at the cursor — and what it edits reaches the owner as the same `/gui_event` a gesture sends, answered the same way. A verb added to the table (`docs/verbs.md`) is reachable here with nothing added to the protocol. **The asker is answered `/gui_performed id verb` once the verb is done**, or `/gui_performed id verb reason` when the window refused it: the reason is the first refusal the window said while the verb was out — not available now, no such verb, the owner's own reason, a render of its work that failed — which is what its status bar shows; an id no window holds is answered at once, with `no such window`. Both clients call it from an editor: `editor.verb("split")`, and a named method per verb where one says more (`editor.split()`); it returns once the answer is in, and a refusal raises its reason (`ValueError` in Python, `RangeError` in the page). **On a window an application holds, a script's steps wait their turn**: a verb, a hand (`/gui_pointer`), keys (`/gui_keypress`, `/gui_text`), a `/gui_set` and a `/gui_query` of it are taken one at a time, each once the application has answered what the one before asked of it **and the work it started (a render) has landed** -- so a verb that reads what the verb before it asked for (a transposition after a selection by pitch) reads the answer, and a cut after a reverse cuts the reversed take instead of being refused for the file's pending work -- and a window a client owns takes them as they come. **A client answers a script's step once the window has done it**: a verb when `/gui_performed` comes, a hand or a key once a `/gui_query` of the window it follows them with is answered, with no limit on either wait, since a render takes as long as the take is; on an application's window that is after the application answered the step and its work landed, and on any window after the `/gui_event` the step sent back. An application's window is there when `/gui_app_open` answers. |
| `/gui_pointer id kind x y [mods]` | **A hand played to window `id`**: a `"press"`, `"move"` or `"release"` of the primary button at `(x, y)`, or a `"context"`, the secondary button's press, which opens the context menu of what is there, handed to the window's gesture machine as the front's own pointer input is — the same press, drag and release a mouse reaches, so a scripted drag *is* the drag, snap and constraints and all. A move drags while the button is down and hovers otherwise, and what the gesture edits reaches the owner as its `/gui_event`. The point is in the window's **device pixels**, the pixels of its framebuffer, which are a capture's: what a script finds in a picture it points at there. `mods` names the modifiers held for that one event, `+`-separated (`"shift"`, `"ctrl+alt"`; `ctrl` is the command key, as in a key table), and none are held otherwise; the keyboard's own come back after it. `x` and `y` may be ints or floats. A kind or a modifier the host does not know, and an id no window holds, are reported and ignored. Both clients: `host.pointer(id, kind, x, y, mods)`, and on an editor `editor.pointer(...)`, `editor.click(x, y)` and `editor.drag(start, end, mods, steps)`, which presses, moves along the line and releases. |
| `/gui_keypress id key [mods]` | **A key pressed on window `id`**, handed to its one keyboard dispatch as the front's own keyboard is: an open list or menu, the focus ring (Tab, or Ctrl+Tab out of an element that keeps Tab, as `code` does), the focused element, then the key table and the verb it names, so a scripted key is the key, chords included, and what it edits reaches the owner as its `/gui_event`. `key` is spelled as a key table spells it: one character (`"a"`, `"?"`, `" "`) or a named key (`"space"`, `"Enter"`, `"Backspace"`, `"Delete"`, `"Left"`, `"Right"`, `"Up"`, `"Down"`, `"Home"`, `"End"`, `"PageUp"`, `"PageDown"`, `"Escape"`, `"Tab"`, `"F1"`…`"F12"`), named keys case-insensitive. `mods` are `/gui_pointer`'s, held for that one press. A letter is what the keyboard would give under them: upper case under Shift alone, lower case under Ctrl or Alt (the letter a chord was pressed on). Escape with nothing open does not close the window, on either front: that is a desktop window's own key, not the dispatch's. A key, a modifier or a window the host does not know is reported and ignored. Both clients: `host.press_key(id, key, mods)` (`pressKey` in TypeScript), and `editor.press_key(key, mods)`. |
| `/gui_text id text` | **Text typed into window `id`**: each character pressed in turn through the same dispatch with no modifier held, as the front types what an input method or a compose sequence committed, so a focused field takes it whole, accents and all. A newline is Enter and a tab is Tab; a text holding any other control character is refused whole. Both clients: `host.type_text(id, text)` (`typeText` in TypeScript), and `editor.type_text(text)`. |
| `/gui_capture id path` | Write the picture of window `id` to `path` as a PNG, and answer `/gui_captured id path` once the file is whole — or `/gui_captured id path reason` when it wrote none (a window it does not have is answered at once). **The picture is the screen's, by construction**: the frame is drawn with the one render the window is drawn with, into a texture of the window's size, and read back — a whole frame, with its live layers (a meter, a playhead) where they are as the capture is handled. **A capture asks for what its picture needs**: a window nobody sees is drawn by nothing else, so the capture's own draw notes what its views owe (a take's summary, a span a zoom shows, a spectrogram's columns), the reads are asked for at once, and the file is written once nothing more is owed, or after ten seconds as it stands. It is drawn after everything the host received before it, so a verb asked for and then a picture is the picture of the verb done as far as the host is concerned; what the window's owner answers to an edit comes back later as `/gui_set`s, and waiting for those is the client's — both clients' `capture` ask a `/gui_query` first and wait for its answer, which arrives after every event sent before it. A path means what it means to every verb that takes one: the host's disk natively (relative to its working directory unless absolute), the page's own storage in a tab. The PNG is uncompressed (stored deflate blocks): read once, its size does not matter. Both clients: `host.capture(id, path)`, `editor.capture(path)`. |
| `/gui_activity id` | **What window `id` costs, and why.** Replies `/gui_activity.reply id key value …`: what the host did for the window since it opened — `ticks` (frame ticks that reached it), `whole`, `live`, `scroll`, `parts` and `still` (frames that drew the whole picture, only the live layers, the picture moved with a view the host moved and the strips it uncovered, the parts of the picture the widgets that changed cover, or found nothing had moved) with `whole_us`, `live_us`, `scroll_us` and `parts_us` (their time on the host's thread, in microseconds), `clock_queries`, `transport_queries`, `read_backs` and `tree_queries` (the questions its ticks sent the server), `fetches` and `fetched_bytes` (the download replies that brought it samples), and what its drawn frames cost by phase — `layout_us` (placing the tree), `build_us` (drawing it into meshes, or a frame's live layers alone), `upload_us` (writing meshes, textures and uniforms to the card), `encode_us` (recording and submitting the pass) and `present_us` (taking a drawable and presenting it), with `uploaded_bytes` and `placed` (widgets laid out by whole frames) — as `int64`; `streamed` (the buses and taps a page subscribes for it now, `0` natively, where the segment is read), `visible` (`1` when it can be seen) and `demand`, a comma-separated string of the reasons it is ticking now: `animated`, `fed`, `playhead`, `recording`, `fetching`, `timer`, `edge_scroll`, `read_back`, `node_tree`, `midi` — empty for a window with no recurring work. A window the host does not have is answered with the id alone. What decides each reason is under "What a window ticks for" below. Both clients: `host.activity(id)`, `editor.activity()`, and `host.profile(id, seconds)` / `editor.profile(seconds)` for what moved between two readings that far apart (`format_window_profile` / `formatWindowProfile`). |
| `/gui_clipboard json [blob...]` | **An owner puts a document on the host-wide clipboard**: what a copy over a view it copies for (`copies: "owner"`) left there. `json` is the typed clipboard document and the blobs are the payloads it names, as a paste carries them. The audio editor sends a `buffer` document: the span copied on the server, named by the buffer it is in. Both clients: `host.clipboard(doc)`. |
| `/gui_app_open seq app json` | **Open an application this host owns**, in a window of the host's: `app` names which (`"audio"`, the audio editor; `"multitrack"`, the multitrack editor; `"score"`, the score editor, over `{"path", "title"}`, `{"mei", "title"}` or, with neither, no document, refused by a host built without an engraver; `"notes"`, a roll, over `{"path", "title"}`, the sequence a file holds, or `{"sequence", "title"}`, a sequence as the document's JSON, or with neither over an empty MIDI 1.0 one, also taking `domain`, `editable`, `midi_in`, `chrome`, `w` and `h`. A score also opens over a sequence, read as its `how` and `interp` say, and takes `value`, `chrome`, `w` and `h`. **`{"over": window}` opens a roll or a page beside a window that shows a sequence, in place of handing it over**: the same sequence and one undo order, each with its own transport, selection and conversation) and `json` its options, `{"path", "title"}`: the sound file the audio editor opens, or the multitrack's file the multitrack opens (no `path` opens either over nothing), and `chrome`, off for the application's view alone (no menu bar, no toolbar); the multitrack also takes `{"multitrack", "title"}`, a multitrack as the document's JSON, which it opens as an untitled multitrack. A handler opens it again over what a window handed back with `{"snapshot", "title"}`: `snapshot` carries `file` (the multitrack's file), `path` (a string or null) and `saved` (the confirmed multitrack checkpoint or null), so unsaved contents and source locations survive without the file being read again. A document is open in one window of a host: an open of a file that a window of the same application holds opens nothing and is answered that window, which comes forward, when it asked for the file alone (`path`) and no client holds the window, which is the asker's from then on; it is refused otherwise, naming the window, and refused where another application has the file, naming it, and a refusal brings no window forward. **`{"window": id}` takes a window open already** in place of opening one: an application's window of `app` that no client holds (opened by a menu, a hand, or a client that let it go, as `/gui_app_list` says), which the asker holds from then on, told its changes and its close; `keeps` as for an open, and without it the window asks before a close loses work. A window of another application, or one another client holds, is refused (`value`). Answered by `/gui_app_reply seq` with `{"ok": {"window": id}}`, the handle every later call names, **once the window is there and its file is open**: the takes an open reads into the engine are read, so a script's next call acts on the file rather than being refused for work still pending on it. **The window is the application's, in the host's process**: its gestures are answered there and reach no client, and its engine is the application's own. The client that opened it is told `/gui_closed id` when it goes, however it goes, and `/gui_app_released` when it lets go of the document it was opened over, which leaves the window the client's. **`keeps`** true says the client keeps what the window edits, taking its structure back when the window goes (a script's handler of a multitrack, a score or a roll): a close then loses nothing and asks nothing. Without it the window is the work's only holder, and a close of unsaved work asks first, whichever close it is (the frame's mark, a dock's tab or its page's): an application opened from a menu, or over a sound file the window alone writes, asks as a standalone host's does. A host with no such application (a page's, for now) answers an error. Both clients: `host.open_app(app, options)` / `host.openApp(app, options)`. |
| `/gui_engine seq` | **The applications' engine, as a client reaches it**: the engine every application this host opens plays on is a server, served by the server's own loop in the host's process, and a script on the same machine reaches it over a shared-memory segment's ring, as it reaches a server started with `--shm`. Answered by `/gui_app_reply seq json`, `{"ok": {"shm": path, "share": [index, of]}}`: the segment's file and the share of the engine's ids a client allocates from, beside the applications' own (they take the other half). A host on a display opens the engine as it starts; a headless host opens it at the first thing that asks, this call or an application, and answers once it is open. An engine that could not be opened, or has none a client reaches (a page's), answers an error of type `command`. Both clients: `host.engine()`. |
| `/gui_app_list seq` | **The applications' windows this host holds**, whoever opened them: answered by `/gui_app_reply seq` with `{"ok": [...]}`, one `{"window", "app", "title", "held", "path"}` each, in the order they were opened, `app` the name `/gui_app_open` takes (a roll is `"notes"`), `title` what the window says, `held` whether a client holds it, `path` the file its document is in (a take's sound file, the one in view; a multitrack's session; a roll's or a page's file), null for a document in no file yet (untitled, or a client's structure) or none. The host lists the windows and the application adds the paths, so the answer comes once the application has taken in what was asked of it before. One no client holds is taken by its id with `/gui_app_open`'s `{"window": id}`. Both clients: `host.app_windows()` / `host.appWindows()`, and `app_windows()` / `appWindows()` beside `open_app`. |
| `/gui_midi_inputs seq` | **The MIDI inputs there are**, by name: answered by `/gui_app_reply seq` with `{"ok": [name, ...]}`. On the desktop, the host's fixed input ports, which the preferences' `midi` section names (`{"midi": {"inputs": [...], "outputs": [...]}}` in `/gui_preferences`) and which are there until they are closed, and every device connected; in a page, the browser's, which this asks for: the answer does not wait for the person's, and names none until they are given. A name is the device's own, with a number where two have the same, and is what a track's or a roll's `midi_input` and a `notes` element's `midi_in` take. Both clients: `host.midi_inputs()` / `host.midiInputs()`. |
| `/gui_midi_outputs seq` | **The MIDI outputs there are**, by name, answered as `/gui_midi_inputs` is: the host's fixed output ports and every device that takes MIDI. A name is what a track's, a box's, a roll's or a score's `midi_output` takes. Both clients: `host.midi_outputs()` / `host.midiOutputs()`. |
| `/gui_app_renew` | **The client still holds its applications' windows.** A client on UDP is never heard going, so it holds them for thirty seconds after it last renewed, and both clients' handles send this every ten seconds while they hold any (on a carrier the host hears close, they send nothing). Once its time is out, the host lets go of its windows as a `/gui_app_release` of each would; a client that holds none keeps no time. Not answered. A client on TCP or a WebSocket holds for as long as its connection is open. |
| `/gui_app_release seq window` | **The client holding an application's window lets go of it**: the window goes on as the host's own, with its work, asking before a close loses it, until a client takes it by its id (`/gui_app_open`'s `{"window": id}`). Answered by `/gui_app_reply seq` with `{"ok": {"left", "snapshot"}}`, what the window would leave if it closed now in the shapes `/gui_closed` carries, which the client's structure settles from; the client hears nothing more of the window. Refused (`value`) for a window that holds no application or that another client holds; the program the host runs in lets go of any, as the code editor does for the applications' windows of a multitrack that ended. A window that program opens is the host's own from the start (`held` false). **A client that goes lets go of what it holds**: the host lets go of every application window a TCP or WebSocket client held when its connection closes, as a release of each would; a client on UDP is never heard going, so its handle sends a release of each window it holds when it stops (`stop()`), answered to nobody (`seq` 0), and the Python client does the same as its interpreter exits. A process killed outright says nothing, so a client on UDP holds for a time: see `/gui_app_renew`. Both clients: `host.release_app(window)` / `host.releaseApp(window)`, and every application's handler's `release()`. |
| `/gui_app_call seq window json` | **One call to the application open in `window`**, the door a client is its handler through. `json` is one of four: `{"member": {"verb", ...}}` asks the editor something or sets something on it (`file`, `segments`, `layers`), answered at once; `{"do": {"verb", ...}}` is one of its actions (`save`, `reverse`), carried to its end and answered **when it ends**, renders and all; that is a later tick than the packet, so the answer goes to the client that asked by name; **`{"read": {}}` reads what the window holds now, whole**, in one turn, answered with the editing context's `version` and what the window would leave if it closed now (the shapes `/gui_closed` carries): a multitrack's `multitrack` and `snapshot`, a roll's `sequence`, a page's `mei`, `path` and the `sequence` it reads; an audio editor's take is samples, which cross by disk, so it answers its `version` alone and **its action `write`** (`{"request": {"path", "format"}}`) writes what the file in focus holds now to `path`, a file the take does not read, or with none to a file in a folder of the host's that lasts as long as the host, the document left as it was, answered `{"destination": {"path", "frames", "channels", "rate", "version"}}`; `{"query": name}` reads its state: `transport`, `version` (the editing context's, the one `read` answers and `/gui_app_changed` names), `actions` (the window's actions as the menu reads them), `history` (the undo order of the file in focus: `canUndo`, `canRedo`, their labels, the version) and `output` (what the editor's engine plays: `levels`, the level its meter reads on each channel of the file shown, zeros while that file is still, and `starved`, the samples its readers played as silence for want of a frame read in time since the engine opened). **A multitrack's window also answers what the hand holds**, which is the window's and never its application's, so the host answers it from the window: the query `selected` (the boxes held, by their regions' ids, in the order they are drawn) and the action `select` (`regions`, the ids to hold in place of what was held; `[]` holds none); a box's roll marks its notes the same way, by their ids. **A multitrack's window opens a box's roll** for `{"roll": region}`: the window a double click on the box of notes `region` opens, opened if none is, answered `{"window": id}` once it is there, and the asker hears it close as an opener does; a box of samples is refused (`value`). Answered by `/gui_app_reply seq`. A window no application holds, or one that closed while an action waited, answers a `runtime` error. Both clients: `host.call_app(window, call)` / `host.callApp(window, call)`, and every application's handler reads through it with `read()` and `version`. |
| `/gui_server addr [shm] [i/of]` | **Points a running host at an audio server**: its client leg to `addr` (`host:port`, or `udp://host:port`, or `engine`, the applications' engine in the host's own process (`/gui_engine`), which a session playing on that engine names: the host is then its client in the process, and maps its segment; a page takes a `ws://` address, as `GuiBridge.connectServer` does), the shared-memory segment `shm` it maps where it can (an empty string for none) and its share `i/of` of that server's ids (empty for the whole space) -- what `--server`, `--shm` and `--id-share` give a host at boot. How a session attaches to a host it did not start, an editor's, and wires it to its own server. Both clients: `host.server(addr, shm=, id_share=)` / `host.server(addr, { shm, idShare })`; a session does it in `gui()` when the environment names a host (`CLAUSTERS_GUI_HOST`, an address per carrier separated by spaces). |
| `/gui_project seq [folder]` | **The project a running host is in**, answered by `/gui_app_reply seq` with `{"ok": {"root": folder}}`, `null` for none. With a `folder` the host goes to that project, and with an empty string to none: what `--project` and `--no-project` say at start, for an editor or a page, which open a project after they started. **The applications' windows close**, each told as when a person closes it, since they share one engine and its defs are the project's; a client's own windows stay. With unsaved work in the applications, or among the documents the client that quits the application declared (`own_unsaved`, which a change of project closes too, as an editor closes its files), the host asks as it asks before a quit, and answers once a hand has: the folder it was in, when it was cancelled. Refused as `value` for a folder that is no project, and as `command` while the host is asking already or **when another program holds the project**: a project is open in one program at a time, and that one is asked to the front (in a page, another tab holds it). A host that keeps no project's state (a headless one) holds none. Both clients: `host.current_project()`, `host.open_project(project)` and `host.close_project()` / `host.currentProject()`, `host.openProject(project)` and `host.closeProject()`. |
| `/gui_keep seq key [json]` | **What an owner keeps of the project the host is in**, under a key of its own (a program's name): with no `json` the entry is read, answered by `/gui_app_reply seq` with `{"ok": {"entry": value}}`, `null` where it keeps nothing yet; with one it is kept (`null` keeps nothing more), answered with `{"ok": {}}`. The entry is JSON the host never reads — what a person had open, how it was arranged — kept among the user's data by the project's folder (`projects.json` in the data directory, in a page at the root of its storage), **never in the project's folder**, which a project shared or under version control would carry. **The key `host` is the host's own**: the applications' windows open over the project, in the order they opened, each its application and the file it holds (`"windows"`), what each document kept where its file has no room for it, by the file's path (`"documents"`), and how each application's panels stand in its window's dock, by the panels' names, for the next window of that application (`"panels"`); the host keeps it as they open, are saved as and close, and as it leaves the project or ends, and opens them again when it goes into the project, a file that is gone left out and said. Refused as `command` where the host is in no project. Both clients: `host.project_entry(key)` and `host.keep_project_entry(key, entry)` / `host.projectEntry(key)` and `host.keepProjectEntry(key, entry)`. |
| `/gui_preferences seq [json]` | **The reader's preferences**, by application: how the audio editor, the multitrack, the notes editor and the score editor stand, in force as chosen in every window of the application open then (through the verb its menu would use) and in every one opened after. With no `json` they are read; with one, `{"audio": {"rms": false}}`, what it names is chosen and kept, `null` giving a preference back to the application's own, whole or not at all. Answered by `/gui_app_reply seq` with `{"ok": {...}}`, every preference in force after it, by application and key, or refused as `value` naming the application, the key or the value none takes. The host keeps them in `preferences.json` beside the user configuration (in a page, at the root of its storage), only what was chosen, laid over what the file holds; a file with a mistake in it is left as it is and the applications' own values are used. A headless host keeps none. **`engine` is the engine every application plays on** (`output`, `input`, `rate`, `period`, `channels`, `workers`, and its sizes, `buffers` and `nodes`, which the next start takes): a change of it boots that engine again under what is open, so it is answered once the engine runs so, and refused as `command` with the reason, nothing changed, where the device does not take it. The same choices are a window of the host's over any application's window, the `preferences` verb (File > Preferences...). Both clients: `host.preferences()` and `host.set_preferences(chosen)` / `host.preferences()` and `host.setPreferences(chosen)`. |
| `/gui_dock_quit json` | **What the client that quits the application does of the quit** (host → client), once the host's question is answered: `{"do": "save", "window", "title"}` saves that one of the documents it declared, whose window is already brought forward (`null` where it named none), and it answers `{"verb": "saved", "saved": bool}` on `/gui_dock` (false calls the quit off); `{"do": "quit"}` ends the application, as its own end needs (what it remembers, its session, the program). Both clients: the `save` and `quit` hooks of `host.on_quit(quit, save, unsaved)` / `host.onQuit(quit, save, unsaved)`. |
| `/gui_dock_unsaved json` | **What the applications this host holds would lose** (host → client), told to the client that quits the application when it says so and whenever that changes: `{"unsaved": [{"window", "title"}...]}`, the documents whose window is their work's only holder and holds unsaved work -- what a page asked to unload needs at once. Both clients: the `unsaved` hook of `on_quit` / `onQuit`. |
| `/gui_dock_left json` | **What the client that quits the application is handed back** (host → client): `{"kept": [...]}`, what it kept (`own_kept` on `/gui_dock`) in each run that ended without its end -- a crash, the machine gone, a page reloaded -- as it was handed over. Told once, after `own_quit`, and only when there is any; its next `own_kept` says what it keeps from then on, and what it was handed back is let go of. Both clients: the `left` hook of `on_quit` / `onQuit`. |
| `/gui_dock seq json` | **One call to the dock** of a host started with one (see "Where a window is drawn" below), answered by `/gui_dock_reply seq`. `json` names its `verb`: `{"verb": "layout"}` reads the dock; `{"verb": "restore", "layout"}` puts back a layout it answered — a pane the layout names that the dock does not hold is left out, and one it does not name is added as a column of its own; `{"verb": "select", "pane"}` shows a pane in its group, opening it if it is folded; `{"verb": "fold", "pane", "folded"}` folds the group holding `pane` to its bar, when its window says `dock_fold` (`folded` true, the default) or opens it (`false`): a folded group is its bar tall, its pane is not shown, and the open parts of its column share the room it gave up, so a group folds only in a column beside a part that stays open (folding one alone, side by side with others or the last open part of its column is refused), and a press on its bar's fold mark, after the grip, does the same by hand; `{"verb": "join", "pane", "of", "at"}` puts `pane` among the tabs of the group holding `of`, before the tab at `at` (at the end without it), and shows it; `{"verb": "split", "pane", "side", "of"}` puts `pane` in a group of its own on `side` (`left`, `right`, `top`, `bottom`) of the group holding `of`, the two sharing that group's room; `{"verb": "pointer", "kind", "x", "y"}` plays a hand on the dock's surface as `/gui_pointer` does on a window — a `press`, `move` or `release` of the primary button, or a `context` (the secondary button's press, which opens a panel's menu from its bar), at `(x, y)` of the surface's device pixels, taken by a tab or a divider it lands on and handed through to a pane, in the pane's own pixels, otherwise; `{"verb": "capture", "path"}` writes the dock's picture — every shown pane, the tabs and the dividers — as `/gui_capture` writes a window's, answered once the file is whole; `{"verb": "undock", "pane"}` takes a pane out, and `{"verb": "dock", "pane"}` puts a window taken out back in. Natively a window taken out is a window of the platform, a **floating panel**: it keeps its panel's bar (its title, its menu, its close mark), its menu's *Back into the dock* puts it back by hand, as a column of its own, and `pointer` and `capture` take a `"panel": id` to play a hand on that window's floating panel, or write its picture. **In a browser a window taken out is a page of the dock of its own**, named after its title and shown, as an application's page stands for its window there: the dock is all a page draws, so a canvas of its own could be out of sight with no way back. `dock` puts it back as a column of the first other page that is not an application's, its page gone; closed while out, its page goes with it. A browser has no floating panel. **The pages**: `{"verb": "page", "name"}` shows a page, made with nothing on it if there is none; `{"verb": "page_rename", "name", "to"}` and `{"verb": "page_close", "name"}` (its arrangement goes, its panes stay; the last page is not closed, and an application's page closes by closing the application, asked first); `{"verb": "place", "pane"}` puts a pane on the page shown, as a column of its own (refused for an application, or on an application's page), and `{"verb": "leave", "pane"}` takes it off the page shown, a pane still; `join`, `split` and `select` act on the page shown. `{"verb": "panel_home", "of"}` says where a panel added from then on opens: among the tabs of the group holding `of`, shown, when that pane is on the page the panel lands on, and as a column of its own otherwise; `"of": null` puts back the default, a column of its own, as the home's pane going does (the code editor makes its documentation the home, or its post window while the documentation is closed, so the windows a session opens are tabs there). `restore` also takes every page at once, `{"pages": [{"name", "layout"}...], "page": name}`, and a pane no page names after it goes on the page shown. The **layout** is a tree: a split is `{"split": "row" \| "col", "shares": [...], "parts": [...]}`, the shares summing to one, and a group `{"tabs": [ids...], "active": id}`, with `"folded": true` while it is folded. Every call but `capture` answers the dock as it stands after it: `layout` (the page shown's), `pages` (each `name` with its `label`, what its tab says, and its `layout`), `page` (the name of the page shown), `page_tabs` (the page strip's tabs as rects, one per page), `members` (every pane the dock holds, on whichever page), `size` (the surface's, in device pixels), `scale` (the device pixels to a logical one, so `size` over it is the window's size in logical pixels), `position` (where the dock's window is on the screen, its outer corner in the screen's pixels, natively and on a desktop that says it; absent otherwise), `panes` (each with its `id`, `title`, whether it is `shown`, its `rect`, its `tab` -- what a hand drags it by: its tab, or the title of a panel showing no tabs, `null` for a tab past the bar's end -- and its `tab_close`, as `[x, y, w, h]`), `bars` (each panel's `panes`, its `bar`, `grip`, `fold` mark (on a panel in a column) and whether it is `folded`, `menu` button and, for a panel showing no tabs, `close` mark), `menu` (the open menu's rows, list by list, each with its `label`, whether it is `enabled` and its `rect`), `dividers` (their gaps, as rects), `edges` (each window along an edge, with its `id`, its `edge` and its `rect`), `focus` (the pane the keyboard goes to: one whose list is open over the dock, else the one last pressed in) and `out` (the windows taken out, which `dock` puts back). A dock whose panes have all been taken out is closed until one goes back: its state then has no pane and a `size` of `[0, 0]`. **Quitting** (the application's act, asked once, by the host): `{"verb": "own_quit"}` makes the calling client the one that quits the application, so the close of the dock's window is one quit instead of a close of each pane, and the client is told `/gui_dock_unsaved` from then on; `{"verb": "own_unsaved", "unsaved": [{"window", "title"}...]}` declares that client's own documents a quit would lose work in, the whole list each time it changes, each by the window that shows it and its title, or as its title alone (refused from any other client); `{"verb": "own_kept", "kept"}` hands the host what that client wants back if the program ends without its end, any JSON, in place of what it handed before and `null` for nothing (`/gui_dock_left` hands it back; refused from any other client); `{"verb": "saved", "saved": bool}` is its answer to `{"do": "save"}`; `{"verb": "unsaved"}` answers `unsaved`, what the applications this host holds would lose (each document's `window` and `title`, only those whose window is their work's only holder); and `{"verb": "close"}` plays the close of the dock's window, as an application's Quit and a script's check do. On a close the host asks about everything at once -- the applications' documents and the client's declared ones -- in one alert of its own over the dock, whatever page is shown: the documents in the order of the dock's tabs from the one on screen, each with a box ticked to begin with, and Don't save, Cancel and the save of the ticked ones; with nothing to lose it does not ask. They are saved one at a time in that order, each with its window brought forward, its page and its tab shown: a client's by the client (`{"do": "save"}`), an application's through its own Save. One that is not saved calls the quit off, what was unticked is let go of at the end, and other work unsaved by then is asked about again. The end is the client's (`/gui_dock_quit` `{"do": "quit"}`), or, with no client that said it quits, every window closed. **What a quit would ask about is kept while the application runs**, from `own_quit` on: some seconds after a change, each application's unsaved document is written down in its window's working folder, and a host started after one that ended without its end opens it again in a window of its own, not saved (a document whose file another program changed since, or that is open already, opens with no file, so its first save asks where). A quit that went through the question leaves nothing, and a host started `--headless` keeps nothing. A close left unanswered is closed anyway at the second; one while the documents are being saved asks again. A host started without a dock answers an error. Both clients: `host.dock_call(call)` / `host.dockCall(call)`, with `own_unsaved(documents)` / `ownUnsaved(documents)`, `own_kept(kept)` / `ownKept(kept)`, `dock_layout` / `dockLayout`, `dock_restore` / `dockRestore` and `dock_capture` / `dockCapture`. |

A multitrack's `query: "file"` reads `{empty: true}` with no multitrack (a
window opened over nothing holds a new one; Close File leaves none), or
`{empty: false, object, path, dirty}` for the multitrack the window holds, and
`query: "snapshot"` its snapshot. Content verbs with no multitrack refuse with
`no file is open`.

There is no save command: a GuiDef whose root carries a `name` prop is
**persisted on `/gui_def`**, the way a named def is persisted on `/def_send synth`. That
is what lets a host boot a whole interface with no script attached (the
standalone path).

## The GuiDef document

One tree, one document — mirroring `SynthDef`/`GraphDef`. Every node is:

```json
{"id": 10, "type": "slider", "min": 0.0, "max": 1.0, "label": "gain",
 "children": []}
```

- **`type`** names the widget; every other key is a **property** of it.
- **`id`** addresses the node for `/gui_set`, `/gui_free`, `/gui_query`, bindings
  and events. The root's id is the one given to `/gui_def`. Ids live in **one
  namespace per host**, across all windows (exactly like the audio server's node
  ids): a duplicate id is skipped at define time with a warning, so a client must
  keep ids unique host-wide. It is the **client's** job to allocate them — and,
  like node ids, from a **recycling** pool: the Python client assigns a fresh id
  to any widget built without one (and to every window) from a bounded window
  starting at 1000, and a freed subtree returns its ids to the pool, so a long
  live session reuses ids instead of climbing. Hand-picked ids below 1000 never
  collide with assigned ones. The window holds 2^20 ids; **the ones past it are
  the host's own**, for the widgets it opens for itself — a roll over a
  sequence of a session it owns, a bundle it mounts — so those never answer to
  an id a client attached to the same host allocates. A client's **editor** does not lease: it names each
  id after what the widget draws — the structure, its role in the picture, a key
  — so a widget still in the picture keeps its number across every redraw, which
  is what the host matches widgets by when it reconciles a def.
- **`name`** (Python client only) is a **client-side** convenience, never on the
  wire: a widget built with a `name` is bound in the window handle `open` returns,
  so a script addresses it by name (`win["cutoff"].set(…)`) and never writes or
  matches an integer. The name is stripped from the JSON — the host only ever
  sees ids.
- **`children`** nests (containers only: `window`, `layout`, `plane`,
  `field`).
- **The place props** — every widget, whatever its type, may carry `w`, `h`,
  `weight`, `x`, `y` (all live via `/gui_set`). **A length** — `w`, `h`, `x`,
  `y`, `min_w`, `min_h`, `max_w`, `max_h` here, and a container's `margin` and
  `gap` — is a number of **logical pixels**, or the name of a **size role**
  (`"button_h"`; the roles are listed under *The size roles* below), or an
  array of up to four names, which is their sum. A number is the author's own;
  a role follows the sizes in force, so a layout that names one is resized by a
  density or a theme as a button is. A name that is no role is as though the
  prop were not there. A window's own `w` and `h` are numbers.
  In a `row`/`col` the main axis resolves in **one order**: a fixed main-axis
  size (`w` in a row, `h` in a col) is taken as given; else an explicit
  `weight` takes that share of the leftover; else the widget's **natural
  size** — how big that kind of widget wants to be, the host's own number —
  is taken as wanted; else the child shares the leftover at weight 1. The
  cross axis always fills. So a `col` of controls is a stack of control-high
  rows (with the leftover empty under them, if nothing elastic is there to
  take it), a `col` of views splits evenly as it always did, and `weight` is
  what stretches a control past its natural size. Which widgets have one: the
  **content** kinds do (`label` unless it wraps, `button`, `toggle`, `number`,
  `choice`, a single-line `text`, a `slider`'s thickness across its track — its
  groove plus the row its value reads out in, which is why the number never
  sits on the handle — a `knob`'s height, a `timeruler`'s thickness), the **surface** kinds do not
  (`layout`, `plane`, `field`, `nodes`, `canvas`, every `signal`, a wrapped
  `label`, a multiline `text`). A natural size follows
  the host's sizing table and the widget's own `text_size`/`label`, **never
  its data** — a longer string or another thousand samples never move it, so
  a `/gui_set` never relayouts the window. In a `free` container `x`/`y`
  (+ `w`/`h`) position the child absolutely, and a child with none of the four
  overlays the whole area.
- **Every widget has a floor, and nothing goes under it.** The floor is the
  smallest size a widget still reads at, on both axes: a control one line of
  its box high (a labelled one gives up its label strip first, and its
  padding), a caption as narrow as its text cut to an ellipsis (text sets no
  width of its own), a `knob` its disc and its read-out (the disc never under
  the host's knob size, grown with the knob's own `text_size`), a `slider` its
  grip and a least travel, a `number` its widest value (a time, the wider of its
  `min` and `max` as they are written). A **container's floor
  is its children's**: across its axis the largest of them, along it their
  sum and the gaps, plus its margin and its title strip; a `scroll` floors at
  nothing, since scrolling is how it shows more than it has room for, and a
  container that arranges nothing floors at nothing. No container places a
  child under its floor, a share of the leftover is never under one, and **a
  declared `w`/`h` under the floor resolves to the floor** -- a `row` declared
  `h: 28` that holds a knob is as tall as the knob's floor. A declared size is
  the **outer** size, title strip and margin included. The **window's floor is
  its minimum size**: the platform is told it (a page's canvas takes it as its
  `min-width`/`min-height`), and a window declared smaller opens at it.
- **Filling is the default, and the design props bound it.** A widget fills
  the room it is given on the cross axis and in a `grid` cell -- a grid of
  buttons is a step sequencer. A field is one line (a `number`, a `text` that is
  not `multiline`, a `choice` but its `radio` and `list`): in a row taller than it
  it keeps its height, or the `h` it declares. `max_w`/`max_h` keep it smaller, and **`anchor`**
  places it in a cell larger than it is: `center` (the default), `top`,
  `bottom`, `left`, `right`, `top_left`, `top_right`, `bottom_left`,
  `bottom_right`. `min_w`/`min_h` raise its floor. The floor wins over all of
  them: a `max_w` under the floor is no maximum. All live via `/gui_set`.
- **A widget not `shown` takes no room.** `shown` off leaves it out of its
  container's flow, with the gap beside it, and it is neither drawn nor hit;
  set back on, it stands where it was. On by default: a status line with
  nothing to say yet is shown off and set on with its first words, rather
  than a blank row in the window.
- **A word is cut, a symbol shrinks -- and the symbols of a container shrink
  together.** A caption that does not fit its box ends in an ellipsis. A
  caption that is one character a window brought the outline of (a `glyphs`
  symbol: a note value, an ornament) has no shorter form, so a button or a
  toggle drawn as one shrinks it instead -- by **one factor for every such
  symbol in the same container**, the one at which the widest of them fits its
  box, so a fixed grid of symbols keeps their sizes against each other however
  many are added. A symbol is never drawn under the host's text size, and
  that is its floor. A container additionally takes `margin` (inset
  before its children, default 6), `gap` (between children, default 6) and
  `cols` (a fixed `grid` column count; default near-square) — except a
  `layout` whose `flow` is `stack`, which arranges nothing and so takes only
  the `margin`.
- **`hug`** (`window`, `layout` — including a `stack` — a number or a
  boolean, live via `/gui_set`): the container's own natural size becomes
  **the composition of its children's**, so it wants exactly what it holds
  instead of the share the layout would give it. A `row` adds its children up
  along its axis and takes the largest of them across it, a `col` the other
  way round, a `grid` counts its cells, a `free` container reaches its
  children's placements, and a `stack` takes the largest of **every** page
  (not the shown one, so flipping a pager does not resize it). It is asked of
  the whole subtree, so a plain container nested in a hugging one is measured
  too; an axis a child leaves elastic — a `plane`, a `field`, a `signal` — is
  one the hugging container hands back to the layout. A `plane` that pans
  along one axis and flows its children takes `hug` too: it asks for as much
  room as they take and gives all of it back, so it scrolls only where its
  container is short of it. On a `window` root it
  sizes the window itself: the OS window opens as big as its content on the
  axes that settle and keeps the declared `w`/`h` on the others. (In a page
  there is no window to size — the element owns its box — so a mounted GuiDef
  lays out in the box it is given and only the containers inside it hug.) It
  is **off unless asked for**: every def written before it lays out exactly as
  it did.
  **What may size, and what may not.** A hugging container reads the props
  that settle at a *mutation point* — a `label`'s `text`, a `button`'s or a
  `toggle`'s `label`, a `choice`'s `options` — the same place a `theme` resolves.
  A **value** never sizes anything: the option a choice is on, what a `text`
  field holds, what a `number` reads, a `signal`'s samples. So a stream of
  values still cannot relayout a window, hug or no hug, and a control does not
  resize under the gesture writing it. Still one pass, no
  measurement pass and no constraint solver — the composition is a walk over
  numbers each widget already knew; when a layout needs negotiation, the
  answer is still explicit sizes.
- **`bind`** as an inline prop registers a binding declaratively, so a saved
  GuiDef carries its own (no separate `/gui_bind` at boot). It is the
  `/gui_bind` tail as an array: `["server", "/node_set", 1000, "freq"]`, or the
  bare address-first `["/node_set", 1000, "freq"]`, which is the same binding
  with the keyword left out.
- **`params`** at the root declares the def's **parameters**, values that
  several props name (see *A parameter: one value that several props name*).

The wire form is deliberately generic (`{id, type, props, children}`): a new
widget kind never changes the protocol, and a host that does not know a type lays
it out but does not paint it — old hosts and new scripts still interoperate.

Bulk data (waveform samples, a peak cache) never rides the JSON: a widget names a
local `path`/`cache` the host reads (or fetches, in a browser), a server `buffer`
it pulls over its client leg, or — for small bodies, and in a page — a trailing
`blob`.

**Samples of a mebibyte or more are read where they are shown.** The host
measures a summary of the file, draws from it, and reads the samples of the
span a zoom shows; it holds neither whole. Samples a message carried are
written to the host's own working folder first, and what the host writes goes
with the last view that reads it. A file named by a `path` is only read, and
nothing is written beside it. An owner that rewrites it says `reload`. A view
that needs every sample at once (a loudness layer, a `signal` that does not
navigate) reads the file whole.

And on a **redraw** it names none of them. A def has to describe every widget in
the subtree it redraws, so a track restated because one clip moved would otherwise
carry every other clip's audio with it — the same failure as freeing a zoom
because a neighbour moved, one order of magnitude up. `"data": "keep"` is the
word for it: the widget is described in full, its bulk is not, and the host
carries the run it is already drawing onto the widget that kept its identity.

It is an answer about a widget the host **has**, so it only means anything where
a widget survived the def — which is what a widget id naming what it draws is
for. A `keep` on a widget that is new, or on an id that now names a different
kind of widget, names bulk nobody holds: the host says so in its log and draws an
empty picture, rather than inventing one. On a `/gui_set` it means "no change",
so the same props map serves both doors.

## Events

The host pushes back to the script that built the window:

| Message | Meaning |
|---|---|
| `/gui_event id seq version <value>` | A control changed: a float (`slider`/`knob`/`number`; a **double**, in seconds, from a `number` that is a time), an int (`toggle` and `button` — their `on`/`off`, `1`/`0` by default; `choice` index), or a string (`text`). A switch whose pair is not whole numbers reports floats instead: the type follows the number, so the ints every reader already parses stay ints. |
| `/gui_event id seq version <tag> <flat values…>` | A view wrote data back. The tag names *what* was edited; the values are flat OSC primitives (never a new address — see below). |
| `/gui_event id seq version "press" \| "release" \| "click"` | **An interface event**: what the hand did, as against what the widget is worth. One tag and no values, which is what tells it from an edit-back. A `button` reports all three. Unlike a value, it is **never** swallowed or forwarded by `/gui_bind` — a command is not a control signal, so a bound button drives the audio server *and* tells the script it was clicked. |

**`seq` and `version` are the second and third arguments of every event**, before any tag, so one rule reads them all whatever the payload. `seq` is the host's stamp on the edit, and what an acknowledgement names. `version` is the document version the edit was made **against** — the last one an acknowledgement reported to this host — so an owner can tell an edit made against the picture it is looking at from one made against a picture that has since been replaced. Both are zero when the host has nothing to say: an unstamped event is one nobody will acknowledge, and an unstated version is one an owner applies unchecked. See *Answering an event* below.
| `/gui_closed id [json [snapshot]]` | The window was closed by the user. For a window an application holds (`/gui_app_open`), sent to the client that opened it whenever the window goes, with what the application left it as when it says: the multitrack as the document's JSON, and the multitrack it holds as a `/gui_app_open` `snapshot`, which the client keeps for opening it again; a roll's `{"sequence"}`; a score's `{"mei", "path", "sequence"}`. |
| `/gui_app_released window snapshot` | **An application's window let go of the document it was opened over**: the hand put another in its place (File > New, Open...) or closed it (Close File), or its handler asked the same, and `snapshot` is what the window left it as, in the shape `/gui_app_open` takes. Sent to the client that holds the window, which settles its structure from it, as a close does, and goes on holding the window: it is told the window's changes, reads what it holds now with `read`, and hears its close, whose `/gui_closed` carries nothing. Since nothing the client keeps holds the window's document, the window asks before a close loses its work. |
| `/gui_app_changed window version` | **What an application's window holds moved by a hand**, in every application: a gesture, a verb or a step in the window (or, for a multitrack, in a roll opened from it) moved the editing context to `version`, the one `read` answers. A hand's edit that renders is told when its render lands, since the context moves then. **A recording is told as it lands on its tracks**, whoever began it: it lands after the call that ended it was answered. Sent to the client that holds the window, never for the changes that client made through `/gui_app_call`. A client that keeps a copy (the web client's page) brings it to the window's; one that reads the window at every read (the Python client) has nothing to do but tell its handler's `on_change`. |
| `/gui_app_reply seq json` | The answer to a `/gui_app_open` or a `/gui_app_call` with the same `seq`: `{"ok": value}`, or `{"error": {"type", "message"}}` with the kind the application raised: `value` (a request it cannot take), `command` (an operation it refused) or `runtime` (a state it is not in any more). Sent to the client that asked. |
| `/gui_dock_reply seq json` | The answer to a `/gui_dock` with the same `seq`: `{"ok": value}` — the dock as it stands, or `{"path"}` for a capture — or `{"error": {"type", "message"}}`: `value` (a call it cannot read), `command` (a move it cannot make: a pane it does not hold, a pane alone in its group split off it) or `runtime` (no dock, or a picture it could not write). Sent to the client that asked. |
| `/gui_captured id path [reason]` | The answer to a `/gui_capture`: the file is whole, or, with a reason, it was not written. Sent to the client that asked, not to the window's owner. |
| `/gui_performed id verb [reason]` | The answer to a `/gui_verb`: the verb is done, renders and all, or, with a reason, the window refused it. Sent to the client that asked, not to the window's owner. |

**A gesture is one edit, and it leaves when the hand lets go.** A drag moves
what it is holding — a clip, a note, a break-point — and the host draws that as
it goes, because the picture must follow the hand. What it does *not* do is
report a value per frame: the edit-back is emitted **on the release**, whole, in
the owner's own units. Two things go wrong when it is emitted per frame, and
both were found by dragging one envelope: an undo history of a hundred entries
for one bend, and — since every event names the last version an acknowledgement
reported — a hundred round trips that a hand outruns, so every frame after the
first names a version the owner has already moved past and comes back refused.
The picture is then snapped to the answer of the first frame, over and over,
which is a curve trembling under the hand editing it.

What is reported *as it goes* is what is not an edit: a `"view"` pan, a
`"selection"` sweep, a `"layer"` change, and a bound control's value. Those are
state a script follows now, not a document change, and none of them is
versioned.

**A multitrack reports itself whole, under two tags.** `"clips"` is every clip
as it now stands — `name track offset dur start label source` per clip — after
any gesture that placed one: a move, a trim, a track crossed, a block dragged
once a selection exists. What is reported is the multitrack and not what the
hand did to it, so a reader replaces what it holds rather than reconciling, and
one that handles a move alone is not left wrong by the first marquee. The
mixer's state travels apart, as `"tracks"` (`name label height mute solo gain
curves` per track), so a fader moved resends no clip.

The **edit-back payloads**:

| Tag | Arguments | Sent by |
|---|---|---|
| `"points"` | `t v shape curve` per break-point (`t` a double, `shape` an int, `v` and `curve` floats) | the `bpf` editor — one payload, whichever view drew the curve |
| `"notes"` | `start dur pitch velocity channel` per note (start and dur as doubles), the pitch in the roll's unit (hertz on a roll whose `axes.y.unit` is `"hz"`), or `id start dur pitch velocity channel` when the roll was given `note_ids` (`0` for a note the hand made) | the `pianoroll` view — MIDI notes edited |
| `"points"` (on a `pianoroll`) | `name time value shape curve` per break-point of every curve, a layer's `time` from its note's start | the `pianoroll` view — its automation rows or a note's curves edited |
| `"markers"` | `time label color` per marker | a **ruler** — the labelled points on the time axis, after one was added or removed by hand. The whole list every time, as the lists above do, so the owner replaces what it holds rather than reconciling. The time and the text are what it keeps; the colour is `""` for the theme's |
| `"spans"` | `start end label color` per span | a **ruler**: the named stretches of its axis (a multitrack's sections), after a hand moved an edge of one or accepted its card. The whole list, in the order the owner stated it, each span where the owner put it in that list: a hand on the ruler edits a span, and neither adds one nor takes one away |
| `"punch"` | `start end` | a **ruler**: where a recording is kept, after a hand moved one of its ends |
| `"change"` | `index time` | a **ruler**: a change of its tempo or its meter let go at `time`, after a hand carried it. `index` is its place in the axis' `changes`, as the owner stated them. The ruler draws it where the hand left it and settles nothing: the owner decides the beat or the bar it lands on and states the list again, also where it refuses |
| `"change_select"`, `"change_edit"`, `"change_remove"` | `index` | a **ruler**: a change of its tempo or its meter was clicked (the cursor goes to its time, with a `"locate"` of its own), double clicked or picked to be edited in the ruler's menu, or picked there to be taken away |
| `"note"` | `pitch velocity state channel` (ints; state 1 = press, 0 = release) | the `piano` keyboard played — MIDI-shaped, translatable 1:1 to note-on/note-off |
| `"range"` | `min max` (MIDI notes) | the `piano`'s visible range panned or zoomed |
| `"layer"` | `name` (`"placement"`, `"take"`, `"notes"`, `"points"`, and `points:1` for a second layer of one role) | the **edit layer** a press selected on a container that layers its contents. Sent only when it *changed*, so pressing twice on the same curve says it once |
| `"element"` | `id` (a string: the MEI `xml:id`; empty = the selection was cleared), then `mode` only for a modified press — `"toggle"` (Ctrl: the element joined the selection or left it) or `"extend"` (Shift: the selection reaches to it; the host keeps the two ends and the owner answers with the whole range, since only the model knows time) | a `score` page clicked — the engraved element under the cursor, tested against **the shape it is drawn as** (a glyph's or a fill's outline, a stroke's distance from its line, a notehead's oval) and, only where nothing is drawn under the point, within the hit slop of it; the staff's own lines take no slop. **A sounding element wins over anything drawn across it** (the ids the page named in `elements`), and only among those does the tightest box decide: a staff line is a hairline the width of the system, so by area alone it takes every note written on a line rather than in a space |
| `"enter"` | `at position staff` (the MEI `xml:id` of the sounding element whose **column** the press fell in on that staff, empty on a staff with nothing on it; the whole diatonic staff position pressed; the staff, its rank in its system, counted from zero) | a plain press on a staff of a `score` in note entry (`entry`) — on a line, a space, a note or a rest — an entry *requested*, since the host holds no score. It names a **place and not a note**: a staff position is not a pitch until something knows the clef and the key, and a duration is a choice nobody made by clicking, so both stay the driver's |
| `"text"` | `id string` (the MEI `xml:id` of a text of the page; what it now says) | a text of an `editable` `score` typed over where it is drawn and finished — a text edit *requested*, since the host holds no score: the page goes back to drawing what was engraved until its owner answers with a page that says it. Nothing is reported for a text taken up and left as it was |
| `"transpose"` | `id position` (the MEI `xml:id`; the whole diatonic staff position reached, from the staff's top line, positive = up) | a `score` element dragged up or down — a pitch edit *requested*, since the host holds no score. **Absolute**, so a resend is harmless and a re-engraved page needs no rebasing |
| `"focus"` | `1|0` (gained / lost) | the keyboard focus moved onto this widget or off it — a press or a Tab (a `/gui_set focus` is not echoed, like every other set). A **notification**, not a value: it is sent even from a bound widget, since a binding says where the widget's *value* goes. **The light controls take the focus and do not report it** (`button`, `toggle`, `slider`, `knob`, `number`, `choice`): their event stream is their value, read by a callback of one argument, and a notification of two would be an argument no such callback was written for. `text` and the editing views report it |
| `"menu"` | `verb` and, for an entry that holds a state, `state` (`1`/`0`) after it | **an entry of a menu was picked** — reported by the widget that carries the menu: the window for its menu bar, a button for its own, and for a context menu the widget whose `context` it is. A check reports its new state, the chosen one of a group reports `1`, an action reports the verb alone |
| `"select"` | the indices now selected | a `table`'s selection changed by a hand -- a click, Ctrl to add, Shift for a range (with `multiple`), or the arrows |
| `"activate"` | `index` | a `table`'s row double-clicked, or Enter on it |
| `"delete"` | the indices selected | Delete with the focus on a `table` given `deletes` -- **asked**: removing the rows is the owner's |
| `"open"` | `index 1|0` | a `table`'s **branch** unfolded or folded -- drawn at once, since which branches are open is a prop |
| `"check"` | `index 1|0` | a `table`'s row's **check** turned on or off -- drawn at once, and the row is not selected by it |
| `"sort"` | `column "up"|"down"` | a column header pressed of a `table` given `sort`. The host moves the mark and **asks**: ordering the rows is the owner's, who sends them back in the new order. A `files` chooser orders its own entries, and reports the order for an owner that keeps it |
| `"pick"` | `path` | a file chosen in a `files` chooser -- a double click or Enter on it |
| `"path"` | `directory` | a `files` chooser went into another directory |
| `"renamed"` | `path to` | an entry of a `files` chooser has another name: renamed, or moved into another folder |
| `"made"` | `path` | a file was made from a `files` chooser (its `new_file` tool), for its owner to open |
| `"dropped"` | `kind items place` | something a drag carried was let go over this element, which takes it there: `kind` says what it is (`"files"`, paths of the platform's filesystem; `"sources"`, an application's sources), `items` is what was carried and `place` where it was let go in the element's own terms, both as JSON (see "Drag and drop" below) |
| `"action"` | `name path` | one of a `files` chooser's `actions`, on a file |
| `"track_moved"` | `name before under` | a track of a `multitrack` carried by its header and let go: its name, the name of the row it is now right above (never one it holds, `""` after every row), and `1` when it was let go in the empty space under the stack, `0` otherwise. The owner says which folder that puts it in; carried back to where it was, nothing is reported |
| `"cancel"` | none | a **dialog** asked to go -- Escape while it is up, or its close mark. Reported from the dialog; freeing it is whoever defined it, since the host does not free a node a client made |
| `"collapsed"` | `1|0` | a **section** folded or unfolded by a press on its title strip — a `layout` carrying `title` and `collapsed` |
| `"split"` | one size per child of the strip, in logical pixels | a **divider** of a `split` row or column let go of: where it left the children, each one's extent along the strip. Sent once, at the release |
| `"wire"` | `src_box outlet dst_box inlet` (ports by name; a rate mismatch is refused at the gesture) | a patcher cord drawn `outlet -> inlet` |
| `"move"` | `index x y` (box index; canvas units) | a patcher box dragged — one payload per moved box, so the driver owns the geometry |
| `"curve"` | `owner port` | **a curve asked for** from the `multitrack`'s context menu: *Add Volume Curve*, *Add Pan Curve*, *Add Width Curve* or *Add Mute Curve* over a track or a box that has none over that port. The owner makes it (shown, with no points: its lane draws the port's value as a resting line, named in `resting`, and drives nothing until a point is put on it) and answers with the picture that holds it, as it answers a track added |
| `"locate"` | `position` (timeline units: a whole frame, as int64) | **the axis clicked** — a track's time ruler, empty track space, a roll's grid, or the content drawn on any of them: a window has one cursor, it is placed by a click that takes nothing (one on a multitrack's box selects the box and leaves it), and the transport is being seeked there. The host has already moved its own cursor (and, while the transport runs, re-anchored the sweep so the line carries on from there), so this says what to play from and not where to draw |
| `"undo"` / `"redo"` | — | a window shortcut (by default Ctrl+Z, and Ctrl+Shift+Z or Ctrl+Y). **Addressed to the window, not to a widget**: the id is the window's, the way `/gui_closed` names one. The host holds no history — the log lives with the document, but for a window whose `history` prop keeps its own, which takes these two itself — so this is a *request*, and the owner answers with the state that now holds, exactly as it answers a drag |
| `"activated"` | `1|0` (came back / put away) | **a window that carries `activation` came back or was put away**: it gained or lost the platform's focus, or its page was shown or hidden; in a dock, too, as its tab or its page is shown or put behind another, and as the keyboard comes to it from another panel. **Addressed to the window**, and said nothing of on its status bar, since it is no edit. What an owner checks its files on disk at, as a desktop program does when its window comes back |
| `"kept"` | `json` (`{name: state}`) | **what the window's widgets that keep with the document are left as**, by their names (the `remember` every widget carries, with `"with": "document"`), each state as the props a `/gui_set` takes: told when a gesture moved it, at its end (a release, a key, a wheel's notch, never a frame of a drag), and before a verb of the window's own, so a save writes the newest. **Addressed to the window**, and said nothing of on its status bar. The owner writes it with the document where the format has room for it and hands it back in the window's `kept` prop; the host keeps none of it |
| `"close"` | none | the **close mark** on the frame of a window that carries `ask_close` — or, on the desktop, Escape with nothing open. **Addressed to the window**, and reported as the menu bar's entry for it (`"menu" "close"`) when the bar has one. The window stays up: closing it is its owner's, who frees it once nothing is left to lose — at once, or after asking. A second close while the owner has answered nothing since closes the window anyway, so an owner that stopped answering cannot keep it open |
| *verb* | none | a key bound in the key table to a verb the host does **not** perform — `save` (Ctrl+S by default) or any name an application or a user bound (`"export"`, `"about"`) — or to one of the host's that nothing under the key took. **Addressed to the window**, as `"undo"` is. When the window's menu bar has an entry reporting that verb, the key reports that entry's pick instead (`"menu" <verb> [state]`, a check flipping included), and a disabled entry's key reports nothing |
| `"selection"` | `start len` (samples, always whole, as OSC **int64**: a float holds a whole frame only for the first 16.7 million, under six minutes of audio, and an int32 only for the first two billion, under twelve hours), plus `min max` where the sweep restricted the y axis too, and the text of its `sel_mask` where a `lasso` drew a shape; a trailing OSC boolean `true` marks release | a selection dragged on a timeline view; release confirms the span without moving the position cursor |
| `"sample"` | `channel frame value previous` — the frame as an OSC **long** (a float runs out of integers at 16.7 million, six minutes of audio, and a sample index is exact or it is the wrong sample) | one sample dragged on a navigable trace, under the `sample` gesture step. **Absolute and carrying its own inverse**, so the owner can apply it and undo it without having remembered anything. The host draws the held value over the picture, marked, and lets go when the edit is acknowledged — so an owner acknowledges *after* pushing the samples that now holds, or the old value blinks back |
| `"draw"` | `channel start <values blob> <previous blob>` — the two runs as little-endian `f32` blobs, the bulk convention `/buffer_setRange` and the clipboard already follow | one **stroke** over a navigable trace, under the `draw` gesture step. **One intent per stroke**, not per sample: what the hand did on the way is the pending drawing's business, and the owner gets the run it ended with — plus what it replaced, so the edit is invertible |
| `"paint"` | `start len low high mask` — samples as int64, hertz as doubles, and the cells as the JSON text of a `sel_mask` | one **stroke of a brush** over a time-frequency picture, under the `brush` gesture step: the cells it passed over, once, when the hand lets go. It selects nothing and the host draws nothing of it afterwards; what is done to those cells is the owner's |
| `"cut"` | `start len` (samples, as int64, the way `"selection"` reports them) | Ctrl+X over a selection. A cut is a copy and a removal: the **copy is the host's**, so the selected block goes on the clipboard first, exactly as Ctrl+C puts it there, and a view whose samples the host cannot read declines the cut out loud rather than removing what nothing holds. For `copies: "owner"`, the owner performs both phases from one request and removes only after publication succeeds. The removal is a **request**: the host owns no data, so the owner cuts and answers with what the document now is, and the length change a cut implies is the owner's to decide |
| `"copy"` | `start len`, as `"cut"` | Ctrl+C over a view whose owner copies (`copies: "owner"`): the copy is the owner's to make, and it puts what it made on the clipboard with `/gui_clipboard`. A cut over such a view emits one `"cut"` request; the owner copies and publishes successfully before removing the span |
| `"paste"` | `position kind json` plus one **blob** per bulk payload — the position in samples, a double | Ctrl+V. The clipboard travels *with* the request — it is the host's, so a block copied in one window pastes against an owner that never saw it. `kind` is the clipboard's (`text`/`elements`/`samples`/`spectral`/`buffer`), `json` the whole typed document, and the blobs are the payloads it names, interleaved little-endian `f32`. `position` is on the **timeline's** axis: the position cursor, or where a click left a selection of zero length when none is placed, and never the start of a selection swept elsewhere. An owner writing onto a clip converts it into the clip's own time |
| `"mix"` | the same as `"paste"` | Ctrl+Shift+V: a paste that **adds** the block onto what is under it rather than putting it in. Same payload, its own word, so an owner that has no mix declines it rather than inserting by mistake |
| `"refused"` | `verb reason` | the host could not do its own half — a copy whose source it cannot read (a peak overview, a live view), a paste whose payload did not travel, a **stroke where the samples are not drawn one by one**. Said out loud, because a key or a pencil that silently does nothing teaches that it sometimes does not work |
| `"view"` | `start len` (samples, doubles, since a window's edge falls between two), or `x y zoom` on a `plane` | the navigation window zoomed or panned — the timeline group's shared window, or a 2D workspace's plane |
| `"view_y"` | `start len` | the vertical display window zoomed or panned. `0, 1` is the whole axis; an **amplitude** axis may be opened **past** it — down to a start under 0 and a length over 1, up to four times the domain — because a floating-point signal can sit above full scale and a view clamped to ±1 draws the part that matters flat against its own edge. A **frequency** axis cannot: there is nothing above Nyquist to open onto |
| `"view_x"` | `start len` (0..1) | an element's **own** horizontal window zoomed or panned — a navigable `spectrum`'s frequency axis, which is in no navigation group (a group's shared window reports `"view"`) |

**A gesture that moves nothing says nothing.** An axis pressed against a bound — zoomed all the way out, panned to the end, or down at the resolution of what it measures — goes on receiving wheel steps and drag motion, and reports none of them: `"view"`, `"view_x"` and `"view_y"` are emitted when the window actually moved, never once per notch. A script counting events is counting movements.

**The keys are a table.** No element names a key: an element performs **verbs**, and the host's key table says which chord asks for each — one table per host, like its theme, set by the defaults, then `[gui.keys]` in the config (the user's, then a project's), a `--keys <file.toml>`, and `/gui_keys` at run time, each overlaying the one before. A key reaches a verb in one order, the same on the desktop and in a page: an open list takes the keys that walk it and every bare letter, but a **command chord** bound in the table — Ctrl or Alt held, or a function key — closes it and runs, as a key equivalent does while a platform's menu is open; Tab walks the focus ring; Escape asks an open dialog to go; the **focused element** reads the raw key — a field types the letter and keeps its own editing chords (Ctrl+C/X/V/A, and Ctrl+Z/Y over its own history, so a document is not undone in the middle of a word), a list walks on the arrows, a focused control's Space presses it (a tool, a verb's or a `flat` button, takes no focus) — and only what it declined is looked up in the table, so a field holding the focus does not take Ctrl+S or Ctrl+O away from the program. The verb is then offered to the focused element, to the element **under the pointer**, to the window's **`main`** element, and to the window; a verb none of them performed goes to the window's owner (the *verb* row above). **A window may name scopes** (its `keys` prop): a scope is a sub-table of the key table — `[gui.keys.note_entry]`, a nested object on `/gui_keys` — and in a window that names it, its chords are read before the table's own rows, the last scope named first. That is how an application's mode has keys of its own: the score editor's window names `score` (`N` enters note entry) and, in note entry, `note_entry`, where the letters are pitches though `E` is the host's `split` everywhere else. **A scope is the application's, and its window brings it**: the window's `verbs` prop declares each scope's verbs, their default chords and the words a key sheet shows them with, and the host lays them into its table under what the user bound — whenever the window arrives, so a config's `[gui.keys.note_entry]` read at launch still wins. The host knows its own verbs and the few every editor has (`undo`, `redo`, `save`), and no application's. Escape, with no dialog up and nothing focused that takes it, is looked up in the window's scopes before the front's own close. Tab cannot be bound, nor Escape outside a scope, and a chord is spelled with `Ctrl`, `Shift` and `Alt` and a key name. **`Ctrl` is the platform's command key**: Command on a Mac — where a file may also write it `Cmd` and a menu shows it so — and Control elsewhere, for a key and for every gesture this page qualifies with Ctrl alike; the key left over (Control on a Mac, the logo key elsewhere) is one the host has no name for, and a key pressed with it reaches nothing. The key name is a character, `Space`, `Delete`, `Backspace`, `Enter`, `Home`, `End`, `Up`, `Down`, `Left`, `Right` or `F1` to `F12`, case-insensitive; a letter's Shift is part of the chord (`Q` is not `Shift+Q`), a punctuation character's is not (`?`). A menu entry whose verb is bound shows the chord at the right of its row, and **F1 shows the window's keys**: a sheet in the middle of the window listing every key in force there and what it does — a section per scope the window names, the one read first at the top, then the table's own rows, a chord a scope takes over listed only where it holds — which the sheet's close mark and Escape take down, and nothing else does. The host's own verbs read in words (`redo` is *Redo*), an application's in the words its `verbs` gave them, and any other as its name (`select_all` is *Select all*). F1 needs no chrome: a window with no menu bar has the sheet as every window has. A page receives only the keys the browser lets through: Ctrl+N, Ctrl+T and Ctrl+W, among others, are the browser's own and never reach a canvas, so a binding meant for both fronts avoids them.

| Verb | Default | What the host does |
|---|---|---|
| `undo`, `redo` | Ctrl+Z; Ctrl+Shift+Z, Ctrl+Y | nothing itself: reported to the window's owner (`"undo"`, `"redo"`) |
| `save` | Ctrl+S | nothing itself: reported (`"save"`) |
| `play` | Space | plays the take under the pointer (or the window's one take) and stops what is playing; over no take the window's owner is told, which is how a multitrack plays |
| `loop` | L | switches the take monitor's loop, said on the status bar and told to the owner |
| `to_start`, `to_end` | Home, End | the position cursor to the start or the end of what is under the pointer, and the view to it where it is out of sight (in an application's window, where its preferences say so) |
| `cursor_back`, `cursor_forward` | Left, Right | the position cursor of what is under the pointer a step to that side, a selection let go at its edge there: a pixel, or a sample where one is wider, and faster the longer the key is held, up to half the view a second; the view follows as for `to_end` |
| `select_back`, `select_forward` | Shift+Left, Shift+Right | the selection's moving edge a step to that side, from the position cursor where nothing is selected, reported as a sweep is: under way while the key is held, and let go once it is up |
| `view_all` | R | every navigable view of the window back to its whole extent |
| `zoom_time_in`, `zoom_time_out` | Ctrl++, Ctrl+- | every navigable view a step closer or farther in time, about the position cursor where the view shows it and about its middle otherwise |
| `zoom_height_in`, `zoom_height_out` | Alt++, Alt+- | every view's vertical a step closer or farther: a multitrack's rows taller or shorter, any other's vertical window about its middle |
| `copy`, `cut`, `paste`, `mix` | Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+Shift+V | a block of clips or notes through the host-wide clipboard, by the view that holds it; over a view of samples, the selected span (`"cut"`, `"paste"`, `"mix"` above) |
| `quantize`, `split`, `join`, `delete` | Q, E, J, Delete and Backspace | the held clips of a `multitrack` or the selected notes of a `pianoroll` (see their rows) |
| `keys` | F1 | the window's key sheet, over the window until its close mark or Escape |
| `opfs` | — | in a page, the files it keeps (its origin's private file system), over the window, to be managed: a `file_dialog` whose `mode` is `manage`, the host's own, which no owner hears from and which is freed as it closes. A window's files are the disk's, so a native host offers no such verb |

Edited data flows as a **payload, never a new address**: the `/gui_*` family does
not grow per widget.

### The clipboard, and who may read what

Ctrl+C, Ctrl+X and Ctrl+V over a selection split exactly where the host's
authority does, and the split is worth stating because it is the same one
everything else in this chapter follows.

A **copy is a read**, so the host does it: it takes the selected span out of the
samples it can *read* and puts it on its own clipboard, typed, carrying the
rate it was taken at. A source the host cannot read — a peak overview has
no samples behind it, a live view has no addressable past — **declines and says
so** (`"refused" "copy" <reason>`), because a block of silence on the clipboard
is the one answer worse than no.

**An owner may copy instead** (`copies: "owner"` on a `signal`): the copy
leaves as a `"copy" start len` event and the owner puts what it made on the
clipboard with `/gui_clipboard`. A cut emits one `"cut"` request: the owner completes the copy and publication before removing the span. The
audio editor does, because a take is the server's: it copies the span on the
server into a buffer of its own and the clipboard names that buffer (the
`buffer` kind), so a cut of minutes sends no samples across the wire, and a
paste on the same server copies it again there into a take of the pasting
editor's own. The application exchange owns that immutable buffer independently of the source window. Its document includes `location: {connection, generation, publication}`; a buffer number alone is insufficient. Replacement releases it after pending paste readers finish. The audio editor accepts references from its own live exchange and refuses other server connections or expired publications.

Typed publication updates the system-text mirror along with the host document. In a page the system's clipboard is the browser's: a copy writes it as it is made, Ctrl+V pastes the text the browser's own `paste` carries (no permission asked), whole and as one edit, wherever the keyboard is (a window's canvas, a dock's pane, a text widget being typed into), and a paste from a menu reads it first, which a browser may ask the reader to allow -- where it is refused, the host's own is pasted. A page has no primary selection, so a middle click pastes the host's own. A refresh preserves the typed document and its blobs while that mirror is unchanged. New external system text is always text, even if it looks like a clipboard JSON document; it cannot recreate a remote buffer lease. A page uses the same host exchange without system clipboard access. An application's remote lease is reconciled on its next clipboard action, so no polling is needed and at most one otherwise unused publication is retained per endpoint.

A **cut, a paste and a mix change data the host does not own**, so they leave as
the `"cut"`, `"paste"` and `"mix"` events above and the owner answers with what the
document now is. A paste carries the clipboard **with** it rather than the
owner keeping one of its own: the clipboard is the host's precisely so that a
block copied in one window can be pasted in another, against an owner that never
saw the copy.

The audio editor applies this compatibility contract:

| Contents and destination | Paste | Paste mixed |
| --- | --- | --- |
| Complete `samples`, matching channels and rate | Insert a destination-owned block at the cursor | Add onto existing frames, clipped at the file end |
| Live `buffer` publication, same exchange, matching channels and rate | Copy on the server into destination-owned samples and insert | Copy destination frames into a new buffer, then add the published buffer |
| Matching channels, different positive sample rate | Preserve source rate; the parts list reads it at its rate ratio | Refuse; no implicit resampling |
| Different channel count | Refuse; no implicit conversion | Refuse |
| Remote buffer on another connection/incarnation, missing owner or expired publication | Refuse; no automatic cross-server sample transfer | Refuse |
| Text, elements, spectral contents, malformed or incomplete sample payload | Refuse with a reason | Refuse with a reason |

Insertion uses the position cursor and leaves no selection. It does not replace an unrelated selection. Mixing keeps the file length and the existing selection; a cursor at or after the end refuses. Cut cannot remove the entire file under the editor's existing nonempty-take rule. A pasted buffer's history uses the existing resident limit and float-WAV spill/restore mechanism on disk or OPFS; replacing the clipboard does not remove destination history.

**Which view answers** is the one under the pointer, since a selection is
already where the pointer has been — and, when the pointer is over none of them,
the view carrying the window's most recent selection. That fallback is what a
sweep to the first or last sample needs: it leaves the pointer in the window's
margin, or off the window altogether, with the selection plainly drawn on
screen. A paste needs no span, since it lands at the position cursor, so with
the pointer over nothing (a paste from the menu) it goes to the view the most
recent selection **or cursor** was put on, and to the window's one take when
there is no such view.

**Playing a selection is not a clipboard operation**, and the distinction is
worth keeping: looping it moves no data at all. The loop region is group state —
`playhead_loop_start`/`playhead_loop_len`, on every widget with a time axis — and
what sounds is the server reading the samples it already holds. A copy is for
carrying a block somewhere the samples are *not*.

The clipboard is one **typed document** — `text`, `elements`, `regions`,
`score`, `events`, `samples`, `spectral`, `segments` or `buffer` — and its bulk rides *beside* it as blobs rather than inside it as
base64, which is the same rule every other large payload here follows. A
`samples` block is never resampled in transit: resampling is an edit, and an
edit is something an owner performs and logs.

**A block of notes travels in the `text` kind**, holding the flat
`start dur pitch velocity channel` array a `/gui_set notes` takes — the host's
own vocabulary for a roll, so a block it copied is a block it can describe. That
is also what keeps it portable: a string is the one thing that crosses a system
clipboard on every platform. Pasted, it is written onto the addressed roll as an
ordinary `setmembers` — the very edit a drag on a note makes — so a paste is one
entry on the edit stack and one undo takes the whole block back. **The three
verbs are one mechanism**: what a copy puts on the clipboard is what a paste
places, whether the roll pasted it itself or the window asked the owner to. A
paste onto a view that holds no notes is refused with the reason, as is a
`samples` block, whose owner has to write it.

**A roll whose owner holds events asks it instead** (a roll given `joins`): a
note is more than its box, and the copy carries its keys, its curves and its
joins as the **`events`** kind, `sequence` (an event sequence of its own, its
tempo and its format with it) beside `notes`, the flat array above. So a paste
into another roll of the owner's keeps the whole note, said in the format of the
sequence it lands in, and a roll that holds notes alone pastes the boxes.

**A `score` page asks its owner for all three**, since an item's drawing is not
what the item is: `"copy"` and `"cut"` go with nothing beside them, over what is
selected, and the owner puts the passage on the clipboard as the `score` kind, a
sheet of its own; `"paste"` carries the document (`"paste" json`), and is
refused in the host where the clipboard holds another kind. Where it lands is
the owner's: a page has no position on a time axis to name.

**A continuous control copies its value** (`knob`, `slider`, `number`, with
the focus): Ctrl+C puts the value on the host-wide clipboard as text, which
crosses to the platform's, and Ctrl+V reads a number from text (a comma reads
as a point) and lands it inside `min..max`, on the `step`, delivered as a
hand's change — bound, or as its `/gui_event`. Anything else held (samples,
elements) is refused, naming the kind, with no conversion. In a window with
`history`, a paste is one entry of its order.

### Answering an event

An event is a **proposal**, not a fact. The host owns no data — a placement belongs to the arrangement, a sample to a source, a note to whoever holds the timeline — so what it emits is an edit for the owner to apply, and between the gesture and the answer there is a gap the host draws across. `/gui_ack` is what closes it.

The rule is one line on each side. The host stamps every event with a monotonic `seq` and keeps it *pending*. The owner applies what it can, pushes whatever state that left as ordinary `/gui_set`s, and ends the **same bundle** with `/gui_ack seq …`. The host then retires every pending edit at or below that stamp and adopts what arrived.

Three things follow, and they are the whole design:

- **There is no branch for a refusal.** *Applied verbatim*, *applied transformed* and *refused* are one message, because the value pushed is simply what the document now says — and a refusal is the previous value. An owner that snaps a placement to a musical grid, or declines an edit to samples a generator produced, says so by pushing what it actually has.
- **An unanswered edit is one the host waits on forever**, so the acknowledgement is sent even when nothing changed. Silence is not a refusal; it is a hang.
- **The stamp is what tells two gestures apart.** Without it an answer to one edit is indistinguishable from an answer to another on the same widget, which is exactly the case a host with an edit still in flight is in.

**The version answers a different question, and needs both directions.** `seq` says *which of my gestures is this an answer to*; `docVersion` says *are we talking about the same state*. That second one is what catches the document moving by a route that was never a gesture — a script editing the arrangement, a second editor, a re-render — which no record of the host's own edits can see. So the acknowledgement reports the version, the host remembers it, and the host names it back on its next event. An owner that finds an edit made against a superseded version **refuses it as stale and pushes the state that holds**, which needs no new path on either side: the host adopts it exactly as it adopts a snap, and the `reason` is what distinguishes *someone else changed this* from *not here*. Merging the two edits instead is deliberately not done — an edit-back payload is absolute *and* whole (a roll's `"notes"` is the list, not a diff), so applying a stale one would silently drop whatever arrived in between.

**Only a route the host never saw makes an edit stale.** The answers lag by construction — the host names the version it was last *told*, and it is told when an acknowledgement arrives — so an event naming a version the owner has already moved past is the ordinary case, not a collision: a drag reporting as it goes, a second gesture begun inside one round trip, a burst of events on any carrier slower than a hand. Those versions are the owner's own answers to this host, and they are applied. What refuses an edit is the document moving by a route no event produced: a script editing the arrangement, a second editor, a re-derivation, a history step. Both reference clients keep one *floor* — the version at which the last such change landed — and refuse an edit naming anything below it, and nothing else. **A report of what the hand is doing is never stale**: what it holds (`"marked"`, `"tracks_marked"`), a button's press, its release and the value that goes with them. It names no data, and it often follows the very act that moved the version. Refusing on the lag instead is refusing the hand for being faster than a poll loop, and it answers each refused event with a snap back to where the gesture started.

**What a control shows is decided by one rule, and nothing is filtered.** A control's value has three layers, and whoever writes it writes its own: the **hand**'s, while a gesture is open and after it until the owner has answered its last report; the **live** one, what the bus that drives its parameter (`reads`) carries; and the **stated** one, what the owner last said, by a `/gui_def`, a `/gui_set` or the sets of an answer. The first there is, in that order, is shown. So an answer to a step the hand has already moved past, or a push nothing asked for (stamp `0`), changes what is stated and not what is under the hand, and shows as the hand leaves; and the rest of the same bundle (a label, a range, another control) is set at once. The answer to the newest step is the one that settles the control.

**An answer that sets no value took the one reported.** That is what an acknowledgement alone means, so an owner that clamps, snaps or refuses a value sets what it has in the **same bundle**, every time, including for a step that moved nothing. The host reads the acknowledgement of a bundle first, wherever it rides, and its sets after. Over a parameter a bus drives the hand's value is heard and not written, so nothing is taken from it, and the control waits for one thing more: a reading of the bus made after the answer, since the one under way still carries what it did before.

**Only an owner that answers is waited for**, and it says so: **`answers`** on the window. Every application's window carries it. Without it (the default, a script that only listens) the hand's value is the value as soon as the hand lets go, or at each wheel notch, key and click, and any `/gui_set` moves the control at once. A bound control is the server's, not the owner's: what it wrote is its value, and an answer of the read-back that was asked before the last write is passed over, since it says what the write replaced.

**Each owner answers its own edits.** The stamps are one sequence for the host, and what is in flight, the version and the generations are kept for each owner: the host's applications, and each client that defined a window. An acknowledgement retires the edits of the client that sent it and no other's, and an event names the version of the document it goes to.

**A def drops what that widget had in flight.** A `/gui_def` over a tree the host already draws is reconciled rather than rebuilt, but an edit still pending against what it names is forgotten all the same, exactly as `/gui_free` forgets one: the def states what the widget now is, so an acknowledgement for an edit made against the old one is never coming, and holding it would keep the outbox open forever. An owner is not expected to acknowledge those.

The acknowledgement is a **verb rather than a property** because it is scoped to the conversation and not to the tree: `seq` is per client, so two clients driving one window would collide on a single prop, and it does not round-trip, which a property here has to. It rides in the bundle of the value pushes, so the host never retires an edit and draws before the state that edit produced has arrived.

### A parameter: one value that several props name

A control has a value of its own. Where two widgets stand for one thing, or a
script writes what a hand also moves, the value is **declared** instead, and the
widgets name it:

```json
{"type": "window",
 "params": [{"id": 50, "value": 0.5, "min": 0.0, "max": 2.0, "label": "level"}],
 "children": [
   {"id": 10, "type": "knob",   "value": {"param": 50}},
   {"id": 11, "type": "slider", "value": {"param": 50}},
   {"id": 12, "type": "signal", "view": "trace", "buffer": 0, "max": {"param": 50}}]}
```

`params` is a list at a def's root: each has an `id`, in the one space widget ids
share, a `value`, and what it is beside it: `min`, `max`, `curve`, `warp`,
`step`, `default`, `label` and `reads` (the control bus that drives it).
**While a bus drives it** every view stands where the bus is, read every frame as
a meter reads one; a hand on any of them reports as ever and every other view
follows the hand, and a `value` set on it waits under the bus, until `reads` is
set to `-1` or `null`, which name none. A window's list is set whole with
`/gui_set <window> params <json>`, its tree standing: a parameter that stays
keeps its value and the hand on it, and one no longer listed goes once nothing
names it. A root
of type **`params`** holds nothing but the list, for parameters that belong to no
window. Any prop that takes a scalar may then hold `{"param": id}`, inside `axes`
too:

- **A control whose own value names it is a view of it** (a `value`, a `choice`'s
  `index`, a `curve`'s `points`, and each control of a `multitrack`'s headers,
  by its `params` prop). A hand there writes it, and every other view
  and reader follows in the host, with no round trip. What the control does not
  state itself is the parameter's, so two views cannot disagree about the travel.
- **Any other prop reads it**: a stack's `index`, a plot's `max`, the axis'
  `view_start`. A set of such a prop, or a hand that moves the view it belongs
  to, writes the prop and not the parameter, which sets it again as it next
  changes. Nothing cascades: what a parameter sets is a prop, never another
  parameter.

**It reports under its own id**, whichever view the hand is on: `"begin" writer`
as a gesture first changes it, its value at every step, as that view's own event
carries it, and `"end" writer` as the hand lets go (`writer` is the widget's id).
A press that changes nothing reports nothing. **A run of notches of the wheel, or
of arrow keys, is one gesture**: the first notch begins it and it ends once the
wheel has been still for a third of a second (a key, 0.7 s, which is longer than
one held down waits to repeat), so an owner that acts as the hand lets go acts
once. A double click's default, a paste and a figure typed are the three at once. A control that names no parameter reports
bare values under its own id, as ever.

**Its owner answers those reports or it does not**, as a window's does, and it
says so with `answers` on the parameter. A client sets it (`/gui_set 50 answers
1`) rather than writing it in the def, so a saved one runs with nobody to answer.

`/gui_set`, `/gui_query`, `/gui_bind` and `/gui_free` take its id, and a bind or a
set of `value` on a view is the parameter's. **Bound, it is the server's**: a
value a script sets is written to the server as a hand's is (a control of its own
only shows what it is set to), and what the server answers is what it shows. It goes when the def that declares
it is gone **and** nothing names it any more, so a window opened over another's
parameter keeps it; declaring an id again states its value and takes it over.
Freed by hand, its views are controls of their own where they stand.

### What a window ticks for

A window is drawn when something happens to it — a key, a `/gui_set`, a reply
— and **ticked** (about thirty times a second) only for what can change with
nothing to say so. Each reason is a need some widget declares, or a state of
the front, and `/gui_activity` names the ones in force:

| Reason | What declares it | Stops when |
|---|---|---|
| `animated` | A picture that follows the clock: a `canvas` shader, a progress bar with no value, a meter whose mark is still falling after its bus went. | The element stops moving on its own. |
| `fed` | A widget reading a bus, a level or a tap. A meter whose `bus` is negative reads nothing and declares nothing. | The bus is let go. |
| `playhead` | A view drawing a playhead from the device clock, or from a transport that rolls. A transport's changes are pushed to a host registered for notifications, so a stopped one is watched only for a moment after each push — a locate lands — and then not at all. | The transport stands. |
| `recording`, `fetching` | A take drawn as it fills; a download in flight. | The take stops; the samples arrive. |
| `timer`, `edge_scroll` | A tip or a held press waiting; a clip held against a lane's edge. | The gesture ends. |
| `read_back`, `node_tree`, `midi` | A control bound to the server (read back every 200 ms), a node tree (queried again), an element that reads MIDI. | The window holds none. |

A native host and a page name the same reasons for the same window, but for the two
only a native host's loop ticks for: `recording`, a take it maps as it fills,
and `midi`, a port it drains on the tick (a page is handed MIDI as it arrives).

**A tick draws only what moved.** Each element answers whether what it shows
changed, and a playhead whose counter stands is the frame already on screen:
a meter over a steady level, or a stopped transport during its moment of
watching, draws nothing. **A window that cannot be seen is not ticked** — a
native window the platform reports covered or minimized, or whose frames the
compositor has stopped answering for half a second (Wayland reports no
occlusion, and withholding frames is the sign it gives), a canvas scrolled out
of the viewport or in a tab in the background — and what it plays goes on;
it is drawn whole when it is seen again. A window of a host started `--headless`
counts as seen. **Closing a window lets go of
everything it ticked for.**

**A moving playhead is drawn at the display's rate.** While a visible window
ticks for `playhead`, each frame drawn asks for the next frame of its live
layers at once, so the presentation paces it — the vertical sync natively,
the animation frame in a page — and not the tick. A line moved by a 30 Hz
timer that the display does not follow stays on screen for two refreshes and
then three, which reads as a cursor stepping unevenly; a frame of the live
layers costs about a millisecond, so the window is drawn every refresh while
the transport rolls and not at all once it stands.

### The status bar

A host says things nothing was listening for. It refuses a stroke where a pixel
is more than one sample; it refuses a press on a body that draws a rendering
rather than the thing itself; and an owner answers an edit with a `reason` the
mechanism deliberately does not read. All of it used to be said into a log file
nobody has open, so a refused edit sprang back in silence.

The **status bar** is where it lands instead: a band along the bottom of every
window, drawn by the host as chrome. It is not a widget, it is not in the tree,
and **no line of it crosses the wire** — the host already knows what it just did
and what it refused, so asking a client to send that back would be telling the
host something the host said first. What goes in it is every `/gui_event` the
host emits that says something to whoever uses the window, read at the one place
an event is stamped and **written in the window's words**: a menu entry or a
key's verb by its label, a button by its label, a choice by the option chosen, a
toggle as on or off and a knob, a slider or a number with its value, each named
by its `tip` where it has one and by its `label` otherwise (a strip's mute,
drawn `M`, says "Mute on"). **An element's edit of its own structure is said
too**, by the label of the verb that made it ("Delete") or, where the hand made
it in the picture, in words ("Boxes edited", "Curve edited"), and never by its
tag and its payload. So the line is always the last edit's, and a refusal does
not stand over one that came after it. What is held or folded, the focus, a
press or a release, and a control with neither a tip nor a label leave no
line. Beside them goes every value that
leaves by a
**binding** instead — the one road that never passes through an event, so the
most direct control in a window used to be the one with no history — plus every
`reason` an acknowledgement carries. **Navigation is left out**: a `"locate"`,
a `"selection"`, a `"view"`, `"view_x"` or `"view_y"` goes to the owner and
says nothing on the bar, since the picture shows each as it happens, none is an
edit, and a line of one could only repeat a raw sample count or a fraction of
an axis. Consecutive lines from one widget with one
verb replace rather than stack, because a drag emits per motion and a log of
four hundred `"clip"` lines is a log of one.

The bar is **one line of sections**, never taller. The last thing done is
drawn in the warning colour when it reports a refusal and quiet otherwise, and
stands between two groups the window's owner fills (`status_items`, below):
its tools and places from the left edge, its readings and the buttons beside
them against the right edge, what the element under the pointer says and the
work in progress at the right end. **Clicking the last thing done opens the
lines kept over the bar**, newest at the bottom, a list that scrolls as every
list does and that nothing in is picked; the bar and the work under it do not
move. The band is chrome, so a press and the wheel are consumed there and never
reach the tree; and the tree is laid out in the window *minus* the band, so a
widget is hit on the pixels it was drawn on.

**`status_items`** is what the owner puts there: a list of sections, each an
object with a `key` and any of a `text`, an `icon` (a name of the icons the
host carries), a `dot` (a role of the theme the dot before the text is drawn
in: `success`, `warning`, `destructive`), a `verb`, a `tip` and a `side`,
`left` or `right` (the default). A section that names a `verb` is pressed as a
flat tool is and performs the verb as the window's menu entry naming it would,
on the focused element, the window's `main` or the window, reported to the
owner where none of them takes it; under a resting pointer it shows its `tip`
and the key the verb is bound to. One that names none only says something. An
owner sets the list again as what it says changes (a `/gui_set` of the
window's `status_items`, as an array or its JSON string); the order within
each group is the list's. **An element says its own** beside them, while it
holds the keys or is the window's `main`: a `code` view, the caret's line and
column (`caret`). The applications put theirs there too: the audio editor the
file shown's sample rate, bit depth and format (`sample_rate`, `bit_depth`,
`file_format`), the multitrack the rate it runs at and the bit depth of the
files it writes.

**Which sections a bar shows is the reader's.** A right click on the bar lists
its sections with a check each, the owner's by their `tip` (or their text) and
the host's own, the last thing done and what is under the pointer; what is
unchecked is hidden on every bar of every window whose section has that `key`,
kept by the host among what it remembers (beside the windows' sizes, in
`windows.json`), and no owner is told.

**What is under the pointer is said on the bar, and only there.** A view
says what the point under the pointer is -- a waveform or a spectrogram the
time and the value or frequency there, a plot its sample or bin, a roll the
note, a curve its value, a multitrack the curve under the pointer, a score
the element as the model that wrote the page says it (the display list's
`said`) -- and a control says its name and what it holds, in the words a
line of the bar says it when a hand moves it (`Mute on`, `Level 0.5`, its
`tip` before its `label`). No view writes a reading over its own picture:
what marks the point on the picture (a plot's hairline and dot) is the
view's, and the words are the bar's.

**The server's state** is one of the host's own sections (`server`), at the
bar's right end: the state of the server its window plays on, which is the
applications' engine for an application's window, whether or not the host has
a server, and the server the host is attached to for any other. It says its
sample rate, its average **DSP load** where it has a clock (`N% DSP`: the
audio thread's time per block against the time it has for it, which is not the
process's CPU; see `/server_status` in [`schemas.md`](schemas.md)) and how
many synths run, with a dot that warns past 80 % of the block budget -- read
from its `/server_status` reply, which the host asks of each once a second
while a bar on screen says it, and never while none does.
**Clicking it opens every figure of that reply over the bar** -- synths,
groups, UGens and defs loaded; the average and peak DSP load and the late blocks
("no clock" where the server has none); the rate the server was started at and the one its device is
measured to run at, and the
samples a disk stream starved -- a list that is read, said again as each
reply comes while it is open.

**In a dock, the bar is the dock's.** A window along the dock's bottom edge
(`dock_edge` `bottom`) that carries a bar is the dock's **footer**, and its
bar speaks for the pane with the keyboard, the server it plays on included: it
shows that pane's last thing done, its lines when clicked, its work in
progress and its sections, inside the footer's own (the footer's left ones
first and its right ones last, so what the application says stands at the
bar's edges), and what is under the pointer in whichever pane it is over. No
pane of that dock carves a band of its own, and a section of a pane's pressed
on the footer performs the verb on the pane. A footer that holds nothing is as
tall as one line of its bar, whatever `h` it declares. A dock with no footer
leaves each pane its own bar, and a window taken out of the dock carves its
own again.

A window that wants the pixels back says `status` false. It is **on by default**,
because a bar nobody turns on is a bar nobody hears from, and the refusals it
exists to show were already being said into nothing.

A **debug build of the host** shows a third kind of line there, in a colour of
its own: the host's notes about its own working — a key no element claimed, and
whatever else is instrumented — which are about the machine rather than about
the work. They are compiled out of a release build entirely, so nothing a client
sees or sends depends on them.


## The look: color and size roles

Everything the host draws takes its colors from one table of **color roles**
and its sizes from one of **size roles**, named by function. A table on the
wire (`/gui_theme`, `/gui_metrics`, a container's `theme` prop) or in the
configuration lays the roles it names over the ones in force; the values of
each, in both looks, are in the configuration chapter of the client's book.
The host has two looks, dark (the default) and light, picked by the reserved
`look` key, and every size role is generated at the density the reserved
`scale` key sets.

**Which look is in force is the reader's choice, and the host keeps it.**
Four verbs choose it from any window, whichever application holds it:
`theme_light`, `theme_dark`, `theme_system` and `theme_toggle` (the look not
drawn now). The host performs them itself, as it performs its key sheet: no
owner hears them, every window is drawn again in the look chosen, and the
choice is kept among what the host remembers, laid on again when the host
starts. A menu entry naming one of the three choices shows the one in force,
written by the host as its list opens, so every application's View menu
lists them (Theme) and says the same; a status bar's section names
`theme_toggle` for its switch. A script's `look` is the one in force until a
reader chooses again. **The system's** follows what the platform
prefers -- natively the desktop's settings portal on Linux and what the
windows are told on Windows and macOS, `prefers-color-scheme` in a page -- as
it changes; until the platform says, and in a headless host,
it leaves the look as it is. A host where nobody has chosen draws the look
its configuration names, as it always has.

### A theme by application

**In either table, a value that is itself a table is an application's**, and
it holds in the windows that name it in their `keys`: a theme is scoped as the
keys are, by the same names -- `audio`, `multitrack`, `notes`, `score`,
`editor`, or any an application of a script's gives its own window.

```json
{"accent": "#ff8c40",
 "multitrack": {"lane": "#101418", "lane_alt": "#141a20"},
 "editor": {"look": "light"}}
```

The multitrack's windows draw their lanes in those two colors and every
window has the accent; the code editor is in the light look whatever look the
rest of the host is in, since a look named for one application is not the
host's to change. A window that names several reads them in its order, the
last over the others, and one that enters or leaves a scope (a `/gui_set` of
`keys`) is drawn again in what it is now in. In a dock each pane draws in its
own application's tables, and the dock's own chrome in the host's.

**The host keeps the layers, not their sum.** From the first laid to the
last: the look in force, the theme in force and an application's own, the
configuration (`[gui.theme]`, `[gui.metrics]`), what a script sent role by
role, and the window's and the containers' own `theme`, `metrics` and `color`. Within a layer an application's table goes over the
host's; a later layer goes over both. So another look leaves every color laid
over it, a density leaves every size, and a role given up with `null` goes
back to what the layer under it says.

**A color may differ by look.** In a table of colors, the ones named `dark` and
`light` are no application's: they hold what is laid while that look is the one
drawn, applications among it (`{"dark": {"multitrack": {"lane": "#101418"}}}`),
over what the table around them says for the same windows.

### A theme is a file

A **theme** is a look as a whole, in one TOML file: a name, the look it is built
on, its colors and its sizes, and what differs by look. Every part is optional.

```toml
name = "Harbor"          # what a menu calls it; without it, the file's name
look = "dark"            # the look it is built on

[theme]                  # colors, in either look
accent = "#4cc7f2"
[theme.multitrack]       # one application's
lane = "#102a43"

[metrics]                # sizes, by the same rules
scale = 0.95

[dark]                   # what differs by look, an application's
playhead = "#ffd166"     # as [dark.multitrack]
[light]
playhead = "#b45309"
```

A flat table of colors is a theme too, its entries those of `[theme]`. Over
the wire a theme is the same table as JSON.

**One theme is in force at a time**, whole: another goes in its place and
nothing of the first stays. Each application may have one of its own over it.
One that names a `look` is drawn in it, and a look chosen after it goes under
it; one that names none holds in both.

**The reader's themes are the files of the `themes` folder** beside the
configuration (`~/.config/clausters/themes/` on Linux; in a page, `/themes` of
its storage). The host lists them after the looks in a menu that offers those,
and two verbs put one in force from any window, as the look's do:
`theme_use:<name>` in every window and `theme_here:<name>` in the application
of the window it is performed in, no name leaving none. The menu gives the
second in a list of its own, *This Application Only*. What they choose is kept.
A host started with `--theme <file>` starts in that one until another is chosen.
A script's (`/gui_style`) goes in the same place, holds while the host runs and
is given back with `null`.

The color roles:

| Family | Roles |
| --- | --- |
| Window chrome | `background`, `panel`, `text`, `text_dim`, `label_dim`, `status_bar` |
| Surfaces | `card`, `primary`, `primary_text`, `secondary`, `secondary_text`, `muted`, `toggled`, `hover_text`, `input`, `shadow`, `scrim` |
| Controls | `field`, `track`, `groove`, `groove_fill`, `handle`, `knob`, `knob_edge`, `knob_mark`, `dial`, `dial_mark`, `cap`, `cap_line`, `mute`, `solo`, `effects`, `sends`, `accent`, `accent_dim`, `hilite`, `hover`, `text_disabled`, `popup`, `separator` |
| Data traces | `trace`, `trace_bright`, `trace_body`, `trace_signal`, `trace_loudness`, `trace_guide`, `point` |
| Frames | `frame`, `view_frame`, `frame_info`, `frame_plot` |
| View fields, lanes and grids | `view_field`, `lane`, `header`, `lane_alt`, `channel_divider`, `grid`, `grid_line`, `baseline`, `plate`, `focus` |
| Navigation chrome | `selection`, `playhead`, `cursor`, `ruler_text`, `ruler_line` |
| Placed objects | `object_fill`, `object_edge`, `box_fill`, `box_text`, `value_fill`, `port_strip`, `port`, `cord`, `cord_control`, `cord_init`, `live` |
| Notes and events | `note_fill`, `note_edge`, `voice_2`, `voice_3`, `voice_4`, `selected_fill`, `selected_edge`, `velocity`, `osc_markers`, `flag`, `trigger`, `warn` |
| States | `success`, `warning`, `destructive` |
| Meters | `meter_field`, `meter_low`, `meter_mid`, `meter_high`, `meter_clip` |
| The keyboard | `key_white`, `key_white_dim`, `key_black`, `key_pressed`, `key_pressed_black`, `key_inactive`, `key_inactive_black`, `key_gap`, `key_label`, `key_label_dim`, `key_overview`, `key_overview_active`, `key_overview_black` |
| The series palette | `series_1`, `series_2`, `series_3`, `series_4` |
| Code | `syntax_keyword`, `syntax_control`, `syntax_name`, `syntax_function`, `syntax_type`, `syntax_number`, `syntax_string`, `syntax_regexp`, `syntax_comment`, `syntax_operator`, `find_match`, `find_current`, `bracket_match`, `bracket_mismatch` |

A control follows the accent: a table that names `accent` colors `handle` and
`knob_mark` with it, and one that names `accent_dim` colors `groove_fill`,
unless that table or one laid under it gave them a color of their own.

The design system the look is specified from names some of them otherwise,
and a table may write its names: `foreground`, `card_foreground` and
`popover_foreground` are `text`, `popover` is `popup`, `muted_foreground` is
`text_dim`, `border` is `separator`, `ring` is `focus`, `accent_foreground` is
`hover_text`, `primary_foreground` is `primary_text` and
`secondary_foreground` is `secondary_text`. Its `accent` is the host's `hover`:
the host's own `accent` is the color that carries a widget's function.

The size roles, in logical pixels (the `_scale` roles are glyph scales, the
`type_` ones pixels to the em):

| Family | Roles |
| --- | --- |
| Spacing | `pad`, `gap`, `margin`, `indent`, `gap_xs`, `gap_sm`, `gap_lg`, `gap_xl`, `seam`, `panel_inset` |
| Controls | `control_h`, `row_h`, `track_thick`, `handle_thick`, `handle_grip`, `track_radius`, `handle_radius`, `knob_rim`, `knob_line`, `box_side`, `knob_d`, `dial_d`, `dial_sm_d`, `cap_w`, `cap_h` |
| Chrome | `ruler_h`, `status_h`, `ruler_w`, `header_w`, `panel_h`, `divider_w`, `focus_ring`, `trace_w`, `point_radius`, `plate_radius`, `hit_slop`, `grip_w`, `tick_h`, `tick_label_top`, `tick_v`, `tick_label_gap`, `note_radius`, `label_gap`, `tick_gap` |
| An application's parts | `keyboard_w`, `osc_lane_h`, `time_ruler_h`, `marker_lane_h`, `change_lane_h`, `span_lane_h`, `overview_h`, `tempo_w`, `signature_w`, `grid_w`, `fader_h`, `fader_min_h`, `mixer_h`, `strip_w`, `master_w`, `meter_w`, `header_meter_w`, `panel_w`, `panel_wide_w`, `palette_w`, `view_h`, `view_lg_h`, `dialog_list_h`, `sidebar_w`, `slider_w`, `caption_w`, `form_caption_w` |
| Text | `text_scale`, `label_scale`, `caption_scale`, `micro_scale`, `clock_scale`, `symbol_scale`, `symbol_lg_scale` |
| The type scale | `type_xs`, `type_sm`, `type_base`, `type_lg`, `line_xs`, `line_sm`, `line_base`, `line_lg` |
| Radii | `radius_sm`, `radius_md`, `radius_lg`, `radius_xl` |
| Elevation | `shadow_xs`, `shadow_md`, `shadow_lg` |
| Spacing per component | `bar_h`, `bar_inset`, `footer_h`, `footer_inset`, `panel_grip`, `tab_w`, `tab_inset`, `tab_end`, `tab_close`, `menu_title_x`, `menu_title_y`, `menu_inset`, `menu_item_x`, `menu_item_y`, `menu_w`, `submenu_w`, `menu_mark`, `menu_max_w`, `menu_aside`, `card_x`, `card_y`, `card_w`, `card_gap`, `card_doc_h`, `tip_x`, `tip_y`, `tip_end`, `tip_offset`, `tip_arrow`, `tip_key_gap`, `kbd_h`, `kbd_x`, `dialog_inset`, `dialog_gap`, `dialog_w`, `dialog_wide_w`, `dialog_large_w`, `dialog_large_h`, `dialog_margin`, `alert_w`, `popover_w`, `dialog_title_gap`, `alert_title_gap`, `dialog_close`, `check_w`, `check_radius`, `check_gap`, `switch_w`, `switch_h`, `toggle_x`, `section_inset`, `list_row_h`, `button_h`, `button_sm_h`, `button_xs_h`, `button_lg_h`, `button_x`, `button_gap`, `field_h`, `field_x`, `field_y`, `text_area_h`, `label_to_field`, `badge_h`, `badge_x`, `scrollbar_w`, `scrollbar_inset`, `split_grab`, `zone_inset`, `icon`, `icon_sm`, `find_h`, `find_field_h` |
| Motion | `motion_slide` |

## Menus, tips and what every widget carries

### The popup layer

What opens **over** a window's tree is the host's, not a widget's: a chooser's list, a menu and its submenus, a tip. One stack of lists per window, and **one function places all of it** — the same one the frame draws with and the press hit-tests with, so a row is hit where it is drawn.

A list is placed inside the **work area** — the window minus the host's own bands, the status bar and the menu bar — so it never runs under either. It hangs under what opened it, or over it where there is no room below; a submenu opens beside its row, to the left where the right has no room; a context menu opens at the pointer and turns away from an edge. A list is as wide as its widest entry (a chooser's is never narrower than its field) and is held inside the far edge; what is taller than its place **scrolls**. It is placed again at every frame, so a resize or a pan moves it with what it hangs off.

A list is **modal** and takes every input while it is up: a press on a row picks it and a press anywhere else closes the stack and goes no further; the wheel scrolls the list under the pointer; pointer motion lights the row under it and repaints the window; and the **walking keys** — the arrows, `Home`, `End`, `Enter` or Space, `Escape` — walk it. Those keys are the standard ones and are not bindings, since nothing else is listening while a list is open. `Escape` closes one list, and with none open it is the front's own again.

### Drag and drop

**A drag that takes something from one element to another is one mechanism in the host, the carry**, whichever elements give and take it. An element that gives one -- a `files` chooser's entry is the first -- starts it once the pointer has moved a few pixels from the press, so a press that barely moves is the click it always was. From there the host holds it: a **proxy** follows the pointer on the popup layer, over every element and every pane of the dock (the icon and the name of what is carried, and how many past one), and at every move the element under the pointer is asked whether it takes the carry there. One that does marks the place it would go (a folder's row, where a box would land) and the pointer is the grabbing hand; over anything else the pointer refuses (`no-drop`) and nothing is marked. Letting go over an element that takes it hands it there, which reports `"dropped" kind items place` to its owner, or asks it in its own conversation, as a chooser asks a move of its entries; letting go anywhere else, or `Escape` while the button is down, ends it with nothing done. The host moves no data and decides nothing: a carry is its **kind**, a word of this list, and its items, and the act is the owner's.

| Kind | Items | Given by |
|---|---|---|
| `"files"` | the paths, as strings of the platform's filesystem (a page's own storage in a tab) | a `files` chooser's entry, with the selection it is in |
| `"sources"` | an application's sources, in its own terms | an application's list of its sources: a `table` given a `carry` |
| `"tracks"` | the tracks' ids | the multitrack's list of its tracks, whose own `table` takes them |

**A carry from outside the host's windows.** Files dragged in from the desktop's file manager onto a window, or onto a page's canvas, are a carry of `"files"` like one from a chooser, offered to the element under the pointer at every move and handed to it where they are let go; the platform draws what follows the pointer, and is told whether the place under it takes them, so its own pointer says whether a drop would do anything. A page reads only each file's media type while it moves, so the files are judged by it (named by their type, as `dropped/1.wav`) until they are let go; then, under their own names, they are copied into the page's storage, in the folder `/dropped/` beside whatever is there (never over it), and dropped as those paths. A file whose type the browser does not say is taken until its name is known.

**What takes a carry.** **Any widget that declares it in its `takes`** takes a carry of that kind, the files all passing its filter, anywhere over it: the host marks it as the place, with a tint and a line of the selection around it (the look a chooser's folder has), and let go it reports `"dropped" kind items null`. Of the widgets under the pointer the innermost that declares it is the target, a window among them (over its empty space too: a pane with nothing open), and only the named widgets take a drop: nothing else in the window does. An element that takes a carry with a place of its own, below, is asked first and keeps its answer. **A window's `takes` is also read over the tabs of the dock's panel that shows it**: the gap where a new tab would go is marked across the bar (before the first tab whose middle is past the pointer, or after the last), and let go the window reports `"dropped" kind items {"tab": i}`, `i` that gap's index among the panel's tabs; over the tabs of a window that declares nothing a carry is refused. A `code` element takes `"files"` over its text: the caret is drawn where the paths would go, and let go they are inserted there as plain text, one a line, as a paste is (one step of its history), each relative to its `base` for a file inside it and absolute for any other. A `files` chooser with `cut` among its `tools` takes its own entries over a folder, and asks the moves; with `paste`, it takes files from outside the folder it shows, as many as are carried, over the folder under the pointer (the one a file under it is in, or the folder shown under the last row), and asks a copy of each there, one after the other, under its own name or, where an entry has it, the name a paste gives a copy. A `multitrack` takes `"sources"` (each item `{"source", "seconds"}`, the length drawing the box where it would land) and `"files"` that are sound or MIDI files, anywhere over its tracks: while it is over them each item is drawn where it would land, the first on the track under the pointer and each further one on the track below, at the time under the pointer snapped as a box's move is; let go, it reports `"dropped" kind items {"at", "track"}`, the time in seconds and the track by its name (`null` under the last track, where the owner makes one). **A `table` with `drops`**, a kind, takes a carry of it between its rows: the gap nearest the pointer is marked with a line, and let go it reports `"dropped" kind items {"row"}`, the index of the row it lands before (their number for after the last), so its own rows are put in order by its owner. **A `table` gives one** when it has a `carry` (`{"kind", "items", "icon", "name"}`: the kind, one item per row -- the row's index where there are none --, the icon the proxy shows and the column whose cell names it): a row pressed and dragged carries the selected rows' items, or the one pressed alone when it is not selected, and a press on a row of a selection of several keeps the selection until the release, so they go together.

### Menus: a tree of entries, in three places

A menu is a **prop value**, not a node of the tree — it is never laid out, it opens over the window. It is a JSON array of entries, and on the scalar wire (`/gui_set`) that array as its string, like `theme` and `points`:

```json
[{"label": "Open", "verb": "open"},
 "-",
 {"label": "Loop", "verb": "loop", "checked": false},
 {"label": "View", "menu": [
    {"label": "Waveform", "verb": "wave", "group": "view", "checked": true},
    {"label": "Spectrogram", "verb": "spec", "group": "view"}]},
 {"label": "Export", "enabled": false}]
```

| Entry | What it is | A pick |
|---|---|---|
| `label` (and `verb`, the label when it names none) | an **action** | reports the verb |
| …with `checked` | a **check** | flips it, and reports the verb and the new state |
| …with `group` | **one of several**: the entries of one list sharing a group | turns this one on and the rest of its group off, and reports the verb and `1` |
| …with `menu` | a **submenu**: a list of its own, opened beside the entry | opens it |
| …with `recent` | an **Open Recent**: a submenu the host fills as the list opens, with the files used recently whose extension is one `recent` lists (every file for an empty list), the latest first and at most ten, each called by its name with its folder `aside`, then **Clear Recent Files**; a disabled **No Recent Files** when there are none. `"recent": "projects"` lists instead the projects the host has been in (each folder it went to, `/gui_project`), named and cleared the same way (**Clear Recent Projects** lets go of them as projects, and they stay among the folders used) | opens it; a file reports `open_recent` and its path, a project `open_recent_project` and its folder, and the clear lets go of those files and reports nothing |
| …with `midi_inputs` | the **MIDI inputs there are**: a submenu the host fills as the list opens, **All Inputs** and then each one by name, the one its verb's action reads (`value` in `actions`, empty for all) marked, and named with `not connected` `aside` when it is not there | opens it; an input reports the verb and its name, empty for all |
| …with `midi_outputs` | the **MIDI outputs there are**: as `midi_inputs`, its first row the text given, for what plays out of none of them | opens it; an output reports the verb and its name, empty for the first row |
| the string `"-"` | a **separator** | nothing |
| a bare string | the shortest action: its label is its verb | reports it |

Every entry also takes `enabled` (a disabled entry stays in its list, drawn at half strength, and is not picked), `icon`, drawn before the label: the name of an icon the host carries or one character (see below), and `aside`, what the entry says beside its label, smaller and quieter and cut first (a recent file's folder after its name), and `short`, the entry in a word or two: a `button` whose `menu` holds a choice of the window's `actions` shows the `short` of the one in force (its label where it has none) in place of its own `label`, which it keeps where none is.

**A list is drawn and walked as the design system's menu.** It is a card of the `popup` ground with rounded corners (`radius_md`), a faint ring and a shadow (`shadow_md`; a submenu's `shadow_lg`), its entries inside an inset (`menu_inset`), each a line high with its own inset (`menu_item_x`, `menu_item_y`); the entry under the pointer or the keys, and the one whose submenu is open, stand on a rounded `hover` fill. A check or a radio entry shows a check mark in a gutter that puts every label of its list at `menu_mark`; an icon stands in the same gutter. An entry's key is written at its right in the small size of the type scale, spaced wide; a submenu's entry ends in a chevron. A separator crosses the whole list. A menu is at least `menu_w` wide (a submenu `submenu_w`) and at most `menu_max_w`, past which a label is cut, its aside first. The keys walk it as a menu bar is walked: Up and Down (wrapping), Home and End, Right into a submenu and Left out of it (or, on a bar's list, to the next title), Enter or Space to pick, Escape a level at a time, and a letter to the next entry whose label starts with it (a word typed within a second finds the entry it spells). A pointer crossing other rows on its way to an open submenu does not take them for a moment, so a submenu can be reached diagonally.

**An element's own context menu ends with its owner's list.** A `signal`, a `notes` roll, a `score` page and a `table` given `item_menu` (a menu, in a menu bar's entries) open it with the secondary button: a roll holds the note under it as a click does, a page selects the element under it and reports it as a click's `"element"`, and a signal keeps its selection as it is. A free-standing **value ruler** given one opens it over itself, about the vertical it rules, and not the view's. A roll's `curve_menu` is the one over a curve's lane or a curve of a note, after the removal of the break-point under the pointer. A page has one for each part of a score: `mark_menu` over what is written beside the notes (a slur, a dynamic, a tuplet's bracket), `measure_menu` over a staff or a sign of its measure (a clef, a key, a meter, a barline), which selects that measure, and `page_menu` over the paper and its text; a part with none has the `item_menu`. In every one each entry is a verb of the window, performed and shown available or checked as the bar's are. A **time ruler** (`field`) opens its own entries first -- over a marker's tag its card (`Edit Marker...`), its removal and the position cursor taken to it; over a span its card, its time selected (the `"selection"` a sweep reports) and the cursor at its start; elsewhere on the strip a marker added there (where the axis states `markers`) and the cursor placed there -- each the edit the hand's gesture makes, reported the same way; then over a span the strip's `span_menu`, each entry reported from the window as `/gui_event <window> "menu" <verb> '{"span": <index>}'`, the span by its place in the strip's `spans`, so the verb acts on the span the menu was opened over; then the strip's `ruler_menu`, its entries performed as the bar's.

**What a pick reports is the verb**: `/gui_event <id> "menu" <verb>`, with the state after it where the entry holds one, from the widget that carries the menu. **An entry of the menu bar that holds no state is its verb performed**, as the key bound to it would perform it — on the focused element, the window's `main` one, the window — so Cut is a cut and Select all a selection whichever of the three asked for it, and only a verb none of them performs is reported, as above. **So is an entry of a button's `menu` whose verb is one of the window's `actions`**, which the list also shows as the bar does, checked and available as they read now. A check and one of a group are always reported: their state is the owner's. The state is the prop's — the host writes the flip into the tree it draws, so a picked check shows at once, and a `/gui_query` reads the menu back as it stands — and it is whoever owns the window that keeps it: nothing in the host remembers a menu across a redefine.

The three props that show one:

- **`menu` on a `window`** — the **menu bar**. The first entries are the titles of a band the host draws along the window's top edge, each opening its list under it. The bar is chrome, exactly as the status bar is: not a widget, not in the tree, and taken out of the area the tree is laid out in. Titles that do not fit gather under a last one whose list holds them, each still opening its own. With a list open, the pointer crossing another title moves it there, and the left and right arrows step between titles. A title that is a plain entry is picked by the press.
- **`context` on any widget or container** — the **context menu**, opened at the pointer by the **secondary button**. **An entry that is an action of the window's** (its verb has a reading in `actions`) is shown as the bar shows it, checked and available as it reads now, and a pick performs it, as in a button's `menu`; what the window reads no action for is reported. The widget under the pointer answers, or the nearest ancestor that carries one, so a container's context menu serves everything inside it that has none. **A `text` field with no `context` of its own answers with the standard edit menu** — Cut, Copy, Paste, Delete and Select all, the host's, each disabled where it has nothing to act on — and a pick there is the edit itself, never a report; the field takes the focus the menu acts on. A finger has no second button, so a press **held still** is the same request; the press it grew out of is let go of without a click.
- **An icon with options is marked.** A `button` or a `toggle` drawn as its icon alone that carries a `menu` or a `context` with entries has a small triangle pointing down in its lower right corner. The host draws it from the menu being there; no prop asks for it.
- **`menu` on a `button`** — the button opens the list under itself instead of firing, and reports the entry picked rather than a press.

**An element may bring a context menu of its own**, opened where the widget carries no `context`, and **what it offers is what is under the pointer's, and nothing else's**. Its picks are performed by the element, never reported. The `multitrack` has one: over a clip (on its track, or shown on a group's or a folder's row), the clip's own automation curves, and over a track or one of its automation rows, the track's — each a check that shows or hides that one curve, reported to the owner as `"shown" <curve> <1|0>` (the `A` of a header shows or hides them all at once) — **Freeze** and **Unfreeze**, given `frozen`, where the track or a track its group holds has something to freeze or is frozen (reported `"freeze"` and `"unfreeze"` with the tracks, the owner's render), a new track, track of notes, group or folder **Above** or **Below** it (reported `<add_track|add_notes_track|make_group|make_folder> <track> <0|1>`, for the owner to make at the track's level), and the group the track is in (**Put in Group**, **Take Out of**, **Convert to Folder** or **Convert to Group**); under the last track, the panel's: **New Track**, **New Notes Track** (`add_notes_track` with an empty track), **New Group** and **New Folder** (the owner's `make_group` and `make_folder`, over the tracks held), **Reset Track Heights** (every row back at the height its payload states, the reader's zoom taken back) and **Compact Tracks** (every row at its floor, kept as a zoom is). The `files` chooser has one: over an entry, what is done to it; over no entry, what is done to the folder shown. What a hand moves — a box, an edge, a fade, a break-point — is in no menu.

**A tool is a `button` with a `verb`**: a click performs the verb as the key bound to it would, on the focused element, then the window's `main`, then the window, and the owner hears a verb nobody performed (the *verb* row of the event table, or the menu bar's pick where the bar has the entry). A tool reports nothing of its own — no press, no click — takes no focus, and a press on it leaves the focus where it was, since what it acts on is what the focus is on. **`main` on a `window`** names the element its commands address when nothing holds the focus: a menu entry's verb, a tool's and a key's, so an application's menu acts on what it edits before a hand has been in it.

**`actions` on a `window`** is its owner's actions as they read now, an object keyed by verb (on the scalar wire, that object as its string). Each reading has `kind` (`command`, `toggle` or `choice`, a choice with its `group` and the `value` in force), `target` (`{"kind": "document", "member", "object"}`, `{"kind": "text", "widget"}` or `{"kind": "window"}`), `enabled` with a `reason` when it is not, `checked` for a switch or the choice in force, `pending` while work it depends on runs, and for a paste the destination it needs, by the kind of contents it takes (`paste`: today `{"kind": "samples", "rate", "connection", "generation"}`), `unselected` when the only objection is that nothing is selected, and `icon` for the icon its tools show now in place of their own (the play tool, the `pause` verb, reads `pause` while the transport rolls and `play` while it stands). The owner sends the whole object again whenever a reading moves; the host keeps it as sent and never computes one of its own. What it reads it from: a menu list shows a reading's entry disabled, a switch as a check and a choice as one of its group when it opens (the window's `menu` prop is left as sent); a tool is drawn held when its reading is checked and greyed when it cannot be taken; and **a verb whose reading is disabled is not performed** from a key, a tool, a menu entry or `/gui_verb`, and reports nothing. Two things are resolved by the host as it reads: a **focused `text` field answers its own editing first** — its cut, copy, paste, delete and select all are the field's, and so are undo and redo, over the field's own history, so Ctrl+Z while typing never reaches the document — and **a paste is read against the clipboard as it is**: refused for text, another rate for a mix, or a server copy made on another connection. **The selection is read as it is, too**: a sweep is drawn here before its owner hears of it, so a reading whose only objection is an empty selection is checked against the selection of the view the window's actions address (its `main`, else its one take), and a key or a tool is never refused on it — the owner refuses the verb itself if nothing is selected when it arrives. **A window that publishes readings offers no other verb of the host's table**: a verb of the table it gives no reading (the audio editor's `split`, `join`, `quantize`, `snap`) is not performed from its key and is left off its key sheet, unless the focused element answers it; a verb outside the table is its owner's, as before. **Nothing behind a dialog is reached by a verb either**: while one is up, in any window, a verb is performed only by the element focused inside it, the bar's entries are disabled, and every reading is refused. A verb with no reading in a window with none is performed as it always was.

### What every widget carries

Beside the place props and the style props, more are read off **any** node, all live via `/gui_set`:

- **`enabled`** — `false` takes the widget out of the hand's reach: it draws in the disabled ink and fainter, takes no press, is no stop on the tab ring and is not hovered. It composes down the tree the way `opacity` does, so a disabled container disables everything inside it.
- **`tip`** — a tooltip: a short text shown once the pointer has **rested** on the widget, centered over it (under it where the work area has no room over it), with an arrow toward it, in the popup layer and inside the work area; drawn in the `text` role with the `background` role's text, rounded. It goes when the pointer leaves, on a press and on a key; none shows while a menu is open over any window; and moving onto another widget with a tip while one is up, or within a moment of one going, shows the next at once, which is how a row of tools is read. The nearest ancestor that carries one answers. On touch, a press held still shows it where no `context` answers. **It is also the control's name on the status bar**: what was done to a control is said by its tip before its `label` (see "The status bar"). **The tip of a tool shows its key**: on a button that performs a `verb`, the first chord the key table binds to that verb follows the text as a key cap — `Loop` and `L` — read as the tip comes up, as a menu entry shows its own, so a def never writes a key into a tip.
- **`shortcut`** — the verb whose key the widget's tip shows, for a widget a key presses that is not a tool: a `toggle` that latches a state its owner reads, a button reported by its click. The host performs nothing for it; it reads the chord the key table binds to that verb, as it does for a tool's own `verb`, so the tip follows a rebinding.
- **`context`** — the context menu, above.
- **`remember`** — inside a window that names a key (its own `remember`), **the name this widget's state is kept under**: `"name"`, or `{"name", "with"}` where `with` is `"application"` (the default: kept by the host under the window's key, for every document and project) or `"document"` (the window's owner keeps it with the document). What is kept is what the element declares of its state and what every widget has where it has it — a view's windows (`view_start`, `view_len`, `y_start`, `y_len`; a view on a timeline keeps its group's, laid back once the extent it is a window of is known), a scroll's view (`view_x`, `view_y`), a panel's fold (`collapsed`), a divider's size — as the props a `/gui_set` takes, and restored as one sets them. A widget with none keeps nothing; on the scalar wire, the object as its JSON. No store names a field, so an element added later is kept by declaring its state. **A window defined again keeps it too**: what a remembered widget holds when its owner composes the window again is laid back over the new tree by the name, id or none, even where the def states it (a section's first fold), since it is the hand's; it is how a panel's sections stay folded and its strip scrolled across an edit.
- **`takes`** — what the widget takes when it is carried over it (see "Drag and drop"): `{"kind", "filter", "except"}`, a carry's kind and, for `"files"`, the extensions every file must have (none takes any file) and those none of them may have, or a list of them; on the scalar wire, its JSON.

**An icon is named, or it is a glyph of the font.** The `icon` of a `button`, a `toggle` and a menu entry is the **name of an icon the host carries** or else **one character**. The icons are a subset of Lucide, drawn as Lucide draws them: their lines stroked 2 wide in a box of 24 with round caps and joins, 16 pixels where the interface's text is 14 to the em and in step with any other size. A string that names no icon is its first character, as it always was, so a name of one character is that character: Lucide's `x` is also `close`. The icons are `arrow-down-to-line`, `arrow-left`, `arrow-right`, `arrow-right-to-line`, `audio-waveform`, `brush`, `check`, `chevron-down`, `chevron-left`, `chevron-right`, `chevron-up`, `circle`, `clipboard-paste`, `copy`, `download`, `ellipsis-vertical`, `eraser`, `eye`, `eye-off`, `file-plus`, `file-text`, `fold-vertical`, `folder`, `folder-open`, `folder-plus`, `folder-up`, `grip-vertical`, `house`, `keyboard-music`, `lasso`, `layers`, `list-video`, `lock`, `magnet`, `menu`, `minus`, `mouse-pointer-2`, `music`, `pause`, `pencil`, `play`, `plus`, `refresh-cw`, `repeat`, `rotate-ccw`, `scissors`, `search`, `skip-back`, `skip-forward`, `snowflake`, `square`, `square-dashed`, `sun-moon`, `text-cursor`, `trash`, `unfold-horizontal`, `unfold-vertical`, `upload`, `x`, `zoom-in`, `zoom-out`. Each is a character of the host's own (a private-use codepoint), drawn as its outline wherever text is, so it centres on the line, measures and cuts as a character does. The host draws a small **symbol set** itself, at the Unicode codepoints that mean them — check, close, the four arrows, play, stop, record, pause, loop, menu, a bullet and the four small pointing triangles — and both clients name them (`ICON`). They are drawn as **shapes** in a glyph's cell, not as pixels of a face: crisp at any size, and the same with the embedded bitmap face and with a loaded typeface, most of which have no play triangle. Any other character is an icon too, drawn by the face. The chrome draws its own marks from the same set: a chooser's marker, a checked entry, a folded section, a stepper's arrows.

**A window may bring the outline of a character**, for a font no machine can be counted on to have — a music font above all. `glyphs` on a `window` is a table from a codepoint in hex (`"E1D5"`, with or without `U+`) to the **SVG path of its shape**, in the font's own units with `y` upward and 1000 to the em: the form a `score`'s display list already carries its glyphs in, and the subset of path commands that element reads. From then on that character is drawn as its shape **wherever text is** — a button's `icon`, a label, a `choice`'s option, a menu entry — so a tool is labelled with one character and needs no picture prop. It is a shape on the line every character is on: centred on the body box's height at one scale for the whole table (the em is 1.25 body boxes tall), so two symbols keep their sizes against each other and a tall one overshoots the box as an accent does. **Its advance is its own** — the width of its shape and a font pixel of bearing on either side, never under a character's cell — so a dynamic four letters wide does not run into its neighbour; it is the proportional seam a loaded face already steps by, and a string holding one is measured where it changes, like any other. Its size is its text's: a widget that shows a symbol sets `text_size`, and a tool reads well at nearly twice the size of the words beside it. **Drawn small, a stroke is kept a pixel wide**: a music font's uprights are under a fiftieth of the em, half a pixel at an icon's size, and a fill that thin falls between pixel centres — so under the size where such a stroke is a pixel the outline's own edges are drawn over the fill, as wide as what it is short of one, and at the size of a page nothing is added. **One character has no shorter form**: a symbol wider than the box it is centred in is drawn across it rather than cut to an ellipsis. The table is **the host's, not the window's**: a codepoint of a music font means one symbol whoever sent it, the last outline sent for it is the one drawn in every window, and `/gui_set <window> glyphs` adds to it. An entry that names no character or whose path fills nothing is skipped. Filling an outline is the `notation` feature's; a host built without it keeps the table empty and draws those characters as the face does.

**The control under the pointer is hovered**, and the window repaints when that *changes* — entering and leaving, not at every pixel across it. A flat button, a tab and a segment draw from it.

**A caption beside its field.** The `label` of a `number`, a `choice` and a `text` stands over the field, in a strip of its own, unless `label_w` says otherwise: a length (a number of logical pixels, or a size role such as `"caption_w"`) puts it at the field's left in a column that wide, in the quiet ink, so that fields of one `label_w` in a column line up and the field takes the rest of the width; `"fit"` makes the column as wide as the caption, for a field in a row of them; `0`, the default, puts it back over the field. In a cell too narrow for both the column takes half of it at most, and a caption it cuts ends in an ellipsis.

### Container chrome: groups, dividers, scroll bars and a dialog

What a container shows of itself is props of the containers there are — no new kind of node:

- **`title`, `frame`, `collapsed`** on a `layout`. `title` puts a strip along the top naming the group, drawn as a panel's bar is in a dock (the bar's ground, its text and the line along its foot), and `frame` a line around it. `collapsed` makes it a **section**: a press on the strip folds it to the strip — its children are not laid out, as a stack's hidden pages are not — and unfolds it, reported as `"collapsed" 1|0`; the strip then begins with the fold mark, a chevron that points down while the section is open and to the side while it is folded, lit while the pointer is over the strip. A section with no `frame` stands joined to the sections around it, as a dock's panels in a column do: its strip also draws a line along its top, which parts it from the one above. Leave `collapsed` out for a group that does not fold. A folded section is exactly its strip tall.
- **`ground`** on a `layout`. **What the group stands on**, with all it holds: a role of the theme (`"field"`) or a color, its corners rounded at `radius_md`, and its `frame` rounded with them. A stack or a plane inside it has the same ground. An empty string takes it away, and the group is drawn in the `panel` role again. It parts the sections of a view with a role the theme already has, where a line between them would be one more thing to read.
- **`split`** on a `row` or a `col`. The gap between two children is a **divider** a drag moves: the two trade room, neither going under one line of control. The sizes are written back as the props they are — a child with a fixed `w`/`h` keeps a fixed size, the others take their extent as their `weight` — and reported once, at the release, as `"split"` with one size per child. A child sized by its own nature that no divider touched keeps its nature.
- **`pack`** on a `row` or a `col`. Each child takes **what its content wants** along the strip — a button as wide as what it says — and only a child that names a `weight` shares what is left. Without it the children with no size of their own share the strip evenly, which is right for a row of work surfaces and wrong for a row of tools.
- **`bars`** on a `plane`. A scroll bar along each axis the plane pans on which the content is larger than the view: a thumb a drag moves, and a groove a press on brings the thumb to. They report the `"view"` any pan reports. Every scroll bar the host draws — a plane's, a `code`'s, a `post`'s, a `docs` page's — is the design system's: `scrollbar_w` wide, no track, its thumb a pill of the quiet text at two fifths kept `scrollbar_inset` off its edges.
- **`divide`** on a `col`. A **list of rows**: a line in the `separator` role between each two children, across the whole list, each child at least `list_row_h` tall and no gap of their own unless `gap` names one; with `frame` it is the design system's bordered list (the edge rounded inside a dialog).
- **`modal`** on a `layout` — a **dialog**, drawn as the design system's: a card of the `popup` ground with the extra large corner (`radius_xl`), a faint ring and the large shadow, inset by `dialog_inset`, its parts `dialog_gap` apart. It is placed over the window, centred — over the **whole dock**, for a window docked in one, as its lists are — instead of by its parent's flow, and takes no room in that flow. It is as wide as a dialog is (`dialog_w`; with **`wide`**, a dialog of settings, `dialog_wide_w`; an alert dialog `alert_w`), or as its `w` or its content needs where that is wider, and never wider than the window; as tall as its `h`, else as its content at that width (a wrapped `label` counts its lines). With **`large`**, a dialog that holds a browser (a file dialog), it takes the window less `dialog_margin` on each side, up to `dialog_large_w` by `dialog_large_h`, and what in it carries a `weight` shares the height it gets, so a smaller window shortens that part (a list) rather than cutting the dialog; it is never smaller than its content's floor. Its **header** is its `title` in the interface's medium weight and, `dialog_title_gap` under it, its **`description`**, a sentence in the quiet text wrapped to the card; its **close button** stands `dialog_close` from the top right corner. The window behind it is dimmed by the `scrim` and **out of reach**: nothing behind it is hit, the tab ring is the dialog's alone and comes round inside it, and a press off it, its close button and Escape all ask it to go, reporting `"cancel"` from it — never closing the window behind it. As it comes up the keyboard goes to its first field that takes text, with what the field holds selected, else to its button marked **`default`**, which **Enter in a single-line field** (a `text` that is not `multiline`, a `number`) also presses, after the field's own report, as a form submits; as it goes the keyboard goes back to what had it. **`alert`** makes it an **alert dialog**, which asks before something is done: its title is larger, it has no close button, and a press off it does nothing, so only Escape and its own buttons answer it. **`popover`** makes it a **popover**, a dialog that stands **where it was asked for**: as it comes up it takes the point of the last press in its window — the double click on what it edits, or the press that opened the menu whose entry asked for it, since a press on an open list is not counted — and stands with its corner there, as a context menu does, turned to the other side where it would leave the window. It is as wide as a popover is (`popover_w`, narrower than a dialog) or as its content needs where that is wider, has no close button and dims nothing behind it; a press off it asks it to go and reaches nothing behind it, as off any dialog, and the keyboard is the dialog's. Where it stands is the host's, kept while its window is defined again, and one that comes up before any press in its window stands where a dialog does. It is up from the moment it is defined until it is **freed** or its **`open`** is set false. A texture view inside one (a spectrogram, a shader `canvas`) is drawn over its card, in a window of its own and in a docked pane alike, where the dialog stands over the whole dock. **A dialog in another's own tree stands over it**: placed over the window too, with a scrim of its own over the one it is in, which is out of reach while it is up, as the window is; what it asks is words and controls, a texture view not being drawn in it. Two dialogs side by side in a tree are not one over the other. **`"open": false` defines a dialog closed**: it is in the tree, numbered and corrected like any widget, and nothing places it — it is not drawn, not hit, not in the tab ring — until its `open` is set true, when it comes up over the window, centred, as one defined there is, and setting it false takes it down again. That is how a window brings up a dialog it was defined with — by a `/gui_set`, with no node defined and none freed — and how an owner that answers with props, never with nodes, opens one: each dialog is a child of the window, closed, beside the window's contents. Open or closed, a dialog takes no room in its parent's flow and no gap, so a window holds every dialog it may ask in without giving up a pixel of its contents.

### A dock inside a window

A `dock` is the host's dock as a container of one window: the same layout,
the same hand and the same bar, its leaves the window's own subtrees rather
than whole windows. Its **first child is the work** (no bar, never folded,
closed or dragged, and nothing joins its tabs) and **each other child is a
panel** under a bar that says its **`title`**: a grip to drag it by, the fold
mark where it may fold, a button for its menu and a close mark. A hand drags
the line between two parts to move it, drags a panel by its grip (or a tab)
onto another panel's bar to join its tabs, or near an edge of another part to
stand beside it, the place it would land shown as the host's dock shows it;
the secondary button on a bar, or its menu button, opens the panel's menu
(its tabs, Split Right, Split Down, Close Other Tabs, Close) in the window's
popup layer, and the middle button on a tab closes that panel. **A panel
belongs to its dock**: nothing a hand does takes it out, to a page or to a
window of its own.

What a panel says of itself is its own props. **`panel`** is its kind, the
same panel otherwise: `beside` (the default) takes its place in the layout,
and what stands next to it gives up the room; `band` takes **no room**: shown,
it stands over the work from its edge, the work keeping its rectangle under it
and clipped to what the band leaves uncovered, a texture view included. A band
is as tall (or as wide, on a side) as what it shows, under its bar, never more
than the work, until a hand drags the divider along its inner side; one that is
a `layout`, which fills itself with what it shows and does not scroll, takes
half the work at most until then. The bands
of one edge are tabs of one panel. **A panel moves only among the places of
its kind**: a band among a band's tabs, a panel beside among the splits and
groups, and nothing lands through a band. **`side`** is the side of the work
it stands on at first, `right` (a band's `bottom`), `left`, `top` or `bottom`;
the panels of one side stand one after another across it, in the order they
come. **`w`** (beside the work) or **`h`** (above or under it) is how long it
is across its side the first time the dock is laid out at a size, in logical
pixels. **`dock_fold`** lets it fold to its bar where it stands in a column (a band
always), as on a window of the host's dock; the last open panel of a column
stays open, its fold mark quiet, unless the dock says **`dock_fold_last`**,
when it folds too and the room under the bars stays empty. **`dock_folded`** has a panel that may fold start folded, the first time its window is laid out; after that it is as a hand left it. **`closable`** off leaves it no close
mark. **`shown`** off hides it (it leaves the layout, and what stood beside
it takes the room), and on again puts it back where it stood: among the same
tabs, or beside the same part with the share it had. **A close mark hides the
panel** and reports it from the panel as its `shown` turned off, `/gui_event
<panel> <seq> <version> "shown" 0`, for the window's owner to know; nothing
is freed. **`remember`** is the name a panel is known by: a window composed
again (a `/gui_def` over the one shown) keeps the arrangement a hand left
(where each panel stands, its tabs, its fold, the shares), matching its panels
by that name, or else by id; a panel the new def adds stands on its side, and
one it leaves out goes. The verbs `show_panel:<name>` and
`toggle_panel:<name>` over a panel shown behind another's tab bring it to the
front, which is the host's own to know, and its owner is told nothing. A
`layout` among the panels draws no title strip of its
own: its `title` is its panel's bar.

## The model: containers, axes and elements

This is what a `type` names. The wire's shape has not changed — a node is
still `{id, type, props, children}` — but the twenty-nine widget names the
catalog had grown are gone: they spelled one idea several ways, and what is
left is the model they were points of.

| Kind | What it is | Types |
|---|---|---|
| **Container** | owns 0, 1 or 2 **axes**, and so a coordinate system its children are placed in | `window`, `layout`, `dock`, `plane`, `field` |
| **Element** | draws against the axes of the container holding it; owns no navigation | `signal`, `notes`, `curve`, `score`, `keys`, `nodes`, `meter`, `canvas`, `label`, `separator`, `progress`, `post`, `code`, `docs`, `table`, `files` |
| **Control** | an element with no axis and a value | `slider`, `knob`, `number`, `button`, `toggle`, `text`, `choice` |

The controls do not move: a `knob` names what it is, and nothing about it says
the same thing another type also says. What is being replaced is where the
catalog spells one idea several ways. **One control was renamed**: the chooser
is `choice`, because `menu` is the name of a different thing — a tree of entries
that report verbs, carried as a prop ([Menus](#menus-a-tree-of-entries-in-three-places)).
A node saying `type: "menu"` is an unknown type, like every retired name.

### The containers

| Type | Axes | Properties | Replaces |
|---|---|---|---|
| `window` | 0 | a root; `title`, `w`, `h`, `flow`, `margin`, `gap`, `cols`, `hug`, `split`, `pack`, `status`, `status_items`, `menu`, `main`, `glyphs`, `plays`, `keys`, `verbs`, `ask_close`, `answers`, `activation`, `history`, `dock_page`, `dock_edge`, `dock_tab`, `dock_fold`, `dock_stay`, `dock_tip`, `dock_icon`, `remember`, `kept`, `document`, `header`, `closable`, `modified`, `progress`, `progress_label`, `theme` | `window` |
| `layout` | 0 | children arranged by **`flow`** — `row`, `col`, `grid`, `free` or **`stack`** (one child at a time, the one at `index`) — plus `margin`, `gap`, `cols`, `hug`, `theme`, and what the container shows of itself: `title`, `frame`, `ground`, `collapsed`, `split`, `pack`, `divide`, `modal`, and on a dialog `description`, `alert`, `wide` and `open` (see [Container chrome](#container-chrome-groups-dividers-scroll-bars-and-a-dialog)) | `panel`, `box`, `stack` |
| `dock` | 0 | **a dock inside a window**: its first child is the **work**, with no bar, and each other child a **panel** placed as the host's dock places windows (see [A dock inside a window](#a-dock-inside-a-window)); `dock_fold_last`; a panel's own `title`, `panel`, `side`, `w`/`h`, `dock_fold`, `dock_folded`, `closable`, `shown`, `remember` | — |
| `plane` | 2, **locked to one scale** | a pannable, zoomable plane in content units: `axis`, `zoom`, `content_w`/`content_h`, `view_x`/`view_y`/`view_zoom`, `bars`, `center`, `hug`; with `boxes`/`cords`, the patcher | `scroll`, `patch` |
| `field` | 2, **independent** | the **free-standing ruler**: with an `x` axis the time ruler of a navigation group, with `y.rules` the value ruler of one view, with `x.overviews` the overview of one view — an `axes` pair and nothing placed on it. It was three things told apart by what was on them — a track, a clip, this — and the first two are `multitrack` props now: a track cannot sit in a void, so it is always inside the view that owns it | `timeruler` |
| `pane` | shared time, body-specific vertical | [superimposed edit bodies](#a-pane-and-its-edit-bodies), `axes`, `link`, `layer`, `hidden`, `label` | `pane` |

`flow` is what the catalog spelled `layout`, on **every** container that has
an arrangement: the model spends the word `layout` on the container itself.

`stack` stops being a type because it never was one: a container showing one
child is a layout with a **selection** instead of an arrangement.

A `field` is the free-standing **ruler** of a navigation group, and nothing
else. It used to be told apart by what was on it — a placement made it a clip on
its parent's x axis, track chrome made it a track — and both of those are
`multitrack` props now: a track cannot sit in a void, so it is always inside the
view that owns it, and a clip is a row of that view's `clips`.

**A clip is a view, and what it holds configures it.** Nothing on the wire spells
"audio clip" or "midi clip", and that is the model rather than an omission: the
clip's row states a placement, its contents state what is drawn in it, and the edits
a hand may perform — move, trim, `split`, `join` — belong to the *contents* under
it, not to a type. So a clip over samples and a clip over a timeline of notes take
the same edits, each in the unit of what it measures, and a client that admits one
and refuses the other is disagreeing with the wire, not implementing it. The
clip's `start` says the same thing for both: **the window** its own time zero
reads — a frame of the samples, a beat of the timeline — sent whenever there is
one to state, and reported back with the placement when a drag on an edge trims
it.

### The elements

| Type | Replaces | How the old name is said |
|---|---|---|
| `signal` | `waveform`, `spectrogram`, `plot`, `scope`, `spectrum`, `phasescope` | **`view`** (`trace` default / `spectrum` / `spectrogram` / `phase`) × the **source** (`bus` = forward-only; `data`/`blob`/`buffer`/`segments`/`path`/`cache` = addressable, and `"data": "keep"` on a redraw = the run the host already holds) × the **capabilities** `navigable`, `selectable`, `editable` × the **layer stack** it draws (`layers`, also spelled `measure`: `peak` / `rms` / `signal` / `momentary` / `short` / `spectrogram`, back to front in one space-separated string or as an array whose entries carry `alpha`, `visible`, `solo` and `y`; the presentation's own by default, see above). `navigable: 0` over addressable samples is the static plot — the whole of it, since a view that does not navigate also resolves its source as the sequence itself rather than as a take, and auto-fits a value axis nobody named. **`ruler_y: "value"` says the samples are plain values rather than audio**, whatever the capabilities: nothing is marked past full scale, the reconstruction layer (`signal`) is not drawn, and a navigable view fits a side nobody named to the samples' extent rather than to full scale. Over a **bus** the missing piece is a past: `retention` (seconds, 0 = none) is the policy that supplies one, so `view: "spectrogram"` + `bus` + `retention` + `navigable` is a **waterfall** — the host keeps that many seconds, analyzes them into columns as they arrive, and the time axis navigates like a file's. It is a policy of the axis, not of the drawing: the same seconds mean the same seconds at any frame rate, `window_size` or `hop`, and a `/gui_set` of it resizes the history live. A live axis **follows the newest until you navigate it**, and then stays where you put it. `navigable` over a **spectrum** means something else, because that view's x is not time but **frequency**: an axis addressable with no retention at all (every bin is there every frame), navigated on a window the element carries alone — `view_start`/`view_len` (`axes.x.start`/`len`) in normalized display units over `[0, Nyquist]`, panned by dragging the axis, zoomed with the wheel under the cursor, reset with `R`, reported as `"view_x"`. It joins no navigation group: nothing else in a window measures in hertz along x. It is opt-in — a bare `spectrum` is the watching spectroscope — which is the one place `navigable` does not default to on. The zoom stops at the **resolution of the analysis**: below a few FFT bins across the whole body the curve is interpolation between two neighbours rather than a measurement, so the floor is derived from `fft_size` and the sample rate (and is therefore not a constant — a bin is a twentieth of a log axis at 500 Hz and a thousandth of it near Nyquist). The floor applies to what is **shown**, not to what is stored: `view_start`/`view_len` are the window that was asked for, from a gesture or from `/gui_set` alike, and the axis opens them wherever they are finer than it resolves. So a scripted window narrower than the bins is drawn — and reported — opened up, and a pan down the axis that has to open the window gives the asked-for one back on the way up rather than spending it |
| `notes` | `pianoroll` | unchanged properties |
| `curve` | `bpf` | unchanged properties |
| `nodes` | `nodetree` | it is an element, not a widget named after a tree |
| `keys` | `piano` | a keyboard is an element; `piano` reads as an instrument |
| `score`, `meter`, `canvas`, `label` | themselves | already one thing each |

The six signal names were six points of one product — `waveform` is a
navigable trace over addressable samples, `scope` the same trace over a bus —
so a `signal` says the point and the name falls out of it:

```json
{"id": 7, "type": "signal", "view": "trace", "path": "take.f32",
 "navigable": true}
```

### One layer is edited at a time

A container that layers editable things — an audio editor's view, a box and the
envelope over it — draws several of them on **one rectangle**, so a press is claimed
by several at once: the placement's move, its edges, a roll's notes, a curve's
points. The **multitrack** is where it happens today: a box draws its contents
read-only and an envelope is drawn over them, editable, so a press inside one
rectangle is claimed by the box and by the curve at once.
The rule that decides between them is one sentence, and it is deliberately not a
list of precedences between kinds of thing:

> **One layer is active at a time, and it is the only one that acts or offers an
> affordance.**

Two props say it on the wire, and they are two questions rather than one:

- **`layer`** — which layer a hand is editing: `"placement"` (the container
  itself — where it sits, how long it is; `"clip"` is accepted as its name on a
  clip) or the role of one of its contents, `"take"`, `"notes"`, `"points"`, with
  `points:1` naming a second layer of the same role. Live via `/gui_set`, and
  moved by a press. **Where a layer has a name of its own it is named by it** —
  a multitrack's curves are the client's own words, so `layer` there is a curve's
  name and the ordinal is what a container whose layers are anonymous falls back
  to.
- **`hidden`** — which layers are **not drawn**, space-separated; empty draws
  them all. What is hidden is not edited either, so hiding the layer in hand
  hands it back to the placement.

**A press selects the layer it lands on**, and what "lands on" means is the
layer's *own samples* — a break-point, the line between two of them, a note —
never the rectangle it shares with the container. That is what leaves the
background, and the affordances drawn on it, to the container: dragging a clip's
empty space moves the clip and takes the hand off whatever was being edited
inside it. The active layer is asked first, so what is already in hand keeps the
pixels it draws on; the change is reported as the `"layer"` payload, once.

**A layer that cannot be edited is never selected by pointing at it** — the
press falls through to the container, which is why a clip whose notes are a
rendering (`notes_editable: false`, or the clip-wide `editable: false`) still
moves and resizes. Activating such a layer
with `/gui_set layer` is a different statement, and the element still refuses
the edit itself.

The set of layers is the container's contents, in the order they are drawn, so
nothing here is a list of widget types: a container that grows a fourth kind of
content grows a fourth layer.

### The axes own the chrome

A ruler, a navigation window, a selection, a playhead and a value range describe
the **container's axes**, not each view drawn against them, so they ride under
one `axes` key rather than as flat props of every element. `x`/`y` are already
the free-placement props, which is why the pair is nested instead of bare:

```json
{"id": 3, "type": "field",
 "axes": {"x": {"unit": "beats", "tempo": 2.0, "start": 0.0, "len": 96000.0},
          "y": {"unit": "db", "min": -1.0, "max": 1.0}}}
```

Under an axis a property drops the axis marker — `x.start` is the old
`view_start`, `y.unit` the old `ruler_y`:

| Axis | Properties |
|---|---|
| `x` | `autofit`, `unit` (`time`/`samples`/`beats`/`off`, or `timecode_` and a standard frame rate's key — `timecode_23_976`, `timecode_24`, `timecode_25`, `timecode_29_97`, `timecode_29_97_drop`, `timecode_30`, `timecode_50`, `timecode_59_94`, `timecode_59_94_drop`, `timecode_60` — labelled `HH:MM:SS:FF` by `clausters_core::timing::timecode`, a semicolon before a drop-frame count's frames, its ticks on whole labels; `ruler` is accepted as its old name — like the `y` units, the ruler's **configuration**: `tempo`, `tempo_map`, `beat_at` and `quant` below are props of the ruler, set from the data where the data is in beats and a presentation choice where it is not, never a tempo the data holds), `dir` (`down`/`up` — which side of the ruler strip its marks sit on, see below), `strip` (`ruler_strip` flat: **whether the view reserves its own ruler strip**, on by default — an application that composes the window's one time ruler over or under a view turns it off, and the view still counts its readouts and its grid in `unit`), `start`, `len`, `tempo` (beats per second), `tempo_map` (the beat-to-second function as the JSON breakpoint list a `TempoMap` writes — `[{"beats": 0, "tempo": 1}, …]`, each entry optionally carrying a `curve`; where it is present it **wins over `tempo` and `beat_at`**, and it is what makes a beat ruler right where the tempo moves: a beat is a logical coordinate, so the ticks are placed by asking the map what second each one falls on rather than by dividing the window, and they crowd through an accelerando and spread through a ritardando over an axis that goes on measuring samples. Only the marks move — the clips do not: a multitrack is placed in seconds, so the map places nothing of it, and a structure in beats converts its placements through the same map before sending them. A map of one segment says exactly what `tempo` says, so send one only where the tempo changes), `beat_at`, `quant` (**beats per bar** — the grid a `bar:beat` label counts on, not a length in samples), `bars` (**the page's bars**, where the data has a meter: flat `beat length number` triples, each a run of bars `length` beats long from `beat` until the next run, the first numbered `number` as a page numbers it — an anacrusis is bar 0 — so a meter that changes, a pickup and a bar of another length are counted on the ruler as on the page; where it is present it wins over `quant`, and a `notes` view bars its plane with it too), `meter_map` (**the time signatures**, flat `beat beats unit` triples in order, each in force from `beat` on: what a `label` that `shows` the `meter` reads, since `bars` says how long a bar is and not what it is written as; without it the reading is `quant` over 4), `grid` (**the grid a placement lands on, in beats** — `0.25` for a sixteenth, `0` for none: read through `tempo_map`, else `tempo` and `beat_at`, so a line is a beat wherever the tempo puts it, and a drag, a paste, a split and `quantize` land on those lines; where it is `0` a view's own `snap`, a length in its units, is what it lands on), `grid_snap` (**the snap-to-grid switch**, on by default: off, a drag, a paste, a split and step entry land where the hand puts them, and `quantize` still moves onto `grid`), `grid_relative` (**a box moves by whole grid steps** from where it was, keeping how far off a line it sat, rather than onto a line; off by default), `grid_lines` (**the grid drawn down a `multitrack` or a `notes` view**, on by default: a line where each bar starts and a fainter one at each step of `grid`, under what the view holds, counted from each bar and never nearer one another than the ruler's ticks, so fewer are drawn the farther out the view is), `changes` (**the changes of the tempo and the meter** a ruler shows in a lane of its own, flat `time label state ramp` per change, in the order the owner wants them told by: `time` in samples, `label` its text (`"120"`, `"3/4"`), `state` `"moves"` where a hand may carry it, `"fixed"` where it stays and `"implied"` for what is counted by with nothing stated, drawn dimmed, and `ramp` `1` or `-1` where the tempo goes gradually up or down to the next one, drawn as a wedge, else `0`), `sample_rate`, `link`, `sel_start`, `sel_len`, `cursor`, `playhead`, `playhead_at`, `playhead_loop_start`, `playhead_loop_len`, `follow` (**how the view follows the playing cursor**, for the whole group: `off`, the default, leaves it where it was; `page` turns a page when the cursor reaches the view's end, the cursor at the page's start; `continuous` holds the cursor at the middle and moves the view under it. The host moves the view itself, from the transport on each tick as it sweeps the playhead, so no client sends a view a frame; a zoom (a hand's, or a set of a new `len`) keeps the follow and keeps the cursor where it stands on screen; a press on what the group shows holds the follow while the button is down, and nothing else does (a wheel's pan, a set of the window at its length): the follow takes the view back at the next tick. The view a pass moved is reported once, when the transport stops, as the `"view" start len` event a pan sends) |

**`dir` puts a ruler's marks on the side its content is on.** A tick and the
pixels it names have to touch, and where the strip was placed is the only thing
that says which edge that is: a ruler **above** a stack of tracks draws its ticks
and numbers along its **bottom** (`dir: "down"`), one **below** draws them along
its **top** (`dir: "up"`). Put them on the far edge instead and the label stands
between the tick and the thing the tick points at, which is how a ruler comes to
be read one row off. A strip a view reserves under its own body is always `up`
and says nothing; a free-standing `timeruler` defaults to `down`, since a
document that places a ruler places it above what it rules. It moves the ticks,
the numbers and the lanes together (the lanes stack away from the ticks, a
a marker's tag in the lane against them, its point toward them), so the whole strip turns over at once.

**A value ruler is the same ruler on the other axis.** A `field` whose `y`
names a view (`"axes": {"y": {"rules": 3, "dir": "left"}}`) is that view's
vertical, drawn as a strip the document places beside it: the view's own
unit, window and rows — one per channel, the folded ones named — drawn at the
heights of the view's rows, so a tick and the sample it names agree to the
pixel wherever the ruler stands. A ruler naming a `pane` rules its body in
hand. Its numbers are one column, written against its right edge with a sign's
room kept to their left, on either side. `dir` is again the side its content is on: `left` for a ruler standing
on the view's right, `right` (the default, where a view's own strip stands)
for one on its left, each the mirror of the other. To the hand it **is** the
view's vertical: a drag pans the view's window, the wheel zooms it, a press on
a folded channel's name unfolds it. It is the `ruler_w` role's width whatever
the view writes — **a ruler never widens with its labels**, which would move
the view beside it; longer labels are drawn smaller to fit, together, as in a
view's own strip — and the view beside it says `y.strip: false`, as the views under a
time ruler say `x.strip: false`. The audio editor stands its rulers so, on the
right of its take and its spectrogram, beside the meter.

**An overview shows everything on a view's time axis.** A `field` whose `x`
names a view (`"axes": {"x": {"overviews": 3}}`) is a strip from the start of
that view's axis to its end, in which the view draws all it holds in small — a
take its envelope, a multitrack its boxes, a row per track, a roll its notes, a
pane every body it has — with a rectangle over the part in view. To the hand
the rectangle **is** the view's window: its middle scrolls, an edge zooms, a
press off it goes there, the wheel zooms about the place under the pointer
(held against an end of the strip near it) and Shift turns the wheel into a
scroll. It stands over the view's body, as wide as it: beside it, over the
headers of the tracks or a roll's keys, nothing is drawn or pressed. What moves is the view's navigation group, and the view
reports it (`"view" start len`), never the overview. It asks for no data: it is
drawn from what the view holds, and drawn again only when that or the window
changes. It is two rows of a ruler tall unless it says `h`.

**A view that holds more than it shows from top to bottom has a scroll bar** at
its right edge, over what it draws: the rows of a `multitrack`, the channel rows
of a take, the pitches of a `pianoroll`. Nobody asks for it and no prop turns it
on. It is there while something is out of sight, and dragging it, pressing its
groove or turning the wheel over it scrolls the view, which reports what that
scroll always reports (a roll its `"view_y"`; the rows of a stack are the
reader's own state, and say nothing).

**There are two cursors on a timeline, and only one of them is placed.**

- the **position cursor** (`cursor`, in samples; negative = none) — where a
  playback starts and where a paste lands. It is placed by a **click that
  landed on nothing**: the time ruler, the slack between boxes, a track's empty
  tail, a grid nothing is drawn on. A click *on* something — a box, a note, a
  curve, a header control — is that thing's and moves no line, so the mark is
  never a side effect of pointing at what you meant to grab. Playing never
  moves it either, and it stays where it was put. A click that places it
  reports `/gui_event id "locate" position` — which says *the reader is here*,
  not *seek*; what that means for the sound is the owner's, and on a multitrack it
  is normally the position the next play starts from.
- the **playhead** (`playhead_at` swept, `playhead` parked) — the line that
  says where the **music** is. It is never placed: it starts from the position
  cursor and, while the transport runs, it is the engine's own position.

Both are the group's, so every track of one multitrack shows the same two lines,
and
they are drawn in two roles (`cursor`, `playhead`) because they answer two
questions the eye must not have to read twice.

**`autofit`** is an x-axis property of its own, because what it governs is the window rather than a value: it says whether the view's window **follows its content**. `1` — the default, and what every view did before there was a switch — refits a window that was showing the whole timeline when the content changes, so a view that grows goes on showing all of it: right for a monitor, and for a roll being written into. `0` says the window is the **reader's**: the extent is still registered, so the axis knows how far it can go, and nothing moves it. That is what an *editor* wants, and the reason is that there a content change is mostly the reader's own edit — undoing a trim, splitting a clip, dragging one onto another track — and an edit that re-frames the view is the window starting over under the hand that made it. It governs the window and never the extent, so nothing is lost by turning it off.

The content reaches the window by several doors, and the switch answers at all of them, because a rule stated once per door is a rule that comes back: an **extent registered** (a track's clips, a take that loaded, a live axis sliding), a **clip's `offset` set** through `/gui_set`, a **redefine** rebuilding the view, a view **joining another group** through `link`, and the **page-forward** that keeps a take being written inside the window. With `autofit` off none of them moves the window — not to refit it, and not to re-clamp it either: a multitrack that got shorter must not pull a reader back off the empty bars they had deliberately scrolled onto. The clamp happens when the *hand* navigates, which is where it belongs.

**A navigation group is one window, so one member asking to be left alone leaves the whole axis alone**: a reader who pinned a view pinned the axis it shares. That is also what makes the property mean the same thing on each of the five views that carry it — a multitrack, a roll, a waveform, a spectrogram and a ruler navigate through one group model, so `autofit` is one behaviour and not one per widget.
| `y` | `unit` (`norm`/`db`/`bits`/`percent`/`hz`/`value`/`off`), `strip` (`ruler_y_strip` flat: **whether the view reserves its own value-ruler strip**, on by default — the twin of `x.strip`: an application that stands a value ruler beside the view turns it off, and the view keeps its `unit`, which that ruler reads), `start`, `len`, `min`, `max`, `bit_depth`, `sel_min`, `sel_max`, `sel_mask`; on a `field`, `rules` and `dir` (`left`/`right`) make it a **value ruler** (below) |

**`value` is the axis of an element that measures something of its own.** The
other units name what a *signal* is worth — an amplitude, a frequency — and say
so in that vocabulary. A break-point function's values are whatever parameter it
drives, so `value` labels the plain 1-2-5 ladder over the element's own
`min`/`max` and nothing else: a curve over `[30, 90]` beats per minute reads
`30 40 50 …`, the way a `plot` already rules a span it was handed.

**`y.unit` labels the axis; it does not map it.** The picture is linear in
amplitude whichever unit is named, and `db` is a ladder of rungs drawn at the
amplitudes those decibels are — not a logarithmic body. So the value a reading
names at a height and the value an edit writes at that height are one value, and
editing is in linear amplitude and only there.

**A selection is a count of samples.** `sel_len` is how many the selection
holds and `sel_start` is the first, snapped when they are set and when a sweep
writes them, so the `"selection"` event always reports whole samples. Zoomed in
far enough that a pixel is worth a fraction of a sample, an unsnapped selection
would cover the space *between* two samples — a region holding no data, which
can be neither played nor cut. The snap takes the samples the sweep **passed
over**, not the ones it came nearest, so a sample joins when the cursor reaches
it; and the band is drawn from halfway before the first selected sample to
halfway after the last, so the edges fall between what is in and what is out.
The rule belongs to the navigation group rather than to any one view, which is
why it holds for a spectrogram laid over a waveform too: they share the
selection.

**A selection may also be restricted on the y axis** — under the `select_box`
gesture step, never under a plain drag. A sweep with height over a view that
measures a value carries `sel_min`/`sel_max` as well — the band of values it
covered, in the axis' own units, never in pixels — and the event grows by
exactly those two numbers: `"selection" start len min max`. A sweep that stayed
at one height, or one whose plan asked for a span, reports the two numbers it
always did while dragging. Release appends an OSC boolean `true` to confirm the span, independently of the position cursor; an owner can move a playing loop into that span without changing the paste position.

**Over a time-frequency picture the band is of frequencies**, in hertz: the
whole bins of the analysis the sweep covered, whatever the scale they are drawn
at. A **shape** inside the rectangle is its `sel_mask`, a grid of cells as the
JSON `{"cols": n, "rows": n, "bits": [..]}` or that text: the bits run along
each row, the first row the lowest and the first column the earliest, eight to a
byte from the least significant, and `""` is none. The `lasso` step draws one,
and its event carries the text after the band:
`"selection" start len min max mask true`. The band and the shape belong to the
view they were swept in: a selection made in another view of the group, which
shares the span, lets go of them.

**A `brush` stroke selects nothing**: it reports the cells it passed over, once,
when the hand lets go, as `"paint" start len low high mask`, in samples and
hertz, and the owner does with them what its tool is for. `brush` is how wide it
paints, in logical pixels (16 by default).

**A region's edit fades over an analysis window past its edges**, and the status
bar says how far that is while the pointer is over the view: the picture's own
`window_size`, or `edit_window`, in samples, where the edit is made with another.

**A plain drag stays a time span**, and that is a decision rather than a
default waiting to be changed: a drag over a waveform means *this stretch of
time* in every editor there has ever been, and what a band of amplitudes is
good for — gate this range, copy only these peaks — is the script's business.
So the script names the step, per modifier, exactly as it names any other. An
empty or inverted pair (`sel_max <= sel_min`, the default) is *no restriction*,
the same convention `sel_len <= 0` uses on the other axis.

Two things follow from what each axis measures, and they are the whole of the
rule. The **rounding** differs because the data does: time is discrete, so a
sweep takes the samples it passed over, while a value axis is continuous and
the range is simply what the hand drew, ordered and clamped to `min`/`max` — an
axis whose values *are* discrete (a `notes` element's pitch) takes the
passed-over rule in its own unit, whole semitones included at both ends. And the
range is **per widget** where the span is per group: linked views share one time
axis but measure different things vertically, so a range held in common would
restrict a spectrogram in hertz by a waveform's amplitudes. A spectral view's
second axis is a band of bins rather than a value, and does not travel here.

**And the sweep is drawn the same way wherever it is drawn.** The band is one
routine in the host, told only what the view's second axis measures: a stripe
the full height where nothing restricts it (a track of clips, a spectrogram), and
the rectangle the hand cut out of it where something does — a waveform's values,
a roll's semitones. The edges follow from that answer rather than from a switch:
a full-height band draws its two vertical edges, since its top and bottom are
the view's own, and a restricted one draws all four, because every one of them
is a value the hand chose. A patcher's canvas marquee is the same drawing with
both axes restricted, which is what makes one hand sweeping one rectangle look
like one thing wherever it sweeps.

**A multitrack's second axis is the stack of tracks**, not a value, so a marquee
down it takes the clips of every track it crossed — the roll's own gesture one
level up, and the same call, since a semitone row and a track are one
structure. A *span* over those tracks is the navigation group's — it is the loop
region, and every linked view draws it — and a track draws it too, over its whole
height, whenever something set one: a `select` plan, a `/gui_set`, a linked
view's sweep. What a track's **own** plain drag sweeps is not that at all: it is
the marquee, whose picture is the rectangle while the hand holds it and the
selected clips afterwards. **The two are different selections of different
things**, and neither is the other's picture.

**A multitrack's span is over every track**: it is swept on the ruler, its
`"selection"` event names no rows, and it is drawn down the whole stack, past
the last track. That is the **area**, and with no clip held the multitrack's
Delete, Ctrl+X and Ctrl+C go to its owner with no names, for the owner to act
on every track over the span.

**And a track's span does not stop at its last clip.** A view of a signal clamps
a selection to its samples, because after the last one there is nothing to
select — neither played nor cut. A track holds no data of its own: its extent is
only where its clips happen to end, and the empty bars after them are ordinary
time, a span to paste into or to loop over while writing. So a sweep across
them keeps the span the hand drew.

**`min`/`max` are the value domain, and every view of a signal is drawn over
it** — the trace of a take, a plot, a live scope, and the navigable waveform,
which used to ignore the pair and pin itself to full-scale amplitude. Omitted, the domain is `[-1, 1]`: audio.

- **A named domain is ruled as a plain value axis.** `db`, `bits` and `percent`
  are units of *full scale* — a rung at -6 dB says nothing over `[20, 20000]` —
  so they apply to the default domain, and an axis with a domain of its own is
  labelled with its own numbers whatever `unit` says.

**How a trace is inked, in every view of a signal.** A column is the **min/max
of what the signal did in that pixel**, and it is never extended to reach the
zero line: the solid body of a zoomed-out waveform is the data filling it, not a
fill the drawing adds. That is why there is no "filled" switch and no zoom at
which one would belong — a subsonic signal has far more samples than the screen
has pixels and is still a curve, while audio crosses the whole span inside one
column and is still a body. Two floors keep it legible: a column is inked at
least one pixel in each direction, so a flat stretch stays visible, and once the
zoom is deep enough that consecutive samples stand three `point_radius` apart,
each sample is **marked with a dot** — the line between them is interpolation,
the dots are the data.

**`layers` is the stack the picture is**, back to front, and it is a factor of
the signal element rather than a composition of widgets. A layer is named by
what it draws: `peak` (the min/max envelope above), `rms` (the symmetric body
about zero at the level the signal held, drawn in the `trace_body` colour role),
`signal` (the band-limited reconstruction between the samples, below),
`momentary` and `short` (the **loudness** curves, below), and `spectrogram` (the
time-frequency texture). `measure` is the **same prop under its older name** —
one field behind two words, as `fft_size`/`window_size` already are — and it is
what a stack of nothing but measures has always been called.

The default is the presentation's own: **`"peak rms"`** for a trace and
**`"spectrogram"`** for the time-frequency view. The trace's is the audio
editor's waveform, and it is the one picture of a signal every view draws —
a plot, a clip's take, a scope — until an application or a script declares
another stack. Both are live on `/gui_set`,
because a picture is read by turning its layers on and off, and `/gui_query`
answers `layers` with the form it was given.

- **Two shapes, one prop.** A space-separated string of names is the stack at
  its defaults, in order (`"peak rms"` draws the level *over* the envelope,
  `"rms peak"` under it — the order is the author's, not the type's). An array
  says the same and lets a layer state its own: `{"draw": "rms", "alpha": 0.5,
  "y": "box", "visible": false, "solo": true}`, where a bare string entry is a
  layer at its defaults. A `/gui_set` carries the array as a JSON string, the
  way every structure on this wire does.
- **`alpha`** is the layer's own weight over the layers under it, `[0, 1]`,
  multiplying the ink its role is drawn in. It is not the node's `opacity`,
  which fades a whole subtree, chrome included: what a translucent stack is for
  is reading one picture *through* another.
- **`visible` and `solo` are how a stack is read while it is built.** A hidden
  layer keeps its place in the order, so showing it again puts it back where it
  was rather than on top; and where any layer solos, only the soloed ones are
  drawn — the mixer's own verb, one word instead of hiding the others one by
  one.
- **`y` is which vertical the layer is read on**, and it is the one thing a
  stack can get wrong. `"axis"` maps through the body's own vertical — the
  amplitude or frequency window a zoom opens — and reports it, so the y ruler
  and the cursor read-out are that layer's; `"box"` normalizes into the
  rectangle with a scale of its own and reports nothing. The default follows
  what a layer measures: amplitudes and the texture are on the axis, a loudness
  reading is in its box. **Two layers claiming the axis for two different
  quantities is refused** — the def fails to build and a `/gui_set` leaves the
  picture as it was — because whichever of them lost would be drawn on a scale
  that is not its own, which is a picture that lies. A spectrogram with a
  waveform over it therefore says `y: "box"` on the wave (or on the texture),
  and the ruler follows whichever kept the axis.
- **A texture under a curve is one element, and the curve is drawn after it.**
  The stack's order *is* the compositing order: the body's field is painted
  once, the texture is sampled where the stack puts it, and the layers after it
  draw over it — including their figures, which stand on the same text plate
  every caption over a picture already gets. A stack that names both draws both
  from the one source: the samples are summarized for the traces and analyzed
  for the texture, which is why such a view reads the **samples** (inline, a
  file, a server buffer) rather than a summary. A source that is a
  summary and nothing else — a peaks cache, a streamed overview — has no
  spectrum to show, and its texture layer draws nothing rather than a picture of
  something else.

- **`signal` is what the waveform did between the samples, and it is a layer
  over them, never a replacement.** Where the samples are separate points it
  draws the reconstruction through them — the filter `clausters_core::dsp::resample`
  calls `FINE`, whose sub-sample at each sample is that sample exactly, so the
  curve passes through the dots — in the `trace_signal` colour role, and marks
  every peak between two samples that leaves full scale, with how far past it
  the loudest went written once. Where it draws, the `peak` layer keeps its dots
  and drops only the straight segment the curve stands in for. Zoomed out it
  draws nothing. The reason it layers rather than takes over: the samples'
  envelope sits under the signal's by a fixed amount that is the signal's own
  (a fifth of a decibel for an ordinary sawtooth, three for a tone at a quarter
  of the sample rate) at *every* zoom, so a picture that swapped one for the
  other would jump at the swap: the reconstructed waveform is drawn over the
  samples, in a colour apart. `"peak"` alone is the
  bare samples, dots joined by straight lines, as in any editor.

- **The classic editor picture is `"peak rms"`: one body, a drawing per
  layer.** The level is drawn inside the envelope by the same renderer placed
  twice, in the order the names were given — the envelope is the outer shape, so
  it is written first. It is one element and not two because **every view of a
  signal paints its own field before it draws**: two of them on one rectangle
  are not layers, the second hides the first. One element is also one axis, one
  ruler, one selection, one playhead and one upload of the samples.
- **A level is averaged over a fixed 50 ms of the source, not over the pixel
  column.** A root-mean-square is an average over a *duration*, so averaging
  whatever a column happens to cover would make the body's own values follow the
  **zoom** — moving over samples that did not change. The window is the
  signal's (50 ms, the RMS window an audio editor defaults to; at 48 kHz, 2400
  samples), and where a column is narrower than that the reading reaches out to
  it around the column's centre. So the body stands still while the view moves.
  A source whose rate the host does not know (a live bus window, already
  measured in milliseconds) averages each column's own span.
- **And it goes when the envelope has come down onto it — one weight, then
  gone.** The envelope *does* narrow with the zoom, since a column covers less
  of the wave; once it is within a fifth of the level there are no longer two
  readings, so the body is not drawn at all. That is what keeps it from ever
  poking out of the shape that contains it, and it is a **cut** at full weight
  rather than a fade, because a body drawn at a third of its weight reads as a
  quiet passage rather than as a distant one. Past the polyline threshold there
  is no envelope left to be a reading of, and the samples themselves are what
  remain.
- **`momentary` and `short` are the loudness, and they are the one measure
  drawn on an axis of its own.** Peak, level and reconstruction are amplitudes
  and share the picture's vertical; a loudness reading is in LUFS, so the layer
  brings its own scale, its own ruler and its own reference line — which is what
  makes it the concrete case the layer stack's rules are then generalized from.
  What is drawn is what a meter would have read at each point: the 400 ms window
  up to it (`momentary`) or the 3 s one (`short`), as ITU-R BS.1770 and EBU
  R 128 define them, in the `trace_loudness` colour role. Where a column covers
  many readings it is drawn as the band between the quietest and the loudest,
  for the reason the envelope is: sampling one reading out of the hundred a
  pixel spans would make the curve's own shape follow the zoom.

  The scale is **EBU Tech 3341's**, named by its top: `loudness_scale: 9` (the
  default, the document's own) runs from 18 LU under the target to 9 over it,
  `18` from 36 under to 18 over. `loudness_target` is the line the curve is read
  against and the zero of the scale, **-23 LUFS** by default, which is EBU
  R 128's programme loudness. `loudness_ruler` (on by default) draws the layer's
  own ruler on the **right** of the body, labelled in LU relative to the target
  — the left strip being the picture's own axis, and two axes on one strip being
  two numbers where a reader expects one.

  `loudness_stats` (on by default) writes **the numbers** over the picture: the
  gated integrated loudness, the loudness range (EBU Tech 3342), the true peak
  in dBTP and the peak-to-loudness ratio between the last two. They are measured
  over the **selection** where there is one — marked `SEL`, since a figure that
  does not say what it measured is a figure a reader will misread — and over the
  whole take where there is not, which is what an editor's statistics window
  does. An edit under the layer re-measures only the span it touched (widened by
  the filters' memory), so the curve and the numbers follow a stroke without a
  pass over the take.

  Over a **bus** the same measure is a live meter's curve: the host feeds a
  streaming loudness meter from the bus's retained history — the samples, not
  the oscilloscope's overlapping display windows — and draws the readings it has
  taken, at no extra API. It needs the source's **`sample_rate`** to mean
  anything (a 400 ms window is a count of samples), and a view that states none
  draws no curve rather than a curve of the wrong length.

- **A source that cannot measure draws no body.** A peak cache written before
  the format carried the mean square (CLPK v1/v2) has an envelope and no
  energy, and zeros would be a measurement — silence — over samples that is
  not silent.
- **`fills` says the samples are being written as they are drawn**, and it is a
  prop because the host cannot infer it. A take being recorded is samples up
  to the buffer's write frontier and *nothing* past it; a take read from a file
  that one `BufWr` dropped a sample into has a frontier too and is samples
  everywhere. One number, two pictures — so the client that allocated the empty
  buffer is what says which. Set, the view draws up to the frontier and leaves
  the axis past it **empty**, rather than inking the buffer's own zeros (which
  the minimum-ink rule would draw as a flat line across a stretch nothing has
  happened in yet). Live both ways: clear it when the take is finished and the
  whole of the buffer is drawn again.
- **And `fills` is also what makes a host follow the recording**, by whichever
  route it has. A host that **maps** the server's memory reads the write
  frontier out of the shared segment and re-summarizes the frames that
  appeared, needing nothing from the wire. One that does not — a page, or a
  native host on a server with no segment — holds its own copy of the samples
  and cannot: it **subscribes** for the views that asked (`/buffer_stream`) and
  folds the overview the server sends into the picture it holds. One
  subscription covers every such view of every window, so a script sharing the
  connection (a page, where the host and the script are one client) must not
  open its own beside it — the server keeps one per client and the second call
  replaces the first. What arrives is the summary and not the audio, so a take
  that is filling is drawn at the report's bucket wherever nothing finer has
  been read. **Past that it reads**: a view zoomed finer than its summary asks
  for the span it is showing and draws it — so the picture is the same at every
  zoom whichever way the host got it, which is the rule the platform seam is
  judged by. What it asks for is the **samples** of the span
  (`/buffer_getRange`): the server keeps no summary of a buffer to ask a finer
  grid of. Nothing of it is on the wire as a decision: it is an ordinary
  command, and when a host sends it is its own business.

  This holds **while the take records too**, and the frontier is the whole of
  what `fills` does to it: a span is asked for only as far as `written`, never
  across it. Past the frontier there is nothing to read — the buffer holds the
  zeros it was allocated with, and a run over them would claim measured silence
  over audio that has not arrived — while behind it the frames are final, since
  a recorder writes forward and does not come back and the frontier is what the
  writer says it has already written. So a page zoomed to the sample during a
  recording sees the samples behind the frontier, which is what a host that maps
  the segment has always shown: there the samples *are* the mapped cells, so any
  zoom is current with nothing told to it.
- **What `fills` does *not* decide is how the samples arrive.** A host that
  cannot map them reads a buffer standing still back with `/buffer_getRange`
  and summarizes it itself, and a write another peer announces is read back
  by its span; the server measures no peaks (`docs/decisions.md`, "The server
  keeps no command an application's editing made"). A take of an application
  is not a server buffer but a list the host draws from its files. `fills`
  says only that the samples are being written, so the summary is pushed
  rather than asked for. Nothing about this is on the wire: a script says what the view is
  *of*, never how to fetch it.

An `axes` pair works on `/gui_def` and on `/gui_set` alike (there it rides as
its JSON string, the `theme` convention). Everything the container does **not**
own stays where it is: an element's source (`buffer`, `path`, `cache`,
`bus`, `rate`, `channels`, `base_bucket`), its presentation's own parameters
(`fft_size`/`window_size`, `hop`, `db_floor`/`db_ceil`, `freq_scale`,
`colormap`), and every place prop (`w`, `h`, `weight`, `x`, `y`).

**`data` is the one source that is also live.** A `/gui_set data` replaces
**inline** samples, which is how an owner that has applied an edit pushes the
samples that now holds — and therefore how a pending edit can be let go of
without the edit disappearing with it. It is refused on a source that names a
file, a cache or a server buffer: those are re-read by resolving the resource
again, and pushing samples at one would leave the picture half from each.

**`reload` is the other half of that sentence, for a source that is a file or a buffer.**
`/gui_set reload 1` makes the element forget what it resolved, so the loader
reads its file, cache or server buffer again — the way an owner says *the
the samples are where they always were, and the window moved*. A source with nothing behind it
ignores it rather than erasing itself. Between the two, an owner that has
applied an edit can always correct the picture, which is what lets the host drop
a pending edit without the edit disappearing with it.

### The builders keep their names; the wire does not

The old type names **no longer parse**: a node saying `type: "waveform"` is an
unknown type, laid out and not painted, like any type this host does not have.
A GuiDef saved in the old spelling (a bundle, a named def in the host's store)
has to be re-saved from a current client.

What did not change is what a script types. Both clients still offer a builder
under each old name — `panel`, `stack`, `scroll`, `waveform`, `plot`, `scope`,
`multitrack`, `timeruler`, … — as **shortcuts** that build a model node with
the props of one common case, and `layout`, `plane`, `field` and `signal` sit
beside them for the cases no shortcut names. The catalog below is where a
shortcut's own props are documented; what a client *emits* is always the model.

One builder was **renamed** rather than kept: `menu` builds the tree of entries
now, and the chooser it used to build is `choice`. A name cannot be a shortcut
for two things, and the two are told apart by what they report — a menu a verb,
a choice a value.

One name is **unclaimed**: `box`. The catalog spent it on a synonym of `panel`,
and the model wants it for a patcher's box — but a plane's boxes are still its
`boxes` prop, because making them child elements is a change of behavior (ids,
layout, per-box hit-testing and edit-back) rather than of spelling. Until that
lands, `box` names nothing.

## The widget catalog

The names below are **builder** names in both clients, not wire types — each
is a shortcut onto one point of the model above, and this table is where its
own props are documented. The `type` a node carries is always the model's.
The authoritative per-widget reference — every property, its default and its
meaning — is the [Python client's builder
documentation](https://clausters-python.readthedocs.io/), since that is how a
script actually names these. The catalog itself:

| Type | What it is | Notable properties |
|---|---|---|
| `window` | A top-level window (a GuiDef root). Its **`title`** is what its title bar says, and a set changes it at once (in a page, which draws no title bar, it labels the canvas); an application's window leads it with `*` while it holds work its file does not. It opens at its `w`/`h`, 640 by 360 where it says none (a zero is none), and a redefinition keeps whatever size the person gave it. **`remember`** names the key the host keeps what the window was left as under: a window that names one opens at the size it was last left at, closed and opened again or in the next run, over its `w`/`h` and its `hug` (never under its floor), and **its widgets that name themselves find their state as it was left** (the `remember` every widget carries, below). It is the host's, the size in logical pixels, in `windows.json` beside the user configuration (`clausters/` in the platform's configuration folder, `$XDG_CONFIG_HOME` on Linux), in a page at the root of its storage; a headless host remembers only while it runs, and a page keeps no size, since its windows are canvases the page sizes and no hand resizes. What is kept is taken as the window closes or is freed and when the host ends, and laid over a window of the same key the first time it is defined; a redefinition keeps what its widgets are now. **`kept`** hands the window what its document kept of its widgets that keep with the document — the last `"kept"` its owner was told, by their names, at a def or a set — laid over them as a `/gui_set` lays it and not told back. **`document`** is which document the window shows, a number of the owner's that changes when it opens another: a def that names another one carries none of what a hand made of the views (the zoom, the scroll, the selection, the layers, the height of a row), and keeps what is the window's (its panels, its sections folded). The applications name their kind (`Audio`, `Multitrack`, `Score`, `Notes`), which stays the key whatever their page is named. It carries the host's **status bar** along its bottom edge unless `status` is off, with the sections its owner puts there in **`status_items`** — see the section below. **`plays`** says the window's owner plays it: the space bar is then the window's own `play` verb — `/gui_event <window> <seq> <version> "play" <loop>`, the loop switch `L` riding beside it as `1` or `0` — whatever the pointer is over, and the host's own take monitor stays out. Off by default: the space bar over a take is then the monitor's, and over anything else the same verb. **`L` switches the loop and tells the window**: `/gui_event <window> <seq> <version> "loop" <loop>`, the switch's new state, so an owner playing the window changes the pass in progress — looping over the time range a sweep left, or going on to its end — from where it stands, and a stopped one reads the switch on its next play; a take the monitor is playing follows the switch at once. **Home and End** place the position cursor at the start of what is under the pointer and at its end — a take's last frame, a roll's last note, a multitrack's last region — and report it as the `"locate"` a click on the ruler reports, so the owner cues its transport there. **`keys`** names the key table's scopes in force in the window (a list of names, or one), read before its own rows — see "The keys are a table". **`verbs`** declares the scopes the window's application brings — `{"scope": {"verb": chords or {"keys": chords, "label": "words"}}}` — laid into the key table under what the user bound (see "The keys are a table"). **`ask_close`** says the window's owner is asked before it closes: its close mark reports `"close"` (above) instead of closing it, and the owner frees it. Off by default: an owner sets it where the window is the only holder of the work — every application's window but one whose client said it keeps the work (`keeps` of `/gui_app_open`), since that client has what it edits whatever becomes of the window. **`answers`** says the window's owner answers every report (see *Answering an event*): a control then keeps the hand's value until the owner has said what it took. Off by default, for an owner that only listens. **`main`** names the element (by id) the window's commands address when nothing holds the focus — a menu entry's verb, a tool's, a key's. **`progress`** is work the owner is doing for the window — a fraction in `0..1`, with **`progress_label`** naming it — drawn at the right end of the status bar as its name and a bar filled that far, and over the window's content as a panel with the name, the bar and the percent, while it is set; a negative value takes it away. It is the one thing the bar shows that the host did not do itself: an offline render an edit waits on runs in the owner, which alone knows how far it has got. **The panel's Cancel button calls the work off**, and so does Escape while the panel is up and no dialog is: either reports `/gui_event <window> <seq> <version> "call_off"`, and the owner stops what it was doing for the window: an editor's renders stop before their next piece, and what they had written is deleted. **`activation`** says the owner is told when the window comes back or is put away (the `"activated"` verb); off by default. **`history`** gives the window an undo order of its own, kept by the host, read when the window is defined: what a hand does to its controls, bound or not, is an entry per gesture (a hold, a run of steps on one control, a field's typing from focus to blur, a paste), its target the parameter a binding writes (two widgets bound to one control are one target) or else the control; `undo` and `redo` walk it instead of reaching the owner, writing the value an entry stored whatever the parameter holds by then, through the control's binding or as the `/gui_event` a hand would send; a set from outside (a read-back, a `/gui_set`) is no entry, a button never is, and a node's `/node_end` takes its entries out of the walk. A redefinition of the window keeps the order, a `/gui_load` starts it afresh (`history` is authored, the entries never are), and freeing it ends it; off by default. **`dock_page`** says the window is an **application**, on a host with a dock: it opens on a new page of its own, named by it (`Score`, then `Score 2`, and on; the dock's one page instead while that holds nothing), which holds it alone, with no panel's bar over it, and closes with it. A window with none is a panel, and opens on the page shown, or on the first page that is not an application's while an application's is shown; a host with no dock reads nothing in it. The applications name theirs by their short names when their window carries their chrome (`Roll`, `Score`, `Audio`, `Tracks`), and none when it is their view alone; the code editor names the page its own panes are on `Code` (`page_rename` of `/gui_dock`). **An application's page tab says its document**: where its window gives a `dock_tip` (the file it holds), the tab says that file's name, led by the unsaved mark its `title` leads with, and two of one name are told apart by the nearest folder where their paths part (`piece.mei - one`); under a resting pointer the tab says the page's name and the whole path. One with no file yet says its page's name, led by the same mark; that name is in every case what the dock's calls address it by. **`dock_icon`** names an icon the host carries for that tab to lead with, so the kind still reads at a glance; the applications name theirs. **`dock_tab`** says the window is a document: its panel shows it as a tab even alone, as an editor shows a single file, where a panel of one window otherwise shows a bar with its title; **`dock_tip`** is what that tab says under a resting pointer (a file's path), and **`modified`** that the window's work has changes not kept, a dot on its tab in place of the close mark that turns into the mark under the hand. **`dock_fold`** lets its panel fold to its bar where it stands in a column (the `fold` verb of `/gui_dock`, or the fold mark it puts after the panel's grip); off by default, and a panel whose window does not say it has no fold mark and refuses the verb. **`dock_stay`** keeps its panel in the dock it is in: its menu offers no other page and no window of its own, a tab of it dropped on another page stays where it was, and the `undock` verb of `/gui_dock` refuses it (off by default; the code editor's post window says it, since nothing would bring it back). **`closable`** off says a hand may not close the window: in a dock no close mark on its tab or its bar, no Close in its panel's menu. **`header`** names the child whose **strip of tools is the window's header** -- an element that carries one: a `docs` element's way back, where the page is and find, a `post` with `tools` -- drawn in a band along the window's top, the panel header's height (the `panel_h` size role), instead of along the child's own top; in a dock that band is under its panel's bar, which draws its grip and its buttons at the ends and leaves the middle to the strip, so **a panel has one header**: tabs for documents, a tool's strip, or the title. Where the bar shows tabs the strip is a row under them, where the page is at its start and its tools at its end, and it is back in the bar once the window is alone in its panel. **`dock_edge`** (`top` or `bottom`) puts the window along that edge of the dock instead of in a panel: across the dock's width, on every page, at the height `h` it declares, with no bar of its own, never dragged, and a press on it leaves the keyboard where it was. It is how an application gives the dock its bar (its menu and its tools, along the top) and its footer, whose status bar is the dock's (see "The status bar"); the window's `menu` then shares the row with its tree, the titles first and the tree after them, the window stands on the theme's `secondary` ground, and what it holds comes in across by the component's inset (`bar_inset` along the top, `footer_inset` along the bottom), and a host with no dock reads nothing in it | `title`, `w`, `h`, `layout`, `margin`, `gap`, `cols`, `hug`, `status`, `status_items`, `plays`, `keys`, `verbs`, `ask_close`, `answers`, `main`, `activation`, `progress`, `progress_label`, `theme`, `kept` |
| `pane` | A time axis with superimposed signal and curve bodies. One body is in hand at a time; a signal's visualization stack stays inside that body. | `axes`, `link`, `layer`, `hidden`, `label`, `children` |
| `panel` | A nestable container | `layout`, `margin`, `gap`, `cols`, `hug`, `theme`; `title`, `frame`, `ground`, `collapsed`, `split`, `pack`, `divide`, `modal`; on a dialog `description`, `alert`, `wide`, `large`, `popover`, `open` |
| `stack` | A container showing **one child at a time**, the one at `index`: it fills the container, and the hidden pages are neither laid out nor drawn while keeping their place in the tree (so a heavy view keeps its GPU slot and its bus reads across a switch). An `index` outside the children shows nothing — a blank page, not a clamped one. Tabs, a pager and a waveform/spectrogram switch are this plus a control bound to `index` | `index`, `margin`, `hug`, `theme` |
| `scroll` | The **2D workspace**: a container whose children live in a virtual content area seen through a panning, zooming window. General first — the default is the free plane; the constrained scroll views degenerate from it by configuration | `axis` (`both`/`x`/`y`), `zoom` (0 disables the wheel zoom and the wheel then pans along the axis; `"ctrl"` keeps both — the wheel pans, Shift pans x, and **Ctrl** with the wheel zooms — which is what a page of text or of music wants), `content_w`/`content_h`, `view_x`/`view_y`/`view_zoom`, `center` (a content shorter than the view on an axis stands in its middle there instead of at its start, and that axis has nothing to pan), `hug` (as long as the children it flows, scrolling only where there is no room for them), plus `layout` (default `free` here), `margin`, `gap`, `cols`, `theme`. **A plane along `x` that flows a row goes down too where it is held shorter than the row**: the wheel is then its down and Shift turns it across. A plane that pans along one axis and flows its children in a row or a column takes the other axis from them, and never less: a strip panned along `x` is as tall as its row, a column panned along `y` as wide as its widest child, since nothing past that edge could be reached |
| `label` | Static text | `text`, `text_size`, `wrap`, `align` (`start`/`center`/`end`), `live` (the text is a **reading** set many times a second: drawn over the window's kept picture, so a `/gui_set` of it redraws the label and not the window; it then sizes nothing, so it takes a `w`, a `weight` or a `widest`), `widest` (the widest text it will show, whose room it keeps whatever it says, drawn in the figures of one width: a reading that neither moves nor pushes what is beside it), `shows` with `ruler` (the **tempo** or the **meter** of that ruler's axis at its play cursor in place of `text`, see "A mark of the ruler's axis" below; a live label, so it takes a `w`), `dot` (a dot before the text in a role of the theme, a state: `success`, `warning`, `destructive`), `muted` (the text in the dimmed role, as a status line's is), `variant` (what it is, as the design system's: `text`, the default; `caption`, a field's caption over it in the medium weight and flush with the field; `help`, the sentence under a field, smaller and quiet; `badge`, a small pill on the `secondary` fill; `path`, a value read and not typed, such as a folder: a field's box, `field_h` high, with the `border` edge on `muted` at two fifths, its text in the code face at `type_sm`; `code`, a path or a command in a line of a list: the code face at `type_xs`, quiet) |
| `knob`, `slider`, `number` | Continuous controls. `warp` `"exp"` travels by ratios (halfway between 20 and 20000 is 632) over a positive range, and wins over `curve`; `"fader"` makes it a fader ([below](#a-fader-is-a-gain-read-in-decibels)) | `min`, `max`, `curve`, `warp`, `step`, `value`, `default` (the value a **double click** puts back, reported as any change is; none, and a double click is a press) (a control whose parameter a bus drives, `reads` on the parameter, takes a hand on it and passes the wheel, the keys and a paste by, which have no let-go), `label`, `text_size` (`vertical` on a slider; `size` on a knob: `sm` or `xs` is a **dial in a line of controls**, a disc one line tall in the neutral `dial` role with its value beside it and no label drawn, where `default` is a panel's knob; `suffix`: what is written after the value, a unit such as `"x"` for `1.25x`, which a figure typed may leave out; `readout`: off draws no number under the groove, under the knob or beside the dial, and gives its room back, a dial then saying its value in its tip; `ruler`: a scale beside the groove, `"left"` or `"right"` of a vertical slider, `"top"` or `"bottom"` of a horizontal one, and none unless asked: a fader's levels in decibels, or a plain range's values; `stepper` on a number: a pair of arrows that move it one `step` each; `exact` on a number: a figure typed is taken as it is, `step` being only how far an arrow and a drag move it; `change` and `mixed`, a number over several things, [below](#a-number-over-several-things)). A `number` is a **numeric field**: the figure alone in a frame, and typed into with the focus — a digit, a point (or a comma) or a minus starts a figure in place of the value shown, Backspace takes its last character back, and `Enter`, or the focus going elsewhere, sets the value to it within `min..max` and on the `step` (as it was typed with `exact`), reported as any change is; an arrow drops what was typed and steps the value. Its vertical drag moves it one `step` a pixel (a thousandth of the range without one), ten with Shift and a tenth with Alt; the wheel is a knob's. **With `ruler` it is a time** ([below](#a-time-is-a-number-that-names-its-ruler)): `ruler`, `start`, `end`. `label_w` (a `number`'s) says where its label stands, see "A caption beside its field" |
| `button`, `toggle` | Momentary / latching | `label`, `icon`, `mode` (`gate` default / `press`, `button` only), `on`, `off`, `value` (`toggle` only), `text_size`; on a toggle in its `button` view `variant` (`outline`: a box with an edge while it is off) and `lit` (what an outlined one is filled with while it is on, a role of the theme or a color; the `toggled` fill where it names none) and `ring` (`0` to `1`, `0` default: how strong a border in the `lit` color an outlined one has, on or off, which says that there is something behind it); on a button `variant` (what it is for, as the design system's: `default`, the `primary` fill, what a form is for; `outline`, an edge and a shadow on the `background` ground, and what a button that names none is, since it reads on any ground; `secondary`, the quiet fill, the `panel` ground's own; `ghost`, no fill until the pointer is over it; `destructive`; `link`), `size` (its height: `default`, `sm`, `xs`, `lg`, the `button_` roles; an icon alone makes it square), `flat` (the `ghost` variant, whatever `variant` says; held under the hand, a button of any variant is drawn on the `toggled` fill, as a switch that is on, a `link` in the text's ink), `menu` (it opens a menu instead of firing), `default` (the default action of its dialog, which has the keyboard as the dialog comes up when no field takes it, and which Enter in one of its single-line fields presses) and `verb` (a **tool**: a click performs the verb, see "A tool is a `button` with a `verb`") and `chord` (the keys that press it while the dialog it is in is up, whichever of the dialog's widgets has the keys -- `"Ctrl+L"`, spelled as a key binding is; a chord the field being typed in edits with stays the field's); on a toggle `view` (`check` default, the design system's checkbox / `switch` / `button`, its toggle: a ghost button whose on state is the `muted` fill) |
| `text` | An editable string field, drawn as the design system's input: a box with the medium corner on the `input` edge, the `focus` edge while it has the keys | `value`, `multiline` (a text area), `lines` (how many lines tall a text area is), `label`, `label_w` (where the label stands, see "A caption beside its field"), `text_size`, `invalid` (what it holds is refused: its edge in the `destructive` role), `placeholder` (what it shows, quieter, while it holds nothing), `select` (what is selected, `[start, end]` in characters, or one offset for the caret alone; carried out once and kept nowhere, as a key is) |
| `choice` | **One of several**, in one of six presentations over the same `options` and `index`: `combo` (a field with a list that opens under it — the default), `radio`, `segmented`, `tabs`, `pager`, `list`. The value is the index in all of them, so a choice bound to a `stack`'s `index` is tabs or a pager with nothing new on the wire — **unless it has `values`**, a number per option: then the value is the number the chosen option stands for (a list of a plugin's parameter: "Room", "Hall" over `0`, `1`), and a `value` set on it lands on the option nearest | `options`, `index`, `values`, `value`, `view`, `label`, `label_w` (see "A caption beside its field"), `text_size` |
| `separator` | A line between two groups of a strip: upright in a row, lying in a column. With a `weight` it is the spring that pushes what follows to the far edge | `line` (off keeps the space and draws nothing) |
| `progress` | A bar over a `value` in `0..1`, or — with no value — the **indeterminate** form, a band sweeping the bar; that is the only time it keeps the window repainting | `value`, `label`, `text_size` |
| `docs` | **A documentation panel**: the books a program gives it, read as an editor's documentation panel reads them. **`books`** are their tables of contents, a list of `{prefix, title, parts: [{title, chapters}]}`, a chapter `{title, path, children}`, and **`documents`** the Markdown of each document by its path, an object a set of adds to what is held (a path set to `null` takes one away); both ride as JSON. **`roots`** says where the documents were read from: an object from the prefix a document's path starts with to the directory it names (`{"": "/books/main", "pkg/": "/site/pkg/docs"}`); a picture a document names is read from there by the host -- off the disk natively, from the page's storage in a tab -- relative to the document, the longest prefix deciding, and decoded where it is drawn. A picture on the web, under no root, not found or not a PNG or JPEG is drawn as its description. It draws a start page listing every book and its chapters, a book's whole contents, a document (headings, paragraphs with strong and emphasized words and inline code, links, lists numbered or not and nested, tables, quotes, rules, and code blocks in the code's face, Python and JavaScript ones in the theme's `syntax_` roles, each with a **Copy** button that copies it through the host's clipboard, and a block wider than the page scrolled across on its own -- a sideways wheel or Shift with the wheel over it, a bar under its last line saying how far; and pictures, a PNG or a JPEG at its own size, narrowed to the page in proportion), the results of a search, and a text it was given for a name no document has; the text is Inter, in its weights, and code JetBrains Mono. A strip along its top goes back and forward (Alt+Left, Alt+Right; each page kept where it was scrolled), to the start page, and says which book and chapter the page is, the book a press away from its contents; with **`folder`**, the verb that chooses the documentation's folder, it ends in a folder button after find, whose press performs that verb as a menu entry naming it does. A link to another document opens it, relative to the one on screen, at the heading or anchor it names; a link out of the documentation reports `/gui_event id seq version "link" url`. Ctrl+F (`find`) opens a bar that finds in the page, the matches drawn in `find_match` and the current one in `find_current` and brought into view, Enter and Shift+Enter and the arrows stepping through them; Ctrl+Shift+F (`search`), or the bar's **All documents**, searches every document: the sections holding every word of the query (a word matching one that is it, starts with it or is a letter or two from it, a heading weighing more than text), the most relevant first, each a link to the section, where the word is then found. A set of **`open`** goes to a document, `path#anchor` (`""` the start page); a set of **`help`**, `{name, qualname, fullname, text, source}`, opens the section whose heading is the name (an API reference's entry), else a document named after it, else the section that says it most, else shows `text` as `source`'s help on it; neither is kept in a document. The `back`, `forward` and `home` commands walk it. `/gui_query` reports `page` (`home`, `book:prefix`, `doc:path#anchor`, `search:query`, `text:title`), `results` (a search's), `found` (the matches in the page) and `documents` | `books`, `documents`, `roots`, `folder`, `open`, `help`, `text_size` |
| `post` | **A post window**: the lines a session writes, appended as it writes them. A `/gui_set` of a **kind** writes its text: `out` (output), `err` (an error), `result` (a value, written `-> value` and ending its line) and `info` (a notice, which always starts a line of its own); output and errors continue the line left open, and several kinds in one set are written in order. `clear` empties it. Each kind is drawn in a theme role (`text`, `warn`, `accent`, `text_dim`). It keeps **`keep`** lines (20000 by default; the oldest go), wraps a long line at its width unless **`wrap`** is off, and follows the newest line while the reader is at the end: the wheel or the scroll bar moving up stops following, coming back to the end (or `End`) resumes it, and **`autoscroll`** off never follows: turned off it leaves the rows seen where they are, and `End` goes to the end without following. While it does not follow, the text at its top stays there when its size changes. With **`tools`** it carries a strip of tools along its top -- clear, which reports `"clear"`, and autoscroll, which reports `"autoscroll" <0|1>` -- that its window may take as its `header`. A drag selects (two clicks a word, three a line, Shift extends), `Ctrl+C` and the window's `copy` copy exactly what is selected, `Ctrl+A` selects everything; its context menu copies, selects all, clears and switches the autoscroll. Only the rows in view are measured and drawn, so a write of thousands of lines costs the write. `/gui_query` reports `lines` (how many are kept), `autoscroll`, `following` and `selected` (the selected text) | `out`, `err`, `result`, `info`, `clear`, `keep`, `wrap`, `autoscroll`, `text_size` |
| `code` | **An editor of code**: `text` in the monospaced face, its lines one and a half of the face's em apart (as the `post`'s are), with its line numbers (unless **`line_numbers`** is off), the line the caret is on, a selection and the caret, scrolled on both axes; only the rows in view are drawn. It edits as a code editor does: by grapheme, word (Ctrl) and line, Shift extending, Home to the first character that is not indentation and then to the line's start, Ctrl+Home and Ctrl+End to the text's ends, PageUp and PageDown by the rows in view; a press places the caret, two select a word, three a line, a press on a line's number the line, a drag extends; Ctrl+X, Ctrl+C and Ctrl+V and the window's `cut`, `copy`, `paste` through the host's clipboard, the middle button pasting the primary selection; Ctrl+Z and Ctrl+Shift+Z or Ctrl+Y (and the `undo` and `redo` commands) walk its own history, where a run of typing is one step. **`indent`** is a level, a number of spaces (4 by default) or `"tab"`: Tab inserts up to the next level, or with a selection indents every line it touches, Shift+Tab takes a level off, Backspace in a line's leading spaces goes back a level, and Enter keeps the line's indentation and adds a level after a line that opens a block in **`language`** (`python`: a colon or a bracket left open; `javascript`: a bracket), putting a closing bracket that stood after the caret on a line of its own. **`language` also colors it**: the text is read into syntax trees, one for each statement, that every edit updates; only the statements in view are parsed, so the length of the text does not matter, and the rows are drawn in the theme's `syntax_` roles (a keyword, a keyword that moves control or brings a module in, a name, a function, a type, a number, a string, a regular expression, a comment, an operator); any other language is drawn in `text`. A statement whose parse is longer than a key may take goes on in the frames after it, the text keeping the colors it had meanwhile. **It types code as code is typed**: a bracket or a quote typed brings its closer where nothing is written after the caret (a quote only where a string may start, three in Python after two), a closer just put there is typed over, Backspace between the two takes both, and a selection typed over with one is put between them; Ctrl+/ (the `toggle_comment` command) puts the language's line comment on the lines selected, in the column of the least indented, or takes it off when every one has it. **It marks** the other places the selected text stands and, while it has the keys, the bracket by the caret with the one it pairs with (read off the syntax tree, so one in a string is not one), in `bracket_match`, or alone in `bracket_mismatch` when nothing closes it. **Its bar** opens along its bottom: Ctrl+F (`find`) to find, the text selected as the query, with the next and the previous match (Enter and Shift+Enter in it), switches for case, a regular expression and a whole word, the count and which match is selected, the matches drawn in `find_match` and the selected one in `find_current`, and a replacement replaced in the match selected (Enter in it, or Replace) or in all of them as one step (All, `replace_all`), `$&` and `$1` naming the match and its groups in an expression's; `\n`, `\t` and `\\` stand for a line end, a tab and a backslash in a plain query and in a replacement. Ctrl+Alt+G (`go_to_line`) opens it to go to a line: a number, `+n` or `-n` from the caret's, a share (`50%`), each with a column after a colon. F3 and Ctrl+G find the next match and with Shift the previous (`find_next`, `find_previous`), the bar open or not; Escape closes it, Tab moves between its two fields, and a press on the text gives the text the keys back. **It evaluates by telling its owner**, which runs the code: Shift+Enter (`evaluate_line`) reports the selection, from its line's start when only indentation stands before it, or the caret's line; Ctrl+Enter (`evaluate_block`) reports the selection, else the cell holding the caret in a text with cell markers (a comment starting `%%`: `# %%`, `// %%`; a rule is drawn above each), else the top-level statement holding it or, with **`paragraph`**, the top-level statements around it no blank line separates, and moves the caret to the line past it (past the next marker for a cell); each as `/gui_event id seq version "evaluate" code line`, `line` the first one's, from 1, and what was evaluated flashes for a quarter of a second. Ctrl+. (`interrupt`) reports `"interrupt"` and the `restart` command `"restart"`. **Its language help is asked of its owner too**, and drawn in the popup layer: a name begun, a dot, or Ctrl+Space report `"complete" source line column explicit` (`line` from 1, `column` from 0 in characters, `explicit` 1 for the key), once a word, and the owner answers with a set of **`completions`**, a list of `{name, kind, typed}` (`typed`: how many characters of the name stood before the place asked about); the list shows under the word, filtered as the word goes on, walked by Up, Down and the pages, taken by Enter, Tab or a press in place of what was typed, and closed by Escape or anything that is not the word going on, and an answer that arrives after the caret left the word is let go. A `(` or a `,` typed, or Ctrl+Shift+Space, starts following the call: `"signatures" source line column` at every change while it is followed, answered by a set of **`signature`**, `{name, params, index, bracket: [line, column], doc}`, a note over the call with the parameter at `index` bold and underlined, or by an empty one, which ends it; Escape takes it down. The pointer resting on a name reports `"inspect" source line column` (the end of the name), answered by a set of **`inspected`**, `{name, kind, signature, doc}`, a **hover card** over the name: the signature in the code's face, the kind beside it and the documentation under it, written as Markdown as a `docs` page is (its strong words, its code, its blocks), scrolling past `card_doc_h` with a scroll bar in its right inset. The pointer may move into the card, which stays while it is on the name or the card and goes a moment after it leaves both, on Escape, on a press elsewhere or on a key that goes on to the text; over it the wheel and the scroll bar's thumb scroll it and a drag selects its text, which the copy key copies. Ctrl+D reports `"help" text source line column`: the text selected, or the name at the caret. A set of the three answers is applied and kept in no document. **Tab is the editor's**: the focus ring moves on Ctrl+Tab and Ctrl+Shift+Tab from it. A set of `text` replaces the whole text, which is then clean; `saved` marks the text as it is now as the saved one, and with 0 as one no file holds; `kept` says its owner holds the text as it is now, so the next change reports `"dirty"` again although it was dirty already; `read_again` puts a file's text in its place as one step of its history -- only what differs replaced, the caret kept with the text around it -- so an undo takes it back to the text it had, and marks it saved: a file read again after another program changed it. It reports `/gui_event id seq version "dirty" 1` when its text stops being the saved one and `"dirty" 0` when it is that again (an undo back to it included). `/gui_query` reports `text`, `dirty`, `line` and `column` (from 1), `lines`, `selected`, the bar's query `find` and how many matches it has, `found` | `text`, `language`, `indent`, `line_numbers`, `paragraph`, `text_size`, `saved`, `read_again`, `base` (the folder a path dropped on it is written from) |
| `table` | **Rows of data** -- a list, a table and a tree as one element: rows of cells under named `columns` (a title, or `{"title", "w"}` for a fixed width: a length, a size role, or `"fit"`, as wide as its title and its widest cell; the others share what is left, and a list with none is one column with no header), a row with `dim` in the dim ink (`{"cells", "dim"}`: it is there and not in force), one with `check` with a check before its first cell, on or off, and one with `color` (`"#rrggbb"`) with a swatch there, a row with a `depth` under the less deep one above it, and a row with `open` a **branch** that folds what is under it. **The rows are a prop, and there is no second way in**: they ride the def and every `/gui_set rows`, which a host takes inside a frame up to fifty thousand of them (measured: 1 000 rows are 35 kB and 0.4 ms to replace, 20 000 are 700 kB and 7 ms, 50 000 are 1.8 MB and 19 ms, 100 000 are 3.5 MB and 38 ms -- past the 33 a frame is). What bounds a table sooner is its carrier: a datagram holds some 1 800 rows, a stream frame nine times the fifty thousand. A longer list is shown whole and the host says so once a set; it is one its owner pages, holding the rows and sending the stretch a reader is in. Only the rows on screen are drawn; the wheel scrolls the rest. With the focus, the arrows walk the rows, Left and Right fold and unfold, Enter activates, and a name typed selects the first showing row whose cell in the first titled column starts with it (letters a second apart start a new name; one letter again steps through the rows it starts), unless `type_ahead` is off, which leaves the letters, `Home` and `End` to the window's shortcuts. A cell its column cuts is said whole by a tip under the pointer. It reports `"select"`, `"activate"`, `"open"` and, where it was given `sort`, `"sort"`, and the rows are never reordered by the host. A table is as tall as its cell, its rows being data; one given `fit` is as tall as its label, its header and its rows, for a few fields listed in a column (a property sheet). With a `carry` its rows are dragged out of it, and with `drops` they take a carry between them (see "Drag and drop"). Its secondary button opens `item_menu` over a row, the row selected alone first unless it is selected already (reported as a click's `"select"`), and `list_menu` over its header or the space under its rows, the selection left as it is; each is a menu in a menu bar's entries, and with neither nothing opens. With `deletes`, Delete with the focus on it is about its rows and not about what else the window holds: it reports `"delete"` with the ones selected, and with none selected it is refused. With `ruler` and `shows` `"markers"` its rows are a ruler's markers ([A mark of the ruler's axis](#a-mark-of-the-rulers-axis)) | `rows` (a list of cell lists, or `{"cells", "depth", "open", "dim", "check", "color"}`), `columns`, `selected`, `multiple`, `sort` (`[column, "up"|"down"]`, or `[]` for no order yet), `label`, `text_size`, `fit` (as tall as its rows), `lines` (as tall as this many rows under its header; with `fit`, at least that many), `carry`, `drops`, `type_ahead` (on by default), `ruler`, `shows`, `item_menu`, `list_menu`, `deletes` |
| `files` | **A file chooser**, drawn by the host: the entries of a directory -- `..` when there is one above (unless `parent` is false, for an owner that goes up by a control of its own), the directories, then the files that pass `filter`, each with its size and the date it was last changed (in local time: the time for today, then `Yesterday`, the day of the week, the day and month, and the year after that) -- **listed by the host**, from the disk natively and from the page's own storage in a tab (where `/` is its root). Its value is the path of the file selected, so a `text` bound to it follows the selection; `"select" path...` reports the files selected (none for a directory), whether or not the value is bound, with `"entry" <path>...`, the entry selected last, a file or a directory (empty for none), and after it the others selected, and `"pick"` and `"path"` report a file chosen and a directory gone into. **With `multiple` it selects as a file explorer does**: Ctrl (Command on a Mac) adds or takes away an entry, Shift selects a range, from a press or the arrows, the window's `select_all` verb (Ctrl+A) selects every entry, a press on an entry of a selection of several keeps it until the release (so a drag carries them all, and a press let go where it was selects that entry alone), a press on no entry sweeps a marquee that selects the entries it crosses (with Ctrl, adding them), and `"pick" path...` accepts the files selected, excluding directories. Without it a press on no entry lets the selection go. A press on a column's header orders the entries by it (the other way on the column already ordered by; a name A to Z first, a size and a date the largest and newest first), the directories first whatever the order and the selection kept on its files, and reports `"sort" <column> <"up"|"down">`; `sort` sets the order the same way (columns `0` the name, `1` the size, `2` the date). The hidden entries (a name starting with a dot) are left out unless `show_hidden` is on. A name typed over it selects the entry it starts, as in a `table`. Setting `path` lists that directory afresh with nothing selected, also when it is the one shown; a listing the host receives after the chooser moved on replaces nothing. **It changes the storage it lists**, with the **`tools`** its owner enables (none by default) out of `"new_file"`, `"new_folder"`, `"cut"`, `"copy"`, `"paste"`, `"rename"`, `"delete"`, `"upload"`, `"upload_folder"` and `"download"` (the last three a page's, the disk refusing them). **A delete is asked of the owner and never done by the chooser**: picked in its menu, or by the window's `delete` verb (its keys, an Edit menu) while it holds the focus, it reports `"delete" <path>...`, every entry selected and never the folder shown, and the owner asks the reader once and then for the changes (below). Setting **`tool`** to one of the others uses it on what is selected and shown, once, F2 is `rename`, and the window's `cut`, `copy` and `paste` verbs are those tools while it holds the focus (each refused, and drawn disabled in a menu, with nothing to act on). **The tools act on every entry selected**, but a rename, which is of one and refused while several are selected; a download hands each to the browser. **A cut or a copy holds the entries selected and a paste puts them in a folder**: the folder selected, or the one the file selected is in (in a list, the folder shown), moved (once: a cut is let go once pasted) or copied (a file or a folder whole, under its own name or, where an entry has it, its stem with ` copy`, ` copy 2` and on). **An entry, a file or a folder, is dragged** past a few pixels as a carry of kind `"files"` (see "Drag and drop"), with the selection it is in, the first's icon and name beside the pointer and how many beside them, and **where `"cut"` is enabled a chooser takes its own entries onto a folder to move them there**: the folder under the pointer is marked, the one the file under it is in, or the whole list for the folder shown, and letting go moves them; never where they all already are nor into one of them. Nothing a change asks for writes over an entry: a move or a copy to a path taken, and a new file whose name is taken, are refused. A new file's or folder's name is typed in a row of its own at the top of the folder it is made in (a file's from an empty field) and a rename over the entry's name where it is listed (a file's stem selected, so its extension stays), while the chooser holds the focus; Enter gives the name, Escape gives it up and leaves a dialog around it open, a press elsewhere or the focus going gives what was typed, and nothing typed changes nothing. A name that cannot be given (none, one with a slash, one an entry has, shown or not) is refused in the field, which reports `"refused" <tool> <why>` and, once it is typed again or given up, `"unrefused" <tool>`. An owner that has the paths asks for the changes itself: setting **`change`** asks the host for one change, or for a list of them carried out one after the other -- `{"op": "make_folder", "path"}` (with the folders on its way), `{"op": "make_file", "path"}` (an empty file, refused when `path` exists), `{"op": "rename", "path", "to"}` (a rename or a move into another folder, refused when `to` exists or is inside `path`), `{"op": "copy", "path", "to"}` (a file, a folder with everything in it and a link as a link, refused the same way), in a page `{"op": "upload", "path"}` (the browser's file picker, its files copied into the folder `path`), `{"op": "upload_folder", "path"}` (its folder picker, the folder copied into `path` whole; neither copies anything when a file would take the place of one that is there), `{"op": "download", "path"}` (the file handed to the browser to keep, or a folder as one zip of it) and `{"op": "remove", "path"}` (on the disk a file or a folder with everything in it, **moved to the desktop's trash**, and left where it is, with the reason, when it cannot go there: no trash on its disk, or a folder the user's files or the trash are in; in a page, which has no trash, a file or a folder of its storage with everything in it, for good) -- which the host carries out once, on the disk natively and in the page's storage in a tab, and is kept nowhere (a query does not report it, a redefinition does not ask it again); the chooser then reports `"changed" <why>`, empty when it went well, and lists its folder again, with the entries made, moved or copied selected and the folder they went into open (and reported, as `"select"` and `"entry"`). A rename or a move is also reported as `"renamed" <path> <to>`, whichever way it was asked for, for an owner that holds files by their paths, and a file made as `"made" <path>`, for its owner to open. **With `tree` on its folders open in place**: the folder it is on is the root, with no `..` above it, the names are its one column, and a folder is opened and closed by its mark, a double click or the arrows, so it goes into none and reports no `"path"`; a new file or folder is made in the folder selected, or in the one the file selected is in, and a query reports the folders open as `open`. Setting **`refresh`** lists again what is shown, once, keeping what is open and selected; a tree does it by itself as its window comes to the front, and watches nothing in between. **What else is done to a file is its owner's**: `actions` is a list of `{"label", "name", "filter"}`, or of `{"label", "filter", "menu"}`, a submenu holding more of them (left out where none of its own is offered on the file), offered with the tools enabled in the menu the secondary button opens over an entry, which it selects and reports as a press does, each on the files with an extension of its `filter` (every file without one), and reported as `"action" <name> <path>`. In a tab it also says under its rows how much of the page's storage is used, of what the browser gives the page, which a query reports as `used` and `quota` (bytes). Every application's file dialog has its tools over it | `path` (default `.`), `filter` (extensions), `multiple` (default false), `parent` (default true), `sort` (`[column, "up"|"down"]`, default the name A to Z), `show_hidden` (default false), `tools` (default none), `tool`, `tree` (default false), `refresh`, `actions` (default none), `text_size`, `change` |
| `path_bar` | **Where a folder is**: one button per folder of `path` from the root to it, as a platform's file dialog shows the folder it lists, the folder shown drawn on. A click on a folder reports `"go" <path>` (the path up to it), and a double click anywhere on it `"edit"`, for its owner to give the path to a field, as its `chord` does while the dialog it is in is up; it goes nowhere itself. A path wider than the bar is cut from the left behind a `...` that goes to the folder before the first shown, so the folder shown is always there, its own name cut short where alone it is too wide. `/` and a drive (`C:\`) are roots, either separator splits | `path`, `root` (what the root is called, default `/`), `chord` |
| `file_dialog` | **A file dialog**, which the caller asks a file of and hears one report from: the host presents it and answers everything in it. `mode` is what it chooses: `open` (a file, or several with `multiple`), `save` (the file to write), `folder`, or `manage`, which chooses nothing: the storage shown with its tools and a button that closes it (`accept`, **Close** unless it says another), heard as `"cancel"`; `kinds` the kinds of file it reads or writes, each `[name, [extension...]]`, the first chosen; an open also offers them all at once (where it reads several) and every file, a save every file only with `all_files` (for what writes any name), a folder none. `path` is where it starts: a folder, or for a save the file it writes, whose name is then typed; an open and a folder start again where the hand last went, and with no `path` in the folder used last. **Its button acts on what is selected**: a folder's dialog chooses the folder selected, which its field names, or the one typed there, and the folder shown only with neither, which the empty field says; an open goes into a folder selected. Its tools act on the entries selected (a rename on one) or on nothing, never on the folder shown; `manage` selects several, as a file explorer does, and the others as their `multiple` says. It is up while `open` is true, set to open and close it. The host draws it today, in a window and in a page alike, as a `large` modal of its own widgets numbered from the host's ids, as large as the window lets it, its chooser taking the height left (back, forward and up beside a `path_bar` of the folder shown, which `Ctrl+L` or a double click on it turns into a field where Enter goes and Escape gives the bar back; the switch of the hidden files (an eye, or `Ctrl+H`) and the storage's tools as icons at the end of that row, those its mode enables: New folder in every one, with its name typed in the chooser's list and the file's name left alone, Rename of the entry selected in every one but a save, and in a page, outside a save too, the copies and Delete, so a save is the same dialog in both; the places beside the chooser (the root, the user's folder natively, and the folders used recently: those chosen and those the files used are in, from the host's list of what was used, below); a `files` chooser with no `..`, the arrows going up, whose order and hidden files are kept from one opening to the next; in an open whose `kinds` hold a sound file's, or that names none, a row the sound file selected is heard from: its rate, depth, channels and length, a button that plays and stops it (`Ctrl+Space`) and its level, on the applications' engine, which the host opens the first time a sound file is selected, and on a transport of its own (a page's host without the applications has no such row); the name (a save opens with its stem selected) and the file type (a kind chosen filters the chooser), each caption beside its field; a line the tools speak in; Cancel and the accepting button), and none of what they say reaches the caller. A save over a file the folder holds, and a delete, ask first in an alert dialog over this one, which names what would be lost (a delete of several, once for all of them) and has Cancel as its default button, and a save to another folder goes there first and is decided once it is listed; it hears **`"chosen" <kind> <path>...`** (the kind's name, empty for a folder; a save's path named with the kind's first extension unless it has one of its own, as typed under every file) or **`"cancel"`** (Cancel, Escape, the close mark), either of which takes it down. A request says only what a platform's own dialog can say too, so another presenter may stand behind the same element; what a kind's file is written with is asked after, by the caller | `mode`, `kinds`, `all_files`, `multiple`, `path`, `title`, `accept`, `open` |
| `tabs`, `pager`, `toolbar`, `dialog` | **Compositions**, not types: `tabs` and `pager` are a `choice` (in that view) bound to the `index` of a `stack`; `toolbar` is a hugging, packed `row`; `dialog` is a `layout` carrying `modal` | those of what they build |
| `meter` | **A bus level as a meter is read**: the column, the peak mark that waits, the clip lamp that stays and the decibel ladder beside them, over `channels` adjacent buses from `bus` — read from the server's shared segment, one load per channel per frame. The level an audio bus publishes is the **peak of every sample of the block**, held with a decay, so a reader running at a screen's rate sees the transient rather than whatever sample it looked at; at `control` rate the `Meter` UGen puts the same ballistics on any signal. **The scale is decibels** for an audio level (an amplitude is read in decibels or the top 20 dB take nine tenths of the column) and the widget's own `min`..`max` for a control bus carrying something that is not one; `scale` (`"db"`/`"linear"`) settles it either way. A decibel meter bottoms out at `floor_db`, or at the dynamic range of a resolution (`bits`: 16 is -96 dB, 24 is -144, and a 32-bit float takes 24, its significand), and defaults to the 60 dB strip a mix is read on. `ruler` (`"left"` — the default there — `"right"`, or off) is which side the numbers fall on, and a plain range shows its own values where it asks for them; a meter with no room drops them itself, as it drops the ladder that would eat the column. **A meter is thin**: it asks for one narrow column per channel and its ladder's strip and stays elastic on the height, since a level is read by how far up it goes; `w` widens it like any other widget. The column of a level is read by **where it changes colour** — green to the alignment level (-18 dBFS), amber held from -17 to -7, red from -6 to the top — each colour a band of its own, and each change between two of them a 1 dB blend, so a colour reads steady right past the mark it changes at. **The mark** is the held peak: the loudest reading, kept `hold` seconds and then falling `decay` decibels per second, drawn as a hairline because it is the same axis read at another moment; `hold` of 0 draws none. **A range across zero is a signed value, not a level**: when `min` is below zero and `max` above it, the column stands on the zero and runs up or down from it, and there is no mark — a held peak is the loudest an amplitude has been, and on a signed value it would be the magnitude drawn on the wrong side of the zero. The reading at the foot is the channel furthest from zero, sign and all. **A range wholly at or below zero** (a loudness, `-60`..`0`) stands on its bottom like a level, reads its loudest channel, rests at `min` before its first reading and with no bus, and draws no mark either. **`origin: "top"`** turns a plain range over, for what is taken away: the column hangs from `max` and comes down to the value, a gain reduction from `0` to `-24`. It rests at `max`, before its first reading and with no bus, reads its lowest channel, is one colour by default and draws no mark. A plain range ten units wide or more is read to one decimal. **`zones` says what the column is coloured by.** Its default follows the axis: a level — a decibel axis, or a plain range that does not cross zero — is graded as below, and a range across zero is **one colour**, since the grading reads headroom and a signed value has none. `zones: true` grades any meter, and on a range across zero it grades by **distance from the zero**, each side over its own reach, so the same distance either way is the same colour; `zones: false` is one colour, the grading's lowest. An array of `[value, colour]` or `[value, colour, shape]` **stops** is the widget's own, **in the axis' units** (decibels on a decibel axis, the value itself on a plain one): each colour starts at its value, the first also covering everything below it, and `shape` is how it passes to the next stop's colour — `"step"` (the default) holds it to an edge, `"lin"` blends straight across, and a number bends the blend by the same `curve` a `knob`'s travel and an envelope segment take. A blend is taken on the colours **as written**, which is what reaches the screen (the surface is plain; see the configuration chapter's theme). A colour is `#rrggbb[aa]` or the name of a theme role (`meter_low`, `meter_mid`, `meter_high`, or any other), which follows the theme the meter is drawn in; a stop whose colour or shape is neither refuses the whole list, and a `/gui_set` carries the list as its JSON text. `[[-1, "#d04040"], [0, "#40c060"]]` colours a signed value by its sign, and the level scale is itself these stops: `[[-60, "meter_low"], [-18, "meter_low", "lin"], [-17, "meter_mid"], [-7, "meter_mid", "lin"], [-6, "meter_high"]]` on the default floor. Each span is drawn as one quad whose colours the GPU interpolates, a bent one as a few, so a graded column costs a handful of quads however tall it is. **The lamp** over each column latches an over and stays lit through a pause, a stop and the end of a pass, until it is **clicked** (which puts out every other lamp over the same buses, a track's in its header and on its strip) or a new pass begins — the transport the window reads starts to roll, or the count it watches starts again — because clipping is a handful of samples and a reader is not. It is a lamp of what the bus carries, so another `bus` puts it out; a meter given a `source` (a name of the client's for what it is a meter of, such as a file) keeps it while its `bus` changes and puts it out with another `source`. Each column has a **lamp of its own, apart from it** by a gap, as the clip lights of a mixing desk: on a meter that writes numbers it is a line of caption tall, and lit it says **inside it** how far **past full scale** its channel went, in decibels (`+3.2`) — the question a lit lamp raises, since the engine is floating point and the signal is not lost, it has to come down by that much; the meter's tip says each lit lamp's figure whole. A meter that writes no numbers keeps a thin lamp, a share of its height: `readout` off drops **every number the meter writes** — the lamps' figures and the level at its foot. The level at the foot is written only where `reading` asks for it (off by default: the columns and the ladder already say it). A lamp is a box of a fixed size: its figure, the decibels past full scale with two decimals (`+1.11`), is made to fit it rather than widening the meter: it gives up its decimals first, then some of its size, and under the least size it can be read at it is not written, the lamp red and the tip saying it. With `ruler` off as well it is a **bare column**, which is a meter and not a degraded one: it is what a strip of them down the edge of a track header is, where there is room for neither and the picture is the whole of what it has to say. What counts as an over is a **run** of samples at full scale, which only something walking samples can see: `clip` names the first of `channels` control buses written by the `ClipCount` UGen and the widget differences the count. With no such bus the lamp lights on the level alone reaching the top, which is exact for exceeding full scale and blind to how many samples did. A click reports **nothing**: the lamp is the reader's state and not the signal's. **`peak`** says what the level is a measurement of: `"sample"` (the default, the block's largest sample — what an audio bus publishes and the `Meter` UGen reads) or `"true"`, the peak of the reconstructed signal a `TruePeak` UGen writes, which is read against **-1 dBTP** rather than full scale. It takes effect with `rate: "control"`: at audio rate the level is the published sample peak, and calling it a true peak would read the lamp against a ceiling the number never meant, so an audio meter stays a sample meter whatever it is told. | `bus`, `rate` (`audio` default / `control`), `channels`, `scale`, `floor_db`, `bits`, `hold`, `decay`, `clip`, `ruler`, `readout`, `reading`, `peak`, `min`, `max`, `origin` (`bottom` default / `top`), `zones`, `view` (`columns` default / `figure`: the level written in one line after the `label`, and no column; stops given in `zones` color the number), `frame` (off by default: the meter stands on a ground of its own with rounded corners, its contents inset from it) |
| `scope` | An oscilloscope over `channels` adjacent buses from `bus` (trigger searched in the first channel; a lock/free read-out) | `bus`, `rate` (`audio` default / `control`), `channels`, `overlay`, `window_ms`, `trigger`, `hold`, `min`/`max`, `ruler` (ms) / `ruler_y` (value; `"off"` hides) |
| `phasescope` | A goniometer (stereo field) over the audio bus pair `bus` / `bus + 1`, the left leaning up to the left and the right up to the right, as its corners say: the newest 4800 pairs of samples as one line, every one of the default trail at 48 kHz, and what is older as separate points, one pair in so many, fading off the trail in `window_ms` (default `100`, at most `2000`), over the pair's correlation, read over the last 0.6 s whatever the trail | `bus`, `window_ms`, `hold` (freezes both) |
| `spectrum` | A live spectroscope: one color-coded curve per channel over `channels` adjacent audio buses. With `navigable` its **frequency axis** zooms and pans (`view_start`/`view_len`, reported as `"view_x"`), and its **decibel axis** with it: the wheel over the dB strip zooms it holding the level under the cursor, a drag there pans it, and `R` restores it (`y_start`/`y_len` from the floor of `[db_floor, db_ceil]`, reported as `"view_y"`, opened past the two sides as an amplitude axis is). With `bands` it draws an **equalizer's curve** over the spectrum, the response of the bands together, and a point for each that a hand drags — across its frequency, up and down its gain, the wheel over it its width — ("The bands of an equalizer" below) | `bus`, `channels`, `fft_size`, `db_floor`/`db_ceil`, `freq_scale` (`log`/`linear`/`mel`/`bark`; `log_freq` is the legacy boolean alias), `averaging`, `peak_hold`, `navigable`, `view_start`/`view_len`, `bands`, `band_range`, `ruler` (Hz) / `ruler_y` (dB; `"off"` hides) |
| `nodetree` | The server's node graph, live | `group`, `controls` |
| `waveform` | The editor-grade waveform: multichannel lanes, rulers, selection, playhead, linked navigation | the data (`data`/`blob`/`buffer`/`path`/`cache`, or `"keep"`), `channels`, `ruler`, `ruler_y`, `sel_*`, `playhead_at`, `playhead`, `playhead_loop_*`, `y_start`/`y_len`, `link`, `offset` |
| `spectrogram` | The editor-grade spectrogram, the same chrome. Over a live `bus` with a `retention` span it is the **waterfall**: the last N seconds, rolling | the data (or `bus` + `retention`), `window_size`, `hop`, `wintype` (the analysis window's shape, as an FFT's: `0` Hann, `-1` rectangular, `1` sine, `2` Welch, `3` Hamming, `4` Blackman), `freq_scale` (`log`/`linear`/`mel`/`bark`/`note`; `log_freq` is the legacy boolean alias; `note` spans the MIDI notes 0 to 127 with an even step a semitone, about 8 Hz to 12.5 kHz at the default tuning, its ruler and readout naming equal-tempered notes at `tuning`, the reference A4 in hertz, default 440), `db_floor`/`db_ceil`, `colormap`, `normalize` (each frequency band drawn at its own scale, its loudest at the top of the colours), `interpolate`. `keep_analysis` asks, for a view of a list, that each file's summary of the view's analysis be made beside its peaks the first time it is asked and drawn from after that, rather than the shown span analyzed at every move; whoever sets it deletes those summaries with the peaks, by the names `clausters_core::analysis::spectra::beside_peaks_of` gives. Every pixel shows a magnitude the analysis measured: a bin taller than a pixel is a block centred on its frequency, a column wider than one a block as wide as its hop, and a pixel that covers several columns shows their mean power, and one that covers several bins the largest of them. With `interpolate` a bin taller than a pixel is drawn as a curve through the bins around it and a column wider than one as a line to the next, a look that shows between them values nothing measured. All of them are live; a view of a list asks its columns again when the analysis changes |
| `bpf` | A drawable break-point envelope, played by the server's own shape math. It is a **view** as well as a picture: given an axis pair it draws its own field with a time strip under it and a value strip left of it (`y.unit: "value"` is the ladder its values want), and it joins the navigation group `link` names — so a curve stacked with a `timeruler` shares that ruler's window and gutter, and the ruler rules the curve. Both strips default **off**, so a bare `bpf` is the bare envelope it has always been. Standing on its own it says what is under the pointer **on the status bar**, as a roll does, on hover and while a point or a segment is being edited: the point under the pointer — its number, its time and its value against `[min, max]` — or the curve's value at the pointer's time, and the shape of the segment it starts or is over (`lin`, `exp`, `curve -4.00` …). A press on a segment **selects** it, drawn heavier in the selection's color: the `"segment" index` event reports it (`-1` when a press on a point, or a point added or removed, lets it go) and the `segment` prop sets it back, so an editor's controls can act on it. Drawn as a **clip's body** instead it fills the rectangle the clip drew and rules nothing, which is what `points` on a `clip` has always meant | `points`, `min`, `max`, `duration`, `exp`, `warp` (the law its values are read by, by a control's names: `"exp"` is `exp`, `"fader"` a [level](#a-fader-is-a-gain-read-in-decibels)), `editable`, `segment`, and the axis pair: `ruler`, `ruler_y`, `sample_rate`, `tempo`/`tempo_map`/`beat_at`/`quant`, `link`, `steps` (a curve that only steps, by how many steps its range has: every point on one, every segment a hold, no bend — `1`, or `true`, for a toggle's, at `min` or `max`), `trapezoid` (four points with silence at both ends and full level between — a box's fade envelope: the ends cannot be taken, the two corners of the top move in time only and never past each other, Ctrl adds and removes no point, and only the two sloped sides take a press, so a press on the flat top goes to whatever is under it) |
| `pianoroll` | The editor-grade piano-roll: a keyboard, a MIDI-note grid and read-only **OSC markers**. **A note's velocity is inside it**: drawn as its fill, and set with **Shift and a vertical drag** on the note, one step a pixel, the selection's when the note is selected (never 0, which would be a note-off); the same chrome and navigation as the heavy views. Its block keys are the clip's own, one level down (the key table's defaults, see "The keys are a table"): `q` quantizes, Delete removes, Ctrl+C/X/V move a block through the host-wide clipboard, and **`e` splits and `j` joins** — the same two letters a clip is cut and joined with, over notes, and taken **only over a selection**: a roll drawn as a clip's body shares the letters with the clip they belong to, so with nothing selected the key falls through and cuts the clip, which is what `e` has always meant there. The cut and the paste fall on the **window's cursor** (a key gesture has no pointer to read a position from, and the window has one cursor for exactly that; where the roll is on no axis, step entry's own position stands in), **where the cursor is seen, whatever `snap` is**: the grid is a drag's, and the cursor is a time on the clock that no content moves or rounds; a joined run is what **touches on one pitch** (a pitch is what makes two notes one voice, the way a lane is what makes two clips joinable), and both leave in the ordinary `"notes"` payload: a roll holds its own notes and edits them, where a clip asks its owner to, because the owner holds the element. **`lines` is the pitch each line sounds over time**, a list of runs of flat `at value` pairs (the roll's units, the domain's values), drawn over the boxes: a run of joined notes is one line, cut where the next is attacked, and a bend shows where it moves the pitch -- the owner's reading of what sounds (`EventSequence.pitch_line`), never edited here. **A roll given `joins` has an owner that holds events, and asks it instead**: `e` reports `"split" at id...` (the cursor in the roll's units, and the selected notes, which the owner cuts with their keys and curves), and a copy, a cut and a paste report `"copy" id...`, `"cut" id...` and `"paste" position json` (a position in the roll's units and the clipboard's document: the `events` kind, below), and the transpositions (`step_up`, `step_down`, `octave_up`, `octave_down`, of every note with nothing selected) and the selections by data (`select_pitch`, `select_channel`, `select_voice`, `select_staff`, answered with `selected`) report their verb and the selected ids. **`part`** (`[from, to]` on the axis, empty for none) is the part of the axis its owner is editing: the grid out of it is drawn veiled, with a line at each end; the notes out of it are the owner's to name in `dimmed`. **`tool` says what a plain press on the grid does** -- `"select"` (the default: a click selects the note it is on and a drag moves it, a drag over empty grid goes to the container's sweep, a double click there makes a note), `"draw"` (a press on empty grid makes a note, the drag its length), `"erase"` (every note pressed or crossed goes), `"split"` (the note clicked, with the selection when it is in it, is cut at the click as `e` cuts at the cursor) or `"stretch"` (the selection, or the note pressed, scaled in time from its first onset by how far its end is dragged), each one `"notes"` (or the owner's `"split"`) at the release; the modifiers are every tool's, and the selection's are a multitrack's: **Ctrl with a click** adds the note to the selection or takes it out, and **Shift with a click that moves no velocity** selects every note in the rectangle of time and pitch from the selection to it. **Alt on a note removes it, and a drag from there erases every note it crosses**, one `"notes"` at the release, and Alt on empty grid makes a note; **an edge of a selected note resizes the whole selection**, each note's same edge travelling as far. **`tell_marks`** asks the roll to say what the hand marks: at the end of every gesture and every key that changed it, `"marked" id...` (the selected notes' ids, none for nothing), so an owner that shows the selection elsewhere (a panel) follows it, and after a set that gave an id to a note the hand had made and marked; a `selected` it set itself is not told back. **A verb that acts on nothing says why** — `"refused" <verb> <why>`, the same shape a lane's verbs answer with and the same one an unwritable body refuses a press with — because a correct refusal nobody is told about is indistinguishable from a key that does not work | `notes` (`start dur pitch velocity channel` quintuples), `osc` (`time label` marker pairs — **read-only**: a roll edits what has a pitch, and the markers are the timeline's other items shown on the same axis, drawn from a lossy `(time, label)` view of a message whose address the lane has no way to type. A press meant to edit one is refused out loud (`"refused" "osc" <reason>`) and consumed; every other press there goes back to the container, so a sweep still crosses it), `min`/`max` (pitch window), `axes.y.unit` (`"hz"` makes the vertical axis a **frequency** on a log scale: every pitch on the wire -- the notes, their report, `min`/`max` -- is in hertz, the axis is ruled in round frequencies instead of the keys, and a drag moves a note continuously, since a frequency has no semitone to snap to; a log frequency is a linear pitch, so a note sits where a roll in MIDI notes draws it and an octave is the same height either way; a note there is a bar of a **fixed height** centred on a line at its frequency, since a row means nothing on a continuous axis and a bar that grew with the zoom would hide where its frequency is. The window is the pixels edge to edge, so a note's centre reaches either edge, and a drag lands on a **round frequency** — the 1-2-5 step just above what a pixel spans there. Anything else is MIDI notes: a note sits on the row of its **nearest key**, and what it is off that key — the bend a note-on needs beside the key to sound it — is a line inside the box at its exact pitch; a drag moves the box by whole semitones and keeps the bend, and a key past the compass (a frequency no MIDI key can be) is marked by a strip at the edge it is past. `min`/`max` are the **compass** the roll navigates and `axes.y.start`/`len` the slice of it the view opens on: a wheel over the keyboard **scrolls** that window through the compass, a tenth of it a notch, as a piano scrolls its range, and **Ctrl** and the wheel zoom it), `snap`, `note_ids` (the id of each note's event, in the order of `notes`: a roll given them reports every note by its id first), `selected` (the notes marked — by click, Shift+click or a marquee — as the JSON list of their `note_ids`, or of their indices on a roll given none: a `/gui_set` marks them, `[]` clears, and a `/gui_query` names what the hand left marked. It is the picture's, not the data's, so nothing is reported when it changes), `curves` (the **lanes**: `name label min max height` quintuples, curves over the whole roll, each a row under the grid, with its label in the keyboard's column; together they take at most half the roll's height), `layers` (each note's own curves: `name note label min max pitch` sextuples, drawn inside the note whose id is `note` — or, with `pitch` true, a bend in semitones drawn in the grid over the pitches `min..max` from the note, so the line is the pitch the note takes. A layer reaches its last point, **past the note's end** when the curve runs into the release; the note's box stays the span between its on and its off, since it draws the message and not what sounds), `points` (every curve's break-points, `name time value shape curve` quintuples, `time` in timeline samples and a layer's counted from its note's start), `lines` (the pitch lines, above: runs of flat `time value` pairs); `lane` (**one lane at a time**: the name of the row shown under the plane, `velocity` for the notes' velocities, the voice edited alone in notation mode, or `""` for none; **`velocities` says how they are drawn**: `"curve"`, the default, a line through each note's velocity at its start, drawn as every curve is, a break-point per note, through the loudest of the notes that start together with the others hanging from it, or `"bars"`, a bar at each note's start; the notes hold the values either way, so each takes the curve's at its own start. A point is dragged with every note that starts there at that velocity, a bar alone, either with the selection when its note is selected; a drag across the lane is a ramp, and with the `"draw"` tool a freehand stroke, each note it crosses taking the height it crossed it at; each one `"notes"` report. The lane shown takes a share of the roll's height, or **`lane_height`** logical pixels (`0` or absent: its share), with its value ruler in the keyboard's column; **the divider over it sizes it**, dragged as a dock's is, over whatever stands under the plane, and reports `"lane_height" pixels` once at the release, for the owner to keep; and `lane_tabs` (flat `name label` pairs, the lanes an owner offers) draws the tabs that choose it as a row right over the lane, a press on one reporting `"lane" name` for the owner to show it. Without `lane` every row is drawn, one under another); in an owner's notation mode, per note, `marks` (the articulations a page writes on it, one by one with a space between, laid out as `mark_layout` says -- `"row"` along the box, the default, or `"stacked"` at its start -- and placed as `mark_place` says, `"above"` the box or `"inside"` it), `breaths` (a breath, drawn at its end), `labels` (its dynamic, drawn under it) and `tints` (the voice, staff or part its tint tells apart, the first untinted), each a symbol's character or the text it reads as, `slurs` (the section's slurs as flat `from to joined` triples, `from` and `to` indices into the notes and `joined` `1` for one that joins its notes), drawn as `slur_style` says -- `"arc"` over the notes, `"dashed"` (the arc dashed where the slur attacks), `"bracket"` over the highest box, `"band"` behind the notes, or `"none"` -- and `glyphs` (the outlines of those characters, as a window's `glyphs`: the host's one table, which every text then draws them from). The curves are the `curve` element's bodies, pressed and dragged as a multitrack's automation is — a row takes any press on it, and off its line and points a drag draws a ramp over the span it crosses, or with the `"draw"` tool a freehand stroke wherever it is pressed (a click adds a point), the curve outside the span as it was; a layer only takes one on its line or points (its field is the note's) or with Ctrl, which adds a point — and a gesture reports once, on release, as `"points"`. **The hover reads what is under the pointer on the window's status band**, at its right end beside the time and gone when the pointer leaves (nothing of it enters the band's history): over a lane its whole label (the keyboard's cell is too narrow for it) and the curve's value at that time, a break-point's own on a point; over a layer's line the control's, a bend in signed semitones; over a note its pitch by name and number, velocity and channel (counted from 1), and in notation mode its staff and voice, how it is written (`spelled`: its written value, its spelling and its marks) and its dynamic; over empty grid the pitch of the row, `midi` (what the notes are written for -- `"MIDI 1.0"`, `"MPE"`, `"MIDI 2.0"`, or `"Seq"` for no MIDI specification -- drawn in the cell under the keyboard, beside the ruler or, with no `ruler_strip`, beside the lane's tabs), `osc_markers`, `midi_in` (live MIDI painting: the host opens its MIDI input and paints incoming notes — at the running playhead, or step-entry on the `snap` grid; an **MPE** controller's notes arrive with their bend and are retuned as it moves, so a glide is painted as one. The input is the one thing that differs by where the host runs: on the desktop every device connected and the host's fixed input ports, in a page every MIDI input the browser has, which it asks the person's permission for when the first roll that listens is defined; a refusal is logged once and the roll stays editable by hand), `ruler`, `sel_*`, `playhead_at`, `playhead`, `playhead_loop_*`, `y_start`/`y_len`, `link` **`growing`** and **`grown`** draw what is being played into it, as a `multitrack`'s do for a box of notes: the runs that stand, by name, and pieces of them (`{"name", "at", "first", "notes"}`), drawn over the roll's notes and never held or reported. |
| `piano` | The playable virtual keyboard, laid out with real piano proportions; its overview strip pans the visible MIDI range (drag it, or press outside it) and zooms it (drag an edge, or the wheel), and it plays server voices itself when `voice` is set (an `/synth_new` per key press, a `gate 0` per release) | `min`/`max` (visible range; min snaps to a white key), `active_min`/`active_max` (keys outside draw grayed and are inert), `pan` (0 freezes all range navigation), `overview`, `velocity` (fixed; unset = from the press height), `channel`, `voice`/`voice_args` (host-managed voices), `label` |
| `plot` | A plot of a signal: multichannel lanes, x/y rulers, a hover readout, and **views** (`signal`, `spectrum`; the set is extensible); still by default, and with `navigable` the waveform's view, which zooms and pans its axis | `data`/`blob`/`path`, `channels`, `view`, `overlay`, `sample_rate`, `min`/`max` (omit a side to auto-fit it: navigable, to full scale over audio and to the data's extent on a value axis; the string `"auto"` releases it live), `ruler` (`samples`/`time`/`off`), `ruler_y` (`off` to hide; `value` for samples that are plain values rather than audio, with no overs marked and no reconstruction drawn), `navigable`, and for `view: "spectrum"`: `fft_size`, `db_floor`/`db_ceil` (omit a side to fit it to the levels the analysis reached; `"auto"` releases it live), `freq_scale` (`log`/`linear`/`mel`/`bark`). **Every bin is drawn, as a waveform draws its samples**: a pixel column that holds several bins is the span from the lowest to the highest of them, bins wider apart than a pixel are vertices at their own frequency, dotted once they stand apart, and the hover readout names the bin under the cursor; navigable, the decibel axis zooms and pans on its strip as a `spectrum`'s does |
| `valueruler` | A **free-standing value ruler**: the vertical of the view `rules` names, as a strip the document places beside it — the time ruler on its side (above, "A value ruler is the same ruler on the other axis"). The view keeps its unit, window and rows and keeps no strip of its own (`axes.y.strip` off); the ruler draws them at the view's heights and is the view's vertical to the hand | `rules` (the view's id), `dir` (`left`/`right`, which side its view is on — `right` by default), `item_menu` (the menu its secondary button opens, below), `weight`, `theme` |
| `overview` | The **overview** of the view `overviews` names: everything on its time axis in small, with a rectangle over the part in view that scrolls and zooms it (above, "An overview shows everything on a view's time axis") | `overviews` (a widget id), `h` |
| `timeruler` | A **free-standing time ruler**: the shared axis as a strip the *document* places — a DAW's ruler above its tracks. A track's own `ruler` is reserved out of that track's height, so ruling a stack meant picking one track to carry it and to pay for it; this owns its box instead. Joins the group named by `link` — or, with none, the window's own tracks — and labels its window; its ticks are indented by the **group's** gutter (the widest any member asks for) so they stand over the samples they name. **The ruler is where the time range is swept.** Two selections live at once over a stack of tracks or a roll — the **data** one (the clips, the boxes, the notes a rectangle covered: what gets edited) and the **time range** (a span the group keeps, drawn as a band, looped by the transport: what gets played) — and they are told apart by where the gesture began, not by a mode: the body sweeps the first, the ruler the second. So a **drag scrolls** the axis, **Shift+drag sweeps the range** (over a stack or a roll, the one place it is swept, and over the whole of it), the wheel zooms, and a **click places the position cursor** — a drag that never left the slop is where the hand pointed. The slack of a stack places it too; what never does is a click *on* something, which is that thing's. On a signal the range is not a second thing: the frames and the span are one selection there, so the ruler is another hand onto the one the view already has. A track's own `ruler`, a roll's and a signal's are **strips**, not widgets — the press lands on the view — so the rule is read from where it landed: the bottom `ruler_h` of a widget whose editor has a ruler strip on (a unit, and `strip` not off) answers with **this table**, whoever drew it. Over the body of the same widget nothing changes, which is the data selection. **A ruler's strip is the row of its ticks and a lane for each kind of thing its axis states**, stacked away from the ticks: the markers' lane against them, the spans' along the far edge. A lane is there because the axis states the kind, even as an empty list, never because of what it holds, so the first one added moves nothing; and the strip is as thick as its ticks and its lanes, unless `h` says otherwise. **`markers`** are the labelled points on that axis — `time label color` triples — drawn in **their own lane**: each a **tag** in its `color` holding its **number** (its place on the axis, counted from one) and ending in a **point** toward the ticks at the marker's time, from which a **line** runs through the ticks and down every view of the ruler's navigation group, as the position cursor's does, in the marker's colour. Its label is optional text written after the tag, up to where the next marker's tag begins. With no colour of its own a marker takes the theme's series palette by its place on the axis, so neighbours differ. A tag keeps its size at every zoom: zoomed out, tags overlap, a later one over an earlier one, and none shrinks or goes. A label cut at the next tag shows whole on a **tab** of the marker's colour over the tag as soon as the pointer is on it (the host's tooltip, under the tag where there is no room over it). A ruler given no `markers` keeps no lane for them and takes none by hand. **Ctrl+click** adds one, numbered, with its **name open on its tab** -- the keys type over the number, Enter, Tab or a press elsewhere gives it the name and only then is it reported, Escape takes the new marker away unreported -- or removes the one under the pointer; a **double click** on one opens its name to rename it; and a **click** on one locates at the time it was placed at rather than at the pixel. **The tag is the target**, the topmost where tags overlap, and then the text where it is written, in the markers' lane; the ticks' row under a tag is the axis' own. The edit-back is a flat `"markers"` event, and a `/gui_query` gives the list back as the JSON string a `/gui_set` takes. **`spans`** are the labelled stretches of that axis -- `start end label color` quadruples, a timeline's sections -- drawn as boxes in a **lane of their own** along the strip's far edge, each named from its start and shortened to the part in view; a ruler given `spans`, even none, keeps that lane, so a span added or taken away moves nothing else on the strip, and one given none has no lane. **`punch`** is where a recording is kept, `[start, end]` or an empty array for none, drawn over the row of the ticks in the ink of what is recorded, with a line at each end | `markers`, `spans`, `punch`, `ruler_menu`, `span_menu`, `ruler` (the unit), `dir` (which side its content is on — `down` by default here, a ruler above the tracks), `sample_rate`, `tempo`/`tempo_map`/`beat_at`/`quant`, `link`, `h` (its thickness; by default its ticks' and its lanes'), `theme` |
| `multitrack` | **One widget holding a stack of tracks and the clips on them**, on one shared time axis — the `pianoroll`'s shape applied to a multitrack. A roll is one widget holding its notes; this is one widget holding its tracks and its clips, so a client **describes** the multitrack instead of composing a tree of `track` and `clip` widgets, and there is exactly one thing that owns it. A track is a row of this widget and cannot sit in a void. `tracks` is the flat `name label height curves` quadruple array (`curves` being whether this track's automation rows are shown — the header's toggle), `params` what each header is the control of, the flat `track port id` triple array (`port` one of `gain`, `pan`, `width`, `mute` and `solo`, `id` a **parameter** some def declares, see "A parameter: one value that several props name"): a header has the dials and the switches it is given and shows what their parameters are worth, and `clips` the flat `name track offset dur start label source` one, with `offset`/`dur` in timeline samples and `start` in **the source's own frames** (the frame the box's zero reads, which is a question about the samples and not about the timeline), `track` naming one of the tracks and `source` the **server buffer** the box is a window onto — a **negative** number is a box with no contents, because buffer 0 is a buffer and a zero sentinel would make the first take a script loads the one it cannot draw. The samples never cross this wire: the host maps them out of the shared segment or fetches them over its own leg, so two clips over one take are one download and one pyramid — the same carrier a roll's `notes` rides, and **the name is the identity**: the client's own word, never a widget id, so what is drawn and what is reported are addressed by what the script already calls them. A clip naming a track that is not there is **kept and drawn nowhere**, so renaming a track loses nothing. **A box's base view is what its contents are.** A box whose `source` names a buffer draws those samples, in the presentation the widget's `view` names (`"trace"`, the default, or `"spectrogram"` — one word for every box, because every box drawn the same way is the normal case; set again, it turns every box at once, each keeping the take it had read; `keep_analysis`, as a `spectrogram`'s, keeps the analysis the boxes draw beside each take's peaks); a box named in `notes` draws them as a **roll**, fitted to its own pitch range and with no keyboard, no strips and no chrome. Both are drawn by the very elements that stand on their own elsewhere, handed the box's own axis through the body door — a box is a **window onto a picture**, never a second implementation of one, which is what keeps a take in a multitrack and a take in a window from drifting. `notes` is the flat `box start dur pitch velocity channel` sextuples, each note naming the box it is in, the way a clip names its track, and timed in **the frames of the sequence the box is a window onto** — as a take's samples are its own frames — so the box reads its notes through its window (`start`, and `rates` for how many of the sequence's frames one of its samples is) the way it reads a take: a trim moves the window and leaves every note where it was played, and a note that starts before the window is not drawn. A sequence is a time line that **begins**: its box's front edge stops at the sequence's start, as a take's stops at its first frame, and its back edge runs on past the last note as far as a hand pulls it; a note naming a box that is not there is dropped, where a *clip* naming a missing track is kept, because a clip is what a report is about and a note is what one holds. It **places, and never edits what a box holds**: a box's contents draw read-only here, because this widget owns *where* things are and not what is inside them. The multitrack edits non-destructively, so a double click on a box of samples is a press like any other and opens nothing. **A double click on a box of notes reports `"open" <box>`**: the owner opens the roll over the sequence that box reads, and the roll and the box then edit the same notes — the one box a double click opens, since there the two edit one thing. The `notes` prop is set like every other list, so what the roll changed comes back to the box. **The curves are the light views, and they are editable.** A break-point automation is one element in two places, and the place is the whole difference: `curves` is the flat `name track label min max height` sextuples — a **track automation**, which takes a **row of its own under the track it names** and runs the whole timeline, because a track's gain does not begin and end with a box; `layers` is the flat `name box label min max` quintuples — a **clip envelope**, drawn as a **layer inside the box it names**, over whatever that box draws and lasting exactly as long as it does, which is what a box's own dynamic envelope, its pan and its per-box effect parameters are. **The hover reads a curve's label and value** on the status bar — a row anywhere over it at the time under the pointer, an envelope on its line, a break-point's own value on a point — to the precision the curve's range asks for. A layer carries no height, and that shape is the statement: a layer is as tall as the box it is on. **A box is a window onto a source, and an edge stops where the source does.** `loops` names the boxes whose window **wraps**, space-separated, the way `hidden` names the curves that are not drawn — and it is a name set rather than a field of the septuple because nothing here changes it: whether a box loops is what the *multitrack* says it reads past its source's end, and a report carrying the flag would be reporting a fact this widget cannot edit. What it decides is the two things that follow from it: an edge drag on a box that loops may be pulled anywhere (past the end is the beginning again, and before the start is the tail of the iteration before), one on a box that does not **stops at the last frame**, and a box over samples nobody loaded stops at nothing since there is no length to stop at. The picture follows the same statement: a looping box draws its samples wrapped under it, one that does not draws them once and nothing after. **A box is measured in the timeline's samples and filled with its source's frames**, and those are one number only while the source was written at the rate the timeline measures in. `rates` is what says otherwise: the flat `box rate` pairs, `rate` being how many frames of its source one sample of that box is -- the source's own rate against the timeline's, times the region's playrate. A box not named reads one frame per sample, which is every box of a multitrack recorded at its own rate; a 44.1 kHz take on a 48 kHz timeline reads `0.91875`, and without it that box is drawn 8.8% longer than its samples and its edge stops 8.8% short of them. **A negative rate is a box read backwards**: its window's `start` is still the frame its zero reads, the frames go down from there, and the box's picture is drawn **mirrored** in time, samples, spectrogram and layers alike. **`routes`** says how a box's channels read its take's: the flat `box route` pairs, `route` the space-separated take channel each of the box's rows draws (`"1 0"` a swap, `"1"` the right channel alone, `-1` a row drawn empty) — a box's channel matrix in its routing form — or `mix` for a matrix no routing is (a sum, a polarity turned), which the box draws as recorded and names on its label. A box not named draws its take's channels as they are. **`snaps`** is the flat `box offset` pairs, each box's **snap point** in samples from its start: a body drag and `q` put that instant on the grid rather than the box's start, and a box not named snaps by its start. It is a name list rather than a field of the septuple for the reason `loops` is: it follows from the source and the region, so a hand cannot edit it and a report carrying it would be handing back a number the widget was told. **The sound crosses by the same ratio and does not need telling**: the reader a box plays through takes it off the buffer (`BufRateScale`), so what is here is the drawing's half of one rule. And it reaches the dots: zoomed to the sample a resampled box draws **the samples it plays** -- the reader's own linear reading between the source's frames, on the timeline's grid -- rather than the source's frames where they fall, since those are samples nothing produces. **A box's fades are a layer of their own**, named `fade:<box>` in `layers` and `points` — the trapezoid its two fades make, from 0 to 1, with each sloped side's shape on the point that starts it, crossfades over an overlap included — drawn and edited as a `trapezoid` curve: dragging a corner of its top is a fade's length, bending a sloped side its shape, raising or lowering the top between its corners the **region's level** (the top drawn at it, from silence to unity), and the `"points"` report carries it back with every other curve. **A box of samples is drawn at the level it plays them**: each column of its picture is the take's times the box's gain there — its fades, its level and the curve over its `gain` where one drives it (`targets`) — read off that same layer, so the picture follows the curve while it is dragged. Only what sounds is drawn: under a fade, what the fade leaves, and nothing of what it takes away. **`levels`** is the flat `box level` pairs of the boxes not played at unity, the linear gain each plays at, since the layer's top stops at unity and a box normalized or raised plays above it. **`pans`** is the flat `box pan` pairs of the boxes panned, `-1` to `1`, which the sum of a group is added with; a box's own samples are drawn as recorded. A box of notes is veiled, translucent, over the silenced part above each side, so its notes stay in sight. A hidden fade layer shapes and veils nothing. **A box of samples is the audio editor's view of its take, placed**: `lists` is an object, the number a box names its source by to that take's list — the `segments` list a `signal` reads (`channels`, `sample_rate`, `parts`, each part a span of a file with its peaks) — and each box is drawn by that very view, in the box and over the box's window onto the take, so a box zooms to the samples, reads past its summary and draws its layers exactly as the audio editor's window does. A **join** is a list like any other: the parts of the takes it is made of, in the order they play, drawn from the takes' own files and peaks. A take is read once however many boxes show it; what each box holds of its own is what its zoom asked for. `points` is the flat `curve time value shape amount` quintuples for **every** curve there is, rows and layers alike, each naming the curve it is on the way a note names its box — one carrier, because a break-point is a break-point wherever the curve hangs. A curve naming a track or a box that is not there is kept and drawn nowhere; a point naming a curve that is not there is dropped. A press lands on a curve's **own points and the line between them**, never on the rectangle it shares, so an envelope drawn across a box leaves that box draggable by every pixel the line is not on, and the press that takes a curve moves `layer` to that curve's name and says so once. Moving a break-point reports **`"points"`** — the whole list, every curve, the third of the payloads, idempotent and its own inverse like the other two. **Every gesture reports the multitrack, never the gesture.** A clip moved, trimmed or dragged onto another track leaves as one `"clips"` payload carrying the clips as they now stand — the same flat sextuples the prop takes, so applying what came back is the identity. There is nothing for a reader to choose between and no state a hand can put the widget in where the report changes shape, which is what `"clip"`, `"clips"` and `"track"` on a `track` could not say. A press that found no box **declines**, so the slack between clips stays the container's — a sweep there starts a marquee, and a click places the **position cursor**, which is how a mark is put down without reaching for the ruler at the top of the window — and **a gesture that changed nothing sends nothing**. **A multitrack selects boxes**, as a track does: a plain drag on bare stack sweeps a **marquee** and the clips the rectangle covered go into the hand, of every track it crossed — a selection the stack's sweep made is not one track's — and **no band is written**, because the second axis here is the stack and not a value. **A click on a clip selects that one, alone** — decided on release, because a press is not yet a gesture: the same movement is a click or a drag depending on what happens next, and collapsing the selection at the press would let go of a block the hand was about to move. **Ctrl+click adds or removes** one instead, and **Shift+click** selects every clip in the rectangle from the selection to it, across tracks. Grabbing a **selected** clip moves the whole block rigidly, across the stack, clamped as one so a block stopped at an edge does not fold against it; grabbing an unselected one lets go of the block and moves that clip alone, and an **edge** is always one clip's. `q` asks the owner to quantize the held clips (`"quantize"`, below) and Delete asks it to take them out (`"delete"` and their names). **A drag also snaps to the edges of the boxes already on the track**, within a few device pixels: with no quantization a hand never lands one box exactly where another ends, so two of them could not be made to meet at the sample and `j` had nothing to join. It is a snap to **content** and stands beside `snap` rather than replacing it — a grid says where a beat is, this says where the music already is — and a hand that keeps pulling past the tolerance goes on through and **overlaps** them, which is a crossfade and legal. The box under the hand is what snaps (a block travels with it), and an **edge** drag snaps too, which is how a gap is closed by trimming rather than by moving. **A selection is the hand's, not the document's**: no report announces it unless the owner asks to follow it (**`tell_marks`**, on: `"marked"` and the held boxes' names, each time they change, as a roll tells its notes, a set that names a box the hand made among them, and `"tracks_marked"` and the names of the tracks held by their headers -- and `"curves_marked"` and the names of the curves held by the headers of their rows, both stated back with `held_tracks` and `held_curves`, one kind held at a time -- a plain press on a header's free space holds its track, or the row's curve, alone and lets go of the boxes, Ctrl adds one or lets go of it, a folder is held alone and what it holds is drawn with a fainter wash, a press on a box or a sweep lets go of the tracks, and Delete with no box held removes the tracks held, a folder with what it holds, or reports `"curve_remove"` and the curves held), and a script reads it with a `/gui_query` and writes it with `/gui_set selected` — the held clips as the JSON list of their names, `[]` for none — as it does a roll's notes. The header's mute, solo and its three **dials** — the strip's volume, pan and width, each over the range the strip's table gives it — report **under their parameter's id**, as any control of it does (`"begin"`, its values, `"end"`), so a level moved resends neither the tracks nor the clips. The level is a **knob** and not a groove because a header is a narrow band beside a track: a horizontal fader long enough to be read takes the width the name needs, while a dial reads and turns in a square cell like the two toggles beside it. It turns by a **relative** vertical drag (the press itself changes nothing), which is what a dial with no left and right end can mean, and by the same distance every `knob` in this host turns by. Beside them a fourth cell, **`A`**, shows and hides this track's **automation rows**, lit when they are shown. It is offered on **every** track, including one with no automation at all, where the first press **opens a lane** for the **gain**: the owner gives the track a gain curve with no points, which its lane draws as a resting line at the track's level (named in `resting`) and which drives nothing, so the fader stays the hand's until a point is put on the line. A curve with points is heard like any other: hidden is a view's word, so a curve nobody is looking at is still applied. The second press hides what the first made rather than making a second. It reports **`"tracks"`** — the tracks as they now stand, the second of the two payloads — and the owner answers by saying which curves are visible (`hidden`), which is where that fact lives: a row a multitrack shows is the multitrack's, and the toggle is a control over it rather than a second place for it to be recorded. **A track is frozen from its menu**, once the owner gives **`frozen`** — the tracks played from a render of themselves, by name, space-separated, as `loops` names boxes. Its header has a snowflake before its name. **`record_safe`** names the tracks never recorded onto the same way, each with a padlock before its name. **Freeze** is offered where the track (or a track a group of it holds) plays something and is not frozen, **Unfreeze** where one is frozen. A pick reports **`"freeze" <track> [<track>...]`** or **`"unfreeze"`** the same -- every track held, where the menu is over one of them, else its own -- and changes nothing here: freezing is the owner's render, so the menu changes when the owner answers with `frozen`. **A folder folds**: `folders` is the flat `track folder` pairs, by name, each track a folder holds with that folder; `reaching` the flat `track folder level fader` quadruples of what reaches each folder's sum: each output and each send that goes to it, the linear level it is carried at and whether it is read after the track's fader and mute (`1`) or before them (`0`), whichever folder holds the track, and a folder that does not sum read as the group it would be; where the prop is not stated, what reaches a folder is what it holds; `folder_sums` the flat `folder 1|0` pairs of every folder, an empty one among them, with whether it sums (a folder that does not sum has no strip: its header draws its mute and its solo, and no dial, meter or automation; a press on its header holds it with every track it holds; its menu, as every track's, offers *Put in Group*, *Take Out of* its group and *Convert to Group* (on a group, *Convert to Folder*), reported as `"set_folder" <track> <folder>`, the folder empty to take it out, and `"folder_sum" <folder>`, for the owner to answer); and `folded` the folders folded, space-separated — the window's state and not the multitrack's. **A double click on a header opens its name**, in a field over it (the `text` element's, selected whole): `Enter`, a press elsewhere or the window's focus leaving gives it and reports **`"rename_track" <track> <name>`**, the name drawn at once, and `Escape` gives it up; an empty name asks the owner for the track's default. **The nesting band**: down the left of the headers each track has a thin column with its number by kind (`t1` a track, `g1` a group, `f1` a folder, by its place among its kind, whatever its name), at the depth it is held, and a folder's column runs down over every row it holds, so the columns nest as the containment does; the columns take their width from the headers and none from the axis, and a press or a menu on a folder's column beside a row it holds is the folder's. Given `folded` at all, every folder's column offers a fold toggle under its number (`-` open, `+` folded); a track a folded folder holds, at any depth, takes **no row** and draws nowhere, the rows under it moving up, and is still reported in `"tracks"` as it is, so a fold deletes nothing. **A group's row is its sum and a folder's row its minimap.** A group's (one whose `folder_sums` is 1) is one signal, greyed, a row per channel, each column of a channel the sum of the columns of what reaches that channel of the group — the peaks added at the level of their pyramids the zoom reads, the samples added where it reads samples — each box at its gain, its track's fader and the level of the send that carries it, a group that reaches it counted once as its own sum; it shows, holds and edits no box, and in a spectrogram view it draws no samples, since spectra do not add. A folder's is a strip for each box of the tracks it holds, folded or not, in its track's band at its own time, each strip that box to a press, a drag, a sweep and its menu. **Both show what sounds**: **`silent`** names the tracks and boxes that do not sound, space-separated, by the owner's rule (a track's mute, a solo elsewhere, a folder or a VCA muted over it, a box muted); a box of a track muted (or one between it and the row), a box muted and what `silent` names are left out of a group's sum and drawn greyed on a folder's minimap. A row does not read its own silence: a group or a folder muted, or silenced from above, still shows what it holds, its header saying it is muted. **A box muted** (one `silent` names) is drawn greyed on its own track, its samples, notes and ground alike, with a red `M` before its name. **A box locked** (one **`locked`** names, space-separated, by the owner's rule: its position, its length or everything held) has a padlock before its name, and before the `M` of a box both locked and muted. Only what stands still is read; a curve over a mute and what an effect does are not. Each is that box: a press holds it and a drag moves it in time on its own track, reported as `"clips"`, Ctrl and Shift select as on a box, a sweep across the row takes the boxes it crosses, and the secondary button opens the box's menu. **`boxless`** names the tracks that play no regions, space-separated — a bus track, a folder, a VCA: a box does not land on their rows, so a drag stops on the last row that takes one and a carry over one marks nothing, as the owner refuses a box placed there. A press reports **`"fold" <folder>`** and changes nothing here: the owner answers with `folded`. **`automating`** is the flat `name heard` pairs of the tracks that have automation, `heard` a `1`, or a `0` where none of it is: their `A` has a border of its color, shown or hidden, faint where none is heard. **`effects`** is the flat `name heard` pairs of the tracks and the boxes that have effects, `heard` a `1`, or a `0` where every one is bypassed: given at all, every header with a strip has an `E`, lit while they are heard and with its border colored while there are any, and a box named has one beside its name; a press reports **`"show_effects" <track or box>`** for the owner to show that chain, as does **Effects** in the menu of a track and of a box, whose **Bypass Effects** reports **`"bypass_effects" <track or box>`**. **`curves_armed`** names the curves a hand on their control writes into, apart from the tracks `armed` to be recorded on: given at all, the header of a curve's row has a `W`, whose press reports **`"curve_arm" <curve>`**, beside the `A` that turns the curve on or off (`curve_enable`). **`header_controls`** names what the headers show, space-separated (`gain`, `mute`, `solo`, `automation`, `effects`, `arm`, `monitor`, `pan`, `width`, `lanes`, `meter`; all of them when it is not given or `null`): they are laid out in that order whatever the order named, and where a header is too narrow the last of them are not drawn. **`header_w`** is how wide the headers are, in logical pixels (as wide as what they carry when it is not given or `null`): a drag of their right edge sets it, a query reads it and `remember` keeps it. **`reveal`** names tracks to bring into view, an act rather than a value: the rows scroll the least that shows one of them whole, and not at all where one is already, which is how an owner shows the track an edit of its own made below the window (a track added by hand is shown by the host). **`lanes`** is the flat `lane track label height` quadruples of the take lanes a track holds and does not play, and **`lanes_shown`** the tracks whose lanes are drawn, space-separated — the window's state, like `folded`. Given `lanes_shown` at all, every track that holds such a lane offers a lanes toggle (`L`, lit when shown), and a press reports **`"lanes" <track>`** for the owner to answer with `lanes_shown`. A shown track's lanes are rows of their own under it, before its curves, each named in its header; **`lane_clips`** are the boxes on them, in the `clips` septuple with the lane as the track, drawn as a track's boxes are and veiled, and never held, moved or reported in `"clips"`. A drag over a lane sweeps a span of it (its ends pulled onto the lane's box edges) and a click on one of its boxes takes the box's span; either reports **`"promote" <lane> <start> <end>`**, in timeline samples, for the owner to write into the comp. **`armed`** names the tracks armed for recording, space-separated, and **`monitors`** is the flat `track way` pairs of those whose input is heard (`auto` or `on`; one not named is off), both the owner's; **`inputs_wait`** names those of them that are `on` and whose input is not open yet, whose switch is lit as an `auto` one's and says to press it. Given at all, every track that plays regions offers an arm toggle (`R`) or an input switch (`I`), and a press reports **`"arm" <track>`** or **`"monitor" <track>`** for the owner to answer. **`recording`** is the flat `track from to` triples of what is being recorded, in timeline samples: a block over the track from `from` to the play cursor, no further than `to` unless it is `-1`. **`growing`** names the boxes being recorded, space-separated, and **`grown`** is what was added to them and to the curves being written, an array of pieces: a stretch of samples (`{"name", "track", "at", "rate", "start", "channels", "first", "stats"}`: the box starts at `at` and reads the take from its frame `start`, `rate` of them a timeline sample, and `stats` are the minimum, maximum and mean square of each channel in each bucket of 256 frames from bucket `first` on), a run of notes (`{"name", "track", "at", "to", "first", "notes"}`: the box is `to` long, and its notes from the `first` on are these `start dur pitch velocity channel` quintuples, counted from `at`) or a span of a curve (`{"curve", "from", "to", "points"}`: the points in the span are these and no other). A piece says what its stretch is, so one said twice changes nothing; one that names no growing box, or that leaves a gap after what is there, is not read; and only the part of the window it reached is drawn. They are drawn as boxes are and are never held, moved or reported, and a box no longer named goes. **`heights`** is the flat `track link` pairs, by name, of the tracks that share their row's height: a row resized, by its edge, resizes every track of its link, the height staying the window's. **And a track shows what it produces**: `meters` is the flat `track level mark channels` quadruple array — the control buses that track's meters write, the level run and the run of held peaks, one bus per channel each — and the host reads them itself every frame out of the shared segment, so a level that moves every block costs no message. A prop of its own rather than two more fields on `tracks`, because `tracks` is what a hand *edited* and a bus number in it would be a number the host was expected to hand back unchanged. What it draws is a thin column per channel down the **right edge of the header**, over the amplitude that track is producing after everything has been applied — its clips' own gains, its curves and its fader — in **decibels** against a -60 dB floor (half of unity is -6 dB, which is a tenth of the way down and not half), with the held peak as a hairline across the column. Its width follows the channel count and nothing else, so a moving level never moves the controls under it, and a track with no entry draws no strip at all, which is what a multitrack nobody is playing looks like. **The header is a surface, not a shelf for three buttons**: the space beside them is where the *track* is addressed, and its **bottom edge** is where the row's own height is — a drag there is the vertical zoom of one track, which is what a hand reaches for when one take needs to be read closely and the rest do not. That height is **screen state**: nothing on the wire sets or reports it, and a `tracks` payload's own `height` is laid under whatever a hand set, so a level moved or a track added does not take a reader's zoom away with it. **The wheel reaches the stack too**: over the **headers** the plain wheel **scrolls the stack**, clamped so a stack that fits does not move and one that does not cannot be pushed past its last row, and `Ctrl`+wheel **zooms every row at once**, in proportion (held where a row would pass its floor or its ceiling); one row alone, a track or an automation row, is sized by dragging the bottom edge of its header. Over the tracks the wheel is the time axis's: plain it zooms the time and `Shift` scrolls it, as on every view with a time axis. A plain wheel is still the time axis', which is what it is over every timeline view here. **A modifier is taken whether it moves anything or not**: passing an unusable wheel on is the right rule for a *surface* under the pointer and the wrong one for a modifier, which is an address rather than a place — a stack already at its end does nothing, rather than letting the stack zoom under the hand at the moment it reaches the last track. A press on an **automation row's** header addresses no track at all — a curve is drawn in a row of its own under the track it belongs to, so the band beside it is that row's label and selects, adds and removes nothing. A **click** there selects that track and says so (the wash and edge a held clip is drawn in), which is the second coordinate a paste needs — the position cursor says *when*, the selected track says *where*; a **double click** there is a click like any other: a track is asked for by a double click on the band under the last header, the column's empty space that holds the tracks, where there is no track to point at and nothing else could be meant, and the new one lands at the end; and **Delete** with a track selected and no box held removes that track **and everything on it**. All three report `"tracks"`, because a row report is the multitrack's tracks: a name that is no track's id is a track a hand made, a track the report leaves out is gone with its boxes, and the order is the report's. A selected track is the **hand's**, like the box selection: nothing on the wire sets or reports it. **The keys, over the held set and across the stack**: `q` reports `"quantize"` with no arguments and moves nothing, since how a held group lands on the grid (whole, by its earliest clip's snap point) is the owner's rule, **`e` splits and `j` joins** — the same two letters a clip is cut and joined with on a track, and the same the roll spends on notes — Delete takes the held boxes out, and `Ctrl`+`C`/`X`/`V` move a block through the host-wide clipboard, in the same JSON form a `/gui_set clips` accepts. `e` cuts at the **window's cursor** (a key gesture has no pointer to read a position from), and the window over the contents moves with the cut, so the second half reads on rather than restarting; the host **mints the new clip's name** from the one that was there, the way it numbers a marker it adds, and it comes back in the report like any other. A join is a **track's**: a track is what makes two clips joinable, as a pitch is what makes two notes one voice. A paste needs **two** coordinates and has both, and they anchor the block at **two different boxes**: in time it starts at the **earliest** of them, which lands on the cursor, and in rows at the **topmost**, which lands on the **selected track**. Everything else keeps its distance from those two, so the selected track is where the block *begins* and nothing is ever pasted above it — boxes from tracks 2, 4 and 1 pasted onto track 3 are tracks 4, 6 and 3, gaps included. A block pasted onto a track is the same block, so what is kept is its shape and not the row numbers it was cut from. With no track selected the rows are the ones it came from, which is what a paste back into the same multitrack means. A block that would run **past the last track** is refused out loud (`"refused" "paste" …`) rather than flattened onto it: the multitrack gains no track from a paste, since making one is a verb of its own. **The block is the owner's**: a copy, a cut and a delete report `"copy"`, `"cut"` or `"delete"` and the held boxes' names, and the owner puts the regions whole on the clipboard (the `regions` kind) for the first two and takes them out for the last two, closing the time they leave where its ripple says so; a paste reports `"paste" at track clipboard` (the cursor, the selected track's index, `-1` for none, and the clipboard's document) and the owner places the regions, so a box travels with everything its region is, not what this widget draws of it. *(These letters are the key table's defaults for the verbs `quantize`, `split`, `join`, `delete`, `copy`, `cut` and `paste`, which the widget performs; see "The keys are a table".)* | `tracks`, `clips`, `lists`, `notes`, `curves`, `layers`, `points`, `layer`, `hidden`, `off` (the curves **turned off**, by name, space-separated: each is drawn in quieter roles, its row's name says *(off)*, and it is edited as any other; a curve's row's menu turns it on or off and removes it, reported as `curve_enable curve 1|0` and `curve_remove curve`, and the track's and a box's menus do the same for each of their curves), `loops`, `frozen`, `boxless`, `folders`, `folder_sums`, `folded`, `summed` (the folders whose row shows the sum of what they hold, a name set, any other's being its minimap; not given, those that sum), `sums` (the sums measured, flat `folder source frames` triples: each draws the take `lists` names by that number over the folder's row, in the place of the peaks added from the boxes), `tracks_hidden` (the tracks out of sight, a name set: each takes no row and draws nowhere, as those a folded folder holds, and is still reported in `"tracks"`), `heights`, `curve_regions` (flat `curve start end label` quadruples: the spans of a track curve that are objects, each drawn as a named band along the top of the curve's row, in the lane a ruler draws its spans in), `rates`, `routes`, `levels`, `silent`, `locked`, `snaps`, `colors` (flat `name color` pairs, `"#rrggbb"`, a box's or a track's: a box's fill is tinted with its own color, else its track's, and a track's header carries its color as a strip down its left edge), `targets` (flat `curve port` pairs: the port of its owner's strip each curve drives, by the strip's table — a curve over a **toggle** port, a mute, is edited as steps, each point landing on off or on and each segment holding its value, and the context menu offers a curve over each port an owner has none over; a curve over a control of one of its owner's effects is written `fx/<id>/<control>`, the track's instrument being `0`), `warps` (flat `curve warp` pairs: how the range of a curve is drawn where it is not straight, by the names a control's `warp` has, `exp` for a frequency; a level is drawn by the fader's law without saying so, and a segment goes straight in the control's own unit, so it is drawn bent on such a lane), `stepped` (flat `curve count` pairs: the curves **that only step**, an effect's switch or list, each with how many steps its range has; a mute's steps without saying so), `fx_ports` (flat `owner port label` triples: the controls of each track's instrument and of its and its boxes' effects a curve may drive, which only the owner's catalog knows, offered by the context menu beside the strip's ports as **Add *label* Curve**; a pick reports `"curve" owner port`, as a strip's port does, and the owner, which knows the value the control stands at, keeps it in the effect for the curve's resting line), `box_menu`, `fade_in_menu`, `fade_out_menu`, `track_menu`, `lane_menu`, `curve_menu` and `area_menu` (each a menu, in a menu bar's entries: what the context menu over a box, over its fade in or its fade out (before the `box_menu`, and alone over the fade's line, the entries of a submenu listed in its place), over a track, a group or a folder, over a take lane's row and over an automation row (each of those two before the `track_menu`), and inside the time range lists after the item's own entries -- inside the range, over its boxes as over the slack, the `area_menu` alone, holding and letting go of nothing -- the press holding the item as a click does and telling the owner so before a pick; each entry names a verb of the window, performed and shown available or checked as the bar's are), `resting` (the curves **with no points yet**, by name, space-separated: each is drawn as its parameter's value, a flat line in the quieter roles a curve turned off is drawn in, and drives nothing; a point put on it or moved writes its points, and the owner stops naming it), `tell_marks`, `meters`, `selected`, `view`, `gap`, `snap`, `label`, `ruler`, `tempo`, `sample_rate`, `markers`, `sel_*`, `cursor`, `playhead_at`, `playhead`, `playhead_loop_*`, `link`, `theme` **`automated`** names which parameter each track automation moves, as flat `curve port` pairs (only the owner can say, since it reads what a curve drives in the document): so a dial of a port one moves offers no way back to its default, since a hand on it holds the parameter rather than setting it. |
| `patch` | A **directed, typed patcher**, drawing both levels: boxes with **inlets on top, outlets on the bottom**, a **cord** per `outlet -> inlet` connection, **coloured by rate** — contrasting primaries at one width — audio (`ar`) red, control (`kr`) blue, init (`ir`) yellow and dashed — colour carries the rate. At **level 1** (a `GraphDef`) a cord *is* a server bus (not drawn — the client names it); at **level 2** (a `SynthDef`/`FaustDef`) a cord is an internal UGen wire. A **canvas**: a box with `x`/`y` places freely; a box **without** `x`/`y` takes its slot in the host's **layered (Sugiyama-style) auto-layout** (ranked by longest path to a sink, so inputs sit above their use and sinks at the bottom). Boxes drag (`"move"` flows back) — a box already selected carries the whole set — a click or a marquee on empty canvas selects, through the container's own `select` step (a click is a rectangle of no size, so it lets go), and inside a `scroll` workspace the whole patch pans and zooms; the labelled panel frames whatever boxes it holds | `boxes` (each `{def, inlets, outlets[, x, y, role]}`; a port is a bare name (audio) or `{name, rate}` with `rate` `"control"`/`"init"`; `role` `"source"`/`"const"` only tags a box for drawing — a `const` value box gets a distinct fill — the layout ranks every box by its cords), `cords` (a flat `[from_box, outlet, to_box, inlet, ...]` list, indices within each box's inlet/outlet lists), `label` |
| `score` | An **engraved music-notation page**. The client engraves a score and sends a *display list* — a glyph-outline table keyed by SMuFL codepoint plus placed glyphs, staff lines, stems, beams, slurs and text in page units — which the host fits into the widget and tessellates into the same triangle mesh as the rest of the chrome. Every primitive carries the MEI `xml:id` it was engraved from, so a click names an element (`"element"`), a drag on a **note** transposes it (`"transpose"`, naming the staff position reached; only what has a pitch drags, by what the page says each id is in `kinds`, so a slur, a time signature, a rest or a staff is selected and never displaced), in note entry a plain press on a staff names a place to write (`"enter"`: the column it fell in, the staff position and the staff), a **double click on a text** — a title, a name, a footnote — types over it where it is drawn (`"text"`, on a page that is `editable`: the whole of it selected; a press on it is a field's -- the caret placed, a word at two clicks, Shift extending, a drag selecting -- under the I-beam; Enter, the focus leaving or a press elsewhere on the page writes it, Escape leaves it as it was) and the page shows a playback cursor over its own timemap | `vb` (the `[width, height]` page-unit viewBox), `glyphs` (hex SMuFL codepoint → outline path `d`), `prims` (the placed primitives, each with its `id`), `cursors` (the cursor track: `t` in ms → `x`, `y0`, `y1`), `step` (page units per diatonic step), `elements` (the ids that name a **sounding element**, as against the staff and layer furniture that also carries one — the engraving walk knows, and a renderer cannot re-derive it), `systems` (each system's `[y_top, y_bottom]`, which tells a grand staff from two systems), `kinds` (each id's engraver class — `note`, `rest`, `slur`, `clef`, … — read against the core's table of what a kind admits; a page naming none drags nothing), `said` (what each id is, in words, by the model that wrote the page — a note's pitch, value and measure, a measure's number, a mark's kind — which the status bar shows for the element under the pointer; a page from elsewhere says none), `display_list` (the whole drawing replaced live, as a JSON string), `playhead`, `playhead_at`, `playhead_loop_*` (ms), `sample_rate`, `selected` (the selected elements: one `xml:id`, or a list of them — as a JSON string over OSC — each drawn highlighted; a query answers one id as itself and several as the list), `editable` (opt into pitch editing; off = a read-only view), `entry` (the page is in note entry: a plain press on a staff writes rather than selecting or dragging), `edit_cursor` (where note entry writes next: `{"at": <xml:id>, "staff": <n>, "end": <bool>, "into": <0..1>}` covers that element's column on that staff of its system, or stands just past it with `end`, or that share of the way to what is drawn after it with `into`, for a time inside a long rest; the empty string draws none) |
| `canvas` | A script-supplied WGSL shader over the widget area | `shader`, `params`, `buses` |

**A data view names a bus and a rate.** Every live view — `meter`, `scope`,
`phasescope`, `spectrum` — reads from **`bus`** (default `0`, the first
hardware output) at **`rate`** (`"audio"`, the default, or `"control"`), over
`channels` **adjacent** buses where it takes several. A bus is a bus: the rate
says how its values are obtained, not what kind of thing it is. Nothing on the
wire names a recording ring — when a view needs an audio bus's samples, the
**host** asks the audio server to record it (`/bus_tap`, see
[`schemas.md`](schemas.md)) and stops when no open view draws it, and the
server publishes in its segment where those samples landed. A `meter` needs no
recording at all: it reads the per-bus level the engine publishes every block.

**Logical pixels, and the one place that is not.** Every length the wire declares — the place props `w`/`h`/`x`/`y`, a container's `margin`/`gap`, a `window`'s `w`/`h` — is a **logical** pixel: the host multiplies it by the display's scale, so a `h: 28` strip is a 28-pixel-looking strip on an ordinary monitor and a 56-physical-pixel one on a doubled HiDPI screen, and a script never asks what it is running on. `text_size` is logical the same way (it is a glyph scale, so it scales with the rest instead of the font staying tiny). The scale is one number per window, taken from the system natively and from `devicePixelRatio` in a browser, and the sizing table resolves against it **once per change** — never per frame.

The exception is a `plane` workspace's **content plane**: its `content_w`/`content_h`, its `view_x`/`view_y` pan and its children's place props are content units, and what turns them into pixels is `view_zoom` — physical pixels per content unit, because the plane's pan and zoom are written in the pixels the pointer moves. What the display scale does there is set the **default zoom**: absent a `view_zoom`, a plane starts at the window's scale, so one content unit is one *logical* pixel and a patcher's boxes come up the size they are meant to look. Name a `view_zoom` (in the tree, or by turning the wheel) and it is literal from then on; **`/gui_set view_zoom 0`** (or any non-number) clears it and hands the plane back to its default, which is the only way to ask for a default that has no number of its own — the same shape an empty `theme` uses to drop an overlay. Same split in the heavy views (`waveform`, `spectrogram`), which resolve their signal against physical pixels. So: chrome is logical, a navigable plane is its own — and its zoom is where the two meet.

**Why the default is the density and not a fit to the content.** A plane's content unit is a *display* unit: a patcher box is 96 units wide because that is how wide a box should look. Fitting the zoom to the content instead would make a box's apparent size follow **how many boxes there are** — a three-box graph huge, a fifty-box graph unreadable — and re-zoom the plane on every edit. Zoom-to-fit belongs to a key, not to the default. The distinction generalizes: a view whose content unit is *data* (a `waveform`'s sample, a `pianoroll`'s semitone, a `score`'s staff step) keeps its own window and the display scale must not touch it — a denser screen means more detail over the same span, not a different span.

**Theme groups and the `color` prop.** The host draws every chrome color from one theme — a table of named roles, loaded from `[gui.theme]` or `--theme` (see the configuration chapter) — and the wire customizes it with the same partial table, recursively. A **container** (`window`, `layout`, `plane`, `field`) may carry a `theme` prop: a JSON object of `"role": "#rrggbb[aa]"` entries overlaying its parent's theme for its whole subtree — a **theme group**, a style scoped to the function of a set of widgets (the transport bar dimmed, the recording strip warm) rather than to any individual part. Groups nest: an inner table overlays the *inherited* one. The leaf case is the single `color` prop on **any** widget — one hex, or the name of a role (`"series_2"`), which follows the theme, that re-seeds just the roles carrying that widget's function: the accent family (a slider's handle and fill, a button face, a meter's bar), the trace, the first color of the multichannel series cycle, a clip's body. Both are live via `/gui_set` (`theme` rides as its JSON string; an empty value clears), and a `theme` on a GuiDef root persists with the named def, so a standalone bundle ships its look with zero host configuration. Overlays resolve when a def arrives or a set changes them — each widget ends up holding one resolved theme — so the per-frame path pays nothing; there are no selectors and no per-part rules, deliberately. A **window** may carry a `metrics` prop beside its `theme`: a partial `{"role": number}` table over the sizes its application is laid out with, live the same way. Every other place a widget names a color (a marker's, a span's, a row's swatch, a track's, a meter's zone) takes a role's name as well.

**The `opacity` and `radius` props: the two paint capabilities.** Both are declared on **any** widget, both are live via `/gui_set`, and a negative number clears either back to the default — there is no number in either range that means "say nothing", which is the escape an empty `color` is. `opacity` (`0`–`1`) is a **group's** property like a theme group: it multiplies down the whole subtree, so a control at `0.5` inside a panel at `0.5` draws at `0.25`, and it resolves at the mutation point exactly where a theme does. `radius` is the corner radius of the boxes a widget draws, in logical pixels, and it applies to that widget alone — a rounded panel says nothing about the controls in it; each box clamps it to half its shorter side, so a widget's own frame and focus ring round while the hairlines inside it (a divider, a tick, a track edge) keep their shape.

What each one is bounded by is worth knowing before it surprises you. The fade is **per-primitive alpha**, not layer compositing: two overlapping shapes inside a faded widget show through each other, because there is no second target to compose them on. And it fades the flat drawing — chrome, controls, text; a heavy view's picture (a `waveform` trace, a `spectrogram` texture, a `canvas` shader) is drawn by its own pipeline and keeps its own opacity. The radius changes the drawing and not the box: a widget's rectangle is what it is laid out and hit-tested against, corners included.

**Where a window is drawn is the host's, too.** A host started with `--dock` (`GuiBridge.dock(canvas)` in the browser, with `GuiBridge.resizeDock` sizing it as `GuiBridge.resize` sizes a def's canvas) draws every window-rooted def as a **pane** of one window, instead of a window each. Nothing a window is told changes: a pane is a window to every command and every event — its `/gui_def`, its `/gui_set`s, its `/gui_event`s, its `/gui_capture` (the pane's own picture, at the pane's size) and its `/gui_closed` — and a pointer or a key reaches the pane it lands in. The dock arranges its panes in **splits** (side by side or one under another, each part with its share of the room) whose leaves are **panels**: a pane opens as a column of its own at the right, and a panel shows one pane at a time. Every panel has a **bar** along its top: a grip to drag it by, its window's `title` -- or, for a panel of several windows or of a document (`dock_tab`), a **tab** for each, with a close mark each -- a button that opens the panel's **menu** and, for a panel showing no tabs, a close mark. A hand drags the line between two parts to move it; drags a panel by its grip (or its title) and a window by its tab onto another panel — into its middle to join its tabs, near one of its edges to stand beside it, with the place it would land shown while it is dragged (a drop zone: a dashed edge in the `focus` role over that role at a fifth, inset by `zone_inset`, with the zone's name — `Left`, `Right`, `Top`, `Bottom`, `Tabs`, a page's, `New window`) — or out past the dock's edge, which gives the window one of its own; presses a tab to show its window and a close mark (or the middle button on the tab) to close it, as the window's own close mark would; a tab rested on shows its window's `dock_tip`. The menu (the button, about the window shown, or the secondary button on the bar or on a tab, about that one) begins with what the window's `header` does -- its strip's tools, each performed by the element that has it, as a press on the tool is, with the window's tab brought to the front -- and then lists the panel's tabs and splits a window right or down, moves it to a page that is not an application's or to a new one (not a window that says `dock_stay`), moves it to its own window (in a browser, a page of its own; never for a window that says `dock_stay`), closes the other tabs, closes it; Escape or a press off the menu takes it down. **Every window the host opens is a pane**: a client's `/gui_def`, an application's `/gui_app_open` and a window a gesture opens (a box's roll) alike; a host with no dock opens each as a window of its own, as it always has. A window taken out stays out, a redefine included, until it is put back or closed. **The dock has pages**, each an arrangement of its own, switched by a strip of page tabs along its bottom, shown while there are two or more (a panel's menu moves a window to a new page). **An application is a page**: a window that names one (`dock_page`) opens on a new page of its own, which holds it alone -- no panel's bar over it, no pane dropped, placed or moved there, and it goes on no other page -- and every other window on a page that is not an application's. A press on a page's tab shows it and its cross closes it, every page's but the first; an application's cross closes the application, asked as its own close mark would ask, and its page goes with it. A page's tab has no menu. A pane's tab dropped on the tab of a page that is not an application's moves the pane there. A pane may be on several pages, at a place of each's, or on none. **A window along an edge** (`dock_edge`) is on none and on all: the bars along the top, then the panels, then the page strip and the footers along the bottom. **An application on its page shows its menu in the dock's bar**: where a window along the top edge carries a `menu` (an application's bar), a panel's window with a `menu` on the page shown draws no bar of its own, and the edge bar shows its titles in place of its own, in the same bar the host draws for every window -- the one that last had the keyboard, where the page shows several. A pick there is that window's, as from its own bar: an entry that flips a state flips it in that window's `menu` and reports `"menu" <verb> <state>` from it, and any other is performed on it as its tool or key would perform it. With no such window on the page shown the edge bar shows its own menu again. The bar's tree (its tools) stays its own throughout, and a verb asked of it (a tool's, a key's, `/gui_verb`) is read in its own menu even while it shows another's. **The bar's window says whose menu it shows** each time that changes, `"menu_from" <window>` (that window's id, or its own when it shows its own again), so an owner whose bar holds tools of its own menu can show them beside it alone: the code editor hides its session's tools on an application's page. **What a pane opens over itself is placed against the whole dock**: a list (a menu, a chooser, a context menu), a tip and a note may cross into the next pane, so a menu bar's list hangs below the bar over the panels and a submenu opens beside its list; the pointer over it reaches the pane that opened it, in that pane's own pixels, and a press anywhere else takes it down. **One floating thing at a time, and the last one opened wins**, over every window and pane alike: a list that opens (a menu, a chooser's, the dock's own, an element's own such as the code's completions) or a note or a card an element shows takes down whatever else floats, wherever it is (a tip, a card, another list, a call's note); and nothing passive opens while a menu is up, neither a tip nor a card, since the menu holds the keys and the pointer until it goes. An answer that arrives for an element after a menu opened over it shows nothing: the menu was the last. Switching a page moves panes and frees none: a pane the page shown does not name is not drawn and counts as not seen, keeps its def and goes on playing. A pane behind another's tab is not drawn and counts as not seen (`/gui_activity`'s `visible` is `0`), as a covered window does; it keeps its def and whatever it plays. The same moves, the arrangement as data (every pane it holds among it, `members`, on whichever page) and the dock's picture are the dock's own door, `/gui_dock`.

**Antialiasing is the host's, not the widget's.** Smoothing every edge in a window is one setting of the *host* — `--msaa <n>` / `[gui] msaa` natively, `GuiBridge.msaa(n)` in the browser — because it is the render pass's attachment that is multisampled, not any one widget: it costs one attachment per window and nothing per widget, and a sample count the GPU does not offer for the surface format falls back to `1` with a warning. The default is `4`: the chrome is hairlines on the pixel grid, which a sample count leaves as they are, and what it smooths is everything that is not — a curve of an engraved page, a symbol's outline, a trace, a cord. `1` is the flat picture, for a machine where the attachment is worth saving.

**The `gestures` table: what a drag on a container does.** Panning, sweeping a
selection and locating the transport are the **container's** gestures, not the
element's: they belong to the coordinate system a container gives its contents,
which is why Shift+drag pans the same way over every timeline view — a
multitrack, a roll, a bare ruler — and over a navigable `signal`, and why a plain drag on a
`plane`'s background pans it. Any container may carry a `gestures` prop — an object keyed by
modifier (`drag` for the plain drag, `shift`, `ctrl`, `alt`), each value a
**plan**: the step names in order, separated by spaces.

**A step declines, or it refuses; the two are not the same and the difference
is what a plan is made of.** A step that finds *nothing to act on* where the
picture is perfectly good — the samples are not drawn one by one, the view
measures no second axis — is not that gesture's press to take: it **declines**,
and the plan tries its next step. That is what a composed plan means, and why
`"sample select"` edits where the samples are visible and sweeps where they are
not. A step that finds the *picture wrong* — a view holding no samples at all,
one that cannot hold an edit in flight — has hit a **fault**, and a fault is
said out loud (`"refused" <verb> <reason>`) and **consumes** the press. Falling
through there is how a pencil silently becomes a selection tool: the reader
aims to write, gets a sweep, and learns that the tool sometimes does not work.

So a step's own row below says which of the two each of its dead ends is, and
where two steps look like they disagree — the pencil refuses at a zoom the
`sample` grab declines at — they are answering different questions. There is
nothing to *grab* on a summarized trace, and the plan is welcome to sweep
instead; a *stroke* that fell through would turn a refused edit into a
selection, which is the one thing it must never do.

| Step | What it does |
| --- | --- |
| `element` | Hands the press to whatever is under the cursor — the widget the pointer found, or the clip, note or box the container drew there. It may decline (empty space), and the plan goes on |
| `pan` | Pans the container's axis: time on a `field`, the plane on a `plane` |
| `select` | Sweeps a **time range**: the container's shared selection, the span every linked view draws and the transport loops inside. It is a *state* — the span itself is what is selected, so it outlives the gesture. A view holding contents of its own is also asked what the rectangle covered (a roll's notes, in the band of semitones it reports), because there the span and the notes under it are one hand's one meaning |
| `range` | Sweeps the same **time range** as `select` and asks nothing of what is drawn in it — the span alone, over a view whose plain drag is already the marquee over its contents. A press that never moves is a **click on what is under it**, handed to the element as the same press would have been, and only where the element declines is it a place for the cursor. A **ruler** gives it **Shift**, on its own and as the strip a roll or a multitrack keeps: Shift and a drag there sweep the range the space bar plays, over the whole view |
| `marquee` | Sweeps a **selection of objects**: the clips of a multitrack, the boxes of a patcher, the notes of a roll — the things the rectangle covered, and no span. It asks both of whoever holds contents: the tracks of the stack it sweeps down, and the element it was begun on. The rectangle is the gesture's own picture and is gone when the hand lets go; what stays is what is selected, drawn as selected. A press is that rectangle at no size, which is how a click lets go of everything. It is the plain drag of a `track`, and a `plane`'s element claims the press for it, because only that element knows where its own paper ends |
| `select_box` | The same sweep **restricted on the second axis**: a rectangle over a view that measures a value, reported as the two further arguments of `"selection"`. It **declines** where the picture has one measured axis, so `"select_box select"` is the plan for a mixed stack — a rectangle where there is one to draw, the plain span where there is not |
| `lasso` | A **line drawn free-hand** over a view with two measured axes, closed by the hand that lets go: the selection is the rectangle that bounds it, and its `sel_mask` the cells inside the line. Nothing is reported until then, and a press that never moves is a click |
| `brush` | A **stroke over a time-frequency picture**, `brush` pixels wide, reported once as `"paint"`: an edit asked for, not a selection. It declines everywhere else |
| `sample` | Grabs the **sample** under the pointer on a navigable trace and drags it vertically — the smallest destructive edit. It **declines where a sample is not a thing on screen**: below the zoom at which the trace marks each sample with a disc there is nothing to grab, and the plan falls through to its next step, so `"sample select"` edits where the samples are visible and sweeps where they are not — deliberately the opposite of what `draw` does at the same zoom, for the reason above. A **fault** it still refuses out loud and consumes: a view holding no samples at all has nothing to grab for a different reason, and one the reader needs told. One intent leaves, on release, as `"sample"` |
| `draw` | **Draws** over the samples: a press-drag writes the value under the pointer for every sample it passes — the ones *between* two motion events included, by interpolation, or a fast stroke would leave the samples combed with holes — and emits one `"draw"` on release. **Refused until the picture draws its samples one by one** — the trace's own dot threshold, asked rather than restated, so the pencil is allowed exactly where the reader can see which sample they are aiming at — visibly (`"refused" "draw" <reason>`) and consuming the press, so a plan naming a sweep behind it cannot turn a refused stroke into a selection. **Every other way it can fail is refused the same way** — a view holding no samples, a view that cannot hold an edit in flight, a press before the take begins — because past the point where the pointer is inside the trace's own body, the press is the pencil's and a silent fall-through is a pencil that became a selection tool |
| `marker` | Adds a **marker** under the pointer, or removes the one already there, and emits `"markers"`. A new one has **no text**, so its tag reads its number alone (its place on the axis), and the list is emitted at once. A **double click on a marker** opens its **card**, a `popover` where it was clicked: its name, its time (seconds, or minutes:seconds) and its colour (`Auto`, the one its place gives it, or one of eight by name); `OK` keeps what it says and what changed is emitted as `"markers"`, the same list, while `Cancel`, `Escape` or a click off it leave it as it was. A time whose field was not changed is kept exactly. A **press on a marker's tag with no modifier and a drag** carry it along the axis, emitted as `"markers"` when the hand lets go (a press that goes no further than the hit slop is a click). In the **spans' lane**, a drag from a span's edge moves that edge, and a double click on a span opens its card (its name, its start and its end), each emitted as `"spans"`. On the row of the ticks, a drag from either end of the `punch` moves that end, emitted as `"punch"`. It **declines where there is no ruler**, or one whose axis states no `markers`, to put one on |
| `locate` | Puts the transport's cursor under the pointer and emits `"locate"` — or, when the pointer is on a **marker's tag or its text**, in the markers' lane, at that marker's own time |
| `none` | Nothing |

A container may also name **no** step for a modifier, which is not the same as `none`: an empty plan declines and the press walks outward, while `none` consumes it. That is a `clip`'s own table — the plain drag grabs it, every other chord falls through to the track — because a clip is a container of its *local* axis, so a pan there would mean the wrong window.

The order is the point. `"element marquee"` is a multitrack's — grab the clip under the
cursor, and if there is none, sweep for the clips; `"select"` is a waveform,
which has nothing on its axis to grab and whose selection *is* a span; `"select_box select"` is a stack of heavy views,
where the same chord draws a rectangle on the pictures that have two measured
axes and a plain span on the ones that do not. A plan that consumes nothing falls **outward** to
the container around it, which is how Shift+drag on a patcher's empty canvas
pans the workspace the patcher sits in. The defaults are the behavior described
throughout this chapter (`{"drag": "element marquee", "shift": "pan"}` on a
multitrack, `{"drag": "select", "shift": "pan"}` on the heavy views, and so on), so
a table names only what it changes:

```json
{"id": 7, "type": "signal", "view": "trace", "gestures": {"drag": "pan", "shift": "select"}}
```

Live via `/gui_set gestures` (as a JSON string, the `theme` convention), and
each set starts again from the kind's defaults — so the modifiers it does not
name keep them. **Off the tracks.** A multitrack has pixels that are not a track — the gap between two of them, the slack under the last one, a container's margin — and in a window with **exactly one** navigation group those are that axis with nothing drawn on them. So the axis' own gestures work there: the wheel zooms it, Ctrl+wheel resizes its tracks, Shift+drag pans it. A surface under the pointer that *can* act still wins (a `plane` with somewhere to scroll scrolls); one that cannot passes the gesture on instead of eating it. With two groups in a window there is no such answer, so there is no fallback.

**The wheel needs the pixels to be empty; the drag does not.** The two gestures read the same one axis and mean it differently. The **wheel** falls through only over a container's own surface, a label or a track's empty space — over an element that draws a picture of its own and simply has no wheel (a goniometer, a meter, a knob) it does nothing, because the reader pointed at that element. **Shift+drag** pans the axis from *anywhere*, over any element: that is the gesture's documented reach, not a fall-through.

Two gestures are **not** in the table, because they are not
ambiguous: a press on a view's vertical strip (a `ruler_y`, a `pianoroll`'s
keyboard gutter) always pans that axis, and the wheel always zooms — the axis
under it, except **Ctrl+wheel over a `multitrack`'s headers**, which makes its
rows taller or shorter. Time and thickness are different things: a `plane`'s
zoom is uniform over both axes, so growing the tracks with it would stretch the
time axis out from under the ruler.

**The bands of an equalizer.** `bands`, on a `spectrum`, is a list of bands (or its JSON text, as a `/gui_set` sends it; an empty list takes them away). Each is `{"name", "freq", "gain", "width", "unit", "shape", "on", "freq_range", "gain_range", "width_range"}`: the frequency in Hz, the gain in dB, the width in the `unit` it is said in (`q`, `rq`, `octaves` or `rs`), the shape by the names a def's control says it by ("An equalizer's bands" in `docs/schemas.md`), and the ends each value is held to. All but the name have a default. The curve is computed from the bands with the server's own filters, never measured, and the spectrum behind it is what `bus` carries; a `bus` of `-1` draws the curve alone, and the view then asks the server for nothing. The left strip rules the gain, `band_range` dB each way from zero (24 by default), and the spectrum keeps `[db_floor, db_ceil]` with no strip.

What a hand moved is one event, `/gui_event id seq "band" name part value …`, with only the parts that moved (`freq`, `gain`, `width`). A point whose shape has no gain (a pass, a notch) stands on the zero line and moves across alone, and the wheel over a point with no `width` goes on to whatever holds the view. A band may name the declared parameters its parts are views of, `"params": {"freq": 50, "gain": 51}` (the parts are `freq`, `gain`, `width`, `shape` and `on`): a hand on the point is then a gesture on those parameters, both within one begin and end, a parameter a bus drives moves the point, and the event says only the parts that name none.

**The `choice`, and its six views.** A `choice` holds some options and which one is current, and `view` is the picture: a `combo` is a field showing the chosen option with a marker beside it, and a press opens its **list** in the popup layer, the chosen row marked; `radio` and `list` put every option on a row of its own; `segmented` puts them side by side in one bar; `tabs` makes each as wide as its name, the chosen one standing out of the line the others stand on, and gathers the ones that do not fit under a last tab whose list holds them; `pager` is two arrows and the position between them. A press on an option chooses it, and the `index` is emitted as the widget's value exactly as any control's change is, or forwarded when the choice is bound. The parts a view is made of are computed by one function that the drawing and the press both read, so a tab is hit where it is drawn. With the focus, the arrows move the choice in every view, and `Enter` or Space opens a combo's list. The list is the host's — no script round trip, so a persisted GuiDef's choices work with nobody attached.

**A control's travel: the curve and the step.** A `knob`, a `slider` and a `number` map the handle's travel onto `min..max` **linearly** unless told otherwise, and two props say otherwise. `curve` bends the axis: `0` is the linear default, negative spends most of the range on the first half of the travel and positive on the last half — the fine-at-the-bottom feel a frequency or an amplitude control wants, and the same number sclang's `lincurve` takes. It is the same bend the clients' `lincurve`/`curvelin` run and an envelope segment runs on the audio thread, because all of them read the shared core's warp family rather than each deriving one — two implementations of one curve is how the same control comes to feel different in two places. `step` is the grid a **drag** lands on, in the value's own units: `1` over `0..127` is the integers a MIDI note number wants, and a Faust parameter arrives with the one its `hslider` declared. It is counted from `min` and never leaves the range, so a grid that does not divide it (`0..10` by `3`) stops at `9` rather than on an off-grid `10`, and a reversed range (`min > max`, a legitimate control) steps from its own `min` downward. The step is a rule about **the hand**: a value the script sends — as `value`, or through `/gui_set` — is drawn as sent, because a control shows what it was told. Both props are live via `/gui_set`. There is deliberately no *named* spec (`"freq"` for 20..20000 exponential): a name that silently drew the wrong curve would be worse than no name, and these two props are what one would be built out of.

#### A fader is a gain read in decibels

A `slider`, a `knob` or a `number` with `warp` `"fader"` over a range from `0` up to a gain is a **fader**. Its travel is a mixing fader's: from 10 dB under unity up to the top every decibel takes the same room, the ones below take less the further down they are, and the foot is silence, exactly `0`. The law is the shared core's (`clausters_core::math::fader`), written once, so a level stands at the same place on a strip's fader, on a dial and on the curve that automates it: a `bpf` takes the same `warp`.

**What it says is decibels and what it sends is the gain.** The value under a groove or a dial, a `number`'s figure, the status bar and a copy of the value read `-6.0`, and `-INF` for silence; a figure typed into a `number` or pasted is a level too (`-6`, `0`, `-inf`). `/gui_event`, `value`, `min`, `max` and `default` stay linear gains, so a binding needs no conversion. Over a range the law has no answer for (one that does not begin at `0`) it is the plain travel.

A `slider`'s `ruler` draws the scale beside the groove: unity, the two ends and the levels between them, each one written where its label has room. A vertical one is drawn with a **cap**, in the neutral `cap` role with a line across it at its level, so what is colored beside a fader is the signal; with no `ruler` it marks its levels at the groove, unity the longest.

#### A time is a number that names its ruler

A `number` with **`ruler`**, the id of a time ruler or of any view with a time axis, is a **time**: its value is **seconds** (a double, on the wire and in the document), and it is shown and edited in the unit that ruler counts in. The unit, the sample rate, the tempo or its map, `beat_at`, `quant` and `bars` are read off the ruler as it stands, in whichever window it is, and again whenever a `/gui_set` or a redefine moves them, so none is stated twice and the field and the ruler never read one place in two ways. An id nothing has, and a ruler whose unit is `off`, leave it in clock time.

| the ruler's unit | a place | a length |
|---|---|---|
| `beats` | `3:2.500`, bar and beat, from one | `1:0.500`, bars and beats, from zero |
| `time` | `1:02.500`, hours in front past one | the same |
| `samples` | `204000` | the same |
| `timecode_…` | `00:01:02:12`, the frames after a `;` in drop-frame | the same |

- **A length says where it lies**: `start`, the seconds it begins at, or `end`, the seconds it ends at (a fade out's). Under a tempo or a meter that changes its bars and beats depend on it. With neither, the field is a place.
- **Each part is a figure of its own.** A press takes the part under it in hand, drawn on the selection's color: digits replace that part, a separator (`:` `;` `.` `,`), Left and Right go on to its neighbour, Home and End to the first and the last, Up and Down and the stepper turn it by one (ten with Shift), and a vertical drag turns it as it goes, a pixel each for the thousandths and the samples and eight pixels for a whole part (ten times as far with Shift, a tenth with Alt). The wheel turns the part under the pointer. A part turned leaves what the others say, a bar keeping its beat.
- **With no part in hand what is typed is the whole time**, in the ruler's unit (`3:2.5`; a bar alone, `3`; `1:02.5` or `62.5` in clock time). Enter, or the focus going elsewhere, sets it within `min..max`; text that is no time sets nothing, and one typed as it was shown keeps what is finer than it shows. Escape gives up what is typed, then the part.
- `min` is `0` and `max` none unless they are given; `step` is what the arrows move it by in clock time with no part in hand, which otherwise move a beat, a frame or a sample. A copy is the text shown, and a paste reads one.

#### A mark of the ruler's axis

A time field with **`shows`** has no value of its own: it stands where a mark of its ruler's axis stands, and moves it. The host puts it there before every frame, so nobody writes a clock.

| `shows` | on | reads |
|---|---|---|
| `playhead` | `number` | the clock: the play cursor while there is one, else the position cursor |
| `sel_start`, `sel_end` | `number` | the edges of the time selected; with nothing selected both stand at the position cursor |
| `sel_len` | `number` | how long the selection is, counted where it lies; zero with nothing selected |
| `tempo` | `label` | the tempo at the play cursor, `120 BPM`, from `tempo_map`, else `tempo` |
| `meter` | `label` | the time signature there, `4/4`, from `meter_map`, else `quant` over 4 |
| `markers` | `table` | the ruler's markers, a row each: its number in a tag of its color, its name and its time |

- **A time set in one is a gesture on the ruler, and the ruler tells it**: the clock's as `"locate"` and the selection's as `"selection" start len`, closed with a final `true` as the end of a sweep is. The field reports no value, so an owner that answers its ruler answers these with no code of its own.
- **An edge that passes the other carries it**, so a range is typed start first and then end or length wherever the old one was. With nothing selected, a length selects from the position cursor. No edge goes past what the axis bounds, the end of a take.
- A mark set where the view does not reach is brought into view.
- **What a hand is writing is the hand's**: a field with a figure in progress, or one being dragged, holds still until it is set or given up.
- `value` is not read, and an id nothing has leaves the field at zero.

**The list of the markers** has no `rows` of its own and reports nothing: what a hand does in it is done on the ruler, which tells it as the same edit made on its strip, `"markers" ...` whole or `"locate" at`.

- A click on a row, or an arrow, puts the position cursor at its marker and brings it into view; Ctrl and Shift choose several and move nothing.
- A double click on a name or a time, or F2, types over it: Enter keeps it and Escape gives it up. A time is read in the ruler's unit, and one that is no time is refused in its cell. A double click on the number opens the marker's card, where its color is.
- Delete removes the ones chosen, together, as one edit. The secondary button opens the ruler's own entries over the marker.

#### A number over several things

A field over things that do not share a value says so with one of two props of a `number`, a time or not, both off by default and live:

- **`change`**: the value is **how far they are moved**. It is shown with its sign, `+0` for none, typed with one or without (`5` is `+5`), and lands so many `step`s from none; `min..max` goes both ways. A time that is one is a length counted from `start`, or up to `end`, on the side it goes to: `+1:0.000` is a bar later and `-0:2.000` two beats earlier, and with neither prop it counts from the start of the axis.
- **`mixed`**: the field shows **no value** (`--`). Its steppers, the arrow keys, the wheel and a drag do nothing and a copy is refused, since there is nothing to count from; the figure typed or pasted is reported, whatever `value` was, and shown from there on.

**Text on the light widgets.** Every text-bearing light widget — `label`, `button`, `toggle`, `text`, `number`, `choice` and the control labels on `slider`/`knob` — takes a `text_size`: the name of a text role of the size table (one of its `_scale` roles; without the prop it is `text_scale`, so a density or a theme resizes the text), or a number, a glyph scale over the host's embedded bitmap font (`1.4` is the table's own, 13.5 logical pixels to the em; clamped to `[1, 16]`). A **line** is the cell and not the capitals: a label is as high as the control beside it and a table's rows keep their pitch at any size up to the cell's, and text larger than the cell takes the room it needs. The face is a 5-column cell with a 7-row body — the height a line reserves — plus the room a diacritic takes above it and a descender below, so it writes **both cases** and the **Latin-1** letters: a label, a track name or a file path in Spanish, French or German reads as written. A character it does not carry draws as a hollow box. Single-line text that overflows its rect clips with an ellipsis instead of bleeding into the neighbor. Text drawn **over a picture** rather than on chrome — a clip's name over its take, a scope's lock state over its trace — sits on a **text plate**: a translucent, rounded ground (the `plate` color role, the `plate_radius` size role) that keeps the line readable wherever the samples under it is dense, without hiding it. It is as wide as the line it grounds, so a truncated caption takes a truncated plate, and a box with no room for a glyph draws neither. `label` additionally takes `wrap` (word wrap on the measured width of the words, the lines past the label's bottom edge dropped) and `align` (`start`, the default left edge / `center` / `end`, applied per line). All of them are live via `/gui_set`. **Text is drawn with a typeface the host carries** — a subset of DejaVu Sans: Latin, Greek, Cyrillic, Arabic and Hebrew, with the punctuation, arrows and signs an interface writes, and a subset of Noto Sans Devanagari it falls back to for Devanagari — rasterized into a glyph atlas, the same in a native window and in a page; `--font <path>` natively, or a face a client hands over (`/gui_font`), replaces the first, and `text_size` is continuous. **Text is shaped before it is drawn**: a line is split into runs by the Unicode bidirectional algorithm, each run into pieces by the face that draws each grapheme, and each piece shaped by the face's layout tables — so Arabic letters join, a combining mark stands over its base, a Devanagari vowel sign is drawn where it is read, Latin ligates and kerns, and a right-to-left word reads from the right inside a left-to-right line. What is measured is what is drawn: a width, an ellipsis cut (at a grapheme, never between a mark and its base) and a wrap read the shaped line. `align` keeps its meaning whatever the direction: `start` is the left edge. The bitmap face described here is **the floor under it**: what a host built without the rasterizer (the `font-atlas` feature, on by default) draws with. There a glyph is scaled by repeating its own pixels, so it is drawn on the pixel grid whatever size was asked — at the whole step nearest it, centred in the cell the size measures, with `1.5` the one half step — which keeps its pixels equal at a display factor that is not a whole number. Which face draws changes nothing else a script can see: the sizing table never followed the typeface, so the same document lays out identically either way. Inside a `scroll` workspace everything scales with the view's zoom together — the text, the padding, a control's own parts — because a zoom is an enlargement: a box at zoom 2 is the same box twice the size, not a box with oversized text jammed into it.

**The keyboard, and where it points.** One widget at a time holds the **focus** — the host's, not a window's, since there is one keyboard — and it is the only widget keys reach. A press moves the focus onto a widget that reads a keyboard and off one that does not — **with one exception: a press on the free-standing ruler of the very axis the focused widget is on leaves the focus where it is.** The position cursor is placed on a ruler and nowhere else, so dropping the focus there would take a view's keys away with every mark a reader puts down (point at a box, place the cursor, split it). A ruler takes no focus of its own — it is the axis' chrome, not a keyboard sink — and it takes none away from what it rules; **Tab** walks the window's focusable widgets in layout order and **Shift+Tab** back along them; and the focused widget is drawn with a ring in the theme's `focus` role **once the keyboard moved the focus there** (Tab or Shift+Tab), as a page shows focus only when it is visible: a press focuses with no ring, since the hand already says where it is, and hides a ring that was showing. **Every control is a stop on that ring and is worked from the keyboard**, by the standard keys: Space or `Enter` is a click on a `button` and flips a `toggle`; the arrows step a `slider`, a `knob` and a `number` — by their own `step`, or a hundredth of their travel where they have none, ten at a time with `Shift` — and `Home`/`End` take them to their ends (a `slider` or a `knob` whose focus is a press's, outside a dialog, leaves those two to the window: no ring says it has the keys), and the **wheel** over one of the three turns it by the same step a notch; the arrows move a `choice`. Every move **the user makes** is reported as `/gui_event <id> "focus" <1|0>` — both ends of it, so a script that mirrors the focus sees the one that lost it too. A script may point the keyboard itself with **`/gui_set <id> focus 1`** (`focus 0` gives it up), and that one is *not* echoed back, exactly as no other `/gui_set` is: the script already knows what it asked for. `focus` is the one key that is not a prop: it says where the keyboard is, so a `/gui_query` does not report it and a widget that reads no keyboard refuses it rather than swallowing it silently. **`looping` is the other**: the **loop switch** `L` turns is the host's, not a widget's, and **`/gui_set <id> looping 1`** (`0` turns it off) turns it as the key does, on any widget of the window — the status bar says which way it went, and the next `L` starts from where the script left it. Like `focus` it is not echoed and a `/gui_query` does not report it: a script that turns it knows, and an owner told of `L` reads the switch beside the `"loop"` verb it is sent. **`used` is the third**: **`/gui_set <id> used <path>`**, on any widget of the window, says its owner opened the file at `path` other than through the host's file dialog (a command line's file) or has written it, wherever its path was chosen, and it goes first in the host's **list of what was used**. That list is the host's and every application's: a file dialog adds what it chooses (each file, or the folder; of a save the folder alone, since the file is there once it is written and a save can be called off), a pick in an Open Recent moves its file first, a path the dialog's tools remove or rename leaves or moves, and natively a menu showing the list first lets go of what the disk no longer holds. It is kept across runs, in the data directory natively (`recent.json`, read again before every change, so two programs sharing it see each other's) and in the page's storage in a tab, but by a host started `--headless`, whose hand is a script's.

**Every view that holds more than it shows scrolls alike**: a notch of the wheel is three of its lines (never more than it shows), Shift turns the wheel sideways where the view scrolls sideways there and is the plain wheel where it does not, and **Ctrl and the wheel is never a scroll**. **Ctrl+wheel that nothing under the pointer takes is the size of the text**: a `code`, a `post`, a `docs` element and a `table` leave it (an open list keeps it from what lies under it and does not move), and where no time axis claims it either, the window's `zoom_in` (up) and `zoom_out` (down) verbs are performed as Ctrl+plus and Ctrl+minus perform them, reaching the window's owner when the host performs no such verb. The wheel is gathered until it makes four fifths of a notch (forty pixels of a touchpad's scroll), then a step is taken and the rest let go, so a wheel's notch is a step and a touchpad's stream a step per stretch.

**Tab past the last widget leaves the tree**, deliberately: a GuiDef mounted in a web page sits *inside a document*, and a ring that wrapped would trap the keyboard in the canvas and make the page around it unreachable. So the ring runs out, the focus clears, and the browser's own tab order carries on. In a desktop window there is nothing outside to hand it to, so nothing is focused and the next Tab enters the ring again. Composition (IME) and the system clipboard stay the **page's**: a canvas cannot host an input method, so the host reads the keys the page forwards it and nothing more. **Inside a dialog it comes round instead**: nothing behind the dialog can be reached, so there is nothing to leave to.

**The focus ring** is the design system's: a band of the `focus` role at half strength, `focus_ring` wide, around the widget outside its edge, its corner the medium one grown by the band; it shows only once the keyboard has moved the focus.

**The two switches, and what a press means.** A `button` is momentary and a `toggle` latches, and both send a **pair of values** rather than a boolean: `on` and `off`, `1`/`0` unless the def names another pair. A bypass lives at `0.0`/`0.7` and a mode at `1`/`2`, and neither is a span a widget could be drawn over — which is why it is a pair and not a `min`/`max`.

A button's `mode` says which of the two pointer primitives reaches the server:

- `gate` (the default) sends `on` at the press and `off` when the button is let go, so the value lasts exactly as long as the button is held — what an envelope's gate reads, and what a trigger control ignores the tail of by definition.
- `press` sends `on` at the press and **nothing** after it: one message, the bang.

**A widget cannot make a value instantaneous.** What is sent is held by whoever receives it, so `press` is a bang only against something that returns to zero on its own — a trigger control (`tr`), which the server resets after one block — or against a script, for which one `/gui_event` message *is* an event. Both clients refuse to build a `press` button over any other control, because it would leave `on` standing forever.

**Press and release are the primitives, and a click is not a mode.** Everything else a pointer does to a button is composed from the two: a click is a press and a release that landed inside, a double click is two of those inside a window. Those are gestures and belong with the gestures; what a `mode` says is only which primitive reaches the server.

**So a button says two things at once, to two audiences.** Its **value** is a control signal — `on`/`off`, which a `/gui_bind` forwards to the audio server without the script ever seeing it. Its **interface events** are what the hand did, and they take a road of their own: `"press"` when the pointer goes down, `"release"` when it comes up — wherever it came up — and `"click"` in addition when the release landed on the button rather than off it. A press the hand slid off before letting go reports the release and no click, which is the cancellation every desktop convention gives a command button and a piano key must not have.

Those three go to the script **bound or not**: a binding forwards a widget's value, and a command is not a value. That is what lets one button be a synth's gate and a panel's command at the same time. The two vocabularies are additive, so a script may read the value, the hand's events, or both on one widget. The host decides whether a release was a click by the widget's own declared shape and the same hit slop a press is filtered through — it is the machine's hit test asked a second time, not something an element computes for itself.

**The editable `text` field.** A `text` widget is an editable entry, and the one control that takes typed text: click or Tab to focus it, click to place the caret — **the keyboard brings the focus with what it holds selected**, a Tab onto it or a dialog coming up with it as its first field, so the first key replaces it, while a press places the caret and a text area (`multiline`) keeps its caret — type to insert, move the caret with the arrows / `Home` / `End`, one **grapheme cluster** at a time (a letter with its marks, a syllable) in the order the text was typed, drawn where that position stands in a line that changes direction, so inside a right-to-left word the right arrow moves the caret left (word-wise with `Ctrl`), edit with `Backspace`/`Delete` (a whole word with `Ctrl`, one run per press: in `a, b` the first removes `b` and the second the `", "` before it), select by dragging or with `Shift`+arrows (`Ctrl+A` selects all) — a **double click** selects the word under the pointer (a run of word characters, of spaces or of punctuation, never across a line break), a **triple click** its line, a drag that follows either grows the selection by words or by lines, and **`Shift`+click** extends it to where it landed — and cut/copy/paste with `Ctrl+X`/`C`/`V`, or from the **edit menu** the secondary button opens on the field. **The middle button pastes the primary selection** at the pointer, into the field under it: what was last selected in a field becomes it, and on a desktop that has one (X11, Wayland) it is the desktop's, so a selection another program made pastes too. **The clipboard is the platform's natively**: text copied in a field — or a notes or clips block, which rides as JSON text — is on the system clipboard for any other program, and a paste takes text another program copied since; what only the host reads (a range of samples) stays the host's own. A page keeps the host's own clipboard and its own primary selection, so there a copy does not leave the page. Every other chord is the program's: a focused field keeps its editing chords — and its own history: `Ctrl+Z` undoes the last change, a run of typing as one step, and `Ctrl+Shift+Z` or `Ctrl+Y` redoes it, while `/gui_set value` starts that history over — and hands the rest to the key table. The entered string is delivered **the same way a slider's value is — on every edit, never gated on Enter**: an unbound field emits `/gui_event <id> <string>` per keystroke, a bound one (`/gui_bind`) forwards the string straight to the audio server. `multiline: true` allows embedded newlines (`Enter` inserts one; a single-line field ignores it) and a field that grows to its rect; `value` seeds the contents and `/gui_set value` sets them live. The caret and selection are view state, not wire state, so redefining `value` never carries them. **The caret blinks**, in a field as in a `code` element and every text a host draws: shown for half of a 1.2 s cycle and hidden for the other half, the pace the desktop's text fields and the webview editor keep, and shown at once and held for half a cycle after a key or a press, so it is still while the hand types; a front wakes only when it changes, and draws nothing for it while the keys are on no text.

The `plane` container is **one container with one gesture path**, and the familiar constrained scroll views are configurations of it rather than separate types: `axis: "y"` with `zoom: 0` *is* a plain vertical scroll view, `axis: "x"` a horizontal strip, and the default is the full 2D plane — drag the empty background to pan both axes, wheel to zoom anchored at the cursor. Its children's place props (`x`/`y`/`w`/`h`) are read in **content units** — physical pixels on the plane, not the logical ones the chrome declares: the content area sizes itself from their extents unless `content_w`/`content_h` name it. A plane that **flows** its children (`flow: "col"` or `"row"`) is as long as they are along the flow — the sum of what they want, never under the pane — and the pane's size across it: a column of folding sections scrolls when it is taller than its window, which no `content_h` could say, since how long it is depends on what is folded. `view_x`/`view_y` are the content coordinates at the widget's top-left corner and `view_zoom` is physical pixels per content unit (absent — or set to `0` — the window's display scale, see the units section above); all three are live via `/gui_set` and travel back as the `"view"` payload when a gesture moves them. A widget scrolled outside its container is clipped away — it is neither drawn nor hit.

The two shapes also **bound differently, deliberately**. A constrained scroll view is a bounded document: it clamps to `[0, content - visible]`, so you cannot scroll above its first row or past its last. The free plane is conceptually unbounded — `content_w`/`content_h` only say where its contents happen to sit — so it overscrolls by half a viewport past each edge, which is what keeps every drag direction alive when the plane is sitting at its content's corner (and still little enough that the contents can never be lost off-screen).

**A `pianoroll`'s axis exists before its notes.** A roll is a surface written
*into* — drawn on, or painted from live MIDI — so its time axis is not its
content: an empty roll navigates a grid of sixteen beats read off its own
`tempo`/`sample_rate`, and (like a track) it can be zoomed out past whatever it
holds. Writing notes into it with `/gui_set notes` therefore does **not** refit
the window onto them — the take grows under a still axis, at the zoom you left
it at — and when the take passes the right edge the axis **pages forward** by
whole windows, so what is on screen holds still while it fills and the writing
continues at the left of the next one. `sel_*`, `view_*` and the wheel/Shift+drag
gestures navigate it as on any other timeline view.

**A note is bounded by the view it is drawn in.** The roll's own view spans its
own content: drag a note rightwards and the roll simply reaches further, so the
note is one scroll away and nothing is lost. A roll drawn as a *body* inside a
box is clipped to that box, so the same drag would leave the note out of every
pixel the box owns — still in the list, still sounding, and findable only by
resizing the box by hand. So a body's edit is bounded by its container where its
own view is not, and the rule is the container's rather than the note's.

A timeline view (and a track) shows the transport two ways, and they are different
things: `playhead_at` **anchors the line to the engine clock** (it is the clock
value at timeline position 0, so the line *sweeps* as the audio runs), while
`playhead` is a **static cursor** — where a located, stopped transport sits. Both
are group-wide, so every track shows the one cursor; a negative value is none.

**A window has one cursor, and the content never moves it.** Its position is a
time on the axis, and it is placed by a **click** — a press that never left the
`hit_slop` — anywhere on that axis: the ruler, a track, a roll's grid, and equally
a clip or a note drawn on them, since what took the press is not what names the
time. The host moves the cursor itself and sends `"locate"`, which is what
re-cues whatever sounds; and a click that lands while the transport is *running*
re-anchors `playhead_at` too, so the line carries on from where the hand pointed
instead of running on from where it was. The steps that answer for the pressed
pixel themselves — `locate`, `marker`, `sample`, `draw` — place no second cursor.

**Which clock the line sweeps by is `/gui_headClock`**, named on the view or on
anything above it, and it decides how much of this a client has to do. On `device` (the default) the counter never stops, so
the client owns the position: it anchors `playhead_at`, re-anchors on every
locate, and parks the static cursor to make a pause look like one. On
`transport` the counter *is* the transport's position — held while the transport is stopped,
moved by `/transport_locate`, wrapped in the engine at a `/transport_loop`'s end
— so the anchor is simply `0` and the three things stop being the client's:
pausing is `/transport_stop`, seeking is `/transport_locateSample`, and a loop
needs neither `playhead_loop_*` nor a message when it wraps. That is the shape a
multitrack wants, where many readers follow one time (`TransportPos`), and it is
why an editor sends a locate and reads a position back instead of computing one.

A sweep that **repeats** a region — an editor playing a selection on a loop, a
looping clip — sets `playhead_loop_start`/`playhead_loop_len` (the same sample
units, group-wide too): the host folds its own swept position inside
`[start, start + len)`, so the line follows the loop on the **same one anchor**
and a repeating pass still costs one message rather than one per frame. A
non-positive length is the straight pass, which runs on past the region. Anchor
a looped pass at `clock - start`, not `clock`, so the first frame lands where
the reading actually begins. On a `score` the pair is in ms, its own unit.

The tracks of a window share **one navigation group**: they zoom, pan and carry a
playhead as one, and the axis spans every track (the longest clip end). The
same group model links the heavy views — an explicit `link` id joins or splits
it, and a `/gui_set` of `view_*`/`sel_*`/`playhead_at` on any member applies
group-wide.

**The `score` page carries geometry, not a score.** The host does not read MEI,
MusicXML or any notation format, and never will: the *client* engraves the score
and sends the result as a flat display list, and the host is only the renderer
that fits and tessellates it. That keeps the engraver a purely client-side
dependency (verovio, bundled in the Python wheel) and lets a second client in
another language reuse the same renderer by sending the same display list — and
the engraving itself is shared native code (`clausters-verovio` plus
`clausters_notation`, over the C ABI), so that second client rebinds it
rather than writing its own. `vb` is the
page's own coordinate system — every primitive is expressed in those units, and
the host scales the page into the widget rect, so the page is
resolution-independent and re-fits on resize with nothing re-sent.

The page shows the transport with the **same two props as a timeline view**, and
they mean the same things: `playhead_at` anchors the cursor to the engine clock
(the clock value at score time 0, so the cursor *sweeps* on its own, one message
per pass), and `playhead` is a static cursor in milliseconds — where a located,
stopped transport sits. Both are negative for none. What turns a time into a
position is the display list's `cursors` track: the score's timemap folded into
geometry by the client (musical time → the page-x of the event sounding then,
and the y-span of its system), so the host interpolates nothing and knows
nothing about music.

Clicking the page emits `"element"` with the MEI `xml:id` of the smallest
primitive under the cursor — a notehead wins over the staff line it sits on — or
an empty id when the press lands on blank paper. A **sounding element owns
everything drawn inside it**: the engraver identifies a note's stem and flag
separately, and the client collapses them onto the note's id, so one note is one
thing to select and drag rather than three. A chord is not collapsed — its notes
nest inside it and each keeps its own id, since one of them can be edited alone. The clicked element is
highlighted, and `selected` sets or clears that highlight from the script.
Because the id is the *client's* own (it engraved it), a driver resolves it
straight back to the note in its own score: nothing but the string crosses the
wire.

**Editing is opt-in (`editable`), and a request, not a result.** A page is a
read-only view by default: a drag does nothing, because the host holds no score
and cannot fulfil an edit the driver will not apply, so a plain plot must not
offer the gesture. `editable: true` turns the drag on (settable live with
`/gui_set <id> editable`). Selection and the `"element"` click are **not** gated
by it — inspecting a page is not editing it. On an editable page, dragging an
element up or down the staff emits `"transpose" <id> <position>` on release —
the **diatonic staff position the element reaches**, in whole steps from its
staff's top line, positive upward, counted through the page's own `step` (page
units per step, which the engraver sends because it depends on its unit size,
not on the staff scale).

**A position, not the displacement**, and that is the rule every edit-back
follows: an absolute edit is idempotent, so a resend cannot move the note twice,
and one that arrives after the client has re-engraved the page lands where it
says rather than somewhere relative to a drawing that no longer exists. A
displacement would have to be rebased against the corrected state, and rebasing
is a replay the host has no model to perform. The host derives the position from
the engraving it was sent — the same reading it already does to place ledger
lines — so the client can derive the identical number from the display list it
sent, and the two cannot disagree about what a position means.

**Note entry is a mode** (`entry: true`), and deliberately not a second meaning
for `editable`: it takes over the page's every press. In it a plain press on a
staff — on a line, a space, a note or a rest, as far out as four ledger lines —
emits `"enter" <at> <position> <staff>`: the sounding element whose column the
press fell in, where on the staff it landed, and which staff of its system. It
selects nothing and never drags; a press with Ctrl or Shift still selects, and
outside the mode a press selects and a drag moves. The driver keeps an **edit
cursor** — where entry writes next — and shows it with `edit_cursor`, naming an
element whose column it covers, and how far into what the element lasts where
the time is inside it.

It names a **place and not a note**, which is the same division every other
score gesture keeps. A staff position is not a pitch until something knows the
clef and the key, and the host knows neither; a duration is not implied by a
click at all. Both stay the driver's, which is where the score is. The host's
whole contribution is the measurement it is the only one able to make — where on
the page the finger went — reported in the ids the client engraved.

The client's editor may well move a note by *steps* (verovio's does); it
subtracts the note's current position to get them, against the engraving it
holds at that moment. The host owns no notation, so it cannot apply the edit; the driver does,
re-engraves, and replaces the drawing with a single
`/gui_set <id> display_list <json>` — the drawing layers only (`vb`, `glyphs`,
`prims`, `cursors`, `step`, `elements`), the same ones the widget was defined
with.

The host draws the drag as it happens, displacing the element and everything it
owns by whole steps, and **re-deriving its ledger lines** at the new pitch: they
are drawn per staff rather than inside the note, so they cannot travel with it —
the host reads the staves back out of the engraving (the wide horizontal strokes,
clustered a space apart) and draws what the displaced notehead needs, which is
also how they disappear when a note comes back onto the staff.
That displacement **stands after the release until the new page arrives** —
the answer is one message away, and retiring it first would show the old pitch
for a frame. Replacing the page keeps the widget's own chrome (`playhead`,
`playhead_at`, `sample_rate`, `selected`), so the edited note stays selected
across the round trip; MEI ids survive an edit, so it is still the same id.

### A pane and its edit bodies

`pane` superimposes its child bodies on one time axis. Its `axes.x` owns the
horizontal ruler, navigation window, selection, position cursor and playhead.
Children join the pane's `link` group (the pane's id when no link is named).
The ruler and label reserve space once, outside the bodies. Each body keeps
its own vertical scale; a signal's visual `layers` remain inside that signal.
**The vertical gutter is the body in hand's**: it is ruled, and the read-out
under the pointer is written, in the units of the active body (a curve's
`min`..`max`, a take's amplitude), and with the placement in hand in those of
the first visible body. A body not in hand draws no ruler there.

`layer` chooses the editable body by role: `take`, `points`, `notes`, with
`:1`, `:2`, etc. for repeated roles. `placement` leaves the pane itself in
hand. A press on editable contents in that state selects the body and reports
`layer <name>`; an active body keeps subsequent presses. Only the active,
visible body receives edits. `hidden` is a space-separated list of body names;
an empty string shows all bodies. Both properties accept live `/gui_set`.
Children have ordinary widget ids, so their existing edit payloads and buffer
fetches keep their existing addresses. An unknown layer name is refused. A gesture already captured by a body
settles on that body when released, as it does for other host elements.

### Folded channels and a stack that scrolls

**A stacked `signal` inks every channel in one colour**: its channels are one
take, and channels in colours of their own read as separate tracks. With
`overlay` they share one row and are told apart by colour, one series each.

A stacked `signal` (not `overlay`) takes `folded`, a list of channel indices
(a `/gui_set` may carry it as the list's JSON string). A folded channel is a
strip one control tall, with its name (`Ch 1`, ...) in the vertical ruler's
place and its peaks drawn at that height; the open rows share the rest, each
named the same in the top left corner of what is seen of it where the view
rules its vertical and has more than one. A press
on a strip's name reports `/gui_event id seq "unfold" channel`: what is folded
is the owner's, which answers with the prop. An open row is never thinned past
three controls tall: a stack that does not fit its body is laid out at that
height and **scrolls** -- the wheel over the vertical ruler moves it a row's
floor a notch, and Ctrl+wheel zooms the amplitude as it does elsewhere. The
scroll is the reader's and is not reported. `edited`, a list like `folded`,
names the channels an edit acts on, every one when it is empty: the others are
drawn dimmed and outside the selection's band. A press on an open channel's
ruler let go where it was reports `/gui_event id seq "edit_channel" channel
beside`, `beside` true with Ctrl held, and a drag there pans the axis: which
channels are chosen is the owner's too, which answers with the prop. Every row-relative reading (the
cursor readout, a sweep restricted in value, a held sample, a y zoom's anchor)
follows the same layout.

### A take that is a list of segments over files

`signal` accepts `segments` in place of `buffer`: **a take that is a list of
segments over files**, drawn by the host with no server. It is
`{"channels", "sample_rate", "parts": [...]}`, and each part is a span of a
file — the clipboard's segment part: `path` (absolute), `start`, `frames`
(what the part contributes to the list, at the list's rate), `fade_in`,
`fade_out` and their shapes, `channels` (the map, list channel to file
channel, `-1` silent, the identity when absent), and the file's own
`source_channels`, `source_frames` and `source_rate` — plus `peaks`, the path
of that file's peaks (the CLPK file an application measures with `clausters_core::analysis::peaks::measure`; absent, the host summarizes the file's samples), and `version`, a number that is another once the file is written anew: a list naming another
version of a file has what the host read of it before (its header, its
samples, its peaks) read again. Absent, a file is read once for as long as
something names it. A file is a PCM
WAV, W64 or RF64; a part at another rate reads between frames, as a join's
does. A list that cannot be drawn (no parts, a part of no frames, a map of the
wrong width, a span past its file) is said in the log and left out. A
`/gui_set` carries the list as its JSON text, and a new list for the same
widget is **the same take edited**: the view keeps the picture it holds until
the new one has come whole, as a buffer told to `reload` does. A list may say
which take it is of in `take`, a number: a list of another `take` is **another
file shown**, and the picture of the one before is not drawn for it.

**An application the host holds hands its list over by reference.** The audio
editor runs in the host's process, and its take may be tens of thousands of
parts; so the `segments` it sets is `{"shared": n, "channels", "sample_rate",
"frames", "take"}`, naming a list its thread handed the host with the same answer,
whose parts the host reads where the application keeps them. Only a list a
client sends is written out.

**The picture is the files'.** The host reads each file's header and the
levels of its peaks its window resolves, and a span of its samples only
under a zoom, natively from the disk and in a page from the page's storage;
nothing is read whole, and what is held is bounded whatever the take's
length. A coarse column is folded from the peaks alone, even after an edit
shifts the take off its files' grid: an edge of the column is rounded to a
level a thirty-second of the column wide, while a part's own edges and its
fades are read exactly from the samples. A part whose file has no peaks, or
peaks of another shape or older than its samples, is summarized from its
samples as it is asked, which is right and slow over a long file. A list is
read-only to the host: an edit is its owner's, which sends the new list.

**A list's spectrogram is analyzed where it is looked at.** A spectrogram of a
list — the `spectrogram` view, or a `spectrogram` layer — is never analyzed
whole: the host analyzes what the view shows, the span and the bins of it, about
a column to the pixel, read from the files through the list's parts, so its
fades and its channel map are in what is analyzed, and analyzes what a pan or a
zoom uncovers and nothing it holds. A column is the mean power of the windows
over the frames it stands for, none finer than the hop between them. What it
costs is what the view shows, whatever the take's length. The view keeps what
it has until the rest has come, and an edit's new list is analyzed the same
way.
