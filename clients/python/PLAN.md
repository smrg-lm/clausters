# Plan — High-level clients for Clausters, with a shared native Rust core

This plan covers the **Python** client, the reference client. It was written to serve any other language as well, and the JavaScript/TypeScript client — the **web** client, roadmap in `clients/web/PLAN.md` — is built on the shared design recorded here: the same native Rust core and the same C-ABI contract (as wasm in the browser). The language-specific part is only the coroutine driver and the thin binding wrappers.

> **Note — sc3 as the reference model.** For any design or semantics question (module structure, clock/routine behavior, events, patterns, OSC/MIDI interfaces, names, conventions), fall back to [sc3](https://github.com/smrg-lm/sc3) as the model. This client is a clean, pruned rewrite, but sc3 is the source of truth on how these pieces should combine and behave; deviate from it only with an explicit reason (the Clausters-specific parts: FaustDefs, server resources, native Rust core).

## Build strategy — finish one client, then port (keep the seam modular)

"Build all clients at once vs. finish one then port" is a false binary: what makes a port cheap is **where the logic lives**, not the order. The rule for this project, across all clients (Python the reference, the web client in TypeScript, any future language/platform):

- **One reference client at a time.** Finish and polish the Python client first — it is the most mature. Do not grow two full clients in parallel: that duplicates tests and bugs and lets them diverge.
- **Push every language-agnostic piece down into the shared core as you write it** (not "later"). If you find yourself writing protocol/value/time logic inside Python, it belongs in `clausters-core`/`clausters-ffi`. This is what makes the later port mechanical rather than a rewrite. The GUI track proved it: carving the platform seam first (the `host` traits) made the browser port reuse the native code verbatim.
- **Porting reuses the core, never reimplements it.** A new client = rebind the same core (ctypes/N-API natively, wasm in the browser, mirroring `crates/clausters-gui`'s wasm path) + add only the parts that genuinely cannot be shared.
- **What is never shared (and should not be forced into the core):** the idiomatic/ergonomic API surface and the concurrency/scheduling model (Python threads + TempoClock vs. JS event loop/async). The core provides the time/value primitives; each language writes its own coroutine driver and ergonomics. See "Guiding principle of the seam" below.

Net: each milestone is built and finished on the reference client, but always factored so that only the thin language-specific shell remains to write per platform.

## `FormEditor` was removed (2026-09-06)

The multitrack driver written over `clausters.form` is gone, with its examples,
its tests and the book chapter built on it. Every `FormEditor` mention below
sits inside a **closed** milestone and is left as the record of what shipped;
nothing there is a pointer to code that exists.

`clausters.form` itself is retained, frozen: a small set of client-side data
structures for placing elements in time, with no view, taking no new work.

**`Editor` and `Editing` are untouched and stay**, along with `View`, `Domain`,
`Echo`, `edit(x)` and the three editors it opens (`SamplesEditor`,
`PointsEditor`, `NotesEditor`). What was removed is the *arrangement* driver
above them, not the seam. **They now have other priorities to adapt to**: the
three classic applications are built over the session in `clausters-document`,
so what `Editor` has to serve is an application that holds a document rather than
a client tree — `O23` (the host reconciles rather than frees) and `O24` (the
three applications) are where that adaptation is decided, and it should not be
guessed at from this side first.

The reason is structural rather than a defect count. A multitrack's own state -
which track a thing is on, its order within the track, its placement and its
identity - is authored, durable and undoable; projected out of a general tree it
had nowhere to live but the widget tree, which is drawn, and drawing frees. It
is being rebuilt as a **session** in `crates/clausters-document` - source,
region, lane, track, automation - with three classic applications over it
(audio editor, multitrack editor, score editor). See that crate's `PLAN.md`,
"The turn: the arrangement stops being a projection" (`O21`-`O24`).

**The seam under them was reworked after, on the application-scope track**
(`crates/clausters-gui/PLAN.md`, AP track): an `Application` owns a window set, a widget id
is named after what it draws rather than leased, the host reconciles a def so no
client keeps a picture, and the undo order is the applications crate's editing
context, which `Editing` binds. The reasons are in `docs/decisions.md`.

## Context

Clausters is the Rust audio server (scsynth-style) controlled over OSC. Today the only client in the repo is `clients/python/clausters.py`: the **low-level transport layer** (embed cdylib / shm / render), stdlib-only, with the boundary rule "only flat data crosses" (bytes in, `array('f')`/floats/ints out). There is no high-level layer: building defs, resources, events and sequencing is currently left to the user.

The goal is a **high-level client** that selectively ports the core features of [sc3](https://github.com/smrg-lm/sc3) (a SuperCollider port to Python), but **centered on FaustDefs** instead of SynthDefs, and reusing the server's resources (buses, buffers, generator units). In parallel a **native Rust core** is extracted (TempoClock, numeric builtins, OSC assembly) shared by the server and by every client (Python and the web client today, any language later), so that client-side operations are **numerically equivalent** to the server's by construction wherever possible.

Agreed decisions:
- **Repo**: clean rewrite in `clients/python/` (sc3 as reference, without dragging in SynthDef or the full class library).
- **Rust**: turn `clausters` into a Cargo **workspace** and extract a core crate (`clausters-core`).
- **Binding**: a single **C-ABI** over the core, with thin per-language wrappers (ctypes/cffi in Python; wasm in the web client, which took that door over N-API).
- **Seam**: the Rust core owns builtins, TempoClock (queue + arithmetic) **and** OSC bundle/timetag assembly + conversion against the sample-clock; boundary "only flat data, no callbacks". The **coroutine driver (`yield`) stays in each language** — control flow does not move into Rust.

## Guiding principle of the seam

What is value or time transformation (language-agnostic) lives in Rust; what is the language's control flow (the `Routine`s that `yield` in Python, generators/async in JS, the pattern ergonomics) lives in each language. The loop that resumes the `yield`s is handled by the language: it asks the Rust queue "what's next and when?", sleeps, resumes the routine and returns the next time to Rust. There are no Rust callbacks into the host language — that preserves multi-language portability and the "only flat data crosses" rule.

## Target architecture

### Rust workspace (repo root)

Turn the current single crate into a workspace. Proposed layout:

```
Cargo.toml                  # [workspace] members
crates/
  clausters/                # current server crate (bin + lib + features realtime/faust/embed)
  clausters-core/           # NEW: pure kernels, no I/O, no alloc on the hot path
  clausters-ffi/            # NEW: C-ABI cdylib over clausters-core (the "lib for all clients")
clients/
  python/                   # high-level Python client
    PLAN.md                 # this plan (its design is shared by every client)
```

`clausters-core` (pure library, a `no_std` candidate except where it needs `alloc`):
- **builtins**: unary/binary ops over scalars and over `&[f32]` slices — the same formulas as the server. Base set: `add/sub/mul/div` (already native in the server), and the higher math that today exists in the server only via Faust (`sin/cos/tan/exp/log/sqrt/abs/floor/ceil/min/max/pow/atan2/...`, see `crates/clausters/src/faust/signals.rs`).
- **tempoclock**: time-priority queue + beat↔second↔sample arithmetic, tempo/meter, conversion against the server's sample-clock (read via `/clock_query` or via the shm data-plane).
- **rng**: a seeded generator that **replicates** the server's (`WhiteNoise` uses splitmix64/xorshift, `crates/clausters/src/dsp/noise.rs`) for client/server reproducibility.
- **osc**: message/bundle assembly with NTP timetag, reusing `rosc` (already a server dependency). `timetag ↔ sample target` conversion for `/sched_at` and bundles.

`clausters-ffi`: a cdylib that exports the core's C-ABI (explicit ABI version, like the current embed in `crates/clausters/src/embed.rs`). Distinct from the embed's `libclausters.so` (that is the in-process server; this is the client core). Two separate cdylibs, both consumable by ctypes/N-API/wasm.

### Numeric equivalence — a realistic contract

- Ops the server computes **natively** (`add/sub/mul/div`, `Sine` phase, `WhiteNoise` RNG): refactor the server to use `clausters-core` → **bit-exact by construction** (single source of truth). Mind RT-safety: `#[inline]` functions, no alloc/lock/IO (CLAUDE.md, `crates/clausters-server/tests/rt_safety.rs`).
- Higher math that in the server exists **only via Faust/LLVM** (`sin`, `log`, etc.): `clausters-core` implements the **same formula/semantics** (libm), but bit-for-bit equality with Faust's LLVM codegen is **not guaranteed**. Contract: same formula + documented tolerance; parity tests with tolerance.

### Client package (Python example; the web client mirrors the same structure)

Clean rewrite, mirroring sc3's structure but pruned, and carrying both def
families (SynthDef and FaustDef) as peers:

```
clients/python/
  pyproject.toml
  clausters/                       # high-level package
    __init__.py
    base/                          # selective port of sc3/base
      absobject.py  builtins.py  stream.py  clock.py  main.py
      netaddr.py    _oscinterface.py  _midiinterface.py
    seq/                           # port of sc3/seq: event, pattern, streampatterns
    defs/                          # port of sc3/synth, pruned to Clausters (Faust now, SynthDef later)
      faustdef.py  signals.py  (synthdef.py + ugens.py later)
      node.py  bus.py  buffer.py  server.py
    _native.py                     # ctypes wrapper over clausters-ffi (Rust core)
    transport.py                   # = the current clausters.py (embed/shm/render), relocated
```

- `transport.py`: the current `clients/python/clausters.py` is kept as the transport layer (do not rewrite; it is orthogonal to the core). The high-level package leans on it to talk to the server.
- `_native.py`: ctypes over `clausters-ffi` (builtins, TempoClock, OSC assembly). Flat-data boundary, like `transport.py`.
- `base/builtins.py` + `base/absobject.py`: `AbstractObject`/operands dispatch the ops over a scalar **or list** to `_native` (equivalence with the server). Where per-scalar FFI overhead does not pay off, a pure-language fallback identical in formula.
- `base/clock.py`: `TempoClock` wraps the native queue+arithmetic; the scheduling loop (resuming `yield`) stays in the language.
- `base/stream.py` / `seq/`: coroutines with `yield`, patterns and events — pure Python (in the web client: generators/async).
- `defs/signals.py`: **the user interface for building FaustDefs**. It provides a library of **lowercase callables** (functions or callable objects) that map, in principle, the **Faust Signal API** (`sin`, `cos`, `add`, `mul`, `delay`, `select2`, `hslider`, `rdtable`, …). The **composition** of these callables is what builds the graph: a specification serialized to a **JSON signal tree** now (and a **box tree** later) to send with `/def_send faust` (see `crates/clausters/src/faust/`). Firm design convention: **lowercase names even for objects that act as functions** — a quality that eases programming work in Python (fluent expression-style composition). The **same pattern is reused for UGens** (`ugens.py`, constructors of the SynthDef graph in JSON).
- `defs/faustdef.py`: **the client's center**. It takes the graph built with `signals.py` (or direct Faust source) and produces the def for `/def_send faust` in its three forms (source, JSON box tree, JSON signal tree); it manages controls (UI labels → control names; reserved `out`/`in`). On-disk persistence/cache is handled by the server (M16, bitcode cache). `synthdef.py` (later) does the analogous thing for the UGen graph.
- `defs/{node,bus,buffer,server}.py`: client-side ID allocators (scsynth-style: nodes, audio buses 0..127 / control 0..1023, buffers 0..1023), handling of `/done`/`/fail`, `/server_notify` → `/node_start`/`/node_end`. NRT: score → transport's `render()`.
- **To port later from `sc3/synth`** (remember): `synthdef.py` + `ugen.py` (client representation of the UGen SynthDefs), `synthdesc.py` + `spec.py` (control specs; in Clausters only `InCtl` exists as a control UGen), `_graphparam.py` (adapts Python types to the types the nodes receive; reviewable, need not be identical, deferrable).

### Separation of responsibilities: server-agnostic client vs server representation

There are **two groups of abstractions** that must stay well separated (see memory `separacion-cliente-servidor-clausters`):

1. **Server-agnostic** (knows nothing about transport or the server app): **timing** (`base/clock.TempoClock`), **sequencing** (`base/stream`, `seq`) and **JSON graph generation** (`defs/signals`, `defs/faustdef`, `base/absobject`, `base/builtins`).
2. **Representation + configuration of the Clausters server**: the **`Server`** class (`defs/server`) = the running server; the **resource handles+allocators** (`defs/node`, `defs/bus`, `defs/buffer`); and the **communication interface** the `Server` owns. Choosing communication over **shared memory** or **embed** = adding a **new communication interface** to the `Server`.

Correspondence with the Clausters server:

| Python (client) | Represents | Counterpart in the server |
|---|---|---|
| `defs/server.Server` | the running server + its communication | the `clausters` process (OSC/UDP; later shm/embed) |
| `defs/node` (`Synth`/`Group`) | handles + id allocator | `crates/clausters-server/src/node` (node tree) |
| `defs/bus` (`Bus`) | audio/control buses + allocator | buses in `crates/clausters-server/src/dsp` |
| `defs/buffer` (`Buffer`) | buffers + allocator | `src/dsp/buffer` |
| `base/clock`, `base/stream`, `seq` | timing and sequencing | — (agnostic) |
| `defs/signals`, `defs/faustdef` | client-side JSON graph | `/def_send faust`, `crates/clausters-server/src/faust` |

### Target interfaces and time handling (RT / NRT / MIDI) — the central piece

The point that makes **one and the same clock-and-routine logic** serve real time, deferred render and MIDI without rewriting it. The correct split is:

- The **clock** (`base/clock.TempoClock`) only schedules and provides time (beat↔second↔sample math via `_native`, scheduling queue, RT/NRT drives, resuming `yield`). **It does not communicate with the server.**
- The **`Server`** owns the **target/communication interface** and **emits** the events, computing the timetag from the logical time of the running routine's clock (`main.current_tt`). Changing the interface changes *where* and *in which mode* (live vs deferred) the events go; clock and routines do not change.
- `base/_oscinterface.py`: `OscUDPInterface`/`OscTCPInterface` (RT; TCP not in the server yet) and `OscNrtInterface` (accumulates into `OscScore` → `render()`). `base/_midiinterface.py`: `MidiRtInterface`/`MidiNrtInterface`+`MidiScore`. shm/embed would be additional communication interfaces of the `Server`.

> **Post-C3 correction:** in C2 the communication ended up **misplaced in `TempoClock`** (fields `target`/`interface`, methods `send_bundle`/`send_msg`/`_emit`/`_when`). Milestone **C4** moves it to `Server`. The clock keeps only timing.

## Closed tracks

The tracks whose every milestone shipped are in [`docs/history/plans/python.md`](../../docs/history/plans/python.md),
moved there whole; the plan keeps what is open. The ticked entries of "Found by
use" and "Future directions" are at the end of the same file. The tracks are,
by their headings:

- Milestones (client "C" track, parallel to the server "M" track)
- Future milestones (client "C" track, parallel to the "M" track)
- The arrangement model + the multitrack editor (client arc, phased)
- The generic editor: one editor per domain, and `edit(x)` (client arc, phased)
- A sequence's structures are objects (client arc, phased)
- A script plays and holds what the editors do (client arc, phased)
- The numeric builtins: SuperCollider's vocabulary (client arc, phased)
- Patterns: SuperCollider's operators and library (client arc, phased)
- The client API reform: the GUI element as an object (client arc, phased)
- The notebook client (`clausters-jupyter`) — moved to the `jupyter` branch

## C75–C78: One implementation of each thing, the clients' cases

*(2026-11-27, from the repository's audit of things written twice:
`crates/clausters-gui/PLAN.md`, "G51, G53–G62: One implementation of each
thing", whose rules hold here, and `ROADMAP.md`, which gives the one
sequence over that work. Behaviour is preserved, and the existing suites
and parity vectors pass with no test edited, but for a bug fix or a
design error named as one, in a commit of its own. Each milestone is
written for this client, the reference, and lands in the web client in
the same commit.)* The seam's principle says it: what is value or time
transformation lives in Rust, and what is the language's control flow
lives in each language. These are value and time written in both.

- ✅ **C75 — The server's replies, parsed once.** Found: the node tree's
  reply is taken apart three times, by the GUI host (`host/node_trees.rs`),
  by this client (`clausters.defs.info.parse_query_tree`) and by the web
  client (`defs/info.ts`); the other records (a def's, a UGen's, the
  buffer list, a node's) are parsed in both clients. One parser of each
  reply in `clausters-core`, answering flat data through the C ABI and the
  wasm module, the host and both clients reading it, the records built
  over what it answers. And one more answer of the core's, found when the
  platform's folders were joined (`crates/clausters-gui/PLAN.md`, `G56`):
  this client resolves the configuration file's path again
  (`clausters/config.py`, `_config_folder`), kept equal by hand to
  `clausters_core::folders::config`; the path through the C ABI, and the
  copy gone. And one found when the server's copies of a MIDI message's
  parse were joined (`crates/clausters-server/PLAN.md`, `R14`): both
  clients' MIDI responders take a channel-voice message apart again
  (`base/_midiinterface.py`, `parse_midi`, and `base/midi.ts`,
  `parseMidi`, and the type tests of a sequence's messages beside them),
  where `clausters_core::midi::Message` is the one parser; the message
  through the C ABI and the wasm module, the dictionaries built over it.

  *Done 2026-11-28, in six commits.* Two differences between the copies
  went first, as bug fixes: a short reply (the web client read it as NaN
  and "undefined", the Python client raised, the host refused; now a
  def's control may end after its step and any other short reply is
  refused), and a MIDI message cut short or with a high bit set (both
  clients read the missing bytes as 0 and kept the bit; now as the core
  reads it). Under node the web client's core now loads on the first call
  that needs it, so a reply's reader stays a plain function there. Then:
  `clausters_core::replies` reads the five replies, the host's `nodetree`
  through it and both clients through `clausters_core_reply_read` /
  `reply_read` (JSON, the numbers JSON cannot write spelled as
  JavaScript does); `clausters_core_config_user_path` answers the user's
  configuration file, and `_config_folder` is gone; and
  `clausters_core_midi_parse` / `midi_parse` take a message apart into
  `Message::flat`'s four integers, over which both clients build their
  dictionaries and read a sequence's note-ons and note-offs. Core ABI
  v100. The suites, the parity vectors (the MIDI ones regenerated by the
  bug fix) and the checks pass with no test edited.

- ✅ **C76 — The transport's arithmetic, once.** Found: `PlayheadSync` (the
  anchor on the sample clock, the correction for the server's latency, the
  position a pause leaves, the loop) and the `Timeline`'s plan (items kept
  by beat, `index_at`, `range`, a locate, a loop's wrap) are written in
  this client and again in the web client (`gui/playhead-sync.ts`,
  `seq/timeline.ts`), beside the applications' transport in Rust
  (`clausters-apps`, `transport.rs`, and the editing crate's playback).
  The decision that made `PlayheadSync` one transport per client
  (`docs/decisions/apps.md`) says "the arithmetic is small, but its being
  in one place is the point", and it is in two. The arithmetic moves to
  the core, the timers and the callables stay in each language; and it is
  decided whether a client's transport is the applications' one.

  *Done 2026-11-28, in three commits.* Two differences went first, each as
  its own fix: the Python timeline's `quantize` took a beat halfway
  between two lines to the even one where the web's, the core's
  `TempoMap::snap_beats` and the host's gesture take it to the later one;
  and the web timeline ignored a `remove` of an entry it does not hold and
  inserted one on a `move`, where Python's refuses both. Then
  `clausters_core::timeline`: an `Order` of a timeline's items by beat,
  each under its client's id (the entry rule, the next onset and its
  group, a quantize, a pass's next due onset or loop end in seconds, a
  wrap), behind a handle with a lock since a client edits from another
  thread, and the line's `anchor`, `tail_position` and `pass_end`. Both
  clients' `Timeline` keep the items and the composition of a tree's
  passes, and `PlayheadSync` the timers and the host messages. Decided:
  a client's transport is not the applications' one
  (`docs/decisions/apps.md`). Every suite passes with no test edited and
  the sequencing vectors regenerate unchanged.

- ✅ **C77 — The document's types, read and written once.** Found: this
  client reads and writes the document's value types by hand
  (`document/_multitrack.py`, `_timeline.py`, `_session_file.py`: 22
  readers and writers, with the defaults an omitted field takes), and the
  web client the same (`document/multitrack.ts`, `timeline.ts`,
  `session-file.ts`), beside `clausters-document`'s own: a format with
  three writers, held equal by tests. Decided here: the shapes declared
  once and generated for both clients (as the server's `R7` did for a
  widget's props), or read and written through the core. A file written
  before reads the same after.

  *Done 2026-11-28, in four commits.* Decided: through the core, not
  generated, since the crate's serde attributes already are the one
  declaration and a generator would be a fourth. The differences went
  first, each as its own fix: both clients lost a fade's `crossfade`, kept
  a fade shape the crate reads as equal power, and took a default for a
  field the format requires (a tempo's `at`, a source's `lifetime`) where
  the crate refuses the value, but carried a window the crate cannot read
  as a window, where the crate carries it as a fill it does not know; and
  the crate wrote an empty source table the clients never wrote. Then
  `clausters_document::value`: a value read **whole**, every field whose
  default is a value written out (the skip predicates consult a flag
  `value::whole` raises, so the attributes stay the one statement), or
  written with every default left out, through `clausters_document_value` /
  `documentValue`; and the multitrack handle's lookups take
  `"whole": true`, so a region's, a track's or the multitrack's field is
  read with no default in the client. Both clients' classes keep their
  fields and default none. Every suite passes with no test edited; the
  session vector regenerates with the same data, its keys in the crate's
  order. Left: the session's views, in "Found by use".

- ✅ **C78 — A bundle, written once.** Found: `clausters.bundle` and the
  web client's `bundle-writer.ts` each compose a bundle's manifest and its
  template's holes, while `clausters_core::bundle` holds the format and
  validates what they wrote. The writing goes to the core, beside the
  reading; a bundle written before mounts the same after.

  *Done 2026-11-28, in two commits.* The one difference between the
  writers went first, as a bug fix: the Python writer spelled a number with
  `repr` (`1e-05`, `1e+16`) where the web's writes JavaScript's
  (`0.00001`, `10000000000000000`). Then `clausters_core::bundle::write`:
  a `Draft` (what an author declared) composed into the manifest, the
  GuiDef record and every file as canonical JSON, its numbers spelled as
  `JSON.stringify` spells them (Ryu's digits, a tie going to the even one,
  placed by ECMAScript's rule; checked against `JSON.stringify` over thirty
  thousand doubles), the tag checked and the pre-flight run, through
  `clausters_core_bundle_write` / `bundle_write`. Both clients' `Bundle`
  keep their declarations (and the checks that answer at the call that is
  wrong) and hand them over; their canonical writers, widget spans and
  module text are gone. The parity vectors regenerate unchanged and both
  example bundles write the same bytes as before.

## Organization conventions

- Native crates under `crates/`; per-language clients under `clients/<lang>/`. The **core C-ABI is the only contract** between Rust and each language, with an explicit ABI version (as `embed.rs` / `clausters.py` already do).
- Project-wide boundary rule: "only flat data crosses" (bytes/`array`/scalars/integers), in both the transport and the core.
- Client milestone track prefixed with `C` so it does not collide with the server's `M` track; close each one with the project's milestone checklist (code+tests, a clear commit message, this plan's checkbox, developer/user docs where applicable, an example in `examples/` — which is also the manual-test surface for new human-audible/visual behavior —, a `docs/decisions.md` note only for a non-obvious choice).
- Code/comments/tests in English; the `PLAN.md` roadmaps and `docs/decisions.md` in English; conversation with the user in Spanish.
- Documentation is **three mdBooks, one per platform** (server `docs/`, Python client `clients/python/docs/`, web client `clients/web/docs/`), cross-linked by their Read the Docs URLs; the Python user doc for a client milestone goes in `clients/python/docs/`, and its API reference is generated from docstrings by pydoc-markdown. **No Sphinx/RST directives in docstrings and no milestone labels in any published doc** (labels live only in the `PLAN.md` roadmaps).

## Verification

- **Workspace**: `cargo build` and `cargo test` (without features and with `--features faust`) must pass; `crates/clausters-server/tests/rt_safety.rs` and `crates/clausters-server/tests/denormals.rs` stay green after the refactor.
- **Numeric parity**: a new test in `clausters-core` (or `tests/`) comparing the native builtin's output against the server's native branch (bit-exact) and against Faust (tolerance).
- **Client**: `pytest` of the package; smoke of `_native` (builtin, TempoClock, bundle, render).
- **E2E** (CLAUDE.md rule: server and client in the **same** Bash invocation): start `./target/debug/clausters &`, define a FaustDef from the high-level client, `/synth_new`, control via bus, verify `/done`/replies, `kill`. NRT: score generated by `seq` → `render()` → compare WAV/golden.

## Found by use: the running list of fixes and open questions

These are not milestones and they are not future directions. They are what
**using the thing** turns up — an eye pass over an example, a path read while
doing something else, a behavior that is correct and unclear — recorded the day
it is found so it is not rediscovered, and kept here rather than inside whichever
milestone happened to be open at the time.

Every entry is a **checkbox**, so what is open reads as open at a glance and
nothing has to be inferred from where it sits. A fixed one is ticked, with the
record of what was wrong and why the fix is the shape it is, and moves whole to
[`docs/history/plans/python.md`](../../docs/history/plans/python.md) ("Found by use: the entries that were fixed"): this list holds what is
open, and that file is where a search for a fixed one ends.

Anything unresolved lives here or under "Future directions", both **after** the
tracks: never inside the milestone that happened to be open, and never among
finished work, where a pending item reads as done.

- ⬜ **A stale declaration in an optional block reads as a missing
  feature** *(found 2026-11-28)*. `_native.py` binds the notation and the
  engraver in blocks that catch `AttributeError` and leave the feature off,
  which is how a library built without them is told apart. A symbol the
  C ABI removed but the block still declared took the same exit: the
  engraver read as absent from a library that carried it, and every score
  was refused. The parity test (`test_native_parity.py`) compares what the
  binding *reached* with the crate, so a name the block never reached is
  invisible to it. What is open is a check that tells the two apart: every
  name an optional block declares exists in the crate under that block's
  feature, read from the source rather than from the loaded library.

- ⬜ Acceptable equivalence level for higher math vs Faust (a concrete tolerance).

- ⬜ Whether a separate `cdylib` for `clausters-ffi` is preferable, or exposing its C-ABI from the same `libclausters` (initial preference: separate, so as not to couple client and server embed).

- ⬜ The FFI-overhead threshold at which the scalar builtin uses a pure-language fallback instead of crossing the boundary.

## Future directions (a design that is not a fix)

Every entry carries a checkbox, like "Found by use" above: an open direction has
to read as open, and one that converges into a milestone leaves this list rather
than being ticked here.

An entry that was done without becoming a milestone is ticked and moves whole
to [`docs/history/plans/python.md`](../../docs/history/plans/python.md) ("Future directions: the entries that were done"), so this list
holds what is open.
