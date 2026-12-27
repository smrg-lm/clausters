# Plan - Clausters web client (TypeScript, browser-first): the closed tracks

The tracks of [`clients/web/PLAN.md`](../../../clients/web/PLAN.md) whose every milestone shipped, moved here
whole on 2026-11-12 so that the plan holds what is open. They are the record
of what each track decided and built; a track is not reopened here, and
work that changes what one built is written in the plan.

The entries of the plan's "Found by use" and "Future directions" lists that
were fixed or done are at the end of this file, each moved whole once it was
ticked.

## Milestones

Labels (`Wx`) live only here, never in published docs or docstrings - the same rule as the other plans.

**`play` is a checklist every milestone has to tick.** The free verb
(`src/play.ts`) enumerates the kinds it knows, so it is the one surface that
goes stale *silently*: nothing fails to compile when a milestone lands a new
playable and the verb has never heard of it, and a kind the verb refuses by
name goes on refusing long after the milestone that would open it has shipped.
A milestone that opens a playable closes by walking the whole enumeration, not
just the dispatch:

- `src/play.ts` — the `Playable` union, the dispatch chain, the header's list
  of kinds, the `TypeError` that names what it expected, and the paragraph
  naming what this client cannot play yet, which shrinks by exactly the kind
  that just landed (with its own refusal, if it had one).
- `docs/src/guide.md` — the one sentence in "Sessions and the ambient verbs"
  that lists the kinds.
- `examples/basics/verbs.html` — the tour that visits every kind, and its closing list
  of the ones it cannot visit yet.
- `tests/session.html` — the sweep that asserts every kind `play` dispatches is
  **audible**; its verdict names them, so a kind missing there is visible in
  the test output rather than only in the source.

W11 is what made this a written rule: the automation landed and four of those
five still said the client had no lane.

**What a milestone defers becomes a later milestone, which names the milestone
it was deferred from.** So a "not in scope" line is always a forward reference
to a numbered slot, never a loose note, and every slot past W5 carries its own
back-reference instead of being grouped under one. Those later slots have **no
fixed sequential order** - each is independent and gets tackled when it is
wanted, the same convention the client track uses past C10 - and each *widens a
layer that already exists* rather than opening a new one, which is why none of
them blocks W5: the client is shippable without them, just narrower than the
Python one.

### ✅ W0 - Toolchain + OSC over both carriers

The smallest round trip, and the toolchain. **Rewritten 2026-07-18**: the original W0 predated the server's B track — it assumed the package had to be scaffolded from scratch, a bundler was table stakes, and WebSocket was the browser's only carrier. B4 changed all three: the `clausters` package exists (singletons, bundle boot, elements), the no-bundler shape is settled (see Tooling above), and the in-page engine is a second, process-free carrier.

- **Adopt the B4 package — and consolidate the web front-end into it**: migrate the B4 modules to typed sources under `src/` (the Python-client mirror; the runtime surface — `server()`, `guiHost()`, `bootBundle`, the elements — stays identical), emitted to `dist/`; absorb every browser JS/HTML artifact the B track left beside the crates (the worklet/loader runtime as `src/engine/`, the harness/standalone/parity pages as `examples/`/`tests/`, the bundle tooling as `tools/`), leaving the crates Rust-only with `build.sh` the one builder/stager; and document the result: an extended `clients/web/README.md` and a new `clients/web/BUILD.md` (the node recipe, stage/build/type-check/test/serve — the tooling made explicit, the way the root `BUILD.md` documents the server's). Rationale in `docs/decisions.md` ("The web front-end lives in one package").
- **The core wasm bundle**: a thin wasm-bindgen shell over `clausters-core` (a sibling of `crates/clausters-web`, staged as `dist/core/` by `build.sh`) exposing OSC encode/decode first — numerically identical to the server and the Python client by construction. It replaces the interim hand-written page codec (declared temporary since B2, deleted).
- **`base/osc.ts`** over that core, with encode/decode **parity vectors** shared with the Python client, in `node --test`.
- **`base/connection.ts`** — the carrier seam, two implementations behind one interface: `WsConnection` (a browser `WebSocket` to a `--ws` server — the remote/native-server carrier, the TS sibling of `examples/ws_ping`) and `pageConnection()` (the in-page engine, wrapping the B4 `server()` singleton's `send`/`addReply`). Everything W1+ builds sits above this seam and never names a carrier.

**Acceptance:** dual — a `/server_status` round trip through the *same* connection interface over **both** carriers (in-page under headless Chrome with no server process; WebSocket against a native `--ws` server), the parity vectors green under `node --test`, and the package type-checking clean (`tsc`).

### ✅ W1 - Server client + the def model

*(The hold this milestone carried from 2026-07-18 — "waiting for the Python
client review", since W1 is the first milestone to mirror the Python **API
surface** rather than only the wire — was lifted on 2026-07-26: the reference
client's arc had settled, so the mirror could start without turning every
Python change into two.)*

Drive the audio server.

- `defs/server.ts`: the `Server` object - send `/def_send`/`/def_send faust` specs, `/synth_new`, `/node_set`/`/node_free`, groups, the `/server_sync` barrier, buses and buffers; receive replies through `responders` (W8 hardened this).
- The def builders (`signals`/`ugens`/`synthdef`/`faustdef`/`graphdef`): start by sending the **same spec JSON the Python builders emit** (reused verbatim), then grow the typed TS builder API for parity, with the Python builders (both def families) as the reference.

**Acceptance:** from a browser page, define a def and play it (`/synth_new` then `/node_set`), with `/server_sync` ordering and an audible/queryable result, **over either carrier** through the same `Server` (the W0 seam: nothing above it names a transport) — a synth def against the in-page engine with no server process, and both families against a `--ws` server (the Faust half is WS-only by nature: the wasm engine is the `synth,embed` build, no LLVM JIT).

**What shipped.** The whole `src/defs/` tree, mirroring `clausters/defs/`
module for module: `server.ts` (reply dispatch, the `/server_sync` barrier, the three
def commands, nodes/groups/graph instances, buses, buffers, the introspection
queries), `node.ts`/`bus.ts`/`buffer.ts` (the handles and their allocators),
`ugens.ts` + `synthdef.ts` (the UGen graph and its spec walk), `signals.ts` +
`faustdef.ts` (the Faust signal API and the three payload forms) and
`graphdef.ts`. Three things are worth carrying forward:

- **Everything that waits is a promise.** Where the Python client blocks a
  thread on a reply, this one `await`s — the browser has one thread, and the
  page has to keep running. The "never block in a routine" discipline of the
  reference client is here simply the language.
- **The allocators come from the core.** `crates/clausters-core-web` grew the
  registry surface (`Registry`, `node_id_partition`, `graph_bus_reserved`) —
  the wasm sibling of the C door `clausters-ffi` opens for Python — so node
  ids, buses and buffers are allocated by the same occupancy map the server
  and the Python client use, not by a second implementation. `Server.open`
  sizes them from `/server_query`, so the client matches the server that is
  actually running.
- **The graph composes by method** (`sine(freq).mul(amp)`), TypeScript having
  no operator overloading, and parity is therefore asserted on the **emitted
  spec** rather than on the source: `tests/def-parity.test.ts` rebuilds each
  reference graph independently and compares the JSON against vectors frozen
  from the Python builders (`tests/gen-def-vectors.py`). Rationale in
  `docs/decisions.md` ("The TypeScript graph composes by method").

Not in scope here, by the plan's own division, each now its own milestone: the
exhaustive UGen catalogue (**W6** — the set the acceptance and the examples
exercise is in: sources, filters, delays, panning, envelopes, triggers, bus and
buffer I/O, the demand pair, the full operator tables), the two Faust surfaces,
the box algebra and the rest of the signal API (**W7**), the reply handling
this milestone grew ad hoc inside `Server` (**W8**), and the bulk/streaming
data paths (**W10**).

**Verified:** `./test.sh` — 29 `node --test` cases (16 def-parity vectors, the
9 end-to-end against a real `clausters --ws` server covering both def families,
plus the W0 codec and carrier suites) and the two headless-Chrome acceptances,
`tests/client.html` (the carrier seam) and `tests/defs.html` (a def built,
sent, played — asserted **audible** on an analyser — read back out of the node
tree and freed, over the in-page engine with no server process). Example:
`examples/basics/synth.html`, the same def and the same code over either carrier, the
choice being the one line that names one.

### ✅ W2 - GUI host driver (`GuiHost` + GuiDef builders)

The product driver the GUI track (G13) deferred here - this closes the loop with G11-G16.

- `gui/guidef.ts`: the GuiDef builders (`window`/`panel`/`knob`/`slider`/`number`/`toggle`/`menu`/`waveform`/`meter`/`scope`/`canvas`/...), mirroring `clausters.gui.guidef`, emitting the same JSON.
- `gui/host.ts`: a `GuiHost` mirroring `clausters.gui.host`, grown over the pieces that already exist — in-page it wraps the `guiHost()` singleton (B4), whose `GuiBridge` (`def`/`feed`/`poll`, B3's `connect_page`/`server_reply` leg already wired to the engine singleton) is the binding surface; the remote leg drives a `--ws` host: `/gui_def`/`/gui_set`/`/gui_free`/`/gui_bind` out, `/gui_event`/`/gui_closed` in.

**Acceptance:** a TS app builds a panel GuiDef and drives the browser GUI host with it; interactions return as `/gui_event`; a `bind`-ed widget drives the audio server with no round-trip through the script, over either carrier (in-page, the bind→engine leg B3/B4 already exercise; and against a `--ws` server) - the same examples the Python client runs against the native host, now in the browser.

**What shipped.** The whole `src/gui/` tree, mirroring `clausters/gui/` module
for module: `guidef.ts` (the full widget catalogue — containers, the light
controls, the heavy `waveform`/`spectrogram`/`plot`, the bus- and tap-fed
`meter`/`scope`/`phasescope`/`spectrum`, `nodetree`, the `bpf`/`pianoroll`/
`piano`/`track`/`clip`/`score`/`patch`/`canvas` editors, plus `toJson`,
`samplesToBlob` and the `Env`↔break-point pair), `host.ts` (`GuiHost` over the
W0 carrier seam, beside the `guiHost()` page singleton and the
`pageGuiConnection()` that wraps its bridge), `ids.ts` (the core-backed widget-id
allocator) and `handle.ts` (the name-addressed widget/window handles). Three
things are worth carrying forward:

- **The GUI reuses the audio client's seam whole.** A `GuiHost` is a
  `Connection` and a name; `GuiHost.page()` drives the wasm host on this page's
  canvas (through `GuiBridge.feed`/`poll`) and `GuiHost.connect(url)` a native
  `clausters-gui --ws` — the two carriers the browser has, behind the interface
  W0 already defined. Nothing above it names one.
- **Nothing pumps.** Where the Python client drains the host from the script's
  loop, this client subscribes once and the host's events arrive as calls:
  `win.widget("cutoff").onEvent(fn)`, `win.onClosed(fn)`, and `query` a promise.
- **The options are TypeScript's, the props are the wire's** (`textSize` →
  `text_size`), and parity is asserted on the **emitted document** —
  `tests/gui-parity.test.ts` rebuilds each reference tree independently and
  compares it against vectors frozen from the Python builders
  (`tests/gen-gui-vectors.py`). Rationale in `docs/decisions.md` ("A GuiDef
  from TypeScript").

**Verified:** `./test.sh` — 45 `node --test` cases (13 new GuiDef-parity and
allocator cases, 3 end-to-end against a real `clausters-gui --ws` host covering
define/query/set/bind/redefine/free, plus the W0/W1 suites) and three
headless-Chrome acceptances, the new one being `tests/gui.html`: a panel built
with the builders, opened on the in-page host, then **played with** — the
gestures are synthesized as pointer events on the host's own canvas, so an
unbound slider's move comes back as a `/gui_event` while the bound knob drives
the engine in the same tab (asserted by reading the node's control back), and
closing the window frees the subtree. Example: `examples/panels/host.html`, now
the product client rather than the B-track harness — the bound and the scripted
control paths side by side, a `/bus_stream`-fed meter/scope loop, the linked
waveform + spectrogram, and one button that swaps the in-page host for a native
one.

Not in scope here, by the plan's own division, and now **W10**: the browser
data paths the heavy views feed on (`/bus_stream` decoding client-side,
`fetch`/`/buffer_getRange` bulk, the wasm peak pyramid) and the
`correlation`/`lissajous` analysis exports — the host already reads those paths
itself, so a GuiDef that names a bus, a tap or a URL works today.

### ✅ W3 - Sequencing: clock, routines, events, patterns

The timing layer, transport-agnostic, sc3-modelled.

- `base/clock.ts` + `base/timebase.ts` + `seq/*`: the routine driver over the **wasm TempoClock** queue (arithmetic and timetag/sample-clock conversion in the core; the `function*`/async driver in TS), with both timebases - the monotonic clock and the **Web Audio sample-clock** (`AudioContext.currentTime`) - and events/patterns mirroring `clausters.seq`.
- Keep the C5 lesson: the clock advances by yielding; the monotonic clock only computes sleeps, so relative timing is exact; the clock never talks to the server.

**Acceptance:** a routine schedules events that play with exact relational timing under both timebases, over either carrier (the sample-clock timebase pairs naturally with the in-page engine's `clock()`), matching the Python client's behaviour on the shared vectors.

**What shipped.** Mostly a *Rust* milestone with a thin TypeScript driver on top.
`crates/clausters-core-web` grew the ten doors the layer needs - the beat-ordered
`Scheduler`, the beat/second/sample arithmetic, the bar grid, bundle assembly
with a timetag, `unix_to_ntp`/`unix_to_sample`, the seeded `Rng`, the builtins
and `degree_to_midinote`, and `SampleClockModel` - each a mechanical shell over
`clausters-core`, the same doors `clausters-ffi` already opens for Python. What
is new in TS is only the coroutine driver, the pacing seam, the queue's
id→routine bookkeeping and the composition of events/patterns/timelines: no
time formula and no random value is computed in TypeScript.

Then `base/{stream,clock,timebase,rand,builtins,context}.ts`, `seq/{event,
pattern,eventstream,timeline}.ts`, and the `Server`'s timed-send path
(`sendBundle`, `sendBundleAfter`, `playEvent`, `sampleTimebase`). Four things
are worth carrying forward:

- **The driver stays on the page; only the wake-up moves to a worker.** A
  routine is a closure over the script's own objects and cannot cross to a
  Worker, so the Python client's background *thread* has no direct port. What
  does port is the property that thread buys: a wake-up the page cannot starve.
  Hence the `Ticker` seam - a shared tick worker in the browser, `setTimeout`
  elsewhere - and, with `Timebase`, the pair of seams that let `node --test`
  drive the real driver by hand, deterministically.
- **The Server anchors the timebase; the clock never talks to a server.**
  `server.sampleTimebase()` resolves by carrier: in-page it pairs the engine's
  counter with the AudioContext's frame counter in one worklet round trip
  (exact - they are the same clock), over a socket it feeds `/clock_query` anchors
  into the core's model. This is the inversion of the Python client's
  `clock.lock_to(server)`, which contradicts that client's own C5 rule.
- **Two Python-client bugs surfaced while porting**, and were fixed in *both*
  clients: `set_tempo` read the pinned instant *after* moving the base beat, so
  a tempo change jumped the timeline (beat 8 went from 4.0 s to 0.0 s); and
  `stop`/`start` restarted the beat axis at zero while the queue kept absolute
  beats, stranding whatever was queued. Both clocks now pin the instant and
  hold the beat across a stop — and a stop keeps *both* origins, the pacing one
  and the wall-clock one, moving them together on resume, which is what keeps
  the first timetag after a restart honest (that third one was only in the TS
  clock, and the port is what exposed it).
- **`/group_queryTree` is not an observation of a schedule.** The reply comes from
  the network-side mirror, which applies each message as it is translated, and
  a note's `/synth_new` and its release are sent in the same instant (only their
  timetags differ) - so the mirror shows a scheduled note born and freed at
  once while the engine still has it sounding. The end-to-end suites read
  `/node_start`/`/node_end` instead.

**Verified:** `./test.sh` - 102 `node --test` cases (the clock/RNG/builtin
parity vectors frozen from the Python client, the driver on manual seams, the
emitted bundle bytes under both timebases, the patterns and the timeline, and
two WS cases against a real `clausters --ws`) and four headless-Chrome
acceptances, the new one being `tests/seq.html`: a pattern on the in-page
engine's own sample clock, its notes' starts and ends read back off the
server's notifications. Example: `examples/transport/sequencing.html` - the generative
half and the seekable half side by side.

Not in scope, by the plan's own division, each now its own milestone:
`automation` (**W11** — a break-point control curve; it pulls in buffers, `Env`
and a control def), `MidiEvent` and MIDI destinations (**W9**, done), the shared
`/transport_set` grid (**W12**), and an NRT/score drive (**W13** — the client has
no score interface, and `Timeline.fromPattern` bounces by driving the ordinary
clock through its manual seams).

### ✅ W4 - Components: the host's canvases in the document

*(What this slot used to name — the responders, MIDI, and the browser data
paths — moved to the milestones after W5.)*

On the desktop, `clausters-gui` opens one window per `window`-rooted GuiDef and
the system's window manager places them. In a tab the drawing surface is a
`<canvas>` in an HTML document, and **the document does the placing** — CSS,
the order of the markup, the flow of the page. That substitution is the
milestone: the desktop working arrangement transposed onto a document, so
canvases interleave with prose and images and one page can be an interactive
text with the instrument sounding beside the paragraph that explains it, or an
editing program whose panels are laid out like everything else on the page.

Running one is the browser equivalent of `clausters-gui --standalone`: the host
is the server's client and **no TypeScript client is loaded at run time**. The
builders run earlier, in the authoring script, and what the page fetches is
data.

- **The host, from one canvas to N** (`crates/clausters-gui/src/host/web.rs`): `window`/`render`/`current_def` are singular today ("the browser shows one at a time"); they become a map keyed by def id — a wgpu surface, a size, a gesture state and a visibility flag each. The native front already keeps one surface per `window`-rooted GuiDef, so the model is ported, not invented. Two reversals ride along: the **element supplies the canvas** (winit's `with_canvas`, instead of `guiHost()` hunting for the one winit appended to `<body>`), and its size comes from the element (`ResizeObserver` + `devicePixelRatio`). A canvas out of the viewport is skipped on the tick and drops its buses from the `/bus_stream`/`/bus_tapStream` sets — a document can hold fifty canvases with three in view, and the browser's own compositing skip does not stop *our* host from computing or the server from streaming.
- **The bundle grows a contract** (`clausters_core::bundle`, opened to the browser by `clausters-core-web` and to Python by `clausters-ffi`): `bundle.json` gains a symbol table, declared `params` and presets, and becomes a file **both** legs read (absent, the native host keeps listing the directory as today). The GuiDef record becomes a *template* with two kinds of hole — `@symbol`, an id the page allocates, and `$param`, a value the tag supplies — while widget ids stay local `1..N` and are offset by an allocated base. **Holes live only in the GuiDef record**, so def payloads are byte-identical between instances and are sent once; the authoring rule that follows is that a bus or a node reaches a def **as a control**, never as a baked constant (which is exactly why today's `piano_voice`, with its `out_ctl(0.0, env)`, cannot be mounted twice). Resolution is two pure functions — `requirements(manifest)` then `resolve(template, allocation, params)` — with the caller allocating in between, so nothing is added to the `/gui_*` protocol and no state to the host.
- **The component** (`src/elements.ts`, `src/runtime.ts`): a custom element owning its canvas, with the declared parameters as attributes and `preset` beside them, mounted in two phases — the GuiDef opens and draws on connect, and the engine half (defs, buffers, boot) goes out on the first page gesture, since the AudioContext is page-wide and N power buttons would be wrong. Failures stay per component. A new **slim run-time entry**, `dist/runtime.js`, carries the engine, the host, the codec and the mount and *not* the builders — today's `examples/panels/piano/index.html` imports the whole package facade to use none of it.
- **The authoring API** (`clausters.bundle`, Python first, Node after): a writer over the existing builders that holds the symbol table, so the author names things instead of numbering them, declares `params` and presets, validates through the core before emitting — an unmountable bundle is unwritable — and generates the five-line ES module that registers the tag.

**Acceptance:** a page interleaving prose with three components — two instances of one bundle and one of another, all authored from Python and mounted with no client library loaded — draws three canvases; the two instances of the same bundle hold different buses and node ids while their def was sent once; a `freq` attribute makes one audibly different from its sibling (asserted on a control bus); a component scrolled out of view stops streaming; one component's failure leaves the rest of the page up; and the same bundles still run on the desktop, `--standalone` and loopback.

**What shipped.** The substitution, and the format that makes it repeatable.

The **browser host went from one canvas to N** (`crates/clausters-gui/src/host/web.rs`):
`window`/`render`/`current_def` — all singular, with the comment "the browser
shows one at a time" — became a map keyed by def id, each entry a wgpu surface,
a size, a pointer, a gesture state, the scope/tap/spectrum histories and a
visibility flag. The native front already keeps one surface per window-rooted
def, so the model was ported, down to the `by_winit` index every per-canvas
event routes through. With it, two reversals: the **element supplies the
canvas** (`attach(def_id, canvas)`, winit's `with_canvas`) instead of the page
grabbing whichever one winit appended to `<body>`, and the **size comes from the
element** (`ResizeObserver` × `devicePixelRatio`), so the host never reads the
DOM. `set_visible` is the one that pays: the `/bus_stream`/`/bus_tapStream` sets and
the animation tick are all derived from the *visible* canvases
(`host::live::demand`, natively tested), so a component scrolled out of the
viewport stops costing a computed frame, wire traffic and server CPU.

The **bundle grew a contract** (`clausters_core::bundle`, opened to the browser
by `clausters-core-web` and to Python by `clausters-ffi`, `CORE_ABI_VERSION` 13):
the GuiDef record is a template with two kinds of hole, resolved in two pure
steps with the caller's allocation in between. Holes live only in that record,
so def payloads stay byte-identical between instances and are sent once — and
`check_def_payload` enforces the authoring rule that follows. Both legs read it:
`--standalone` mounts through the same resolver, and a bundle written before the
contract mounts verbatim.

The **component** (`src/elements.ts`, `src/bundle.ts`, `src/base/pool.ts`) owns
its canvas, takes the declared parameters as attributes, and mounts in two
phases — the GuiDef on connect, the engine half on the page's first gesture. A
new **slim run-time entry** (`dist/runtime.js`) carries the engine, the host, the
codec and the mount and *not* the builders, which needed the page's own host
split out of `gui/host.ts` into `gui/page.ts`.

The **writer** is `clausters.bundle.Bundle`: it holds the symbol table, prefixes
def names with the bundle's, and validates through the core before emitting — an
unmountable bundle is unwritable.

Four things the acceptance found, each a real defect rather than a test
adjustment: the id pools are built on the core's `Registry`, so the core has to
be loaded before them; a pre-contract bundle's id block must be measured from
its template, or two instances overlap; a component's phase 2 has two callers,
so the second must *await* the first rather than return early; and the def
dedup has to be a promise, not a flag, or a sibling boots before the payload is
on its way. Plus one browser behaviour worth knowing: winit focuses a canvas it
creates and the browser scrolls to it, so a document's last component yanked the
reader to the bottom (`with_active(false)`).

**Verified:** `./test.sh` — 111 `node --test` cases (including the module-graph
test that holds the slim entry, and the bundle parity vector: what the Python
writer emits, resolved through the browser's wasm door) and five headless-Chrome
acceptances, the new one being `tests/components.html` — two instances of one
bundle plus one of another interleaved with prose: three canvases drawn, distinct
nodes and buses with one def sent, `freq="110"` resolved on the second, the
off-screen component streaming nothing, and the broken one failing alone.
Examples: `examples/panels/piano/` and `examples/panels/graph-controls/` ported to the writer,
and `examples/editors/document/` — the interactive text the milestone is for.

Not in scope, deliberately, each now its own milestone: window *management*
(**W14** — an element removed from the DOM does not free its def; a
`/gui_closed` travelling back is a separate feature) and a TypeScript bundle
writer (**W15** — the reference client leads and the port is mechanical, the
repo's standing rule).

### ✅ W5 - Docs, examples, tests, packaging

Make it a real, shippable client.

- An mdBook in `clients/web/docs` (mirroring `clients/python/docs`), with the API reference **generated from TSDoc by typedoc** (the TS counterpart of the Python client's pydoc-markdown), and the manual-testing notes kept current. The client books cross-link by their RTD URLs.
- A **selection** of the Python examples ported to TS, the `node --test` suite, and the npm package build; a parity pass against the Python client on the shared vectors (OSC, clock arithmetic, GuiDef JSON).

**Acceptance:** the workspace build yields a usable, installable client; the ported examples run in a browser over the in-page engine, and the carrier is the one line that says so; the docs build like the Python client's.

**What shipped.** The book, five ports, and the packaging held by a checker.

The **book** is the third mdBook (`clients/web/docs/`, `.readthedocs.yaml`
beside it): an orientation, a getting-started that ends with a tab making a
sound, the client layer by layer, the components chapter, the examples catalog,
and an API reference **generated by TypeDoc** from the sources' TSDoc — which
first meant converting the whole tree from Rust-style `///` to `/** */`, a form
TypeScript tooling actually reads. TypeDoc is a user-space *tool*, not a
dependency, parsing with its own TypeScript 5.9 while the package keeps
compiling with the v7 in `node_modules`; it runs with warnings as errors, which
is what widened the exported type surface. Rationale in `docs/decisions.md`
("The web client's API reference").

The **examples** are five ports, each named after the Python example it mirrors
so the two can be read side by side: `multichannel`, `typed-controls`,
`graph-maths`, `wavetables`, `pause-resume`. They were chosen for running in a
page as they stand — live on the in-page engine, interactively or as a scripted
phrase; the offline-render half of the Python set has no browser counterpart
until there is a score drive.

The **package** is publishable but unpublished, and the gap is covered by a
check rather than by care: `tools/check-package.mjs` (what `prepublishOnly`
runs, and `tests/package.test.ts` too) refuses a `dist/` missing the wasm
bundles `build.sh` stages, a version out of step with the crate's, or an
`exports` entry the `files` list leaves out — plus a read of what `npm pack`
would ship. The procedure itself is `clients/web/BUILD.md`, "Publishing".

**Verified:** `./test.sh` — 114 `node --test` cases (the three new packaging
ones on top of W0-W4's) and the five headless-Chrome acceptances; the book
builds clean (`docs/build.sh`, TypeDoc with zero warnings); each ported example
was driven in a browser and asserted **audible** on an analyser, `pause-resume`
across its three states (0.20 sounding → 0.0 paused → 0.20 resumed).

Not in scope, by the plan's own division, each now its own milestone: the rest
of the Python examples (**W16**), the publication itself — the npm registry and
a Read the Docs project — (**W17**), and the `Session` facade this layout
sketched into this slot (**W18**), which is an API layer rather than a
packaging one and leans on verbs the client does not have yet.

### ✅ W6 - The full UGen catalogue *(done 2026-08-03)*

*Deferred out of W1.* W1 shipped the def model with representatives of each
family; this fills out the UGen-graph one, so a graph written against the
Python client ports by transcription rather than by lookup. The Faust
authoring surfaces are W7's, both of them.

- `defs/ugens/`: the rest of the server's UGen catalogue — sources, filters, delays, panning, envelopes, triggers, bus and buffer I/O, the demand pair, the spectral chain (`fft`/`ifft`/`pv_*`, the client side of S8), the output-less roots (`sendReply`/`sendTrig`/`poll`), and the complete unary/binary operator tables.
- The W1 composition rule is unchanged: TypeScript has no operator overloading, so operators stay methods and parity is asserted on the **emitted spec**, never on the source.

**The gap, measured 2026-08-02** (the list above predates the U track, which
grew the demand family from the "pair" it names to thirteen builders). Python
exposes 151 builders in `defs/ugens.py`, TypeScript 116 in `defs/ugens/`; **40
are missing**, and they are not scattered — they are five whole families, which
is why the difference reads as "the same catalogue minus some entries" and is
not:

- **Demand (13)** — `dseries`, `dgeom`, `dwhite`, `diwhite`, `dbrown`,
  `dibrown`, `dxrand`, `dshuf`, `dbufrd`, `dstutter`, `dswitch1`, `duty`,
  `tduty`. The `dr` rate itself has no TS presence, so this is the family that
  costs most: the rate is part of the def model, not just a list of builders.
- **Spectral (17)** — `fft`, `ifft` and the fifteen `pv_*`
  (`pv_add`/`pv_mul`/`pv_max`/`pv_min`, `pv_mag_above`/`_below`/`_clip`/
  `_mul`/`_shift`/`_smear`/`_freeze`, `pv_bin_shift`, `pv_brick_wall`,
  `pv_copy_phase`, `pv_kernel`). The `fr` rate is in the same position as `dr`.
- **Panning and stereo field (4)** — `pan_az`, `rotate2`, `mid_side`,
  `stereo_width`.
- **Convolution (2)** — `conv`, `partconv_frames`.
- **Disk I/O (2)** — `disk_in`, `disk_out`. These are the one family worth
  questioning before porting: they stream from the *server's* filesystem, so
  the builders port fine but only mean something against a native server, never
  against the in-page wasm engine. Port them with that written next to them.
- **Filters (2)** — `svf`, `svf_morph`.

Since W21 the two catalogues are split by family into the same nine module
names, so **each row above already knows the file it lands in**: `ugens/demand.ts`,
`ugens/pan.ts`, `ugens/io.ts` and `ugens/filter.ts` each gain their missing
entries beside the ones they hold, and `ugens/spectral.ts` — the one module the
split left unwritten, because nothing in it is ported — is created by this
milestone. Convolution lands in `spectral.ts`, where the Python client keeps
`conv`/`partconv_frames`.

Naming note: Python's `oscn` is TS's `oscN` — a spelling difference, not a
missing builder. Both directions also carry helpers with no counterpart
(`ugen_input_names` here; `add`/`sub`/`mul`/`div`/`resolveCurve` there, which
are the operator methods the composition rule calls for); neither is a gap.

**Acceptance:** every UGen builder the Python client exposes has a TS counterpart emitting the same spec JSON, checked by extending the frozen vectors (`tests/gen-def-vectors.py`); a graph transcribed from a Python example plays over either carrier.

**What shipped.** The forty builders, in the five modules the gap named, plus
the module the gap did not: `defs/pv_expr.ts`, the per-bin expression language
`pvKernel` takes, which is a *surface* rather than a list of entries. The
catalogues now match name for name — a sweep of both trees reports nothing
missing in either direction beyond the differences this plan already records
(the free `add`/`sub`/`mul`/`div` and `resolveCurve` here, `ugen_input_names`
there). Three things are worth carrying forward:

- **`dr` was already in the def model; `fr` never needed to be.** The gap read
  the two rates as the family's real cost, and only half of that was true. The
  demand rate was there since W1 (`dseq` set it), so the thirteen new sources
  are ordinary builders. The spectral chain sets **no** rate at all: `fft` and
  the `pv*` filters carry the frame at control rate and `ifft` produces audio,
  which the server's own registry decides — so `fr` has no client presence in
  *either* client, and the plan's symmetry between the two rates was wrong.
- **The expression language reuses the graph's math surface** instead of
  copying it. `SynthExpr` gained an operand type parameter, so `PvExpr` extends
  the same class and inherits the whole vocabulary — seventy-odd methods
  carrying the wire's own operator names — while composing its own tree. That
  is what keeps a per-bin `mag.ge(param(0))` and a graph's `sig.ge(x)` the same
  operator by construction, and it is the first step of the `base/absobject.ts`
  the parity section has wanted since W21.
- **A demand stream cannot be shared, and that is a fact about the model, not
  a client rule.** A stream is *pulled*, so two drivers reading one `dseq` node
  take alternate items from it and each hears half the pattern. The builders
  cannot prevent it (the node is a perfectly good input twice over), so it is
  written where it is met: the book's def chapter, and `examples/basics/demand.html`,
  whose duration stream is a factory for exactly this reason.

`conv` and `partconvFrames` land in `spectral.ts` beside the chain, where the
Python client keeps them, and `partconvFrames` — the one plain-number helper in
the catalogue — is frozen as **values** in the vectors rather than as a spec.
`diskIn`/`diskOut` ported with the warning the gap asked for written next to
them: they stream the *server's* filesystem, so they only mean something
against a native server, never against the in-page engine.

**Verified:** `./build.sh && ./test.sh` — 232 `node --test` cases (10 new
SynthDef-parity vectors covering every new family, and the scalar one) and
sixteen headless-Chrome acceptances, the new one being `tests/catalogue.html`:
what a spec vector cannot show, which is that the graph it describes does what
its family says. The brick wall cuts 30 dB above 8 kHz while the passband
survives, a `duty` pulling two `dseq`s visits both its pitches with nothing
sent after the synth starts, the `midSide` round trip returns each tone to its
own channel while `stereoWidth(…, 0)` folds both onto both, and `svfMorph`
sweeps the response from lowpass to highpass on one control. Examples:
`examples/spectral/chain.html`, the port of `chain.py` with the wipe live under
the hand instead of rendered offline, and `examples/basics/demand.html`, the
sequence that lives in the def. Book: the def chapter now names the three
families that are not read like the rest.

### ✅ W7 - The Faust surfaces: the box algebra, then the signal API *(done 2026-08-27)*

*Deferred out of W1.* The two Faust def-authoring surfaces, together because
they are one family — `clausters.defs.boxes` (C22) and `clausters.defs.signals`
— and in that order: the **box API first**, it being the richer and more
important of the two (Faust's own algebra, and the surface a whole `.dsp`
source folds into). And with them the piece the rest of the track never needed:
**a Faust compiler in the page**, so the Faust family stops being the one thing
a browser can author but not run.

- ✅ `defs/boxes.ts`: the point-free algebra (`seq`/`par`/`split`/`merge`/`rec`, `wire`/`cut`, controls, tables) emitting the same box-tree JSON the Python builders emit, plus `faust(src, ...)` to fold a Faust source expression — its libraries (`fi.`/`os.`/`re.`/`pm.`) included — into a composable `Box`. **Done 2026-08-27**, with `defs/expr.ts` (`FaustExpr`) under it and the `asDef`/`fromBox` coercions closed; see "What shipped" below.
- ~~`defs/signals.ts`: the sample-level signal API filled out to the whole surface `clausters.defs.signals` exposes, the same emitted-spec parity rule W6 states.~~ **Already done** — it landed with W1 and has been at parity since: the same ops, the same `select2`/`select3`, `delay`, `fconst`/`fvar`/`sr`, the fifteen unary and six binary functions, `PI`/`TAU`, the five controls and the three tables, with frozen vectors in `tests/def-vectors.json` (`gen-def-vectors.py`, `faust_cases`). What is left of the TypeScript half is `boxes.ts` alone.
- **The browser Faust toolchain** — the new build and packaging leg, below. Against a `--ws` server the two builders work without it (they emit JSON and the native server compiles it, the `faust(src, …)` escape hatch included — it ships its generated program as a `{"op": "faust", "src": …}` node rather than parsing Faust on the client); the in-page carrier is what needs it, and having *one* def family that only runs over WS is the asymmetry this milestone closes.

**The build and packaging step (new to this plan, and the reason W7 is not just
TypeScript).** Nothing in the track so far compiles anything but Rust and TS:
the toolchain is `tsc` with no bundler, and the wasm artifacts are the core and
host bundles `build.sh` stages. Faust in the page adds a second compiler
toolchain, in two halves — **only the first is packaging, and the second is the
one that decides whether the milestone lands**:

- ✅ **The compiler**, built on 2026-08-25. `libfaust-wasm` — the whole Faust compiler as a wasm library — built from `third_party/faust` at the same pin the native library uses, by `third_party/build-faust-wasm.sh`, producing `libfaust-wasm.{js,wasm,data}`, the `.data` carrying the stdlib for Emscripten's virtual FS, and staged by `build.sh` as static assets **off the slim `dist/runtime.js`**, since a page that mounts a *prebuilt* bundle must not download a compiler it never calls. The script documents five departures from `make wasmlib`, the largest being a patch that binds the Box and Signal APIs: upstream binds them for the native library and not for the wasm one, so without it a page could compile Faust source alone. The **packaging half** outlived this milestone and was closed on 2026-08-27: the release builds it (`.github/actions/wasm-vendor`), the SDK is pinned, and `check-package` refuses a package without it — the record is in "Future directions" below ("Who builds `libfaust-wasm`") and in `docs/decisions.md`.
- ✅ **The engine's side, which a compiler alone does not solve, is `B5`** (`crates/clausters-server/PLAN.md`, B track), and it landed on 2026-08-25. The in-page engine had no libfaust and **no LLVM JIT**, so it could not instantiate what a compiler in the page produced; now the Faust module is compiled in the **NRT worker** (not the main thread, as this bullet first said — B6 priced that at the GUI host's frames) and **linked into the engine's own memory and function table**, so the node stays a node and nothing on the wire changes (`docs/decisions.md`). All three def forms work: the box and signal trees are read by `faust::boxes` and `faust::signals` compiled to wasm, so there is one reading of the schema and not two. W7 and B5 ship together, the way G25 pairs with M25; **W7's WS half was never blocked on it**.
- **The decision is recorded** (`docs/decisions.md`, "The page's Faust is a second wasm module linked into the engine's own memory"): which instantiation path the engine takes and why the two it rejects are not near misses, why the protocol learns nothing, and the one hazard the wasm backend carries (its JSON data segment at absolute offset 0). What it left open was the packaging half alone — whether CI builds `libfaust-wasm` or fetches it — closed on 2026-08-27 in favour of the release building it, since there is no fetchable build that binds the Box and Signal APIs.

**Acceptance:** the Python box-API and signal-API examples rebuilt in TS emit byte-identical spec JSON (new frozen vectors), and one of each compiles and plays **over either carrier** — against a `clausters --ws` server, and in the page with no server process, the source compiled by the staged `libfaust-wasm` and sounding through the in-page engine; a page that mounts a prebuilt bundle loads none of the compiler's assets.

**W16's `faust/boxes-library` page rides here**, and is part of this milestone's
acceptance rather than of the example pass': it is the natural proof that a
Faust def compiles in a page.
**And it is B5 it waits on, not the compiler** — the script is an offline NRT
render (`Session.nrt` + `session.render`), and a page's `Session.nrt` renders
through the in-page engine, so writing it against `--ws` instead would make it
the same picture by different calls, which is the one thing a pair of examples
may not be. B5's compiler landing did not unblock it and B5's **offline render**
did, on 2026-08-26: a page's render now compiles the score's Faust defs before
it starts and links them into the renderer's own instance, so `Session.nrt` +
`render()` carry a FaustDef in a tab. The page is writable.
The script is `clients/python/examples/faust/boxes_library.py`; the page is
`clients/web/examples/faust/boxes-library.html`, same material, same names, the
same calls in the same order.

**What shipped.** `src/defs/boxes.ts` at its sibling's path and with its
sibling's surface — the algebra (`seq`/`par`/`split`/`merge`/`rec`,
`wire`/`cut`), `faust(src, …)` with its evaluation-stage arguments, the
controls and the groups, the three tables, the structure primitives, the
seventeen unary and five binary functions, `PI`/`TAU` and `sr()` — plus the two
pieces around it the milestone turned out to need.

- **`src/defs/expr.ts`, the roof the two Faust surfaces share.** `FaustExpr` is
  the last name the 2026-08-25 parity sweep listed as this milestone's
  (`clausters/defs/expr.py`), and porting it is what makes `Box`'s operators
  *the same operators*: it sits under `AbstractObject`, so both `Signal` and
  `Box` answer the whole vocabulary and each maps a selector through its own
  table (the box schema has no `lsh`/`rsh`, and `mod` is `rem` for a signal and
  `fmod` for a box) — an op a family has no node for throws where it is
  written, exactly as it does in Python. `Signal` moved onto it in the same
  pass, which *added* methods rather than removing any. What the branch adds
  over `AbstractObject` is `rsub`/`rdiv`: Python writes `1 - sig` and gets
  `__rsub__`, and a language with no operator overloading needs the case
  spelled out.
- **The coercion, which was the milestone's own loose end.** `asDef` now takes
  a `Box` (W13 left the leg empty saying so), `exprChannels` answers the box's
  own arity, and `FaustDef.fromBox` accepts a `Box` and runs `checkWires` on
  it — the one silent mistake the algebra allows, a `wire()`/`cut()` *object*
  reused in two positions. The raw-JSON form stays for a generated tree.

**Two spellings differ from the reference client, and nothing else does.**
Applying a box is `f.call(a, b)` where Python calls the box itself
(`__call__`), and selecting one output is `st.get(0)` where Python writes
`st[0]`: a class instance in TypeScript is neither callable nor indexable. Two
more are the options bag this package already uses everywhere — `faust`'s
keyword arguments (`{ ins, outs, defs }`) travel as a trailing object, and
`outs()` answers an array rather than a tuple. The emitted tree is the same
tree.

**Verified:** `./build.sh && ./test.sh` — 469 `node --test` cases (5 new in
`def-parity.test.ts`: three frozen box vectors regenerated from the Python
builders by `gen-def-vectors.py`'s new `box_cases` — the library instrument
with its channel selection, the algebra over bare wires, and the
table/control/`sr` corner with a reversed operand — plus the wire-reuse
rejection and the arity rules) and the headless-Chrome acceptances, where
`tests/faust.html` now **builds its box tree with the box API** instead of
spelling the JSON: source, boxes and signals all compiled in the page and
sounded (boxes 0.40 at ~305 Hz), and an offline render carried all three.
Example: `examples/faust/boxes-library.html`, the port of
`clients/python/examples/faust/boxes_library.py` — read side by side, verb by
verb, and run: both render 144000 frames (3.00 s) at peak 0.686. Book: the def
section of "The client, layer by layer" now carries the box algebra, the
`api/` reference gained the `boxes` namespace (and its `signals` entry stopped
pointing at a page mdBook was inventing), and the two claims that B5 had
already made false — Faust needing a native server — are gone from the guide
and the introduction.

### ✅ W8 - Responders: `OscFunc` over the reply stream *(done 2026-08-03)*

*Deferred out of W1*, which grew its reply handling ad hoc inside `Server`. The
client's input path and its role as a general OSC hub (sclang's `OSCFunc`),
mirroring the half of `responders.py` that does not involve MIDI.

- `responders.ts`: pattern-matched dispatch over the connection's reply stream — either carrier exposes it through the W0 seam (`addReply`), so nothing here names a transport — with handlers scheduled on a clock rather than run from the socket callback, the browser counterpart of the Python client's "never block the clock thread".
- The reply handling W1 grew ad hoc inside `Server` (the dispatch table and the `/server_sync` barrier) folds onto this one door, so everything arriving comes in the same way.

**Acceptance:** a TS app registers and unregisters `OscFunc` handlers that fire on server notifications (`/node_start`/`/node_end`, `/done`, `/node_trigger`) over either carrier, and the W1/W3 end-to-end suites stay green through the new door.

**W16's two MIDI pages ride here**, for the same reason and on the same terms:
`io/midi-responder` and `editors/pianoroll-midi` cannot be written until this
milestone gives a page MIDI at all, and writing them is how it is shown to
work.

**What shipped.** `src/responders.ts` at its sibling's path and with its
sibling's surface — `OscFunc(func, path, { src, argTemplate, recv })`, the
`(msg, time, src)` callback with `msg` the reference's `[addr, ...args]` list,
`enable`/`disable`/`free`/`oneShot`, the `oscfunc` builder and the module
default — and `src/base/receiver.ts` under it, the port's one real question.
Three things are worth carrying forward:

- **A receiver wraps a `Connection`, because a page can bind no port.** There,
  a responder registers with a receiver that owns a UDP socket any application
  can target; a tab can be addressed by nobody, so the door is the carrier the
  client already opened. `src` therefore names a carrier (a socket's URL, or
  `page`) rather than a `(host, port)` pair, and the default receiver is the
  **ambient session's server**, resolved per call rather than cached — a page
  can hold two sessions, and each server owns one receiver. Rationale in
  `docs/decisions.md`.
- **`time` needed a new door in the core.** The callback is defined to receive
  the containing bundle's time, and `osc_decode_packet` flattens bundles and
  drops their timetags — right for a reply reader, wrong here. So
  `clausters-core-web` grew `osc_decode_packet_timed`, carrying each message's
  bundle time as Unix seconds (`null` for an immediate bundle or a bare
  message), the rule the reference client's own decoder applies; it is declared
  in `docs/bindings.md` and asserted natively.
- **The client's own reply handling folded onto it**, which is what this slot
  was for: the node ids recycling off `/node_end`, `BusStream` and `TapStream`
  decoding their snapshots, and `Playhead.followTransport` — each had grown its
  own address test inside a raw subscription — are `OscFunc`s on the server's
  receiver now. `Server.onReply` stays under them as the unmatched seam (a
  decoder that wants everything in arrival order is a real caller), and the
  packet is decoded once, at the door.

**Verified:** `./build.sh && ./test.sh` — 221 `node --test` cases (14 new over a
fake carrier: the matching, the template's literal/predicate/hole, the sender
filter, the bundle time, the lifecycle, the one-shot, the builder, a clock-bound
receiver, a handler freeing itself mid-dispatch, and the undecodable packet; 4
new against a real `clausters --ws` server: the node notifications and their
silence once freed, `/done` narrowed by a template, a def's `SendTrig` and
`SendReply` on their own addresses, and the id recycling through the new door)
and fifteen headless-Chrome acceptances, the new one being
`tests/responders.html` — the same matching on the in-page engine, plus a
responder that names no receiver resolving the ambient session's server.
Example: `examples/io/responders.html`, the port of `osc_responder.py` — a def
reports its onsets with `SendReply` and a responder answers each with a synth,
so what arrives is what plays. Book: "Receiving: responders".

Not in scope, by the plan's own division: `MidiFunc` and the MIDI destinations
(**W9**), both directions being one browser API.

### ✅ W9 - MIDI: `MidiFunc` in, `MidiEvent` and MIDI destinations out *(done 2026-08-27)*

*Deferred out of W3*, which left `MidiEvent` and MIDI destinations out of the
sequencing layer. Both directions of MIDI in one milestone, since in the
browser they are one API: Web MIDI is the only MIDI I/O a page has.

- `MidiFunc` over `navigator.requestMIDIAccess`, mirroring `responders.py`/`base/_midiinterface` — note/cc/program dispatch, port selection, handlers scheduled on a clock; convenience responders turn notes into `/synth_new`, as C13 does.
- `MidiEvent` and MIDI as a **destination** of the sequencing layer: an event stream plays to a MIDI output exactly the way it plays to a `Server`, over the `play(destination)` seam W3 established, mapping `Event` → channel-voice messages the way `clausters-midi` already defines them for C11.
- Timing stays **best-effort by design**, as C18 settled for the Python client — but the browser gives it back cheaply: `MIDIOutput.send(data, timestamp)` takes a `performance.now()` deadline, so the driver hands over the deadline it has already computed instead of sleeping to it.

**Acceptance:** a pattern plays to a browser MIDI output on the same beat grid it plays to the audio server, and a `MidiFunc` on an input port drives defs on the server, over either carrier.

**What shipped.** The reference client's MIDI layer, name for name: `parseMidi`,
`MidiScore`, `MidiNrtInterface`, `MidiRtInterface`, `MidiServer` and
`MidiReceiver` in `src/base/midi.ts`; `MidiFunc`, `midifunc`,
`defaultMidiReceiver` and `setDefaultMidiReceiver` beside `OscFunc` in
`responders.ts`; `MidiEvent` beside `OscEvent` on the timeline. A `MidiServer`
is an `EventDestination` and a `PlayDestination`, so the *same* `Pbind` plays to
a MIDI port or to the engine by which object it is handed — which is the
milestone, the rest being spelling.

**The file writers are the core's, not a second implementation.**
`clausters-core-web` grew `midi_write_smf`/`midi_write_clip` over
`clausters-midi` (default features: `live` is midir, which is exactly what a page
cannot have; the writers are pure Rust over midly and compile to wasm unchanged).
So `MidiScore.toSmf` and Python's `to_smf` are one writer reached two ways, and
`tests/midi-vectors.json` freezes the bytes to prove the wasm door is wired to
*that* writer — the failure the shared core exists to prevent. The rows are in
`docs/bindings.md`, in a section of its own: it is the one place whose C
counterpart lives in `clausters-midi` rather than `clausters-ffi`, so the table's
left column is empty and the note names the symbols.

**Web MIDI's one shape difference, and where it is written.** A page cannot
*create* a port — `navigator.requestMIDIAccess()` asks the user once and hands
back what exists — so `port` **selects** here where the reference client's
**opens** a virtual one. Three consequences, each recorded in
`docs/src/platform.md` and in the book's responder page rather than left to be
rediscovered:

- **`requestMidiPorts()` is TS-only**: the grant itself, which the Python client
  has nothing to ask for. Passing its result as `access` reuses one prompt across
  every receiver and output.
- **`MidiRtInterface.open()` is a static async constructor**, because resolving a
  port awaits; the reference client's `__init__` opens on the spot.
- **`MidiServer.write(path)` is Python-only** — a page has no filesystem. Both
  clients have `MidiScore.to_smf`/`toSmf`, which is the byte-level verb the file
  is written from, and a page offers the bytes as a download exactly as
  `wavBytes` does for a take.

Nothing else differs: the ports are named as *shapes* (`MidiOutputPort`,
`MidiInputPort`), which a real `MIDIOutput` satisfies and a test satisfies in
three lines — the same move `Connection` makes, and what lets the acceptance run
with no device.

**Timing.** Best-effort by design, as `C18` settled — but the browser gives some
of it back: `MIDIOutput.send(data, timestamp)` takes a `performance.now()`
deadline, so a note-off two beats out is handed the deadline the driver already
computed instead of being slept to. `performance.timeOrigin` makes the conversion
from the moment's Unix seconds exact rather than sampled.

**Verified:** `./build.sh && ./test.sh` — 17 new `node --test` cases (the parse
against the reference client's answers, the score's stable sort, the SMF and clip
bytes against the frozen vectors, the `Event`→note mapping, the deadline vs the
immediate send, the panic on close, the receiver's port selection and decode, the
responder's three filters, `disable`/`enable`/`free`/`oneShot`, the pinned
default, the `MidiEvent`, and the milestone's own acceptance: one `Pbind` on two
destinations lands its note-ons on one grid and releases each note at its own
sustain) and a new headless acceptance, `tests/midi.html`, which is that
acceptance in a page over the in-page engine — onsets 1/1.5/2/3 on both legs,
four note-offs handed a deadline, a `MidiFunc` playing and freeing two synths on
the engine, and 63 bytes of Standard MIDI File written in the tab.

Examples: `examples/io/midi-responder.html` (the port of `midi_responder.py` —
a keyboard playing the engine) and `examples/editors/pianoroll-midi.html` (the
port of `pianoroll_midi.py` — the keys painted into a roll). Both need a real
device, so they are hand tests; what a machine without one can check was checked,
and both run to the port and report the browser's refusal cleanly. Book:
"Receiving: responders" grew its MIDI half and its playing-to-MIDI half, and
`platform.md` the row above.

### ✅ W10 - The browser data paths: buses, bulk, and the analysis exports

*Deferred out of W2.* The paths the heavy views feed on, read by the **script**
this time. The host
already reads them itself (that is why a GuiDef naming a bus, a tap or a URL
works today); this is the client getting the same numbers.

- Control buses over the connection: `/bus_stream periodMs bus...` subscribed from the client and its periodic `/bus_set` snapshots decoded in a responder (W8's door) — the message-based counterpart of the native host's shared memory (G14). The server side exists on both carriers already: one subscription per client, replaced per call, `periodMs <= 0` cancels, 10 ms floor, ≤128 buses (`docs/schemas.md`), and B3 left `/bus_stream`/`/bus_tapStream`/`/buffer_getRange`/`/clock_query` streaming over the in-page leg too.
- Bulk buffers by `fetch`/`/buffer_getRange` (G15), with the **peak pyramid built in wasm** from the fetched samples, so a waveform draws at screen resolution without a second implementation of the reduction; plus the fetch + `decodeAudioData` → `bLoad` sample path B3 left in `bundle.ts`, folded into the client's buffer API.
- The core's `correlation`/`lissajous` analysis exports surfaced to TS.

**Acceptance:** a TS app reads a control bus and a buffer over either carrier and the figures it reads are, number for number, the ones the GUI host draws from the same source.

> **Amended in place by W26** (2026-08-20). This acceptance read "and draws them
> **itself** (a canvas the script feeds, not a host-fed widget)", and that
> clause was the divergence: it was written when a hand-drawn canvas was the
> only way to prove the numbers arrived — `scope`/`plot` and the host's own
> widgets landed six days later — and it stayed as a rule long after it had
> stopped being one. Everything drawn is drawn by the host. What the milestone
> actually established, and what is still true, is the sentence above: one
> implementation of every figure, reached by whoever needs it.

**What shipped.** The three paths, and the move that makes "numerically
matching" true by construction rather than by care.

The **script reads what the host reads**. `Server` grew the commands
(`streamBuses`, `tap` with a `taps` registry beside the bus and buffer ones,
`streamTaps`, `getSamples` chunked by the frame ceiling the transport
advertises) and `src/data/` the sources over them: `BusStream` decoding the
periodic `/bus_set` snapshots, `TapStream` placing each `/bus_tapStream.reply` window on its
tap's own sample axis by `endPosition`, `Peaks` over the wasm pyramid, and the
measurements a view is drawn with. (The pyramid's pixel-row read went with
**W26**; the cache and its own readers stayed.) The subscriptions rode
`Server.onReply`, and **W8** folded them onto `OscFunc` without changing their
surface, as this slot said it would.

Three things are worth carrying forward:

- **The signal logic moved into the core.** The oscilloscope's trigger
  alignment and the spectrum's decibel curve lived in the GUI host crate,
  correctly, while the host was the only thing computing them; a page drawing
  its own trace made a second consumer, so they became
  `clausters_core::{oscil, spectrum}` and the host now consumes them from
  there. That move was right and stands — the code is in the core, natively
  tested, and the host reads it. What did not stand is the second consumer:
  **W26 removed the JS door onto `oscil` and `spectrum`** (and onto a pixel
  row), because a figure of the *screen* computed in a client is a drawing the
  other client does not have. Rationale in `docs/decisions.md`.
- **The peak cache is byte-identical across clients.** `Peaks.toBytes()` writes
  what the Python client writes and what the GUI host maps — the mono layout
  for one channel, the multichannel one above it — which is what the parity
  vectors assert, one digest covering the whole format.
- **The bulk path is read-only, and not by choice.** The server has no
  buffer-write command: reading a buffer has `/buffer_get`/`/buffer_getRange`,
  and nothing writes one back. So samples reach a buffer through `/buffer_gen`,
  `/buffer_allocRead`, or — in the page, where the carrier shares memory with the
  engine — `Buffer.load`, which fetches and decodes with the browser's own
  decoder and installs through the embed door. Writing from a client is noted
  as **M31** in the server's `PLAN.md`; the order will be the standing one,
  server command → the Python client → the port here.
- **On one page, the host and the script are one client.** Everything reaching
  the in-page engine goes through one shared-memory ring, which the server sees
  as a single `ClientId::Ring`, and `/bus_stream`/`/bus_tapStream` are one
  subscription per client — so a host `meter` and a script `BusStream` take the
  stream from each other, and the host (which only re-subscribes when its own
  widget set changes) stays frozen afterwards. Found by probing after the
  milestone was written, reproduced in `tests/ring-clash-probe.html`, and fixed
  where it belongs: server **M31**, ring clients get identities. Until then the
  book says plainly that a page picks one live reader; over a socket the two
  are ordinary separate clients and nothing collides.

**Verified:** `./test.sh` — 137 `node --test` cases (23 new: the peak cache and
the stereo field against `data-vectors.json` frozen from the Python client, the
trigger and the spectrum's behaviour, the snapshot decoding and the bulk
chunking over a fake carrier, plus four against a real `clausters --ws` server
— a streamed bus, an LFO through it, a tap carrying a synth's samples with its
trace locked, and a buffer read back in chunks) and six headless-Chrome
acceptances, the new one being `tests/data.html`: a def feeds a bus and a tap,
the script subscribes to both and reads a generated buffer, and every figure is
checked as a number (**since W26** — it drew them on a canvas until then).
Examples: `examples/views/meters.html`, the three paths in one page, each under the
host view that reads it (**rebuilt by W26**; it drew its own canvas before);
and `examples/views/editor.html`, the
port of the Python client's `editor.py` — a decoded file in a server
buffer, drawn by the **host** as a linked waveform and spectrogram, with a
transport whose playhead is anchored to the engine clock and whose pause is
`/node_run`. Book chapter: "Reading the server".

### ✅ W11 - Automation: a break-point curve as a control vector *(done 2026-08-03)*

*Deferred out of W3*, because it is the one sequencing piece that is not pure
timing: the TS side of C23 pulls in buffers, `Env` and a control def.

- `seq/automation.ts`: a break-point curve discretized into a control buffer on the server (`/buffer_gen "env"`, the server's own `envshape`) and read back onto a control bus by a lane synth (`OutCtl`), prepared without blocking the driver, then played and freed like any other element.
- The `bpf` builder already in W2's GuiDef catalogue becomes its editor, so the curve is authored, heard and edited over the same loop the multitrack editor uses.
- **`plot(automation)` comes with it** (*named here from W23*, which ports the visual verbs without this kind): an automation's curve *is* an `Env`, so the leg is the `Env` one already written, labelled with the automation's control name — a few lines once the class exists.

**Acceptance:** a curve authored in TS drives a synth's control over either carrier with the same values the Python client produces for the same break points, and dragging it in the browser GUI's `bpf` widget moves the sounding value.

**Removed 2026-09-20.** `seq/automation.ts` is gone with its Python sibling, and the curve it carried is `Bpf` in `defs/ugens` -- see "`seq/automation.ts` goes, and `Bpf` comes" in Found by use, and the entry it references in the Python plan for why. What follows is the record of what this milestone shipped, kept as written.

**What shipped.** `seq/automation.ts`, at its sibling's path and with its
sibling's shape: `LANE_DEF`, `autoLaneDef()`, `addAutomationDef()` and the
`Automation` class (`fromPoints`/`toPoints`/`duration`/`prepare`/`play`/
`stop`/`free`), exported from `seq/` and dispatched by the free `play` — the
same placement the reference module has, down to staying out of the package
facade, which is where the Python client keeps it too. Three things are worth
carrying forward:

- **The two phases are the same two, for a different reason.** There they keep
  a *thread* unblocked; here `prepare` is the half that `await`s and `play`
  waits for nothing, so a routine can start a lane without holding up the
  page's one thread. Same split, same words, the language doing the arguing.
- **`play` refuses an unprepared curve rather than preparing it.** The
  reference verb prepares on the spot, blocking off the clock thread; a
  synchronous verb in a page cannot, and returning a promise from `play` for
  one kind of playable would break the verb. So the refusal names
  `await auto.prepare(server)`. The other half of that asymmetry — the NRT
  self-prepare — has nothing to port to: there is no score destination here
  (**W13**).
- **The `/buffer_gen "env"` payload is tagged, not inferred.** A whole-numbered
  level would otherwise ride as an int where the reference client sends a
  float, so `envGenArgs` tags every value the way that client types it (the
  shape an int, everything else a float) and the parity vector asserts the
  tags as well as the numbers.

The one piece of this slot that did **not** ship is the one it borrowed:
`plot(automation)` needs `plot`, which was not written yet. *(It landed with
**W13**, which brought the whole verb forward.)*

**Verified:** `./build.sh && ./test.sh` — 188 `node --test` cases (7 new: the
lane def's spec and three curves against `seq-vectors.json`, frozen from the
reference lane by the new `gen-seq-vectors.py`; the target normalization; the
refusal; and one against a real `clausters --ws` server where the curve sweeps
a `/node_map`-ed control read back off a bus) and twelve headless-Chrome
acceptances, the new one being `tests/automation.html`: the lane sweeping a
mapped control on the in-page engine (200 → 1153 → 2107 read off the bus by
the script), `stop` holding it, then the same curve seeded into a `bpf` widget,
**bent by a synthesized drag**, coming back as shape 5 with a curvature, and
the rebuilt lane reading 544 where the straight one read 2107 — the drawn
curve and the played one being one object. Example:
`examples/transport/automation-lane.html`, the port of `automation_lane.py` with the
editor beside it (the Python one renders offline, which a page has no drive
for). Book: "Automation: a curve driving a control", in the routines chapter.

**The frozen vectors were re-checked while porting**: every generator in
`tests/` (`osc`, `def`, `gui`, `clock`, `data`, `bundle`) was re-run against
today's Python client and none of the committed files moved — the parity
surface is exactly what it claims to be, and `seq-vectors.json` joins it.

### ✅ W12 - The shared `/transport_set` grid *(done 2026-08-03)*

*Deferred out of W3.* Phase alignment across clients — the TS counterpart of
C15 and of C16's `follow_transport`.

- `quant` honored when a routine starts (snap to a beat boundary), and joining the server's `/transport_set` grid so pages started at different moments share one bar line.
- Following the `/transport_play|stop|locate` broadcasts, so a page's playhead rolls in lockstep with every other client: the server broadcasts control, never audio.
- W3's rule is not bent: the clock still never talks to a server. The `Server` feeds the grid inward, the way `sampleTimebase()` already anchors the timebase.
- **`Session.joinTransport()`** (*owed here since W18*, which shipped the facade without it): the third of the Python `Session`'s chaining verbs, beside `lockToServer`. It is one line over whatever this milestone gives the clock, and the facade is incomplete against its reference until it exists.

**Acceptance:** two pages — or a page and a Python client — join the same transport and land on the same bar; a `/transport_locate` moves the page's playhead with it.

**What shipped.** The joining half, in the two places the reference client
keeps it, plus the facade verb it was owed.

- **`TempoClock.joinTransport(server)` / `leaveTransport()` / `gridBeat()`**
  (`src/base/clock.ts`): the join reads `/transport_query` once and keeps three
  numbers — tempo, origin, and which axis the origin lives on — so W3's rule
  holds exactly as written: the clock reads a `Server` handed to it and never
  talks to one again. Nothing about a joined clock is asynchronous afterwards.
  `play(item, quant)` now snaps against `gridBeat()` rather than `beats()`,
  which is the whole behavioral change: on an unjoined clock the two are the
  same number, so no existing page moved.
- **Two axes, as in Python.** A clock on a `SampleTimebase` keeps the origin in
  samples and reads its own counter, which is sample-exact by construction; a
  wall-clock one maps the sample origin to Unix time through the
  `/clock_query` anchor and the core's `samples_to_secs`. A timebase swapped
  out from under a joined sample grid falls back to the clock's own beats
  rather than reading a meaningless origin — re-join after a `lockToServer`.
- **`Playhead.followTransport(server, { quant })` / `unfollowTransport()`**
  (`src/seq/timeline.ts`): the `/transport_query.reply` broadcasts drive the
  local transport — play rolls it from the broadcast position, stop halts and
  locates it. It shipped as a raw `server.onReply` subscription, W8 not being a
  prerequisite: a page has one connection per server and every reply already
  arrives on it. **W8 folded it onto `OscFunc`**, where the reference client had
  it all along — the receiver being the connection the page already has rather
  than a socket opened for the purpose.
- **`Session.joinTransport()`** — the third chaining verb, one line over the
  clock's, closing what W18 shipped the facade without.
- **The reference client moved with it.** `grid_beat()` was private in Python
  (`_grid_beat`) and a test was already reaching through the underscore, while
  the example and two book pages recomputed it by hand from `transport()` and
  the timebase. It is public there now, with `joined` beside it, so the two
  clients name the same thing — and `sync.py`'s `next_bar_sample`
  is a line shorter for it.
- **A decode divergence found by the port** (`crates/clausters-core-web`): an
  OSC **timetag argument** crossed to JS as raw NTP seconds where the Python
  decoder yields Unix seconds. Nothing read one until the wall-clock join
  needed `/clock_query.reply`'s third field, so it had never surfaced; the
  wasm door now converts through the core's own `ntp_to_unix`, and the two
  clients read one wire the same way. The committed vectors could not have
  caught it — they are encode vectors, and a decode divergence is invisible to
  byte parity — so `gen-osc-vectors.py` grew a second output,
  `osc-decode-vectors.json`: packets the Python encoder cannot build, paired
  with what the Python decoder reads out of them.

**Verified:** `./build.sh && ./test.sh` — 196 `node --test` cases (8 new) and
the twelve headless-Chrome acceptances, unchanged. Five of the new cases are
offline: the grid as the conductor's axis and not the clock's, two clocks
landing on the same bar from different beats of their own, the wall-clock
mapping through the anchor, an undefined transport left alone, and a playhead
driven by simulated broadcasts. Two run against a real `clausters --ws`
server — a wall-clock and a sample-locked client join one grid, agree on it
and land their notes under 50 ms apart, and a playhead follows a conductor's
play / locate / stop over the wire and stops following on
`unfollowTransport` — and the eighth is the decode-parity vector. Example:
`examples/transport/sync.html`, the port of `sync.py` with the
following half Python's does not have — driven headlessly, a client joining
2.6 beats late still sounded at grid beat 4.011 alongside one that had been
waiting. Book: the joining and following sections of "The transport".

### ✅ W13 - An NRT / score drive *(done 2026-08-03)*

*Deferred out of W3*, whose `Timeline.fromPattern` bounces by driving the
ordinary clock through its manual seams. The third `Server` interface, beside
the two carriers: a destination that *writes* time instead of waiting for it.

- A score destination for the sequencing layer — the same pattern or timeline that plays live emitted as a timestamped score — rendered either by a native server's NRT mode over WS, or in-page by the wasm engine running faster than real time into a buffer the page can play or download.
- W3 already *bounces* without one (`Timeline.fromPattern` drives the ordinary clock through its manual seams); what is missing is the interface, not the arithmetic.
- Score parity is the check C5 keeps on the Python side: one piece, one score, compared byte for byte.
- **`Session.nrt()` and `session.render(...)`** (*owed here since W18*): the third factory and the verb that drains the clock into a render. W18 shipped the facade with the two live carriers only, and said so — a facade must not name a verb it cannot keep, which is the whole reason this pairs with the drive rather than preceding it.
- **`defs/asdef.ts`** — the ephemeral-def coercion (`asDef`, `exprChannels`), so a bare **expression** becomes playable: `play(sine(440).mul(0.5))` sends a def it wrapped for you. W18's `play` dispatches every other kind and refuses this one by name.
- **The three rendered legs of `plot`** (*deferred out of W23*, which ports the visual verbs with only what runs live): a def, a bare expression and — through them — the offline look at what a def actually produces without a server or an audio device. That is the Python verb's headline use, and it is blocked on nothing but this drive.

**Acceptance:** a piece written once emits a score byte-identical to the Python client's for the same input, and renders from the browser to a WAV that matches the native NRT render.

**What shipped.** The drive, its two verbs, and — since the verb it was
deferred *from* had not landed either — the whole of `plot` with it.

- **The score carrier** (`base/connection.ts`): `Score` and `ScoreConnection`,
  the Python client's `OscScore`/`OscNrtInterface` at this client's seam. A
  `Connection` grew a `timeMode` and a structured `addBundle(secs, messages)`,
  and `Server` branches on the first exactly where the reference branches on
  `interface.time_mode` — a score's bundle is stamped in seconds from the
  render's start, its `latency` is 0 (there is no deadline to lead), its node
  ids are unbounded (no `/node_end` stream to recycle from), and every command
  that would await a `/done` resolves at once, since nothing answers a score.
  Rationale in `docs/decisions.md`.
- **`TempoClock.render(until?)`** — the same driver the browser runs with the
  waiting taken out, synchronous on purpose: nothing is being waited *for*.
- **`Session.nrt()` and `session.render(...)`**, closing what W18 shipped the
  facade without, and **`Server.render`** under them.
- **`render.ts`**: the verb, `RenderStats`, `renderScore`, `bounceDef`,
  `wavBytes`. No `path` — a page has no writer and no filesystem, so the take
  is a `Float32Array` and `Buffer.fromSamples` (new) puts it straight back into
  the engine, which is the browser's render-then-load.
- **`defs/asdef.ts`** — `asDef`/`exprChannels`/`isExpr`, so `play`, `plot` and
  `render` all take a bare expression. `play` dispatches it now; the Faust
  `Box` leg had nothing to coerce until the box algebra landed (**W7**, which
  filled it on 2026-08-27).
- **`plot.ts`, all six legs** (*brought forward from* **W23**, which never
  shipped): the three rendered ones this milestone unblocked (a def, a bare
  expression, an `Env`/`Automation`) and the three live ones W23 had scoped (a
  `Buffer`, an iterable/`Pattern`), plus `PlotWindow` and
  `gui/ambient.ts`'s `setAmbientHost`/`ambientHost`. **W23's planned decision
  entry is obsolete**: it argued the `Env` leg would reach the same math by
  another door (`/buffer_gen "env"`), because a page had no NRT — with one, the
  leg is the reference client's verbatim, an `envGen` rendered offline, and the
  parity vectors compare the drawn curves across clients.
- **A seedless render is a fresh take again.** The engine's entropy source is
  `SystemTime`, absent on wasm, so a render given no seed took a *fixed* one
  and every take of a noisy piece was the same take. The client forwards a word
  from `crypto.getRandomValues`, which is what the wasm shell's own comment
  asks the caller to do.
- **Both clients gained `defs` on the bounce paths.** `render(pattern)` sent
  the extra defs only on the def path — in Python too — so a bounced pattern
  naming its own instrument rendered silence against an ephemeral session that
  had never been sent it. Fixed in `clausters/render.py` and here.

**Verified**, in pieces rather than by one `./test.sh` run (the browser pages
are ~460 MB each and were run individually): the node suites, `plot.html`,
`gui.html` and `data.html` under headless Chrome, and the example driven end to
end. **The full page suite has not been run against this commit** — do that
before the next release. The acceptance's first half is
`tests/score-parity.test.ts` against `score-vectors.json`, frozen from the
Python client's own NRT sessions by the new `gen-score-vectors.py`: three
pieces — a synth, a routine, a pattern — written twice by hand and compared
**byte for byte**, which pins the score epoch's timetag packing, the ordering
rule, the framing and the beat-to-second mapping in one assertion. (The pieces
send no def: a def's payload is JSON *text* whose formatting differs between
the two serializers, which `def-parity.test.ts` already pins by comparing the
parsed spec.) Beside it the render half — a score this client wrote rendered by
the engine's wasm, the seed drawn fresh and then handed back for a
sample-identical replay, an expression refused for being wider than the
render's outputs, `until` bounding an endless pattern, and the three rendered
envelopes matching the Python client's drawn curves. The page half is
`tests/plot.html`: the six kinds each opening a window the host reports back.
Example: `examples/buffers/offline-render.html` — a phrase rendered at 60x real time, looked
at, downloaded and played back through a buffer, with the seed demonstrated on
a noisy def. Book: "The ambient verbs: play, plot, render".

### ✅ W14 - Component lifecycle: freeing what a removed element owns *(done 2026-08-03)*

*Deferred out of W4*, which mounted components but never unmounted them: an
element removed from the DOM leaves its def standing, and a window the host
closes has no way back to the page. The missing half of the mount, in both
directions.

- **Down** (`src/elements.ts`, `src/base/pool.ts`): `disconnectedCallback` frees the component's GuiDef subtree (`/gui_free`), returns its allocated block — widget ids, buses, node ids — to the core-backed pools, and drops its canvas entry from the host (`web.rs`'s map, the `set_visible` sibling), so a long document that adds and removes components does not leak ids, streams or surfaces. The engine half is page-wide and stays up; only what the instance allocated goes.
- **Up**: `/gui_closed` travelling back from the host to the element that mounted the def — the event exists on the wire and in the `GuiHost` driver (W2), but a component has no handler for it; a host-closed window must reach its element rather than leave a live tag over a freed def.
- The reverse of W4's two-phase mount is deliberately **not** symmetric: a re-connected element mounts again from the same bundle (defs already sent, a fresh allocation), so the resolver is re-run, not cached.

**Acceptance:** a page that mounts and removes the same component a hundred times holds a flat id/bus/node occupancy (read from the pools and from `/group_queryTree`); a removed component stops sounding and stops streaming; a `/gui_closed` from a native `--ws` host reaches its element; and the surviving components on the page are untouched throughout.

**What shipped:** `freeBundle` (the mount's way out: `/gui_free`, `/node_free`,
`detach`, and the allocation back to the pools — the page-shared def payloads and
sample buffers deliberately kept), `disconnectedCallback` and the `/gui_closed`
handler queued on one chain per element so a DOM *move* cannot race its own
teardown, `Pool.inUse` (the occupancy a leak is read from), and
`ClaustersGui.deliver`, where a foreign host's event stream joins the page's.
Two defects the acceptance found: `defineComponent` set `src` in the
constructor, which throws on `document.createElement` — the whole
script-mounting path — and a component's canvas only followed its element's box
at mount, so one appended and mounted inside a single task kept the 1x1 backing
store it was measured at.

**Verified:** `./test.sh`, the new page being `tests/lifecycle.html` — a hundred
mount/remove cycles leaving the pools and `/group_queryTree` exactly where they
were, the removed instance going from peak 0.125 to silence on the engine's own
output (the survivor paused, so it is the only thing sounding) and off the
`/bus_stream` set, and a `/gui_closed` reaching its element. The one thing not
exercised end to end is the *socket*: the packet is the one a native `--ws` host
sends, delivered through `deliver` rather than by a host process, since a
component mounts into the in-page host and nothing there closes a canvas.
Example: `examples/components/lifecycle.html` — instruments added and removed by hand, with
the pools' occupancy on screen.

### ✅ W15 - The TypeScript bundle writer *(done 2026-08-27)*

*Deferred out of W4*, which shipped the writer in Python only — the reference
client leads and the port is mechanical, the repo's standing rule. This is that
port, so a bundle can be authored in the same language the page is written in.

**It is a node milestone, and that was decided rather than assumed** *(with the
user, 2026-08-26, closing the `panels/standalone` entry in the server plan)*: a
bundle is an input a static page boots with no interpreter, so **writing** one
is not something a page does. The file writer below is the milestone's centre
and it runs in node; the page's half is the in-memory mount, which writes
nothing. **That made "Node target" (then a Future direction) this milestone's
dependency rather than a someday**, and it shipped here rather than separately
— the entry left that list, as an entry that converges into a milestone does.

- `src/bundle-writer.ts` (authoring, **not** part of the slim `dist/runtime.js`): the TS counterpart of `clausters.bundle.Bundle` — the symbol table, the bundle-prefixed def names, the declared `params` and presets, validation through the core wasm door (`check_def_payload` and the `requirements`/`resolve` pair) before emitting, and the generated five-line ES module that registers the tag. An unmountable bundle stays unwritable, on this leg too.
- Runs in Node (a file writer) and in the page (an in-memory bundle mounted without a round trip through disk), the two being the same code over a small output seam.

**Acceptance:** the W4 bundle parity vector runs both ways — what the TS writer emits and what the Python writer emits are byte-identical for the same input, and each resolves through the browser's wasm door to the same mount; `examples/editors/document/` rebuilt from the TS writer draws the same page.

The first half is met and is the suite's own assertion. **The second is the
half that waits on the open decision below**: the bundles that page mounts are
written by `examples/panels/*/make_bundle.py`, so rebuilding them from the TS
writer means adding a node script to a directory that holds pages — which is
exactly the question this milestone did not answer. What stands in for it until
then is stronger than a redrawn page and weaker than a ported script: the two
writers are compared on bytes, so a bundle written by either is the same
directory by construction.

**The output seam turned out to be `files()`, and it went into both clients.**
`write(directory)` is `files()` plus the disk, and `files()` — the whole bundle
as `path -> text` — is what a page mounts (`openBundle({ files })`, a `Source`
inside the mount that reads a path from memory or fetches it under `base`, the
one place that had to learn the difference). A verb only one client had would
have been the divergence this rule exists to stop, so `Bundle.files()` is in
the Python client too, and `write` there is now the same two lines.

**Byte-identity is what forced the format to become canonical.** Two writers
emit one directory only if they agree on the bytes, and JavaScript has a single
number type: `220.0` is unsayable there. So both writers emit **canonical
JSON** — keys sorted (which also keeps the two GuiDef builders' key order out
of the comparison), no space between tokens, two spaces of indent for the two
files a person reads, and an integral float spelled `220`. Python's writer
moved to meet it; nothing downstream reads a type out of the spelling, and the
core already coerces an integer where a `"type": "float"` is declared. The
sorted keys also mean the *files* are sorted where the builders' output was
not, which is why this had to be decided rather than discovered.

**The node target, which was the dependency.** `loadCore()` with no argument
now finds the core's `.wasm` in either environment — the glue's URL-relative
fetch in a browser, a read off disk under node (the emitted `dist/base/` layout
and the source `src/base/` one, in that order) — so the 31 suites that each
carried their own `readFile` of the same file simply call `loadCore()`, which
is the load path being *exercised* rather than described. The boundary is
written down in the book (`docs/src/platform.md`, "Without a tab: the client
under node"): the def, sequencing, arrangement, data and writer layers port and
the WS carriers work; the in-page engine and the page host do not; and the
facade `import "clausters"` does not either, because importing it registers
custom elements a document has to exist for — so a node script imports the
subpaths, and `clausters/bundle-writer` re-exports `loadCore` to be
self-sufficient.

**Verified:** `./test.sh`. The parity suite is the acceptance and it holds both
halves — the TypeScript writer's `files()` compared **byte for byte** with the
frozen output of the Python writer for the same authoring calls, `write()`
compared the same way against what lands on disk, and what the TS writer emits
resolved through the wasm door into the frozen mounts. The new page is
`tests/authored.html`: a bundle authored in the tab, mounted from memory,
drawing and sounding, with the assertion that the page's own resource timeline
holds **no** bundle request. Example:
`examples/components/authored.html` — the same thing by hand, with the
emitted directory listed on screen.

**What it leaves open, and it is the decision this milestone did not take:**
where a **node script** lives in `clients/web/examples/`. The directory holds
pages, the `examples` skill says a web example *is* a page, and the counterpart
of `standalone.py` is a script — so the entry in the server plan ("Two pairs read
side by side turn out not to be pairs") stays open with exactly that question,
and the writer shipped without its node-side example. What it did not lack is a
manual test: `write()` is covered by the suite, and the page half has both a
smoke and an example.

### ✅ W16 - Example parity with the Python client *(done 2026-08-25)*

*Deferred out of W5*, which ported the examples that run in a page as they
stand and left the rest. This closes the gap, so a Python example and its page
read as **one example in two languages**: same material, same names, the same
calls to the same API in the same order, one written as a script and one as a
page. Not one *catalogue* — no book enumerates them, and the page keeps its own
spelling rather than the script's name (below).

**It is now blocked, and by something that is not porting effort.** The Python
client's GUI surface was reformed on 2026-08-23 (its plan's "The client API
reform" track, C39–C43 and C46): a builder returns a `View` that opens itself,
`window()` is `view()` and any root opens, ids belong to the instance, the
samples a view draws are a `source`, a control declares its range and a widget
reads it, and a window binds against the controls it was built from. Every one
of those changes what an example *says*, so a page ported against the surface
this client has today is a page that has to be written twice. The port of that
reform — its shape is in W24, "The GUI node becomes a `View`" — goes first, and
this milestone's acceptance is exactly what makes that an order rather than a
preference: two programs that produce a similar picture by different calls are a
divergence, not a port.

- The remaining `clients/python/examples/` ported to `clients/web/examples/`, each named after the example it mirrors — **the page's own spelling**: a hyphen for the underscore, and without the `gui_` prefix, which says which *process* runs it and means nothing to a page (`composer.py` is `composer.html`, `offline_render.py` is `offline.html`). Where a page's name cannot be read back to a script's, the page's header comment says which example it is.
- Most of what is left is **not** blocked on porting effort but on a surface this client does not have yet — MIDI, automation, the transport grid, an offline render, the box algebra, the UGens outside the shipped set. Each such example lands with (or after) the milestone that opens its surface, which is why this slot is a destination rather than a queue.
- The examples that are Python-process shaped by nature (a launcher, a live UDP peer, a native GUI shell) have no page counterpart and stay unported. **This is stated where a reader is, not in a catalog** — the project's example rule keeps the books out of enumerating them, so the absence is recorded in this plan, and the *nearest* page says in its header what its Python sibling does that a tab cannot.

**Acceptance:** every Python example either has a web page named after it or a reason stated in this plan for having none, and each ported page runs on the in-page engine with the carrier line marked. And, for a pair that exists twice, the stronger check the `examples` skill now states: the two are **one example in two languages** — same material, same names, the same calls to the same API in the same order — so a port is finished when the two screens can be put side by side and read as the same piece.

The largest single item behind this, named here because it is a **track and not
an example**: `composer.py` needs the **arrangement layer** — `clausters.form`
(elements placed recursively, and the rendering that flattens them) plus the
multitrack `Editor` and its transport, roughly two thousand lines of Python with
no TypeScript counterpart — and it pulls W13 (the offline bounce of its take)
with it; the automation lane it also needs is here since W11. No design is staged for that port, and the
cross-client rule says the reference client is finished and polished first, then
ported, with whatever is language-agnostic pushed into the shared core as it is
written; deciding *what* goes down there is the first question of that milestone,
not a detail of it. Until then `clients/web/examples/editors/composer.html` covers the
**host** half — the lanes, clips, shared axis, drag grid and gestures, built as
widgets with no model behind them — which is what the host's own bugs need to be
reproducible in a browser, and it is where G32b was found.

**Done, and the count is the milestone's own measure.**
On 2026-08-25 the pairing stood at **19 pairs, 47 scripts with no page, 12 pages
with no script**. Two batches the same day took it to **33 pairs, 33 scripts
alone, 11 pages alone**: `basics/hello-note`, `basics/envelope`, and the whole
of `panels/` — `skeleton`, `panel`, `bind`, `stack`, `text`, `workspace`,
`attach`, `canvas`, `oscsend`, `shell`, `gestures`, `style`. Each was
written against the script line by line and then **run** under headless Chrome,
which is the half that matters: four defects came out of them, none in the
pages.

- **Opening a server adopted nothing**, so the very first example — `Server`
  then a bare `play` — failed with advice about two verbs the reader had not
  asked for. In "Found by use", fixed.
- **A window handle's `controls` was `controlMap()` here**, a name nothing
  outside a test used and the reference client spells `controls`. It is
  `controls` now, and a **property** answering a plain object, which is the
  reference's shape down to the last detail.
- **`query()` answered a record here and a `(kind, props)` pair there.** The
  record won and **the reference client moved**: `clausters.gui.WidgetInfo` is
  a dataclass beside the server's own records, printing one readable line like
  every one of them, and the timeout it used to swallow with `None` now raises
  `ReplyTimeout` — which is what every other query in that client already did,
  so the odd one out was the GUI's. The parity vectors caught the first thing
  that drifted: a prop's number printed `20.0` there and `20` here, because a
  float is a float in one language and a number in the other. Both run the
  `%g` every other record line already ran.

- **An attached `GuiHost` did not know its surface.** `panels/attach` is *about*
  the two verbs, and a second handle over the page carrier could not open a
  window into an element: only `boot` set `page`. What `boot` marks is
  ownership, never what the host is, so `attach` reads the carrier's surface
  too.

The lesson is the one the milestone was written for: the pages are not the
product, the **exercise** is. Nothing had opened a bare server on a page before,
so nothing had noticed that a page could not — and nothing had attached a second
GUI handle in a tab, so nothing had noticed that one could not draw.

**`panels/style` stopped the batch, and reported a missing feature** rather
than a porting gap — which is what an example that cannot be written is for. Its subject is the three levels a theme
overlays at — the host's own look, a `theme` group on a container, a widget's
`color` — and the page has the last two and no door to the first. The host-wide
theme is a **launch flag** (`--theme file.toml`) and a **wasm export**
(`GuiBridge.theme(json)`) with **no protocol verb**, which is exactly the shape
the typeface had before `/gui_font`: a property of the host that every client
should be able to hand over at run time. The fix was that verb, and it landed the same day
(`crates/clausters-gui/PLAN.md`, Found by use): `/gui_theme <json>` and — since `metrics`
sat beside it in exactly the same shape — `/gui_metrics <json>`, with both wasm
exports removed and `GuiHost.theme(table)`/`.metrics(table)` in both clients.
`panels/style` is written now, on both sides, and the folder is complete.

**The track is in.** `src/form/` (the arrangement), `gui/transport.ts` (the
playhead and its four buttons) and `gui/editor.ts` (the multitrack editor) are
all ported, with `defs/patch.ts` under the last of them — level 1 of the
patcher, `GraphPatch`, which is what a logical aggregate draws through.
`clausters_core_patch_compile` reached wasm with it, closing the one **gap**
`docs/bindings.md` still declared.

Two idioms are the page's and are written down here rather than in a diff: the
editor **subscribes** where the Python one is polled (`open` listens, `detach`
stops), and `Document`/`Log` grew synchronous constructors beside their
awaiting `open`, because an edit answers the host in the same turn and an
`await` in the middle of that is a window for a second gesture.

**`DefPatch` — level 2 of the patcher — landed on 2026-08-22**, with the window
that opens it: a def's internal UGen graph as boxes, `PatchWindow`, and
`plotDef()` on `SynthDef`, `FaustDef` and `GraphDef` (level 1 had the model and
no opener). `tests/patch-parity.test.ts` freezes what the *Python* models decode
five defs into — the boxes, the cords and the widget schema — and asserts this
client reads the same, and `examples/editors/patch2.html` is `patch2.py`'s page.

Two things it turned up, neither a decision:

- **The inlet labels come from each client's own builder signatures**, which is
  the one place the two must read their own source: Python uses `inspect`, this
  one `Function.prototype.toString()` (the parity suite's own trick, now in the
  package as `ugenInputNames`). Same fact, each language's way to it. Where the
  two deliberately spell a parameter differently — the resonant filters' `rq`
  against `res` — the caption differs with it, and the parity test declares that
  table rather than hiding it.
- **`PlotWindow` was missing `onClosed`**, which the Python one has and the
  patch example needs; it is there now on both window handles.
- **The ambient verbs needed a `Session` to have run first**, and said so
  nowhere: `plot`, `scope` and now `plotDef` resolve a host of their own, and a
  `GuiHost`'s id allocators are core registries — so on a page that had opened
  nothing else, the first call died inside `new Registry` on a wasm module
  nobody had loaded. In Python the same call needs nothing, which is what makes
  this a divergence rather than a platform's price: `resolveHost` awaits
  `loadOsc()` itself now, and the verbs resolve what they need on every page.

The parity suite is the point of the whole thing:
`tests/editor-parity.test.ts` freezes the tree the *Python* editor draws for one
composition per branch of the mapping rule and asserts this one draws the same,
and it earned its keep on the first run — it found a curve drawn with a shape it
did not have (the Python client resolved an already-resolved break-point quad a
second time; fixed there, recorded in that plan's "Found by use").

**The first leg of that track was `src/form/` — the arrangement itself.**
The four modules sit at their siblings' paths (`element`, `aggregate`,
`render`, `document`), and what holds them to the Python client is not the
source but what leaves the layer: `tests/gen-form-vectors.py` builds five
compositions with the reference surface and freezes both the **document** each
is written as and the **flattened timeline** it renders to, and
`form-parity.test.ts` rebuilds the same five here and asserts the same two
results. What is still absent from this leg, and is the rest of the track: the
multitrack `Editor`, its transport, and `gui/notation` (whose own blocker is
below).

Four differences the port has, each an idiom and none a surface:

- **The node id is stamped in a `WeakMap`, not as an attribute.** Python sets
  `_doc_id` on the object; a `Track`'s items are `Event`s the sequencing layer
  owns, and this bridge has no business growing a field on one, so the
  association lives beside them and is read through `docIdOf`/`setDocId`.
- **`renderLogical` is async**, because sending a def is a round trip and a
  page has one thread to wait on. `render` over a logical aggregate therefore
  answers with a promise of the instance group where the Python one answers
  with the group.
- **`element.render()` reaches the dispatch through a registry.** The two
  modules name each other (rendering knows every element kind; every element
  renders itself), which Python spells as a function-level import and a page
  cannot: a static cycle whose far end declares `class Aggregate extends
  Element` fails at *load*. `render.ts` registers itself as it loads.
- **An event's two renamed keys are written the file's way.** `addAction`/
  `hasGate` here are `add_action`/`has_gate` in the document, as on the wire
  and in the Python client, so one composition reads the same in both clients;
  every other key is a def's control name and crosses untouched.

**The engraver's blocker moved**: verovio 6.3.0 is released and on npm as an
Emscripten build, so "libverovio is not built for wasm" has stopped being true.
What that changes for the port — including the part of it that is *not* a
packaging question — is written with the rest of the notation shape below.

### ✅ W17 - Publishing: the npm registry and a third Read the Docs project

*Deferred out of W5*, which built the package and the book and left them on the
machine. The distribution step, deliberately separate: the artifacts are held
publishable by a checker long before anyone runs `npm publish`.

- **The package**: `npm publish` for `clausters`, on the repository's own SemVer (package, crate and wheel are one release), through the gate `prepublishOnly` runs. The procedure, including what has to be built first, is `clients/web/BUILD.md`, "Publishing".
- **The book**: a third Read the Docs project pointing at `clients/web/.readthedocs.yaml` (the file exists and drives the whole build: TypeDoc, then mdBook).
- **The inbound links**: the other books and READMEs do not link the web book, because the URL does not resolve yet. Once it does, the badge/link rows (root `README.md`, `clients/python/README.md`, `crates/clausters-gui/README.md`) and the Python book's introduction gain it — the cross-linking the three books otherwise already do.
- The npm publication also decides what W5 could leave open: whether the wasm bundles ship inside the tarball (they do today, ~2 MB) or are fetched, and how a consumer's bundler is expected to treat the worklet module.

**Acceptance:** `npm install clausters` in an empty project yields a working client (the getting-started page's example runs against it unchanged), the web book is live and cross-linked in both directions, and the release's three version numbers agree.

**What shipped.** The publication is **automated rather than manual**:
`release.yml` grew a `publish-npm` job beside the PyPI one, so the
`v*` tag that cuts the wheel cuts the package too — one tag, one version,
which is the only way the "package, crate and wheel are one release" rule can
hold by construction rather than by memory. CI never builds `clients/web`, so
the job carries the whole recipe itself (the wasm32 target, the
lockfile-pinned `wasm-bindgen` CLI taken as a prebuilt binary, `build.sh`, the
package checker, then a publish with provenance). The two open questions W5
left are settled and recorded in `BUILD.md`: the wasm bundles **ship inside
the tarball** (an install has to work offline, with no CDN), and the worklet
is reached as `new URL("./worklet.js", import.meta.url)` — the form a bundler
copies as an asset — with `workletUrl` as the escape hatch for one that does
not.

**Three things only a clean checkout could find**, each fixed where it broke
rather than worked around in the workflow — a release runner and a docs
builder are the first machines that are not somebody's working copy:
`crates/clausters-gui/Cargo.lock` was ignored while `build.sh` reads it (the
`wasm-bindgen` pin is an agreement between two lockfiles, so one resolved
fresh per machine is not a pin); the Read the Docs build installed no
dependencies for the package whose tsconfig asks for the `node` type library;
and TypeDoc could not resolve the wasm boundary, whose three declaration files
are now versioned rather than putting a Rust toolchain on Read the Docs to
recompile wgpu per doc build. Publishing is one-way, so the workflow gained
two gates on the way: PyPI publishes only if npm did, and the release page
waits for both — a half-published release is the one failure that cannot be
retried.

**Verified:** `clausters@0.4.1` installed from the registry into an empty
project boots the engine in headless Chrome and plays a note (peak 0.100
read off an analyser, the node freed afterwards); the wheel is on PyPI at the
same version; the book is live, with the API pages generated on Read the Docs
itself; the doc build was reproduced from `git archive` before the push, on a
tree with no `node_modules` and no Rust.

### ✅ W18 - The `Session` facade *(done 2026-08-03)*

*Deferred out of W5*, whose layout sketched a `session.ts` into the slot while
the milestone itself was docs, examples and packaging. It is an API layer, and
it leans on verbs this client does not have yet.

- `session.ts`: the browser counterpart of `clausters.Session` — one handle bundling a `Server`, a `TempoClock` and its timebase, so a page stops wiring the three by hand. On this page the singletons already give the *shared* half (one engine, one host, one namespace); what a `Session` adds is the ergonomics and the ability to hold more than one at a time (a page against the in-page engine beside one against a remote `--ws` server).
- The Python client's ambient verbs are the reason not to do it early: `play` is here already as `Event.play`/`Pattern.play`, but `plot` wants the script-side data paths (**W10**) and `render` an offline drive (**W13**). A facade shipped before them would name verbs it cannot keep.

- The **default session** comes with it, and with it the ambient clock. `Routine.play()` here (`src/base/stream.ts`) resolves only the routine currently being resumed and throws outside one, while the Python client resolves *running routine -> active session -> default session's clock, created and started on first use*, so `Routine(f).play()` needs no session, no clock and no server. Port the whole ladder, not the last rung: the default session is what the other two rungs resolve against, and it is also where a default `Server` would be adopted first-wins (`Server.boot()`'s role there). Lazily, never at import — a page that only renders or only draws must not start a clock by loading the module.

- **`Synth.new` / `Group.new` become the constructor here too, and this is the milestone that can do it.** The Python client made the move already: `new` was an sclang transliteration — that language has no distinguished initializer, so every constructor is a class method called `new` — and Python has `__init__`, so `Synth("blip", {"freq": 440}, target=group)` and `Group()` now create and send, with `Synth.from_id` / `Group.from_id` naming a node that already exists (a responder's id, a tree query) and sending nothing. The rule is general: **`new` is the constructor, and alternates get names** (`Group.graph`, `Bus.audio`, `Buffer.alloc`, `FaustDef.fromSource`). The port waits for this milestone because the two signatures only converge once there is an ambient session: today `Synth.new(server, defname, …)` takes the server as its first positional, which as a constructor would read `new Synth(server, "blip", …)` — the server first here, the def name first there. With a session resolving it, both become `Synth("blip", controls, {target, action, server})`. Do the two together; `Synth.fromId(id, defname, server)` and `Group.fromId(id, server)` come with it, and `nodeId()` already lets `target` be a node or an id, which Python has now copied.

**Acceptance:** the getting-started example rewritten through a `Session` is shorter and does the same thing; two sessions over different carriers coexist in one page, each with its own clock; a bare `Routine(f).play()` runs with nothing else set up; `new Synth("blip", …)` creates against the session's server, and `Synth.fromId` is the only way to wrap a reported id.

**What shipped.** The whole ambient layer, at the Python client's paths:
`base/environment.ts` (`RandomContext` + `Environment`), `base/main.ts`
(`Main`, `main`/`defaultSession`, `resolveServer`/`resolveClock`/
`getDefaultClock`), `session.ts`, `play.ts` and `defs/wire.ts` — the five
modules W21 listed as this milestone's. Four things are worth carrying
forward:

- **The page has one thread, so the registry is not thread-local.** Python
  keeps `current_tt` and `current_session` in a `threading.local`; the running
  routine already lived in `base/context.ts` (a module slot is exactly as
  sound when a wake runs to its next `yield` with nothing interleaving) and
  the active session is one more slot beside it. `Session.use(body)` is the
  port of `with session:` and is **synchronous by design** — an `await` inside
  would let another task run while this session is ambient, and there is no
  way to scope that on one thread.
- **The factories were named for the carriers, and are not any more.**
  They were `Session.page()` and `Session.connect(url)`, matching
  `GuiHost.page()`/`GuiHost.connect()` and the `Server` carriers this package
  had, rather than `embed`/`live(host, port)` — "whose parameters (a host, a
  port, a process to boot) a page has none of". `nrt`/`render` and
  `join_transport` waited on **W13** and **W12**, and are in.

  **Reversed on 2026-08-25**: they are `Session.embed()` and `Session.live(url)`.
  Half the reasoning was the match with `GuiHost.page()`/`connect()`, and those
  are gone — the same divergence one layer up, made `boot`/`attach` the same
  day. The other half confused the constructor with the verb: `live` takes an
  address, which a page has, and only the *boot* inside it is impossible here.
  What the two names mean is what a tab has both of — a server **inside this
  program** (the wasm engine in the worklet, sharing memory, which is what
  `embed` names there too) and one **running as its own process**, reached over
  a socket. So `embed` boots and `live` attaches, and the one missing half —
  `live` starting a server when none answers — is named in its doc comment
  rather than left to be found.
- **`adoptDefault()` lends the server and not the clock.** In Python the
  default server is adopted by a free-standing `Server.boot()`; a page has no
  process to boot, so the verb is the session's. It stops at the server on
  purpose: the default session's clock is created *and started* by the first
  ambient play, so lending a stopped one would hand `play()` a clock nothing
  ever starts. A named session's clock is reached through `session.play` or
  inside `session.use`.
- **`new` became the constructor**, as the plan called for: `new Synth("blip",
  controls, { target, action, server })`, `new Group({ name, … })`,
  `Group.graph(defname, ports, …)`, with `Synth.fromId`/`Group.fromId` the
  door for an id something else reported. The server moved into the options
  bag on every resource constructor (`Bus.audio`, `Buffer.alloc`/`read`/
  `load`, `def.send`) and resolves ambiently when absent — 93 call sites
  across the package, the tests and the examples moved with it.

Two smaller things the milestone needed and grew: `ClaustersServer.close()`
(the engine sibling of W20's `GuiBridge.close()`, so a session that opened its
own engine releases the `AudioContext` with it) and `pageGuiConnection(host)` /
`GuiHost.page(host)` taking an instance, so `session.gui()` can wire a GUI leg
to *this session's* engine rather than the page's.

**Verified:** `./build.sh && ./test.sh` — 176 `node --test` cases (9 new in
`tests/session.test.ts`: the resolution ladder, `use` scoping and unwinding,
`fromId` sending nothing, the default clock created and started by a bare
`Routine.play()`, two independent random contexts, the `play` dispatch) and
ten headless-Chrome acceptances, the new one being `tests/session.html`: two
sessions on two engines, an ambient note audible on the default session's
analyser (0.200) and silent on the other's (0.000), the same call inside
`b.use(…)` the other way round, a bare `play()` driving the default session's
clock, and every kind `play` dispatches asserted audible. Example:
`examples/basics/verbs.html`, the port of the Python client's `verbs.py` — a session
opened, then every playable kind visited in turn.

Not in scope, and each now owned: the `plot`/`scope` visual verbs and the
`set_ambient_host` registry that serves them (**W23**, opened by this
milestone), a bare **signal expression** as a playable (it needs the
ephemeral-def wrapper, **W13**'s `asdef`), an `Automation` (**W11**), and the
two chaining verbs the Python `Session` has and this one does not —
`joinTransport` (**W12**) and `nrt`/`render` (**W13**).

### W19 - The notebook front end - moved to the `jupyter` branch

Shipped 2026-08-03 and taken off `main` on 2026-08-05, with the
`clausters-jupyter` package it belonged to. `src/notebook/` was never a
directory beside this package: it was built by a dedicated esbuild step,
asserted into the npm tarball, exercised by its own test page, and fronted by a
re-export entry that constrained what the rest of `src/` could be renamed to —
so every consumer of this package shipped a notebook front end. The audit and
the plan for bringing it back are in `clients/jupyter/ISOLATION.md` on that
branch.

Three seams here left with it, each having had exactly one caller:
`newGuiHost`'s `engine: null` (which is what widened `ClaustersGui.engine` to
`| null`), its `wasm` option, `setTickWorkerUrl` and `ClaustersServer.onQuit`.
What stayed, on its own merits: `newGuiHost`/`newPools` themselves, `IdShare`,
per-instance hosts, and `ClaustersGui.close`/`detach`.

### ✅ W20 - Host and engine instances: the page is not the unit *(done 2026-08-03)*

A page held one GUI host because winit's one `EventLoop` was mistaken for one
host — a second `start()` was `RecreationAttempt`, a panic inside the wasm
rather than an error a caller could catch. The loop drives any number of
windows, which is already how one host serves a document's canvases, so the
instances share the loop and nothing else.

- `web.rs`: `WebApp` became the instance and a new `WebHosts` is the one `ApplicationHandler` winit takes, owning the set. Events carry a `HostId`; `window_event` finds the owner by asking who holds the `WindowId`, so no second index has to stay in step with every attach and detach. The loop is built once and memoized in the proxy the instances already shared; `start()` builds it on the first call and adds an instance on every later one.
- Instances share **nothing** else: each has its own `Host` (and therefore its own widget-id space), its own audio-server leg, canvases, buses, taps, tick and fetches. No id range is partitioned between them — which is the point, since the two allocating clients are separate processes with no channel to agree over. The GPU was already per canvas, so an instance adds no device.
- `GuiBridge.close()`, new: an instance that outlives its purpose otherwise keeps its WebSocket open, its `setInterval` running and its GPU surfaces alive. A page that holds its host until it unloads never needs it.
- The same rule on the audio side: `engine()` beside `server()`, and `pageConnection(target?)` to carry a client over one. Nothing there was ever page-global except the memo — `bootClausters` already built its own `AudioContext` and worklet per call.
- `guiHost()` in `page.ts` keeps its memo: its contract is *the page's host with the page's default canvas*, and a second one of those means nothing. Its instance counterpart is `newGuiHost()`, added once it was clear that leaving callers to the raw wasm binding was the gap, not the design — the notebook front end was reaching under the client to call `start()` itself, and so would anyone else. `newPools()` travels with it: page-global pools were right while the page held one client.

**Verified:** `tests/hosts.html` under the headless-Chrome harness — two hosts in one page both draw; widget `1003` holds `0.2` in one and `0.8` in the other at once; a gesture on one leaves the other's outbox empty and its widget unmoved; each bound knob reaches its own engine and not its sibling's (`220 → 984.7` while the other stays `220`); closing one leaves the other drawing, answering and driving its engine. Example: `examples/panels/two-hosts.html`.

### ✅ W28 - The generic editor: `edit(x)`, and `Editor` renamed to `FormEditor`

The port of the Python client's phased track of the same name
(`clients/python/PLAN.md`, "The generic editor: one editor per domain, and
`edit(x)`"), which is where the analysis, the map of what each view edits, the
decisions and the acceptance are read. **Nothing here is decided separately** —
same class names, same calls in the same order, `Editing` split the same way,
and the same answer to where the editing registry hangs (`C49` took it: on the
**data**, through `Editing.of` over a `WeakMap`, plus the `context` option — no
ambient holder, because a second way to answer one question is how two
histories over one curve happen) —
and the surface must not appear in one client before the other, which is the
whole of what this entry is here to prevent.

The four phases land here as they land there, in the same order — `C48`'s
session-file resolver first, since `edit(x)` over samples is only half a verb
until a reopened take is a buffer again — and `C50` in particular (`edit(x)` and
the three structure editors) closes with its TypeScript half in the **same
commit**, because that phase is where the new surface appears. `C49` carries the
**rename** (`Editor` becomes the generic class, the arrangement's becomes
`FormEditor`) and the same four collaborators — `View`, `Domain`, `Echo` and the
editing context — under the same names, in the same new `gui/editing/`
subpackage; it is not an internal split this client may spell differently, since
a class name and a module path are both surface. `C48` and `C51` move with
their Python halves, books included.

**`C49` landed 2026-09-02**, here in the same commit: `src/gui/editing/` with
`context.ts`, `domain.ts`, `echo.ts`, `editor.ts`, `formeditor.ts`, `view.ts` and
`index.ts`; `Editor` is the generic class and `FormEditor extends Editor`;
`Editing`/`FormEditing` split the same way. Two spellings are this client's own
and both are `idiom` rather than divergence: `Editor.open` is **async** (the
ambient host may have to boot, which `View.open` already had), and the
collaborators are re-exported as the `gui.editing` **namespace** rather than
flattened into `gui`, because `View` would collide with the guidef `View` the
module already exports — the Python client reaches them at the same path
(`clausters.gui.editing`), so the module tree is still one tree.

**`C50` landed 2026-09-02**, here in the same commit and case for case:
`gui.edit` over a `Buffer`, an `Automation` and a `Timeline`, the three domains
and views beside it in `src/gui/editing/`, `domainEdit` bound in `document.ts`,
`tests/gui-edit.test.ts` mirroring `test_gui_edit.py`, and three example pages
mirroring the three scripts. `"osc"` still reaches no branch, in both clients
alike. The one spelling of this client's own, `idiom` and written in both books:
a page's buffer calls are asynchronous, so a stroke's write is **queued in
order** rather than awaited — two strokes over one span that raced would leave
the buffer holding the first.

**`C51` landed 2026-09-02**, here in the same commit and case for case:
`openPianoroll` and `openSignal` compose a `NotesEditor` and a `SamplesEditor`
joined to the piece's editing context (`FormEditor.composed`), `drawPianoroll`,
`drawSignal` and the `mode` field are gone, a history step is handed round the
context (`Editor.projectLegs`/`reflectStep`), `MEASURES`/`measures` moved to
`samples.ts` with the measure stack as the `SamplesView`'s, and
`examples/editors/composed.html` mirrors `composed.py`. Two spellings are this
client's own and both are `idiom`: the composed editors are fed from the
`FormEditor`'s **one** `onMessage` subscription (a page has no poll loop to
share, so a second subscription would hand each of them every message twice),
and `Editing.views()` was added as the public accessor the Python context
already had, since the walk now asks the context who else holds a structure.

The gaps this client carries are identical, which at least makes them shared
holes rather than divergences: `"osc"` reaches no branch of `Editor.route`
(a composed roll now **draws** the lane, in both clients — moving a marker by
hand is still nobody's).
The other two closed with `C50` on 2026-09-02 — the inversion is the crate's
now (`domainEdit`), and `"sample"` and `"draw"` route through `SamplesDomain` in
both clients. `mute`/`solo`/`level`/`height` **closed with `C48`**
(2026-09-02), in this client in the same commit: `Element` carries the mixing,
`sessionResolver`/`sourcesOf`/`take` are here under those names, `flatten` takes
a fifth `mixed` argument (the positional shape this client's `flatten` already
had), and `Editor` draws the header from the composition and routes the three
tags through the log — `"height"` is answered as the screen state it is. The one
`idiom` (in `docs/bindings.md`'s sense of the word), written in both books'
composition chapters rather than left to be re-derived: reading a file is
asynchronous here, so the takes are read **while the resolver is built** —
`sessionResolver` is `await`ed and the resolver it returns is the same
synchronous function as the Python one, so the two programs make the same calls
in the same order. The parity vectors
grew a `a_mixed_piece` case and a `sources` section
(`gen-form-vectors.py`/`form-parity.test.ts`), so a mixing rule that drifts into
one client fails a test rather than reaching a piece.

**What is genuinely this client's**, and it is the one thing the port decides on
its own: `open` subscribes here where a script feeds one poll loop, so a
composed view over several editable structures **wires itself** rather than
being pumped. That is `idiom` in `docs/bindings.md`'s sense and is written there
rather than being allowed to become a second shape.


### ✅ W29 - `edit(x)` opens, and the `AppClock` the page already half has *(done 2026-09-04)*

The port of `clients/python/PLAN.md`'s `C52`/`C53`, where the analysis, the
three measurements and the decisions are read. **Nothing here is decided
separately.**

The unusual half is that this client is the **reference** for once. `gui/host.ts`
already states the shape the Python client is being brought to - *"Nothing
pumps... the browser pushes"* - and routes `/gui_event`/`/gui_closed` to the
handles as they arrive, which is why no example here drains anything. So the
phase contract `C52` writes down is read off this client rather than invented
there, and what the page owes back is only the surface:

- **`edit(x)` opens** on the ambient host and returns the `Editor` of the
  structure's kind, instead of an editor a caller must `open`. Same rule
  `plot`, `scope` and `View.open` follow here already.
- **`Editor` gains the handle surface**: `id`, `closed`, `close()`,
  `onClosed()`. No per-kind window class in either client.
- **`AppClock`** - the same class with the same calls, over the page's own loop
  (`setTimeout`, and `requestAnimationFrame` where a redraw is what is being
  paced) instead of a thread and a wait. `defer` exists here too and is not a
  no-op: it is what puts a callback after the current task rather than inside
  it. The **`EventLoop`** of the Python side has no counterpart and needs none -
  the page is one - which is `idiom` in `docs/bindings.md`'s sense and is
  written there.
- **`Timeline.replace`** - the verb `C52` added for the loop's sake (one step
  instead of a clear and a rebuild) and this client took in the same shape:
  nothing here can observe a half-rebuilt timeline, since a page has one thread,
  but the two surfaces are one surface and the verb is where an edit's
  projection belongs in both. **Landed 2026-09-04 with the curve-axis fix**,
  ahead of the rest of `W29`.
- **`wait` on everything that opens a window**, and this is where the two
  clients genuinely differ in *shape* rather than in capability. Python grew
  `GuiHost.wait` / `WindowHandle.wait` / `Editor.wait` / `FormEditor.wait` /
  `PlotWindow.wait` / `PatchWindow.wait` / `ScopeWindow.wait` (plus a `closed`
  beside each) because a **script** must not exit while a window is on screen. A
  page never exits, so a blocking wait is meaningless and must not be
  transliterated; what the page owes is the *other* half — `closed`, and a
  promise-shaped `closed()`/`onClosed` so a caller can sequence on the close.
  That is `idiom` in `docs/bindings.md`'s sense and is written there when the
  port lands. `closed` itself is plain surface and is owed as-is.
- **The transport ticks itself.** `Transport.update` stopped being "call it once
  per pass of the script's loop" and is scheduled on the host's `AppClock` while
  a pass is sounding. Same change here, on the page's own loop — it is the same
  reason (a view's cursor parking at the end of the piece is not the caller's
  errand), and until it lands the two clients disagree about who ticks.
- **`clausters-core::tempoclock::Scheduler`** is the timer queue on both sides,
  bound here through wasm as `TempoClock` already binds it, keyed in seconds.
  It is the only part of this that is shared code rather than a shared contract.

The two problems the Python prototype measured - a reader seeing a half-rebuilt
timeline, and a reply stolen from `query` - **do not exist here**: one thread,
and a subscription that already separates a reply from an event. Recording that
is the point: they are the language's, not the design's, so the port must not
grow a lock or a reply slot to look like the other client.

One more thing the Python side settled and this client should be read against:
**opening a window is what starts the loop** there, for every window and not
only for an editor. That is the page's behaviour already and always was, which
is the point - the asymmetry is gone, and a plain panel now delivers its
callbacks the same way in both.

*Acceptance:* the same program in both languages, verb by verb - build a curve,
`edit` it, read it back after drawing, close the window - with no loop written
in either, and both example directories showing it.

**Done**, and the reading of the two examples side by side is what the milestone
was for: it found that a plain `Editor` here **was never fed at all**. Only
`FormEditor.open` subscribed, so `edit-curve.html`, `edit-notes.html` and
`edit-samples.html` opened windows whose gestures reached nothing and whose
read-back answered the curve as the page had built it. `Editor.open` now listens,
as the reference client's always did. That is the kind of thing only a verb-by-
verb read finds, and it is why the rule says to do one.

What landed, beyond the list above:

- **`Editor` is a handle**: `id`, `closed`, `close()`, `onClosed()`, `wait()`,
  and `open` is idempotent (one editor, one window). The protected `closed()`
  hook it collided with is `onWindowGone()` now, and the base class does the
  unsubscribing `FormEditor` used to do alone.
- **`closed` and `wait` on everything that opens a window** —
  `WindowHandle`, `PlotWindow`, `PatchWindow`, `ScopeWindow` (which also grew
  the `onClosed` it was missing), `Editor`, `FormEditor` (over its composed
  views). `GuiHost.wait()` is every window of the host, and `waitWhile` is the
  shared body: it is woken by a close, never a poll.
- **The subscribers are handed a message before the widget handles.** The
  reference client's order, and this client had it the other way round: a
  script's `onEvent` on an edited widget saw the structure as it was a moment
  *before* the gesture it was being told about.
- **One `resume`, as in the reference client.** `TempoClock`'s private `wake`
  and the app clock's driving were two copies of the same eight lines; they are
  `stream.resume` now. Writing it once surfaced a hole **both** clients had: the
  app clock was remembered in a routine's `clock`, which everything else reads
  for a beat, a tempo or a session. It is `appClock` now, apart from the musical
  one, and `pause` reaches whichever is holding the routine — fixed on both
  sides in the same commit.
- **The examples lost their ticks, and their stopwatches**:
  `setInterval(() => transport.update())` in five pages, and every page that
  did *timed* work by hand. `multitrack.html`'s counter and
  `two-windows.html`'s history read-out are `appClock().sched` returning a
  number now; `text.html` and `style.html` schedule their timed changes on the
  clock instead of a `setTimeout` per change; `linked.html`'s second-and-a-half
  pause is a `sched` rather than a promise helper of its own. Read against
  their scripts, those five were the same material by different calls — which
  is the divergence the rule names, not a port — and the four beyond the
  transport were found by reading the two directories side by side after the
  milestone's own list was done.

### ✅ W30 - The editing seam comes across, and the two clients are read against each other *(done 2026-09-09)*

The last structural divergence of the `application-scope` branch, and the one
the standing rule is written about: **a class that exists in one client and not
in the other**. It is a milestone rather than a parity-gap entry because it now
has an acceptance and an order, and a pending item with both is a milestone
whatever list it started in.

**What is missing: an application, and a widget id that names what it draws.**
Both were grown by the Python client on the `application-scope` branch, and the
shape the port must follow is fixed already so the two do not re-derive it
differently.

**The application** (`clausters.gui.editing.Application`) owns what is true of
a *window set* rather than of one structure: the host and its adoption rule,
the widget-id space, the `Echo`, the socket drain and the walk of the undo
order. `Editor` keeps the structure, the `Domain`, the `View` and the unit
bridge, and reads the rest through its application; an editor handed none
makes one of its own, so nothing a script writes changes. Several editors can
then share one host, one id space, one drain and one order — the shape a
bundle of subviews over unrelated structures needs.

**The named widget id** is the core's (`WidgetIds`, bound here already as
`clausters_core_web`'s `WidgetIds` and used by `GuiIdAllocator`). What is
*not* ported is the door a view takes: `View.widget(editor, role, showing,
key)`, which asks the application for the id that draws
`(structure identity, role, key)` and gives back the same number on every
redraw, plus the bracket `Editor.draw` puts around a draw (`reset_ids` before,
`retire_ids` after) that releases only what the picture genuinely stopped
drawing. The three built-in views name their widget `"curve"`, `"waveform"`
and `"roll"` respectively, and those spellings are part of the name: two
clients drawing one structure must ask for the same id.

**The publish, which is now much smaller than it was** *(rewritten
2026-09-07)*. `Application.publish(widget, tree, window=…)` sends a
`/gui_def` of the widget it names and nothing else: the host **reconciles**
the tree it is handed against the tree it draws, so a def says what to look
like rather than what to destroy, and deciding how much of the window a
redraw costs is the host's. There is no difference to compute and no record
of what the host is drawing to keep — `clausters_core::guidiff` and its two
bindings are **gone** (core ABI v42), because a difference is only correct
against a copy of the host's picture and no client can hold one.

So what the port owes is a `publish` that forwards to `define` or
`redefine`, and the granularity that goes with it: publish the widget the
edit named, not the window, because the window is megabytes a second of JSON
at drag rates on a large piece. It also owes `GuiHost.redefine` itself, which
is the door for a part and which this client does not have — see the AP track's "Found by use" in
`crates/clausters-gui/PLAN.md`.

It is a **recorded** divergence rather than an accidental one, and it is now
a much cheaper one to close.

**And then the two clients are read against each other, verb by verb.** Not as a
courtesy at the end but as the milestone's second half, because the branch that
produced this gap produced it *invisibly*: the class went missing on 2026-09-06
and nothing failed, no test went red, and it surfaced a day later only because
somebody was writing a wire word and needed the door to send it through. A gap
that costs nothing to have is a gap nothing will find.

What that reading covers, and it is the standing rule's own list:

- **`gui/editing/` module for module** — `context`, `domain`, `echo`, `edit`,
  `editor`, `events`, `points`, `samples`, `view`, and the `application` this
  milestone adds. Measured on 2026-09-06 the surfaces differed by `Application`,
  `ATTR`, `BASE_ID` and `watch` in Python's favour, with `contexts` (behind
  `Editing.of`) and `resolveEditorHost` running the other way as idiom. Every
  difference left after the port is either `idiom` in `docs/bindings.md`'s sense
  or a gap with an entry.
- **`GuiHost` verb for verb** — this is where `redefine` was found missing, and
  finding one that way says nothing about the next one.
- **The examples in pairs.** `clients/python/examples/` against
  `clients/web/examples/`, the same material by the same calls in the same
  order — which is the reading that found four divergences the last time it was
  done and would have found this one.

**Order: after the milestones that are still moving what is being ported.**
Porting a seam that is about to change means porting it twice, which is the
argument `AP0` made when it wrote the seam in Python only, and it held: the
difference this client bound and never called was deleted on 2026-09-07 before
the port could copy it. So this waits on

- **`crates/clausters-gui/PLAN.md`'s AP track** — `AP5`'s remainder, `AP7` and `AP8`. `AP5` is what
  decides what an application still owns; `AP8` is the pass over the packages,
  and a parity reading before the docs and the bindings tables are settled is a
  reading against a moving target.
- **`crates/clausters-document/PLAN.md`'s `O24`** — the three applications. They
  are the first real consumers of this seam, and `AP7` already defers to them;
  an abstraction ported before its consumers exist is ported against a guess.
- **`crates/clausters-gui/PLAN.md`'s open tracks**, where they touch the wire this seam
  speaks.

**Acceptance:** `clients/web/src/gui/editing/application.ts` exists and holds
what the Python one holds; `GuiHost.redefine` exists and does the bookkeeping a
part needs (the names under the old subtree go, the new ones merge into what the
window already had, the handle a script holds stays the one it holds); a page
publishes the widget its edit named through it; the two `gui/editing/` surfaces
and the two `GuiHost` surfaces differ only where `docs/bindings.md` says
`idiom`; the example pairs have been read side by side and whatever that reading
turned up is fixed or written down.

**What landed, 2026-09-09.** `Application` holds what a window set owns — the
host and its resolution, the widget-id space with both its doors, the `Echo`,
the publish and the walk of the undo order — and an `Editor` reads the rest
through it, making one of its own when it is handed none. The named id came with
it: `View.widget(editor, role, showing, key)`, `Editor.namedId`, and the bracket
`Editor.draw` puts around a draw, so a widget still in the picture keeps its
number and only one that is genuinely gone releases it. The three built-in views
name theirs `"curve"`, `"waveform"` and `"roll"`, which are the Python client's
spellings because two clients drawing one structure must ask for the same id.
`GuiHost.redefine` is the door for a part, with the bookkeeping the acceptance
names.

**Three things the branch had grown since this milestone was written came across
with it**, because a port of a seam that has moved is a port of the old seam:
`Domain.payloads` and `Editor.editAll` (a report that means several edits lands
as **one** entry), the whole `MultitrackEditor`/`MultitrackDomain`/
`MultitrackView`/`Sources` module with `multitrackPicture`/`multitrackRead`
wrapped beside the model, and `edit()` opening a piece.

**What the reading turned up, which is why it is the milestone's second half.**

- **A defect, in the *Python* client, found from the TypeScript side.**
  `MultitrackView.build` handed the flat `lanes`/`clips` props to the
  `multitrack` **builder**, whose own arguments are the tuples a script types —
  so the tree it published had one row per number: six lanes named `10`, `one`,
  `96.0`, `False`, `False`, `1.0`. Every test read `view.props` and none read
  the tree that is actually published, which is exactly the shape of gap this
  reading exists to find. Both clients now build the node from the props, since
  the flat form is what `props` has to answer in anyway (a correction rides as a
  `/gui_set`), and both have the regression test.
- **A gap with an entry**: the `clausters.log` **area system** is Python-only,
  and `editing.watch` is one door of it. It is not an editing gap and it is
  written up under "Parity gaps carried from the Python client" below.
- **Idiom, recorded rather than closed**: `contexts` (the page's exposure of what
  the Python client stashes on the structure under `ATTR`), `resolveEditorHost`,
  `quads`/`quintuples` (the tuple helpers the Python client keeps private in
  `guidef`), and — one family rather than twelve rows — `GuiHost`'s socket loop
  (`poll`, `pump`, `read`, `fileno`, `loop`, `looping`, `start`, `listen`,
  `deliver`, `dispatch`, `subscribe`, `unsubscribe`) against the page's
  `onMessage`: a Python client owns a socket and must drain it, a page has an
  event loop.
- **The example pairs** were read verb by verb: the eight that exist in both
  (`bpf`, `edit-curve`, `edit-notes`, `edit-samples`, `patch1`, `patch2`,
  `pianoroll`, `pianoroll-midi`) make the same calls in the same order and none
  touches what moved here. Two are unpaired and neither is this milestone's:
  `multitrack_audio.py` has no page (`G34` owns writing one) and `session.py`
  launches a standalone host, which a page has no counterpart for. *(The first
  of those closed on 2026-09-10: the example is `edit_multitrack.py` /
  `edit-multitrack.html`, one program in two languages.)*


### ✅ W31 - The timeline plays what is under the cursor (port of `C54`) *(closed 2026-10-03)*

The port half of `C54` (`clients/python/PLAN.md`, "A timeline plays what is
under the cursor, and an edit reaches the pass that is running"), which carries
the problem, the shape and the acceptance -- read it there, and do not re-derive
it here.

**`C54`'s first question is answered, and it shrank this milestone**
*(2026-09-08)*. Neither branch it offered was taken: the multitrack editor plays
through the **server's transport** -- a region is a resident reader following
`TransportPos`, and the position is the engine's -- so the audio half needs no
player in any client, and `Timeline` is left exactly as it is for what it was
written for (a bounced pattern, an offline render, a followed transport), here as
there. `clients/web/src/seq/timeline.ts` therefore does not change on that
account.

What is left to port is the **events** half: a region of notes fires voices, so
it keeps a queue -- on `/sched_atTransport` -- and keeps needing a re-cue on a
**locate**, over what is live at that position. That is one structure serving one
case, and if it is written in Rust in `crates/clausters-document` (the standing
rule, and where the arrangement already lives) this milestone is a **binding**
rather than a port. The transport half needs no decision at all: it is OSC, and
`clients/web/src/defs/server/transport.ts` already has the builders.

`clients/web/src/seq/timeline.ts` is the Python module ported **verbatim**: the
same sorted `(beat, item)` list, the same `indexAt`, the same `feed` generator
walking an **index** and sleeping to each onset. So it has the same three faces
-- a queue that holds onsets and no extent, a position stored in terms of the
content, and no way for an edit to reach a running pass -- and one rule in two
spellings is what the standing rule asks for. It lands **in the same commit** as
`C54`: the two files are read against each other, call by call, before either is
believed.

**Acceptance:** the same by-ear pass over `examples/editors/multitrack.html`
that `C54` asks of the Python example -- a clip dragged onto the line enters
from the frame the line is at, one dragged away goes quiet as the hand lifts it
-- plus the same three unit tests, and `./build.sh && ./test.sh` green.

**Where it stands, 2026-09-27:** the port landed with `C54`'s `Timeline` half,
in the same commit and with the same eleven tests; what both still wait on is
written in `C54` ("Where it stands"). The transport half -- an edit heard on a
server transport, and a re-cue that keeps the releases of what is sounding --
landed in both on the same day, with the same four tests.

**Closed 2026-10-03 with `C54`**, and its edit half taken out of
`src/seq/timeline.ts` in the same commit as the Python one: `C54` says what
went, what stayed and why no case was left for it.

## Parity gaps carried from the Python client

- ✅ **The editing seam: an application, and a widget id that names what it
  draws.** Grew acceptance and an order of its own on 2026-09-07 and became
  **`W30`** above, which is where its content lives; closed there 2026-09-09.
  Named here so a reader going through the parity gaps is not left thinking it
  is unrecorded.

- ✅ **MIDI is missing here entirely, not only MPE** *(found 2026-09-19, sizing
  the server's MPE milestone and looking for the web end of the wire)*. The
  Python client has a whole MIDI leg: `base/_midiinterface.py` (the RT/NRT seam
  for MIDI — a `MidiServer` a `Pbind` plays through, a `MidiScore` that writes a
  `.mid` or a MIDI 2.0 clip file offline, a virtual output port live), a
  `MidiReceiver` draining a virtual input port, and `responders.MidiFunc`
  demuxing the decoded messages. This client has **none of it** — not a
  destination, not a receiver, not a responder — and `clients/web/src` mentions
  MIDI only where `midicps` happens to be a builtin.

  So it is not a gap MPE opens; MPE only makes it visible, because the shared
  decoder the server's milestone puts in `clausters-midi` is the piece a page
  would bind too. Naming it here keeps the standing rule honest: a surface one
  client has and the other does not is a defect, and "the port has not reached
  it yet" is a reason for this entry, not for the silence.

  **The order is decided and it is not this milestone's**: the Python client is
  the reference and this one ports it, *after* MPE lands there — so the port
  crosses once, against a leg that already carries per-note expression, instead
  of porting MIDI 1.0's channel model and then porting it again. What the port
  will have to decide, and what makes this an entry rather than a translation:
  the browser has **Web MIDI** of its own, so a page's transport is that API and
  not a virtual ALSA port, and whether the shared decoder reaches it through the
  wasm core or the page decodes with what the browser hands it is the design
  question to answer first. The file writers (`.mid`, the clip file) have no such
  question — they are the same bytes from the same crate.

  **Closed 2026-10-07, and the premise was wrong the day it was written.** The
  MIDI leg had been here for three weeks: **W9** ported it name for name on
  2026-08-27 — `parseMidi`, `MidiScore`, `MidiNrtInterface`, `MidiRtInterface`,
  `MidiServer`, `MidiReceiver` in `src/base/midi.ts`, `MidiFunc` in
  `responders.ts` — over Web MIDI, with the file writers through the core's
  door. The search that found "none of it" did not look in `src/base`, and the
  gap row it left in `docs/bindings.md` repeated the claim. What the entry got
  right is only what it mentions in passing: MPE reached the Python
  `MidiServer` after that port, and the port did not follow.

  So what was actually missing was two things, and both are in now:

  - **The zone.** `MidiServer({ zone, upper, bendRange })` is Python's
    `MidiServer(zone=, upper=, bend_range=)`: the RPN first, each note on a
    member channel with its `bend`, `press` and `slide` ahead of its note-on.
    The design question the entry asked has the answer the file writers already
    gave — through the wasm core. `clausters-core-web` grew `mpeZoneMessages`,
    `mpeExpressionMessages` and `MpeAssigner` over `clausters-midi`, so the
    channel a note takes and the bytes around it are one rule reached two ways;
    the *decoder* is not bound, because reading an MPE stream is the server's
    and the host's work and neither client does it.
  - **`MidiServer.write(path)`.** W9 left it out because "a page has no
    filesystem", which stopped being a reason when a path in a page came to
    name its own storage. It writes through `base/files.ts` like every other
    file verb, awaited where Python's returns.

  Held by `tests/midi-vectors.json`, which gained two zones played by the
  Python client (lower and upper, a bend range of its own, the timbre stated
  and unstated) and is matched event for event by "a zone puts each note on the
  member the reference client puts it on"; by "a score is written at a path,
  as a file or as a clip" on the disk under node; and by `tests/midi.html`,
  which writes its score at a path of the page's storage and reads it back.

- ✅ **The logging area system is Python-only** *(found 2026-09-09, reading the
  two `gui/editing/` surfaces against each other for `W30`)*. `clausters.log`
  gives every area of the Python client a logger a script can arm by name —
  `CLAUSTERS_LOG=gui.editing`, or `watch()` from a script — and the editing path
  says what it did at five joints: an event routed, an entry recorded, a step of
  the pile, a publish, an acknowledgement. The web client has none of it: no
  area registry, no `watch`, and no equivalent of the five lines.

  It surfaced as `editing.watch` missing from one surface, and that is the wrong
  size to fix it at: a `watch` in `gui/editing` with nothing behind it would be a
  second logging mechanism rather than a port. What it needs first is the
  decision a page makes differently — the browser has a console with levels and
  a filter of its own, so whether the areas become `console` categories, a
  `debug`-style namespace, or a registry like the Python one's is a design
  question and not a translation.

  **Why it is worth an entry rather than a shrug:** the trace exists because an
  editing session fails in ways nothing else can see — a gesture becomes a
  payload, becomes an entry, comes back as a correction — and "it did the wrong
  thing after a few edits" is not a bug report anybody can act on. A page has
  exactly the same failure mode and no way to answer it.

- **`boot`/`attach`: ported as far as the browser has the concepts** (closed
  2026-08-05, recorded so a name-by-name diff of the two clients does not
  re-raise it). The audio server takes `--port` now, so a machine runs several
  servers, and the Python client grew the pair of verbs that reach one: `boot`
  (starts a process and owns it, refusing a port that already answers) and
  `attach` (verifies a server is there, reconciles the handle's allocators from
  `/server_query`, takes no ownership). Here: `freeAll` came across whole, and
  `attach` came across as **`Server.open`'s `verify`** — threaded through
  `SessionOptions`, so `Session.connect(url, { verify: true })` — because the
  reconciliation half already existed, `open` having always sized its allocators
  from the server's own answer, and what was missing was the refusal: a carrier
  open with nothing behind it warned and carried on. `boot` has **no counterpart
  and needs none** (a page has no process to spawn), and neither do the terminal
  verbs `clausters stop|panic|status`, a page not outliving its client.

- **The introspection records print as data, not as lines.** `Tree` here has a
  `toString()` that draws the tree, and the Python client now gives the same
  treatment to every other record: `NodeInfo`, `BufferInfo`, `DefInfo`,
  `ControlInfo`, `UgenInfo`, `UgenInput`, `NodeMap` and `ServerInfo` each print
  one readable line (`buffer 0: 1024 frames x 2 ch @ 48000 Hz`,
  `beep (synth): freq=440 kr`, `1001 beep  freq=440 amp<-c3`), and `Tree` draws
  a synth by printing its own `NodeInfo` so the two cannot disagree. Here the
  records are **interfaces, not classes**, so they cannot carry a method: the
  port is a set of free formatters in `defs/info.ts` — `formatNodeInfo(info)`
  and friends, or one `describe(record)` — with `Tree.lines` calling the node
  one, keeping the same single-source property. Do it when the def layer is
  next opened; the strings above are the reference output.

  ✅ **Done 2026-08-25**, as eight named formatters rather than one `describe`
  (an interface has no tag to dispatch on, so a single entry point would have
  had to guess a record's kind from its fields). `Tree.lines` calls the node
  one. What holds the *wording* together is not a shared core — there is none
  under a printed line — so it is frozen the way everything else across the two
  clients is: `gen-info-vectors.py` writes what the Python records print for 24
  cases and `info-parity.test.ts` asserts these produce the same text.

- **The four `guidef` helpers that look missing and are not** (checked
  2026-08-02, recorded so the next diff of the two modules does not re-raise
  them). A name-by-name comparison of `gui/guidef.py` against `gui/guidef.ts`
  reports `correlation`, `lissajous`, `peaks_cache_file` and `samples_to_file`
  as Python-only. The first two are **reachable here already**, through the
  wasm core rather than the GUI module (`correlation` and `lissajous` in
  `core/clausters_core_web.d.ts`) — the capability is present, only the door
  differs, and re-exporting them from `gui/guidef.ts` for symmetry is a taste
  question, not a port. The other two write a local file for the host to map
  (`waveform(path=…)`, `waveform(cache=…)`), which a page has no equivalent of
  and should not: the browser's bulk path is the blob/`ArrayBuffer` one, which
  W10 shipped. So: nothing to port, by design in both halves.

- **`gui/__init__.py`'s `set_ambient_host`/`ambient_host` have no counterpart
  here, and W18 did not change that.** They exist so the Python client's
  ambient visual verbs (`clausters.plot`, `clausters.scope`) can resolve a host
  without being told one, ahead of their boot-a-process fallback. This client
  has neither verb nor fallback, and W18 gave the GUI leg a better owner than a
  process-wide registry: `session.gui()`, which wires the host to *its*
  session's engine. So the registry ports with the visual verbs, which is
  **W23** — it carries `set_ambient_host` along with `scope.py` and as much of
  `plot.py` as runs without an offline drive.

- **The server abstractions are complete, checked symbol by symbol**
  (2026-08-03, over `Server`, `Node`/`Synth`/`Group`, `Bus`, `Buffer`,
  `SynthDef`, `FaustDef`, `GraphDef`). W22's port closed the last two names
  (`Buffer.readInto`/`Buffer.write`). What a fresh comparison still reports, and
  why each is not a gap: `Server.boot`, `Server.args` and `Server.shm` are
  process- and segment-shaped, so a page has no counterpart; `Server.render` is
  **W13**'s; `Server.sample_clock` is `sampleTimebase()` plus `defs/clocksync.ts`,
  the rename W21 recorded; and `plotDef()` on the three def classes waits on the
  patch model, which is **W24**'s. Everything else matches name for name, with
  the TypeScript-only additions being option bags and type aliases the language
  needs (`Placement`, `BufferLike`, `ServerSizing`).

- **The widget props are their own manifest, and it is `docs/gui-props.md`.**
  That table compares all three surfaces — the host, the Python builders, this
  client's option types — and `clients/python/tests/test_gui_props.py` fails on
  a difference it does not name. A prop added here or there is checked against
  it, so this plan does not carry a second list of them.

  **Closed 2026-09-12** (`e1372cb2`, "clausters.log, ported"): `base/log.ts`
  carries the area registry and `watch`, the environment list arms areas by
  name, and `gui/editing/trace.ts` is the `gui.editing` area.

- ✅ **Patterns compose by operators, and the library is sc3's** *(opened
  2026-10-10, ported with each milestone and closed with `C74` the same day; the arc is `clients/python/PLAN.md`, "Patterns: SuperCollider's
  operators and library", `C70`-`C74`)*. Neither client has it today, so it is
  ported milestone by milestone rather than after the arc. The shape this port
  follows: a pattern is a lowercase function written as `pattern(function*)`
  over one generic `Pattern` (`pseq([1, 2, 3]).add(60)`), the generator
  receiving the incoming event as `const inval = yield value`; `Pattern` and
  `Stream` extend `AbstractObject` through the same
  `unop`/`binop` hooks a graph uses, so composition is by method
  (`pseq([74, 60, 46]).add(2)`, `.linlin(...)`, `.blend(b, frac)`), each step
  calls the `base/builtins` function of that selector, and a list function
  (`normalize` and its table) refuses a pattern exactly as Python's does. The
  classes, their names and their argument order are Python's; sc3's
  `@pattern` decorator is `pattern(function*)` here. The modules are the same
  families, each class carries the same brief description and kind (value or
  event pattern) in TSDoc, and every pattern stays iterable through
  `[Symbol.iterator]` (`for (const x of pat)`), as Python's `for x in pat`.

### ✅ W21 - The module tree mirrors the Python client's *(done 2026-08-03)*

Not a milestone the plan foresaw, and it earns a number for the same reason
the server's R track does: what shipped between W1 and W20 was placed
correctly *within* a module, and two modules had grown past the point where
their Python siblings had already been split. The reference client leads, so
this is the port of a shape, not a new one — no symbol moved out of its public
path, no behaviour changed, and the whole point is that a reader who knows one
tree finds the other.

- **`defs/server.ts` becomes `defs/server/`** (the port of server R6): the 896
  lines that spanned the connection, the raw OSC, the requests, the
  configuration, the queries and the subscriptions become the handle itself in
  `index.ts`, with `options` (the sizes it is built against and the
  `ServerInfo` it reports), `queries` (`queryDefs`/`queryBuffers`/`queryUgens`/
  `queryInfo`/`queryTree`/`groupAt`/`dumpGraph`) and `streams`
  (`streamBuses`/`streamTaps`) beside it. **Mixins rather than collaborators**,
  exactly as in the Python package and for the same reason: `server.queryTree(…)`
  is the same call it was. TypeScript has no multiple inheritance, so the
  composition is the language's own mixin recipe — the mixin methods declare
  `this: Server` and their prototypes are copied onto `Server` — which is what
  keeps both the runtime path and the type.
- **The timeout is the handle's**, `server.timeout`, the second half of R6 that
  the plan already recorded as owed here: 26 copies of `timeout = 5.0`
  (plus the `10.0` and `30.0` in `Buffer`) became `timeout?: number`, and an
  absent one now resolves in the two places that consume it, `awaitReply` and
  `requestBatch`. `server.timeout = 30` is one assignment instead of an
  argument at every call site. One behaviour change rides along and is
  deliberate: `Server.open`'s sizing probe waited 2 s and now waits the
  handle's default (5 s, the Python client's), because one number naming one
  thing is worth more than the shorter wait on a server that is not answering
  — the probe already degrades to the compiled defaults, and it is awaited, not
  blocking.
- **`defs/ugens.ts` becomes `defs/ugens/`** (the port of server R8): 1811 lines
  that were one long list with the families marked by a comment become
  `graph` (the node, control and channel-list types, plus the fused
  arithmetic), `osc`, `filter` (filters, delays, smoothers), `pan`, `io`,
  `buf`, `trig`, `demand` and `env` — **the same names the Python package
  uses, with each callable in the module its Python sibling is in**, so the
  two catalogues diff family by family. Everything is re-exported from
  `index.ts`. The one helper crossing modules, `isList`, is exported
  `@internal` the way the Python package shares its underscored helpers.
  (**W6** completed the set with the tenth module, `spectral`, and widened that
  last point: `sources`, `channelBinop`/`channelUnop` and the two operator
  tables cross modules the same way now, each for the same reason its Python
  underscored sibling does.)
- **`defs/tap.ts` folds into `defs/server/options.ts`**, where the Python
  client keeps `DEFAULT_TAPS`: how many rings exist is the server's property,
  and a one-constant module was a file the Python tree does not have.
- **`defs/clocksync.ts` is extracted from `Server`.** The one placement gap a
  file-name comparison does not show, since it is about where methods sit: the
  sample-clock tracking — the anchor round trip, the warmup, the tracking
  interval, the model, the teardown — was inlined in `Server` where the Python
  client has a module of its own, with one class per carrier and a common
  surface (`anchor`/`warmup`/`track`/`untrack`/`now`/`rate`/`timebase`/`close`).
  It is now `WsSampleClock` and `EmbedSampleClock`, named for the carriers the
  way `UdpSampleClock` and `EmbedSampleClock` are there — the in-page engine
  *is* an embedded server (the `synth,embed` build, reached through the embed
  door), and what makes its counter readable with no round trip is that it
  runs in this process, not that a page holds one of it. `Server.sampleTimebase()` is
  what it reads as in Python: resolve the carrier, warm it up, keep it. **One
  difference is the carrier's and is written next to it**: the Python tracker
  opens its *own* UDP socket so `/clock_query` never contends with the command
  socket, and a page has one WebSocket to a given server, so this tracker rides
  the `Server`'s connection. The model is untouched — the anchor is still the
  midpoint of a measured round trip.

The two families the split left empty are both written now: `ugens/spectral.ts`
was **W6**'s and `server/transport.ts` **W22**'s. The
Python modules with no counterpart at all are unported *features*, not
misplaced code, and each is already owned: `defs/boxes.py` came with **W7**
(`defs/pv_expr.py` with **W6**, which is what `pvKernel` takes),
the MIDI half of `responders.py` (**W9**, ported 2026-08-27),
`session.py`/`play.py`/`base/main.py`/`base/environment.py`/`defs/_wire.py`
(**W18**), `render.py`/`defs/asdef.py` (**W13**), `gui/editor.py`/
`gui/transport.py`/`gui/notation.py` (**W16**'s named track, whose first leg —
`form/` — is ported), `defs/patch.py`
(unclaimed), and the launcher/IPC/CLI/config set (`launch.py`, `ipc.py`,
`_cli.py`, `config.py`, `_midi.py`, `_libpath.py`), which is a process-shaped
surface a page has no counterpart for.

**The names the arrangement's port must use, decided on the Python side
2026-08-18 rather than re-derived here.** The three primitives that collided
with something else were renamed at every end at once, so a TypeScript port
starts from the new vocabulary and never has to migrate: `Clang` (was `Event`,
which the arrangement's element and `clausters.seq.Event` both answered to),
`Vector` (was `Buffer`, the name of the server resource it wraps) and
`Aggregate` (was `Group`, which is scsynth's node-tree group). The `kind`
strings of the saved format moved with them - `"clang"`, `"vector"`,
`"aggregate"` - so `document-vectors.json` already carries them and a port that
spells one the old way fails the parity suite rather than drifting. The rationale
is in `docs/decisions.md`; `grouping`, `Sequence`, `Segments`, `Track` and
`Generator` are unchanged.

**The shape the arrangement's port must follow on the clip, decided on the
Python side 2026-08-18 rather than re-derived here.** The `clip` builder already
carries the props (`start`, `loop`, `fit`, `layer`, `hidden` — the props test
would fail otherwise); what has no TypeScript counterpart is the **editor** that
answers them, and these are the three payloads it will have to route:

- `"clip" offset dur start` — the third argument is the window's head, and a
  **trim** moves all three. It is one edit, not two: where a clip sits is its
  placement's and what it reads is its element's, so the Python editor states
  the result of the whole gesture as one `setmembers` over the parent's members
  (a member carries both) rather than a `place` plus a `configure`, or one undo
  would leave a clip showing frames it does not play.
- `"split" t` — the second half is **built by the client** (same material, a
  window that begins where the first stops) rather than left for a projection to
  invent from the document node, and it is stamped with an id before any
  conversion sees it.
- `"join" id…` — only the run of windows onto **one** buffer that continue each
  other; anything else is an element reading several segments, which the
  arrangement has no element for and which the Python editor refuses by name
  (`clients/python/PLAN.md`, Found by use).

**The shape `gui/notation.py`'s port must follow, decided on the Python side
2026-08-09 rather than re-derived here.** The reference is a *package* now
(`clausters/gui/notation/`), split by what each part knows, and the port takes
the same four files because the seams are the layer's, not Python's:
`engraver` (the loaded document, the one-shot engrave, the SVG-to-display-list
adapter and the page-replacement payload), `mei` (the client's own sequencing
data reduced to a *voice* and handed to the shared encoder), `view` (wrapping a
page in a scroll, and the transport that plays it) and a private `_abi` for the
two shapes both native callers share. Two things are not negotiable in the
port. **The engraver lives on the client and the walk lives in the core**: a
page reaches the host as the same display list Python sends, so the host's
`score` renderer is reused rather than re-implemented — which is the whole
reason this is portable at all. And **`mei` is the seam**, not an
implementation detail: the client half reduces to the voice, the shared half in
`clausters_core::notation` lays it out into barred, tied measures, and richer
encoding (tuplets, voices, spelling, articulations) extends the *shared* half,
so both clients gain it at once. This lands with **W16** and not before.

**What that seam grows into is decided, and this port follows it rather than
re-deriving it** (`crates/clausters-gui/PLAN.md`, "N track — notation: the score model").
Richer encoding turned out not to be four refinements of `mei` but a **model**
in `clausters_core::notation`: two durational structures that do not contain
each other — the metric layout, which does not sound and is addressable, and
flat voices of content — with durations as exact rationals, ticks demoted to one
edge conversion among ms and MEI values, and a vocabulary of operations over both.
Two consequences reach this package directly. **The algebra's client surface is
settled once, in `N1`, for both clients** — value or handle semantics, a symbol
per operation or the operation as data, who owns intermediates, how much sugar a
language may add — so nothing here chooses it separately; if the operation
crosses as data, `tests/bindings.rs` sees one symbol and no verbs, and the
**operation catalog contrasted against both clients** is what keeps the two from
drifting, exactly where the props manifest could not see a divergence. And the
line that keeps one algebra holds here too: *what computes is Rust, what names
is the shell* — `a + b` and a slice syntax are idiom while they assemble an
operation, but resolving a measure range to a span of rational time is
arithmetic against the grid and belongs to the core, or the two clients round
differently across a meter change.

**The blocker moved on 2026-08-21, and it moved the port's shape with it.**
verovio 6.3.0 is released and published on npm as an Emscripten build, and its
exports are the *same C wrapper* `clausters-notation` binds
(`emscripten/exports.txt`: `_vrvToolkit_edit`, `_editInfo`, `_getMEI`,
`_renderToSVG`, `_redoLayout`, …) — so the page can have an engraver without
this repository building one, and `third_party/verovio.pin` can take the 6.3.0
tag its own note reserved for it. What that does **not** license is a
TypeScript re-implementation of `clausters_notation::Score`: its edit cycle
(edit → commit → reload) and its undo stack of MEI snapshots are *logic*, and
there is one of it. So the port's shape is that **`Score` moves down into
`clausters-core`**, generic over a small toolkit port (load, render, `getMEI`,
edit, `redoLayout`, timemap); `clausters-notation` implements that port over
libverovio for a native caller, and a page implements it over the Emscripten
module's exports. The SVG walk and the MEI encoder are in the core already,
which is what makes this a move rather than a rewrite.
`docs/bindings.md`'s notation table recorded "not built for wasm" on every row,
and that table is now rewritten.

**Landed whole on 2026-08-21.** The pin is the 6.3.0 release; `Score` is
`clausters_core::notation::Score` over an `Engraver` port (`clausters-notation`
implements it over libverovio, `clausters-core-web` over a JS object); the
engraver is built for wasm by `third_party/build-verovio-wasm.sh` **from the
same pin and with the same importer options as the native library**, which is
the decision `docs/decisions.md` records — one *build*, not one version, because
a build is what decides which formats a client reads. The shell is
`src/gui/notation/` at the reference's four paths, and
`tests/notation-parity.test.ts` engraves the Python client's fixtures through
the browser stack and compares the page primitive by primitive, before an edit
and after one.

Its `transport` half landed the same day, with `gui/transport.ts`: the page
plays, `examples/editors/score.html` has the bar `score.py` has, and the layer is
whole.

One rule the `gui/transport.py` port must carry, since the reference learned it
after the list above was written: **a drained scan is not the end of the piece.**
A `Playhead` runs out when it renders its *last item*, and that item is still
sounding — parking the cursor there jumps the line to the end while the sound
goes on. The reference keeps a *tail* (the clock beat and timeline beat at the
drain), reports a position across it, counts it as playing, and parks only when
it reaches the `extent`. The primitive it reads is already here:
`Playhead.scannedAt`, the clock beat the scan last woke on.

**What is left, checked module by module and symbol by symbol against the
Python tree, so the next comparison does not re-derive it.** Every ported
module now sits at its sibling's path; these four differences remain, and each
is a decision rather than an oversight:

- **`SynthExpr` stays in `ugens/graph.ts`** rather than moving to a
  `defs/expr.ts`. In the Python client that module holds three empty markers
  (`Expr`, `SynthExpr`, `FaustExpr`) and the operator surface comes from
  `base/absobject.py`, which the value side shares; here `SynthExpr` *is* the
  math surface, `Signal` extends nothing, and there is no `base/absobject.ts`.
  Mirroring the file without porting what makes it a marker would leave a
  familiar name somewhere meaning something else, which is worse than the
  honest difference. It becomes real work when the abstract-object base is
  ported — and that is also what would let the value and graph sides share one
  written expression, as they do there. **W6 took the first step** rather than
  the whole one: `SynthExpr` gained an operand type parameter, so `PvExpr`
  composes the same vocabulary over its own operands without a second copy of
  it, and the class it hangs off is still the graph's.
- **Two modules keep a different name for the same role**, both declared in
  this plan's architecture sketch since W0: `base/osc.ts` is `base/_osclib.py`
  (the byte layer) and `base/connection.ts` is `base/_oscinterface.py` (the
  carrier seam). The Python names carry a leading underscore, which is that
  language's privacy marker and means nothing in a package whose surface is
  its `exports` map; renaming to match would import a convention rather than a
  structure.
- **There is no `_native.ts`.** Python's `_native.py` is a hand-written ctypes
  binding — 1065 lines of signature declarations — and the TypeScript door is
  generated by wasm-bindgen (`core/clausters_core_web.d.ts`), so there is no
  binding module to mirror. What the Python client reaches as
  `_native.beats_to_secs(...)` this one re-exports from the module that uses
  it (`base/timebase.ts`, `base/builtins.ts`, `base/core.ts`).
- **`errors.ts` is a browser-shaped subset with one addition.** Python's
  hierarchy carries `LibraryError`/`LibraryNotFoundError`/`LibraryFeatureError`/
  `AbiMismatchError` (loading a native library), `SegmentError`/
  `CommandRingFull` (the shared-memory transport) and `RenderError` (the
  offline drive) — none of which a page can reach, the last of them until
  **W13**. Missing and portable: `ServerError`. Added here and absent there:
  `AllocationError`, because Python raises a bare `RuntimeError` when an
  allocator is exhausted and JavaScript has no such class, so a named one is
  the idiomatic equivalent rather than a new concept.

`data/` has no Python counterpart at all, by design and not by omission: it is
the script's own reading path, which exists because a page draws its own
canvas (**W10** records the whole rationale).

**Verified:** `./build.sh && ./test.sh` — the 166 `node --test` cases and the
nine headless-Chrome acceptances, unchanged and green, which is the whole
claim: nothing moved that a caller can see.

### ✅ W22 - The governing transport *(server T1, 2026-08-02; ported 2026-08-03)*

The server gained a transport that freezes a governed subtree sample-exactly,
and the Python client is the reference. None of it exists in TypeScript yet;
it lands as `defs/server/transport.ts`, the `ServerTransport` mixin the Python
package already has and W21 left a slot for. The shape to follow:

- `transportGroup(group: number | null)` — `/transport_group`, `null` unbinds.
- `schedAtTransport(target: number, ...messages)` — `/sched_atTransport`, the
  transport-axis counterpart of `schedAt`. The server checks the declared axis
  and fails when it disagrees with its own classification, so surface that
  failure rather than swallowing it.
- `transportState()` grows two trailing fields, `group` (or `null` when `-1`)
  and `transportSample`. Both are always there — every server reports them —
  so read them straight, the way the Python client does.
- `Transport.resume()` **distinct from** `play()` — MIDI's continue against
  start. Play re-renders from a position; resume continues the frozen sound and
  must not call the source again. A governed `pause()` freezes the clock and
  sends `/transport_stop` instead of stopping the playhead.
- The shm reader follows ABI v6: the transport clock sits at header offset 48,
  in what was reserved space, so no existing offset moved.

The mixin this milestone adds is `ServerTransport` — `transport`,
`setTransport`, `transportState`, `transportGroup`, `schedAtTransport`,
`transportPlay`, `transportStop`, `transportLocate` — the third of the three
the Python package composes, and the only one W21 could not port because the
surface underneath it does not exist here yet.

**What shipped.** The mixin as sketched, at its sibling's path
(`defs/server/transport.ts`), plus the half of the feature that is not on the
`Server` at all.

- **`ServerTransport`**, the eight methods above, composed onto `Server` beside
  `ServerQueries` and `ServerStreams`, so `server.transportStop()` is the same
  kind of call `server.queryTree()` is. The two records it reports are
  interfaces — `TransportGrid` and `TransportState` — where the Python client
  returns a tuple and a dict; `group` is `null` rather than `-1` and
  `transportSample` is read straight, both of them always present. Everything
  that waits is a promise, as everywhere else in this client.
- **`TempoClock.freeze` / `thaw` / `frozen`**, which the sketch did not name
  and the feature does not work without: a page whose server froze would keep
  advancing beats and scheduling into a piece that is not moving. Only
  `beats()` consults the freeze, exactly as in the reference client — what was
  already scheduled stays scheduled and lands in the server's frozen queue, so
  the exactness is the engine's rather than the page's.
- **`Buffer.readInto` / `Buffer.write`**, found by the completeness pass this
  port ran over the server abstractions rather than by the transport itself:
  the two `Buffer` commands that address the *server's* filesystem, the last
  names missing from `Server`/`Node`/`Bus`/`Buffer`/`SynthDef`/`FaustDef`/
  `GraphDef` once `plotDef` (**W24**) is set aside. Like `Buffer.read` they
  mean something only against a native server; the in-page engine has no
  filesystem, and a page saving what it read downloads a blob instead.

What the sketch names and this milestone does **not** port: `Transport.resume()`
is `clausters.gui.transport`, part of the editor track (**W16**), and the shm
reader has no browser counterpart at all. The *joining* half of the advisory
transport — `clock.joinTransport`, a `Playhead` following the broadcasts,
`session.joinTransport()` — stays **W12**'s, and the book's transport chapter
says so in prose rather than leaving the reader to find out.

**Verified:** `./build.sh && ./test.sh` — 181 `node --test` cases (four new: the
grid defined, read, rolled and located; a governed group freezing the transport
clock; `/sched_atTransport` accepted for a governed packet and refused for one
that is not; and the buffer written to a file and read back into another — the
first three against a real `clausters --ws` server) and eleven headless-Chrome
acceptances, the new one being `tests/transport.html`: a drone inside a governed
group, **asserted audible** while rolling (0.200), silent when the transport
stops (0.000) with the transport clock held at 30720 samples and the node still
in the tree, audible again on the resume, and thawed by unbinding — with the
page's clock frozen and thawed alongside, its beat held and the pause not
charged to the piece. Example: `examples/transport/freeze.html`, the port of the
Python client's `freeze.py` — a generative texture frozen mid-gesture
and continued, driven end to end in a browser. Book chapter: "The transport: a
shared grid, and a piece that freezes".

### ✅ W23 - `scope`: the live views *(done 2026-08-03)*

*Deferred out of W18*, which ported the ambient environment and the `play`
verb and left its visual siblings — `clausters.plot` and `clausters.scope`, the
two Python modules W21's inventory found with no milestone at all.

**Half of this slot shipped with W13, and the reason is worth keeping.** This
milestone was written to port `plot` with only the three legs that run live,
because the other three needed an offline drive that did not exist; W13 built
that drive and the split stopped being real — a `plot` missing its headline use
(looking at what a def produces, with no server and no audio device) would have
been a verb shipped to be finished twice. So `plot.ts`, all six legs, and the
`setAmbientHost`/`ambientHost` registry both verbs resolve through went out
with the drive. What is left here is `scope`, which is what the title now says.

The sketch below is kept as written, minus what shipped; one of its
observations is **obsolete** and marked so.

- ~~**`gui/index.ts`: `setAmbientHost` / `ambientHost`.**~~ *Shipped with
  **W13*** (`gui/ambient.ts`), since `plot` is what consumed it. The ladder is
  the reference client's: *registered host → the current (else default)
  session's host when one is up → one the module opens and owns*, the third
  rung being `GuiHost.page()` because a page has no process to boot.
- **`scope.ts`, whole.** It is pure GuiDef assembly over a resolved host, so
  nothing blocks it: the three views (`signal` the triggered oscilloscope,
  `phase` the goniometer, `spectrum` the live FFT), the per-view defaults and
  labels, and a `ScopeWindow` handle with `set`/`close`. The one requirement
  that does **not** port is Python's shared-memory check — it refuses a server
  with no `shm` because the native host reads the taps out of that segment, and
  the browser host has no segment to map and streams them over its own server
  leg instead. Python's own comment beside that check already says so.
- ~~**`plot.ts`, three legs of six.**~~ *Shipped with **W13**, all six.*
- ~~**The `Env` leg reaches the same math by another door**~~ — **obsolete, and
  the reason is the interesting part.** The argument was that Python renders an
  `Env` through an NRT `EnvGen` so that what you plot is what the engine plays,
  that a page had no NRT, and that `/buffer_gen "env"` would reach the same
  core function by another door — so the property would survive and the door
  would need writing down. With W13 the premise is gone: the page renders an
  `envGen` offline exactly as the reference client does, so there is no second
  door and nothing to record. What replaced it is stronger than the note would
  have been — the parity vectors compare the *drawn curves* of both clients.

**Acceptance:** `scope()` opens each of its three views on a live in-page
engine and follows a signal (asserted on the host's own drawing, as `data.html`
does), and finds the ambient host with none named — a session's when one is up,
the page's otherwise. (`plot`'s half of this acceptance is met: `tests/plot.html`
draws all six kinds and `score-parity.test.ts` matches the Python client's
rendered envelopes.)

**What shipped.** `src/scope.ts` at its sibling's path and with its sibling's
surface — the `scope(bus, {...})` verb, its three views and a `ScopeWindow`
with `set`/`close` — and, exactly as the sketch said, nothing blocked it: it is
GuiDef assembly over a resolved host, sharing `plot`'s own ambient ladder
(`resolveHost` is `@internal`-exported the way the reference client shares
`plot._ambient_host`). Three things are worth carrying forward:

- **The shared-memory requirement did not port, and the sketch was right about
  why.** The reference verb refuses a server with no `shm` because the native
  host reads the taps out of that segment; the browser host has no segment to
  map and streams them over its own server leg. So this module has no check
  where its sibling has one, and that absence is written into the module's own
  header rather than left to be rediscovered.
- **A live `set` never reached the host, and had not since W13.** The window
  handles document their props the way the builders take them (`freqScale`,
  `windowMs`) while `GuiHost.set` sent each key verbatim, so every camelCase
  prop was a `/gui_set` the host ignored — silently, since an unknown prop is
  not an error. `examples/buffers/offline-render.html` had been calling
  `win.set({ freqScale: "log" })` into the void. The conversion now happens at
  the door, which is where the package's standing rule already lives: the
  options are TypeScript's, the props are the wire's. Fixed in its own commit,
  ahead of this one.
- **What the acceptance does *not* assert, and why it cannot.** The plan asked
  for the trace to be checked "on the host's own drawing, as `data.html`
  does", and that is not available here: `data.html` counts ink on a 2D canvas
  the *script* fills, while the host draws on a wgpu surface whose buffer is
  not readable after a frame — and the numbers behind it cannot be read from
  the script either, because on one page the host and the script are a single
  client and a script-side tap subscription would take the host's own away (the
  ring clash W10 records, fixed in server **M31**). So the page asserts the
  widget the host built, that its surface took a size, and the live `set` and
  `close`; the arithmetic behind the pixels is asserted natively, in
  `clausters_core::{oscil, spectrum}`, which is the one place both clients read
  it from. Worth revisiting once M31 lands and a page can hold two readers.

**Verified:** `./build.sh && ./test.sh` — 232 `node --test` cases unchanged and
seventeen headless-Chrome acceptances, the new one being `tests/scope.html`:
the three views on a live stereo tone, each reported back by the host as the
widget its view means, the two arguments that are refused rather than coerced
(a third channel on the phase view, an unknown view), `set` retuning the open
window and `close` freeing it, and the ambient ladder resolving with none
named and yielding to a registered host. Example: `examples/views/scoping.html`, the
port of `scoping.py` — where the Python one is a timed tour that opens each
window alone, the page puts the three side by side and leaves the knobs under
the reader's hand. Book: the verbs chapter is `play, plot, scope, render` now.

### W25 - The notebook front end is a client of the package - moved with W19

Landed 2026-08-04 and left with the rest of the notebook track on 2026-08-05.
Its lasting result stayed: a front end embedding this package boots through
`newGuiHost`, starts the engine through `engine()`, holds a `Session` that owns
both, and lets the client own the canvas policy — rather than hand-wiring the
pair and tearing them down in an order of its own. Two leaks it closed stayed
too: a session with its own engine used to leave its wasm host and GPU device
behind on `close()`, and `guiHost()`'s drain interval had no disposer.

What went with it: `src/notebook/client.ts` and the esbuild bundle behind it,
`newGuiHost`'s `wasm` and `engine: null` options, `setTickWorkerUrl`,
`ClaustersServer.onQuit`, `Session.adoptGui` and `tests/notebook.html`. The id
share stayed, being a property of the server's id model rather than of this
carrier — `tests/share.test.ts` and `clients/python/tests/test_id_share.py`
still pin it. See `clients/jupyter/ISOLATION.md` on the `jupyter` branch.

### ✅ W26 - The client stops drawing: the screen-shaped exports go *(done 2026-08-20)*

**The rule this restores**, and it is the project's own: *everything that is
drawn is drawn by the host.* A client names what to look at and the host draws
it. Somebody who does not want the host is free to do their own arithmetic over
their own canvas, and that is **outside this project** — not a surface this
package supports, documents or keeps in step.

**What went wrong is not a slip, it is this plan's own acceptance.** W10 reads
"a TS app reads a control bus and a buffer over either carrier and **draws them
itself** (a canvas the script feeds, not a host-fed widget)", and it was written
when that was the only way to prove the numbers arrived: the host driver landed
2026-07-26 (W2), W10 closed 2026-07-28, and `scope`/`plot` — the verbs that open
a host window, the exact mirror of `clausters/scope.py` and `plot.py` — arrived
2026-08-03, six days later. From that day the hand-drawn path was redundant and
nobody went back for it. What was a scaffold became a norm.

**The cost of leaving it is the one this track exists to avoid**: the two
clients stop being the same client. Everything below exists in TypeScript and in
no other client, so a figure a page can compute is one a Python script cannot,
and each of them is a second implementation of something the host already does.

| Export | What it is | Python |
|---|---|---|
| `Peaks.columns`, `Peaks.column`, `Peaks.levelFor`, `Peaks.levelBucket`, `Columns` | a row of pixel columns, a cell of it, and the level to read it at | absent |
| `joinColumns` | a **drawing rule**: what to ink, not what was measured | absent |
| `scopeFrames`, `scopeWindow`, `ScopeTrace` | the oscilloscope's display framing and trigger alignment | absent |
| `spectrumDb` | the decibel curve a spectrum is drawn as | absent |

Three of the four are already recorded as unresolved by the binding manifest
itself — `docs/bindings.md` carries `spectrum_db`, `oscil_raw_frames`,
`oscil_display_frames` and `oscil_align` as **`gap`** rows, which is that file
saying nobody decided. They close here by **deletion** rather than by a decision.

**What stays, and why it is not the same thing**: building and folding the peak
cache (`Peaks.build`, `toBytes`/`fromBytes`, `writeBuckets`, `updateRange`) is
*data* — the client's own recording path uses it and the Python client has the
same door; `correlation` and `lissajous` are measurements *of the signal*, bound
in the C ABI too; `interleave`/`deinterleave`/`fetchAudio` are plumbing. None of
them is of the screen.

**The core keeps everything.** `peaks::join`, `oscil` and `spectrum` are the
host's arithmetic and the host goes on consuming them — what goes is the
*client door* onto them (`clausters-core-web`'s `columns`, `join_columns`,
`spectrum_db`, `oscil_*`), which exists only for the JS client.

- ✅ Remove the four groups from `src/data/` and their re-exports, and the
  doors under them in `crates/clausters-core-web`.
- ✅ `docs/bindings.md`: the four `gap` rows go with the symbols.
- ✅ **W10's record is amended in place** — its acceptance sentence and the
  bullet that says a page draws its own trace, since a plan that still states
  the old rule is how this comes back.
- ✅ `examples/views/meters.html` is rebuilt on the host's own views, which is what its
  name has been promising: it drew its own oscilloscope while `scope()` and the
  `scope`/`phasescope` widgets sat unused beside it, and its own text claimed
  "this canvas and a host widget on the same bus show the same picture" — a
  claim the page never demonstrated, and one that was *false* for the waveform
  (the wasm door's `columns` widened across boundaries where the host tiles).
- ✅ `tests/data.html` — W10's acceptance — asserts **figures** rather than
  pixels: the same buses, taps and bulk reads, checked as numbers, with the
  drawing left to the host page beside it.
- ✅ `tests/recording.html` keeps its assertions about measurements and loses
  everything of a drawing — stated the way the reference client states it (see
  below), since the reading it used is gone on both sides.

**What shipped.** The table's four groups are gone from `src/data/` and their
doors with them, and the pyramid's reading surface came down to **what the cache
is** — `frames`, `channels`, `baseBucket`, `numLevels`, `toBytes` — and never
what it says. `column` and `levelBucket` went with the rest: they are a
*drawing's* questions asked one cell at a time, and no other client has them.

The bullet about `tests/recording.html` looked, at first, as though it needed
one of them back — its central claim is that the summary the wire told is the
summary the samples build, and with no reader there is nothing to compare. The
answer was to ask how the **reference client** states it, which is the question
this whole track exists to ask: the Python client holds a cache as `bytes` and
compares **bytes** (`peaks_cache_empty` + `peaks_cache_write_buckets` against
`peaks_cache`, one digest — the recipe behind `data-vectors.json`'s
`peaksStream` vector). So the page now reads the whole take back and compares
the two caches byte for byte, which is stronger than the cell walk it replaced
and is the same assertion in both languages. **Verified, not assumed**: the
caches are identical, so the streamed and the measured reduction agree to the
last bit of the mean square, not merely to a tolerance.

What is left of that page's live half is about the **wire**: the reports' own
blobs, read where they arrive, carry the tone at the amplitude the synth writes
and never run past the frontier `written` reports. `tests/data.html` does the
same — the bulk read is checked as the samples the server generated, and the
reduction as a cache over them, with the cache's own bytes pinned against the
Python client in `data.test.ts` where that comparison belongs.

**Not touched**: the parity vectors. `data-vectors.json` covers `peaks`,
`peaksStream` and `stereoField`, all of which stay — so nothing in this
milestone can move a number the two clients compare.

**Acceptance:** no export of `clients/web/src` computes something whose only
use is to put ink on a canvas; `./build.sh && ./test.sh` green; the scope
example opens host widgets; and a name-by-name diff of the two clients' data
surfaces turns up no drawing on either side.

### ✅ W27 - It is written down who draws *(done 2026-08-20)*

W26 removes the surface; this is what stops it growing back. The rule is stated
where each audience reads, in one sentence and with its consequence:

- ✅ **The three books** — the server's, the Python client's, the web client's:
  everything drawn is drawn by the GUI host; a client names what to look at
  (`plot`, `scope`, a `waveform`/`plot`/`scope` widget in a GuiDef). A page or
  a script that would rather draw its own is free to, and that is its own
  program, not a surface this project provides. It lands where each audience
  is already reading about the host: `docs/clients.md`'s "The GUI host: a
  scriptable peer" (a third design choice beside the declarative protocol and
  the GPU substrate), the head of the Python book's GUI chapter, and the head
  of the web book's — where it is said hardest, because a page has a
  `<canvas>` of its own within reach.
- ✅ **`docs/architecture.md`** — the same, as a placement rule beside the
  existing one for shared numeric logic, so the next milestone that needs a
  figure knows where it goes: into the host, or into the core for the host to
  read, never into a client. The bullet above it lost its old test ("signal
  logic belongs here only while the host is the only one computing it"), which
  was written when a client was expected to become a second drawer.
- ✅ **`clients/web/docs/src/data.md`** loses its waveform-drawing recipe and
  points at the host instead *(with W26, since the recipe named symbols that
  left with it)*; its closing section now states the rule rather than only the
  "one implementation of every figure" half of it.
- ✅ The `examples` skill gains the line, since an example is where the
  temptation appears: a page that wants to show a signal opens a host view —
  with the record of what happened when one did not.

**Acceptance:** the rule is findable from either client's book without knowing
it already, and `docs/architecture.md` states it as a rule rather than as a
description of what happens to be true.

### ✅ W24 - The completeness pass *(done 2026-08-25)*

The slot for what the milestone-by-milestone port leaves behind: differences
that are nobody's feature. It is deliberately last and deliberately open — it
gathers loose ends rather than opening a layer, and an entry leaves it as soon
as some other milestone has a better claim on it.

- ✅ **`defs/patch.ts`** — both patch models and the `PatchWindow` handle are
  in (level 1 with the editor, level 2 on 2026-08-22), so this entry is closed;
  what is left of it is an *example*, not a surface: `patch1.py` has no page
  yet, which is W16's queue.
- ✅ **The GUI node becomes a `View` (ports the Python client's C39)** *(done 2026-08-23)*. In
  Python a `guidef` builder no longer returns a bare object: it returns a `View`
  — the GUI's counterpart of a `SynthDef`, a tree a program composes and then
  sends — and the tree is the subject of the sentence, `window(...).open()`
  rather than `host.open(window(...))`. The shape this port must follow, so the
  two do not re-derive it differently:

  - `View` **is the plain JSON object** the builders already produce (a `dict`
    subclass there; here the natural spelling is a class whose instances
    serialize to the same document, or the object itself with the index kept
    beside it — whichever keeps `JSON.stringify` byte-identical to today's).
    Nothing on the wire, in the host or in the serializer changes.
  - The **document is addressed by key and the tree by name**: `v.type`,
    `v.props` / index access for the document; `v.find(name)` and `v.names()`
    for the index. The single bracket cannot mean both, which is the one place
    the Python plan corrected itself while landing.
  - A **duplicate name in one scope is an error** where the tree is built, and
    again where the host client walks a hand-written tree — never a silent
    last-wins, which leaves the shadowed widget drawing and unreachable.
  - A **nested view scopes its names**: a `window`-typed node inside another
    tree keeps its names to itself and is found by its own name.
  - **The root decides.** `window()` is `view()`, one node type rather than
    two: a view with a parent is a component, a view with no parent is the
    window, and any node opens. The wire type stays `"window"` (only a
    window-rooted def becomes an OS window), so a non-window root is **framed**
    client-side in a hugging window — and in a page, where a def is mounted into
    an element rather than opened as a window, the frame is the same decision
    made against the element's box.
  - **The samples are a `source`, not a carrier.** `waveform({data: sig})`,
    where `sig` picks inline-versus-spilled by size and stays addressable
    (`sig.set(...)` rewrites the definitions it feeds and pushes to every live
    widget). The page has no temp files, so the spill is whatever this platform's
    bulk path is — a Blob URL, an OPFS file, whatever `gui_bulk`'s page already
    uses — and that difference is `idiom`, to be written into `docs/bindings.md`
    rather than left as two policies. The threshold and the choice itself are the
    same in both clients.
  - **A control widget is built from the control it drives.** `knob(freq)`,
    `slider(sd["amp"])`, `number` and `toggle` read the control's **name** and
    **default** off it. All three def families answer with one `ControlInfo`
    shape (`sd["freq"]`, `fd["cutoff"]`, `gd["mix"]`, and `.controls`), which is
    the part that must not be re-derived differently. **The range is the
    widget's** — a control is a signal and a port is a name the server takes any
    float for, so neither says how a knob is drawn; only a **Faust** parameter
    arrives with one, from the `hslider` that could not have been written
    without it, and that is the only range on any wire. The props-parity
    manifest treats `control` as *not a prop* (it is a source of `name`/`value`),
    so the parameter is each client's own spelling.
  - **The binding is made against the control.** A control widget keeps the
    control it was built from, the id walk collects `widget id -> control name`
    beside the names, and the handle binds the whole surface in one verb:
    `win.bind(synth)` (a node or a bare id), `win.unbind()`, `win.controls`.
    The widget's *name* is the handle's index and the *control* name is what
    the server is told — usually the same string, and an explicit `name=` wins.
    Still `/gui_bind` underneath, with the one-at-a-time form kept for a bus,
    another widget or an arbitrary address.
  - `view.open({host})` resolves the **ambient** host exactly as `plot`/`scope`
    do. Python made that symmetric with the ambient server: `GuiHost.boot`
    grew `adopt_ambient` (first-wins, the mirror of `Server.boot`'s
    `adopt_default`) and `stop()` gives the registration up. This client's
    equivalent is `guiHost()` / `newGuiHost()`, whose naming is the entry two
    below — the two decisions land together or the page ends up with two ambient
    rules.

  **What landed**, and the four places the port had to decide rather than
  transliterate:

  - `View` is a class whose **own properties are the document**, with the state
    that is not the document in `#private` fields — so `JSON.stringify` writes
    what it always wrote and nothing on the wire moved. `find`/`names` are the
    index, the bracket stays the document key, a duplicate name is refused where
    a tree is built *and* where the host client walks a hand-written one, and a
    nested view scopes its names.
  - **Ids are stamped into a copy**, as in Python: `GuiHost.stamp` returns the
    document, the caller's tree is never written into, and the same subtree
    nested twice gets two id runs for free.
  - `view()` is the root builder, `window` its older spelling, and a root that is
    not a `window` is framed client-side in a hugging one.
  - **The spill is the platform's, and it is the one real difference.** Python
    spills past 2048 floats to a temp raw-f32 file the host maps; a page has no
    temp file, so a source rides a **blob** beside the JSON — and the index is
    assigned by `open` from where the bytes land, which is `blob: 0` ceasing to
    be a correspondence kept by hand. The threshold and the decision are the
    same in both. What is *not* the same: the host has no live door for a blob
    (`/gui_set` takes `data` inline or `reload` for a path), so `Source.set`
    refuses on a spilled source here where Python rewrites the file and
    re-reads it. That gap is the host's and is written in `crates/clausters-gui/PLAN.md`.
  - **A control is told from an option bag by its `default`.** Python separates
    them by position — one positional, the rest keywords — and TypeScript has
    one positional slot, so `knob(freq)` vs `knob({name: "freq"})` is decided on
    the shape: both carry a `name`, only a control carries a `default`.
  - **`sd.control("freq")` where Python writes `sd["freq"]`**: a class here
    cannot take a bracket without an index signature over everything else on it.
    `controls()` is a method for the same reason Python has a property — each
    language's own spelling of one surface.
  - **The port found a defect in the reference client, and the fix turned into a
    design correction**: a `Control` *is* a signal, and `min`/`max` on a signal
    are the binary operators, so a range shipping as attributes of those names
    shadowed them — for every control, since the attribute was `None` when no
    range was declared. TypeScript's compiler refused the override Python had
    accepted in silence. The answer was not to rename the read but to take the
    range off the def entirely: **it belongs to the GUI widget** (C42's own
    entry has it). That is the argument for porting before the examples, twice
    over — the port found the defect, and the defect found the design.

  **The page decision landed whole, and the note that said otherwise was
  wrong.** It first shipped with `open()`-without-an-element still drawing on
  the page's shared canvas, on the claim that a canvas per def waits on the
  host's web front — which **W4 already delivered on 2026-08-08**: the browser
  front has kept one `CanvasSlot` per `window`-rooted def, with its own surface,
  gesture state and visibility flag, ever since. The stale sentence was read out
  of W4's own *specification* text and repeated as if it were open work. Nothing
  in Rust was missing; the client was simply not asking for the canvases the host
  already had.

  So `open()` with no element now appends **a canvas of its own**
  (`page.newCanvas`), the page's canvas becomes the **fallback** for a def fed
  straight through the binding surface — appended the first time that happens,
  so a document whose views all name their place carries no empty one — and
  `WindowHandle.canvas` is where a page points at what it opened, which is what
  three pages had been using `guiHost().canvas` for. `scope.html` reports it:
  "3 canvases sized" where it used to say 1.

- ✅ **`SynthDef`'s roots are `outputs` in Python and `roots` here**, and both
  constructors take `*roots` — a public attribute spelled two ways, found while
  porting the Def view (which reads it). One of the two names is wrong and the
  reference client picks which. **Decided 2026-08-25: `roots`**, and the
  reference client is the one that moved. Its own docstring already said why —
  *"the arguments are the graph's roots, not its output"* — and its own test
  asserts `as_def(send_trig(...)).roots[0].kind == "SendTrig"`, which is not an
  output by any reading. `SynthDef.outputs` is gone rather than aliased (nothing
  ships that name yet), and `patch.py` reads the new one.
- ✅ **What `open()` means where there is no window: the page, the canvas and
  the document** *(named 2026-08-23, with the Python client's API reform; closed
  2026-08-25)*. The
  reform settled the native half — *a view with no parent is a window*, and a
  root that is not a `view` is framed in one client-side, because the wire opens
  an OS window for a `window`-rooted def and nothing else. A page has no OS
  window, so the same sentence has to be finished here, and it is the question
  that has been sitting under `guiHost()` all along rather than a consequence of
  the reform:

  - **A page's `ClaustersGui` bridge owns a canvas**, and a def mounted into an
    element is drawn against that element's box. So the page's counterpart of
    "with no parent" is "with no element": what does `view(...).open()` do in a
    tab — take the whole default canvas, append a canvas of its own, or refuse
    until told where? Every page today says it in two doors at once
    (`GuiHost.page()` for the driver, `guiHost()` for the surface, then
    `page.fit(win.id, el("stage"))`), which is legitimate platform idiom with
    the wrong shape: **the element belongs in `open`**, the way the host does.
  - **`guiHost()` / `newGuiHost()` / `Session.connectGui()` are three names for
    where a host comes from**, and the reform gave the reference client one rule
    for that — `GuiHost.boot(adopt_ambient=…)`, first-wins, the mirror of
    `Server.boot`'s `adopt_default`, with `stop()` giving the registration up.
    The page's three doors are answered by porting that rule, not by renaming
    them one at a time.
  - **Several canvases in one document** is the user's own framing of it: each
    canvas the page's equivalent of one opened view. That is what makes this a
    decision about the *document* the page is, and not only about a default.

  It is one decision with three surfaces, and it is taken **before** the
  example port (W16), because a page written against the current three doors is
  a page written twice.

  **Decided 2026-08-23**, all three:

  - **The view opens itself, and the element goes in `open`.** `view(...).open(el)`
    — the element positional, `host=` by keyword, exactly the shape the reference
    client settled in C41 (`open(*blobs, id=None, host=None)`) with one platform
    argument added. `guiHost().open(tree)` stays as the low-level door it is in
    Python, and `page.fit(id, el)` stops being something an author writes: `open`
    calls it. The two-doors-at-once shape every page uses today
    (`GuiHost.page()` for the driver, `guiHost()` for the surface, then `fit`) is
    what this replaces.
  - **With no element, `open()` makes a canvas and appends it.** The literal
    continuation of the reference client's sentence — *a view with no parent is a
    window* becomes *a view with no element is a canvas* — and it is what makes
    several canvases in one document fall out rather than being a feature. The
    machinery is already there: `newGuiHost` appends nothing, `attach(defId,
    canvas)` takes one per def, and the host's own web front is the one piece
    still singular (`window`/`render`/`current_def` in `host/web.rs`), which is
    the *other* W24 entry and this one's only dependency. Taking the page's
    default canvas instead was the alternative, and it breaks at the second
    view — which is the case this whole entry exists for.
  - **The three names collapse onto the reference's rule** (C47, done
    2026-08-23): `GuiHost.boot(adopt_ambient=…)` / `GuiHost.attach()`,
    first-wins, `stop()` giving the registration up. `guiHost()` keeps its memo
    as *the page's host with the page's default canvas* and becomes the ambient
    one; `newGuiHost()` is its instance counterpart. **`Session.connectGui(url)`
    goes**: it did *connect* and *adopt* in one call, and the reference now has
    both halves separately — the constructor takes a host (`new Session(server,
    clock, gui)`) the way it takes a server, and `attach()` is the connect. A
    session installing a host it did not open is the constructor, not a verb.

  **What was actually left, found by opening every page against it.** The
  *surface* had landed with the `View` port: `newCanvas` was already written,
  with the sentence in its doc comment, and `GuiHost.open(tree, {element})`
  already made a canvas per view and fitted it. What had not moved was
  everything that calls it — so the decision existed and nothing used it.

  - **Every page still opened through four doors**: `GuiHost.page()`, then
    `guiHost()` for the surface, then `el("stage").append(page.canvas)`, then
    `page.fit(win.id, el("stage"))` — with the disposer held in a page-level
    `let unfit`. That is one call in the reference client (`view(...).open()`),
    and it is now one call here: `view(...).open(el("stage"))`, the element
    being the browser's own argument. Nine pages and two acceptance pages
    moved; `panels/two-hosts.html` deliberately keeps the raw bridge, since
    two host instances *is* its subject.
  - **The verbs that open something had no element at all.** `plot`, `scope`,
    `plotDef` and `Editor.open` reached `host.open(tree)` with nothing, which
    is why a page that wanted one of them in its layout had to go around them
    to `guiHost().fit`. They take `element` now (`stage` in the editor's option
    bag, where `element` already means the arrangement's), forwarded and
    nothing more — **no DOM logic left `gui/page.ts`**, which is where the
    canvas is made, measured and followed.
  - **`Editor.open` demanded a host where the reference resolves the ambient
    one**, and so did `openSignal` and `openPianoroll` — a divergence, not a
    platform difference: Python's `_resolve_host` has been there since the
    editor landed. All three take an optional host now and are `async` for it,
    the same reason `View.open` is (resolving the ambient host may have to boot
    it, and a page boots asynchronously).
  - **The element's type is named in the module that owns the DOM**:
    `Stage`, exported from `gui/page.ts`, so the one browser-only argument
    reads as browser-only at every door instead of being spelled `Element` —
    which in the editor is the arrangement's `Element` and collided outright.
  - **The pages said `window(` where every Python example says `view(`.** The
    alias is kept in both clients, so this was not a rename: it was 12 pages
    and three bundle authors written before the root rule, which is exactly the
    drift the "same calls in the same order" rule exists to catch. The books'
    examples moved with them.

- ✅ **`Session.connectGui(url)` is a verb this client invented** — *connect*
  and *adopt* in one call — **dropped 2026-08-23** with the `View` port. The
  reference answered it (C47): a session installs a host it did not open
  **through the constructor**, the way it takes a `Server`, and connecting is
  `GuiHost.attach()` — `GuiHost.connect(url)` here, which is the same verb over
  the carrier this client has. Both halves landed instead of the one that did
  two things: `new Session(server, clock, await GuiHost.connect(url))`, and
  `GuiHost.page`/`connect` adopting the ambient registration first-wins with
  `stop()` giving it up.
- ✅ **Two names the sweep of 2026-08-03 left over**, each too small to own a
  milestone and neither a difference with a reason: `Routine.run(func, clock,
  quant)`, the classmethod that constructs and starts in one call (the instance
  `play` is here, the shortcut is not), and `ServerError`, which W21 already
  listed as missing and portable and which nothing has since claimed.
  **Closed 2026-08-25**: `Routine.run` is here, and `ServerError` turned out to
  have landed already (it is thrown by `Server.open`'s `verify`) — the entry was
  stale, which is what a slot for loose ends is for. Writing the shortcut turned
  up something bigger than either name, now in "Found by use": on this side a
  running clock resumes what it is handed **inside** `play`, so the Python idiom
  the shortcut exists for cannot be written here.
- ✅ **`Buffer.fromSamples` exists here and nowhere else** *(found 2026-08-22
  putting the two composer examples side by side)*. It is how a page installs a
  bounce it just rendered — the in-page engine shares memory, so the samples go
  straight in — and the Python client has no counterpart at all. Its own answer
  is the other half of the same gap: `Buffer.read(path)` (and the `read_*`
  family) reads a file into a buffer, which a tab cannot do because it has no
  filesystem. So the two clients get a take into a buffer by two different
  verbs, and neither verb exists in the other. Two things to decide on their
  merits, not by whichever example needed one first: whether `from_samples`
  belongs in the Python client (`Session.embed` shares memory too, so the
  capability is not the page's alone), and whether `Buffer.read` has a web
  spelling over a **URL** rather than a path. Until then it is the one line the
  composer examples cannot share, and both say so where they diverge.

  **Decided and closed 2026-08-25, and neither half was a platform's.**
  `from_samples` belongs in **both**: the capability is "samples this program
  holds become a buffer", and every carrier can do it — a shared-memory one in a
  single copy, a socket in `set_samples`' blob runs, which is the path the
  Python client has always had. So `Buffer.from_samples` is in the Python client
  (`alloc` + `set_samples` in one call), and `Buffer.fromSamples` stopped
  **refusing** a socket carrier and falls back to exactly that. Same verb, same
  meaning, same result on any leg; only the speed differs, which is what idiom
  means.

  `Buffer.read(path)` is in both already and stays: it is the server opening a
  *file*, which a remote server can do and a page's engine cannot. What a page
  lacks is the file, not a verb — so `Buffer.load(url)` stays web-only and is
  recorded here as idiom rather than as a gap. The composer examples turned this
  up and are what it settles: the page's comment no longer says "in-page only",
  the script's now names its sibling, and both say the same true thing.

- **The general rule this slot enforces**: a name that exists in one client and
  not the other is either a *feature* some milestone owns, or a *difference*
  `docs/gui-props.md` and this plan's parity section record with a reason.
  Anything that is neither belongs here, and the way to find them is the
  module-by-module, symbol-by-symbol comparison W21 did — worth repeating
  whenever a run of milestones has landed.

**A sweep is owed, and half of it is already done.** W6 closed the UGen
catalogue by *doing* that comparison over `defs/ugens/` — the two trees now
report nothing missing in either direction there, beyond the free
`add`/`sub`/`mul`/`div` and `resolveCurve` here and `ugen_input_names` there.
So when this slot is taken up, the catalogue is settled and what is left to
sweep is the rest of the tree; the entries above were found by the sweep of
2026-08-03 and are what that pass left standing, not a fresh reading. Re-read
**W21**'s parity section at the same time — it is the record the sweep writes
into, and it is the one section a later milestone can silently falsify (W6
already did, twice).

**Acceptance:** a fresh comparison of the two module trees reports only
differences that are written down somewhere — a milestone that owns them, a
row in `docs/gui-props.md`, or a paragraph in this plan's parity section.

✅ **The sweep was run on 2026-08-25**, over the two packages' public surfaces
(every `__all__` against every barrel, names normalized across the two
spellings). It reports **36 Python-only names and no unexplained
TypeScript-only one**, and all but two of the 36 are already written down:

- the **carrier objects** (`OscUdpInterface`, `OscTcpInterface`, `OscWsInterface`,
  `OscNrtInterface`, `OscEmbedInterface`, `NetAddr`, `OscScore`) — this client's
  seam is `Connection` and its openers, the shape difference W21 records;
- the **MIDI family** (`MidiRtInterface`, `MidiNrtInterface`, `MidiServer`,
  `MidiReceiver`, `MidiEvent`, `MidiScore`, `midifunc`, `parse_midi`) — ported by
  **W9**, 2026-08-27, name for name; what the port does *not* carry over is
  `MidiServer.write`, and what it adds is `requestMidiPorts` and
  `MidiRtInterface.open`, all three recorded in W9's own entry;
- the **Faust expression** (`FaustExpr`) — ported by **W7**, 2026-08-27,
  together with the `Box` under it;
- the **process** (`ServerOptions`, `launch`, `ipc`) and the **filesystem**
  (`read_soundfile`, `samples_to_file`, the four `peaks_cache_*` file doors) —
  a page has neither, recorded above;
- the **sample-clock spellings** (`SampleClockModel`, `SampleClockTimebase`,
  `UdpSampleClock`), which are `SampleClock`/`SampleTimebase`/`WsSampleClock`
  here — the rename W21 records;
- the **module namespaces** (`base`, `ugens`, `boxes`), which this package
  re-exports from other paths.

The two that were neither: **`YieldAndReset`** (a routine's way back to its own
beginning — a generator cannot restart itself, so the value leaves through an
exception) and **`DEFAULT_TAP_FRAMES`** (`DEFAULT_TAPS` was here without it).
Both are ported, both with a test. The TypeScript-only side is 293 names and
reads as one thing: option-bag interfaces and type aliases the language needs,
which is the difference already recorded — every value export in it either has a
Python counterpart under another spelling or is a page's own (`ANY_PEER`,
`startPage`, the bundle and component doors).

## The session in a worker, and the editor in a page *(planned 2026-11-15)*

**Why.** clausters-editor runs a language's code in a session that can be
interrupted and restarted. A first attempt ran the web client under Node.js
beside the Python session (branch `editor-javascript`, not merged). It works
for code without sound, but the web client under Node.js cannot boot a server:
`Server.boot()` is the page engine (an AudioWorklet, which Node.js does not
have) and `Session.live` only attaches. Giving it a native server means an npm
package per platform carrying what the wheel carries (about 130 MB: the server,
the GUI host, the plugin host and the libraries they load), and two gaps would
stay open under Node.js anyway: live MIDI ports (a page has Web MIDI, Node.js
has neither that nor the Python client's `clausters-midi` binding) and the shm
buses and taps. So the editor moves to a page instead, where the web client
already has the engine, the GUI host and a filesystem (OPFS).

**What is decided.**

- **Files are OPFS only.** The editor's documents live in the page's storage;
  they are created there in the editor, uploaded into it and downloaded out of
  it. No `showDirectoryPicker`: Firefox does not have it, and it is the user's
  browser.
- **The user's code runs in a Worker**, so `Ctrl+.` can stop a synchronous
  infinite loop by terminating the worker while the engine and the page live
  on, as a stuck Python process is stopped today. The page owns the
  `AudioContext`, the worklet and the GUI host; the worker reaches them over
  ports.
- **Python in the page (Pyodide or another) is a separate decision, taken
  later.** The Python client is not pure Python (ctypes over `clausters-ffi`,
  OSC over UDP, processes it starts), so running it in a page is a third port
  of the client, held to the same non-divergence rule as the other two. The
  desktop editor keeps native Python meanwhile.

**What the branch `editor-javascript` leaves to reuse**: the editor's two
language frontend (a document's language, the per-language session,
completions and hints), the top-level rewrite of a fragment with acorn
(`const`/`let`/`class` redefinable, `import` and top-level `await`), the
TypeScript language service for completions and help (it runs in a worker in a
page as in a thread under Node.js), the open-session registry with the
interrupt hook (`src/editor.ts`, `liveSessions()`) and the `clausters/session`
subpath. The Node.js-only parts (the Rust carrier spawning `node`, the
per-language environments under npm, the npm package of the editor) do not
come across.

### ✅ W32 - A server reached over a port *(done 2026-11-15)*

A third carrier beside `"page"` and `"ws"`: a `ClaustersServer`
(`engine/server.ts`) whose engine is in another realm, reached over a
`MessagePort` the engine's owner hands over. **It is an addition**: a page
that boots the engine as today does not change, and a page that wants its
logic in a worker opts in.

What it gives a page without the editor:

- **Code that can be stopped.** A page terminates the worker that runs its
  logic, an infinite loop included, and the engine, the GUI host and the page
  go on; with a new port the logic starts again on the same engine.
- **A clock that does not compete with drawing.** Routines and patterns run
  off the main thread, so a heavy layout, a render or the GUI host's frames
  do not delay what the worker schedules, and the worker's messages reach the
  worklet without passing through the main thread.
- **The reference client's shape.** The Python client is a process apart that
  sends OSC to its server; a worker is the same separation inside a page, so
  a program written for one reads the same in the other.

- Nearly all of it exists. `send`, `addReply`, `claimPeer`, `clock`,
  `clockAnchor` and `bufferLoad` already travel over the worklet's port as
  messages, and the NRT render already transfers a `MessageChannel` into the
  worklet so a worker writes to it without the main thread
  (`engine/loader.ts`, the `nrt-port` message). The worker's end talks to the
  worklet directly the same way, so a busy main thread does not delay it.
- What touches the `AudioContext` itself goes over the port or goes away:
  `bundle.ts` decodes audio with `decodeAudioData`, which a worker does not
  have (the page decodes it, or `engine/codec.ts` does in the worker; decide
  which); `base/connection.ts` anchors the clock with `currentTime`, which
  `clockAnchor()` already answers; `gone` reads `context.state`, which
  becomes a message from the owner.
- The owner side: a call that hands a port for the page's engine to a worker
  (and a second one to a second worker), each a peer of its own
  (`claimPeer`), so a restarted worker takes a new port onto the same engine.
- No DOM in the worker: the client's elements stay on the page, so code that
  mixes HTML and sound keeps that half on the main thread.
- **Acceptance**: the same tests the page carrier passes, run from a worker
  (a def sent, a synth played, a buffer loaded, a routine on the clock, an NRT
  render); terminating the worker mid-routine leaves the engine running and
  answering; the reference client's shape is named in `docs/bindings.md` as
  `idiom` if the spelling of the hand-over differs from anything Python has.

**Done.** The page makes a link (`ClaustersServer.link()`: a client tag and a
port) and transfers its port; the worker opens `Session.live(port)` over it,
which attaches through `portConnection`. The worker asks for the engine's port
when it connects, the page hands over a port whose other end is in the worklet
(which routes that client's replies to it by tag), and tells every open link
when the engine closes. The open points came out this way: the decoding stays
on the page, since the one call that decodes with the `AudioContext` is a
bundle's, an element a worker cannot have; the carrier shares no clock and
anchors over `/clock_query`; and it has no `boot`. `clausters/session` (the
session layer without the page's elements) came over from the unmerged
branch, since a worker cannot import the facade either. Recorded in
`docs/decisions.md` ("A worker's session attaches to its page's engine over a
port") and `docs/bindings.md` (a server's address); `tests/worker.html` is the
acceptance, run in Chrome and Firefox, and `examples/basics/worker.html` the
example.

### ✅ W33 - The GUI host reached over a port *(done 2026-11-15)*

In a page the client calls the GUI host (`GuiBridge`, drawing on a canvas of
the main thread) with no port between them. A worker's session needs one: a
port to the bridge, carrying what the client sends it and what it answers,
as the Python client reaches its host over a channel. The alternative, the
host in the worker on an `OffscreenCanvas`, is more work and moves the
drawing off the page that shows it; it is not taken unless the port proves
too slow. **Acceptance**: a GuiDef shown, a widget driven and its value
received back, and a scope fed, all from a worker; the same examples running
from the page and from a worker.

**Done.** The page makes a link to its host (`ClaustersGui.link({ place })`),
whose port the worker passes to `session.gui({ port })`; the worker opens it
with the same `portConnection` as the engine's, and the page relays packets to
the host and every event back. A window the worker opens gets a canvas in the
element `place` answers for its id, or one of its own appended to the
document, and the link's close takes them off. `plot` and `scope` joined
`clausters/session`, so a worker has the visual verbs too. The port was
enough: the `OffscreenCanvas` alternative was not taken. `tests/worker-gui.html`
opens `tests/gui.html`'s panel from a worker, with the hand played on the
canvas the page placed (Chrome and Firefox), and `examples/basics/worker.html`
gained a slider the worker listens to.

### ✅ W34 - The editor in a page *(done 2026-11-15)*

clausters-editor's frontend as a page over the web client: OPFS documents
(create, upload, download), a JavaScript session per worker over `W32` and
`W33`, `Restart` as a new worker with new ports onto the same engine and
GUI host, and `Ctrl+.` running the session's interrupt hook (a `panic`, so
nodes left sounding stop) before terminating the worker. The completions and
help come from the TypeScript language service in a worker of its own. Where
the page lives (beside the web client's examples, or as a second build of
clausters-editor's frontend) is decided when this opens. **Acceptance**: the
desktop editor's JavaScript behaviors (documented on the branch, in the
editor's `docs/javascript.md`) hold in the page: redefinable top-level names,
`import` and `await`, output from timers and promises, an infinite loop
stopped, a restart that clears every name.

**Done.** The page is a second build of clausters-editor's frontend
(`npm run build:web`): the frontend asks what it needs of the program it runs
in through a host (`src/lib/host.ts`), the desktop's mapping onto its Python
session unchanged and the page's (`src/page/`) answering with OPFS documents
behind its own file dialog (create, upload, download, folders), a JavaScript
session in a worker with links to the page's engine and GUI host (the startup
code opens `Session.live(editor.engine)` and `session.gui({ port: editor.gui })`),
and the TypeScript language service in a worker of its own. `Ctrl+.` stops an
awaiting evaluation in place and runs the packages' interrupt hooks; code stuck
in a loop gets its worker terminated and restarted, with the page silencing the
engine. The web client's interrupt hook and books came over from the unmerged
branch with it (`src/editor.ts`, the open-session registry, `dist/books/`), so
the page's viewer shows the client's and the server's books. The desktop runs
Python only; Python in a page is left for its own decision. Recorded in
`docs/decisions.md` ("clausters-editor runs as a page, its JavaScript session
in a worker"); `tests/page.e2e.mjs` of the editor drives the page by keyboard in
Chrome and Firefox over the acceptance and more (a synth on the page's engine,
a window drawn on the page, completions, a file saved), and the editor's
`docs/page.md` is its user documentation.

## The client books from one source *(planned 2026-11-15)*

The two clients are one client in two languages, and their books are not one
book. Read against each other on 2026-11-15, the web client's book is not a
port of the Python one: it lacks whole chapters (Sessions, Defining
instruments, Timelines, Timing models, the GUI built from the model alone,
Bundles), it orders the shared ones differently, and the shared ones are
shorter with other sections (Routines lacks "The clock you did not name",
"Pausing, stopping, rewinding" and "Offline, with the same code"; The
transport lacks four of Python's nine sections; The visual elements is half
of Python's). Nothing says the Python-only chapters (Configuration, the
command line) have no web counterpart, or why. Porting the missing text by
hand would duplicate it, and two copies drift as these did.

### ✅ W35 - One text for both client books *(done 2026-11-15)*

The chapters both clients share are written once and both books are built
from them: still two published books, one per platform, as the documentation
rule asks, each in its own language.

- **A shared source.** The shared chapters live in one directory both
  `SUMMARY.md` files include (`{{#include}}`); what only one client has stays
  in its own book (`components.md` and `platform.md` in the web's,
  `cli.md` and `configuration.md` in Python's), and each book's API reference
  stays generated by its own tool.
- **Code by language.** Every example is a pair of fenced blocks, Python and
  TypeScript, side by side in the source; a preprocessor keeps the book's
  own. A block without its pair fails the build, so "the same calls to the
  same API in the same order" is read in one place instead of across two
  books.
- **Platform prose by marker.** A paragraph only one platform needs (the
  page's gesture before audio, the session in a worker, the configuration
  file, the command line) is marked for its book. A Python-only chapter the
  web lacks says so in the web book, with the reason.
- **Names by table.** An API name inside the prose is written once with a
  marker and spelled per language from a table (`buffer_alloc` /
  `bufferAlloc`, `Session.page` / `Session.live`), the same pairs
  `docs/bindings.md` declares; a name with no spelling fails the build. The
  Python book's `api-links` preprocessor is where the per-book pass already
  runs and is extended, not written again beside it.
- **Migration chapter by chapter**, a small one first to prove the
  preprocessor (Timing models or Patterns), then the order of Python's book.
  Where the two versions of a shared chapter differ, the merged text keeps
  every section either had.

Acceptance: both books build from the shared source through
`scripts/check-docs.sh`; every shared chapter's code blocks are paired; the
web book has every Python chapter, or a stated reason for each it lacks.

Closed with every chapter the two books share in `clients/docs/src/` (the
introduction, getting started, the guide, defs, sessions, the verbs,
routines and clocks, patterns, timelines, timing models, the transport, the
visual elements and the GUI model, the document, form, bundles, reading the
server and the responders); the web book lists them in the Python book's
order and states in its platform chapter why it has no Configuration or
Command line chapter. The gaps the TypeScript examples found are entries of
the plan's "Found by use".

## Future directions: the entries that were done

- ✅ **An engine in a page has no clock, so every meter it reports reads zero**
  *(named 2026-09-15 with the server's `M34`, which is where it became visible:
  the load table joins `/server_status`'s CPU fields in reporting nothing here)*.
  `Instant::now` panics on `wasm32-unknown-unknown`, so the engine's per-block
  CPU meter is compiled out and `server::meters` stamps inertly -- a page can
  ask a native server over WebSocket what its roles cost and cannot ask its own
  engine, which is the one it actually runs. That is also why
  `basics/server_load` has no page twin (`docs/example-parity.md`). The fix is
  not a wasm clock in Rust but a **clock handed down by the host**: the page has
  `performance.now()` and the worklet has `currentTime`, both monotonic, so the
  shape is a function pointer installed at boot (beside the other host doors)
  that `meters::stamp` and the block meter read through, with the native build
  keeping `Instant`. Worth doing with a second reader in mind -- a page that
  wants to know why *its own* engine is late has nothing else to read.

  **Measured 2026-10-07: the fix above cannot be built as written, and what
  can be is a decision.** The engine runs inside the AudioWorklet, so that is
  where a block and the serving turn before it would be bracketed, and a
  worklet's global scope has no clock that can time one. In Chrome 154:

  - `performance` is **undefined** there. The page has `performance.now()`;
    the thread that runs the engine does not.
  - `currentTime` is the audio clock. It does not move inside one `process`
    call, so it says when a block is and nothing about how long it took.
  - `Date.now()` exists and steps by **1 ms**. A block's budget is 1.33 ms (64
    frames at 48 kHz), so no single block can be timed with it: `peakCPU` and
    `late_blocks` have no source at all.
  - Accumulated over many blocks it is a statistical estimate, and it does not
    hold up. A fixed piece of work, timed over a span of 400 repetitions, cost
    about 40 µs; the same work bracketed once a block read as about 125 µs
    over 5789 blocks (a tick caught in 13% of them, where 4% is what 40 µs
    against 1 ms predicts), at 48 kHz and at 44.1 kHz alike. A factor of three,
    and nothing in the page can say which of the two is right — which is the
    one thing a meter must not be.
  - `AudioContext.renderCapacity`, the browser's own load meter and the source
    this should have had, is **absent**. `AudioContext.playbackStats` is
    present: underruns, which is what `late_blocks` approximates, and not
    load.

  Firefox was not measured: a headless probe of it reported nothing.

  What *is* measurable exactly is the work a page does **outside** the
  worklet, where `performance.now()` exists: the NRT jobs the engine hands the
  Worker (`take_delegated` / `finish_delegated`), a Faust compilation, the
  disk streams the host feeds. The elapsed time could come back with each
  result and land in its own row.

  So the open question is no longer how to hand a clock down but **what a
  page's table should say**, and it is not this entry's to settle alone:
  exact rows for `nrt`, `faust` and the disk roles beside an `audio` row that
  still reads zero; underruns from `playbackStats` as `late_blocks`, where a
  browser has them; an `audio` row estimated with `Date.now()` and said to be
  an estimate; or the table as it is, every row zero and documented as such.
  A table half filled reads "idle" on the one row a late engine is asked
  about, which is the argument against the first on its own.

  **Decided 2026-10-07 (the user): the table stays as it is, and reports that
  the information is not available.** No estimate, no half-filled table. What
  was wrong with the table as it was is that it said *zero*, and zero seconds
  reads as an idle engine — so the fix is the reading, not a clock:

  - The server's load table knows whether it has a clock (`Meters::timed`,
    false on `wasm32`). Without one it still **counts** every run and keeps no
    time for it.
  - The replies say so field by field, with OSC **nil** where a measurement
    would be: `uptime` and every `busy` in `/server_load.reply`; `avgCPU`,
    `peakCPU` and `late_blocks` in `/server_status.reply`. `calls` stays, since
    a run is counted and not timed.
  - Both clients hand a nil on as no value — `None` there, `null` here — in
    `Load.busy`, and in `ServerStatus`'s three figures; no `share` is ever
    derived from an untimed reading, and one is no baseline for the next.
    `format_load`/`formatLoad` and the status line print `not available (this
    server cannot time itself)` and keep the counts.

  Nil is a tag the Python decoder did not read (it skipped what it did not
  know, which would have shifted every argument after it); it reads `N` as
  `None` now. Neither client *sends* one, so neither encoder grew a tag.

  Held by the server's own tests of the two replies over an untimed table, by
  one test in each client that walks the same replies to the same lines, and
  by `tests/defs.html`, where the engine a page boots answers `null` for all
  of it and a count of the blocks it ran. `basics/server_load` still has no
  page twin: there is no load in a page to look at.

- ✅ **The score keeps a second history, and nothing joins the two** *(the port
  of `clients/python/PLAN.md`'s entry of the same name, fixed 2026-09-02 in the
  same commit and by the same calls)*. `Score` registers in `Editing.of(score)`
  under the ``"score"`` vocabulary, attaches itself as a participant, records
  each edit as the MEI it produced with the previous one as its inverse, and
  walks the context's pile through `Editing.step`/`Editing.distribute` — so a
  page and a lane in one page have one Ctrl+Z. `JsScore.load` is the wasm half
  of the new core door (`clausters_score_load` natively), declared in
  `docs/bindings.md` like every other pair.

  One spelling is `idiom`: `Adopting` grew `projectLegs`, since TypeScript
  states what a participant must answer where Python asks the object.

- ✅ **An OSC marker dragged in a roll changes the picture and nothing else**
  *(the port of `clients/python/PLAN.md`'s entry of the same name — the gap was
  identical here, which at least made it a shared hole and not a divergence;
  fixed 2026-09-02, in the same commit and by the same calls)*. `NotesDomain`'s
  state is the whole timeline rather than its notes, a marker is an event of the
  same `events` vocabulary, and what an item is as data is written once in
  `seq/timeline.ts`'s `itemData` / `itemFromData` — which the document's
  `timelineMember` reads too, so a marker survives a save here as well.
  **Adding** one is refused with the reason, the host having no way to name it;
  the plan entry for that half is the Python client's, since the missing piece
  is the host's.

  Two spellings are `idiom` and are the only difference: an item the projection
  keeps is matched by a **sorted-key JSON string** where Python compares dicts
  (which are order-independent already), and a note's parameters still travel
  through `plain`'s own `EVENT_KEYS` mapping, which is why the write side hands
  an `Event` over as itself and only a marker through `itemData`.

- ✅ **Who builds `libfaust-wasm`** *(left over from **W7**/**B5**, decided and
  done 2026-08-27)*. The question was whether CI grows an **emsdk** leg or the
  artifact is **fetched** and pinned by digest, and fetching turned out never to
  have been on the table: `@grame/faustwasm` binds the Faust *source* API alone,
  so a box-API def would compile in a window and fail in a tab —
  `faust-wasm-bindings.patch` is why our build exists, and "pinned by digest"
  could only ever pin our own build, which is what a pin file already is.

  **What the delay actually cost was measured, and it was live**: `files` lists
  `dist/`, so a runner with no SDK printed `build.sh`'s two `note: vendor/…
  missing` lines and published a package **with no compiler and no engraver** —
  one that installs, loads and plays, and then cannot compile a def or engrave a
  score. So the release builds both, through `.github/actions/wasm-vendor`
  (restore-or-build, the composite already proven for the two native libraries,
  running the same vendored recipes a maintainer runs), and
  `tools/check-package.mjs` requires them so the silence cannot return — a tree
  without them stays perfectly developable, since nothing in `src/`, the suites
  or the smokes reaches either. The **SDK is pinned too**
  (`third_party/emsdk.pin`, read by both recipes and by the cache key): these
  artifacts are almost all toolchain output, and `emsdk install latest` meant the
  published package was built by whatever resolved that morning. `ci.yml`
  deliberately does not build them (~20 minutes cold, and its smokes reach
  neither). Recorded in `docs/decisions.md` ("The two vendored wasm artifacts are
  built by the release, from three pins").

## Found by use: the entries that were fixed

- ✅ **The GUI sweep vectors stopped at the value ruler, and hide builders
  the web client lacks** *(found 2026-11-28, regenerating the vectors while
  the OSC codec moved to the core)*. `tests/gen-gui-vectors.py` sweeps every
  Python builder's options, and it fails on `valueruler`, whose `rules` is
  required and is not in the generator's `REQUIRED` table, so every run since
  that builder landed has written nothing and `gui-sweep-vectors.json` still
  holds the sweep from before. Given `REQUIRED = {"valueruler": {"rules":
  1}}` it writes 237 more lines, and `tests/gui-parity.test.ts` then fails:
  the web client has no `file_dialog` and no `path_bar` builder, and its
  `valueruler` drops the `color` option the Python builder writes. What is
  open: the generator's table, the builders the web client is missing (or
  the reason each is the Python client's alone, written where the
  non-divergence rule asks), and the vectors regenerated and committed with
  the suite passing.
  *(Fixed 2026-11-29: the generator's `REQUIRED` gives `valueruler` its
  `rules`, and the sweep now holds 523 options over 44 builders. Two of the
  three gaps were the test's, not the client's: the web client has
  `pathBar` and `fileDialog`, and the sweep looked a builder up by its
  Python name only; it now tries the camel-cased name too, and takes
  `path_bar`'s and `file_dialog`'s path and `valueruler`'s `rules` as
  their subject. The third was the client's: the web `valueruler` takes
  `color` now, as the Python one does.)*


- ✅ **A formatter rounds an exact tie differently in the two clients** *(found
  2026-10-07, writing the test for a status with no clock: `4.25` printed
  `4.3% peak` here and `4.2% peak` in the Python client)*. Every record prints
  one line and the two clients are meant to print the same one
  (`tests/info-vectors.json`), but a number formatted to a fixed count of
  decimals is rounded by two rules: Python's `f"{x:.1f}"` rounds the exact
  binary value correctly and takes an exact tie to the **even** digit, while
  `Number.prototype.toFixed` takes a tie to the **larger** one. They differ
  only where the value is exactly halfway — `0.25`, `4.25`, `2.5` at no
  decimals — which a float off the wire seldom is and a test value often is.
  The sites are `formatServerStatus` and `formatLoad`
  (`src/defs/server/options.ts`), and any other formatter that calls
  `toFixed`. The fix is one helper that rounds as the reference client does,
  and it has to decide a tie on the value's exact binary expansion: scaling by
  a power of ten first makes `0.05` look like a tie it is not.

  **Fixed 2026-10-07**, and it was wider than the tie. `src/base/format.ts`
  is the reference client's rounding written in integers: `formatFixed` is
  `f"{x:.Nf}"` and `formatGeneral` is `f"{x:g}"`, both worked on the float's
  own bits (`mantissa * 2^exponent`, as a ratio of big integers), so a tie is
  decided on the exact value and never on a product that already rounded.
  Reading the sites found the second half: `formatNumber`, which every record
  line calls and whose comment said "Python's `%g`", was
  `Number(value.toPrecision(6)).toString()` — the same tie the other way
  (`100000.5` printed `100001` against `100000`), and **no exponent** where
  `%g` writes one, so a control at `1e6` printed `1000000` here and `1e+06`
  there. Both are one function now. The sites: `formatNumber`
  (`defs/info.ts`, and through it the host's widget record), the three
  formatters of `defs/server/options.ts`, and a patch's value caption
  (`defs/patch.ts`, which also writes every digit of a whole number as
  `str(int(f))` does).

  The reference is the language, so that is what the test is against:
  `tests/gen-format-vectors.py` asks Python for 795 values — exact ties in
  both parities, values that only look like ties once scaled, the edges of
  `%g`, zero and its negative, the largest and smallest floats, what is not
  finite, and a seeded spread as doubles and as the float32 a figure off the
  wire is — and `tests/format.test.ts` matches every line. The wording
  vectors gained what they did not cover: controls on a tie and past the
  exponent's edges, and the status and load lines, timed and not, which had
  no vector at all.

  Left as it is, on purpose: `defs/boxes.ts` writes a whole number with
  `toFixed(0)` when it splices one into Faust source. That is `repr`, not a
  record's line, and a whole number is never a tie.

- ✅ **`panels/host.html` promises a native host changes nothing, and its
  bound widgets and meters stop working there** *(found 2026-09-26, checking
  the WebSocket leg by hand)*. The page's comment says that with
  `transport: "ws"` "nothing below this line would change". The scripted
  controls hold to that -- `cutoff` and `amp` come back as `/gui_event` over the
  socket and the page applies them to its own engine. The bound ones do not:
  `freq`'s `/node_set` and the meter view's `/bus_set` go from the host
  straight to *its* audio-server leg, and the meters read a `/bus_stream` from
  that leg too. The engine is in the tab, which no native process can reach,
  so the native window's `freq` changes nothing and "a bus, metered" stays
  still. Deciding first: share one real audio server between the page and
  the host (the page's `Server` over WebSocket, the host with `--server`), or
  keep the tab's engine and have the page say that bound widgets and meters
  need the page's own host.
  **Fixed** by sharing a real server: "drive a native host" attaches the
  page's `Server` to a `clausters --ws` over WebSocket, sends the def there and
  then attaches the host, which is started with `--server` at that server and
  `--shm` at its segment -- a native host reads meters and scopes out of the
  segment, not over `/bus_stream`, which is the browser's path. The page's
  comment gives the two command lines.

- ✅ **`edit(curve)` could not be told the value range** *(found 2026-09-21;
  the finding and the reasoning are one entry in `clients/python/PLAN.md`,
  "Found by use" -- "`edit(curve)` could not be told the value range, so an
  amplitude envelope's zero was unreachable by hand" -- and are not restated
  here)*. This side's half: `PointsEditor` takes a `PointsEditorOptions` with
  `min`/`max`, `PointsView` holds the declared axis as the floor its kept axis
  starts from, and `edit` passes the pair through to the curve alone -- the
  other editors never see it. `examples/editors/edit-env.html` declares
  `[0, 1]`.

- ✅ **`Editor.window` returned the bare id while the handle sat beside it**
  *(found 2026-09-20; the finding and the reasoning are one entry in
  `clients/python/PLAN.md`, "Found by use" -- "`Editor.window` handed back a
  handle in one client and a bare number in the other" -- and are not restated
  here)*. This side's half: the getter returns `windowHandle` rather than
  `windowId`, so `editor.window.widget("play")` reaches a widget passed as
  `extra`, the way the reference client's `editor.window["play"]` does. `id`
  still returns the number. One caller moved (`gui/editing/samples.ts`, a null
  check).

- ✅ **`seq/automation.ts` goes, and `Bpf` comes** *(found 2026-09-20 by the
  user; the finding, the analysis and the decision are one entry in
  `clients/python/PLAN.md`, "Found by use" -- "`seq.Automation` is three things
  fused, and one of them is a second implementation of what the crate already
  plays", and are not restated here)*. This side's half of that pass: `Bpf`
  beside `Env` in `defs/ugens`, interchangeable with it; `seq/automation.ts`
  deleted with its second copy of `clausters.auto_lane`; the `Automation`
  branches out of `play.ts` and `plot.ts` and the import out of
  `gui/editing/points.ts`; the re-exports out of `seq/index.ts` and
  `src/index.ts`; `examples/transport/automation-lane.html` and the sweep of
  `examples/basics/verbs.html` gone, `examples/editors/edit-curve.html` rewritten
  over a `Bpf`; the `Automation` sections and rows out of
  `docs/src/routines-and-clocks.md`, `docs/src/verbs.md` and
  `docs/src/composition.md`; and the vectors `tests/gen-seq-vectors.py` and
  `tests/gen-form-vectors.py` build from one regenerated. It closes in the same
  commit as the Python side, which is what the surface being one means.

- ✅ **One WebSocket test fails only when the whole suite runs** *(found
  2026-09-18, running `./test.sh` after adding the manual ordering verbs; fixed
  the same day, and it was not the test)*.
  `tests/seq-ws.test.ts`, "a timeline on the server's transport follows the
  conductor over the wire", failed two of four full-suite runs today with
  `ReplyTimeout: the server was closed` (from `withServer`'s `close`, so a
  request was still in flight when the test ended), and passed every time it was
  run alone -- 877 ms against the 812 ms it failed at, which is the tell: the
  test is near its own timeout and the full suite, which runs the files
  concurrently, is what pushes it over. Nothing in the change it was found under
  touches timelines or the transport; a run of the same suite without it failed
  nothing, and a later run with it failed nothing either.

  It was written down rather than fixed because the fix looked like a decision:
  raise that test's timeout, cut what it waits for, or stop running the
  server-backed files concurrently with the rest.

  **None of the three was it.** `TransportPlayer.queue` put each step on one
  chain (`this.chain = this.chain.then(work)`) and left the chain unobserved
  until the next `refresh` awaited it. That is right for a **verb**, whose
  caller refreshes -- it is how a refusal reaches the caller rather than the
  console. It is wrong for a **re-cue**, which is queued by `broadcast`, a
  responder callback with no caller at all: when the one that lands while the
  server is closing fails with every request in flight, the rejection had
  nobody, and node reported it as an unhandled rejection against whatever test
  was running. A page would have printed it to the console for the same reason.
  So `queue` now marks the chain observed (`this.chain.catch(() => {})`) while
  leaving the failure on the chain, which is still where `refresh` finds it;
  `tests/timeline-transport.test.ts` pins both halves at once -- no unhandled
  rejection, and the next `refresh` still rejects.

  **What it is worth keeping** is not the bug: it is that an intermittent
  failure in a suite is worth one run of the file alone (877 ms, passing) and
  one of the suite without the change (nothing failing) before it is filed as
  flaky. Both readings were right and neither was the cause, and the entry that
  said "the test is near its own timeout" was wrong about a test that has never
  been slow.

- ✅ **The GuiDef sweep vectors are stale, and regenerated they show `waveform`
  disagreeing on two loudness options** *(found 2026-09-17, regenerating every
  parity vector after the timeline work; fixed 2026-09-18)*.
  `tests/gen-gui-vectors.py` writes entries the committed
  `tests/gui-sweep-vectors.json` does not have: the
  `scope` and `signal` builders' `loudness_target`, `loudness_scale`,
  `loudness_ruler` and `loudness_stats`, and the same for `waveform`. With the
  file regenerated, `gui-parity.test.ts` fails two cases,
  `waveform(loudness_ruler)` and `waveform(loudness_stats)`: this client's
  `waveform` emits `loudness_ruler: 1` / `loudness_stats: 1` on the tree and the
  Python client's does not, while `scope` and `signal` agree. Which one is right
  is not decided; the fix is that one, in the lagging client, and the
  regenerated vectors committed with it. The committed file was left as it was,
  so the suite passes today only because it is stale.

  **The lagging client was Python, and the code said so**: `waveform` declared
  `loudness_ruler` and `loudness_stats` as keywords and then forwarded neither
  — its tail flagged `overlay` and `fills` one `if` at a time, where `scope`
  and `signal` run the whole pair through a flag loop, and the two options fell
  through the gap that third spelling left. So the option was accepted and
  silently dropped, which is the worst of the three ways to be missing a prop:
  the caller sees no error and no ruler. `waveform` now flags the four together,
  the vectors are regenerated and committed, and the sweep fails again when a
  surface drifts rather than when somebody remembers to regenerate it.

- ✅ **The page suite is one browser, and the second one found a defect it had
  been passing over** *(found 2026-09-16: the user opened
  `examples/basics/group-order.html` in Firefox and got `Uncaught (in promise)
  DOMException: Can't close an AudioContext twice` -- the fix is below, the gap
  is that nothing here would have found it)*. `test.sh` runs every acceptance
  page under one headless Chrome. That is the right default -- a second browser
  doubles the slowest part of the suite -- and it is not free: the two engines
  disagree about what an API **refuses**, so a page that is wrong everywhere
  passes here whenever Chrome is the lenient one. Two known instances now, and
  they are the same shape: the wheel's units (recorded above, and answered with
  a page a person opens by hand) and closing an `AudioContext` twice, which
  Firefox throws on and Chrome shrugs at.

  What to do about it is a decision, not typing, which is why this is written
  rather than fixed. The cheap half is a **rule for the pages**: assert the
  *mechanism* rather than the absence of an exception -- `defs.html` now checks
  that two concurrent closes are one promise, which fails in either browser,
  where "it did not throw" only fails in one. The expensive half is a second
  browser in the suite, and it is worth pricing rather than assuming: a
  Firefox-only pass over the same pages, run by hand before a release the way
  the feature matrix is, would probably do.

  **Decided 2026-10-01 with the user, and done.** Priced first: the suite is
  about 128 s, 42 of them node and 85 the 26 pages, so a second browser is
  +65 % on every run -- too much for a step repeated many times a day.
  Development stays on Chrome; `./test.sh --browsers chrome,firefox` runs the
  pages once per browser and is **required before a release** (the
  `release-versioning` skill's procedure, `docs/contributing.md`, CLAUDE.md)
  and run on request otherwise. The harness is portable: each browser's
  profile is made in the package (`browser-profiles/`, git-ignored), which a
  confined install (a snap, a flatpak) can read where it cannot read the
  system temp directory, and a system without `setsid` reaps the browser by
  its pid. The first passes found two things Chrome had been passing over: a
  component announced `clausters-ready` before its canvas had its size --
  Firefox delivers the first `ResizeObserver` callback after the event, so
  the host drew its first frames at 1x1 and the page saw 1x1 four runs in six
  -- fixed in the component, which measures once before the event; and
  `disk.html` waited a fixed 1.2 s for a disk stream to start, which a
  browser under load missed, so it now waits for the sound, up to a bound.
  The rule for the pages -- assert the mechanism, not the absence of an
  exception -- stands as written above.

- ✅ **A handle whose server stopped keeps a dead carrier, and this client had
  no way to reopen one** *(the twin of the fix made in `clients/python/PLAN.md`
  on 2026-09-15, named the same day and fixed the day after, when the user
  asked for it: step through it and fix what persists in the web client)*.
  `openCarrier` returned `this.conn` whenever it was set, and nothing ever
  cleared it -- so after `quit()` (which closes the page engine's
  `AudioContext`) a later `boot()` or `attach()` handed back the dead one, and
  every request failed the way the reference client's did before its fix: a
  timeout naming the command, then nothing. `close()` had the same shape from
  the other side, leaving a stopped receiving door on a carrier it kept.

  **Why it was not the same one-line change**, and what it became instead. In
  Python an interface knows how to reconnect -- it holds a host and a port --
  so dropping the connection is enough. A `Connection` here does not: it is an
  object, sometimes built by the caller and handed to the constructor, and
  reopening one is not something a `Server` can do in general. So the fix is an
  **ownership rule plus a capability**, and it is sharper than the reference's:

  - `Connection.gone?()` -- optional, asked not required, the same posture the
    Python event loop takes to a source's `gone`. A `WsConnection` answers from
    its socket's `readyState`, the in-page carrier from its engine's
    `AudioContext.state`, a score leaves it out and is assumed live. It exists
    because **a send cannot find this out**: a closed socket takes a packet and
    drops it, a dead context takes one into a worklet nobody renders.
  - `Server.openedCarrier` -- whether the carrier is one this handle opened or
    one it was lent, which is the class's own ownership rule applied to the
    carrier. `dropCarrier()` replaces what it opened (and lets go of the engine
    with it, so `Server.engine` never hands a second handle a closed one) and
    leaves a lent one exactly as it was.
  - `boot`/`attach` ask `gone?()` before reusing a kept carrier: a handle
    replaces its own, and one built around a carrier that has since closed is
    told so plainly instead of timing out. They also re-arm the receiving door
    when a `close()` left the carrier without one.

  `quit()` drops the carrier, so `boot()` on the next line works -- which is
  the reported sequence, and it is now the last phase of `tests/defs.html`:
  quit, re-boot, `status()` and `queryInfo()`, verified to fail on the build
  without the fix (`FAIL: quit kept naming a closed engine`) rather than only
  to pass with it. The other half of the Python fix, waiting for the process
  to exit, has no twin by nature: a page launches no process.

- ✅ **Two playback fixes never crossed over, and the page was the older
  program** *(found 2026-09-11 while porting a third; fixed the same day)*.
  `handPorts` (a curve owns the port it names, so the hand does not write it)
  and `staysPut` (a clip that changed track is made again, not set) were
  written in Python and left there, so the page went on taking automations back
  with a plain set on every edit and leaving a dragged box sounding through the
  track it came from. Neither is a platform difference and neither shows in a
  build: the two files simply drifted. Both are now module functions of the
  same names, doing the same thing in the same place.

- ✅ **A page spelled with an underscore had no twin at all** *(found and fixed
  2026-09-05)*. `views/tempo_ruler.html` was named the way its script is, and a
  pair is found by path with `_` becoming `-`, so the audit saw two examples
  with no counterpart rather than one pair — and reported it as two missing
  twins, which reads like a gap in the port instead of a typo in a filename.
  Renamed to `views/tempo-ruler.html`; the pair then differed by one call, the
  map's `dumps` against `dump` — declared an idiom row at first and then fixed
  properly, by renaming the Python client to the `dump`/`load` every other
  layer already used (`docs/decisions.md`).

- ✅ **Every page opened in a browser, and what that turned up** *(done
  2026-09-05)*. The pair audit reads what a page **calls**; it cannot say
  whether the page runs. Driving all 80 of them under headless Chrome — open,
  press every button in the order they are laid out, read the page's own log and
  the console — found eleven that did not, and nothing about them was visible to
  a reader:

  - **`registry_new` / `__wbindgen_free` / `scheduler_new` of `undefined`** in
    eight pages: they reach the core before anything has fetched it. A `Session`
    verb and `Server.boot`/`attach` await `loadCore` for you; a page that boots a
    bare `GuiHost`, engraves a `Score` or builds a `Timeline` first does not, and
    the failure named a wasm-bindgen symbol instead of the missing line. The
    pages await it now, and `requireCore` — the guard written for exactly this,
    and until now wired only into `time.ts` and `rand.ts` — is on all five
    `Registry` constructions, so the message names the verb and the fix. The
    guide's claim that "`boot()` and `attach()` load it themselves" was true of
    the audio `Server` only, and is now written as the list it actually is.
  - **`chans` imported from the wrong module** (`basics/multichannel`): the page
    did not load at all.
  - **A truthy `{}`** (`views/take`): the read-out on the application clock
    guarded a selection the way the script does, but an empty selection is falsy
    in Python and truthy here, so the routine threw on its first tick and was
    dropped.
  - **Arity taken for keywords** in two pages: `Bus.control({ server })` put the
    options where `channels` goes and `fft(src, { fftSize })` where `active`
    does. The script writes both as keyword arguments, which is why neither read
    as wrong.
  - **`session.play(take)` on a buffer** (`editors/edit-samples`, and its script
    with it): `Session.play` is the pattern verb in **both** clients — the free
    `play` is the one that sounds a buffer through the stock reader. The same
    wrong call in both languages, which is what a faithful port looks like when
    the call itself was never run.
  - **A transport join that answered itself** (`io/responders`): a script's
    receiver is a second socket, so the reply to its own `/transport_query` never
    reaches the responder; a page has one carrier, so it did, and re-aligned
    forever.
  - **A double `close`** — `Session.close` closes the server it owns, which now
    quits the engine it booted, and then the engine: the second
    `AudioContext.close()` threw. The engine's `close` is idempotent now.

  The one page that still reports an error under the sweep is `panels/host`,
  which offers a button that attaches to a `clausters-gui --ws` host: nothing is
  listening, and that is the page working. The engine panic the sweep also found
  is the server's and is written in the `crates/clausters-server/PLAN.md`.

- ✅ **A page cannot write a Faust constant that is *real* and integral**
  *(found 2026-08-27 porting the box API, measured and closed the same day)*. A def builder's numeric constant
  travels as a bare JSON number, and the server reads it back with
  `serde_json`: an integral one becomes a Faust **int**, anything else a
  **real** (`crates/clausters-server/src/faust/boxes.rs`, `number_box`; the signal schema does the
  same). Python distinguishes them by the literal's type — `box(2)` is `int 2`
  and `box(2.0)` is `real 2.0` — and JavaScript has one number type, so `2.0`
  *is* `2` by the time `boxes.box`/`signals.signal` sees it and a page can only
  say the int.

  **It is older than the box API**: `signals.ts` has had it since W1, unwritten
  down, and porting `boxes.ts` is only where it was noticed. The parity vectors
  cannot catch it either — they are compared as parsed JSON, where `2.0` and
  `2` are the same value — which is worth knowing about what those vectors
  prove.

  **Measured, and it costs nothing**, which is what closed it: compiling both
  spellings of every operator that could care (`faust -lang c`, the pinned
  compiler) says the constant's type never decides a value. `/` is real
  whatever its operands are, so there is no integer division to fall into; any
  real operand promotes the whole expression, so a constant against an audio
  signal is the same either way; where int is *required* (a table index, `@`,
  `select2`, the bitwise family) a real is cast down silently, so the int a
  page emits is the one those wanted. What is left is the operator pair chosen
  by type against an *int* signal — `%`, `min`, `max`, the comparisons — and
  both members compute the same number for an integral constant, diverging only
  past 2^24, where the exact one is the int.

  **So no `real()` builder**, which would have been a name in one client the
  other has no use for. The spelling already exists in a verb both clients
  have: `asfloat`. `box(2).asfloat()` is Faust's `float(2)`, folded to `2.0f`,
  and `int(x) % float(4)` compiles byte-identically to `int(x) % 4.0` — so the
  reference client's `box(2.0)` has an exact page-side equivalent after all.
  Written in `docs/src/platform.md`, in `boxes.box`'s own doc comment, and
  recorded in `docs/decisions.md` ("A page has one number type, and Faust's
  promotion makes that cost nothing").

- ✅ **`Buffer.fromSamples` empties the array it is given** *(found and fixed
  2026-08-26, writing a `/buffer_write` round trip)*. The in-page carrier's `bufferLoad`
  posts the samples to the worklet with `samples.buffer` in the **transfer
  list** (`src/engine/loader.ts`), so the caller's `Float32Array` comes back
  detached: reading it afterwards throws `Cannot perform Construct on a detached
  ArrayBuffer`, and a view taken of it earlier silently reads zero length. The
  failure lands wherever the array is next touched, never at the call that took
  it.

  **The reference client does not do this** — a numpy array handed to
  `Buffer.from_samples` is still there afterwards — so it is a divergence and
  not a browser limit, which is why it is here rather than on
  `docs/src/platform.md`.

  **It is a copy at the boundary**, and the `{consume: true}` option this entry
  floated was the wrong idea: it would be a knob the Python client has no
  counterpart for, which is a surface one client has and the other does not —
  the thing the non-divergence rule exists to stop — bought to save a copy the
  socket carrier pays anyway. `fromSamples` slices, `Connection.bulkLoad` says
  in as many words that it consumes what it is handed, and `Buffer.load` still
  passes it an array built for the call, so the fast path is exactly where it
  always was.

  Worth naming: this was **also an inconsistency inside one client**. The socket
  path goes through `setSamples`' blob runs, which copy, so the same call left
  the array alone over a socket and emptied it in a page.

  `tests/nrt.html` asserts the array survives, and it is asserted rather than
  commented because a detached array **does not throw when it is read** — its
  length is 0 and every element is `undefined`, so nothing downstream reports
  it. Checked the way a regression test has to be: it fails without the fix.

- ✅ **A clock could not be locked to a server without spelling the two steps**
  *(found 2026-08-25, porting `transport/conductor.py`; fixed the same day)*.
  The reference client has `TempoClock.lock_to(server)` — one verb, idempotent,
  graceful when no master answers — and `Session.lock_to_server` is the
  session-wide spelling of it. Here only the session verb existed, so a page
  driving a **bare** clock (which is exactly what a conductor's followers do)
  had to write `clock.timebase = await server.sampleTimebase()` and know that
  this is what locking means. `TempoClock.lockTo(server, timeout?)` and
  `unlock()` are here now, with `Session.lockToServer` calling the first, so
  there is one implementation and the session verb is what it always claimed to
  be — a spelling.

- ✅ **`Server.open`, and `GuiHost.page`/`connect`, were the reference client's
  verbs merged and renamed** *(found 2026-08-25 when the user asked what `open` was doing
  beside `boot` and `attach`; fixed the same day)*. No client had all three:
  the reference has a cheap constructor plus `boot()` (start the process),
  `attach()` (reach one already running, verify, reconcile) and `reconcile()`;
  this one had only `Server.open(connection, …)`, which was the constructor,
  `attach` and `reconcile` merged and renamed — with `attach`'s **refusal** made
  opt-in (`verify`), so a page talking to nothing carried on by default where
  the reference raises.

  It is the four verbs now, and the pairs read as pairs:

  - `new Server(connection)` **reaches nothing**, as there. The carrier comes in
    already built (`await pageConnection()`, `await WsConnection.open(url)`),
    which is the one shape that cannot be shared: opening a carrier is
    asynchronous in a browser and a constructor cannot await. That, and only
    that, is `idiom` here.
  - `boot()` brings up what the carrier points at, and **what that means is the
    carrier's to say** — the same sentence the reference client's `boot` is
    written with. `pageConnection` boots by starting its audio (an
    `AudioContext` is created suspended, so this is the resume a gesture pays
    for), a `ScoreConnection` has nothing to start and boots as a no-op, and a
    WebSocket refuses and names `attach`, because a tab starts nothing on
    another machine. `Connection.boot?()`/`quit?()` is where that lives.
  - `attach()` verifies, always. Not a flag: it is what the verb is for.
  - `reconcile()` has its own door, and both verbs call it.
  - `quit()` is `boot`'s pair and now finishes the job on a carrier whose server
    is not a process listening for `/server_quit`: the page's engine *is* the
    server, so quitting it closes it. `close()` stays the other end — this
    handle lets go and the server stands.

  Twenty-three pages and every suite moved with it, and the two-carrier examples
  (`basics/synth`, `transport/sequencing`) now show the pair being *chosen*,
  which is the thing they were always about. `SessionOptions.verify` is gone:
  `Session.page` boots and `Session.connect` attaches, so refusing silence is
  no longer something a caller has to ask for.

  **The same defect sat one layer up**, and went with it: `GuiHost.page()` and
  `GuiHost.connect(url)` were static factories where the reference client has
  `boot()` and `attach()` on a handle. They are those verbs now, over a carrier
  the constructor already took — `new GuiHost(await pageGuiConnection()).boot()`
  for this page's wasm host, `new GuiHost(await WsConnection.open(url)).attach()`
  for a `clausters-gui --ws`. `boot` refuses a socket and names `attach`;
  `attach` verifies with a `/gui_query` for an id nobody defined, since a host
  that is up answers it and one that is not answers nothing. The page carrier
  carries the surface it goes to (`PageGuiConnection.gui`, declared in
  `gui/page.ts` where everything the DOM is lives), which is how `boot` knows it
  is driving a host in this document and where its canvases come from.

- ✅ **Opening a server did not adopt it, so the ambient verbs had nothing to
  resolve** *(found 2026-08-25, porting `hello_note.py`; fixed the same day)*.
  The reference client's `Server.boot()` and `Server.attach()` both take
  `adopt_default=True` and claim the default session's slot when it is free —
  which is what makes `Server().boot()` followed by a bare `play(Event(...))`
  the first example a reader ever runs. Here `Server.open` claimed nothing, so
  the same two lines ended in *"no server to play on: open one with
  Session.page() or Session.connect(url)"* — advice that names two verbs the
  reader did not want, for a server they had just opened.

  `Server.open` adopts first-wins now, with the same opt-out under the name the
  language gives it (`adoptDefault`). Both places that open a carrier *without*
  it being the reader's act of opening a server pass `false`, exactly as
  `Session.live` does there: `Session.nrt` (an offline score has no business
  being the page's default) and `Session.over`, since a session is **asked** for
  the slot with `adoptDefault()` rather than taking it by being constructed.

  It went unnoticed because no page did it: every example opened a `Session`
  first, which resolves through its own field. That is precisely what a port of
  the *simplest* example turns up, and the reason W16 is worth the effort beyond
  the pages themselves.

- ✅ **A running clock resumes what it is handed inside `play`, where the
  reference client's returns first** *(found 2026-08-25, writing `Routine.run`;
  fixed 2026-08-26)*.
  `TempoClock.sched` ends in `pump()`, and an item due now is resumed there —
  so `play()` on a started clock runs the routine's first pass **before it
  returns**. The Python clock pushes and lets its own thread pick the routine
  up, so `play()` returns first. Reproduced side by side: a routine printing on
  its first resume, with `print("after play() returned")` under the call, orders
  the two lines the other way round in each client.

  It is not a page's price for having one thread. The wake could be deferred to
  the ticker (a 0-delay tick) or to a microtask, and either would restore the
  reference ordering; both are changes to the driver, and every clock test drives
  it synchronously through a `ManualTicker`, so the choice is what the manual
  harness then has to await. That is why this is written down rather than fixed
  under a milestone about names.

  What it costs today, exactly: `Routine.run(function* () { ... melody ... })`
  cannot read its own binding on the first pass — the Python idiom the shortcut
  is *for*, since there the same call reads as a decorator. Its doc comment says
  so and points here.

  **Fixed with the microtask**, on the user's rule that the choice is whatever
  is cheapest *without adding anything to the user's API*: `play(routine)` is
  unchanged, and when a scheduling call defers its own pump is an implementation
  detail of this language. `sched`/`schedAbs` end in `wakeSoon`, which queues
  the pump and returns; inside a wake it does nothing, since `pump`'s loop
  re-reads the queue before it sleeps. Deliberately **not** the ticker: an item
  with no wait left is due, and making it wait for a tick would be saying it is
  not. And not a worker either — the pacing already lives in one
  (`workerTicker`); what cannot move off the page thread is the *resume*, since
  a routine closes over page objects a worker cannot be handed.

  **The cost was the harness, as predicted, and it landed in one place per
  file**: `tests/flush.ts` is the one thing a hand-driven test now awaits, and
  each file's `run(seconds)` awaits it once at the top, so about sixty tests
  changed by a keyword and an `await` rather than in their substance. Two tests
  changed in substance, and both were asserting the old order: the default
  session's bare `Routine.play()` now asserts that the first pass is *not* on
  that call's stack and then awaits it.

  **And it turned up a divergence underneath**: `Timeline.fromPattern` bounced a
  pattern by building a `manualTicker` and driving it by hand, where the Python
  one queues the pattern on an unstarted clock and calls `clock.render(dur)` —
  the offline drive that exists for exactly this and that walks the queue
  itself. Two programs producing a similar result by different calls, which is
  what the non-divergence rule names. It calls `render` now, in Python's order,
  and the deferral cannot reach it. What that dropped is a TS-only guard (a
  step cap that threw "the pattern did not end — pass { dur }"); an unbounded
  bounce of an endless pattern now hangs in both clients, identically, and the
  entry below carries the question of whether either should refuse it.

- ✅ **An unbounded bounce of an endless pattern hangs, in both clients**
  *(named and fixed 2026-08-26, the entry above having removed the one client's
  guard for being one client's)*. `Timeline.fromPattern(p)` with no `dur` over
  an endless pattern never returned, here or in Python.

  **Where the guard went, and the two places it could not go.** Not inside the
  recorder, which is where it looks like it belongs: a routine that raises
  **loses its own place and nothing else** — the clock catches it by design, so
  it can go on driving every other routine — so a guard there is swallowed and
  the bounce returns a short timeline instead of refusing. (Found by writing
  it that way first; the Python test failed with the traceback printed and the
  call returning normally.) And not in `render`'s default, because a long
  offline render of a real score is exactly the thing that is meant to run for
  a very long time.

  So `render` gained an **optional** bound on resumes — `max_steps` /
  `{ maxSteps }`, defaulting to none — for the caller who knows its source
  might never end, and `fromPattern` passes it whenever no `dur` was given,
  re-raising in its own terms ("the pattern did not end after N events — pass
  `dur=` to bound an endless one"). The number is the caller's too
  (`max_events` / `maxEvents`, `MAX_BOUNCED_EVENTS` = 1,000,000 by default),
  which is what makes it **testable**: the test proves the refusal at 32 events
  rather than recording a million. Both clients, same commit, same message.

- ✅ **The operator vocabulary had no home, so the class trees differed**
  *(found 2026-08-24, adding the range maps to both clients and having to
  decide where the TypeScript ones could go; fixed the same day)*. Python
  overloads `+ - * /`, so its operator base is a neutral `AbstractObject` in
  `base/absobject.py`, and every expression family hangs off it: the UGen
  graph, the Faust one, the per-bin `PvExpr`. TypeScript has no overloading, so
  the equivalent is a class **full of methods** — and that class had never been
  given a home: it was written inside `defs/ugens/graph.ts` and called
  `SynthExpr`, so `PvExpr`, which wants exactly the same vocabulary per bin,
  extended the UGen module to get it. Nothing was wrong with the *surface*; the
  two trees differed because of where the code happened to live, which is the
  kind of asymmetry that decides the next question wrongly.

  It decided one immediately: a range map is a method that composes a
  `RangeMapUGen`, so putting the six on `SynthExpr` would have given `PvExpr` a
  `.linexp()` that Python's has not — a divergence created by the shape of the
  file. That is what `GraphExpr` was for when the maps landed, and it is gone
  now.

  **`base/absobject.ts` is the home, `AbstractObject` the name it already has
  in the other client**, beside the value functions that compute the same
  operators. `PvExpr` extends it directly; `SynthExpr` means the UGen-graph
  branch again and carries what only that branch has. The one thing a typed
  language needs here and an untyped one does not is `Fan` — which operand kind
  fans a result out and into what (a channel list in the graph, nothing per
  bin) — kept as one type because the pair only ever travels together. No
  surface moved and no emitted spec changed, which the parity vectors say
  without being touched.

- ✅ **The composer example was a second program, not the same one in another
  language** *(found 2026-08-22, when the user asked why the two examples were
  not identical after the curve was fixed in one and not the other)*. The
  arrangement matched lane for lane, which is what the earlier pass fixed — but
  everything around it had been improvised: the page assembled `engine()`,
  `Server.open(pageConnection())` and a bare `TempoClock` where the script opens
  **one `Session`**; it bounced its takes through the free `render()` instead of
  an **offline session**; it called `editor.render(...)` where the script calls
  `editor.play(...)`, so the transport parked at the end read as a dead button
  with no rewind; it had no `status` label, so a press reported to a log below
  the window instead of *in* it; and it never located the cursor at the top. The
  page now makes the same calls in the same order (`Session.page` is this
  client's `live`), and the **one** line it cannot share is named where it sits:
  a tab has no folder, so the bounce is installed with `Buffer.fromSamples`
  where the script writes a WAV and loads it with `Buffer.read`. That difference
  is a real gap in both directions and is written down as one (`crates/clausters-server/PLAN.md`,
  W24) rather than settled by an example.

- ✅ **The document writer took every wrapped object for a preserved node**
  *(found 2026-08-22 chasing the curve that would not edit, and the more serious
  of the two)*. `preserved()` asks whether a base `Element` is holding a **raw
  document node** — the format's own rule that what a writer does not understand
  it preserves. The Python client spells that `isinstance(element.wraps, dict)`;
  this one spelled it `typeof wraps === "object"`, which is true of *every*
  instance there is. So a base `Element` wrapping an `Automation` — the
  arrangement's own way of holding a curve — was written out as the
  automation's **fields** (`levels`, `times`, `buf`, `bus`, …) instead of as the
  `generator` node with its break-points, and the two clients wrote **different
  documents for one composition**. Downstream: `leafConfig` answered `{}`, so
  the editor's curve edit was refused by the crate with "this body holds no
  configuration" — while `applyPoints` still reported success, changed nothing
  and left no undo behind. Fixed by testing for a **plain** object (its
  prototype is `Object.prototype` or null), and the parity suite gained the case
  that would have caught it: `gen-form-vectors.py` had no `Automation` in any of
  its five compositions, which is the whole reason a divergence in the document
  format survived a suite built to compare documents.

- ✅ **A curve edit named the clip that drew it instead of the leaf that carries
  it** *(found the same day, in both clients)*. `applyPoints` addressed its
  `configure` intent to `placed.member.element` — which for a layered clip is
  the **aggregate**, not the member holding the `Automation`. `automationOf`
  descends into a simultaneous aggregate, so the curve was found and the sound
  followed, but an aggregate is not a leaf: the intent replaced an empty
  configuration, the crate had nowhere to keep the points, and the edit reported
  success with nothing changed and nothing to undo. The notes route had had
  `rollOwner` for exactly this since it was written; the curve route never grew
  its mirror. Now it has one (`curveOwner`/`_curve_owner`), and both clients
  carry the test.

- ✅ **A clip's curve body drew nothing — in every client.** A `clip` carrying
  `points` laid out as an empty rectangle: the automation lane of the multitrack
  editor, in a page *and* in a native window. `Element::draw_body` defaults to
  drawing nothing and `Curve` never overrode it, so the body was built
  (`clip_bodies`), placed (the layout test asserts it) and collected for the
  pass — which then called a method that painted nothing. What hid it for so
  long is that every test drove `Curve::draw` with a `TimeSpace`, the
  *standalone* door taking its body-shaped branch, and the two doors are only
  the same when something connects them. Found by porting the editor and
  comparing the two clients' screens side by side; fixed in
  `crates/clausters-gui/src/host/elements/curve.rs`, pinned by
  `a_clip_body_draws_the_line`, which goes through the body door.

- ✅ **A page can follow a take while it records** *(shipped 2026-08-19 with the core's `write_buckets` door, closing the GUI plan's "A page cannot fold a streamed overview into the picture it holds")*. `data.RecordingStream` is the receiving end of `/buffer_stream`: one `Peaks` per take, allocated at the buffer's full length and empty, each report folded in through `Peaks.writeBuckets` (the core's own door, so nothing is measured on this side) with `written` saying how far the reports have got. `tests/recording.html` is the acceptance and it asserts the claim rather than the mechanism — a take recorded by the in-page engine, followed while it fills, and then compared **column for column** against a pyramid built from the samples read back. The two limits are the wire's and are documented as such: the summary is the resolution (zoomed inside a bucket the picture is that bucket), and the server keeps one buffer subscription per client, so on a page a script's stream and the GUI host's `fills` view cancel each other.

- ✅ **The wheel had no instrument, so its calibration was a guess**
  *(added 2026-08-21, taking the GUI plan's "The wheel zooms faster in a page
  than in a window")*. What one notch reports is neither a constant nor the same
  in two browsers — Firefox sends `DOM_DELTA_LINE` with the viewer's own scroll
  preference as the count, Chrome sends `DOM_DELTA_PIXEL` with about a hundred
  CSS pixels, and winit multiplies a pixel report by the window's scale factor
  before the host sees it — so the host's `Wheel::BROWSER` cannot be written
  without a browser. `tests/wheel.html` is that browser: three facts, no wasm,
  no engine, no server, open it and turn the wheel.

  It is the one page in `tests/` deliberately **outside** `test.sh`'s `run_page`
  list, and the list says so rather than leaving the absence to be read as an
  oversight: it needs a hand and has no verdict to beacon. It stays in the tree
  because the figure is per browser and per machine, so it is asked again rather
  than once: Firefox 153 answered 6 lines a notch, Chrome 151 answered 120 CSS
  pixels, on the same machine and the same day.

  **The page's own arithmetic was wrong first time out**, which is worth keeping
  because it is the kind of error a measuring instrument hides rather than
  announces: it divided a pixel report by `devicePixelRatio` and reported 80
  where the answer was 120. `deltaY` is already in CSS pixels, and the ratio
  belongs to undoing winit's conversion to physical ones — which the *host*
  does, not the page. The two cancel. Read wrongly it even reversed the sign of
  the error, showing a notch as short when it was long.

- ✅ **A bulk read of more than one chunk gets no reply on the in-page carrier** *(found 2026-08-19 writing `tests/recording.html`, which reads a take back to compare it: `buffer.getSamples()` over 25 600 frames raised `ReplyTimeout: no reply to /buffer_getRange within 5s`, while the same call with `{ chunk: 4096 }` returned every sample)*. So it is not the size of the buffer but the size of one **request**: the chunk `getSamples` picks by default (`server.bulkChunk()`, the server's own maximum) produces a reply the page's ring does not deliver, silently — no `/fail`, no partial, just nothing. The test works around it by naming a chunk, which is what makes the workaround visible; what it means for an ordinary page is that reading a buffer of any size fails by default and works when a number nobody should have to know is passed. Worth taking with the next thing that touches the carrier's framing: either the ring's frame limit is what `bulkChunk` should answer, or the reply has to be split where it is written.

  **The mechanism is no longer a guess** *(2026-08-20, from the GUI host hitting the same wall)*: the server drops a reply whose ring has no room — deliberately, "backpressure, not loss ... all we can do without blocking the server" — and the ring is 64 KiB. So the loss is by design and every reader over the carrier owes itself the arithmetic. The host now does the first of the two fixes named above for its *own* requests: it sizes a chunk so several fit the ring, bounds how many it has in flight, and asks again for what never came back. This entry is the same reasoning applied to `bulkChunk`, which is the number a *user* of the client gets handed.

  **Fixed 2026-08-21 by giving the carrier the answer**, which is what the
  reference client had and this one did not: `Connection.stream` is the port of
  `OscInterface.stream` — whether a packet on this carrier is free of the
  ceiling one delivery imposes. A `WsConnection` frames its own packets and says
  `true`; `pageConnection` is the 64 KiB ring and says `false`. `bulkChunk` reads
  that and nothing else, so a page keeps the classic 1024 and a socket keeps the
  server's frame ceiling, and `getSamples()` over a take of any size now works
  without being handed a number. It is a capability rather than a list of carrier
  types in `Server` for the same reason it is one there: a carrier that module
  never heard of answers the question for itself, which is what
  `tests/server-open.test.ts` asserts against the reference client's own
  `test_bulk_chunk_reads_the_carrier_capability_not_its_type`.
  `tests/recording.html` reads its take back with no `chunk`, so the workaround
  that made the defect visible is gone rather than left as an idiom.

- ✅ **The bundle vectors were frozen against a prop name that had been renamed** *(found 2026-08-17 by re-running every generator while taking a change in the document format, which is the rule the packages-move-together section states and is the only thing that would have found this)*. `bundle-vectors.json` still carried `"layout": "col"` on a `layout` widget, from before the prop became `flow` in both clients' builders. The vector is generated from the Python builders and compared against this client's, so it had been describing a bundle neither client writes any more. Regenerated with nothing else in the commit, since it predates the work that found it.

- ✅ **The UGen builders are verified against the server on the Python side and against nothing here** *(fixed 2026-08-16, the day it was found)* *(found 2026-08-16, when the Python contrast test caught eleven kinds whose builder no longer matched the wire — and every one of them had been ported to TypeScript with the same defect, unnoticed)*. `clients/python/tests/test_session.py::test_ugen_catalog_matches_the_python_callables` asks a running server for `/ugen_query` and asserts, kind by kind, that each builder's parameter **names and defaults** are the server's own, with a declared exception list for the kinds whose signature cannot line up (variadic tails, static fields) that is itself asserted exact. There is no such test here, and the failure it catches is invisible to every other check — though it is worth being exact about **what** it catches, because the eleven were not wrong defs. Each builder assembles its wire list by hand (`new Ugen("BufDelayC", [bufnum, chan, signal, delaytime])`), so what they emitted was correct and what they sounded like was right. What was wrong was the **signature**: the parameter a caller reads and names. Two things depend on that and nothing else does — the patcher's Def view labels a box's inlets with the builder's parameter names, position by position (`ugen_input_names`, `defs/patch.py`), so a misaligned builder mislabels three inlets out of four; and a default that disagrees with the server's means the two disagree about what "left alone" means, in a UI reading `/ugen_query` beside a call that reads the builder. Neither is caught by a compiler, a def compile or an ear, which is exactly why it needs a test rather than attention.

  It is not a port of the Python test — that one reads signatures with `inspect` and maps a callable to its kind by parsing the `Ugen("Kind", ...)` literal out of the source. The TypeScript equivalent has the same two halves available: the emitted `Ugen.kind` and `Ugen.inputs` are readable by **calling** each builder with a sentinel per required parameter, which contrasts the *emitted list* rather than the signature and needs no AST at all. The exception list would then be about defaults only, since a sentinel marks every slot the caller had to fill.

  **What shipped** *(2026-08-16)*. `tests/ugen-catalog.test.ts`, against `ugen-vectors.json` — the odd generator of the set, frozen from the **server's** `/ugen_query` rather than from the Python client, because here the server is the reference and not a peer. The sentinel plan above was not needed: `Function.prototype.toString()` under node's type stripping still carries parameter names *and* defaults, so the contrast reads the signature after all, exactly as the Python one does. A destructured parameter or one defaulting to `{}` is an options object and ends the positional contrast — but only for a kind declaring a departing tail, so an undeclared `{}` cannot quietly truncate the check. Four declared lists (no builder / trailing tail / signature differs / aliased name) carry a reason each and are asserted exact by a second test.

  **It found three things on its first run.** Ten builders spelled the wire's `trig` as `trigger`; `TransportPos` had no builder at all (T5 reached the server, the Python client and the reference, and stopped there); and two suites still asserted the pre-T5 `transportState()` contract, where no grid meant no state — the runtime had been updated and the tests had not, and nothing had run them since. **Verified by mutation, not by passing**: reordering a builder's parameters, changing one default and removing an export each make it fail.

- ✅ **The browser bundle carries the glyph rasterizer** *(enabled 2026-08-11, with the GUI track's K10)*. `build.sh` compiles the host's wasm with `--features font-atlas`, so a page may draw text with a real typeface: it fetches a **raw TrueType/OpenType** file (the rasterizer does not decompress WOFF2, so a Google Fonts CSS URL is not one) and hands the bytes over with `(await guiHost()).bridge.font(bytes)`. A CSS `@font-face` cannot serve here — the host draws into a canvas and never reads the document's fonts.

  **The bundle ships no face**, which is what makes this affordable: the cost is the rasterizer alone, **+130 KB uncompressed, +46 KB gzipped** on a 5.8 MB / 1.7 MB bundle, and a page that hands over nothing draws the embedded bitmap face exactly as a build without the feature does. Loading one relayouts nothing — the sizing table never followed the typeface — so it may be handed over at any point, before or after the first `/gui_def`.

  Checked by eye rather than by a suite, and deliberately: verifying it needs a face, and committing one to the repository is the cost this whole design avoids. Two headless-Chrome screenshots of the same tree, one with a fetched face and one without, showed the same layout in the two faces — which is also what proves the floor holds in the browser.

- ✅ **The square wave's edge is still missing on the web, and the join that
  draws it is only in the host** *(found 2026-08-20 by the user, on the web
  version, after the fix landed for the native window)*. A column measures a
  group of samples and groups partition the samples where the curve does not, so
  a one-sample jump landing on a column boundary is drawn by neither column and
  the trace comes apart exactly at an edge — and it comes and goes with the zoom,
  since where the jump falls is a fact about the magnification. The rule that
  closes it is that **a column is inked over what it measured, extended to reach
  the column before it**, and it shipped in `3a7ce0fe` (with the record moved in
  `514ce96d`) inside `trace::draw_channel`, the host's one renderer — so the wasm
  host carries it and every widget-drawn picture in a page is fixed by the same
  commit.

  What is **not** fixed is a page that draws columns itself. This client hands
  out `Peaks.columns()` — measurements, and no renderer — so the rule is on
  whoever draws them, and it was copied into `examples/views/meters.html` in the same
  commit while `tests/data.html` still draws the gap. Two questions a fix has to
  settle: whether the rule stays a recipe each page repeats (documented where
  `columns` is) or the client grows the drawing side of it — a small helper over
  a `PeakRow`, or a `columns` variant returning joined spans — and, since the
  measurements must stay exactly what the core measured, that the join lives in
  `data/` rather than in the core or the wire.

  **What is not established is which surface the report is about.** A page of the
  user's own and `tests/data.html` fit the entry; `examples/views/meters.html` fits it
  only if it was looked at before the rebuild; and the wasm host fits it not at
  all — if the edge is missing in a `waveform` widget on a page, the join is
  reaching the picture and something else is, and this entry is the wrong place
  to look. Reproducing it against a named page is the first step, not the fix.

  **Reproduced, and it is the page that draws its own columns** *(2026-08-20)*:
  a square wave of 8192 frames with a 512-frame period, read at widths 16, 32
  and 64, comes back with **every column flat and fifteen disjoint boundaries** —
  a dashed top, a dashed bottom, no vertical anywhere — because at those widths
  a transition always lands between two columns. The wasm host was never in it:
  a widget draws through `trace::draw_channel`, which had the join.

  **Fixed by moving the rule down rather than by copying it again**, which is
  what the entry's second question actually needed. The join is now
  `clausters_core::peaks::join` (plus `join_columns` over a whole measured row),
  so there is **one implementation** and both drawings call it: the host per
  column, keeping only the walk a run of columns needs, and this client through
  `data.joinColumns(row)`. The measurement is untouched and stays what the two
  clients compare and the cache stores — `columns` answers what the pyramid
  measured, `joinColumns` answers what to ink — which is the constraint the
  entry set, met by putting the rule *beside* the measurement rather than inside
  it. `tests/data.html` and `examples/views/meters.html` (which loses its hand-copied
  recipe) both go through it, the web book's waveform section teaches it, and
  the case is asserted on both sides: `peaks::join_tests` in the core, "a square
  wave's edge is inked once the columns are joined" in `data.test.ts`.
  `docs/bindings.md` carries the wasm row; the C ABI has none, since nothing on
  that side strokes pixels.

  **And then the web half went** *(W26, 2026-08-20)*. The fix above was right
  about *where* the rule lives and wrong about who calls it: a page strokes no
  columns at all any more, so `data.joinColumns` and the pixel row it joined
  (`Peaks.columns`) were removed rather than kept in step with a host that has
  the only renderer. The core's `peaks::join`/`join_columns` and the assertions
  under them are untouched — this entry's record of the defect stands, and the
  square wave is drawn correctly by the one thing that draws it.

- ✅ **Two pairs read side by side turn out not to be pairs** *(found
  2026-08-24, in C45's pass over both example directories)*. The reorganization
  put every script beside its page for the first time, which is what made these
  legible; both are recorded rather than patched, because the rule is that a
  divergence found by reading a pair is a plan entry and not a local edit to
  whichever file was in front of you.

  - **`panels/standalone` is two different programs.** The script *authors* a
    bundle — it writes the defs and the GuiDef to a data directory and prints
    the `clausters-gui --standalone` command that would launch it, talking to
    nothing. The page *boots* one — it fetches a pre-built bundle and runs it in
    the tab. They share one verb. Each half is worth showing and neither client
    shows both.

    **Decided with the user, 2026-08-26: a page does not write bundles, and
    that is the design rather than a platform limit.** A bundle is an *input*:
    it is produced ahead of time and saved, so a **static** page can boot it
    against the gui client and a standalone server **with no interpreter at
    all** — which is the whole point of the standalone shape. Authoring it in
    TS is a convenience (not changing language for one step), and W15 already
    says so: *"Runs in Node (a file writer) and in the page (an in-memory
    bundle mounted without a round trip through disk)"*. The page's half of
    W15 is the in-memory mount, which is a different thing from writing one.

    **So the two halves were paired wrong, not missing.** The counterpart of
    `standalone.py` is a **node script**, and the page is the counterpart of
    *running* `clausters-gui --standalone` — the half the Python example ends
    by printing a command for. Nothing is added to the page.

    **What it leaves open** is where a node example lives:
    `clients/web/examples/` holds pages, and this would be the first script
    there. Its own subdirectory, or beside the suites — a question for the
    `examples` skill, since that is where the three directories and their forms
    are written down.

    **W15 shipped without answering it** *(2026-08-27)*, so it became the one
    thing between the writer and its examples rather than a note beside a
    milestone. Three scripts waited on the answer, not one: the counterpart of
    `standalone.py`, and the two `examples/panels/*/make_bundle.py` that write
    the bundles this package's own pages mount — a Python script authoring the
    web client's examples is itself the divergence, and it was only still there
    because there was no TypeScript writer.

    **Answered the same day, and the rule is in the `examples` skill.** A web
    example is a page for anything a page can do, and a **node script**
    (`.mjs`) for authoring, which is the one thing it cannot: writing a bundle
    is not something a page does, because a bundle is an input a static page
    boots with no interpreter. The script sits **beside the page it feeds**
    (`panels/piano/make_bundle.mjs` next to that example's `index.html`), and
    the page's header says which command to run, since a page whose bundle has
    not been written shows nothing.

    With that, the pair is `panels/standalone.mjs` ↔
    `clients/python/examples/panels/standalone.py`, and `standalone.html` is a
    lone page whose sibling is *running* `clausters-gui --standalone`; the two
    `make_bundle.py` are gone, ported verb for verb, and their output is
    **byte-identical** to what the Python writer emitted — which is the
    canonical format proving itself outside a test. Two things fell out of it:
    `./test.sh` and `scripts/smoke-web.sh` no longer skip or fail when the
    Python client is not importable (this package now writes its own example
    bundles), and every generator in the three example trees writes into an
    ignored `out/` rather than into the working directory.
  - ✅ **`transport/sync`'s page has a half the script does not**, and says so in
    its own prose: a playhead that obeys the shared grid. That is not a platform
    difference — a script can follow a playhead — so it is the script that is
    behind. **Closed 2026-08-26 by moving the script forward**, which is the
    direction the rule names: `sync.py` gained the same `Timeline` of four
    quarter notes, the same `Playhead(...).loop(0, 4)`, the same
    `follow_transport(sa, quant=4)`, and the conductor's three broadcasts —
    `transport_play`, `transport_locate(4.0)`, `transport_stop` — in the page's
    order. Where the page makes each step a button, the script runs the sequence
    through, which is the one difference and is the platform's: the page's extra
    is a *hand*, not a call. Its prose no longer claims a half the script lacks.
    Verified by running it: the playhead advances 0 → 3.44, wraps on the locate,
    and halts.

  Neither blocks W16. They are named here because a reader who opens the pair
  expecting one example in two languages currently finds two, and nothing else
  says so.

- ✅ **Forty-seven scripts have no page, and twelve pages have no script**
  *(counted 2026-08-24; closed 2026-08-25, when every script that can have a
  page had one)*. W16's real size, stated as a number rather than as "about
  forty", and then paid: it went 19/47/12 → **55 pairs, 11 scripts alone, 11
  pages alone**, counting a directory with an `index.html` as its own name. It
  has moved once since, and only by a milestone paying its own acceptance:
  **W7** and **W9** wrote the three pages named below on 2026-08-27, so the
  count today is **58 pairs, 8 scripts alone, 11 pages alone** and every one of
  the eight has its reason in this entry.

  **The eleven scripts left are each accounted for**, which is what the
  milestone's acceptance asks: three belonged to another milestone's acceptance
  (`faust/boxes-library` to **W7**, `io/midi-responder` and
  `editors/pianoroll-midi` to **W9**, all three paired on 2026-08-27 when those
  milestones landed); six have **no page by nature** and a seventh,
  `editors/session`, has none and could not, each with its reason below; and
  `io/osc-responder` is **paired under another name**, `io/responders.html`,
  which says so in its own header.

  **And the eleven pages left are too.** Six are a page's own subject with no
  script behind it — `components/demo`, `components/lifecycle`,
  `editors/document`, `panels/graph-controls` (a bundle mounted as a component),
  `panels/two-hosts`, `basics/engine` (the platform itself). One,
  `io/responders`, is the pair above. The remaining four turned out not to be
  gaps at all: **their siblings are the *server's* examples**, in the root
  `examples/` directory that the pairing count never looks at —
  `basics/demand` ↔ `crates/clausters-server/examples/demand.py`, `basics/synth` ↔
  `crates/clausters-server/examples/synthdef.py`, `transport/sequencing` ↔ `crates/clausters-server/examples/sequencing.py` —
  and `panels/host` is the carrier contrast that `panels/skeleton` and
  `panels/attach` show between them. All four now say which example they are, in
  their own headers, which is what the layout rule asks of a page whose name
  cannot be read back to a script's.

  **What the 33 are, so "a destination rather than a queue" is a statement with
  a list under it.** 27 are portable with the surface this client has today —
  `views/` (12), `editors/` (6), `spectral/` (3), `transport/` (2),
  `buffers/` (2), `io/osc-destination` and `io/osc-responder` (the web has
  `OscDestination`, over a WebSocket bridge where the script has UDP). Three are **no longer
  counted here at all**: `faust/boxes-library` belonged to **W7**'s acceptance and
  `io/midi-responder`/`editors/pianoroll-midi` to **W9**'s — all three written with
  their milestone on 2026-08-27, since no page could be written before it and
  writing it is how each was shown to work. One more has **no page and could not**: `editors/session` is *the third
  writer* — this client writes a session file, `clausters-gui --session` opens
  it as a **separate process**, edits it with no language attached and saves it
  back, and the script reads it again. A tab has neither the file nor the
  process, and what it does have (a document written and read in the page) is
  `editors/document/index.html`, which is a page of its own subject rather than
  this one's port.

  One is **paired under another name**, which the layout rule allows and the
  page itself states: `io/osc-responder`'s page is `io/responders.html`, because
  a tab has no socket to bind and what it responds to is the carrier it already
  has — the page's header says so in as many words. Six have **no page by
  nature**:
  `io/live-udp` (a UDP peer) and `io/embedded` (the server in this process
  through the cdylib — in a tab that *is* the engine); `views/recording-mapped`,
  already stated in its own docstring — it is `recording.html`'s window drawn
  from a **mapped** segment, and "a page can map nothing"; and `views/bulk`,
  whose subject is precisely the three *shared-resource* forms a `waveform`
  accepts (a peak-cache file, a raw `f32` file, a server buffer exported to
  one). All three are files the host memory-maps, and a tab has no filesystem
  and no mapping: its bulk path is the blob beside the `/gui_def`, which
  `views/plot`, `views/linked` and `views/rulers` each show in place of a
  mapped file. Porting it would be writing a different example under the same
  name. The sixth is `io/osc-destination`: the surface exists here
  (`OscDestination` rides a `Connection`, and the plan records the carrier
  difference — UDP there, a WebSocket bridge here), but a browser has no
  out-of-the-box peer to send to, and an example that needs a bridge nobody is
  running is not one that runs. The fifth is `buffers/render-then-load`, and for
  the same reason: its
  subject is the **file** the server writes and then reads back
  (`render(path=…)` → `/buffer_allocRead` → `read_soundfile`, "the file needs no
  conversion in between, because the same process wrote it and reads it"). A tab
  has no file at any of those three steps; the *change of state* the example
  opens with is `buffers/offline-render.html`, which is paired and does exactly
  that with the samples in hand. The 12 are not all gaps — `components/` is a
  surface the page has and the script cannot, `basics/engine` is the platform
  itself — but `panels/host`, `basics/synth`, `basics/demand`,
  `transport/sequencing` and `io/responders` are pages whose subject the Python
  client covers under other names or across two files, and pairing them is part
  of W16 rather than a separate job.

- ✅ **All three web smoke scripts failed before they asserted anything**
  *(found 2026-08-24 during C45, fixed the same day; the third one turned up
  while fixing the two)*. `smoke-web-standalone.sh` ended in "meter stream never
  moved (0 snapshots)", `smoke-web-components.sh` in "shared namespace never
  confirmed", and `smoke-web.sh` in "clock stuck at 512". Two different causes,
  both invisible to every build and to CI, which runs none of the three.

  **The stream two of them watched was addressed to somebody else.** The engine
  keeps a reply queue **per client**, and `addReply(fn)` with no peer hears only
  the default client's replies. The subscription those pages were watching is
  the **GUI host's**, on its own leg — so the listener was installed, nothing
  raised, and the callback simply never fired. `ANY_PEER` is the observer door
  and `tests/components.html` already used it, with a comment saying exactly
  why: when replies became per-client the test was updated and the four pages
  around it were not. Fixed in `examples/panels/standalone.html`,
  `examples/components/demo.html`, and the two bundle pages
  (`examples/panels/piano/`, `examples/panels/graph-controls/`) whose live
  readout had been sitting at 0 with nobody to notice.

  **The failure mode is the reason this needs a guard**: it fails silently and
  in the *worst* direction. An assertion waiting for movement times out with an
  empty list and blames the audio; an assertion waiting for **silence** passes
  for entirely the wrong reason. So `tests/peer-observers.test.ts` now reads
  every page under `examples/` and `tests/` and requires any `addReply` that
  mentions `/bus_stream.reply` to name the client it means — `ANY_PEER` to watch
  somebody else's subscription, `DEFAULT_PEER` for its own. Declared rather than
  forbidden, the way `docs/gui-props.md` treats a prop divergence: watching your
  own stream is legitimate, and saying so is what a reader needs. A textual
  check on purpose — a page is a plain module no type-checker reads, and the
  mistake is an omitted optional argument, which is precisely what a type cannot
  catch.

  **The third was a race, not a wire.** `tests/smoke.html` bounded its clock
  wait by an *iteration count* — 4000 MessagePort round trips — and 512 frames
  is under 11 ms at 48 kHz, so on a context that had only just begun rendering
  the loop finished before the next quantum. It passed whenever a debugger's own
  warm-up had already paid that wait, which is why it looked like a real engine
  failure: driving the same page over CDP reported `clock 1024 -> 1536`. Bounded
  by the clock now, with a yield between polls.

  What is still true and unfixed: **none of the three runs in CI**, and neither
  do the `?smoke=1` verdict modes the two bundle pages carry, which nothing
  invokes at all. That is the next entry.

- ✅ **Nothing runs the web smokes, and two verdict modes are invoked by
  nobody** *(named 2026-08-24, once the three scripts passed again; fixed
  2026-08-25)*. Three scripts existed, none of them ran anywhere, which is how
  all three came to be broken at once and stayed that way. And the two bundle
  pages (`examples/panels/piano/`, `examples/panels/graph-controls/`) each
  carried a full `?smoke=1` mode that beacons a verdict — the voice chain end to
  end, the allocated bus streaming — with no script to run them: dead
  assertions, written and never fired.

  One runner now walks a list of five cases: `scripts/smoke-web.sh` (`--list`
  names them, an argument runs a subset), with the two other scripts gone. It
  builds what the selection needs — the package once, the demo bundle, each
  authored bundle through its own `make_bundle.py` — and reads each verdict out
  of the HTTP access log, the posture every web acceptance is written in. Two
  things it does *not* inherit from the scripts it replaces: the browser is
  reaped by its **process group**, the hardening `test.sh` grew after a killed
  suite left engines running, and a failing case does not stop the run, since
  these are precisely the assertions that go unnoticed one at a time. What the
  three scripts got wrong the same way is also fixed: none passed
  `--enable-unsafe-swiftshader`, so the pages that mount a GUI host were relying
  on whatever adapter headless Chrome happened to offer.

  The other half was the claim in this entry itself: it said CI ran
  `clients/web/test.sh`. **It ran neither** — no workflow mentioned either one.
  The `web smokes (headless Chrome)` job in `.github/workflows/ci.yml` runs the
  runner now: the wasm toolchain, npm, a plain Python and one `cargo build -p
  clausters-ffi`, since writing a bundle validates it through the core's C ABI
  — which the first CI run said and no local run could, the workspace `target/`
  having had the library all along.

  Both authored pages passed on their first firing, which is the good outcome
  and not the expected one — an assertion never run is an assertion never
  checked.

- ✅ **`open()` with no host resolves the ambient one, and a page that meant
  another handle gets a plausible wrong answer** *(found 2026-08-27, in the
  manual review, reading `panels/attach.html` against `attach.py`; that page is
  fixed in the commit — what is left is the class)*. A `View.open(element)`
  with no `host` falls back to `resolveHost()`. That is the right default and
  it is what makes `plot()` work with no ceremony. What has no answer is the
  case the attach example is built on: a page holding **two** handles, one of
  which deliberately did not become the ambient one. Leaving `host` out there
  is never what the author meant, and nothing says so — the window opens, it
  draws, its ids are valid, and the only symptom is that they came out of the
  wrong allocator.

  It is worth an entry because of how it hid. The page looked right: two
  canvases, two panels, a log line reporting two different ids. It even printed
  a line *claiming* the two shares do not collide, and the numbers it printed
  (1002 and 1006) were both from the owner's share, so the check that was there
  to catch exactly this passed on a comparison of a share with itself. What
  found it was reading the two halves of the pair side by side and noticing
  that the Python one said 525288 where the page said 1004.

  The options, none of them obviously right: warn when a second `GuiHost`
  exists and `open` had to guess; make a non-adopting `attach` poison the
  ambient fallback for windows opened after it; or leave the resolution alone
  and treat this as an example's bug, on the grounds that a default that
  sometimes asks is worse than one that always answers. The Python client has
  the same default (`plot` resolves a session's host) and the same gap, so
  whatever is decided is decided for both.

  **Closed 2026-10-07: the resolution stays, and it was already settled.**
  The same question came up again when a scope had to reach a server over a
  socket ("`resolveHost` makes one for a server whose connection names an
  address", below), and was answered there: the caller hands what it means,
  so nothing is guessed. That is the third option above. A warning or a
  refusal cannot be triggered by "more than one host is alive" without firing
  on the legitimate cases — `plot` keeps a host of its own per server, and two
  hosts in one program is `panels/two-hosts` — so the defect is the call that
  leaves `host` out while meaning another handle, which the attach page was
  and no longer is. What the class needed was the rule said where the call is
  written: `View.open`'s documentation in both clients now says that leaving
  `host` out always means the ambient one, and that a second handle that did
  not adopt it is named.

- ✅ **A page turns a script's sequence into a button, and then explains why**
  *(found 2026-08-27 and 2026-08-28, in the manual review, on `panels/style`
  and `panels/text`; both pages are fixed in their commits — what is left is
  the class and the sweep)*. Both twins replaced a timed list with one button
  that fired every change at once, and both lost steps doing it: `style`
  dropped the theme clear and merged `opacity` with `radius`, `text` dropped
  the first of the two alignments. What each was showing — that a prop is
  *live*, one change at a time — is precisely what a single button cannot show,
  so the page produced a similar picture and demonstrated nothing.

  The reason it is a class and not two bugs is the second page's prose, which
  had written the drift down as a rule: the button was "one the script has no
  counterpart for … because a page has an event loop and no reason to sleep
  through a list". A page has a clock; nothing was impossible. That sentence is
  a scaffold that became a norm, and the next page would have inherited it.

  **What is not yet done is the sweep.** Only these two Python examples pace
  with an explicit `CHANGES` list, and both are answered; what nothing has
  looked at is the rest of the pairs, where the script paces with `sleep`s
  inside its own loop and the page may again be waiting for a hand. The review
  will reach them one by one, and this entry closes when it has — or sooner, if
  somebody reads the pairs for this one property alone.

  **The rule it leaves behind**, worth stating once because both pages broke
  it the same way: a button in a page is legitimate when it stands for
  something a person does (the autoplay gesture, "open the window") or for a
  step the script also takes on its own. It is not legitimate as the page's
  answer to a script's clock.

  **The sweep, done 2026-10-07**, over every pair whose script sleeps on the
  main thread (the 83 pages read against their scripts for that one property).
  It found the class twice over: the button standing in for a clock, and the
  prose that wrote the drift down as a rule — "a page must not block", "each
  verb is a button", "a page has one thread it must not block". A page awaits,
  which blocks nothing, so none of those sentences was ever true.

  - **A sequence that had become buttons**, now the script's run on the
    script's clock: `buffers/buffer-edit` (four stages were four buttons; the
    script's `run()` is one call with its 6.5 s and 8 s in it, and the page now
    has the two buttons the script has — bring it up, call `run()`),
    `panels/attach` (the attached handle let go when a hand pressed a button,
    where the script lets go two seconds after the windows open) and
    `views/window` (the second signal was a button, where what the script shows
    is a view changing under a repointed source with nobody touching it).
  - **A cell kept as a button, but its own clock lost**: `transport/conductor`
    read the followers' positions on a button press, where the script reads
    them three times 0.7 s apart after the play, and split the locate and the
    stop the script does 1.5 s apart into two buttons; `transport/timeline`
    read the position when the next button was pressed, where the script reads
    it 1.2 s after the play; `io/servers` closed the attached handle the
    instant every node was freed, so the fifth dropping to one note could not
    be heard, and stopped `a` with no wait after freeing its note;
    `basics/hello-note` said the phrase's synths had freed themselves before
    the phrase had played; `panels/panel` set the cutoff in the same turn the
    panels opened, where the script waits half a second so the change is seen.
    A cell is what a hand runs in the script too, so these keep their buttons
    and await what the cell sleeps.
  - **Prose that described a page that no longer existed**:
    `transport/sync` already ran the script's tour on one button, and its note
    still told the reader to press a "join late" button it does not have.

  What was read and left: every pair whose script loops with `sleep` until a
  window closes (`views/analyzer`, `meters`, `nodetree`, `scope`, `vumeter`,
  `panels/canvas`) already drives the page from a frame clock, which is that
  loop's own spelling; `basics/tempo-canon` and `tempo-map` poll the clocks on
  an interval as the scripts do; `transport/freeze` keeps a button per cell
  and awaits the three seconds inside the one that has them. The eight pages
  changed were run in a browser by pressing their buttons in order, each to
  its last line, with no error.

- ✅ **No page in the suite exercises a `canvas`, and three bugs lived behind
  that** *(found 2026-08-28, in the manual review; the three are fixed in their
  commit — what is left is the coverage; the page written 2026-10-07)*. The widget did nothing in a browser
  and had never done anything: its view was never built, and once it was, the
  host panicked twice on the way to the first frame (a `block_on` a browser
  cannot serve, `std`'s `Instant`). None of the three is subtle. All three
  needed somebody to open a page with a `canvas` on it, and no page in
  `tests/` has one.

  The gap is bigger than this widget, and it is what makes the entry worth
  keeping: the acceptance pages cover the families that were being *built* when
  each was written — plots, scopes, components, lifecycle, sequencing, MIDI,
  Faust, buffers — and a widget that shipped on the desktop before the browser
  front existed is covered by nothing. `canvas` is the one that was caught. The
  cheap answer is a page that mounts one of every built-in element and asserts
  only that the host draws a frame and does not panic, which is exactly the
  shape the desktop's own squeeze test took (`crates/clausters-gui/PLAN.md`, "Nothing
  resizes a window, so nothing tests a squeeze") and is what would have caught
  all three of these at once.

  *(Written: `tests/elements.html`, in the suite after `scope.html`. It mounts
  one of every element — the controls, the containers that draw something of
  their own, every view of a signal, the curve, the keyboard, the node tree,
  an empty score and patcher, a shader `canvas`, and the roll and the
  multitrack through the generic `node`, since no builder makes those two —
  lets the host draw them for a second and a half, and then asks the host for
  each: a `/gui_query` answers with a type, the stage holds a canvas with a
  size, and the page raised nothing, which a panic inside a frame does. A new
  element is one row of the page's `elements()`.)*

- ✅ **`boot()` adopts the page's engine where the reference client refuses**
  *(found 2026-08-28, auditing the client's abstractions against the reference
  after a reader asked why a page's boot takes three lines)*. **This is the
  root of four of the entries below and is fixed first.**

  In the Python client ownership is carried by the **verb**. `Server()` is a
  handle on an address; `boot()` starts a server this handle owns and *raises*
  if something already answers there ("Booting is for a server that is **not
  there yet**"); `attach()` takes one already running, verifies it, and owns
  nothing. There is no shared-versus-own axis anywhere, because the verb
  already says it: `io/servers.py` boots two servers side by side with
  `Server().boot()` and `Server(port=57130).boot()`, and needs no id share
  between them.

  This client made the page's memoized engine the **default target of `boot`**,
  so `new Server().boot()` twice returns two handles on one server, silently.
  Everything that follows is compensation for that: `own` had to be invented on
  `Session.embed`, `IdShare` moved into the common path, and a destination
  cannot close a carrier it never opened.

  **The shape:** `boot()` brings up an engine this handle owns — a second
  `boot()` is a second server, as in the reference. `attach()` reaches the one
  already running in this page and verifies, raising when none is. The
  page-wide sharing a component wants is `attach`, and boot-or-attach already
  has a name in the reference (`Session.live(boot=True)`, "starting a server if
  none is up"). The one real platform limit — an engine is an `AudioContext`
  and Chrome caps them at six — is **documented**, not designed around, exactly
  as `io/servers.py` documents needing a backend that mixes several streams.

- ✅ **The carrier is a positional argument where the reference builds its own**
  *(found 2026-08-28, same pass)*. `new Server(connection)` and
  `new GuiHost(connection)` make opening a carrier the caller's first step, so
  a page's boot reads `await loadOsc(); new Server(await pageConnection())`
  against the reference's `Server().boot()`. The constructor's own doc admits
  it ("That is the one shape this client's `Server` does not share with the
  reference") and blames a constructor that cannot await — but `boot()` is
  already async, so the carrier can be *named* in the constructor and *opened*
  in the verb.

  **The shape**, mirroring `Server(host, port, interface=None, transport=None,
  …)` and `GuiHost(host, port, transport="tcp", interface=None, share=None)`:
  `new Server({ transport, url, latency, sizing, timeout, share, connection })`
  with `transport` defaulting to the page's engine and `connection` the escape
  the reference spells `interface=` (it is how a score is passed, as the
  reference passes `OscNrtInterface`). `GuiHost` takes the same. Then
  `loadOsc`, `pageConnection`, `pageGuiConnection`, `engine` and `newGuiHost`
  stop appearing in examples at all.

- ✅ **`Session.embed` inverted the reference's default with a flag the
  reference does not have** *(found 2026-08-28, same pass)*. Python is
  `embed(tempo, latency, workers, timebase, server=None)` — no `own`, and every
  session opens and owns a fresh server unless handed one. This client is
  `embed({ own = false, engine, channels, … })`: shared by default, own by
  flag. Falls out of the entry above — with the verb carrying ownership again,
  `own` has nothing left to say and goes; `server=` is the handed-one case and
  keeps its meaning under whatever `engine`/`connection` ends up named.

- ✅ **`Session.activate`/`deactivate` are missing, and `adoptDefault()` is
  surface the reference does not have** *(found 2026-08-28, same pass)*. They
  are not the same capability: `activate` makes the **whole** session ambient
  (server, clock and random root) and `deactivate` gives the slot back, while
  `adoptDefault` lends only the server and cannot be undone. The scoped form
  this client does have (`use()`) is the reference's `with session:` — the half
  a page needs *least*, since a page's handlers and console outlive every
  block, which is precisely the case the reference's own docstring gives for
  the unscoped pair existing.

- ✅ **`WindowHandle` is missing three verbs and renamed a fourth** *(found
  2026-08-28, same pass)*. Against `clausters/gui/handle.py`: `set(**props)`
  (`/gui_set` on the window root) and `free()` (free the window's subtree) do
  not exist here, and `handle()` (a `WidgetHandle` for the root, so its props
  can be set) does not either; `names()` is spelled `widgetNames()`. The
  capability exists on the host (`GuiHost.set`, `GuiHost.free`) — it is the
  handle, which is how a caller reaches it, that lacks them. `free` missing is
  the worst of the four: it is the verb the repo fixes for the action.

- ✅ **`TempoClock` is missing `play` and `run`, and `lockTo` its `warmup`**
  *(found 2026-08-28, same pass)*. `TempoClock.play(routine, quant)` snaps a
  routine's start to a beat grid and is pure client-side logic with no platform
  obstacle. `run(seconds)` blocks in the reference, but `Session.run(seconds)`
  is already async here, so the clock's can be too. `lock_to(server,
  warmup=True, timeout=2.0)` lost `warmup`. Also `Session.render` does not take
  `workers`, `path` or `sample_format` — `path` being arguable rather than
  impossible, the page having OPFS.

- ✅ **`OscDestination` cannot close its carrier** *(found 2026-08-28, same
  pass)*. The reference's `close()` closes the interface **if this destination
  opened it**; here the comment reads "The `Connection` is borrowed, never
  closed here", which is true only because nothing in this client opens a
  carrier of its own. Closes with the carrier entry above.

- ✅ **Two names for one concept across the clients** *(found 2026-08-28, same
  pass)*. `SampleClockTimebase` here is `SampleTimebase`, an unforced rename.
  `main.current_tt` is `currentRoutine` — the *mechanism* legitimately differs
  (a thread-local against a module slot, justified in `base/context.ts`) but
  the concept's name did not have to. And `IdShare`/`shareOf` live in
  `base/core.ts` where the reference has `base/ids.py`, against this book's own
  promise that "a reader who knows one client finds the other at the same
  relative path".

- ✅ **`ManualTimebase` is surface only this client has** *(found 2026-08-28,
  same pass)*. A hand-advanced timebase, exported from `index.ts`. Either the
  reference has a gap (a deterministic timebase is useful to a user, not only
  to a test) or it should not be public here. Undecided, and that is the entry:
  by the non-divergence rule a surface in one client and not the other is a
  defect whichever direction it runs in.

**What this audit did *not* find, recorded so the next pass need not redo it.**
Compared class by class against the reference and clean: `defs` entire (`bus`,
`buffer`, `node`, `synthdef`, `faustdef`, `graphdef`, `patch`, `info` — reply
records being interfaces rather than classes is idiom), `seq` entire (every
pattern class pairs), `form` entire, `gui/guidef`, `gui/editor`,
`gui/transport`, the responders, `Routine`/`Stream`, and the routine context
with its random streams — which is the best port in the package: it replaces
the reference's thread-local with a module slot and writes down why that is
sound.

- ✅ **`basics/verbs` opens a session where its twin opens a bare server**
  *(found 2026-08-28, by ear, when `activate` started lending the clock)*. The
  script is `Server().boot()` and nothing else — no `Session`, no tempo, so it
  plays on the default clock at 1.0. The page opened `Session.embed({ tempo:
  2.0 })`, and its whole prose is framed on the session.

  **The tempo was fixed the day it was heard** and is not the entry: while
  `adoptDefault` lent only the server, the page's 2.0 never reached an ambient
  `play`, so the two ran at the same speed *by accident*; making `activate`
  lend the clock — which is the reference's behaviour — made the page run
  twice as fast, and a listener caught it in seconds. The 2.0 is gone.

  **Decided 2026-08-28: the script moves.** The page's session is the better
  example — a `Session` is what the ambient verbs resolve against, and the
  example is about the ambient verbs — so `verbs.py` opens
  `Session.embed().activate()` and the pair reads the same call for call. Both
  ends also gained the offline third: a `Session.nrt()` played into and
  rendered, next to the free `render`, so the tour ends on the three carriers
  a session has rather than on one.

  **And the fix that decision uncovered**: neither leg **started** the
  session's clock. While the ambient clock was the default session's, that one
  starts itself on first use; a session you hold is yours to start, and
  nobody did. So since `activate` began lending the clock, every step of the
  tour that needed one — the generator, the pattern, the timeline, the
  automation — was queued on a clock that never woke, and the tour ran with
  four of its nine verbs silent. Python says so out loud at exit ("this
  program ends with routines queued on a clock that was never started"), which
  is how it was caught; the page said nothing at all.

  **And the class it belongs to**: a page can declare a parameter its twin
  does not have and stay silent about it for as long as nothing reads that
  parameter. Nothing in CI would have caught this one; an ear did.

- ✅ **`loadOsc` outlived the reason it existed, and the pages kept awaiting
  it** *(found 2026-08-28, when a reader opened `basics/hello-note.html` after
  the carrier work and the boot preamble was still there)*. The entry above
  ends "then `loadOsc`, `pageConnection`, `pageGuiConnection`, `engine` and
  `newGuiHost` stop appearing in examples at all" — and they did not. `boot`
  and `attach` had started awaiting the core themselves, but eighty-odd pages
  still opened with `await loadOsc()`, and most still imported a carrier they
  no longer called. The name went too: `loadOsc` was an alias for `loadCore`
  over the same wasm (`bundle.ts` awaited *both*, one line apart, which is
  what an alias that means nothing looks like), and the codec is the smallest
  thing the core does. One name now, and only a caller that uses the core
  **without** opening a server — encoding a packet by hand, authoring a
  bundle — awaits it.

  **Two defects fell out of removing the awaits**, and both are the same
  shape: the pages were carrying the earlier work's mistakes and nothing ran
  them.

  - `new Server()` died inside its own constructor on a page that had not
    loaded the core: all four allocators are core registries, so moving the
    load into the verbs left the constructor needing a module the verbs had
    not yet fetched. Every page hid it by awaiting `loadOsc` first, so it
    surfaced only when that line went. The allocators are built on first use
    now, which is after a verb has run in every path and is where `reconcile`
    replaces them anyway.
  - `views/editor.html`, `views/recording.html` and `editors/score.html` had
    a two-line boot block sitting at module scope, above the `let` that
    declares the variable it assigns — left there by the mechanical pass that
    migrated them, which no build and no test reads. They had been broken on
    `main` since that commit.

  **The class**: an `await` moved into a verb does not move what the
  constructor already needed, and a page nothing runs stays broken until
  somebody opens it. The second half is the standing one — the examples are
  the manual test surface, and a sweep across ninety of them is exactly where
  a mechanical edit goes wrong quietly.

- ✅ **`transport/sync` stopped demonstrating anything the day `Session.embed`
  started booting its own engine** *(found 2026-08-28, reading the four pairs
  that put a `Routine` on a `TempoClock` after being asked where that pair
  lives)*. The page opened three sessions — a conductor and two clients — on
  what its own prose called "the page's engine (the same server two tabs would
  share)". That was true while `embed` defaulted to the shared engine; once
  ownership became the verb's to say, each `Session.embed()` brought up an
  engine of its own, so the three had **three transports** and the alignment
  the page exists to show was between numbers nobody was comparing. Nothing
  failed, nothing threw, and no suite opens this page.

  Ported properly it is also the script's shape, which it had drifted from:
  the conductor `boot`s the shared server and the two clients `attach` to it
  with `new Server({ engine: conductor.engine, share })`, each with its own
  `TempoClock`, `lockTo`, `joinTransport` and `clock.play(routine, 4)` — the
  script's `Server(share=...)`, `TempoClock(1.0)`, `lock_to`, `join_transport`
  and `clock.play(Routine(...), quant=4)`, call for call. The page now prints
  the **absolute sample** of each client's next bar, as the script does: that
  the two numbers match is the alignment, where the grid beat it printed
  before matched trivially.

  **The class**: a default that moves changes what every caller of it means,
  and an example is a caller no build reads. The audit's own entries named the
  clients it fixed; what it did not do is re-read the pages that had been
  written against the old default.

- ✅ **Three `basics` pages built by hand the clock their scripts get from a
  session** *(found 2026-08-28, same reading)*. `graph_maths.py`,
  `multichannel.py` and `typed_controls.py` all open `Session.nrt(tempo=2.0)`
  and play on `session.clock`; the three pages opened a bare `Server().boot()`
  and then wrote `new TempoClock(2.0, { timebase: await server.sampleTimebase()
  })` — which is exactly what the session does internally, spelled out. Same
  music, different calls, which is what "one example in two languages" forbids.
  The pages open `Session.embed` now and take `session.clock`.

  The one line that stays different is named in each page's prose: the script
  renders offline (`Session.nrt`) and the page plays live (`Session.embed`),
  which is the standing "a page turns a script's sequence into a button" item
  above and not a divergence of surface.

  **And the same pair said one thing two ways**: `multichannel.py` sounds each
  voice with `Event(..., has_gate=True).play(session.server)` and lets the
  event release it; the page wrote `new Synth(...)` and then a hand-built
  `/node_set gate 0` bundle, yielding `dur - 0.5` and `0.5` where the script
  yields `dur`. The script's is the reference and the page has it now. What
  the page was doing by hand is exactly what `sustain` and `hasGate` do, which
  is why the divergence was invisible: both sounded right.

- ✅ **`Routine.run` is what the pages use and what no script does** *(found
  2026-08-28, checking which examples use a clock's `run` after fixing the
  four `Routine`-on-a-`TempoClock` pairs)*. Five pages —
  `editors/pianoroll`, `buffers/buffer-edit`, `spectral/cross`,
  `spectral/kernel`, `spectral/convolution` — write
  `Routine.run(fn, session.clock)`, and all five twins write
  `Routine(fn).play(session.clock)`. Both spellings exist in both clients
  (`Routine.run` is a classmethod in `base/stream.py`, used there as a
  decorator), so this is not a missing surface: it is the same call written
  differently on each side, which is the thing "one example in two languages"
  is about. The pages write `new Routine(fn).play(session.clock)` now — the
  script's spelling, and the one the other four pairs already used.

  **The rule that came with it, and holds for both clients**: inside a session
  whose clock is the one being played on, `play` is called with **no clock** —
  the ambient ladder resolves it. It is only spelled out where the session is
  not ambient, which is the case in all five of these pairs (none of them
  activates) and is why the argument stays here. Checked across both clients'
  examples in the same pass: no site passes a clock it could have left out.
  Worth knowing that **no Python example activates a session at all**, while
  four pages do — `views/scoping`, `basics/verbs`, `buffers/offline-render`,
  `io/responders` — which is the `basics/verbs` framing question again, one
  file wider than it was written.

  Checked in the same pass and **not** a divergence: `TempoClock.run(seconds)`
  takes seconds in both clients (the one that takes a routine is
  `Routine.run`), and exactly one example uses it — `transport/sync.py`'s
  `ca.run(3.0)`, to let the bar arrive before winding the clock down. Its page
  cannot: `run` starts, waits and *stops*, and the page's clock has to stay up
  for the buttons that follow. That is the standing "a page turns a script's
  sequence into a button" item, not a gap.

- ✅ **Both clients named the clock they were already standing in** *(found
  2026-08-28, when the `Routine.run` fix raised the question of when a clock
  has to be passed at all)*. Fifteen scripts and eleven pages wrote
  `Routine(fn).play(session.clock)` while holding exactly one session — and
  they had to, because **none of them activated it**: verified by running it,
  an unactivated session is not ambient, so a bare `play()` falls through to
  the default session's clock, which offline means a real-time clock in a
  script that renders. So the argument was not redundant; the missing
  `activate()` was.

  The criterion, now rule 5 of the `examples` skill: an example built around
  one session activates it and then names nothing it owns — `send()`,
  `Synth(...)`, `play()`. What comes back is only what is *not* the default (a
  second server, another session's clock). A method on the server is not an
  argument and stays, and an example with no session at all is right as it is:
  `main` is a session too, and its server and clock are the defaults there.

  **What the pages needed and the scripts did not**: four render an offline
  take and then sound it on a live server, so they `deactivate()` the score
  session after rendering. Left ambient, their `play(buffer)` would have
  reached the score instead of the engine — silence, with nothing to read.
  The scripts end there, so they never meet it.

- ✅ **A second page put its followers on an engine that was not there**
  *(found 2026-08-28, writing the Python equivalent of the sync page's client
  line and checking who else builds one)*. `transport/conductor.html` made its
  followers with `new Server({ share }).attach()` — no engine named, so the
  verb looked for the *page's* memoized engine while the conductor had booted
  one of its own. Nothing in the page ever brings the page engine up, so the
  first follower raised "no engine is running in this page". Same regression as
  the sync page and the same cause: `boot()` stopped meaning "the page's
  engine" and the pages that assumed it were never opened again.

  Its script was the other half of the pair: `sync.py` and `conductor.py` both
  built their clients with a bare `Server(share=share)`, which **verifies
  nothing** — a handle pointing where nobody answers drops every later message
  into a UDP void — and leaves the allocators on compiled defaults instead of
  the running server's capacities. Both use
  `Server(share=share).attach(adopt_default=False)` now, which is what the
  pages say.

  **The class**: `attach` is the verb that says "this was already running", and
  a bare constructor says nothing at all — so a client that skips it is not
  simpler, it is unverified. Both scripts were run; both pages need an eye.

- ✅ **The examples clicked at both ends, and two of them started on a step**
  *(found 2026-08-28, when a listener asked whether the envelope-free synths
  in the test pages were deliberate)*. They are — a test measures one thing
  and an envelope ramps exactly what is being measured — but the question is
  the right one to ask of the **examples**, where what is taught is how the
  API sounds. Measured rather than guessed: the first and last sample of every
  WAV the Python examples write.

  Two were true onsets, both noise switched on at full amplitude:
  `spectral/chain` at 0.175 (-15 dBFS on the first sample) and
  `spectral/kernel` at -0.164. Every other file started at 0.0000 — the
  8-frame window of the first pass had been catching legitimate 2 ms attacks
  and reporting them as steps, which is why the first count of "three" was
  wrong.

  Eight ended on a step: `chain` 0.198, `offline_render` 0.064, `envelope`
  -0.042, `wavetables` 0.041, `cross` 0.040, `boxes_library` -0.032,
  `multichannel` 0.027, `graph_maths` 0.015. Two causes, not one — a
  `/node_free` cutting a sounding node mid-sample, and a render ending at the
  score's last event with the release still to come. The defs that had no
  envelope got one (`chain`, `kernel`, `cross`, `graph_maths`; the Faust voice
  in `boxes_library` got `si.smoo` on its `amp`, which is the same idea from
  that library), the routines close a gate where they freed a node, and the
  offline ones schedule `/node_free 0` after the tail as the score's closing
  event. All thirteen WAVs now measure 0.0000 at both ends, and both legs of
  each pair carry the same change.

  **What is left is not an example's to fix**: the free `render()` verb cuts
  the release of anything it bounces, in both clients — written up in
  `clients/python/PLAN.md`, since the fix is one decision for both.

- ✅ **The port improvised the roll's OSC lane, and the root barrel exported a
  name Python does not** *(found 2026-08-30 while renaming `OscEvent`/`MidiEvent`
  to `OscItem`/`MidiItem`, reading the two clients' timeline and editor side by
  side; fixed the same day)*. Three divergences in the one seam, none of which
  any build could see:

  - `Editor.oscOf` labelled only `OscItem`s, so a raw MIDI item on a timeline
    drew **no marker** in the web roll while the same piece drew one labelled
    `midi` in Python (`Editor._osc`). The lane is display-only, so nothing
    failed — the picture was simply missing a flag.
  - `OscItem` stored the whole message as one `message` tuple where Python has
    `addr` and `args`, which is why the editor read `item.message[0]` for what
    Python calls `item.addr`. Same result, different object: it now carries the
    two attributes Python's does.
  - the root barrel re-exported `MidiItem`, which `clausters/__init__.py` does
    not: both clients re-export `Event`, `rest`, `Timeline` and `Playhead` at
    the top level and keep the two raw-message items under `seq`.

- ✅ **Three places call beats what is measured in seconds** *(found 2026-08-30
  by the user; written in full in `clients/python/PLAN.md`, "Three places call
  beats what is measured in seconds")*. The port carries the same three: the
  automation's curve naming an `Env`'s seconds beats, a take's length stored in
  beats (`Vector`/`Segments`/`Segment` and the event's `dur`), and the segment
  tuple mixing frames with beats. The rule is the same — an onset is in the unit
  of what contains it, a duration in the unit of the material — and so is the
  place the conversion belongs, the flattening for playback. It lands in the same
  commit as the Python fix, since it is one arrangement model in two languages.

  **Closed 2026-08-30** with the Python entry, whose fix landed in one pass over
  the four packages (`75445faa`): `durationUnit` in `form/` and the conversion
  at the flattening.

- ✅ **The editing path said nothing in the page** *(found and fixed
  2026-09-12)*. Python's `clausters/gui/editing/trace.py` said the path out loud
  at five joints — an event routed, an entry recorded, a step of the pile, a
  publish, an acknowledgement — and the page had no counterpart and no logging
  module at all under `src/base`, so an editing session that went wrong in front
  of a person was visible to nobody on this side.

  The gap was wider than editing, so what landed is the whole of it:
  `base/log.ts` with the same three areas (`server`, `gui`, `gui.editing`), the
  same `watch`/`unwatch` doors and the same nesting rule — an ancestor answers
  for its children and arming both prints once, which is the defect Python's
  `_already_watched` exists for. `gui/editing/trace.ts` is the narrowed door, and
  every call site is the Python one, argument for argument: the two sends and the
  reply in `defs/server`, the send and the event in `gui/host.ts`, and the five
  joints.

  **The environment is the one thing that could not be ported as it stands**: a
  page has no environment variables, so it reads `globalThis.CLAUSTERS_LOG` or a
  `?clausters-log=` in its own URL, and `process.env.CLAUSTERS_LOG` under node.
  Same spelling, same values.

  `unwatch` came out of writing it — the page needed it to leave a test as it
  found it, and Python had no such verb, so it grew one too rather than the two
  surfaces differing by one.

- ✅ **The intents an edit projects were collected and nobody read one**
  *(found and collapsed 2026-09-12; written in full in
  `clients/python/PLAN.md`)*. `moved` is `changed` and `adopt` takes nothing, in
  both clients. The page's own evidence that the seam never fitted was the cast
  it needed to use it: `this.editing.moved(moved as unknown as Intent)`.

- ✅ **A box entered from a piece got its own `Application`** *(found and fixed
  2026-09-12; written in full in `clients/python/PLAN.md`)*. What blocked sharing
  was that the `Echo` sat on the `Application` while a conversation's floor is
  **one view's**; it is the editor's now and `enter` passes `app`, so a piece and
  its entered boxes are one window set with a floor each.

- ✅ **The session format was restated in both clients, and it had already
  drifted** *(found and fixed 2026-09-12; written in full in
  `clients/python/PLAN.md`)*. `SESSION_FORMAT` and `Session.format` said 1 while
  the crate has been at 2 since `O31`. Both say 2 now, and the number stays a
  **literal** on purpose: a `Session` is plain data and `multitrack.ts` opens the
  core for nothing else, so reading it from wasm would make writing a session
  need an `await loadCore()`. `document-parity.test.ts` asks the new
  `sessionFormat` door and compares instead.

- ✅ **Four readers the crate exported and nobody called** *(found and fixed
  2026-09-12; written in full in `clients/python/PLAN.md`)*. `O29` deleted this
  package's wrappers over `multitrackPicture`/`multitrackRead` and its two
  siblings; the prose in `gui/editing/edit.ts` and `gui-multitrack-edit.test.ts`
  that still named them is corrected to `multitrackProps`/`editingIntake`, and
  the four **wasm exports** are gone with their C ABI twins (core ABI **v55**).

- ✅ **A box closed blocked the piece's whole undo order** *(found by use
  2026-09-12 in the Python example and fixed in both clients the same day;
  written in full in `clients/python/PLAN.md`)*. The applier was a **view**, so a
  box whose window had closed left an entry nobody could apply — and a refused
  step puts the cursor back, so the pile blocked rather than missing one step.
  The participants are structures now: `Editing.identity` takes an `Applier` (a
  `Domain`, or a `Score` for a page) and `distribute` asks those. `projectLegs`
  left the `Adopting` interface with it.

- ✅ **The page's own host takes no id share** *(found 2026-09-13 while giving
  the GUI host its share of the server's ids; written in `clients/python/PLAN.md`,
  `C55`)*. A `Session` holding its own engine splits its ids with the host it
  opens (`splitShare`, the bridge's `id_share`), as a script does with
  `--id-share`. The page's shared engine has no such launcher: `guiHost()` boots
  a host that allocates from the whole space, beside the page's `Server` and
  beside `pagePools()`, which also take the whole space. Before `C55` the host's
  fixed window kept it clear of both by accident of its base; now nothing does.
  What is to be decided is who splits on the page: the pools already defer to a
  client's allocators when handed them, so the likely shape is one page-level
  split between the page's `Server`, its pools and its host, stated once.
  Fixed the same day (`C55`, step 7): `pageIds` is the page engine's one space,
  `pagePools` and an attached `Server` with no share of its own draw from it,
  and `guiHost()` splits it once (`splitPageIds`), handing the host its half
  through the bridge's `id_share`.

- ✅ **`editors/edit-multitrack.html` is not call for call its script** *(fixed 2026-09-14: of the three, one was a port that drifted and two were spellings nobody had declared. The page had lost the script's hot take -- the `sine` at 1.4 that fills a meter, source 6 and box 25 -- and has it now. `Part` is a named tuple in Python and an interface in TypeScript, so a page's span is an object literal: a row in the idiom table. And `push` is `Array.push`, the script's `list.append`, which the audit reads as the host's verb: a row in the pair's own table. The audit reports the pair clean.)* *(found 2026-09-13, auditing the pair while the script learned to write its piece as a session)*. `scripts/audit-example-pairs.py editors/edit_multitrack` reports three differences nobody declared and nobody decided: the script calls `sine` where the page does not (the hot take's oscillator), the script builds its join's two spans with `Part` where the page does not, and the page calls `push` where the script does not. Each is either a port that drifted or a spelling the idiom table is missing; which is to be read side by side before either file changes. The session cell the script gained the same day is declared (`docs/example-parity.md`), because a tab has no filesystem to write a take into.

- ✅ **The web book's document chapter still opens with `form`'s pages, and
  holds two sections the Python book has nowhere** *(found 2026-09-18, retiring
  "the composition" from both books)*. `docs/src/composition.md` begins with
  `form`'s elements, grouping and rendering -- the tutorial the Python book
  deleted on 2026-09-08 and reduced to `form.md`, "a frozen layer" -- and then
  "What an editor is" and "`edit(x)`: one verb over the four structures", which
  describe both clients and appear in neither of the Python book's chapters.
  So the two books teach the same surface in different places, and one of
  them still presents `form` ahead of the document. **To do:** a `form.md` in
  this book the size of the Python one, and the two editor sections in both
  books, in the chapter where each reader looks for `edit`.

  **Fixed 2026-09-18, the same day.** This book has a `form.md` the size of
  the Python one, and the tutorial pages are gone from here as they are from
  there. Both document chapters open the same way and then carry "What an
  editor is" and "`edit(x)`: one verb over the four structures", before the
  multitrack sections -- where a reader of either book looking for `edit`
  arrives. The two chapters' shared opening also lost "Everything above is the
  general tree", a sentence about the `form` pages that had stood over nothing
  in the Python book since they were deleted.

- ✅ **The web book and README name a surface the package does not export**
  *(found 2026-09-21, reviewing the tree)*.
  `docs/src/composition.md`, "Editing a multitrack", imports `Arrangement` and
  `Content` from `"clausters"` and edits with `doc.ARRANGEMENT`: the root
  exports `Multitrack` and the vocabulary is `MULTITRACK`, and `Content` is
  reachable only as `multitrack.Content` — the root's re-export list from
  `./multitrack.ts` leaves it out, where `Session` and `Source` are left out
  because they would collide with the client's own names and `Content` would
  not. `README.md` lists `Playhead` in `seq`, retired 2026-09-17, and the
  docstrings of `form/element.ts:352` and `form/render.ts:125,146-147` say a
  concrete element plays through a `Playhead` and `render` returns one — it
  returns the `Timeline`. **To do:** export `Content` from the root (the
  Python book imports it from `clausters.multitrack`, and a page reads the
  root), fix the snippet and the four sentences; the check that would have
  caught the first is the Python entry's ("The book's examples import names
  that no longer exist, and nothing reads a book's code"), written once for
  both books.

  **Fixed 2026-09-21.** `Content` is a root export, the snippet edits through
  `doc.MULTITRACK` and reads back with `Multitrack.read`, the README says a
  `Timeline` plays itself and is its own transport, and the two `form`
  docstrings say `render` returns the timeline. The check is not one test for
  both books after all: `tests/book-imports.test.ts` resolves each
  `import { ... } from "clausters..."` in a javascript or typescript block
  through the built package's `exports` map, and every `alias.Name` a block
  reads off an imported namespace — the second half is what catches
  `doc.ARRANGEMENT`, which no import names. On the old pages it reports the
  three this entry found.

- ✅ **The engine in a page caches no ephemeral Faust def** *(found
  2026-10-01, making generated defs `tmp_`)*. A native server writes an
  ephemeral def's record and bitcode to a temp directory, so a replayed
  expression skips the recompile; the in-tab engine has no temp directory
  wired and compiles it every time (`crates/clausters-server/src/osc/server/async_pipes.rs`). The
  page has storage for it -- the origin private file system its file commands
  already use -- so this is the port's gap: a directory of that storage as
  the ephemeral cache. **Fixed 2026-10-01, and the premise was half wrong**:
  the native cache was written and never read -- a live `/def_send faust`
  always compiled, and the bitcode was filed under the def's name, which for
  an ephemeral def is a fresh uuid every send. Decided with the user to make
  it real on both: an ephemeral def is cached **by its content**
  (`faust::cache::content_key`), the bitcode in the OS temp directory
  natively and the compiled module with its JSON in the page's storage
  (`engine/nrt-worker.ts`), keyed there by the commit the vendored compiler
  was built from (`vendor/faust/version`, written by
  `third_party/build-faust-wasm.sh`), so a hit loads no compiler at all.

- ✅ **The offline score and its carrier are named apart from Python's**
  *(found 2026-09-27, listing every class named after a score)*. The page's
  `Score` (`src/base/connection.ts`) is Python's `OscScore` — the same
  accumulated bundles, the same binary it serializes to — and its
  `ScoreConnection` is Python's `OscNrtInterface`; both are exported from the
  package under the names that differ (`src/index.ts`). A divergence of
  surface, so the fix is a rename to Python's names, with the TSDoc, the web
  book and any page or test that spells them. `Score` with no prefix is
  notation's in both clients (the engraver's editable score) and stays so.
  **Related:** the server's own `Score` (`crates/clausters-server/PLAN.md`, Found by use, "The
  render's score is named `Score`, and the clients call it `OscScore`").
  **Fixed 2026-10-01** with the server's, in the same commit: `OscScore` and
  `OscNrtInterface`.

- ✅ **No client binds a MIDI channel** *(found 2026-09-29, closing `crates/clausters-server/PLAN.md` `T9`)*. The port of `clients/python/PLAN.md`'s entry of the same
  title: `/midi_bind`, `/midi_unbind` and `/midi_map` get their builders on
  the server beside `laneSet`, in the shape Python's take. **Fixed
  2026-09-30** with Python's, in the same commit: `ServerMidi`'s `midiBind`,
  `midiBindZone`, `midiUnbind`, `midiMap`, `midiUmp` and `midiQuery`.

- ✅ **A played event's curves are stepped at 48 kHz off the sample clock**
  *(found 2026-10-04, porting `C62`'s emitter; fixed 2026-10-07)*. The grid a curve's values
  are sent on is the engine's block at the server's sample rate
  (`seq/curves.ts`, `CurveEmitter.sampleRate`). The Python client reads the
  rate off the clock when it is on the server's samples and off the server's
  options otherwise; this client's `Server` keeps no rate, so off the sample
  clock it assumes 48000. Against a server at another rate the step is not
  the engine's block: the values still land, a block apart on average, but
  not on its boundaries. The port's gap: the handle would keep the rate
  `/server_query` already answers and the emitter would read it.
  *(Fixed: `Server.reconcile` keeps the nominal rate the query answers, on
  an internal `sampleRate` of the handle, and `CurveEmitter.sampleRate`
  reads it off the sample clock. A handle that never asked — an offline
  score, one sized by hand — still steps at 48000, as Python's does at its
  options' default.)*

- ✅ **A page's own host is never a client of a server over a socket**
  *(found 2026-10-07, giving `resolveHost` the server an editor plays on;
  done the same day)*.
  `resolveHost(server)` answers a host that is a client of the server's
  engine: the page's own host for the page's engine, one opened for an
  engine a server holds itself. A `Server` reached over a WebSocket has no
  engine in the tab, so `scope` and an editor that plays on it get the
  page's host, a client of the page's engine: the taps drawn and the
  transport followed are another server's. The host can be pointed at one
  (`GuiBridge.connect_server(url)` attaches that leg) and nothing in this
  client calls it. What it
  needs first is the question the entry "`open()` with no host resolves
  the ambient one" already asks: which handle a page with two servers
  meant.
  *(Done. `newGuiHost({ url })` makes a host whose audio leg is a WebSocket
  of its own to that server — `connect_server`, which nothing called — and
  opens no engine in the page for it; `resolveHost` makes one for a server
  whose connection names an address and keeps it by that address, with the
  server's ids split as they are for an engine's host. The question it was
  said to wait on did not stand in the way: the caller hands the server it
  means, so nothing is guessed. Checked against a real `clausters --ws`
  with its OSC log on: a scope on a session over the socket opened on the
  host kept for that address, the page opened no engine, and the server
  received the host's own `/bus_tap`, `/bus_tapStream` and `/clock_query`.
  No page of the suite runs against a socket server, so this stays a check
  made by hand.)*

- ✅ **A verb called on the score editor's handle told nobody the score
  changed** *(found 2026-10-06, writing the chrome-less window's test as the
  twin of Python's)*. `ScoreEditor`'s verbs marked the turn changed and
  closed no turn: Python's `_act` runs inside `Editing.turn`, whose way out
  is what brings every other view of the score in step and calls
  `on_change`, and the port's `#act` ran bare. So `onChange` stayed silent
  after `editor.move(1)` — and fired late, with the next gesture on the
  page, which closed the turn the verb had left marked. **Fixed 2026-10-06**:
  `#act` runs in `editing.turn(this, ...)`, as a gesture's delivery does; the
  two tests are now one test in two languages.

- ✅ **The audit reads `transport/conductor`'s two halves as different** *(found
  2026-10-08, running `scripts/audit-example-pairs.py` over every pair while
  closing other work)*. The page's call sequence ends with a `free` the
  script's does not: both `close()`s free the governed group, so either the
  script's `close` is not reached where the audit reads the sequence or the
  page frees once more. Nothing in this pair was touched since `75685cc5`;
  read the two side by side, decide which one is the program, and make the
  other the same -- or declare the difference in `docs/example-parity.md` if
  it is the platform's.

  **Closed 2026-10-08, the same day: the two halves were one program, and
  the declaration was stale.** Both `close()`s free the governed group; what
  differed was `docs/example-parity.md`, which still said only the script
  freed it (from before the page's `close()` did) and held a second
  `transport/conductor` block naming an `unfollow_transport` the script no
  longer calls. The audit merged two blocks under one name silently, which
  is how the stale one hid; it now refuses a block written twice, and that
  found a second pair written twice (`faust/boxes_library`), merged into one.

- ✅ **The example-pair audit misreads the persistent plugin pair** *(found
  2026-10-14)*. The extractor was not at fault: the pair's rows were stale.
  They declared an `Array.find` and two `Array.push` the pages no longer made,
  so `find` hid the page's `catalog.find`, which is the pair's real call. Those
  rows are gone, the pages' own `click` went with them, and a row that finds
  nothing to drop now fails the audit. What stays declared is `embed`/`live`:
  the script boots its server and the page attaches to one.

- ✅ **A client's own file write makes its directories in a tab, and not
  under node** *(found 2026-10-22, accepting the audio editor)*.
  `SoundFile.write`, `render({ path })` and a MIDI score's `write` go through
  `base/files.ts`, whose page half makes every directory above the file and
  whose node half -- like the Python client's -- refuses a directory that is
  not there. The server's own writes now refuse one in a tab too
  (`docs/decisions.md`, "A path in a page is its own storage"). Several pages
  rely on the tab's behavior to make `out/`, where their scripts call
  `os.makedirs`; settling it means one rule for both halves and the pages
  making the directory as their scripts do.
  *Fixed 2026-10-22:* no write in a tab makes a directory, as under node;
  the pages that write make `out/` with `opfs.makeDirectory` where their
  scripts make it.

- ✅ **An offline render in a page reads and writes no file** *(found
  2026-10-22, opening `X28`)*. The page's offline render is one synchronous
  call into the engine's wasm (`engine/render.ts`), which hands back every
  sample it rendered: a render of an hour holds the hour, and the streams
  that read and write files have nobody to serve them, since in a page the
  host is their reader (`dsp::disk_web`) and nothing drives it during a
  render. So a `DiskIn`, a `TransportDiskIn` over a list of files, a `DiskOut`
  and a `PeaksOut` in an offline score do nothing in a page, and
  `render({ path })` writes the file only once the whole take is in memory.
  The audio editor's processing is a render that reads a list from files and
  writes a file with its peaks (`crates/clausters-apps/PLAN.md`, `X28`), so
  its page half needs this first. What it takes: the render run in the NRT
  worker, a chunk of blocks at a time, with the streams served between two
  chunks through sync access handles (the worker can read and write at an
  offset synchronously), the render's own output written at an offset as it
  comes, and the same refusal and the same file a native `--nrt` render gives.
  *Fixed 2026-10-23, opening `X28`:* the render is the engine's
  `OfflineRender`, a run of frames at a time, in a Worker of its own (one per
  render); the files the score reads are opened with sync access handles,
  read-only where the browser shares them, and the engine reads them through
  a synchronous reader inside the block that needs them, so a list is there
  from its first frame as natively; each run is written where the body ends
  and the outputs are drained between runs. The live engine's span reads take
  no lock any more (a `File` slice), so a render reading a take does not stop
  the take streaming. An offline score also learned the transport commands
  the engine carries out itself, which a render over a list needs, natively
  too.

- ✅ **A recording or a write in a tab is held whole and rewritten at every
  flush, so a take of hours does not fit** *(found 2026-10-22, closing the
  server plan's `S22`)*. The worker keeps a `DiskOut`'s whole body in memory
  and writes the file again from its first byte at each flush, so that it is
  valid at every moment, and a `/buffer_write` gathers its runs the same way
  before it writes. The W64 and RF64 headers are the server crate's and are
  right at any length, but the memory and the rewrite grow with the take: an
  hour of stereo floats is 1.4 GB held and rewritten, and the 4 GB the
  containers exist for is out of reach. What it takes: an OPFS sync handle
  that writes at an offset -- the body appended where it ends and the header
  written again at the start -- so the worker holds a run and not the take.
  *Fixed 2026-10-22, opening `X28`:* each run is written where the body
  ends and a recording's header again at the start, through a sync handle
  closed after each flush so a reader finds the file free between two;
  a `/buffer_write` writes its header only at the end, so until then it
  reads as no sound file. One path's reads and writes are serialized in
  the worker. `PeaksOut` still holds its base buckets to the end, about
  2.3 % of the samples, as natively.

- ✅ **An editor's working folder under node is in the temporary directory,
  and nothing sweeps one a tab left** *(found 2026-10-24, with the native
  fix)*. A reverse of a day filled a machine's memory: the temporary
  directory was a memory filesystem, and folders left by sessions that did
  not close through their window held it after every process had gone.
  Natively the folder is now the core's (`clausters_core::workspace`):
  under the user's cache, held by a lock file beside it, removed when the
  session ends and swept by the next editor when it was killed. The node
  client's `temporaryFolder` still names the temporary directory, and node
  has no file lock to hold one by; a tab's folders in its origin's storage
  are removed by the editor's close and by nothing when the tab dies. The
  shape to follow is the core's: the same root and the same sweep, by
  whatever a page and node can hold a folder with. A render that fails
  already deletes what it wrote, in every client.
  *Fixed 2026-10-24:* `src/base/workspace.ts` holds the folder. Under node
  it is the core's root and lock file, the lock naming its process and
  touched while held, so either client sweeps what the other left; in a tab
  it is under `clausters/work` in the origin's storage, held by a Web Lock
  and swept when no tab holds it.

- ✅ **A render's file streams are drained twice, in script and in Rust**
  *(found 2026-10-24, the audio editor in a page)*. The page's render
  worker serves an offline render's streams in script
  (`src/engine/file-render.ts`: the inputs read through two functions it
  defines, each `DiskOut` written a run at a time, each `PeaksOut`'s
  buckets kept and its file written once its synth is gone). An
  application's render in the applications' build does the same in Rust,
  through `clausters_core::files` (`server::render`, `page_streams`),
  since its threads reach the page's storage synchronously. Two
  implementations of one rule: the render worker should serve its
  render through the Rust one, with a file layer of its own over the sync
  access handles it already opens.
  *Fixed 2026-10-24:* the render worker calls one Rust render
  (`renderFile`, the native `render_to_wav_with`), which serves its streams
  and writes its output through `clausters_core::files`; the worker opens
  the files the score reads and writes first (`scoreFiles`,
  `scoreOutputs`) and answers each file call on them synchronously. The
  stepwise `OfflineRender` binding and the script's drain are gone, and the
  request's layout is one module for both of its readers
  (`src/base/file-requests.ts`).

- ✅ **`edit(file, { stage })` opens the audio editor somewhere else**
  *(found 2026-10-28, writing `tests/app-window.html`)*. `EditOptions.stage`
  says the window's canvas takes the element's box, and the multitrack and
  the other editors honor it; the audio editor opens through `openApp`,
  which takes no element, so the host appends a canvas of its own below the
  page and the stage stays empty (`tests/audio-editor.html` passes one and
  draws outside it). Either the application's open attaches the stage's
  canvas to the window it opens, or the option says it is not for an
  application.
  *Fixed 2026-10-28.* `openApp` takes the page's `element` as `open` does:
  the window the host opened on a canvas of its own takes the element's
  canvas and box, and the host removes the canvas it had appended.
  `tests/app-window.html` opens one into a stage.

- ✅ **A page's multitrack reads the window only after its own next change**
  *(found 2026-10-29, porting the live multitrack handle)*. The Python client
  reads the window's multitrack at every read; a page's objects answer at once,
  so they read a copy brought to the window's after each of the page's changes
  and steps, and when the window closes (`docs/decisions.md`, "A script's
  multitrack is the window's while it is open"). What the hand does in the
  window between those is not in the page's reads. Closing it needs the
  application to tell the page each change of the window's, or reads that are
  promises.
  **Fixed 2026-10-30, by the first** (decided by the user, `docs/decisions.md`):
  the host tells the opener `/gui_app_changed` after a hand moves the context,
  and the page brings its copy to the window's as after its own changes.

- ✅ **`editors/span_selected` differs from its twin outside the
  multitrack** *(found 2026-10-29, auditing the pair after rewriting its
  multitrack cells)*. `scripts/audit-example-pairs.py` reports `job` at the
  page's start and `file` and three `span` reads in the audio cells, none of
  them declared in `docs/example-parity.md`; they predate the multitrack's
  rewrite.
  **Fixed 2026-10-30**, with `editors/audio_lifecycle` and
  `editors/edit_audio`, which differed the same way and had no entry. The
  reads of an audio editor's application (`files`, `dirty`, `undoLabel`,
  `sampleRate`, `span`, `parts`) and the `layer` setter are properties in a
  script and awaited methods in a page, the shape `selected` and `setSpan`
  already declare, and are idiom rows now; `file` is declared per pair,
  since `Source.file` shares the name. `job` was the page's own helper
  parameter, read as a client name, and is renamed.

- ✅ **`seq.html` fails in Firefox on a note's start** *(found 2026-10-29,
  the Firefox pass over the pages)*: `note starts[1] = 0.418s, expected
  ~0.25s`, in headless Firefox only; Chrome passes it. **Fixed
  2026-10-30:** the clock's first wake came late by however long the tick
  worker took to load, which in a fresh Firefox profile was often longer
  than the wait; a wake is now armed for an instant, and on the page's own
  timer too until the worker says it runs.

- ✅ **The sample-clock tracker is reached differently from Python's**
  *(found 2026-11-15, writing the shared Timing models chapter for `W35`)*.
  Python asks the server for it, `server.sample_clock()`, and reads the
  measured drift off its model, `sc.model.drift_ppm()`; the web client has a
  free function, `sampleClockFor(server)`, that warms the model up by
  default, and a `driftPpm` property on the tracker. The chapter writes both
  as they are (`names.toml` spells one as the other) and its two blocks are
  not yet the same calls. The port takes Python's shape: a
  `Server.sampleClock()` method and the same reading of the drift, or the
  reference changes too, decided once for both.
  **Fixed 2026-11-15:** Python's shape, with the drift read off the tracker
  in both: the web client's `Server.sampleClock()` returns the one reader
  the server keeps, built and anchored but neither warmed up nor tracking,
  as `server.sample_clock()` does, and `sampleTimebase` warms and tracks
  it; the free `sampleClockFor` is gone, and so is the web-only
  `Server.clockDriftPpm`. The drift is the tracker's `drift_ppm` /
  `driftPpm` property in both, `None`/`null` for an in-process reader,
  rather than a reading of Python's private model that its embed reader
  never had.

- ✅ **A notes editor's pass end is not readable in the web client**
  *(found 2026-11-15, unifying the shared document chapter)*. Python's
  `NotesEditor.end` is a property, read and set; the web client has
  `setEnd(end)` and nothing that reads it back, so the shared chapter names
  the setter in the web book. A read (`end()`) brings the two to one surface.
  **Fixed 2026-11-15:** the web client's `NotesEditor` reads it back with
  `await editor.end()`, beside `setEnd`, the idiom `docs/bindings.md`
  already wrote for the transport's end; the shared chapter names both, and
  the notes example's text, which wrote Python's assignment in the page,
  names the setter.

- ✅ **Return types that lose what a call gives back** *(found 2026-11-15,
  compiling the web book's TypeScript blocks)*. A reader who copies a book
  example into a typed page gets a compiler error the example does not have
  at run time: `play(x)` is typed `unknown`, so `play(sig).free()` does not
  compile; `mix()` returns a `Channel` and `midSide()` a `ChannelList`, and a
  `Channel` is `SynthLeaf | number`, so `mix(bank).mul(0.1)` does not either.
  The values are right; the types say less than the call knows. Overloads
  (or a narrower `Channel` where no number can come out) bring them to what
  the call returns; `clients/docs/book_blocks.toml` lists each such error, and
  an entry there goes when its type is fixed.
  **Fixed 2026-11-15:** `play` has one overload per kind of playable, each
  answering what that kind starts (an `EventStreamPlayer`, a `Stream`, a
  `Node`, a promise of a `Transport`, a `Timeline`, a `Synth`, an `Event`);
  `ChannelList` carries the kind of its channels, so `dup` of a signal is a
  list of signals, `midSide` answers two `Ugen`s and `mix` of signals
  answers a `SynthLeaf` (and of numbers a number). The four entries of
  `book_blocks.toml` went with them, and the harness's own limit too: a
  variable a page makes once is now read with its class from any section, a
  name it makes more than once only from its own, and two bugs went (a
  class name that is the prefix of another one's, and a `for (const [a, b]
  of ...)` read as declaring every name after it). The file lists no known
  error now.

- ✅ **The render and analysis surface is shaped differently in each client**
  *(found 2026-11-15, writing the shared verbs and data chapters for
  `W35`)*. One channel of a render is `stats.channel(i)` in Python and
  `channel(stats, i)` in the web client. The measurements live in
  `clausters.ipc` and in the private `clausters._native` in Python
  (`correlation`, `lissajous`, which the Python book imports from the private
  module) and in `data` in the web client, and `channel_stats`/`true_peak`
  answer every channel in Python and one in the web client. The peak pyramid
  is a `data.Peaks` class in the web client and bytes from
  `_native.peaks_cache` in Python; `peaks_cache_stream_file` and the FFT
  `Window` enum are Python's alone, the second private. One shape per
  function, in a public module of each, decided once for both.
  **Fixed 2026-11-15:** one shape per function, in `data` and `render` of
  both. A render's channel is `stats.channel(i)` in both: the web client's
  `RenderStats` is a class with `duration` and `channel`, and the free
  `channel(stats, i)` is gone. The measurements are `data`'s in both, one
  channel per call (`channel_stats`, `true_peak`, `correlation`,
  `lissajous`, `loudness`, `stft_cache`); the two every-channel forms in
  `clausters.ipc` that shared those names are private, and the two Python
  examples that used them read `data` as their pages do. The peak pyramid
  is a `data.Peaks` in both: Python's wraps the cache bytes and reads its
  four facts through a new C door, `clausters_core_peaks_info` (core ABI
  v98), and a recording stream answers one per take. The FFT window types
  are `defs.Window` in both, and the chapter's block about them is one
  text; the coefficient function stays private, a gap `docs/bindings.md`
  already records. `decodeSamples`, `deinterleave`, `interleave` and
  `fetchAudio` left the web client's `data`: the first two repeat
  `blobToSamples` and `render.channels`, the last two are `Buffer`'s own
  way in from a URL. The file writers a `path`/`cache` prop maps are a gap
  of their own ("A page's host reads a `path` or a `cache` only as a URL").

- ✅ **A page's host reads a `path` or a `cache` only as a URL** *(found
  2026-11-15, bringing the measurement surface to one shape)*. The browser
  front resolves a widget's `path`/`cache` by fetching it against the page
  origin (`crates/clausters-gui/src/host/web/bulk.rs`, whose header still says
  the browser has no filesystem), so a file a page wrote to its own storage
  (OPFS) cannot be drawn from by name, and the web client has none of the
  Python client's file writers for those props (`samples_to_file`,
  `peaks_cache_file`, `peaks_cache_update_file`, `peaks_cache_stream_file` in
  `clausters.gui.guidef`). A page has a filesystem: the host's browser front
  reads a path that is not a URL from OPFS, as its file commands already do
  (`host/web/files.rs`), and the web client's `guidef` gains the four writers
  over the same core calls, so the GUI chapter's Python-only paragraph about
  them is one text.
  **Fixed 2026-11-15.** The browser front reads a `path` or a `cache` from
  the page's storage first (`host/web/files.rs`, `read_opfs`) and fetches
  it only when the storage does not hold it or it is written as a URL, so a
  file a page wrote is drawn by name as a mapped file is natively. The web
  `guidef` has the six writers over the same core calls (`samplesToFile`,
  `peaksCacheFile`, `spectrogramCacheFile`, `peaksCacheUpdateFile`,
  `peaksCacheEmptyFile`, `peaksCacheStreamFile`), asynchronous and writing
  the page's storage in a tab and the disk under node, and `Peaks.update`
  re-summarizes an edited span in both clients. What the host still keeps
  nowhere in a page, its named GuiDefs, is an entry of the GUI plan.

- ✅ **The web client reads no configuration file** *(found 2026-11-15, the
  same chapter)*. Python's `[client].clock` (and the rest of its
  configuration chapter) has no web counterpart: a page or a worker passes
  every option in code. A page has a filesystem (OPFS), so this is a gap of
  the port and not of the platform; until it is decided, the shared chapters
  say that the web client takes these options in code, and the web book
  states that it has no Configuration chapter, with the reason.
  **Decided 2026-11-15** (`docs/decisions.md`, "The configuration file and
  the command line are a native install's"). The file configures a machine,
  found by a home and a working directory, which a page does not have; the
  web client takes these options in code in a page and under node, and
  `clausters.config` is one of the modules only a native process has
  (`clients/docs/names.toml`). The web book's platform chapter says so.

- ✅ **The client-side command verbs have no web counterpart** *(found
  2026-11-15, writing the web book's platform chapter for `W35`)*. The
  Python wheel's `clausters` command adds `status`, `panic` and `stop`
  against a server on a port. The npm package installs no command, since it
  carries no native binary, but those three verbs are client calls a node
  program could make: the port decides whether they become a `bin` of the
  package or stay the Python client's, and says so in both books.
  **Decided 2026-11-15**, in the same decision: the command is the native
  install's front, launching the binary the wheel bundles, and its verbs
  speak OSC over UDP, which the web client does not carry. A node program
  makes the same calls in code; the web book's platform chapter says so.

- ✅ **Calls whose arguments are shaped differently** *(found 2026-11-15,
  writing the shared chapters' examples for `W35`)*. `Automation` takes
  `(target, points)` in Python and one options object in the web client;
  `EventPattern.play` takes `(clock, server, quant)` in Python and
  `(destination, { clock, quant })` in the web client; the id share is
  `share=` on `Server` and `GuiHost` in Python and an option of the session
  factories in the web client; `SynthDef.controls` (the `ControlInfo` list)
  is Python's alone; a transport's `span` is assigned in Python and set with
  `setSpan()` in the web client, and its `end` and `playing` are properties
  in one and methods in the other. Each is either an idiom, written in
  `docs/bindings.md`, or brought to one shape.
  **Fixed 2026-11-15.** `EventPattern.play` takes the Python client's
  arguments in the web client too, `(clock, destination, quant)`, the
  arguments of `Routine.play` with the server between them; a def's
  `controls` is a getter of local state in the web client as it is a
  property in Python; and the Python book's MIDI example, which passed the
  destination as the clock, names it. What stays two shapes is written in
  `docs/bindings.md` ("The client surface"): a constructor whose every
  argument has a default takes one object (`Automation`, `Server({ share
  })`, whose `share` both clients had), and the transport's `span`, `end`
  and `playing` follow the rule for what asks the engine.

- ✅ **Python-only editor surface** *(found 2026-11-15, the shared transport
  chapter for `W35`)*. `PlayheadSync.resume()` (continue a frozen sound
  rather than re-render) and `editor.locatable` (whether a seek means
  anything) have no web counterpart; the shared chapter marks the text about
  them for the Python book until the web client has them.
  **Fixed 2026-11-15.** `PlayheadSync.resume()` was in the web client
  already, and the transport chapter now says so in one text, with the row
  in both tables; `editor.locatable` named an editor that no longer exists
  (the property is a `form` element's, in both clients), and the row is
  gone.

- ✅ **`play(def)` waits in one client and not in the other** *(found
  2026-11-15, the shared verbs chapter for `W35`)*. Python's `play(def)`
  blocks until the def's `/done`; the web client's sends the def without
  waiting and relies on the server running the two in order. The shared
  chapter states each; which one is the behaviour, and whether the other
  client needs an awaitable form, is to decide.
  **Fixed 2026-11-15** (`docs/decisions.md`, "`play` makes a def's node
  once the server has the def, in both clients"). The web client's way was
  a bug: a Faust def compiles on a thread of its own, so its `/synth_new`
  named a def the server did not have yet. In TypeScript `play(def)`,
  `play(expression)` and `play(buffer)` answer a promise of the node, made
  after the def's `/done`, and offline both go into the score at once, as
  in Python.

- ✅ **A module's names differ between the clients** *(found 2026-11-15,
  when the web package's subpaths were made the Python package's modules)*.
  The modules now have the same paths; what each exports does not yet
  match. Read one against the other, the web client's modules export names
  the Python module keeps private or does not have (`clausters/data`'s
  `Peaks`, `decodeSamples`, `fetchAudio`, `stftCache`, `deinterleave`;
  `clausters/render`'s `channel`; `clausters/document`'s format constants;
  `clausters/gui/guidef`'s `flat*` helpers), and `sampleClockFor` answers
  `null` where Python's `Server.sample_clock` always answers a tracker. Each
  is a name to bring to both, to make private in one, or an idiom to write in
  `docs/bindings.md`.
  **Fixed 2026-11-15** (`docs/decisions.md`, "A module exports the same
  names in both clients, and what only a platform has is a module of its
  own"). Every public Python module declares `__all__` and every web
  subpath exports the same names, held together by `tests/names.test.ts`
  against `gen-names-vectors.py`'s vector; what only a page has is
  `clausters/page`, and the decided differences are listed in
  `clients/docs/names.toml` with their shapes in `docs/bindings.md`.

- ✅ **Two clocks on one grid landed 53 ms apart under the whole suite**
  *(found 2026-11-28, a local `./test.sh`)*. `seq-ws.test.ts`'s "two
  clocks join one grid and land on the same bar" failed with the two notes
  0.053 s apart against its 0.05 s tolerance, in a run of the whole node
  suite; alone it passed three times out of three on the same tree. The
  last time it failed (the server plan's archive, "A node notification
  waits up to 100 ms on a quiet connection") the gap was a whole idle
  tick, which is fixed; 53 ms is neither a tick nor zero. What is open is
  whether the two notifications or the two clocks are late, measured
  under load, before the tolerance is touched.
  *(Fixed 2026-11-30: the clock was late, not the notifications.
  Measured on both clocks' bundles, the two notes' target samples agreed
  within a millisecond in every run; what moved was when the clock on the
  server's samples sent its note, from 94 ms before its sample to 19 ms
  after it, and a note sent after its sample is played on arrival. That
  clock paces on the shared core's model of the server's counter, a
  least-squares line over its anchors, and the counter a `/clock_query`
  reads moves in device callbacks of 128 to 2048 samples: five warmup
  anchors over a fifth of a second fitted a slope off by several percent,
  70 to 150 ms three seconds on. The fitted slope is held within 1000 ppm
  of the nominal rate (`docs/decisions.md`, "A fitted clock rate is held
  within 1000 ppm of the nominal one"); the model is then within about 20 ms
  and the note always sent 60 ms or more ahead, and twelve runs under
  load landed the two notes within a millisecond. The tolerance is
  untouched.)*

- ✅ **The `worklet` smoke timed out once in CI** *(found 2026-10-12, run
  `38281229363`, `web smokes` job)*. `scripts/smoke-web.sh` reported `worklet
  FAILED: no verdict within 90 s` while the four other cases passed in the same
  job; a rerun of the job passed, and the case passes locally three times out
  of three on the same tree. So it is intermittent and unexplained:
  `tests/smoke.html` never reached a verdict, and the log says nothing about
  where it stopped -- whether the AudioWorklet never started on the runner's
  headless Chrome, the engine never ticked, or the page hung after. What is
  open is the diagnosis, and before it what lets one be made: the case should
  say where it stood when the 90 s ran out (the last step reached), so the
  next timeout is a fact rather than another rerun.

  **Instrumented 2026-10-12; the diagnosis is still open.** The page beacons
  `/smoke-step-<stage>` as each stage starts (`core`, `boot`, `resume`,
  `status`, `clock`, `sine`), and the resume and every clock read now have a
  deadline of their own, so a hang there becomes a `FAIL` that names it. On a
  timeout `scripts/smoke-web.sh` prints the last step reached, the page's
  console from the browser's log (`--enable-logging=stderr`) and the tail of
  the rest of that log. Checked by forcing a hang at `status` and at `clock`.
  What is left: read the next CI timeout and fix what it names.

  **Watched 2026-10-15; not reproduced.** No CI run since the instrumentation
  has timed out in this case (the three `web smokes` failures of 2026-10-15
  were the job cancelled by the process-group reap, since fixed), and twenty
  runs of the case in a row pass locally. The entry stays open on the same
  terms: the next timeout's output names the step.
  **Closed 2026-12-02 without a cause found.** Seventy-one CI runs of
  the web smokes passed since the case was instrumented, and twenty-five
  runs of the case in a row passed locally with fourteen cores busy. The
  instrumentation stays: a timeout again names the step it stopped at,
  and is a new entry with that output.

- ✅ **Six checks of the editor page's e2e fail, in both browsers**
  *(found 2026-12-06)*. `crates/clausters-editor/page/tests/page.e2e.mjs`
  failed "is in the project", "and keeps its defs of both families in it",
  "where the project's defs are not known", "the editor's File menu has OPFS
  over the project", "closing the last tab leaves a new empty one" and "in the
  same panel, the dock as it was", in Firefox and in Chrome. **The test was
  stale, not the editor**: three changes of the same days had moved what it
  assumed. A change of project closes the files of the one left and opens
  those of the one gone to, so the first tab the e2e typed into was gone and
  its runs reached no window (the defs checks only followed); File lists the
  projects before saving, so OPFS comes after Save As rather than before Open
  Project; and the last tab closed goes as any other, a pane saying no file is
  open holding its place, rather than becoming a new untitled tab. The e2e
  runs in the code tab on screen after a change of project, checks OPFS after
  saving and the pane in the closed tab's place; `docs/app-behavior.md`,
  which still said the last tab became a new empty one, says what it does.
  **Fixed 2026-12-06**; both browsers pass the whole e2e.

- ✅ **A page reads the whole multitrack again after each change**
  *(2026-12-19, measuring a step of a level)*. The copy a page holds of an
  open window's multitrack follows it by asking for its whole state after
  every change, the page's own included (`HostedEditor.followed`,
  `MultitrackEditor.catchUp`), and holds it by writing it as JSON into a new
  one. Over eight tracks with fifty regions and four curves each, a level set
  by a script and waited for takes 168 ms, and 100 over an almost empty
  multitrack, where what is left is the turns of the two threads. **Fixed:**
  the window applies a page's edit by the function the page applied it by, so
  two copies that were equal stay so: an edit is answered with the version the
  multitrack is at after it, and the state is read again only where that is
  not the page's, where the window refused the edit, or after anything that
  was not one (a hand's edit, an undo, an action).

- ✅ **Two acceptance pages took their timing for granted** *(2026-12-19)*.
  `tests/midi.html` failed in every whole run of the pages under Firefox,
  "note 0: MIDI at 1, OSC at 0": it starts three patterns on the next beat one
  after the other, and over a clock just started the first found it standing
  on beat 0, which is a beat to start on, and the others found it past it. It
  waits to be well inside a beat. `tests/worker.html` failed in one, its
  routine heard as silence: it listened for a third of a second from the
  moment the worker asked. It listens until it is heard.

- ✅ **`DiskIn` plays silence on the applications' engine in a page**
  *(2026-12-24, read while the recording into the multitrack was tried in a
  page)*. A page's stream is read by whoever turns the engine
  (`dsp::disk`, `disk_web.rs`). The page's own engine has its files worker and
  an offline render its thread, but on the applications' engine only the
  outputs were served, so a def with `DiskIn` that a script sent there read
  nothing, and said nothing.
  **Fixed 2026-12-24.** `dsp::disk::Streams` replaces `Outputs` and the files a
  render installed: one owner of a thread's streams, for the render, which
  reads a run the moment a block needs it, and for `AppEngine::pump`, which
  reads ahead on its turn, the first run as the synth is made. A stream's
  channel count is now shared with the block that plays it, which on that
  engine is on another thread. One thing showed once it read: a file the
  application had open kept a render of the page from reading it, so a file is
  opened read-only until something is written to it (`syncAccess`,
  `clients/web/src/engine/opfs.ts`). `disk.html` runs on both engines.

- ✅ **A pattern with a negative offset starts from nothing** *(programming
  error)*. `pseq([1, 2, 3], 1, -1)` gives `undefined, 1, 2` where the Python
  client gives `3, 1, 2`; `pser` and `place` the same, and `placep` raises.
  `(i + offset) % n` is negative in JavaScript (`seq/patterns/listpatterns.ts`).
  One wrapped index in the module, used by the four. *Test missing*: the
  offsets of `gen-pattern-vectors.py` are all positive.
  **Fixed (2026-12-26):** one `wrapped` index in the module, used by every
  pattern that counts round a list; the offsets below zero are in the vectors.

- ✅ **A list where one signal goes becomes a def with `null` in it**
  *(design error)*. `svfMorph([saw(200), saw(300)])` builds a def whose inputs
  are `null`, where the Python client raises a `TypeError` in the line that is
  wrong. JavaScript's arithmetic on a list is `NaN` and JSON writes it `null`.
  A constant that is not a finite number is refused where an input is read,
  for every builder. *Test missing*: each builder with a list in each input,
  against what the Python client does.
  **Fixed (2026-12-26):** a constant or a static field that is not finite is
  refused as the UGen is made, in both clients, and an operator refuses an
  operand that is no signal. The test gives every builder a list in each
  place.

- ✅ **An operator between two constants raises for the ones the core has**
  *(a replacement left half done)*. `dup(0.5).clip2(1)` says the builtins are
  not carried yet, and they are, in `base/builtins.ts`; the Python client
  gives the number.
  **Fixed (2026-12-26):** they are the core's builtins.

- ✅ **`lufs()` and `sendPeakRms()` need what the Python client has a default
  for** *(minor)*.
  **Fixed (2026-12-26):** both take no signals, as the Python client's do.

- ✅ **A builtin over an empty list differed between the clients** *(programming
  error, found 2026-12-26 by the walk over the two clients)*. `sqrt([])` and
  `clip2([], 2)` raised in the Python client and gave `[]` here, and
  `clip2([], [1])` gave `[NaN]` here. **Fixed (2026-12-26):** a list widened to
  an empty one is empty, in both.

- ✅ **`multitrack-editor.html` fails once in a while under Firefox**
  *(2026-12-20, running the pages for the gui plan's `Y12`)*. Two failures,
  each in a page that passes the rest of the time, on a machine doing little
  else. **"no /gui_app_reply 1 within 5s"**: the first window of an
  application did not open in the time `openApp` waits; once in a whole run,
  and once in twelve runs of the commit before. **"the loop played 11776
  samples of silence"**: the engine ran out of frames read from the page's
  storage, once in six runs, and not again in twelve of each commit. **To
  settle:** what the open waits for when it takes that long (the module
  compiled, the workers started, or a message lost), and whether the read
  ahead covers a storage worker that is late, rather than a longer wait.
  **Fixed (2026-12-27):** both were the page's and neither lost a message, and
  a third was found looking for them. **The open** is answered once the take's
  file is open, and a take nobody measured is read whole for that, so its time
  is the file's: `open_app` and `openApp` wait with no limit unless given one,
  as every other verb of an application does, and so do the windows that call
  them. **The silence**: a play waits for the first 85 ms to be read, and then
  the reader still had to open the files that follow, up to half a second each
  on a busy machine; a reader handed a list now opens the files a play from
  there reads first, before anything plays
  (`a_take_handed_over_has_its_first_files_open`). **The page that stopped**
  while arming a track for recording: Firefox's first read of `outputLatency`
  never returns in some pages, so it is not asked (`docs/decisions/web.md`).
